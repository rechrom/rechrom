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
(() => {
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

  // ---- core/geometry: DOMPoint(ReadOnly), DOMRect(ReadOnly), DOMQuad,
  // DOMMatrix(ReadOnly) ----
  const pointState = new WeakMap();
  const pt = (object) => {
    const state = pointState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const readPointInit = (init) => {
    const value = init === undefined || init === null ? {} : init;
    if (!isObject(value)) throw new TypeError("The provided value is not of type 'DOMPointInit'.");
    const member = (name, fallback) => (value[name] === undefined ? fallback : toDouble(value[name]));
    return { w: member('w', 1), x: member('x', 0), y: member('y', 0), z: member('z', 0) };
  };
  const makePoint = (proto, x, y, z, w) => {
    const point = Object.create(proto);
    pointState.set(point, { x, y, z, w });
    return point;
  };
  class DOMPointReadOnly {
    constructor(x = 0, y = 0, z = 0, w = 1) {
      pointState.set(this, { x: toDouble(x), y: toDouble(y), z: toDouble(z), w: toDouble(w) });
    }
    static fromPoint(other = undefined) {
      const init = readPointInit(other);
      return makePoint(this === DOMPoint ? DOMPoint.prototype : DOMPointReadOnly.prototype, init.x, init.y, init.z, init.w);
    }
    get x() { return pt(this).x; }
    get y() { return pt(this).y; }
    get z() { return pt(this).z; }
    get w() { return pt(this).w; }
    matrixTransform(matrix = undefined) {
      const state = pt(this);
      const m = matrixFromInit(ex('DOMPointReadOnly', 'matrixTransform'), matrix);
      return transformPoint(m.m, state);
    }
    toJSON() {
      const state = pt(this);
      return { x: state.x, y: state.y, z: state.z, w: state.w };
    }
  }
  class DOMPoint extends DOMPointReadOnly {
    static fromPoint(other = undefined) {
      const init = readPointInit(other);
      return makePoint(DOMPoint.prototype, init.x, init.y, init.z, init.w);
    }
    get x() { return pt(this).x; }
    set x(value) { pt(this).x = toDouble(value); }
    get y() { return pt(this).y; }
    set y(value) { pt(this).y = toDouble(value); }
    get z() { return pt(this).z; }
    set z(value) { pt(this).z = toDouble(value); }
    get w() { return pt(this).w; }
    set w(value) { pt(this).w = toDouble(value); }
  }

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

  const quadState = new WeakMap();
  const qd = (object) => {
    const state = quadState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const makeQuad = (points) => {
    const quad = Object.create(DOMQuad.prototype);
    quadState.set(quad, { points });
    return quad;
  };
  class DOMQuad {
    constructor(p1 = undefined, p2 = undefined, p3 = undefined, p4 = undefined) {
      const point = (init) => {
        const value = readPointInit(init);
        return makePoint(DOMPoint.prototype, value.x, value.y, value.z, value.w);
      };
      quadState.set(this, { points: [point(p1), point(p2), point(p3), point(p4)] });
    }
    static fromRect(other = undefined) {
      const r = readRectInit(other);
      return makeQuad([
        makePoint(DOMPoint.prototype, r.x, r.y, 0, 1),
        makePoint(DOMPoint.prototype, r.x + r.width, r.y, 0, 1),
        makePoint(DOMPoint.prototype, r.x + r.width, r.y + r.height, 0, 1),
        makePoint(DOMPoint.prototype, r.x, r.y + r.height, 0, 1),
      ]);
    }
    static fromQuad(other = undefined) {
      const value = other === undefined || other === null ? {} : other;
      const point = (init) => {
        const p = readPointInit(init);
        return makePoint(DOMPoint.prototype, p.x, p.y, p.z, p.w);
      };
      return makeQuad([point(value.p1), point(value.p2), point(value.p3), point(value.p4)]);
    }
    get p1() { return qd(this).points[0]; }
    get p2() { return qd(this).points[1]; }
    get p3() { return qd(this).points[2]; }
    get p4() { return qd(this).points[3]; }
    // DOMQuad::getBounds: the NaN-safe min / max of the four points.
    getBounds() {
      const points = qd(this).points.map(pt);
      const xs = points.map((p) => p.x);
      const ys = points.map((p) => p.y);
      const minOf = (values) => values.reduce(nanMin);
      const maxOf = (values) => values.reduce(nanMax);
      const left = minOf(xs), top = minOf(ys);
      return makeRect(DOMRect.prototype, left, top, maxOf(xs) - left, maxOf(ys) - top);
    }
    toJSON() {
      return { p1: this.p1, p2: this.p2, p3: this.p3, p4: this.p4 };
    }
  }

  // DOMMatrixReadOnly's 4x4 matrix, column-major (m11 m12 m13 m14 are the
  // first column), with its is2D flag.
  const matrixState = new WeakMap();
  const mx = (object) => {
    const state = matrixState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
  const NAMES = ['m11', 'm12', 'm13', 'm14', 'm21', 'm22', 'm23', 'm24', 'm31', 'm32', 'm33', 'm34', 'm41', 'm42', 'm43', 'm44'];
  const makeMatrix = (proto, m, is2D) => {
    const matrix = Object.create(proto);
    matrixState.set(matrix, { m: Array.from(m), is2D });
    return matrix;
  };
  const from2D = (a, b, c, d, e, f) => [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1];
  const multiply = (A, B) => {
    const out = new Array(16);
    for (let column = 0; column < 4; column++) {
      for (let row = 0; row < 4; row++) {
        let sum = 0;
        for (let k = 0; k < 4; k++) sum += A[k * 4 + row] * B[column * 4 + k];
        out[column * 4 + row] = sum;
      }
    }
    return out;
  };
  const transformPoint = (m, p) => makePoint(
    DOMPoint.prototype,
    m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12] * p.w,
    m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13] * p.w,
    m[2] * p.x + m[6] * p.y + m[10] * p.z + m[14] * p.w,
    m[3] * p.x + m[7] * p.y + m[11] * p.z + m[15] * p.w,
  );
  const DEGREE = Math.PI / 180;
  // The rotate3d() matrix about axis (x, y, z) by `degrees`.
  const rotation = (x, y, z, degrees) => {
    const length = Math.sqrt(x * x + y * y + z * z);
    if (length === 0) return IDENTITY.slice();
    x /= length;
    y /= length;
    z /= length;
    // gfx::SinCosDegrees: exact values at multiples of 90 degrees.
    let c, s;
    const quarter = Math.round(degrees / 90);
    if (Number.isFinite(degrees) && degrees === quarter * 90) {
      const turn = ((quarter % 4) + 4) % 4;
      c = [1, 0, -1, 0][turn];
      s = [0, 1, 0, -1][turn];
    } else {
      c = Math.cos(degrees * DEGREE);
      s = Math.sin(degrees * DEGREE);
    }
    const t = 1 - c;
    return [
      t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0,
      t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0,
      t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0,
      0, 0, 0, 1,
    ];
  };
  const translation = (tx, ty, tz) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, tx, ty, tz, 1];
  const scaling = (sx, sy, sz) => [sx, 0, 0, 0, 0, sy, 0, 0, 0, 0, sz, 0, 0, 0, 0, 1];
  const isZero = (value) => value === 0;
  // TransformationMatrix::Inverse (the 4x4 adjugate); a singular matrix
  // inverts to NaN everywhere.
  const invert = (m) => {
    const [a00, a01, a02, a03, a10, a11, a12, a13, a20, a21, a22, a23, a30, a31, a32, a33] = m;
    const b00 = a00 * a11 - a01 * a10, b01 = a00 * a12 - a02 * a10, b02 = a00 * a13 - a03 * a10;
    const b03 = a01 * a12 - a02 * a11, b04 = a01 * a13 - a03 * a11, b05 = a02 * a13 - a03 * a12;
    const b06 = a20 * a31 - a21 * a30, b07 = a20 * a32 - a22 * a30, b08 = a20 * a33 - a23 * a30;
    const b09 = a21 * a32 - a22 * a31, b10 = a21 * a33 - a23 * a31, b11 = a22 * a33 - a23 * a32;
    const det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
    if (!det || !Number.isFinite(det)) return null;
    const d = 1 / det;
    return [
      (a11 * b11 - a12 * b10 + a13 * b09) * d, (a02 * b10 - a01 * b11 - a03 * b09) * d,
      (a31 * b05 - a32 * b04 + a33 * b03) * d, (a22 * b04 - a21 * b05 - a23 * b03) * d,
      (a12 * b08 - a10 * b11 - a13 * b07) * d, (a00 * b11 - a02 * b08 + a03 * b07) * d,
      (a32 * b02 - a30 * b05 - a33 * b01) * d, (a20 * b05 - a22 * b02 + a23 * b01) * d,
      (a10 * b10 - a11 * b08 + a13 * b06) * d, (a01 * b08 - a00 * b10 - a03 * b06) * d,
      (a30 * b04 - a31 * b02 + a33 * b00) * d, (a21 * b02 - a20 * b04 - a23 * b00) * d,
      (a11 * b07 - a10 * b09 - a12 * b06) * d, (a00 * b09 - a01 * b07 + a02 * b06) * d,
      (a31 * b01 - a30 * b03 - a32 * b00) * d, (a20 * b03 - a21 * b01 + a22 * b00) * d,
    ];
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
  // DOMMatrixReadOnly::ValidateAndFixup over a DOMMatrixInit: the matrix
  // and whether it is 2D.
  const fixup = (prefix, init) => {
    const { value, out } = fixup2D(prefix, init);
    const third = {};
    for (const name of ['m13', 'm14', 'm23', 'm24', 'm31', 'm32', 'm33', 'm34', 'm43', 'm44']) {
      third[name] = value[name] === undefined ? (name === 'm33' || name === 'm44' ? 1 : 0) : toDouble(value[name]);
    }
    const flat = third.m13 === 0 && third.m14 === 0 && third.m23 === 0 && third.m24 === 0 && third.m31 === 0 &&
      third.m32 === 0 && third.m33 === 1 && third.m34 === 0 && third.m43 === 0 && third.m44 === 1;
    let is2D = value.is2D === undefined ? undefined : !!value.is2D;
    if (is2D === true && !flat) {
      throw new TypeError(`${prefix}: The is2D member is set to true but the input matrix is a 3d matrix.`);
    }
    if (is2D === undefined) is2D = flat;
    const all = { ...out, ...third };
    return { m: NAMES.map((name) => all[name]), is2D };
  };
  const matrixFromInit = (prefix, init) => {
    if (matrixState.has(init)) {
      const state = matrixState.get(init);
      return { m: state.m.slice(), is2D: state.is2D };
    }
    return fixup(prefix, init);
  };
  const sequenceMatrix = (prefix, values) => {
    if (values.length === 6) return { m: from2D(...values), is2D: true };
    if (values.length === 16) return { m: values, is2D: false };
    throw new TypeError(`${prefix}: The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix.`);
  };
  const STRINGS_ON_WORKERS = "DOMMatrix can't be constructed with strings on workers.";
  class DOMMatrixReadOnly {
    constructor(init = undefined) {
      const prefix = ctorPrefix(new.target === DOMMatrix ? 'DOMMatrix' : 'DOMMatrixReadOnly');
      let state;
      if (init === undefined) {
        state = { m: IDENTITY.slice(), is2D: true };
      } else if (typeof init === 'string') {
        // DOMMatrixReadOnly::CreateForSerialization: CSS transform lists
        // parse only on the main thread.
        throw new TypeError(`${prefix}: ${STRINGS_ON_WORKERS}`);
      } else if (isObject(init) && typeof init[Symbol.iterator] === 'function') {
        state = sequenceMatrix(prefix, Array.from(init, toDouble));
      } else {
        throw new TypeError(`${prefix}: The provided value is not of type '(DOMString or sequence<unrestricted double>)'.`);
      }
      matrixState.set(this, state);
    }
    static fromMatrix(other = undefined) {
      const state = matrixFromInit(ex(this.name, 'fromMatrix'), other);
      return makeMatrix(this.prototype, state.m, state.is2D);
    }
    static fromFloat32Array(array) {
      if (!(array instanceof Float32Array)) {
        throw new TypeError(`${ex(this.name, 'fromFloat32Array')}: parameter 1 is not of type 'Float32Array'.`);
      }
      const state = sequenceMatrix(ex(this.name, 'fromFloat32Array'), Array.from(array));
      return makeMatrix(this.prototype, state.m, state.is2D);
    }
    static fromFloat64Array(array) {
      if (!(array instanceof Float64Array)) {
        throw new TypeError(`${ex(this.name, 'fromFloat64Array')}: parameter 1 is not of type 'Float64Array'.`);
      }
      const state = sequenceMatrix(ex(this.name, 'fromFloat64Array'), Array.from(array));
      return makeMatrix(this.prototype, state.m, state.is2D);
    }
    get a() { return mx(this).m[0]; }
    get b() { return mx(this).m[1]; }
    get c() { return mx(this).m[4]; }
    get d() { return mx(this).m[5]; }
    get e() { return mx(this).m[12]; }
    get f() { return mx(this).m[13]; }
    get is2D() { return mx(this).is2D; }
    get isIdentity() { return mx(this).m.every((value, index) => value === IDENTITY[index]); }
    translate(tx = 0, ty = 0, tz = 0) { return copyOf(this).translateSelf(tx, ty, tz); }
    scale(scaleX = 1, scaleY = undefined, scaleZ = 1, originX = 0, originY = 0, originZ = 0) {
      return copyOf(this).scaleSelf(scaleX, scaleY, scaleZ, originX, originY, originZ);
    }
    scaleNonUniform(scaleX = 1, scaleY = 1) { return copyOf(this).scaleSelf(scaleX, scaleY, 1, 0, 0, 0); }
    scale3d(scale = 1, originX = 0, originY = 0, originZ = 0) {
      return copyOf(this).scale3dSelf(scale, originX, originY, originZ);
    }
    rotate(rotX = 0, rotY = undefined, rotZ = undefined) { return copyOf(this).rotateSelf(rotX, rotY, rotZ); }
    rotateFromVector(x = 0, y = 0) { return copyOf(this).rotateFromVectorSelf(x, y); }
    rotateAxisAngle(x = 0, y = 0, z = 0, angle = 0) { return copyOf(this).rotateAxisAngleSelf(x, y, z, angle); }
    skewX(sx = 0) { return copyOf(this).skewXSelf(sx); }
    skewY(sy = 0) { return copyOf(this).skewYSelf(sy); }
    multiply(other = undefined) { return copyOf(this).multiplySelf(other); }
    flipX() { return copyOf(this).multiplySelf(makeMatrix(DOMMatrix.prototype, scaling(-1, 1, 1), true)); }
    flipY() { return copyOf(this).multiplySelf(makeMatrix(DOMMatrix.prototype, scaling(1, -1, 1), true)); }
    inverse() { return copyOf(this).invertSelf(); }
    transformPoint(point = undefined) { return transformPoint(mx(this).m, readPointInit(point)); }
    toFloat32Array() { return Float32Array.from(mx(this).m); }
    toFloat64Array() { return Float64Array.from(mx(this).m); }
    toJSON() {
      const state = mx(this);
      const json = { a: this.a, b: this.b, c: this.c, d: this.d, e: this.e, f: this.f };
      NAMES.forEach((name, index) => { json[name] = state.m[index]; });
      json.is2D = state.is2D;
      json.isIdentity = this.isIdentity;
      return json;
    }
    toString() {
      const state = mx(this);
      if (!state.m.every(Number.isFinite)) {
        throw new DOMException(`${ex('DOMMatrixReadOnly', 'toString')}: Cannot be serialized with NaN or Infinity values.`, 'InvalidStateError');
      }
      if (state.is2D) return `matrix(${[this.a, this.b, this.c, this.d, this.e, this.f].join(', ')})`;
      return `matrix3d(${state.m.join(', ')})`;
    }
  }
  for (const [index, name] of NAMES.entries()) {
    Object.defineProperty(DOMMatrixReadOnly.prototype, name, {
      configurable: true,
      enumerable: true,
      get() { return mx(this).m[index]; },
    });
  }
  const copyOf = (matrix) => {
    const state = mx(matrix);
    return makeMatrix(DOMMatrix.prototype, state.m, state.is2D);
  };
  class DOMMatrix extends DOMMatrixReadOnly {
    multiplySelf(other = undefined) {
      const state = mx(this);
      const operand = matrixFromInit(ex('DOMMatrix', 'multiplySelf'), other);
      state.m = multiply(state.m, operand.m);
      state.is2D = state.is2D && operand.is2D;
      return this;
    }
    preMultiplySelf(other = undefined) {
      const state = mx(this);
      const operand = matrixFromInit(ex('DOMMatrix', 'preMultiplySelf'), other);
      state.m = multiply(operand.m, state.m);
      state.is2D = state.is2D && operand.is2D;
      return this;
    }
    translateSelf(tx = 0, ty = 0, tz = 0) {
      const state = mx(this);
      [tx, ty, tz] = [tx, ty, tz].map(toDouble);
      state.m = multiply(state.m, translation(tx, ty, tz));
      if (!isZero(tz)) state.is2D = false;
      return this;
    }
    scaleSelf(scaleX = 1, scaleY = undefined, scaleZ = 1, originX = 0, originY = 0, originZ = 0) {
      const state = mx(this);
      const sx = toDouble(scaleX);
      const sy = scaleY === undefined ? sx : toDouble(scaleY);
      const sz = toDouble(scaleZ);
      const [ox, oy, oz] = [originX, originY, originZ].map(toDouble);
      state.m = multiply(multiply(multiply(state.m, translation(ox, oy, oz)), scaling(sx, sy, sz)), translation(-ox, -oy, -oz));
      if (sz !== 1 || !isZero(oz)) state.is2D = false;
      return this;
    }
    scale3dSelf(scale = 1, originX = 0, originY = 0, originZ = 0) {
      return this.scaleSelf(scale, scale, scale, originX, originY, originZ);
    }
    rotateSelf(rotX = 0, rotY = undefined, rotZ = undefined) {
      const state = mx(this);
      let x = toDouble(rotX), y, z;
      if (rotY === undefined && rotZ === undefined) {
        z = x;
        x = 0;
        y = 0;
      } else {
        y = rotY === undefined ? 0 : toDouble(rotY);
        z = rotZ === undefined ? 0 : toDouble(rotZ);
      }
      if (!isZero(x) || !isZero(y)) state.is2D = false;
      let m = multiply(state.m, rotation(0, 0, 1, z));
      m = multiply(m, rotation(0, 1, 0, y));
      state.m = multiply(m, rotation(1, 0, 0, x));
      return this;
    }
    rotateFromVectorSelf(x = 0, y = 0) {
      const state = mx(this);
      const [vx, vy] = [x, y].map(toDouble);
      const angle = vx === 0 && vy === 0 ? 0 : Math.atan2(vy, vx) / DEGREE;
      state.m = multiply(state.m, rotation(0, 0, 1, angle));
      return this;
    }
    rotateAxisAngleSelf(x = 0, y = 0, z = 0, angle = 0) {
      const state = mx(this);
      const [ax, ay, az, degrees] = [x, y, z, angle].map(toDouble);
      if (!isZero(ax) || !isZero(ay)) state.is2D = false;
      state.m = multiply(state.m, rotation(ax, ay, az, degrees));
      return this;
    }
    skewXSelf(sx = 0) {
      const state = mx(this);
      state.m = multiply(state.m, from2D(1, 0, Math.tan(toDouble(sx) * DEGREE), 1, 0, 0));
      return this;
    }
    skewYSelf(sy = 0) {
      const state = mx(this);
      state.m = multiply(state.m, from2D(1, Math.tan(toDouble(sy) * DEGREE), 0, 1, 0, 0));
      return this;
    }
    invertSelf() {
      const state = mx(this);
      const inverse = invert(state.m);
      if (inverse === null) {
        state.m = new Array(16).fill(NaN);
        state.is2D = false;
      } else {
        state.m = inverse;
      }
      return this;
    }
    setMatrixValue(transformList) {
      throw new TypeError(`${ex('DOMMatrix', 'setMatrixValue')}: ${STRINGS_ON_WORKERS}`);
    }
  }
  const settable = { 0: 'a', 1: 'b', 4: 'c', 5: 'd', 12: 'e', 13: 'f' };
  const THIRD = new Set([2, 3, 6, 7, 8, 9, 11, 14]);
  for (const [index, name] of [...NAMES.entries(), ...Object.entries(settable).map(([i, n]) => [Number(i), n])]) {
    Object.defineProperty(DOMMatrix.prototype, name, {
      configurable: true,
      enumerable: true,
      get() { return mx(this).m[index]; },
      set(value) {
        const state = mx(this);
        const number = toDouble(value);
        state.m[index] = number;
        if ((THIRD.has(index) && number !== 0) || ((index === 10 || index === 15) && number !== 1)) {
          state.is2D = false;
        }
      },
    });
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
      const result = call(prefix, 'canvasGetContext', state.id, type, alpha, desynchronized);
      if (result === null) return null;
      if (state.context && state.context.id === result[0]) return state.context.object;
      const object = type === 'bitmaprenderer'
        ? Object.create(ImageBitmapRenderingContext.prototype)
        : Object.create(OffscreenCanvasRenderingContext2D.prototype);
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
  const IMAGE_SOURCE_TYPE = '(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)';

  // ---- modules/canvas/canvas2d: CanvasGradient, CanvasPattern,
  // TextMetrics, Path2D ----
  // A gradient or pattern keeps one script object while it lives (the
  // fillStyle / strokeStyle getters return it); its native id is released
  // once no script object of that id is left.
  const styleState = new WeakMap();
  const styleObjects = new Map();
  const weakRefs = typeof WeakRef === 'function';
  const derefStyle = (id) => {
    const known = styleObjects.get(id);
    return known === undefined ? undefined : weakRefs ? known.deref() : known;
  };
  const styleRegistry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((id) => {
      if (derefStyle(id)) return;
      styleObjects.delete(id);
      C('release', id);
    })
    : null;
  const wrapStyle = (proto, id) => {
    const existing = derefStyle(id);
    if (existing) return existing;
    const object = Object.create(proto);
    styleState.set(object, { id });
    styleObjects.set(id, weakRefs ? new WeakRef(object) : object);
    if (styleRegistry) styleRegistry.register(object, id);
    return object;
  };
  const styleOf = (object, proto) => {
    const state = styleState.get(object);
    if (!state || !(object instanceof proto.constructor)) throw new TypeError('Illegal invocation');
    return state;
  };
  class CanvasGradient {
    constructor() { illegalConstructor(); }
    addColorStop(offset, color) {
      const prefix = ex('CanvasGradient', 'addColorStop');
      requiredArgs(prefix, 2, arguments.length);
      const state = styleOf(this, CanvasGradient.prototype);
      call(prefix, 'gradientAddColorStop', state.id, finiteDouble(prefix, offset), String(color));
    }
  }
  class CanvasPattern {
    constructor() { illegalConstructor(); }
    setTransform(transform = undefined) {
      const prefix = ex('CanvasPattern', 'setTransform');
      const state = styleOf(this, CanvasPattern.prototype);
      const m = fixup2D(prefix, transform).out;
      call(prefix, 'patternSetTransform', state.id, m.m11, m.m12, m.m21, m.m22, m.m41, m.m42);
    }
  }
  const METRICS = [
    'width', 'actualBoundingBoxLeft', 'actualBoundingBoxRight', 'fontBoundingBoxAscent',
    'fontBoundingBoxDescent', 'actualBoundingBoxAscent', 'actualBoundingBoxDescent', 'emHeightAscent',
    'emHeightDescent', 'hangingBaseline', 'alphabeticBaseline', 'ideographicBaseline',
  ];
  const metricsState = new WeakMap();
  class TextMetrics {
    constructor() { illegalConstructor(); }
  }
  METRICS.forEach((name, index) => {
    Object.defineProperty(TextMetrics.prototype, name, {
      configurable: true,
      enumerable: true,
      get() {
        const values = metricsState.get(this);
        if (!values) throw new TypeError('Illegal invocation');
        return values[index];
      },
    });
  });

  const pathState = new WeakMap();
  const pathOf = (object) => {
    const state = pathState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  class Path2D {
    constructor(path = undefined) {
      const prefix = ctorPrefix('Path2D');
      let id;
      if (path === undefined) {
        id = call(prefix, 'pathCreate', 'none');
      } else if (pathState.has(path)) {
        id = call(prefix, 'pathCreate', 'path', pathState.get(path).id);
      } else {
        id = call(prefix, 'pathCreate', 'string', String(path));
      }
      pathState.set(this, { id });
      own(this, id);
    }
    addPath(path, transform = undefined) {
      const prefix = ex('Path2D', 'addPath');
      requiredArgs(prefix, 1, arguments.length);
      const state = pathOf(this);
      const other = pathState.get(path);
      if (!other) throw new TypeError(`${prefix}: parameter 1 is not of type 'Path2D'.`);
      const m = fixup2D(prefix, transform).out;
      call(prefix, 'pathAddPath', state.id, other.id, m.m11, m.m12, m.m21, m.m22, m.m41, m.m42);
    }
  }

  // The CanvasPath mixin (canvas_path.idl) on Path2D and the 2D context:
  // `target(object)` is the native operation and receiver id.
  const roundRectRadii = (radii) => {
    const encode = (radius) => {
      if (radius === undefined || radius === null || isObject(radius)) {
        const point = readPointInit(radius);
        return [true, point.x, point.y];
      }
      return [false, toDouble(radius), 0];
    };
    if (isObject(radii) && typeof radii[Symbol.iterator] === 'function') {
      return Array.from(radii).flatMap(encode);
    }
    return encode(radii);
  };
  const installCanvasPath = (proto, iface, target) => {
    const methods = {
      closePath: [0, () => []],
      moveTo: [2, (x, y) => [x, y].map(toDouble)],
      lineTo: [2, (x, y) => [x, y].map(toDouble)],
      quadraticCurveTo: [4, (...args) => args.slice(0, 4).map(toDouble)],
      bezierCurveTo: [6, (...args) => args.slice(0, 6).map(toDouble)],
      arcTo: [5, (...args) => args.slice(0, 5).map(toDouble)],
      rect: [4, (...args) => args.slice(0, 4).map(toDouble)],
      roundRect: [4, (x, y, w, h, radii = 0) => [...[x, y, w, h].map(toDouble), ...roundRectRadii(radii)]],
      arc: [5, (x, y, r, start, end, anticlockwise = false) =>
        [...[x, y, r, start, end].map(toDouble), !!anticlockwise]],
      ellipse: [7, (x, y, rx, ry, rotation, start, end, anticlockwise = false) =>
        [...[x, y, rx, ry, rotation, start, end].map(toDouble), !!anticlockwise]],
    };
    for (const [name, [count, convert]] of Object.entries(methods)) {
      defineValue(proto, name, {
        [name](...args) {
          const prefix = ex(iface, name);
          requiredArgs(prefix, count, args.length);
          const receiver = target(this);
          call(prefix, ...receiver, name, ...convert(...args));
        },
      }[name]);
    }
  };
  installCanvasPath(Path2D.prototype, 'Path2D', (object) => ['path', pathOf(object).id]);

  // ---- modules/canvas/offscreencanvas2d
  // OffscreenCanvasRenderingContext2D ----
  const CONTEXT = 'OffscreenCanvasRenderingContext2D';
  const contextState = new WeakMap();
  const ctxOf = (object) => {
    const state = contextState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const ctx = (object, prefix, member, ...args) => call(prefix, 'ctx', ctxOf(object).id, member, ...args);
  const WINDINGS = ['nonzero', 'evenodd'];
  const winding = (prefix, value) => (value === undefined ? 'nonzero' : enumValue(prefix, value, WINDINGS, 'CanvasFillRule'));
  const styleValue = (record) => {
    if (record === null) return null;
    if (record[0] === 'g') return wrapStyle(CanvasGradient.prototype, record[1]);
    if (record[0] === 'p') return wrapStyle(CanvasPattern.prototype, record[1]);
    return record[1];
  };
  const styleArguments = (value) => {
    const state = styleState.get(value);
    if (state && value instanceof CanvasGradient) return ['g', state.id];
    if (state && value instanceof CanvasPattern) return ['p', state.id];
    return ['c', String(value)];
  };
  class OffscreenCanvasRenderingContext2D {
    constructor() { illegalConstructor(); }
    get canvas() { return ctxOf(this).canvas; }
    // CanvasState.
    save() { ctx(this, '', 'save'); }
    restore() { ctx(this, '', 'restore'); }
    reset() { ctx(this, '', 'reset'); }
    isContextLost() { return ctx(this, '', 'isContextLost'); }
    // CanvasTransform.
    scale(x, y) {
      requiredArgs(ex(CONTEXT, 'scale'), 2, arguments.length);
      ctx(this, '', 'scale', toDouble(x), toDouble(y));
    }
    rotate(angle) {
      requiredArgs(ex(CONTEXT, 'rotate'), 1, arguments.length);
      ctx(this, '', 'rotate', toDouble(angle));
    }
    translate(x, y) {
      requiredArgs(ex(CONTEXT, 'translate'), 2, arguments.length);
      ctx(this, '', 'translate', toDouble(x), toDouble(y));
    }
    transform(a, b, c, d, e, f) {
      requiredArgs(ex(CONTEXT, 'transform'), 6, arguments.length);
      ctx(this, '', 'transform', ...[a, b, c, d, e, f].map(toDouble));
    }
    getTransform() {
      return makeMatrix(DOMMatrix.prototype, from2D(...ctx(this, '', 'getTransform')), true);
    }
    setTransform(...args) {
      const prefix = ex(CONTEXT, 'setTransform');
      ctxOf(this);
      if (args.length >= 6) {
        ctx(this, prefix, 'setTransform', ...args.slice(0, 6).map(toDouble));
        return;
      }
      if (args.length > 1) {
        throw new TypeError(`${prefix}: Valid arities are: [0, 1, 6], but ${args.length} arguments provided.`);
      }
      const m = fixup2D(prefix, args[0]).out;
      ctx(this, prefix, 'setTransform', m.m11, m.m12, m.m21, m.m22, m.m41, m.m42);
    }
    resetTransform() { ctx(this, '', 'resetTransform'); }
    // CanvasFillStrokeStyles.
    get strokeStyle() { return styleValue(ctx(this, '', 'strokeStyle')); }
    set strokeStyle(value) { ctx(this, '', 'setStrokeStyle', ...styleArguments(value)); }
    get fillStyle() { return styleValue(ctx(this, '', 'fillStyle')); }
    set fillStyle(value) { ctx(this, '', 'setFillStyle', ...styleArguments(value)); }
    createLinearGradient(x0, y0, x1, y1) {
      const prefix = ex(CONTEXT, 'createLinearGradient');
      requiredArgs(prefix, 4, arguments.length);
      const values = [x0, y0, x1, y1].map((value) => finiteDouble(prefix, value));
      return wrapStyle(CanvasGradient.prototype, ctx(this, prefix, 'createLinearGradient', ...values));
    }
    createRadialGradient(x0, y0, r0, x1, y1, r1) {
      const prefix = ex(CONTEXT, 'createRadialGradient');
      requiredArgs(prefix, 6, arguments.length);
      const values = [x0, y0, r0, x1, y1, r1].map((value) => finiteDouble(prefix, value));
      return wrapStyle(CanvasGradient.prototype, ctx(this, prefix, 'createRadialGradient', ...values));
    }
    createConicGradient(startAngle, x, y) {
      const prefix = ex(CONTEXT, 'createConicGradient');
      requiredArgs(prefix, 3, arguments.length);
      const values = [startAngle, x, y].map((value) => finiteDouble(prefix, value));
      return wrapStyle(CanvasGradient.prototype, ctx(this, prefix, 'createConicGradient', ...values));
    }
    createPattern(image, repetition) {
      const prefix = ex(CONTEXT, 'createPattern');
      requiredArgs(prefix, 2, arguments.length);
      const source = imageSource(image);
      if (!source) throw new TypeError(`${prefix}: The provided value is not of type '${IMAGE_SOURCE_TYPE}'.`);
      const id = ctx(this, prefix, 'createPattern', ...source, repetition === null ? '' : String(repetition));
      return id === null ? null : wrapStyle(CanvasPattern.prototype, id);
    }
    // CanvasRect.
    clearRect(x, y, w, h) {
      requiredArgs(ex(CONTEXT, 'clearRect'), 4, arguments.length);
      ctx(this, '', 'clearRect', ...[x, y, w, h].map(toDouble));
    }
    fillRect(x, y, w, h) {
      requiredArgs(ex(CONTEXT, 'fillRect'), 4, arguments.length);
      ctx(this, '', 'fillRect', ...[x, y, w, h].map(toDouble));
    }
    strokeRect(x, y, w, h) {
      requiredArgs(ex(CONTEXT, 'strokeRect'), 4, arguments.length);
      ctx(this, '', 'strokeRect', ...[x, y, w, h].map(toDouble));
    }
    // CanvasDrawPath.
    beginPath() { ctx(this, '', 'beginPath'); }
    fill(pathOrWinding = undefined, fillRule = undefined) {
      const prefix = ex(CONTEXT, 'fill');
      const path = pathState.get(pathOrWinding);
      if (path) {
        ctx(this, prefix, 'fillPath', path.id, winding(prefix, fillRule));
      } else {
        ctx(this, prefix, 'fill', winding(prefix, pathOrWinding));
      }
    }
    stroke(path = undefined) {
      const prefix = ex(CONTEXT, 'stroke');
      if (path === undefined) {
        ctx(this, prefix, 'stroke');
        return;
      }
      const state = pathState.get(path);
      if (!state) throw new TypeError(`${prefix}: parameter 1 is not of type 'Path2D'.`);
      ctx(this, prefix, 'strokePath', state.id);
    }
    clip(pathOrWinding = undefined, fillRule = undefined) {
      const prefix = ex(CONTEXT, 'clip');
      const path = pathState.get(pathOrWinding);
      if (path) {
        ctx(this, prefix, 'clipPath', path.id, winding(prefix, fillRule));
      } else {
        ctx(this, prefix, 'clip', winding(prefix, pathOrWinding));
      }
    }
    isPointInPath(...args) {
      const prefix = ex(CONTEXT, 'isPointInPath');
      requiredArgs(prefix, 2, args.length);
      const path = pathState.get(args[0]);
      if (path) {
        requiredArgs(prefix, 3, args.length);
        return ctx(this, prefix, 'isPointInPathWith', path.id, toDouble(args[1]), toDouble(args[2]), winding(prefix, args[3]));
      }
      return ctx(this, prefix, 'isPointInPath', toDouble(args[0]), toDouble(args[1]), winding(prefix, args[2]));
    }
    isPointInStroke(...args) {
      const prefix = ex(CONTEXT, 'isPointInStroke');
      requiredArgs(prefix, 2, args.length);
      const path = pathState.get(args[0]);
      if (path) {
        requiredArgs(prefix, 3, args.length);
        return ctx(this, prefix, 'isPointInStrokeWith', path.id, toDouble(args[1]), toDouble(args[2]));
      }
      return ctx(this, prefix, 'isPointInStroke', toDouble(args[0]), toDouble(args[1]));
    }
    // CanvasText.
    fillText(text, x, y, maxWidth = undefined) {
      requiredArgs(ex(CONTEXT, 'fillText'), 3, arguments.length);
      ctx(this, '', 'fillText', String(text), toDouble(x), toDouble(y), maxWidth !== undefined, toDouble(maxWidth));
    }
    strokeText(text, x, y, maxWidth = undefined) {
      requiredArgs(ex(CONTEXT, 'strokeText'), 3, arguments.length);
      ctx(this, '', 'strokeText', String(text), toDouble(x), toDouble(y), maxWidth !== undefined, toDouble(maxWidth));
    }
    measureText(text) {
      requiredArgs(ex(CONTEXT, 'measureText'), 1, arguments.length);
      const metrics = Object.create(TextMetrics.prototype);
      metricsState.set(metrics, ctx(this, '', 'measureText', String(text)));
      return metrics;
    }
    // CanvasDrawImage.
    drawImage(image, ...numbers) {
      const prefix = ex(CONTEXT, 'drawImage');
      const count = numbers.length + (arguments.length > 0 ? 1 : 0);
      if (count !== 3 && count !== 5 && count !== 9) {
        if (count < 3) requiredArgs(prefix, 3, count);
        throw new TypeError(`${prefix}: Valid arities are: [3, 5, 9], but ${count} arguments provided.`);
      }
      const source = imageSource(image);
      if (!source) throw new TypeError(`${prefix}: The provided value is not of type '${IMAGE_SOURCE_TYPE}'.`);
      ctx(this, prefix, 'drawImage', ...source, count, ...numbers.map(toDouble));
    }
    // CanvasImageData.
    createImageData(...args) {
      const prefix = ex(CONTEXT, 'createImageData');
      requiredArgs(prefix, 1, args.length);
      const other = imageDataState.get(args[0]);
      if (other) return makeImageData(other.width, other.height, allocatePixels(prefix, other.width, other.height));
      if (args.length < 2) throw new TypeError(`${prefix}: parameter 1 is not of type 'ImageData'.`);
      ctxOf(this);
      const sw = enforceLong(prefix, args[0]);
      const sh = enforceLong(prefix, args[1]);
      if (sw === 0 || sh === 0) {
        throw new DOMException(`${prefix}: The source ${sw === 0 ? 'width' : 'height'} is 0.`, 'IndexSizeError');
      }
      const width = Math.abs(sw), height = Math.abs(sh);
      return makeImageData(width, height, allocatePixels(prefix, width, height));
    }
    getImageData(sx, sy, sw, sh, settings = undefined) {
      const prefix = ex(CONTEXT, 'getImageData');
      requiredArgs(prefix, 4, arguments.length);
      const values = [sx, sy, sw, sh].map((value) => enforceLong(prefix, value));
      const [width, height, bytes] = ctx(this, prefix, 'getImageData', ...values);
      return makeImageData(width, height, new Uint8ClampedArray(bytes));
    }
    putImageData(imagedata, dx, dy, ...dirty) {
      const prefix = ex(CONTEXT, 'putImageData');
      requiredArgs(prefix, 3, arguments.length);
      const data = imageDataState.get(imagedata);
      if (!data) throw new TypeError(`${prefix}: parameter 1 is not of type 'ImageData'.`);
      if (arguments.length !== 3 && arguments.length !== 7) {
        throw new TypeError(`${prefix}: Valid arities are: [3, 7], but ${arguments.length} arguments provided.`);
      }
      const x = enforceLong(prefix, dx), y = enforceLong(prefix, dy);
      const rect = dirty.length === 4 ? dirty.map((value) => enforceLong(prefix, value)) : [0, 0, 0, 0];
      ctx(this, prefix, 'putImageData', data.width, data.height, bufferOf(data.data).slice(0), x, y, dirty.length === 4, ...rect);
    }
    // CanvasPathDrawingStyles.
    setLineDash(segments) {
      const prefix = ex(CONTEXT, 'setLineDash');
      requiredArgs(prefix, 1, arguments.length);
      if (!isObject(segments) || typeof segments[Symbol.iterator] !== 'function') {
        throw new TypeError(`${prefix}: The provided value cannot be converted to a sequence.`);
      }
      ctx(this, prefix, 'setLineDash', ...Array.from(segments, toDouble));
    }
    getLineDash() { return ctx(this, '', 'getLineDash'); }
  }
  // The attributes: a native getter and a converted setter each.
  const attributes = {
    globalAlpha: toDouble, globalCompositeOperation: String, imageSmoothingEnabled: (value) => !!value,
    imageSmoothingQuality: String, filter: String, shadowOffsetX: toDouble, shadowOffsetY: toDouble,
    shadowBlur: toDouble, shadowColor: String, lineWidth: toDouble, lineCap: String, lineJoin: String,
    miterLimit: toDouble, lineDashOffset: toDouble, font: String, textAlign: String, textBaseline: String,
    direction: String,
  };
  for (const [name, convert] of Object.entries(attributes)) {
    const setter = 'set' + name[0].toUpperCase() + name.slice(1);
    Object.defineProperty(OffscreenCanvasRenderingContext2D.prototype, name, {
      configurable: true,
      enumerable: true,
      get() { return ctx(this, '', name); },
      set(value) { ctx(this, '', setter, convert(value)); },
    });
  }
  installCanvasPath(OffscreenCanvasRenderingContext2D.prototype, CONTEXT, (object) => ['ctx', ctxOf(object).id]);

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
  if (typeof registerCloneHooks === 'function') {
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
    const POINT_TAGS = { Q: DOMPoint, W: DOMPointReadOnly };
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
      const point = pointState.get(object);
      if (point) {
        const out = writer(object instanceof DOMPoint ? 'Q' : 'W');
        for (const value of [point.x, point.y, point.z, point.w]) out.double(value);
        return out.finish();
      }
      const rect = rectState.get(object);
      if (rect) {
        const out = writer(object instanceof DOMRect ? 'E' : 'R');
        for (const value of [rect.x, rect.y, rect.width, rect.height]) out.double(value);
        return out.finish();
      }
      const quad = quadState.get(object);
      if (quad) {
        const out = writer('T');
        for (const p of quad.points.map(pt)) for (const value of [p.x, p.y, p.z, p.w]) out.double(value);
        return out.finish();
      }
      const matrix = matrixState.get(object);
      if (matrix) {
        const writable = object instanceof DOMMatrix;
        if (matrix.is2D) {
          const out = writer(writable ? 'I' : 'O');
          for (const index of [0, 1, 4, 5, 12, 13]) out.double(matrix.m[index]);
          return out.finish();
        }
        const out = writer(writable ? 'Y' : 'U');
        for (const value of matrix.m) out.double(value);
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
        case 'Q':
        case 'W':
          return makePoint(POINT_TAGS[letter].prototype, r.double(), r.double(), r.double(), r.double());
        case 'E':
        case 'R':
          return makeRect(RECT_TAGS[letter].prototype, r.double(), r.double(), r.double(), r.double());
        case 'T': {
          const points = [];
          for (let index = 0; index < 4; index++) {
            points.push(makePoint(DOMPoint.prototype, r.double(), r.double(), r.double(), r.double()));
          }
          return makeQuad(points);
        }
        case 'I':
        case 'O': {
          const values = [];
          for (let index = 0; index < 6; index++) values.push(r.double());
          return makeMatrix(letter === 'I' ? DOMMatrix.prototype : DOMMatrixReadOnly.prototype, from2D(...values), true);
        }
        case 'Y':
        case 'U': {
          const values = [];
          for (let index = 0; index < 16; index++) values.push(r.double());
          return makeMatrix(letter === 'Y' ? DOMMatrix.prototype : DOMMatrixReadOnly.prototype, values, false);
        }
        default:
          return undefined;
      }
    }, 'gGH#QWERTYUIO', ImageBitmap.prototype, OffscreenCanvas.prototype, ImageData.prototype,
    DOMPointReadOnly.prototype, DOMRectReadOnly.prototype, DOMQuad.prototype, DOMMatrixReadOnly.prototype);
  }

  // ---- the [Exposed=Worker] interfaces and members ----
  for (const [name, value] of Object.entries({
    OffscreenCanvas, OffscreenCanvasRenderingContext2D, ImageBitmap, ImageBitmapRenderingContext, ImageData,
    Path2D, CanvasGradient, CanvasPattern, TextMetrics, DOMMatrixReadOnly, DOMMatrix, DOMPointReadOnly, DOMPoint,
    DOMRectReadOnly, DOMRect, DOMQuad,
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
})();
