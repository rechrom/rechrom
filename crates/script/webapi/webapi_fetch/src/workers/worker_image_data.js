  // Optional worker bindings in the worker_canvas.js scope.
  // ---- core/html/canvas image_data.cc ----
  const imd = (object) => {
    const state = imageDataState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const makeImageData = (width, height, data) => {
    const imageData = Object.create(ImageData.prototype);
    imageDataState.set(imageData, { width, height, data });
    return imageData;
  };
  const allocatePixels = (prefix, width, height) => {
    const length = width * height * 4;
    if (!Number.isSafeInteger(length) || length > 2147483647) {
      throw new RangeError(`${prefix}: Out of memory at ImageData creation.`);
    }
    return new Uint8ClampedArray(length);
  };
  class ImageData {
    constructor(arg0, arg1, arg2 = undefined, arg3 = undefined) {
      const prefix = ctorPrefix('ImageData');
      requiredArgs(prefix, 2, arguments.length);
      const index = (code) => new DOMException(`${prefix}: ${code}`, 'IndexSizeError');
      if (arg0 instanceof Uint8ClampedArray) {
        const width = toUnsignedLong(arg1);
        const length = arg0.length;
        if (length === 0) throw index('The input data has zero elements.');
        if (length % 4 !== 0) throw index('The input data length is not a multiple of 4.');
        if (width === 0) throw index('The source width is zero or not a number.');
        const pixels = length / 4;
        if (pixels % width !== 0) throw index('The input data length is not a multiple of (4 * width).');
        const height = pixels / width;
        if (arg2 !== undefined && toUnsignedLong(arg2) !== height) {
          throw index('The input data length is not equal to (4 * width * height).');
        }
        imageDataState.set(this, { width, height, data: arg0 });
        return;
      }
      if (ArrayBuffer.isView(arg0)) {
        throw new TypeError(`${prefix}: parameter 1 is not of type 'Uint8ClampedArray'.`);
      }
      const width = toUnsignedLong(arg0);
      const height = toUnsignedLong(arg1);
      if (width === 0) throw index('The source width is zero or not a number.');
      if (height === 0) throw index('The source height is zero or not a number.');
      imageDataState.set(this, { width, height, data: allocatePixels(prefix, width, height) });
    }
    get width() { return imd(this).width; }
    get height() { return imd(this).height; }
    get data() { return imd(this).data; }
    get colorSpace() { imd(this); return 'srgb'; }
    get pixelFormat() { imd(this); return 'rgba-unorm8'; }
  }
