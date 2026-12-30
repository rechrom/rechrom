  // Optional Canvas2D in the worker_canvas.js scope.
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
      const values = ctx(this, '', 'getTransform');
      if (makeTransform) return makeTransform(values);
      // Match the Window's matrix record when DOMMatrix is unavailable.
      const [a, b, c, d, e, f] = values;
      return {
        a, b, c, d, e, f,
        m11: a, m12: b, m13: 0, m14: 0, m21: c, m22: d, m23: 0, m24: 0,
        m31: 0, m32: 0, m33: 1, m34: 0, m41: e, m42: f, m43: 0, m44: 1,
        is2D: true, isIdentity: a === 1 && b === 0 && c === 0 && d === 1 && e === 0 && f === 0,
      };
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

  context2DPrototype = OffscreenCanvasRenderingContext2D.prototype;
  for (const [name, value] of Object.entries({
    ...(hasOffscreen ? { OffscreenCanvasRenderingContext2D } : {}),
    Path2D, CanvasGradient, CanvasPattern, TextMetrics,
  })) {
    exposeGlobal(name, value);
  }
