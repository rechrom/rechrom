// One registry per worker. Only the decoder's incremental state survives a
// call. WASM buffers can grow, so typed views never survive the import.
export function textCodecImports(memory, Decoder = TextDecoder) {
  const labels = new TextDecoder();
  const utf8 = new TextEncoder();
  const streams = new Map();
  let next = 0;
  function bytes(ptr, length) {
    return new Uint8Array(memory.buffer, ptr >>> 0, length >>> 0);
  }
  return {
    text_codec_open(ptr, length, fatal) {
      const label = labels.decode(bytes(ptr, length).slice());
      // BOM policy belongs to the caller. In particular FileReader sniffs
      // the encoding, whereas TextDecoder only strips a matching BOM.
      let decoder;
      try {
        decoder = new Decoder(label, { fatal: !!fatal, ignoreBOM: true });
      } catch (error) {
        if (error instanceof RangeError) return 0;
        throw error;
      }
      do { next = (next + 1) >>> 0; } while (!next || streams.has(next));
      streams.set(next, decoder);
      return next;
    },
    text_codec_decode(id, ptr, length, last, out, cap) {
      const decoder = streams.get(id >>> 0);
      if (!decoder) return -1;
      // TextDecoder.decode does not accept SharedArrayBuffer in all hosts.
      const input = bytes(ptr, length).slice();
      let text;
      try {
        text = decoder.decode(input, { stream: !last });
      } catch (error) {
        if (error instanceof TypeError) return -1;
        throw error;
      }
      const result = utf8.encode(text);
      if (result.length > (cap >>> 0)) return -1;
      bytes(out, result.length).set(result);
      return result.length;
    },
    text_codec_close(id) {
      streams.delete(id >>> 0);
    },
  };
}
