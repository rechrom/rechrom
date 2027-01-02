// One codec Worker per browser. WebCodecs exposes frame timing and can write
// straight to Wasm. Canvas also accepts ICO and works without WebCodecs.
const aliases = {
  'image/x-png': 'image/png', 'image/apng': 'image/png',
  'image/jpg': 'image/jpeg', 'image/pjpeg': 'image/jpeg',
  'image/vnd.microsoft.icon': 'image/x-icon',
};
const backends = new Map();
const canvas = typeof createImageBitmap === 'function' && typeof OffscreenCanvas === 'function';

async function backend(type) {
  if (type === 'image/x-xbitmap') return null; // no matching loader signature
  if (type !== 'image/x-icon') {
    try {
      if (await globalThis.ImageDecoder?.isTypeSupported(type)) return 'codec';
    } catch { /* Fall through to the bitmap API. */ }
  }
  if (!canvas) return null;
  if (type === 'image/avif') {
    // createImageBitmap has no type query. Probe a 2x2 black still before
    // advertising AVIF to HTTP and <picture> on hosts without WebCodecs.
    const data = Uint8Array.from(atob('AAAAIGZ0eXBhdmlmAAAAAGF2aWZtaWYxbWlhZk1BMUIAAAD5bWV0YQAAAAAAAAAvaGRscgAAAAAAAAAAcGljdAAAAAAAAAAAAAAAAFBpY3R1cmVIYW5kbGVyAAAAAA5waXRtAAAAAAABAAAAHmlsb2MAAAAARAAAAQABAAAAAQAAASEAAAAWAAAAKGlpbmYAAAAAAAEAAAAaaW5mZQIAAAAAAQAAYXYwMUNvbG9yAAAAAGppcHJwAAAAS2lwY28AAAAUaXNwZQAAAAAAAAACAAAAAgAAABBwaXhpAAAAAAMICAgAAAAMYXYxQ4EADAAAAAATY29scm5jbHgAAgACAAIAAAAAF2lwbWEAAAAAAAAAAQABBAECgwQAAAAebWRhdAoFGAA2wCAyDRgAAABQAAAAALATSyg='), c => c.charCodeAt(0));
    try {
      (await createImageBitmap(new Blob([data], { type }))).close();
    } catch { return null; }
  }
  return 'canvas';
}

function snapshot(source, bytes) {
  const width = source.displayWidth ?? source.width;
  const height = source.displayHeight ?? source.height;
  if (width * height * 4 !== bytes.length) throw new RangeError('Invalid image buffer');
  const surface = new OffscreenCanvas(width, height);
  const ctx = surface.getContext('2d', { willReadFrequently: true });
  ctx.drawImage(source, 0, 0);
  bytes.set(ctx.getImageData(0, 0, width, height).data);
  surface.width = 0;
}

// Keep only the entry selected by Blink's directory ordering. The normalized
// header describes an ICO even for CUR, whose hotspot is retained by Rust.
function iconBlob(data, header) {
  const view = new DataView(data.buffer);
  data.set(header);
  const offset = view.getUint32(18, true), size = view.getUint32(14, true);
  if (!size || offset + size > data.length) throw new RangeError('Invalid icon payload');
  const payload = data.subarray(offset, offset + size);
  if (size >= 8 && view.getUint32(offset) === 0x89504e47 && view.getUint32(offset + 4) === 0x0d0a1a0a)
    return new Blob([payload], { type: 'image/png' });
  view.setUint32(18, header.length, true);
  return new Blob([data.subarray(0, header.length), payload], { type: 'image/x-icon' });
}

async function copyVideoFrame(frame, bytes) {
  const { width, height } = frame.visibleRect;
  if (width * height * 4 !== bytes.length) throw new RangeError('Image frame size changed');
  try {
    await frame.copyTo(bytes, { format: 'RGBA', colorSpace: 'srgb' });
  } catch (error) {
    // Some implementations cannot convert to RGBA in copyTo. Canvas
    // draws in display orientation, so only use it for identity frames.
    if (!canvas || frame.rotation || frame.flip) throw error;
    snapshot(frame, bytes);
  }
}

// Each port belongs to one raster worker. The generator can move between
// workers, so its WebCodecs dependency state belongs to the shared codec
// worker. Only the requested composited frame is copied into Wasm.
const animations = new Map();
async function decodeFrame({ id, bytes, index, width, height, count, target }) {
  let decoder = animations.get(id);
  if (!decoder) {
    const data = bytes.slice();
    decoder = new ImageDecoder({ type: 'image/gif', data, transfer: [data.buffer] });
    animations.set(id, decoder);
  }
  try {
    await decoder.tracks.ready;
    if (decoder.tracks.selectedTrack?.frameCount !== count)
      throw new RangeError('Unexpected GIF frame count');
    const { image } = await decoder.decode({ frameIndex: index });
    try {
      if (image.visibleRect.width !== width || image.visibleRect.height !== height)
        throw new RangeError('Unexpected GIF dimensions');
      await copyVideoFrame(image, target);
    } finally {
      image.close();
    }
  } catch (error) {
    if (animations.get(id) === decoder) {
      animations.delete(id);
      decoder.close();
    }
    throw error;
  }
}

