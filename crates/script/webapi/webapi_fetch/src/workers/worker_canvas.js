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

  // Shared source lookup and transfer hooks need only the installed stores.
  const imageDataState = hasImageData ? new WeakMap() : null;
  const bitmapState = hasImageBitmap ? new WeakMap() : null;
  const canvasState = hasOffscreen ? new WeakMap() : null;

  // A CanvasImageSource argument: `[kind, id]` for an ImageBitmap or an
  // OffscreenCanvas, or null.
  const imageSource = (value) => {
    const bitmap = bitmapState?.get(value);
    if (bitmap) return ['bitmap', bitmap.id];
    const canvas = canvasState?.get(value);
    if (canvas) return ['canvas', canvas.id];
    return null;
  };
  const contextState = new WeakMap();
  const ctxOf = (object) => {
    const state = contextState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
