  // Optional worker bindings in the worker_canvas.js scope.
  // ---- core/imagebitmap image_bitmap.cc ----
  const bmp = (object) => {
    const state = bitmapState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  // An ImageBitmap object over native `[id, width, height]`.
  const wrapBitmap = (record) => {
    const bitmap = Object.create(ImageBitmap.prototype);
    bitmapState.set(bitmap, { id: record[0] });
    own(bitmap, record[0]);
    return bitmap;
  };
  class ImageBitmap {
    constructor() { illegalConstructor(); }
    get width() { return call('', 'bitmapSize', bmp(this).id)[0]; }
    get height() { return call('', 'bitmapSize', bmp(this).id)[1]; }
    close() { call('', 'bitmapClose', bmp(this).id); }
  }

  // ---- modules/canvas/imagebitmap image_bitmap_rendering_context.cc ----
  class ImageBitmapRenderingContext {
    constructor() { illegalConstructor(); }
    get canvas() { return ctxOf(this).canvas; }
    transferFromImageBitmap(bitmap) {
      const prefix = ex('ImageBitmapRenderingContext', 'transferFromImageBitmap');
      requiredArgs(prefix, 1, arguments.length);
      const state = ctxOf(this);
      let id = 0;
      if (bitmap !== null) {
        const source = bitmapState.get(bitmap);
        if (!source) throw new TypeError(`${prefix}: parameter 1 is not of type 'ImageBitmap'.`);
        id = source.id;
      }
      call(prefix, 'bitmapContextTransfer', state.id, id);
    }
  }

  // ---- modules/canvas/imagebitmap image_bitmap_factories.cc
  // createImageBitmap ----
  const CREATE_PREFIX = ex('WorkerGlobalScope', 'createImageBitmap');
  const SOURCE_TYPE = '(Blob or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or ImageData or OffscreenCanvas or SVGImageElement or VideoFrame)';
  // ImageBitmapOptions (image_bitmap_options.idl), members in
  // lexicographic order.
  const bitmapOptions = (options) => {
    const value = options === undefined || options === null ? {} : options;
    if (!isObject(value)) throw new TypeError(`${CREATE_PREFIX}: The provided value is not of type 'ImageBitmapOptions'.`);
    const member = (name, values, type, fallback) => {
      if (value[name] === undefined) return fallback;
      const text = String(value[name]);
      if (!values.includes(text)) {
        throw new TypeError(`${CREATE_PREFIX}: Failed to read the '${name}' property from 'ImageBitmapOptions': The provided value '${text}' is not a valid enum value of type ${type}.`);
      }
      return text;
    };
    const size = (name) => {
      if (value[name] === undefined) return -1;
      const number = Number(value[name]);
      const truncated = Math.trunc(number);
      if (!Number.isFinite(number) || truncated < 0 || truncated > 4294967295) {
        throw new TypeError(`${CREATE_PREFIX}: Failed to read the '${name}' property from 'ImageBitmapOptions': Value is outside the 'unsigned long' value range.`);
      }
      return truncated;
    };
    const colorSpaceConversion = member('colorSpaceConversion', ['none', 'default'], 'ColorSpaceConversion', 'default');
    const imageOrientation = member('imageOrientation', ['from-image', 'none', 'flipY'], 'ImageOrientation', 'from-image');
    const premultiplyAlpha = member('premultiplyAlpha', ['none', 'premultiply', 'default'], 'PremultiplyAlpha', 'default');
    const resizeHeight = size('resizeHeight');
    const resizeQuality = member('resizeQuality', ['pixelated', 'low', 'medium', 'high'], 'ResizeQuality', 'low');
    const resizeWidth = size('resizeWidth');
    return [imageOrientation, premultiplyAlpha, colorSpaceConversion, resizeWidth, resizeHeight, resizeQuality];
  };
  function createImageBitmap(image, ...rest) {
    try {
      let count = arguments.length;
      while (count > 0 && arguments[count - 1] === undefined) count--;
      if (count === 0) throw new TypeError(`${CREATE_PREFIX}: 1 argument required, but only 0 present.`);
      let crop = [false, 0, 0, 0, 0];
      let options;
      if (count <= 2) {
        options = bitmapOptions(rest[0]);
      } else if (count === 5 || count === 6) {
        crop = [true, ...rest.slice(0, 4).map(toLong)];
        options = bitmapOptions(rest[4]);
      } else {
        throw new TypeError(`${CREATE_PREFIX}: Valid arities are: [1, 2, 5, 6], but ${count} arguments provided.`);
      }
      let source;
      const blob = blobState.get(image);
      const data = imageDataState?.get(image);
      if (blob) {
        source = ['blob', bufferOf(blob.bytes).slice(0), 0, 0];
      } else if (data) {
        source = ['imagedata', data.width, data.height, bufferOf(data.data).slice(0)];
      } else {
        const canvasSource = imageSource(image);
        if (!canvasSource) throw new TypeError(`${CREATE_PREFIX}: The provided value is not of type '${SOURCE_TYPE}'.`);
        source = [...canvasSource, 0, 0];
      }
      return Promise.resolve(wrapBitmap(call(CREATE_PREFIX, 'createImageBitmap', ...source, ...crop, ...options)));
    } catch (error) {
      return Promise.reject(error);
    }
  }