// A message that cannot be deserialized has no reply slot. Surface it to
// the owner so it can terminate the waiting threads along with this Worker.
self.onmessageerror = () => { throw new Error('Image Worker message failed'); };
self.onmessage = ({ data: port }) => {
  port.onmessageerror = self.onmessageerror;
  let decoder, frame, encoded;

  async function encode({ width, height, pixels, premultiplied, type, quality, state }) {
    // ImageData requires unshared, straight-alpha pixels. Leave the
    // immutable canvas frame in shared memory untouched.
    const data = pixels.slice();
    if (premultiplied) {
      for (let i = 0; i < data.length; i += 4) {
        const a = data[i + 3];
        if (a === 255) continue;
        for (let c = i; c < i + 3; ++c) data[c] = a ? Math.round(data[c] * 255 / a) : 0;
      }
    }
    const surface = new OffscreenCanvas(width, height);
    try {
      surface.getContext('2d').putImageData(new ImageData(data, width, height), 0, 0);
      const options = { type };
      if (quality >= 0 && quality <= 1) options.quality = quality;
      const blob = await surface.convertToBlob(options);
      if (!blob.size || blob.size > 0x7fffffff || (blob.type !== type && blob.type !== 'image/png'))
        return false;
      encoded = new Uint8Array(await blob.arrayBuffer());
      state[1] = blob.type === type ? encoded.length : -encoded.length;
      return true;
    } finally {
      surface.width = 0;
    }
  }
  function discard() {
    frame?.close();
    decoder?.close();
    frame = decoder = undefined;
  }

  async function decode({ type, bytes, header, info, desiredWidth, desiredHeight, rgbStill }) {
    // Both Blob and ImageDecoder require an unshared BufferSource.
    const data = bytes.slice();
    if (backends.get(type) === 'canvas') {
      const blob = header ? iconBlob(data, header) : new Blob([data], { type });
      // Canvas hosts can resize before copying into Wasm even when the
      // host decoder itself needs a full-resolution temporary bitmap.
      frame = desiredWidth && desiredHeight
        ? await createImageBitmap(blob, {
            resizeWidth: desiredWidth, resizeHeight: desiredHeight, resizeQuality: 'medium',
          })
        : await createImageBitmap(blob);
      // The ImageBitmap itself is a single static, oriented snapshot.
      // Publish its timeline even if the original container was animated.
      info.set([frame.width, frame.height, 1, 1, 0]);
      return;
    }
    // ImageDecoder may expose JPEG/WebP as YUV video planes. Converting
    // those planes in copyTo bypasses the still codec's RGB upsampling.
    // Decode once with the host bitmap API, then use VideoFrame only to
    // copy the RGB result directly into the validated Wasm destination.
    if (rgbStill && typeof createImageBitmap === 'function' && typeof VideoFrame === 'function') {
      try {
        const bitmap = await createImageBitmap(new Blob([data], { type }));
        try {
          frame = new VideoFrame(bitmap, { timestamp: 0 });
        } finally {
          bitmap.close();
        }
        info.set([frame.visibleRect.width, frame.visibleRect.height, 1, 1, 0]);
        return;
      } catch {
        // Some hosts expose both APIs but cannot wrap an ImageBitmap.
        // The compressed input is still available for WebCodecs.
        frame?.close();
        frame = undefined;
      }
    }
    const init = { type, data, transfer: [data.buffer] };
    if (desiredWidth && desiredHeight) {
      init.desiredWidth = desiredWidth;
      init.desiredHeight = desiredHeight;
    }
    decoder = new ImageDecoder(init);
    await decoder.tracks.ready;
    const track = decoder.tracks.selectedTrack;
    if (!track || !track.frameCount) throw new Error('No image track');
    frame = (await decoder.decode({ frameIndex: 0 })).image;
    // copyTo returns the unrotated visible rectangle. Preserve the EXIF
    // transform separately, matching the engine's encoded storage order.
    const orientation = (frame.flip ? [2, 5, 4, 7] : [1, 6, 3, 8])[(frame.rotation || 0) / 90];
    const { width, height } = frame.visibleRect;
    const { repetitionCount, frameCount } = track;
    const loops = repetitionCount === Infinity ? -1 : Math.min(0x7fffffff, repetitionCount + 1);
    info.set([width, height, orientation, frameCount, loops]);
  }

  async function copy({ index, bytes, state }) {
    if (index) frame = (await decoder.decode({ frameIndex: index })).image;
    if (decoder || typeof frame.copyTo === 'function') {
      await copyVideoFrame(frame, bytes);
    } else {
      snapshot(frame, bytes);
    }
    state[1] = Math.min(frame.duration ?? 0, 0xffffffff);
    frame.close();
    frame = undefined;
  }

  port.onmessage = async ({ data: request }) => {
    const { op, state } = request;
    if (op === 'discard') return discard();
    if (op === 'releaseAnimation') {
      animations.get(request.id)?.close();
      animations.delete(request.id);
      return;
    }
    let ok = false;
    try {
      if (op === 'encode') {
        encoded = undefined;
        ok = await encode(request);
      } else if (op === 'takeEncoded') {
        const data = encoded;
        encoded = undefined;
        if (data && request.bytes.length === data.length) {
          request.bytes.set(data);
          ok = true;
        }
      } else if (op === 'supports') {
        const type = aliases[request.type] ?? request.type;
        if (!backends.has(type)) backends.set(type, await backend(type));
        const selected = backends.get(type);
        state[1] = selected === 'codec' ? 2 : selected === 'canvas' ? 1 : 0;
        ok = !!selected;
      } else {
        if (op === 'frame') await decodeFrame(request);
        else if (op === 'decode') await decode(request);
        else await copy(request);
        ok = true;
      }
    } catch {
      // A malformed image must not leave its caller asleep.
      if (op === 'decode' || op === 'copy') discard();
    } finally {
      Atomics.store(state, 0, ok ? 1 : -1);
      Atomics.notify(state, 0, 1);
    }
  };
};
