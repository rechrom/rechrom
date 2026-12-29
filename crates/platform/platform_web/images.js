// ImageDecoder is asynchronous. JSPI suspends only the calling Wasm Worker.
// No callback, transferable frame or pixel buffer crosses the UI thread.
export async function avifImports(memory) {
  const disabled = { available: () => false, decode: () => false, copy_rgba: () => false, discard() {} };
  if (!globalThis.ImageDecoder || !WebAssembly.Suspending || !WebAssembly.promising) return disabled;
  const type = 'image/avif';
  try {
    if (!await ImageDecoder.isTypeSupported(type)) return disabled;
  } catch { return disabled; }

  let frame;
  function discard() {
    frame?.close();
    frame = undefined;
  }
  return {
    available: () => true,
    discard,
    decode: new WebAssembly.Suspending(async (ptr, length, out) => {
      let decoder;
      try {
        // ImageDecoder requires an unshared BufferSource.
        const data = new Uint8Array(memory.buffer, ptr, length).slice();
        decoder = new ImageDecoder({ type, data, preferAnimation: false, transfer: [data.buffer] });
        await decoder.tracks.ready;
        const track = decoder.tracks.selectedTrack;
        if (!track || track.animated || track.frameCount !== 1) return false;
        frame = (await decoder.decode({ frameIndex: 0 })).image;
        // copyTo returns the unrotated visible rectangle. Carry the transform
        // with the pixels, as for the built-in decoder (rotation, then flip).
        const orientation = (frame.flip ? [2, 5, 4, 7] : [1, 6, 3, 8])[(frame.rotation || 0) / 90];
        const { width, height } = frame.visibleRect;
        new Uint32Array(memory.buffer, out, 3).set([width, height, orientation]);
        return true;
      } catch {
        discard();
        return false;
      } finally {
        decoder?.close();
      }
    }),
    copy_rgba: new WebAssembly.Suspending(async (ptr, length) => {
      try {
        const pixels = new Uint8Array(memory.buffer, ptr, length);
        await frame.copyTo(pixels, { format: 'RGBA', colorSpace: 'srgb' });
        return true;
      } catch {
        return false;
      } finally {
        discard();
      }
    }),
  };
}
