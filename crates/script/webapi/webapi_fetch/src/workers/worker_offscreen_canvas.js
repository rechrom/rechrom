  // Optional worker bindings in the worker_canvas.js scope.
  // ---- core/offscreencanvas offscreen_canvas.cc ----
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
  }
  defineEventHandler(OffscreenCanvas.prototype, 'oncontextlost');
  defineEventHandler(OffscreenCanvas.prototype, 'oncontextrestored');
