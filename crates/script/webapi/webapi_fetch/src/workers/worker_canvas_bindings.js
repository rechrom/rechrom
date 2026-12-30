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
    const isBitmap = bitmapState?.has(item);
    if (!isBitmap && !canvasState?.has(item)) return false;
    const name = isBitmap ? 'ImageBitmap' : 'OffscreenCanvas';
    if (list.includes(item)) {
      throw new DOMException(`${name} at index ${index} is a duplicate of an earlier ${name}.`, 'DataCloneError');
    }
    list.push(item);
    return true;
  };
  platformTransferables.finalize = (list) => {
    for (const item of list) {
      const bitmap = bitmapState?.get(item);
      if (bitmap) {
        C('bitmapNeuter', bitmap.id);
        continue;
      }
      const canvas = canvasState?.get(item);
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
    let tags = 'ER';
    const prototypes = [DOMRectReadOnly.prototype];
    if (hasImageBitmap) { tags += 'gG'; prototypes.push(ImageBitmap.prototype); }
    if (hasOffscreen) { tags += 'H'; prototypes.push(OffscreenCanvas.prototype); }
    if (hasImageData) { tags += '#'; prototypes.push(ImageData.prototype); }
    registerCloneHooks((object) => {
      const bitmap = bitmapState?.get(object);
      if (bitmap) {
        return new Uint8Array(call('', 'bitmapSerialize', bitmap.id, transferring(object)));
      }
      const canvas = canvasState?.get(object);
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
      const data = imageDataState?.get(object);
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
          if (!hasImageBitmap) return undefined;
          return wrapBitmap(call('', 'bitmapDeserialize', bufferOf(bytes)));
        case 'H': {
          if (!hasOffscreen) return undefined;
          const width = r.uint32();
          const height = r.uint32();
          const placeholder = r.uint64();
          return wrapCanvas(Object.create(OffscreenCanvas.prototype), call('', 'canvasAdopt', width, height, placeholder));
        }
        case '#': {
          if (!hasImageData) return undefined;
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
    }, tags, ...prototypes);
  }

  // ---- the [Exposed=Worker] interfaces and members ----
  const interfaces = { DOMRectReadOnly, DOMRect };
  if (hasOffscreen) interfaces.OffscreenCanvas = OffscreenCanvas;
  if (hasImageBitmap) Object.assign(interfaces, { ImageBitmap, ImageBitmapRenderingContext });
  if (hasImageData) interfaces.ImageData = ImageData;
  for (const [name, value] of Object.entries(interfaces)) exposeGlobal(name, value);
  if (hasImageBitmap) defineValue(global, 'createImageBitmap', createImageBitmap, true);
  for (const [name, value] of Object.entries({ requestAnimationFrame, cancelAnimationFrame })) {
    defineValue(DedicatedWorkerGlobalScope.prototype, name, value, true);
    if (Object.getPrototypeOf(global) !== DedicatedWorkerGlobalScope.prototype) {
      defineValue(global, name, value, true);
    }
  }
