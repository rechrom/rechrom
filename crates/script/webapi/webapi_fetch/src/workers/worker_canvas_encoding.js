  // Optional worker bindings in the worker_canvas.js scope.
  const encoding = {
    // OffscreenCanvas::convertToBlob: the promise of the encoded Blob.
    convertToBlob(options = undefined) {
      const prefix = ex('OffscreenCanvas', 'convertToBlob');
      try {
        const state = cnv(this);
        const dictionary = options === undefined || options === null ? {} : options;
        if (!isObject(dictionary)) throw new TypeError(`${prefix}: The provided value is not of type 'ImageEncodeOptions'.`);
        const quality = dictionary.quality === undefined ? NaN : toDouble(dictionary.quality);
        const type = dictionary.type === undefined ? 'image/png' : String(dictionary.type);
        const [bytes, mimeType] = call(prefix, 'canvasConvertToBlob', state.id, type, quality);
        return Promise.resolve(createBlob(new Uint8Array(bytes), mimeType));
      } catch (error) {
        return Promise.reject(error);
      }
    },
  };
  Object.defineProperty(OffscreenCanvas.prototype, 'convertToBlob', {
    value: encoding.convertToBlob, writable: true, configurable: true,
  });
