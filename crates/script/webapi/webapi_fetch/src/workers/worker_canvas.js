// The worker realm's canvas part of the bootstrap (see worker_global_scope.js
// `__workerInternals`): the [Exposed=(Window,Worker)] / [Exposed=Worker]
// interfaces of Blink core/offscreencanvas (offscreen_canvas.idl),
// modules/canvas/offscreencanvas2d (offscreen_canvas_rendering_context_2d.idl
// with the canvas2d mixins: CanvasState, CanvasTransform, CanvasCompositing,
// CanvasImageSmoothing, CanvasFillStrokeStyles, CanvasShadowStyles,
// CanvasFilters, CanvasRect, CanvasDrawPath, CanvasText, CanvasDrawImage,
// CanvasImageData, CanvasPathDrawingStyles, CanvasTextDrawingStyles,
// CanvasPath), canvas_gradient.idl, canvas_pattern.idl, text_metrics.idl,
// path_2d.idl, core/imagebitmap (image_bitmap.idl), modules/canvas/
// imagebitmap (image_bitmap_rendering_context.idl,
// window_or_worker_global_scope_create_image_bitmap.idl), core/html/canvas
// image_data.idl, core/geometry (dom_matrix(_read_only).idl,
// dom_point(_read_only).idl, dom_rect(_read_only).idl, dom_quad.idl) and
// DedicatedWorkerGlobalScope.requestAnimationFrame / cancelAnimationFrame
// (dedicated_worker_global_scope.idl), at 6c1d401f.
//
// The canvas objects live natively (`webapi_fetch::workers::worker_canvas`
// over the `canvas` engine): this part performs the Web IDL conversions of
// the generated V8 bindings and calls `__workerCanvas(operation, ...)`; the
// script objects hold the native ids and release them when collected.
// ImageData and the geometry interfaces are script values (their natives
// are value arithmetic, core/geometry and core/html/canvas image_data.cc).
// ImageBitmap, OffscreenCanvas, ImageData and the geometry objects write
// the Window's structured-serialization payloads, so they cross between
// the worker and its Window in either direction; an OffscreenCanvas keeps
// its placeholder canvas.
  'use strict';
  const global = globalThis;
  const I = global.__workerInternals;
  const C = global.__workerCanvas;
  delete global.__workerCanvas;
  const {
    defineValue, exposeGlobal, illegalConstructor, DOMException, EventTarget, defineEventHandler,
    reportException, blobState, createBlob, N, platformTransferables, DedicatedWorkerGlobalScope,
  } = I;

  // ---- conversions and native calls ----
  const ex = (iface, member) => `Failed to execute '${member}' on '${iface}'`;
  const ctorPrefix = (iface) => `Failed to construct '${iface}'`;
  const requiredArgs = (prefix, count, length) => {
    if (length < count) {
      throw new TypeError(`${prefix}: ${count} argument${count === 1 ? '' : 's'} required, but only ${length} present.`);
    }
  };
  // A native call: `[0, value]`, or `[1, name, message]` for a DOMException
  // thrown with the operation's ExceptionContext.
  const call = (prefix, ...args) => {
    const result = C(...args);
    if (result[0] === 1) throw new DOMException(prefix ? `${prefix}: ${result[2]}` : result[2], result[1]);
    return result[1];
  };
  const isObject = (value) => (typeof value === 'object' && value !== null) || typeof value === 'function';
  const toDouble = (value) => Number(value);
  // A restricted `double`: non-finite values are a TypeError.
  const finiteDouble = (prefix, value) => {
    const number = Number(value);
    if (!Number.isFinite(number)) throw new TypeError(`${prefix}: The provided double value is non-finite.`);
    return number;
  };
  // [EnforceRange] long / unsigned long / unsigned long long.
  const enforceRange = (prefix, value, min, max, type) => {
    const number = Number(value);
    if (!Number.isFinite(number)) throw new TypeError(`${prefix}: Value is not of type '${type}'.`);
    const integer = Math.trunc(number);
    if (integer < min || integer > max) throw new TypeError(`${prefix}: Value is outside the '${type}' value range.`);
    return integer === 0 ? 0 : integer;
  };
  const enforceLong = (prefix, value) => enforceRange(prefix, value, -2147483648, 2147483647, 'long');
  const enforceUnsignedLongLong = (prefix, value) =>
    enforceRange(prefix, value, 0, Number.MAX_SAFE_INTEGER, 'unsigned long long');
  const toLong = (value) => Number(value) | 0;
  const toUnsignedLong = (value) => Number(value) >>> 0;
  const enumValue = (prefix, value, values, type) => {
    const text = String(value);
    if (!values.includes(text)) {
      throw new TypeError(`${prefix}: The provided value '${text}' is not a valid enum value of type ${type}.`);
    }
    return text;
  };
  // An ArrayBuffer of exactly a view's bytes (the natives read buffers).
  const bufferOf = (view) =>
    view.byteOffset === 0 && view.byteLength === view.buffer.byteLength
      ? view.buffer
      : view.buffer.slice(view.byteOffset, view.byteOffset + view.byteLength);
  const registry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((id) => C('release', id))
    : null;
  const own = (object, id) => {
    if (registry) registry.register(object, id);
  };

  // DOMRect belongs to the base API. The DOMPointInit and DOMMatrix2DInit
  // dictionaries are also consumed by Canvas 2D without DOMGeometry.
  let context2DPrototype = null;
  let makeTransform = null;
  const readPointInit = (init) => {
    const value = init === undefined || init === null ? {} : init;
    if (!isObject(value)) throw new TypeError("The provided value is not of type 'DOMPointInit'.");
    const member = (name, fallback) => (value[name] === undefined ? fallback : toDouble(value[name]));
    return { w: member('w', 1), x: member('x', 0), y: member('y', 0), z: member('z', 0) };
  };
  const sameValueZero = (a, b) => a === b || (Number.isNaN(a) && Number.isNaN(b));
  // DOMMatrixReadOnly::ValidateAndFixup2D over a DOMMatrix2DInit.
  const fixup2D = (prefix, init) => {
    const value = init === undefined || init === null ? {} : init;
    if (!isObject(value)) throw new TypeError(`${prefix}: The provided value is not of type 'DOMMatrix2DInit'.`);
    const read = {};
    for (const name of ['a', 'b', 'c', 'd', 'e', 'f', 'm11', 'm12', 'm21', 'm22', 'm41', 'm42']) {
      if (value[name] !== undefined) read[name] = toDouble(value[name]);
    }
    const pairs = [['a', 'm11', 1], ['b', 'm12', 0], ['c', 'm21', 0], ['d', 'm22', 1], ['e', 'm41', 0], ['f', 'm42', 0]];
    const out = {};
    for (const [short, long, fallback] of pairs) {
      if (short in read && long in read && !sameValueZero(read[short], read[long])) {
        throw new TypeError(`${prefix}: Property mismatch on matrix initialization.`);
      }
      out[long] = long in read ? read[long] : short in read ? read[short] : fallback;
    }
    return { value, out };
  };

  const rectState = new WeakMap();
  const rc = (object) => {
    const state = rectState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const makeRect = (proto, x, y, width, height) => {
    const rect = Object.create(proto);
    rectState.set(rect, { x, y, width, height });
    return rect;
  };
  const readRectInit = (init) => {
    const value = init === undefined || init === null ? {} : init;
    if (!isObject(value)) throw new TypeError("The provided value is not of type 'DOMRectInit'.");
    const member = (name) => (value[name] === undefined ? 0 : toDouble(value[name]));
    return { height: member('height'), width: member('width'), x: member('x'), y: member('y') };
  };
  // NaN-propagating min / max (DOMRectReadOnly's top / left use
  // std::min over the rect's edges).
  const nanMin = (a, b) => (Number.isNaN(a) || Number.isNaN(b) ? NaN : Math.min(a, b));
  const nanMax = (a, b) => (Number.isNaN(a) || Number.isNaN(b) ? NaN : Math.max(a, b));
  class DOMRectReadOnly {
    constructor(x = 0, y = 0, width = 0, height = 0) {
      rectState.set(this, { x: toDouble(x), y: toDouble(y), width: toDouble(width), height: toDouble(height) });
    }
    static fromRect(other = undefined) {
      const init = readRectInit(other);
      return makeRect(DOMRectReadOnly.prototype, init.x, init.y, init.width, init.height);
    }
    get x() { return rc(this).x; }
    get y() { return rc(this).y; }
    get width() { return rc(this).width; }
    get height() { return rc(this).height; }
    get top() { const s = rc(this); return nanMin(s.y, s.y + s.height); }
    get right() { const s = rc(this); return nanMax(s.x, s.x + s.width); }
    get bottom() { const s = rc(this); return nanMax(s.y, s.y + s.height); }
    get left() { const s = rc(this); return nanMin(s.x, s.x + s.width); }
    toJSON() {
      return {
        x: this.x, y: this.y, width: this.width, height: this.height,
        top: this.top, right: this.right, bottom: this.bottom, left: this.left,
      };
    }
  }
  class DOMRect extends DOMRectReadOnly {
    static fromRect(other = undefined) {
      const init = readRectInit(other);
      return makeRect(DOMRect.prototype, init.x, init.y, init.width, init.height);
    }
    get x() { return rc(this).x; }
    set x(value) { rc(this).x = toDouble(value); }
    get y() { return rc(this).y; }
    set y(value) { rc(this).y = toDouble(value); }
    get width() { return rc(this).width; }
    set width(value) { rc(this).width = toDouble(value); }
    get height() { return rc(this).height; }
    set height(value) { rc(this).height = toDouble(value); }
  }

  // ---- core/html/canvas image_data.cc ----
  const imageDataState = new WeakMap();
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

  // ---- core/imagebitmap image_bitmap.cc ----
  const bitmapState = new WeakMap();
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

  // ---- core/offscreencanvas offscreen_canvas.cc ----
  const canvasState = new WeakMap();
  const cnv = (object) => {
    const state = canvasState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const wrapCanvas = (object, id) => {
    canvasState.set(object, { id, context: null });
    own(object, id);
    return object;
  };
  const CONTEXT_TYPES = ['2d', 'webgl', 'webgl2', 'bitmaprenderer', 'webgpu'];
  class OffscreenCanvas extends EventTarget {
    constructor(width, height) {
      const prefix = ctorPrefix('OffscreenCanvas');
      requiredArgs(prefix, 2, arguments.length);
      const w = enforceUnsignedLongLong(prefix, width);
      const h = enforceUnsignedLongLong(prefix, height);
      super();
      wrapCanvas(this, call(prefix, 'canvasCreate', w, h));
    }
    get width() { return call('', 'canvasSize', cnv(this).id)[0]; }
    set width(value) {
      const state = cnv(this);
      const size = call('', 'canvasSize', state.id);
      call('', 'canvasSetSize', state.id, enforceUnsignedLongLong(`Failed to set the 'width' property on 'OffscreenCanvas'`, value), size[1]);
    }
    get height() { return call('', 'canvasSize', cnv(this).id)[1]; }
    set height(value) {
      const state = cnv(this);
      const size = call('', 'canvasSize', state.id);
      call('', 'canvasSetSize', state.id, size[0], enforceUnsignedLongLong(`Failed to set the 'height' property on 'OffscreenCanvas'`, value));
    }
    // OffscreenCanvasModule::getContext (offscreen_canvas_module.cc).
    getContext(contextType, options = undefined) {
      const prefix = ex('OffscreenCanvas', 'getContext');
      requiredArgs(prefix, 1, arguments.length);
      const state = cnv(this);
      const type = enumValue(prefix, contextType, CONTEXT_TYPES, 'OffscreenRenderingContextType');
      const dictionary = options === undefined || options === null ? {} : options;
      if (!isObject(dictionary)) {
        throw new TypeError(`${prefix}: The provided value is not of type 'CanvasContextCreationAttributesModule'.`);
      }
      const alpha = dictionary.alpha === undefined ? true : !!dictionary.alpha;
      const desynchronized = !!dictionary.desynchronized;
      if (type === '2d' && !context2DPrototype) return null;
      const result = call(prefix, 'canvasGetContext', state.id, type, alpha, desynchronized);
      if (result === null) return null;
      if (state.context && state.context.id === result[0]) return state.context.object;
      const object = type === 'bitmaprenderer'
        ? Object.create(ImageBitmapRenderingContext.prototype)
        : Object.create(context2DPrototype);
      contextState.set(object, { id: result[0], canvas: this });
      own(object, result[0]);
      state.context = { id: result[0], object };
      return object;
    }
    transferToImageBitmap() {
      const prefix = ex('OffscreenCanvas', 'transferToImageBitmap');
      return wrapBitmap(call(prefix, 'canvasTransferToImageBitmap', cnv(this).id));
    }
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
    }
  }
  defineEventHandler(OffscreenCanvas.prototype, 'oncontextlost');
  defineEventHandler(OffscreenCanvas.prototype, 'oncontextrestored');

  // A CanvasImageSource argument: `[kind, id]` for an ImageBitmap or an
  // OffscreenCanvas, or null.
  const imageSource = (value) => {
    const bitmap = bitmapState.get(value);
    if (bitmap) return ['bitmap', bitmap.id];
    const canvas = canvasState.get(value);
    if (canvas) return ['canvas', canvas.id];
    return null;
  };
  const contextState = new WeakMap();
  const ctxOf = (object) => {
    const state = contextState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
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
      const data = imageDataState.get(image);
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

  // ---- DedicatedWorkerGlobalScope.requestAnimationFrame (dedicated_worker_
  // global_scope.cc, WorkerAnimationFrameProvider's
  // FrameRequestCallbackCollection) ----
  let frameCallbacks = new Map();
  let runningCallbacks = null;
  let nextFrameCallback = 0;
  function requestAnimationFrame(callback) {
    const prefix = ex('DedicatedWorkerGlobalScope', 'requestAnimationFrame');
    requiredArgs(prefix, 1, arguments.length);
    if (typeof callback !== 'function') {
      throw new TypeError(`${prefix}: The callback provided as parameter 1 is not a function.`);
    }
    const id = ++nextFrameCallback;
    frameCallbacks.set(id, callback);
    // BeginFrameProvider::RequestBeginFrame.
    C('requestFrame');
    return id;
  }
  function cancelAnimationFrame(handle) {
    requiredArgs(ex('DedicatedWorkerGlobalScope', 'cancelAnimationFrame'), 1, arguments.length);
    const id = toLong(handle);
    frameCallbacks.delete(id);
    if (runningCallbacks) runningCallbacks.delete(id);
  }
  // WorkerAnimationFrameProvider::BeginFrame: the callbacks registered
  // before this frame run with its timestamp; ones they register wait for
  // the next frame.
  N.Register('animationframe', (timestamp) => {
    runningCallbacks = frameCallbacks;
    frameCallbacks = new Map();
    for (const [id, callback] of runningCallbacks) {
      if (!runningCallbacks.has(id)) continue;
      runningCallbacks.delete(id);
      try {
        callback.call(global, timestamp);
      } catch (error) {
        reportException(error);
      }
    }
    runningCallbacks = null;
  });

  // ---- transfer (V8ScriptValueSerializer::ExtractTransferable /
  // FinalizeTransfer) and structured serialization of this part's
  // platform objects (the Window serializer's payloads) ----
  platformTransferables.extract = (item, index, list) => {
    const isBitmap = bitmapState.has(item);
    if (!isBitmap && !canvasState.has(item)) return false;
    const name = isBitmap ? 'ImageBitmap' : 'OffscreenCanvas';
    if (list.includes(item)) {
      throw new DOMException(`${name} at index ${index} is a duplicate of an earlier ${name}.`, 'DataCloneError');
    }
    list.push(item);
    return true;
  };
  platformTransferables.finalize = (list) => {
    for (const item of list) {
      const bitmap = bitmapState.get(item);
      if (bitmap) {
        C('bitmapNeuter', bitmap.id);
        continue;
      }
      const canvas = canvasState.get(item);
      if (canvas) C('canvasNeuter', canvas.id);
    }
  };
  const transferring = (object) => {
    const active = platformTransferables.active;
    return !!active && active.includes(object);
  };
  const registerCloneHooks = global.__structuredCloneHooks;
  const writer = (tag) => {
    const parts = [];
    let small = [tag.charCodeAt(0)];
    const flush = () => {
      if (small.length) parts.push(Uint8Array.from(small));
      small = [];
    };
    const uint32 = (value) => {
      const v = value >>> 0;
      small.push(v & 255, (v >>> 8) & 255, (v >>> 16) & 255, v >>> 24);
    };
    const uint64 = (value) => {
      uint32(value % 4294967296);
      uint32(Math.floor(value / 4294967296));
    };
    const view = new DataView(new ArrayBuffer(8));
    return {
      uint32,
      uint64,
      double(value) {
        view.setFloat64(0, value, true);
        for (let index = 0; index < 8; index++) small.push(view.getUint8(index));
      },
      raw(bytes) {
        uint64(bytes.byteLength);
        flush();
        parts.push(bytes);
      },
      finish() {
        flush();
        let total = 0;
        for (const part of parts) total += part.byteLength;
        const out = new Uint8Array(total);
        let offset = 0;
        for (const part of parts) {
          out.set(part, offset);
          offset += part.byteLength;
        }
        return out;
      },
    };
  };
  const reader = (bytes) => {
    let offset = 0;
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const need = (count) => {
      if (offset + count > bytes.byteLength) {
        throw new DOMException('Unable to deserialize cloned data.', 'DataCloneError');
      }
    };
    const uint32 = () => {
      need(4);
      const value = view.getUint32(offset, true);
      offset += 4;
      return value;
    };
    return {
      uint32,
      uint64() {
        const low = uint32();
        return uint32() * 4294967296 + low;
      },
      double() {
        need(8);
        const value = view.getFloat64(offset, true);
        offset += 8;
        return value;
      },
      raw() {
        const count = this.uint64();
        need(count);
        const out = bytes.slice(offset, offset + count);
        offset += count;
        return out;
      },
    };
  };
  if (typeof registerCloneHooks === 'function') {
    const RECT_TAGS = { E: DOMRect, R: DOMRectReadOnly };
    registerCloneHooks((object) => {
      const bitmap = bitmapState.get(object);
      if (bitmap) {
        return new Uint8Array(call('', 'bitmapSerialize', bitmap.id, transferring(object)));
      }
      const canvas = canvasState.get(object);
      if (canvas) {
        if (!transferring(object)) {
          throw new DOMException('An OffscreenCanvas could not be cloned because it was not transferred.', 'DataCloneError');
        }
        const [width, height, placeholder] = call('', 'canvasSerialize', canvas.id);
        const out = writer('H');
        out.uint32(width);
        out.uint32(height);
        out.uint64(placeholder);
        return out.finish();
      }
      const data = imageDataState.get(object);
      if (data) {
        const out = writer('#');
        out.uint32(data.width);
        out.uint32(data.height);
        out.raw(new Uint8Array(data.data.buffer, data.data.byteOffset, data.data.byteLength));
        return out.finish();
      }
      const rect = rectState.get(object);
      if (rect) {
        const out = writer(object instanceof DOMRect ? 'E' : 'R');
        for (const value of [rect.x, rect.y, rect.width, rect.height]) out.double(value);
        return out.finish();
      }
      return undefined;
    }, (tag, bytes) => {
      const r = reader(bytes);
      const letter = String.fromCharCode(tag);
      switch (letter) {
        case 'g':
        case 'G':
          return wrapBitmap(call('', 'bitmapDeserialize', bufferOf(bytes)));
        case 'H': {
          const width = r.uint32();
          const height = r.uint32();
          const placeholder = r.uint64();
          return wrapCanvas(Object.create(OffscreenCanvas.prototype), call('', 'canvasAdopt', width, height, placeholder));
        }
        case '#': {
          const width = r.uint32();
          const height = r.uint32();
          let data = r.raw();
          // A detached ImageData serialized no pixels.
          const pixels = data.byteLength ? new Uint8ClampedArray(data.buffer, data.byteOffset, data.byteLength) : new Uint8ClampedArray(width * height * 4);
          return makeImageData(width, height, pixels);
        }
        case 'E':
        case 'R':
          return makeRect(RECT_TAGS[letter].prototype, r.double(), r.double(), r.double(), r.double());
        default:
          return undefined;
      }
    }, 'gGH#ER', ImageBitmap.prototype, OffscreenCanvas.prototype, ImageData.prototype, DOMRectReadOnly.prototype);
  }

  // ---- the [Exposed=Worker] interfaces and members ----
  for (const [name, value] of Object.entries({
    OffscreenCanvas, ImageBitmap, ImageBitmapRenderingContext, ImageData, DOMRectReadOnly, DOMRect,
  })) {
    exposeGlobal(name, value);
  }
  defineValue(global, 'createImageBitmap', createImageBitmap, true);
  for (const [name, value] of Object.entries({ requestAnimationFrame, cancelAnimationFrame })) {
    defineValue(DedicatedWorkerGlobalScope.prototype, name, value, true);
    if (Object.getPrototypeOf(global) !== DedicatedWorkerGlobalScope.prototype) {
      defineValue(global, name, value, true);
    }
  }
