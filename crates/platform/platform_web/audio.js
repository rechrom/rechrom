// Packet decoding runs outside the synchronous player thread. Each port owns
// one decoder. No URL or network capability is needed to play a stream.
self.onmessageerror = () => { throw new Error('Audio Worker message failed'); };

// Symphonia supplies codec headers, WebCodecs consumes the corresponding
// registration's decoder description.
function description({ codec, extra, sampleRate, numberOfChannels }) {
  const data = extra.slice();
  if (codec === 'mp3') return undefined;
  if (codec === 'mp4a.40.2' && !data.length) {
    // The ADTS reader strips headers. Describe its raw AAC-LC access units.
    const index = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000,
                   12000, 11025, 8000, 7350].indexOf(sampleRate);
    const layout = numberOfChannels === 8 ? 7 : numberOfChannels;
    if (index < 0 || numberOfChannels === 7 || layout > 7) throw new Error('Invalid AAC layout');
    return Uint8Array.of(0x10 | (index >> 1), ((index & 1) << 7) | (layout << 3));
  }
  if (codec === 'flac' && data.length === 34) {
    // fLaC marker, last metadata block, STREAMINFO.
    return Uint8Array.of(0x66, 0x4c, 0x61, 0x43, 0x80, 0, 0, 34, ...data);
  }
  if (codec === 'vorbis') {
    // Xiph lacing with the 30-byte identification header, an empty comment
    // header (discarded by the demuxer), then the remaining setup header.
    const comment = Uint8Array.of(3, 118, 111, 114, 98, 105, 115, 0, 0, 0, 0, 0, 0, 0, 0, 1);
    if (data[0] !== 1 || data[30] !== 5) throw new Error('Invalid Vorbis headers');
    const result = new Uint8Array(3 + data.length + comment.length);
    result.set([2, 30, comment.length]);
    result.set(data.subarray(0, 30), 3);
    result.set(comment, 33);
    result.set(data.subarray(30), 33 + comment.length);
    return result;
  }
  return data.length ? data : undefined;
}

self.onmessage = ({ data: port }) => {
  port.onmessageerror = self.onmessageerror;
  let config, decoder, failure, wake, drained, current;
  const frames = [], trims = new Map();

  function discard() {
    if (decoder && decoder.state !== 'closed') decoder.close();
    for (const frame of frames) frame.close();
    frames.length = 0;
    trims.clear();
    current?.frame.close();
    current = decoder = failure = undefined;
  }

  function configure() {
    discard();
    drained = false;
    decoder = new AudioDecoder({
      output(frame) { frames.push(frame); wake?.(); },
      error(error) { failure = error; wake?.(); },
    });
    decoder.ondequeue = () => wake?.();
    decoder.configure(config);
  }

  async function next(request) {
    const { op, bytes, timestamp, trimStart, trimEnd, info } = request;
    if (failure) throw failure;
    if (op === 'decode') {
      if (trimStart || trimEnd) trims.set(timestamp, [trimStart, trimEnd]);
      decoder.decode(new EncodedAudioChunk({ type: 'key', timestamp, data: bytes }));
      // Never flush at packet boundaries. MP3, Opus and Vorbis need state
      // across packets and the decoder can have delayed output.
      while (!failure && !frames.length && decoder.decodeQueueSize > 2) {
        await new Promise(resolve => { wake = resolve; });
        wake = undefined;
      }
    } else if (!drained) {
      await decoder.flush();
      drained = true;
    }
    if (failure) throw failure;
    while (frames.length) {
      const frame = frames.shift();
      const [offset, tail] = trims.get(frame.timestamp) || [0, 0];
      trims.delete(frame.timestamp);
      const count = frame.numberOfFrames - offset - tail;
      if (count <= 0) { frame.close(); continue; }
      current = { frame, offset, count };
      info.set([count, frame.sampleRate, frame.numberOfChannels, frame.timestamp]);
      return;
    }
    info.fill(0);
  }

  port.onmessage = async ({ data: request }) => {
    const { op, state, codec, sampleRate, numberOfChannels, index, samples } = request;
    if (op === 'discard') {
      discard();
      port.close();
      return;
    }
    let ok = false;
    try {
      if (op === 'supports' || op === 'configure') {
        if (!self.AudioDecoder) return;
        const candidate = { codec, sampleRate, numberOfChannels };
        if (op === 'configure') candidate.description = description(request);
        if (!(await AudioDecoder.isConfigSupported(candidate)).supported) return;
        if (op === 'configure') {
          config = candidate;
          configure();
        }
      } else if (op === 'reset') {
        configure();
      } else if (op === 'copy') {
        const { frame, offset, count } = current;
        if (samples.length !== count) throw new RangeError('Invalid audio plane');
        frame.copyTo(samples, {
          format: 'f32-planar', planeIndex: index, frameOffset: offset, frameCount: count,
        });
        if (index + 1 === frame.numberOfChannels) {
          frame.close();
          current = undefined;
        }
      } else {
        await next(request);
      }
      ok = true;
    } catch {
      discard();
    } finally {
      Atomics.store(state, 0, ok ? 1 : -1);
      Atomics.notify(state, 0, 1);
    }
  };
};
