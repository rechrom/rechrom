// Blink modules/webaudio at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15: the
// interfaces of base_audio_context.idl, audio_context.idl,
// offline_audio_context.idl, audio_node.idl and every *_node.idl,
// audio_param.idl, audio_buffer.idl, periodic_wave.idl, audio_listener.idl,
// offline_audio_completion_event.idl and audio_worklet.idl, over the
// `webaudio` engine (`webapi_webaudio::WindowWebAudio`).
//
// The expression is an installer: (global, native). `native(operation,
// ...arguments)` runs one engine operation synchronously and returns its
// value, or a record {__webAudioError, message} this file throws as the
// named DOMException. Render-thread results come back through the
// dispatcher installed with native('install', dispatch), called in a task
// of the Window's event loop (statechange, ended, complete, promise
// settlements).
//
// Not bound: AudioWorklet modules (addModule rejects NotSupportedError and
// AudioWorkletNode cannot be constructed), MediaElementAudioSourceNode and
// the MediaStream nodes (NotSupportedError), setSinkId to a device other
// than the default, renderSizeHint; ScriptProcessorNode never fires
// audioprocess. An AudioBuffer's contents are acquired when it is assigned
// to a source or convolver (later writes to its channel data are not heard).
(function installWebAudio(global, native) {
  'use strict';
  if (typeof native !== 'function') return;
  // The exceptions these bindings and the engine raise (Blink's
  // ExceptionState), as opposed to an author exception thrown while an
  // argument converts, which propagates unchanged. Every `new TypeError`,
  // `new RangeError` and `new DOMExceptionClass` below creates one.
  const NativeDOMException = global.DOMException;
  // The realm's intrinsics (the names are shadowed below).
  const NativeTypeError = globalThis.TypeError;
  const NativeRangeError = globalThis.RangeError;
  const ownErrors = new WeakSet();
  const markOwn = (error) => { ownErrors.add(error); return error; };
  const DOMExceptionClass = function DOMException(message, name) {
    return markOwn(new NativeDOMException(message, name));
  };
  const TypeError = function TypeError(message) { return markOwn(new NativeTypeError(message)); };
  const RangeError = function RangeError(message) { return markOwn(new NativeRangeError(message)); };
  // ExceptionState's context prefix ("Failed to construct 'I': ", "Failed
  // to execute 'op' on 'I': ", "Failed to set the 'a' property on 'I': ",
  // "Failed to read the 'a' property from 'I': "), added once, by the
  // outermost binding the exception leaves.
  const withContext = (error, prefix) => {
    if (!ownErrors.has(error) || typeof error.message !== 'string' || error.message.startsWith('Failed to ')) {
      return error;
    }
    const message = prefix + error.message;
    if (error instanceof NativeTypeError) return markOwn(new NativeTypeError(message));
    if (error instanceof NativeRangeError) return markOwn(new NativeRangeError(message));
    return markOwn(new NativeDOMException(message, error.name));
  };
  const EventTargetClass = global.EventTarget;
  const EventClass = global.Event;
  if (typeof EventTargetClass !== 'function' || typeof EventClass !== 'function') return;
  const PromiseClass = Promise;
  const NEW = Symbol('webaudio construct');
  const state = new WeakMap();

  const makeError = (name, message) => {
    if (name === 'TypeError') return new TypeError(message);
    if (name === 'RangeError') return new RangeError(message);
    return new DOMExceptionClass(message, name);
  };
  const raise = (result) => {
    if (result !== null && typeof result === 'object' && !Array.isArray(result) &&
        Object.prototype.hasOwnProperty.call(result, '__webAudioError')) {
      throw makeError(result.__webAudioError, result.message);
    }
    return result;
  };
  const call = (...args) => raise(native(...args));
  const own = (object, brand) => {
    const record = object !== null && (typeof object === 'object' || typeof object === 'function') ? state.get(object) : undefined;
    if (!record || (brand && !record[brand])) throw new TypeError('Illegal invocation');
    return record;
  };

  // ---- IDL conversions ----
  const toNumber = (value) => Number(value);
  const finite = (value, what) => {
    const number = toNumber(value);
    if (!Number.isFinite(number)) throw new TypeError(`The provided ${what || 'float'} value is non-finite.`);
    return number;
  };
  const toFloat = (value) => Math.fround(finite(value, 'float'));
  const toDouble = (value) => finite(value, 'double');
  const toUint32 = (value) => {
    const number = toNumber(value);
    if (!Number.isFinite(number)) return 0;
    return (number < 0 ? Math.ceil(number) : Math.floor(number)) >>> 0;
  };
  const enforceUint32 = (value, what) => {
    const number = toNumber(value);
    if (!Number.isFinite(number) || number < 0 || number > 4294967295) {
      throw new TypeError(`Value is outside the 'unsigned long' value range${what ? ` (${what})` : ''}.`);
    }
    return Math.floor(number);
  };
  const dictionary = (value, name) => {
    if (value === undefined || value === null) return {};
    if (typeof value !== 'object' && typeof value !== 'function') {
      throw new TypeError(`The provided value is not of type '${name}'.`);
    }
    return value;
  };
  const isView = ArrayBuffer.isView;
  const asFloat32 = (value, what) => {
    if (value instanceof Float32Array) return value;
    throw new TypeError(`parameter ${what} is not of type 'Float32Array'.`);
  };
  const floatSequence = (value, what) => {
    if (value === null || value === undefined || typeof value[Symbol.iterator] !== 'function') {
      throw new TypeError(`The provided value cannot be converted to a sequence (${what}).`);
    }
    const out = [];
    for (const item of value) out.push(toFloat(item));
    return Float32Array.from(out);
  };
  const doubleSequence = (value, what) => {
    if (value === null || value === undefined || typeof value[Symbol.iterator] !== 'function') {
      throw new TypeError(`The provided value cannot be converted to a sequence (${what}).`);
    }
    const out = [];
    for (const item of value) out.push(toDouble(item));
    return Float64Array.from(out);
  };
  const bytesOf = (view) => {
    if (view.byteOffset === 0 && view.byteLength === view.buffer.byteLength) return view.buffer;
    return view.buffer.slice(view.byteOffset, view.byteOffset + view.byteLength);
  };
  const enumValue = (value, values, type) => {
    const text = String(value);
    if (!values.includes(text)) throw new TypeError(`The provided value '${text}' is not a valid enum value of type ${type}.`);
    return text;
  };
  const activation = () => {
    try {
      const userActivation = global.navigator && global.navigator.userActivation;
      return !!(userActivation && userActivation.hasBeenActive);
    } catch (_) {
      return false;
    }
  };
  const define = (target, name, value) => Object.defineProperty(target, name, {
    value, writable: true, configurable: true, enumerable: false,
  });
  const brand = (cls, name) => Object.defineProperty(cls.prototype, Symbol.toStringTag, {
    value: name, configurable: true,
  });

  // ---- events and promises ----
  const fire = (target, event) => {
    try { target.dispatchEvent(event); } catch (_) {}
  };
  // EventHandler attributes: one listener per type calling the current
  // handler.
  const handlerAttribute = (cls, name) => {
    const type = name.slice(2);
    Object.defineProperty(cls.prototype, name, {
      get() {
        const record = own(this);
        return (record.handlers && record.handlers[type]) || null;
      },
      set(value) {
        const record = own(this);
        if (!record.handlers) record.handlers = Object.create(null);
        const handler = typeof value === 'function' || (value !== null && typeof value === 'object') ? value : null;
        if (!record.handlers[`${type}:installed`] && handler) {
          record.handlers[`${type}:installed`] = true;
          const target = this;
          EventTargetClass.prototype.addEventListener.call(this, type, function (event) {
            const current = record.handlers[type];
            if (typeof current === 'function') return current.call(target, event);
            return undefined;
          });
        }
        record.handlers[type] = handler;
      },
      configurable: true,
      enumerable: true,
    });
  };

  let nextPromise = 1;
  const pending = new Map();
  const newPromise = (extra) => {
    let resolve;
    let reject;
    const promise = new PromiseClass((a, b) => { resolve = a; reject = b; });
    const id = nextPromise++;
    pending.set(id, Object.assign({ resolve, reject }, extra || {}));
    return [id, promise];
  };
  const settleAll = (events) => {
    if (Array.isArray(events)) for (const event of events) dispatch(...event);
  };

  const contexts = new Map();
  const playing = new Map();
  const releaseRegistry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((held) => { try { native('release', held[0], held[1]); } catch (_) {} })
    : null;

  function dispatch(kind, ...args) {
    switch (kind) {
      case 'resolve': {
        const record = pending.get(args[0]);
        if (record) { pending.delete(args[0]); record.resolve(args[1]); }
        break;
      }
      case 'reject': {
        const record = pending.get(args[0]);
        if (record) {
          pending.delete(args[0]);
          const error = makeError(args[1], args[2]);
          if (typeof record.error === 'function') {
            try { record.error.call(undefined, error); } catch (e) { reportError(e); }
          }
          record.reject(error);
        }
        break;
      }
      case 'statechange': {
        const context = contexts.get(args[0]);
        if (context) fire(context, new EventClass('statechange'));
        break;
      }
      case 'ended': {
        const key = `${args[0]}:${args[1]}`;
        const node = playing.get(key);
        if (node) { playing.delete(key); fire(node, new EventClass('ended')); }
        break;
      }
      case 'complete': {
        const [contextId, promiseId, sampleRate, length, ...channels] = args;
        const buffer = bufferFromChannels(channels, length, sampleRate);
        const context = contexts.get(contextId);
        if (context) {
          own(context).rendered = buffer;
          fire(context, new OfflineAudioCompletionEvent('complete', { renderedBuffer: buffer }));
        }
        const record = pending.get(promiseId);
        if (record) { pending.delete(promiseId); record.resolve(buffer); }
        break;
      }
      case 'decoded': {
        const [promiseId, sampleRate, length, ...channels] = args;
        const buffer = bufferFromChannels(channels, length, sampleRate);
        const record = pending.get(promiseId);
        if (record) {
          pending.delete(promiseId);
          if (typeof record.success === 'function') {
            try { record.success.call(undefined, buffer); } catch (e) { reportError(e); }
          }
          record.resolve(buffer);
        }
        break;
      }
      default:
        break;
    }
  }
  const reportError = (error) => {
    try { if (typeof global.reportError === 'function') global.reportError(error); } catch (_) {}
  };
  native('install', dispatch);

  // ---- AudioBuffer ----
  const bufferRecord = (buffer) => own(buffer, 'isBuffer');
  const bufferFromChannels = (channels, length, sampleRate) => {
    const buffer = Object.create(AudioBuffer.prototype);
    state.set(buffer, {
      isBuffer: true,
      sampleRate,
      length,
      channels: channels.map((bytes) => new Float32Array(bytes)),
    });
    return buffer;
  };
  // The contents a source or convolver acquires: (sampleRate, channels...).
  const bufferArguments = (buffer) => {
    const record = bufferRecord(buffer);
    return [record.sampleRate, ...record.channels.map((channel) => bytesOf(channel))];
  };

  class AudioBuffer {
    constructor(options) {
      if (new.target === undefined) throw new TypeError("Failed to construct 'AudioBuffer': Please use the 'new' operator.");
      if (options === undefined || options === null || typeof options !== 'object') {
        throw new TypeError("Failed to construct 'AudioBuffer': 1 argument required, but only 0 present.");
      }
      const numberOfChannels = options.numberOfChannels === undefined ? 1 : enforceUint32(options.numberOfChannels);
      if (options.length === undefined) throw new TypeError("Failed to construct 'AudioBuffer': required member length is undefined.");
      const length = enforceUint32(options.length);
      if (options.sampleRate === undefined) throw new TypeError("Failed to construct 'AudioBuffer': required member sampleRate is undefined.");
      const sampleRate = toFloat(options.sampleRate);
      validateBuffer(numberOfChannels, length, sampleRate);
      const channels = [];
      for (let i = 0; i < numberOfChannels; i++) channels.push(new Float32Array(length));
      state.set(this, { isBuffer: true, sampleRate, length, channels });
    }
    get sampleRate() { return bufferRecord(this).sampleRate; }
    get length() { return bufferRecord(this).length; }
    get duration() { const r = bufferRecord(this); return r.length / r.sampleRate; }
    get numberOfChannels() { return bufferRecord(this).channels.length; }
    getChannelData(channel) {
      const record = bufferRecord(this);
      const index = toUint32(channel);
      if (index >= record.channels.length) {
        throw new DOMExceptionClass(`channel index (${index}) exceeds number of channels (${record.channels.length})`, 'IndexSizeError');
      }
      return record.channels[index];
    }
    copyFromChannel(destination, channelNumber, bufferOffset = 0) {
      const record = bufferRecord(this);
      const target = asFloat32(destination, 1);
      const channel = toUint32(channelNumber);
      const offset = toUint32(bufferOffset);
      if (channel >= record.channels.length) {
        throw new DOMExceptionClass(`The channelNumber provided (${channel}) is outside the range [0, ${record.channels.length - 1}].`, 'IndexSizeError');
      }
      const source = record.channels[channel];
      if (offset >= source.length) return;
      const count = Math.min(target.length, source.length - offset);
      target.set(source.subarray(offset, offset + count));
    }
    copyToChannel(source, channelNumber, bufferOffset = 0) {
      const record = bufferRecord(this);
      const from = asFloat32(source, 1);
      const channel = toUint32(channelNumber);
      const offset = toUint32(bufferOffset);
      if (channel >= record.channels.length) {
        throw new DOMExceptionClass(`The channelNumber provided (${channel}) is outside the range [0, ${record.channels.length - 1}].`, 'IndexSizeError');
      }
      const target = record.channels[channel];
      if (offset >= target.length) return;
      const count = Math.min(from.length, target.length - offset);
      target.set(from.subarray(0, count), offset);
    }
  }
  const validateBuffer = (numberOfChannels, length, sampleRate) => {
    if (numberOfChannels < 1 || numberOfChannels > 32) {
      throw new DOMExceptionClass(`The number of channels provided (${numberOfChannels}) is outside the range [1, 32].`, 'NotSupportedError');
    }
    if (length < 1) {
      throw new DOMExceptionClass(`The number of frames provided (${length}) is less than or equal to the minimum bound (0).`, 'NotSupportedError');
    }
    if (!(sampleRate >= 3000 && sampleRate <= 768000)) {
      throw new DOMExceptionClass(`The sample rate provided (${sampleRate}) is outside the range [3000, 768000].`, 'NotSupportedError');
    }
  };
  brand(AudioBuffer, 'AudioBuffer');

  // ---- AudioParam ----
  class AudioParam {
    constructor() { throw new TypeError('Illegal constructor'); }
    get value() { const r = own(this, 'isParam'); return call('paramValue', r.context, r.node, r.index); }
    set value(value) { const r = own(this, 'isParam'); call('setParamValue', r.context, r.node, r.index, toFloat(value)); }
    get automationRate() { const r = own(this, 'isParam'); return call('automationRate', r.context, r.node, r.index); }
    set automationRate(value) {
      const r = own(this, 'isParam');
      const text = String(value);
      if (text !== 'a-rate' && text !== 'k-rate') return;
      call('automationRate', r.context, r.node, r.index, text);
    }
    get defaultValue() { return own(this, 'isParam').defaultValue; }
    get minValue() { return own(this, 'isParam').minValue; }
    get maxValue() { return own(this, 'isParam').maxValue; }
    setValueAtTime(value, startTime) {
      const r = own(this, 'isParam');
      call('automate', r.context, r.node, r.index, 'setValueAtTime', toFloat(value), toDouble(startTime));
      return this;
    }
    linearRampToValueAtTime(value, endTime) {
      const r = own(this, 'isParam');
      call('automate', r.context, r.node, r.index, 'linearRampToValueAtTime', toFloat(value), toDouble(endTime));
      return this;
    }
    exponentialRampToValueAtTime(value, endTime) {
      const r = own(this, 'isParam');
      call('automate', r.context, r.node, r.index, 'exponentialRampToValueAtTime', toFloat(value), toDouble(endTime));
      return this;
    }
    setTargetAtTime(target, startTime, timeConstant) {
      const r = own(this, 'isParam');
      call('automate', r.context, r.node, r.index, 'setTargetAtTime', toFloat(target), toDouble(startTime), toFloat(timeConstant));
      return this;
    }
    setValueCurveAtTime(values, startTime, duration) {
      const r = own(this, 'isParam');
      const curve = floatSequence(values, 'values');
      call('automate', r.context, r.node, r.index, 'setValueCurveAtTime', bytesOf(curve), toDouble(startTime), toDouble(duration));
      return this;
    }
    cancelScheduledValues(cancelTime) {
      const r = own(this, 'isParam');
      call('automate', r.context, r.node, r.index, 'cancelScheduledValues', toDouble(cancelTime));
      return this;
    }
    cancelAndHoldAtTime(cancelTime) {
      const r = own(this, 'isParam');
      call('automate', r.context, r.node, r.index, 'cancelAndHoldAtTime', toDouble(cancelTime));
      return this;
    }
  }
  brand(AudioParam, 'AudioParam');
  const makeParam = (context, node, index, info, owner) => {
    const param = Object.create(AudioParam.prototype);
    state.set(param, {
      isParam: true, context, node, index, owner,
      defaultValue: info[1], minValue: info[2], maxValue: info[3],
    });
    return param;
  };

  // ---- contexts ----
  const contextRecord = (context) => own(context, 'isContext');
  const contextOf = (value, constructorName) => {
    const record = value !== null && typeof value === 'object' ? state.get(value) : undefined;
    if (!record || !record.isContext) {
      throw new TypeError(`Failed to construct '${constructorName}': parameter 1 is not of type 'BaseAudioContext'.`);
    }
    return record;
  };

  class AudioListener {
    constructor() { throw new TypeError('Illegal constructor'); }
    get positionX() { return own(this, 'isListener').params[0]; }
    get positionY() { return own(this, 'isListener').params[1]; }
    get positionZ() { return own(this, 'isListener').params[2]; }
    get forwardX() { return own(this, 'isListener').params[3]; }
    get forwardY() { return own(this, 'isListener').params[4]; }
    get forwardZ() { return own(this, 'isListener').params[5]; }
    get upX() { return own(this, 'isListener').params[6]; }
    get upY() { return own(this, 'isListener').params[7]; }
    get upZ() { return own(this, 'isListener').params[8]; }
    setPosition(x, y, z) {
      const p = own(this, 'isListener').params;
      p[0].value = x; p[1].value = y; p[2].value = z;
    }
    setOrientation(x, y, z, xUp, yUp, zUp) {
      const p = own(this, 'isListener').params;
      p[3].value = x; p[4].value = y; p[5].value = z;
      p[6].value = xUp; p[7].value = yUp; p[8].value = zUp;
    }
  }
  brand(AudioListener, 'AudioListener');

  class AudioWorklet {
    constructor() { throw new TypeError('Illegal constructor'); }
    addModule(moduleURL) {
      own(this, 'isWorklet');
      String(moduleURL);
      return PromiseClass.reject(new DOMExceptionClass('AudioWorklet is not supported.', 'NotSupportedError'));
    }
  }
  brand(AudioWorklet, 'AudioWorklet');

  class BaseAudioContext extends EventTargetClass {
    constructor(key) {
      if (key !== NEW) throw new TypeError('Illegal constructor');
      super();
    }
    get destination() { return contextRecord(this).destination; }
    get sampleRate() { return contextRecord(this).sampleRate; }
    get currentTime() { return call('currentTime', contextRecord(this).id); }
    get listener() { return contextRecord(this).listener; }
    get state() { return call('state', contextRecord(this).id); }
    get audioWorklet() {
      const record = contextRecord(this);
      if (!record.worklet) {
        record.worklet = Object.create(AudioWorklet.prototype);
        state.set(record.worklet, { isWorklet: true });
      }
      return record.worklet;
    }
    createBuffer(numberOfChannels, length, sampleRate) {
      contextRecord(this);
      if (arguments.length < 3) {
        throw new TypeError(`Failed to execute 'createBuffer' on 'BaseAudioContext': 3 arguments required, but only ${arguments.length} present.`);
      }
      return new AudioBuffer({ numberOfChannels, length, sampleRate });
    }
    decodeAudioData(audioData, successCallback, errorCallback) {
      const record = contextRecord(this);
      const isBuffer = Object.prototype.toString.call(audioData) === '[object ArrayBuffer]';
      if (!isBuffer) {
        return PromiseClass.reject(new TypeError("Failed to execute 'decodeAudioData' on 'BaseAudioContext': parameter 1 is not of type 'ArrayBuffer'."));
      }
      // BaseAudioContext::decodeAudioData: a detached buffer is a
      // DataCloneError; otherwise its contents are transferred to the
      // decoder, detaching the caller's ArrayBuffer (Web Audio 1.0 §1.1.8,
      // "detach the audioData").
      let bytes;
      try {
        bytes = typeof audioData.transfer === 'function'
          ? audioData.transfer()
          : structuredClone(audioData, { transfer: [audioData] });
      } catch (_) {
        return PromiseClass.reject(new DOMExceptionClass(
          "Failed to execute 'decodeAudioData' on 'BaseAudioContext': Cannot decode detached ArrayBuffer",
          'DataCloneError'));
      }
      const [id, promise] = newPromise({
        success: typeof successCallback === 'function' ? successCallback : null,
        error: typeof errorCallback === 'function' ? errorCallback : null,
      });
      call('decode', record.id, bytes, id);
      return promise;
    }
    createBufferSource() { return new AudioBufferSourceNode(this); }
    createConstantSource() { return new ConstantSourceNode(this); }
    createGain() { return new GainNode(this); }
    createDelay(maxDelayTime = 1) { return new DelayNode(this, { maxDelayTime }); }
    createBiquadFilter() { return new BiquadFilterNode(this); }
    createIIRFilter(feedforward, feedback) { return new IIRFilterNode(this, { feedforward, feedback }); }
    createWaveShaper() { return new WaveShaperNode(this); }
    createPanner() { return new PannerNode(this); }
    createStereoPanner() { return new StereoPannerNode(this); }
    createConvolver() { return new ConvolverNode(this); }
    createDynamicsCompressor() { return new DynamicsCompressorNode(this); }
    createAnalyser() { return new AnalyserNode(this); }
    createOscillator() { return new OscillatorNode(this); }
    createPeriodicWave(real, imag, constraints) {
      const options = dictionary(constraints, 'PeriodicWaveConstraints');
      return new PeriodicWave(this, { real, imag, disableNormalization: !!options.disableNormalization });
    }
    createChannelSplitter(numberOfOutputs = 6) { return new ChannelSplitterNode(this, { numberOfOutputs }); }
    createChannelMerger(numberOfInputs = 6) { return new ChannelMergerNode(this, { numberOfInputs }); }
    createScriptProcessor(bufferSize = 0, numberOfInputChannels = 2, numberOfOutputChannels = 2) {
      return initScriptProcessor(this, toUint32(bufferSize), toUint32(numberOfInputChannels), toUint32(numberOfOutputChannels));
    }
  }
  handlerAttribute(BaseAudioContext, 'onstatechange');
  brand(BaseAudioContext, 'BaseAudioContext');

  const initContext = (context, info, extra) => {
    const [id, sampleRate] = info;
    const record = Object.assign({ isContext: true, id, sampleRate }, extra);
    state.set(context, record);
    contexts.set(id, context);
    // AudioDestinationNode is an EventTarget built without its (illegal)
    // constructor.
    record.destination = Reflect.construct(EventTargetClass, [], AudioDestinationNode);
    initNodeRecord(record.destination, context, record, extra.destinationInfo);
    const listener = Object.create(AudioListener.prototype);
    const listenerInfo = extra.listenerInfo;
    state.set(listener, {
      isListener: true,
      params: listenerInfo[6].map((param, index) => makeParam(id, listenerInfo[0], index, param, listener)),
    });
    record.listener = listener;
  };

  const latencyCategories = { interactive: 0, balanced: 0.02, playback: 0.04 };
  class AudioContext extends BaseAudioContext {
    constructor(contextOptions) {
      super(NEW);
      const options = dictionary(contextOptions, 'AudioContextOptions');
      let latencyHint = 0;
      if (options.latencyHint !== undefined) {
        if (typeof options.latencyHint === 'number') {
          latencyHint = toDouble(options.latencyHint);
        } else {
          const text = String(options.latencyHint);
          if (!Object.prototype.hasOwnProperty.call(latencyCategories, text)) {
            throw new TypeError(`Failed to construct 'AudioContext': The provided value '${text}' is not a valid enum value of type AudioContextLatencyCategory.`);
          }
          latencyHint = latencyCategories[text];
        }
      }
      const sampleRate = options.sampleRate === undefined ? null : toFloat(options.sampleRate);
      if (options.sinkId !== undefined && typeof options.sinkId === 'string' && options.sinkId !== '') {
        throw new DOMExceptionClass(`Failed to construct 'AudioContext': Invalid sinkId: '${options.sinkId}'`, 'NotFoundError');
      }
      const info = call('audioContext', sampleRate, latencyHint, activation());
      initContext(this, info, {
        isRealtime: true,
        baseLatency: info[2],
        outputLatency: info[3],
        maxChannelCount: info[4],
        destinationInfo: info[5],
        listenerInfo: info[6],
      });
    }
    get baseLatency() { return own(this, 'isRealtime').baseLatency; }
    get outputLatency() { return own(this, 'isRealtime').outputLatency; }
    get sinkId() { own(this, 'isRealtime'); return ''; }
    getOutputTimestamp() {
      const record = own(this, 'isRealtime');
      const contextTime = call('currentTime', record.id);
      let performanceTime = 0;
      try { performanceTime = global.performance.now(); } catch (_) {}
      return { contextTime, performanceTime };
    }
    resume() {
      const record = own(this, 'isRealtime');
      const [id, promise] = newPromise();
      settleAll(call('resume', record.id, id, activation()));
      return promise;
    }
    suspend() {
      const record = own(this, 'isRealtime');
      const [id, promise] = newPromise();
      settleAll(call('suspend', record.id, id));
      return promise;
    }
    close() {
      const record = own(this, 'isRealtime');
      const [id, promise] = newPromise();
      settleAll(call('close', record.id, id));
      return promise;
    }
    setSinkId(sinkId) {
      own(this, 'isRealtime');
      if (typeof sinkId === 'string' && sinkId === '') return PromiseClass.resolve();
      return PromiseClass.reject(new DOMExceptionClass('Invalid sinkId', 'NotFoundError'));
    }
    createMediaElementSource(mediaElement) {
      own(this, 'isRealtime');
      return new MediaElementAudioSourceNode(this, { mediaElement });
    }
    createMediaStreamSource() { own(this, 'isRealtime'); throw notSupported('MediaStreamAudioSourceNode'); }
    createMediaStreamTrackSource() { own(this, 'isRealtime'); throw notSupported('MediaStreamTrackAudioSourceNode'); }
    createMediaStreamDestination() { own(this, 'isRealtime'); throw notSupported('MediaStreamAudioDestinationNode'); }
  }
  handlerAttribute(AudioContext, 'onsinkchange');
  handlerAttribute(AudioContext, 'onerror');
  brand(AudioContext, 'AudioContext');
  const notSupported = (name) => new DOMExceptionClass(`${name} is not supported.`, 'NotSupportedError');

  class OfflineAudioContext extends BaseAudioContext {
    constructor(contextOptions, length, sampleRate) {
      super(NEW);
      let numberOfChannels;
      let frames;
      let rate;
      if (typeof contextOptions === 'object' && contextOptions !== null && arguments.length < 2) {
        numberOfChannels = contextOptions.numberOfChannels === undefined ? 1 : enforceUint32(contextOptions.numberOfChannels);
        if (contextOptions.length === undefined) throw new TypeError("Failed to construct 'OfflineAudioContext': required member length is undefined.");
        frames = enforceUint32(contextOptions.length);
        if (contextOptions.sampleRate === undefined) throw new TypeError("Failed to construct 'OfflineAudioContext': required member sampleRate is undefined.");
        rate = toFloat(contextOptions.sampleRate);
      } else {
        if (arguments.length < 3) {
          throw new TypeError(`Failed to construct 'OfflineAudioContext': 3 arguments required, but only ${arguments.length} present.`);
        }
        numberOfChannels = toUint32(contextOptions);
        frames = toUint32(length);
        rate = toFloat(sampleRate);
      }
      const info = call('offlineContext', numberOfChannels, frames, rate);
      initContext(this, info, {
        isOffline: true,
        length: info[2],
        maxChannelCount: info[3],
        destinationInfo: info[4],
        listenerInfo: info[5],
      });
    }
    get length() { return own(this, 'isOffline').length; }
    startRendering() {
      const record = own(this, 'isOffline');
      const [id, promise] = newPromise();
      try {
        call('startRendering', record.id, id);
      } catch (error) {
        pending.delete(id);
        // The operation's ExceptionState: the binding rejects the promise
        // with the prefixed exception.
        throw error;
      }
      return promise;
    }
    suspend(suspendTime) {
      const record = own(this, 'isOffline');
      const [id, promise] = newPromise();
      settleAll(call('suspendAt', record.id, toDouble(suspendTime), id));
      return promise;
    }
    resume() {
      const record = own(this, 'isOffline');
      const [id, promise] = newPromise();
      settleAll(call('resume', record.id, id, true));
      return promise;
    }
  }
  handlerAttribute(OfflineAudioContext, 'oncomplete');
  brand(OfflineAudioContext, 'OfflineAudioContext');

  class OfflineAudioCompletionEvent extends EventClass {
    constructor(type, eventInitDict) {
      if (arguments.length < 2) {
        throw new TypeError(`Failed to construct 'OfflineAudioCompletionEvent': 2 arguments required, but only ${arguments.length} present.`);
      }
      const init = dictionary(eventInitDict, 'OfflineAudioCompletionEventInit');
      super(type, init);
      const buffer = init.renderedBuffer;
      bufferRecord(buffer);
      state.set(this, { renderedBuffer: buffer });
    }
    get renderedBuffer() { return own(this).renderedBuffer; }
  }
  brand(OfflineAudioCompletionEvent, 'OfflineAudioCompletionEvent');

  class AudioProcessingEvent extends EventClass {
    constructor(type, eventInitDict) {
      const init = dictionary(eventInitDict, 'AudioProcessingEventInit');
      super(type, init);
      state.set(this, { playbackTime: Number(init.playbackTime) || 0, inputBuffer: init.inputBuffer, outputBuffer: init.outputBuffer });
    }
    get playbackTime() { return own(this).playbackTime; }
    get inputBuffer() { return own(this).inputBuffer; }
    get outputBuffer() { return own(this).outputBuffer; }
  }
  brand(AudioProcessingEvent, 'AudioProcessingEvent');

  // ---- AudioNode ----
  const nodeRecord = (node) => own(node, 'isNode');
  // The node's record over the engine's NodeInfo [id, inputs, outputs,
  // channelCount, mode, interpretation, params].
  const initNodeRecord = (node, context, contextRec, info) => {
    const record = {
      isNode: true,
      context,
      contextId: contextRec.id,
      id: info[0],
      inputs: info[1],
      outputs: info[2],
      connected: new Set(),
    };
    state.set(node, record);
    record.params = info[6].map((param, index) => makeParam(contextRec.id, info[0], index, param, node));
    return record;
  };
  const createNode = (node, context, constructorName, kind, options, extra) => {
    const contextRec = contextOf(context, constructorName);
    const channelCount = options.channelCount === undefined ? null : enforceUint32(options.channelCount);
    const mode = options.channelCountMode === undefined ? null : enumValue(options.channelCountMode, ['max', 'clamped-max', 'explicit'], 'ChannelCountMode');
    const interpretation = options.channelInterpretation === undefined ? null : enumValue(options.channelInterpretation, ['speakers', 'discrete'], 'ChannelInterpretation');
    const e = extra || {};
    const info = call('createNode', contextRec.id, kind, channelCount, mode, interpretation,
      e.maxDelayTime === undefined ? null : e.maxDelayTime,
      e.ports === undefined ? null : e.ports,
      e.feedforward || null, e.feedback || null,
      e.bufferSize === undefined ? null : e.bufferSize,
      e.inputs === undefined ? null : e.inputs,
      e.outputs === undefined ? null : e.outputs,
      e.mediaElement === undefined ? null : e.mediaElement);
    const record = initNodeRecord(node, context, contextRec, info);
    if (releaseRegistry) releaseRegistry.register(node, [contextRec.id, record.id]);
    return record;
  };
  const setParamOption = (param, value) => {
    if (value !== undefined) param.value = value;
  };
  const isNode = (value) => value !== null && typeof value === 'object' && !!(state.get(value) || {}).isNode;
  const isParam = (value) => value !== null && typeof value === 'object' && !!(state.get(value) || {}).isParam;

  class AudioNode extends EventTargetClass {
    constructor(key) {
      if (key !== NEW) throw new TypeError('Illegal constructor');
      super();
    }
    connect(destination, output = 0, input = 0) {
      const record = nodeRecord(this);
      const outputIndex = toUint32(output);
      if (isNode(destination)) {
        const target = nodeRecord(destination);
        if (target.context !== record.context) {
          throw new DOMExceptionClass('cannot connect to an AudioNode belonging to a different audio context.', 'InvalidAccessError');
        }
        call('connect', record.contextId, record.id, outputIndex, target.id, toUint32(input));
        record.connected.add(destination);
        return destination;
      }
      if (isParam(destination)) {
        const target = own(destination, 'isParam');
        if (target.context !== record.contextId) {
          throw new DOMExceptionClass('cannot connect to an AudioParam belonging to a different audio context.', 'InvalidAccessError');
        }
        call('connectParam', record.contextId, record.id, outputIndex, target.node, target.index);
        record.connected.add(target.owner);
        return undefined;
      }
      throw new TypeError("Failed to execute 'connect' on 'AudioNode': Overload resolution failed.");
    }
    disconnect(destinationOrOutput, output, input) {
      const record = nodeRecord(this);
      if (arguments.length === 0) {
        call('disconnect', record.contextId, record.id, null, null, null, null);
        record.connected.clear();
        return;
      }
      if (isNode(destinationOrOutput)) {
        const target = nodeRecord(destinationOrOutput);
        if (target.context !== record.context) {
          throw new DOMExceptionClass('cannot disconnect from an AudioNode belonging to a different audio context.', 'InvalidAccessError');
        }
        call('disconnect', record.contextId, record.id,
          arguments.length > 1 ? toUint32(output) : null, target.id,
          arguments.length > 2 ? toUint32(input) : null, null);
        if (arguments.length === 1) record.connected.delete(destinationOrOutput);
        return;
      }
      if (isParam(destinationOrOutput)) {
        const target = own(destinationOrOutput, 'isParam');
        call('disconnect', record.contextId, record.id,
          arguments.length > 1 ? toUint32(output) : null, target.node, null, target.index);
        return;
      }
      if (typeof destinationOrOutput === 'object' && destinationOrOutput !== null) {
        throw new TypeError("Failed to execute 'disconnect' on 'AudioNode': Overload resolution failed.");
      }
      call('disconnect', record.contextId, record.id, toUint32(destinationOrOutput), null, null, null);
    }
    get context() { return nodeRecord(this).context; }
    get numberOfInputs() { return nodeRecord(this).inputs; }
    get numberOfOutputs() { return nodeRecord(this).outputs; }
    get channelCount() { const r = nodeRecord(this); return call('channel', r.contextId, r.id, 'count'); }
    set channelCount(value) { const r = nodeRecord(this); call('channel', r.contextId, r.id, 'count', enforceUint32(value)); }
    get channelCountMode() { const r = nodeRecord(this); return call('channel', r.contextId, r.id, 'mode'); }
    set channelCountMode(value) { const r = nodeRecord(this); call('channel', r.contextId, r.id, 'mode', String(value)); }
    get channelInterpretation() { const r = nodeRecord(this); return call('channel', r.contextId, r.id, 'interpretation'); }
    set channelInterpretation(value) { const r = nodeRecord(this); call('channel', r.contextId, r.id, 'interpretation', String(value)); }
  }
  brand(AudioNode, 'AudioNode');

  class AudioDestinationNode extends AudioNode {
    constructor() { throw new TypeError('Illegal constructor'); }
    get maxChannelCount() { return contextRecord(nodeRecord(this).context).maxChannelCount; }
  }
  brand(AudioDestinationNode, 'AudioDestinationNode');

  const property = (node, name, ...values) => {
    const r = nodeRecord(node);
    call('property', r.contextId, r.id, name, ...values);
  };

  // ---- scheduled sources ----
  class AudioScheduledSourceNode extends AudioNode {
    constructor(key) {
      if (key !== NEW) throw new TypeError('Illegal constructor');
      super(NEW);
    }
    start(when = 0) {
      const r = nodeRecord(this);
      call('start', r.contextId, r.id, toDouble(when), null, null, activation());
      playing.set(`${r.contextId}:${r.id}`, this);
    }
    stop(when = 0) {
      const r = nodeRecord(this);
      call('stop', r.contextId, r.id, toDouble(when));
    }
  }
  handlerAttribute(AudioScheduledSourceNode, 'onended');
  brand(AudioScheduledSourceNode, 'AudioScheduledSourceNode');

  const OSCILLATOR_TYPES = ['sine', 'square', 'sawtooth', 'triangle', 'custom'];
  class OscillatorNode extends AudioScheduledSourceNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'OscillatorOptions');
      const r = createNode(this, context, 'OscillatorNode', 'oscillator', o);
      r.type = 'sine';
      const type = o.type === undefined ? 'sine' : enumValue(o.type, OSCILLATOR_TYPES, 'OscillatorType');
      if (type === 'custom') {
        if (o.periodicWave === undefined || o.periodicWave === null) {
          throw new DOMExceptionClass("A PeriodicWave must be specified if the type is set to 'custom'", 'InvalidStateError');
        }
      } else if (type !== 'sine') {
        property(this, 'oscillatorType', type);
        r.type = type;
      }
      if (o.periodicWave !== undefined && o.periodicWave !== null) this.setPeriodicWave(o.periodicWave);
      setParamOption(r.params[0], o.frequency);
      setParamOption(r.params[1], o.detune);
    }
    get type() { return nodeRecord(this).type; }
    set type(value) {
      const text = String(value);
      if (!OSCILLATOR_TYPES.includes(text)) return;
      property(this, 'oscillatorType', text);
      nodeRecord(this).type = text;
    }
    get frequency() { return nodeRecord(this).params[0]; }
    get detune() { return nodeRecord(this).params[1]; }
    setPeriodicWave(periodicWave) {
      const wave = own(periodicWave, 'isWave');
      property(this, 'periodicWave', bytesOf(wave.real), bytesOf(wave.imag), wave.disableNormalization);
      nodeRecord(this).type = 'custom';
    }
  }
  brand(OscillatorNode, 'OscillatorNode');

  class PeriodicWave {
    constructor(context, options) {
      contextOf(context, 'PeriodicWave');
      const o = dictionary(options, 'PeriodicWaveOptions');
      let real = o.real === undefined ? null : floatSequence(o.real, 'real');
      let imag = o.imag === undefined ? null : floatSequence(o.imag, 'imag');
      if (real && imag && real.length !== imag.length) {
        throw new DOMExceptionClass(`real and imag arrays must have the same length (${real.length} vs ${imag.length})`, 'IndexSizeError');
      }
      if (!real && !imag) {
        real = new Float32Array(2);
        imag = Float32Array.from([0, 1]);
      } else if (!real) {
        real = new Float32Array(imag.length);
      } else if (!imag) {
        imag = new Float32Array(real.length);
      }
      if (real.length < 2) {
        throw new DOMExceptionClass(`The length of the real array provided (${real.length}) is less than the minimum bound (2).`, 'IndexSizeError');
      }
      state.set(this, { isWave: true, real, imag, disableNormalization: !!o.disableNormalization });
    }
  }
  brand(PeriodicWave, 'PeriodicWave');

  class AudioBufferSourceNode extends AudioScheduledSourceNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'AudioBufferSourceOptions');
      const r = createNode(this, context, 'AudioBufferSourceNode', 'buffer-source', o);
      r.buffer = null;
      r.loop = false;
      r.loopStart = 0;
      r.loopEnd = 0;
      if (o.buffer !== undefined && o.buffer !== null) this.buffer = o.buffer;
      setParamOption(r.params[1], o.detune);
      setParamOption(r.params[0], o.playbackRate);
      if (o.loop !== undefined) this.loop = o.loop;
      if (o.loopStart !== undefined) this.loopStart = o.loopStart;
      if (o.loopEnd !== undefined) this.loopEnd = o.loopEnd;
    }
    get buffer() { return nodeRecord(this).buffer; }
    set buffer(value) {
      const r = nodeRecord(this);
      if (value === null) {
        property(this, 'buffer', null);
        r.buffer = null;
        return;
      }
      if (!(state.get(value) || {}).isBuffer) {
        throw new TypeError("Failed to set the 'buffer' property on 'AudioBufferSourceNode': The provided value is not of type 'AudioBuffer'.");
      }
      property(this, 'buffer', ...bufferArguments(value));
      r.buffer = value;
    }
    get playbackRate() { return nodeRecord(this).params[0]; }
    get detune() { return nodeRecord(this).params[1]; }
    get loop() { return nodeRecord(this).loop; }
    set loop(value) { const v = !!value; property(this, 'loop', v); nodeRecord(this).loop = v; }
    get loopStart() { return nodeRecord(this).loopStart; }
    set loopStart(value) { const v = toDouble(value); property(this, 'loopStart', v); nodeRecord(this).loopStart = v; }
    get loopEnd() { return nodeRecord(this).loopEnd; }
    set loopEnd(value) { const v = toDouble(value); property(this, 'loopEnd', v); nodeRecord(this).loopEnd = v; }
    start(when = 0, offset, duration) {
      const r = nodeRecord(this);
      call('start', r.contextId, r.id, toDouble(when),
        offset === undefined ? null : toDouble(offset),
        duration === undefined ? null : toDouble(duration), activation());
      playing.set(`${r.contextId}:${r.id}`, this);
    }
  }
  brand(AudioBufferSourceNode, 'AudioBufferSourceNode');

  class ConstantSourceNode extends AudioScheduledSourceNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'ConstantSourceOptions');
      const r = createNode(this, context, 'ConstantSourceNode', 'constant-source', o);
      setParamOption(r.params[0], o.offset);
    }
    get offset() { return nodeRecord(this).params[0]; }
  }
  brand(ConstantSourceNode, 'ConstantSourceNode');

  // ---- processing nodes ----
  class GainNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'GainOptions');
      const r = createNode(this, context, 'GainNode', 'gain', o);
      setParamOption(r.params[0], o.gain);
    }
    get gain() { return nodeRecord(this).params[0]; }
  }
  brand(GainNode, 'GainNode');

  class DelayNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'DelayOptions');
      const maxDelayTime = o.maxDelayTime === undefined ? 1 : toDouble(o.maxDelayTime);
      const r = createNode(this, context, 'DelayNode', 'delay', o, { maxDelayTime });
      setParamOption(r.params[0], o.delayTime);
    }
    get delayTime() { return nodeRecord(this).params[0]; }
  }
  brand(DelayNode, 'DelayNode');

  const BIQUAD_TYPES = ['lowpass', 'highpass', 'bandpass', 'lowshelf', 'highshelf', 'peaking', 'notch', 'allpass'];
  const frequencyResponse = (node, frequencyHz, magResponse, phaseResponse) => {
    const r = nodeRecord(node);
    const frequencies = asFloat32(frequencyHz, 1);
    const magnitude = asFloat32(magResponse, 2);
    const phase = asFloat32(phaseResponse, 3);
    if (magnitude.length !== frequencies.length || phase.length !== frequencies.length) {
      throw new DOMExceptionClass(`The length of the frequency, magnitude and phase arrays must match (${frequencies.length}, ${magnitude.length}, ${phase.length}).`, 'InvalidAccessError');
    }
    const [magnitudeBytes, phaseBytes] = call('frequencyResponse', r.contextId, r.id, bytesOf(Float32Array.from(frequencies)));
    magnitude.set(new Float32Array(magnitudeBytes));
    phase.set(new Float32Array(phaseBytes));
  };
  class BiquadFilterNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'BiquadFilterOptions');
      const r = createNode(this, context, 'BiquadFilterNode', 'biquad', o);
      r.type = 'lowpass';
      if (o.type !== undefined) {
        const type = enumValue(o.type, BIQUAD_TYPES, 'BiquadFilterType');
        property(this, 'biquadType', type);
        r.type = type;
      }
      setParamOption(r.params[2], o.Q);
      setParamOption(r.params[1], o.detune);
      setParamOption(r.params[0], o.frequency);
      setParamOption(r.params[3], o.gain);
    }
    get type() { return nodeRecord(this).type; }
    set type(value) {
      const text = String(value);
      if (!BIQUAD_TYPES.includes(text)) return;
      property(this, 'biquadType', text);
      nodeRecord(this).type = text;
    }
    get frequency() { return nodeRecord(this).params[0]; }
    get detune() { return nodeRecord(this).params[1]; }
    get Q() { return nodeRecord(this).params[2]; }
    get gain() { return nodeRecord(this).params[3]; }
    getFrequencyResponse(frequencyHz, magResponse, phaseResponse) {
      frequencyResponse(this, frequencyHz, magResponse, phaseResponse);
    }
  }
  brand(BiquadFilterNode, 'BiquadFilterNode');

  class IIRFilterNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      if (options === undefined || options === null) {
        throw new TypeError("Failed to construct 'IIRFilterNode': 2 arguments required, but only 1 present.");
      }
      const o = dictionary(options, 'IIRFilterOptions');
      if (o.feedforward === undefined) throw new TypeError("Failed to construct 'IIRFilterNode': required member feedforward is undefined.");
      if (o.feedback === undefined) throw new TypeError("Failed to construct 'IIRFilterNode': required member feedback is undefined.");
      const feedforward = doubleSequence(o.feedforward, 'feedforward');
      const feedback = doubleSequence(o.feedback, 'feedback');
      createNode(this, context, 'IIRFilterNode', 'iir', o, { feedforward: bytesOf(feedforward), feedback: bytesOf(feedback) });
    }
    getFrequencyResponse(frequencyHz, magResponse, phaseResponse) {
      frequencyResponse(this, frequencyHz, magResponse, phaseResponse);
    }
  }
  brand(IIRFilterNode, 'IIRFilterNode');

  class WaveShaperNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'WaveShaperOptions');
      const r = createNode(this, context, 'WaveShaperNode', 'wave-shaper', o);
      r.curve = null;
      r.oversample = 'none';
      if (o.curve !== undefined && o.curve !== null) this.curve = floatSequence(o.curve, 'curve');
      if (o.oversample !== undefined) {
        const value = enumValue(o.oversample, ['none', '2x', '4x'], 'OverSampleType');
        this.oversample = value;
      }
    }
    get curve() { return nodeRecord(this).curve; }
    set curve(value) {
      const r = nodeRecord(this);
      if (value === null) {
        property(this, 'curve', null);
        r.curve = null;
        return;
      }
      const curve = asFloat32(value, 'curve');
      const copy = Float32Array.from(curve);
      property(this, 'curve', bytesOf(copy));
      r.curve = copy;
    }
    get oversample() { return nodeRecord(this).oversample; }
    set oversample(value) {
      const text = String(value);
      if (!['none', '2x', '4x'].includes(text)) return;
      property(this, 'oversample', text);
      nodeRecord(this).oversample = text;
    }
  }
  brand(WaveShaperNode, 'WaveShaperNode');

  class StereoPannerNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'StereoPannerOptions');
      const r = createNode(this, context, 'StereoPannerNode', 'stereo-panner', o);
      setParamOption(r.params[0], o.pan);
    }
    get pan() { return nodeRecord(this).params[0]; }
  }
  brand(StereoPannerNode, 'StereoPannerNode');

  const PANNER_DEFAULTS = {
    panningModel: 'equalpower', distanceModel: 'inverse', refDistance: 1, maxDistance: 10000,
    rolloffFactor: 1, coneInnerAngle: 360, coneOuterAngle: 360, coneOuterGain: 0,
  };
  class PannerNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'PannerOptions');
      const r = createNode(this, context, 'PannerNode', 'panner', o);
      Object.assign(r, PANNER_DEFAULTS);
      if (o.panningModel !== undefined) this.panningModel = enumValue(o.panningModel, ['equalpower', 'HRTF'], 'PanningModelType');
      if (o.distanceModel !== undefined) this.distanceModel = enumValue(o.distanceModel, ['linear', 'inverse', 'exponential'], 'DistanceModelType');
      ['positionX', 'positionY', 'positionZ', 'orientationX', 'orientationY', 'orientationZ'].forEach((name, index) => {
        setParamOption(r.params[index], o[name]);
      });
      for (const name of ['refDistance', 'maxDistance', 'rolloffFactor', 'coneInnerAngle', 'coneOuterAngle', 'coneOuterGain']) {
        if (o[name] !== undefined) this[name] = o[name];
      }
    }
    get panningModel() { return nodeRecord(this).panningModel; }
    set panningModel(value) {
      const text = String(value);
      if (text !== 'equalpower' && text !== 'HRTF') return;
      property(this, 'panningModel', text);
      nodeRecord(this).panningModel = text;
    }
    get distanceModel() { return nodeRecord(this).distanceModel; }
    set distanceModel(value) {
      const text = String(value);
      if (!['linear', 'inverse', 'exponential'].includes(text)) return;
      property(this, 'distanceModel', text);
      nodeRecord(this).distanceModel = text;
    }
    get positionX() { return nodeRecord(this).params[0]; }
    get positionY() { return nodeRecord(this).params[1]; }
    get positionZ() { return nodeRecord(this).params[2]; }
    get orientationX() { return nodeRecord(this).params[3]; }
    get orientationY() { return nodeRecord(this).params[4]; }
    get orientationZ() { return nodeRecord(this).params[5]; }
    setPosition(x, y, z) {
      const p = nodeRecord(this).params;
      p[0].value = x; p[1].value = y; p[2].value = z;
    }
    setOrientation(x, y, z) {
      const p = nodeRecord(this).params;
      p[3].value = x; p[4].value = y; p[5].value = z;
    }
  }
  for (const name of ['refDistance', 'maxDistance', 'rolloffFactor', 'coneInnerAngle', 'coneOuterAngle', 'coneOuterGain']) {
    Object.defineProperty(PannerNode.prototype, name, {
      get() { return nodeRecord(this)[name]; },
      set(value) {
        const v = toDouble(value);
        property(this, name, v);
        nodeRecord(this)[name] = v;
      },
      configurable: true,
      enumerable: true,
    });
  }
  brand(PannerNode, 'PannerNode');

  class ChannelSplitterNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'ChannelSplitterOptions');
      const ports = o.numberOfOutputs === undefined ? 6 : enforceUint32(o.numberOfOutputs);
      createNode(this, context, 'ChannelSplitterNode', 'splitter', o, { ports });
    }
  }
  brand(ChannelSplitterNode, 'ChannelSplitterNode');

  class ChannelMergerNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'ChannelMergerOptions');
      const ports = o.numberOfInputs === undefined ? 6 : enforceUint32(o.numberOfInputs);
      createNode(this, context, 'ChannelMergerNode', 'merger', o, { ports });
    }
  }
  brand(ChannelMergerNode, 'ChannelMergerNode');

  class DynamicsCompressorNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'DynamicsCompressorOptions');
      const r = createNode(this, context, 'DynamicsCompressorNode', 'compressor', o);
      ['threshold', 'knee', 'ratio', 'attack', 'release'].forEach((name, index) => setParamOption(r.params[index], o[name]));
    }
    get threshold() { return nodeRecord(this).params[0]; }
    get knee() { return nodeRecord(this).params[1]; }
    get ratio() { return nodeRecord(this).params[2]; }
    get attack() { return nodeRecord(this).params[3]; }
    get release() { return nodeRecord(this).params[4]; }
    get reduction() { const r = nodeRecord(this); return call('reduction', r.contextId, r.id); }
  }
  brand(DynamicsCompressorNode, 'DynamicsCompressorNode');

  class ConvolverNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'ConvolverOptions');
      const r = createNode(this, context, 'ConvolverNode', 'convolver', o);
      r.buffer = null;
      r.normalize = true;
      if (o.disableNormalization !== undefined) this.normalize = !o.disableNormalization;
      if (o.buffer !== undefined && o.buffer !== null) this.buffer = o.buffer;
    }
    get buffer() { return nodeRecord(this).buffer; }
    set buffer(value) {
      const r = nodeRecord(this);
      if (value === null) {
        property(this, 'convolverBuffer', null);
        r.buffer = null;
        return;
      }
      if (!(state.get(value) || {}).isBuffer) {
        throw new TypeError("Failed to set the 'buffer' property on 'ConvolverNode': The provided value is not of type 'AudioBuffer'.");
      }
      property(this, 'convolverBuffer', ...bufferArguments(value));
      r.buffer = value;
    }
    get normalize() { return nodeRecord(this).normalize; }
    set normalize(value) { const v = !!value; property(this, 'normalize', v); nodeRecord(this).normalize = v; }
  }
  brand(ConvolverNode, 'ConvolverNode');

  class AnalyserNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const o = dictionary(options, 'AnalyserOptions');
      const r = createNode(this, context, 'AnalyserNode', 'analyser', o);
      r.fftSize = 2048;
      r.minDecibels = -100;
      r.maxDecibels = -30;
      r.smoothingTimeConstant = 0.8;
      if (o.fftSize !== undefined) this.fftSize = o.fftSize;
      const min = o.minDecibels === undefined ? r.minDecibels : toDouble(o.minDecibels);
      const max = o.maxDecibels === undefined ? r.maxDecibels : toDouble(o.maxDecibels);
      call('analyser', r.contextId, r.id, null, min, max, null);
      r.minDecibels = min;
      r.maxDecibels = max;
      if (o.smoothingTimeConstant !== undefined) this.smoothingTimeConstant = o.smoothingTimeConstant;
    }
    get fftSize() { return nodeRecord(this).fftSize; }
    set fftSize(value) {
      const r = nodeRecord(this);
      const size = enforceUint32(value);
      call('analyser', r.contextId, r.id, size, null, null, null);
      r.fftSize = size;
    }
    get frequencyBinCount() { return nodeRecord(this).fftSize / 2; }
    get minDecibels() { return nodeRecord(this).minDecibels; }
    set minDecibels(value) {
      const r = nodeRecord(this);
      const v = toDouble(value);
      call('analyser', r.contextId, r.id, null, v, r.maxDecibels, null);
      r.minDecibels = v;
    }
    get maxDecibels() { return nodeRecord(this).maxDecibels; }
    set maxDecibels(value) {
      const r = nodeRecord(this);
      const v = toDouble(value);
      call('analyser', r.contextId, r.id, null, r.minDecibels, v, null);
      r.maxDecibels = v;
    }
    get smoothingTimeConstant() { return nodeRecord(this).smoothingTimeConstant; }
    set smoothingTimeConstant(value) {
      const r = nodeRecord(this);
      const v = toDouble(value);
      call('analyser', r.contextId, r.id, null, null, null, v);
      r.smoothingTimeConstant = v;
    }
    getFloatFrequencyData(array) { analyserRead(this, array, Float32Array, 'floatFrequency'); }
    getByteFrequencyData(array) { analyserRead(this, array, Uint8Array, 'byteFrequency'); }
    getFloatTimeDomainData(array) { analyserRead(this, array, Float32Array, 'floatTimeDomain'); }
    getByteTimeDomainData(array) { analyserRead(this, array, Uint8Array, 'byteTimeDomain'); }
  }
  const analyserRead = (node, array, Type, kind) => {
    const r = nodeRecord(node);
    if (!(array instanceof Type)) {
      throw new TypeError(`parameter 1 is not of type '${Type.name}'.`);
    }
    const bytes = call('analyserData', r.contextId, r.id, kind, array.length);
    const values = new Type(bytes);
    array.set(values.subarray(0, Math.min(values.length, array.length)));
  };
  brand(AnalyserNode, 'AnalyserNode');

  class ScriptProcessorNode extends AudioNode {
    constructor() { throw new TypeError('Illegal constructor'); }
    get bufferSize() { return nodeRecord(this).bufferSize; }
  }
  handlerAttribute(ScriptProcessorNode, 'onaudioprocess');
  brand(ScriptProcessorNode, 'ScriptProcessorNode');
  const initScriptProcessor = (context, bufferSize, inputs, outputs) => {
    // An EventTarget for the node (createScriptProcessor builds it without
    // the constructor).
    const target = Reflect.construct(EventTargetClass, [], ScriptProcessorNode);
    const r = createNode(target, context, 'ScriptProcessorNode', 'script-processor', {}, { bufferSize, inputs, outputs });
    r.bufferSize = bufferSize === 0 ? 1024 : bufferSize;
    return target;
  };

  // Not supported: media and worklet nodes.
  const unsupported = (name) => {
    const cls = class extends AudioNode {
      constructor() {
        super(NEW);
        throw notSupported(name);
      }
    };
    Object.defineProperty(cls, 'name', { value: name });
    brand(cls, name);
    return cls;
  };
  // MediaElementAudioSourceNode (media_element_audio_source_node.cc): the
  // element's decoded audio, which then plays through this graph only.
  const HTMLMediaElementClass = global.HTMLMediaElement;
  class MediaElementAudioSourceNode extends AudioNode {
    constructor(context, options) {
      super(NEW);
      const record = context !== null && typeof context === 'object' ? state.get(context) : undefined;
      if (!record || !record.isContext || !record.isRealtime) {
        throw new TypeError("Failed to construct 'MediaElementAudioSourceNode': parameter 1 is not of type 'AudioContext'.");
      }
      const o = dictionary(options, 'MediaElementAudioSourceOptions');
      const element = o.mediaElement;
      if (element === undefined) {
        throw new TypeError("Failed to construct 'MediaElementAudioSourceNode': Failed to read the 'mediaElement' property from 'MediaElementAudioSourceOptions': Required member is undefined.");
      }
      if (typeof HTMLMediaElementClass !== 'function' || !(element instanceof HTMLMediaElementClass)) {
        throw new TypeError("Failed to construct 'MediaElementAudioSourceNode': Failed to read the 'mediaElement' property from 'MediaElementAudioSourceOptions': Failed to convert value to 'HTMLMediaElement'.");
      }
      const r = createNode(this, context, 'MediaElementAudioSourceNode', 'media-element-source', {}, { mediaElement: element });
      r.mediaElement = element;
    }
    get mediaElement() { return nodeRecord(this).mediaElement; }
  }
  brand(MediaElementAudioSourceNode, 'MediaElementAudioSourceNode');
  const MediaStreamAudioSourceNode = unsupported('MediaStreamAudioSourceNode');
  const MediaStreamAudioDestinationNode = unsupported('MediaStreamAudioDestinationNode');
  const MediaStreamTrackAudioSourceNode = unsupported('MediaStreamTrackAudioSourceNode');
  const AudioWorkletNode = unsupported('AudioWorkletNode');

  const exposed = {
    BaseAudioContext, AudioContext, OfflineAudioContext, OfflineAudioCompletionEvent, AudioProcessingEvent,
    AudioBuffer, AudioParam, AudioListener, AudioWorklet, PeriodicWave,
    AudioNode, AudioDestinationNode, AudioScheduledSourceNode, OscillatorNode, AudioBufferSourceNode,
    ConstantSourceNode, GainNode, DelayNode, BiquadFilterNode, IIRFilterNode, WaveShaperNode,
    StereoPannerNode, PannerNode, ChannelSplitterNode, ChannelMergerNode, DynamicsCompressorNode,
    ConvolverNode, AnalyserNode, ScriptProcessorNode, MediaElementAudioSourceNode,
    MediaStreamAudioSourceNode, MediaStreamAudioDestinationNode, MediaStreamTrackAudioSourceNode,
    AudioWorkletNode,
  };
  // Every interface member raises through its ExceptionState context: an
  // operation's own exceptions read "Failed to execute 'op' on 'I': ...",
  // attribute getters and setters "Failed to read / set the 'a' property",
  // constructors "Failed to construct 'I': ...". A promise-returning
  // operation rejects with the prefixed exception instead of throwing
  // (rejections its resolver makes later stay unprefixed, as Blink's).
  const PROMISE_OPERATIONS = new Set([
    'resume', 'suspend', 'close', 'startRendering', 'decodeAudioData', 'setSinkId', 'addModule',
  ]);
  const named = (fn, name, length) => {
    Object.defineProperty(fn, 'name', { value: name, configurable: true });
    Object.defineProperty(fn, 'length', { value: length, configurable: true });
    return fn;
  };
  const wrapMembers = (cls, interfaceName) => {
    const prototype = cls.prototype;
    for (const key of Object.getOwnPropertyNames(prototype)) {
      if (key === 'constructor') continue;
      const descriptor = Object.getOwnPropertyDescriptor(prototype, key);
      if (typeof descriptor.value === 'function') {
        const original = descriptor.value;
        const prefix = `Failed to execute '${key}' on '${interfaceName}': `;
        const returnsPromise = PROMISE_OPERATIONS.has(key);
        const wrapped = {
          [key](...args) {
            try {
              return Reflect.apply(original, this, args);
            } catch (error) {
              const raised = withContext(error, prefix);
              if (returnsPromise) return PromiseClass.reject(raised);
              throw raised;
            }
          },
        }[key];
        descriptor.value = named(wrapped, key, original.length);
      } else {
        if (typeof descriptor.get === 'function') {
          const getter = descriptor.get;
          const prefix = `Failed to read the '${key}' property from '${interfaceName}': `;
          descriptor.get = named(function () {
            try {
              return Reflect.apply(getter, this, []);
            } catch (error) {
              throw withContext(error, prefix);
            }
          }, `get ${key}`, 0);
        }
        if (typeof descriptor.set === 'function') {
          const setter = descriptor.set;
          const prefix = `Failed to set the '${key}' property on '${interfaceName}': `;
          descriptor.set = named(function (value) {
            try {
              Reflect.apply(setter, this, [value]);
            } catch (error) {
              throw withContext(error, prefix);
            }
          }, `set ${key}`, 1);
        }
      }
      Object.defineProperty(prototype, key, descriptor);
    }
  };
  // The interface objects: a constructor's exceptions take the prefix of
  // the interface `new` named (a parent interface's construct step, reached
  // through super(), leaves its exceptions to the outermost one).
  const interfaceObjects = new Map();
  const outerInterfaces = new Set();
  for (const name of Object.keys(exposed)) {
    const cls = exposed[name];
    wrapMembers(cls, name);
    const prefix = `Failed to construct '${name}': `;
    const interfaceObject = new Proxy(cls, {
      construct(target, args, newTarget) {
        try {
          return Reflect.construct(target, args, newTarget);
        } catch (error) {
          if (newTarget !== interfaceObject && outerInterfaces.has(newTarget)) throw error;
          throw withContext(error, prefix);
        }
      },
    });
    interfaceObjects.set(cls, interfaceObject);
    outerInterfaces.add(interfaceObject);
    // The create* operations construct the class itself; their own
    // operation context applies.
    outerInterfaces.add(cls);
  }
  for (const [cls, interfaceObject] of interfaceObjects) {
    // The interface object is the prototype's constructor, and a derived
    // interface object inherits from its parent's (super() goes through
    // the parent's construct step).
    Object.defineProperty(cls.prototype, 'constructor', {
      value: interfaceObject, writable: true, configurable: true, enumerable: false,
    });
    const parent = interfaceObjects.get(Object.getPrototypeOf(cls));
    if (parent) Object.setPrototypeOf(cls, parent);
  }
  for (const name of Object.keys(exposed)) define(global, name, interfaceObjects.get(exposed[name]));
})
