// WebCodecs runs on a separate event loop from the synchronous media thread.
// Each port belongs to one decoder, including its drain and seek operations.
self.onmessageerror = () => { throw new Error('Video Worker message failed'); };
self.onmessage = ({ data: port }) => {
  port.onmessageerror = self.onmessageerror;
  let config, decoder, failure, wake, draining;
  const frames = [];
  let scratch = new Uint8Array();

  function discard() {
    if (decoder && decoder.state !== 'closed') decoder.close();
    decoder = failure = draining = undefined;
    for (const frame of frames) frame.close();
    frames.length = 0;
  }

  function configure() {
    discard();
    decoder = new VideoDecoder({
      output(frame) { frames.push(frame); wake?.(); },
      error(error) { failure = error; wake?.(); },
    });
    decoder.ondequeue = () => wake?.();
    decoder.configure(config);
  }

  // media/base/video_decoder.h:82-115 at 6c1d401f. A packet can complete
  // without a picture. Limit outstanding input, and release output surfaces
  // as they arrive, even while flush() is still waiting on the decoder.
  async function next(info) {
    while (!failure && !frames.length && (draining || decoder.decodeQueueSize > 2)) {
      await new Promise(resolve => { wake = resolve; });
      wake = undefined;
    }
    if (failure) throw failure;
    const frame = frames[0];
    if (!frame) return info.fill(0);
    const { width, height } = frame.visibleRect;
    const { matrix } = frame.colorSpace;
    info.set([width, height, matrix === 'smpte170m' || matrix === 'bt470bg']);
  }

  async function copy(frame, y, uv) {
    try {
      const { width, height } = frame.visibleRect;
      const cols = Math.ceil(width / 2), rows = Math.ceil(height / 2);
      if (width * height !== y.length || 2 * cols * rows !== uv.length)
        throw new RangeError('Invalid video planes');
      if (frame.format !== 'I420' && frame.format !== 'NV12')
        throw new Error('Unsupported video pixel format');
      const size = frame.allocationSize();
      if (scratch.length < size) scratch = new Uint8Array(size);
      const [luma, u, v] = await frame.copyTo(scratch);
      for (let row = 0; row < height; row++) {
        const start = luma.offset + row * luma.stride;
        y.set(scratch.subarray(start, start + width), row * width);
      }
      for (let row = 0; row < rows; row++) {
        const start = u.offset + row * u.stride;
        const dest = row * 2 * cols;
        if (!v) {
          uv.set(scratch.subarray(start, start + 2 * cols), dest);
        } else {
          const other = v.offset + row * v.stride;
          for (let col = 0; col < cols; col++) {
            uv[dest + 2 * col] = scratch[start + col];
            uv[dest + 2 * col + 1] = scratch[other + col];
          }
        }
      }
      // VideoFrameResource currently stores limited-range NV12.
      if (frame.colorSpace.fullRange) {
        for (let i = 0; i < y.length; i++) y[i] = 16 + Math.round(y[i] * 219 / 255);
        for (let i = 0; i < uv.length; i++) uv[i] = 16 + Math.round(uv[i] * 224 / 255);
      }
    } finally {
      frame.close();
    }
  }

  port.onmessage = async ({ data: request }) => {
    const { op, state, info, codec, width, height } = request;
    if (op === 'discard') {
      discard();
      port.close();
      return;
    }
    let ok = false;
    try {
      if (op === 'supports' || op === 'configure') {
        // H.264 and HEVC already include parameter sets in-band (Annex B).
        // Supplying a description here would select length-prefixed input.
        const candidate = width && height ? { codec, codedWidth: width, codedHeight: height } : { codec };
        if (!self.VideoDecoder || !(await VideoDecoder.isConfigSupported(candidate)).supported) return;
        if (op === 'configure') {
          config = candidate;
          configure();
        }
      } else if (op === 'reset') {
        configure();
      } else {
        if (failure) throw failure;
        if (op === 'decode') {
          decoder.decode(new EncodedVideoChunk({
            type: request.key ? 'key' : 'delta', timestamp: request.timestamp, data: request.bytes,
          }));
        } else if (op === 'flush') {
          draining = true;
          decoder.flush().catch(error => { failure = error; }).finally(() => {
            draining = false;
            wake?.();
          });
        } else {
          await copy(frames.shift(), request.y, request.uv);
        }
        await next(info);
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
