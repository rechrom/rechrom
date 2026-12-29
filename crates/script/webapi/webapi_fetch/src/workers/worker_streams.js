// The worker realm's core/streams part of the bootstrap (see
// worker_global_scope.js `__workerInternals`).
//
// Chromium binds the [Exposed=(Window,Worker)] stream interfaces through
// generated V8 bindings over core/streams (readable_stream.cc,
// readable_stream_default_controller.cc, readable_byte_stream_controller.cc,
// readable_stream_default_reader.cc, readable_stream_byob_reader.cc,
// readable_stream_byob_request.cc, writable_stream.cc,
// writable_stream_default_writer.cc, writable_stream_default_controller.cc,
// transform_stream.cc, transform_stream_default_controller.cc,
// pipe_to_engine, tee_engine, count_queuing_strategy.cc,
// byte_length_queuing_strategy.cc), modules/encoding
// (text_encoder_stream.cc, text_decoder_stream.cc) and modules/compression
// (compression_stream.cc, decompression_stream.cc) at 6c1d401f. Those
// classes are the Streams Standard's abstract operations; the worker realm
// installs them here as script over the same algorithms, with the zlib
// transformers native (`__workerCompression*`, workers/worker_compression.rs).
(() => {
  'use strict';
  const I = globalThis.__workerInternals;
  const { global, defineValue, exposeGlobal, required, DOMException } = I;
  const NC = {};
  for (const name of ['CompressionCreate', 'CompressionTransform', 'CompressionFlush', 'CompressionRelease']) {
    NC[name] = global['__worker' + name];
    delete global['__worker' + name];
  }
  const structuredCloneOriginal = global.structuredClone;

  // ---- promise helpers (the Streams Standard's "a new promise",
  // "upon fulfillment", "a promise resolved with") ----
  const PromiseCtor = Promise;
  const promiseThen = Promise.prototype.then;
  const newPromise = () => {
    let resolve;
    let reject;
    const promise = new PromiseCtor((a, b) => {
      resolve = a;
      reject = b;
    });
    return { promise, resolve, reject };
  };
  const resolvedWith = (value) => PromiseCtor.resolve(value);
  const rejectedWith = (reason) => PromiseCtor.reject(reason);
  const setHandled = (promise) => {
    promiseThen.call(promise, undefined, () => {});
  };
  const transformPromiseWith = (promise, onFulfilled, onRejected) =>
    promiseThen.call(promise, onFulfilled, onRejected);
  const uponPromise = (promise, onFulfilled, onRejected) => {
    setHandled(promiseThen.call(promise, onFulfilled, onRejected));
  };
  const uponFulfillment = (promise, onFulfilled) => uponPromise(promise, onFulfilled);
  const uponRejection = (promise, onRejected) => uponPromise(promise, undefined, onRejected);
  const queueMicro = (callback) => {
    promiseThen.call(resolvedWith(undefined), callback);
  };
  const isObject = (value) => (typeof value === 'object' && value !== null) || typeof value === 'function';
  const promiseCall = (method, thisArg, args) => {
    try {
      return resolvedWith(Reflect.apply(method, thisArg, args));
    } catch (error) {
      return rejectedWith(error);
    }
  };
  const failed = (interfaceName, member, message) =>
    new TypeError(`Failed to execute '${member}' on '${interfaceName}': ${message}`);

  // ---- ArrayBuffer helpers (TransferArrayBuffer, IsDetachedBuffer,
  // CloneAsUint8Array) ----
  const hasDetached = 'detached' in ArrayBuffer.prototype;
  const isDetached = (buffer) => (hasDetached ? buffer.detached : false);
  const transferBuffer = (buffer) => {
    if (isDetached(buffer)) throw new TypeError('The ArrayBuffer is detached');
    if (typeof buffer.transfer === 'function') return buffer.transfer();
    const copy = buffer.slice(0);
    try {
      structuredCloneOriginal(buffer, { transfer: [buffer] });
    } catch (_) {
      // A buffer that cannot be detached keeps its bytes.
    }
    return copy;
  };
  const elementSizeOf = (view) => (view instanceof DataView ? 1 : view.constructor.BYTES_PER_ELEMENT);
  const viewConstructorOf = (view) => (view instanceof DataView ? DataView : view.constructor);
  const cloneAsUint8Array = (view) =>
    new Uint8Array(view.buffer.slice(view.byteOffset, view.byteOffset + view.byteLength));
  const copyBytes = (destination, destinationOffset, source, sourceOffset, count) => {
    new Uint8Array(destination, destinationOffset, count).set(new Uint8Array(source, sourceOffset, count));
  };
  const toEnforcedULongLong = (value, label) => {
    const number = Number(value);
    if (!Number.isFinite(number)) throw new TypeError(`${label} is not a finite number`);
    const integer = Math.trunc(number);
    if (integer < 0 || integer > Number.MAX_SAFE_INTEGER) throw new TypeError(`${label} is outside the accepted range`);
    return integer;
  };

  // ---- queue-with-sizes (queue_with_sizes.cc) ----
  const resetQueue = (container) => {
    container.queue = [];
    container.queueTotalSize = 0;
  };
  const dequeueValue = (container) => {
    const pair = container.queue.shift();
    container.queueTotalSize -= pair.size;
    if (container.queueTotalSize < 0) container.queueTotalSize = 0;
    return pair.value;
  };
  const enqueueValueWithSize = (container, value, size) => {
    const number = Number(size);
    if (!(Number.isFinite(number) && number >= 0)) {
      throw new RangeError("The return value of a queuing strategy's size function must be a finite, non-NaN, non-negative number");
    }
    container.queue.push({ value, size: number });
    container.queueTotalSize += number;
  };
  const peekQueueValue = (container) => container.queue[0].value;

  // ---- queuing strategies (QueuingStrategy dictionary conversion,
  // ExtractHighWaterMark, ExtractSizeAlgorithm) ----
  const toStrategy = (strategy, interfaceName) => {
    if (strategy === undefined || strategy === null) return {};
    if (!isObject(strategy)) {
      throw new TypeError(`Failed to construct '${interfaceName}': The provided value is not of type 'QueuingStrategy'.`);
    }
    const result = {};
    const highWaterMark = strategy.highWaterMark;
    if (highWaterMark !== undefined) result.highWaterMark = Number(highWaterMark);
    const size = strategy.size;
    if (size !== undefined) {
      if (typeof size !== 'function') {
        throw new TypeError(`Failed to construct '${interfaceName}': Failed to read the 'size' property from 'QueuingStrategy': The provided value is not a function.`);
      }
      result.size = size;
    }
    return result;
  };
  const extractHighWaterMark = (strategy, defaultHWM) => {
    if (strategy.highWaterMark === undefined) return defaultHWM;
    const highWaterMark = strategy.highWaterMark;
    if (Number.isNaN(highWaterMark) || highWaterMark < 0) {
      throw new RangeError("A queuing strategy's highWaterMark property must be a nonnegative, non-NaN number");
    }
    return highWaterMark;
  };
  const extractSizeAlgorithm = (strategy) => {
    const size = strategy.size;
    if (size === undefined) return () => 1;
    return (chunk) => Reflect.apply(size, undefined, [chunk]);
  };
  const callbackMember = (dictionary, name, interfaceName, dictionaryName) => {
    const value = dictionary[name];
    if (value === undefined) return undefined;
    if (typeof value !== 'function') {
      throw new TypeError(`Failed to construct '${interfaceName}': Failed to read the '${name}' property from '${dictionaryName}': The provided value is not a function.`);
    }
    return value;
  };

  // ---- internal slots: every public object maps to its record ----
  const slots = new WeakMap();
  const slotOf = (object, kind) => {
    const record = isObject(object) ? slots.get(object) : undefined;
    return record !== undefined && record.kind === kind ? record : undefined;
  };
  const brand = (object, kind, member) => {
    const record = slotOf(object, kind);
    if (record === undefined) throw new TypeError('Illegal invocation');
    return record;
  };
  const brandPromise = (object, kind) => slotOf(object, kind);

  // =====================================================================
  // ReadableStream (readable_stream.cc)
  // =====================================================================
  const createRecord = (object, kind, fields) => {
    const record = Object.assign(Object.create(null), fields, { kind, object });
    slots.set(object, record);
    return record;
  };
  const initializeReadableStream = (object) => createRecord(object, 'ReadableStream', {
    state: 'readable',
    reader: undefined,
    storedError: undefined,
    disturbed: false,
    controller: undefined,
  });
  const newReadableStreamObject = () => {
    const object = Object.create(ReadableStream.prototype);
    return initializeReadableStream(object);
  };
  const isLocked = (stream) => stream.reader !== undefined;

  // CreateReadableStream
  const createReadableStream = (startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark = 1, sizeAlgorithm = () => 1) => {
    const stream = newReadableStreamObject();
    const controller = newDefaultControllerRecord();
    setUpDefaultController(stream, controller, startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark, sizeAlgorithm);
    return stream;
  };
  // CreateReadableByteStream
  const createReadableByteStream = (startAlgorithm, pullAlgorithm, cancelAlgorithm) => {
    const stream = newReadableStreamObject();
    const controller = newByteControllerRecord();
    setUpByteController(stream, controller, startAlgorithm, pullAlgorithm, cancelAlgorithm, 0, undefined);
    return stream;
  };

  const readableStreamCancel = (stream, reason) => {
    stream.disturbed = true;
    if (stream.state === 'closed') return resolvedWith(undefined);
    if (stream.state === 'errored') return rejectedWith(stream.storedError);
    readableStreamClose(stream);
    const reader = stream.reader;
    if (reader !== undefined && reader.kind === 'ReadableStreamBYOBReader') {
      const requests = reader.readIntoRequests;
      reader.readIntoRequests = [];
      for (const request of requests) request.close(undefined);
    }
    const sourceCancelPromise = stream.controller.cancelSteps(reason);
    return transformPromiseWith(sourceCancelPromise, () => undefined);
  };
  const readableStreamClose = (stream) => {
    stream.state = 'closed';
    const reader = stream.reader;
    if (reader === undefined) return;
    reader.closed.resolve(undefined);
    if (reader.kind === 'ReadableStreamDefaultReader') {
      const requests = reader.readRequests;
      reader.readRequests = [];
      for (const request of requests) request.close();
    }
  };
  const readableStreamError = (stream, error) => {
    stream.state = 'errored';
    stream.storedError = error;
    const reader = stream.reader;
    if (reader === undefined) return;
    reader.closed.reject(error);
    setHandled(reader.closed.promise);
    if (reader.kind === 'ReadableStreamDefaultReader') {
      defaultReaderErrorReadRequests(reader, error);
    } else {
      byobReaderErrorReadIntoRequests(reader, error);
    }
  };
  const readableStreamAddReadRequest = (stream, request) => {
    stream.reader.readRequests.push(request);
  };
  const readableStreamAddReadIntoRequest = (stream, request) => {
    stream.reader.readIntoRequests.push(request);
  };
  const readableStreamFulfillReadRequest = (stream, chunk, done) => {
    const request = stream.reader.readRequests.shift();
    if (done) request.close();
    else request.chunk(chunk);
  };
  const readableStreamFulfillReadIntoRequest = (stream, chunk, done) => {
    const request = stream.reader.readIntoRequests.shift();
    if (done) request.close(chunk);
    else request.chunk(chunk);
  };
  const getNumReadRequests = (stream) => stream.reader.readRequests.length;
  const getNumReadIntoRequests = (stream) => stream.reader.readIntoRequests.length;
  const hasDefaultReader = (stream) =>
    stream.reader !== undefined && stream.reader.kind === 'ReadableStreamDefaultReader';
  const hasBYOBReader = (stream) =>
    stream.reader !== undefined && stream.reader.kind === 'ReadableStreamBYOBReader';

  // ---- readers (readable_stream_generic_reader.cc) ----
  const readerGenericInitialize = (reader, stream) => {
    reader.stream = stream;
    stream.reader = reader;
    reader.closed = newPromise();
    if (stream.state === 'closed') {
      reader.closed.resolve(undefined);
    } else if (stream.state === 'errored') {
      reader.closed.reject(stream.storedError);
      setHandled(reader.closed.promise);
    }
  };
  const readerGenericRelease = (reader) => {
    const stream = reader.stream;
    const error = new TypeError('This readable stream reader has been released and cannot be used to monitor the stream\'s state');
    if (stream.state === 'readable') {
      reader.closed.reject(error);
    } else {
      reader.closed = newPromise();
      reader.closed.reject(error);
    }
    setHandled(reader.closed.promise);
    stream.controller.releaseSteps();
    stream.reader = undefined;
    reader.stream = undefined;
  };
  const readerGenericCancel = (reader, reason) => readableStreamCancel(reader.stream, reason);

  const setUpDefaultReader = (reader, stream) => {
    if (isLocked(stream)) {
      throw new TypeError('ReadableStreamDefaultReader constructor can only accept readable streams that are not yet locked to a reader');
    }
    readerGenericInitialize(reader, stream);
    reader.readRequests = [];
  };
  const acquireDefaultReader = (stream) => {
    const reader = createRecord(Object.create(ReadableStreamDefaultReader.prototype), 'ReadableStreamDefaultReader', {});
    setUpDefaultReader(reader, stream);
    return reader;
  };
  const defaultReaderRead = (reader, request) => {
    const stream = reader.stream;
    stream.disturbed = true;
    if (stream.state === 'closed') request.close();
    else if (stream.state === 'errored') request.error(stream.storedError);
    else stream.controller.pullSteps(request);
  };
  const defaultReaderErrorReadRequests = (reader, error) => {
    const requests = reader.readRequests;
    reader.readRequests = [];
    for (const request of requests) request.error(error);
  };
  const defaultReaderRelease = (reader) => {
    readerGenericRelease(reader);
    defaultReaderErrorReadRequests(reader, new TypeError('Releasing Default reader'));
  };

  const setUpBYOBReader = (reader, stream) => {
    if (isLocked(stream)) {
      throw new TypeError('ReadableStreamBYOBReader constructor can only accept readable streams that are not yet locked to a reader');
    }
    if (stream.controller.kind !== 'ReadableByteStreamController') {
      throw new TypeError('Cannot construct a ReadableStreamBYOBReader for a stream not constructed with a byte source');
    }
    readerGenericInitialize(reader, stream);
    reader.readIntoRequests = [];
  };
  const acquireBYOBReader = (stream) => {
    const reader = createRecord(Object.create(ReadableStreamBYOBReader.prototype), 'ReadableStreamBYOBReader', {});
    setUpBYOBReader(reader, stream);
    return reader;
  };
  const byobReaderRead = (reader, view, min, request) => {
    const stream = reader.stream;
    stream.disturbed = true;
    if (stream.state === 'errored') request.error(stream.storedError);
    else byteControllerPullInto(stream.controller, view, min, request);
  };
  const byobReaderErrorReadIntoRequests = (reader, error) => {
    const requests = reader.readIntoRequests;
    reader.readIntoRequests = [];
    for (const request of requests) request.error(error);
  };
  const byobReaderRelease = (reader) => {
    readerGenericRelease(reader);
    byobReaderErrorReadIntoRequests(reader, new TypeError('Releasing BYOB reader'));
  };

  // ---- ReadableStreamDefaultController
  // (readable_stream_default_controller.cc) ----
  const newDefaultControllerRecord = () =>
    createRecord(Object.create(ReadableStreamDefaultController.prototype), 'ReadableStreamDefaultController', {});
  const defaultControllerCallPullIfNeeded = (controller) => {
    if (!defaultControllerShouldCallPull(controller)) return;
    if (controller.pulling) {
      controller.pullAgain = true;
      return;
    }
    controller.pulling = true;
    const pullPromise = controller.pullAlgorithm();
    uponPromise(pullPromise, () => {
      controller.pulling = false;
      if (controller.pullAgain) {
        controller.pullAgain = false;
        defaultControllerCallPullIfNeeded(controller);
      }
    }, (error) => defaultControllerError(controller, error));
  };
  const defaultControllerShouldCallPull = (controller) => {
    const stream = controller.stream;
    if (!defaultControllerCanCloseOrEnqueue(controller)) return false;
    if (!controller.started) return false;
    if (isLocked(stream) && hasDefaultReader(stream) && getNumReadRequests(stream) > 0) return true;
    return defaultControllerGetDesiredSize(controller) > 0;
  };
  const defaultControllerClearAlgorithms = (controller) => {
    controller.pullAlgorithm = undefined;
    controller.cancelAlgorithm = undefined;
    controller.strategySizeAlgorithm = undefined;
  };
  const defaultControllerClose = (controller) => {
    if (!defaultControllerCanCloseOrEnqueue(controller)) return;
    const stream = controller.stream;
    controller.closeRequested = true;
    if (controller.queue.length === 0) {
      defaultControllerClearAlgorithms(controller);
      readableStreamClose(stream);
    }
  };
  const defaultControllerEnqueue = (controller, chunk) => {
    if (!defaultControllerCanCloseOrEnqueue(controller)) return;
    const stream = controller.stream;
    if (isLocked(stream) && hasDefaultReader(stream) && getNumReadRequests(stream) > 0) {
      readableStreamFulfillReadRequest(stream, chunk, false);
    } else {
      let chunkSize;
      try {
        chunkSize = controller.strategySizeAlgorithm(chunk);
      } catch (error) {
        defaultControllerError(controller, error);
        throw error;
      }
      try {
        enqueueValueWithSize(controller, chunk, chunkSize);
      } catch (error) {
        defaultControllerError(controller, error);
        throw error;
      }
    }
    defaultControllerCallPullIfNeeded(controller);
  };
  const defaultControllerError = (controller, error) => {
    const stream = controller.stream;
    if (stream.state !== 'readable') return;
    resetQueue(controller);
    defaultControllerClearAlgorithms(controller);
    readableStreamError(stream, error);
  };
  const defaultControllerGetDesiredSize = (controller) => {
    const state = controller.stream.state;
    if (state === 'errored') return null;
    if (state === 'closed') return 0;
    return controller.strategyHWM - controller.queueTotalSize;
  };
  const defaultControllerHasBackpressure = (controller) => !defaultControllerShouldCallPull(controller);
  const defaultControllerCanCloseOrEnqueue = (controller) =>
    !controller.closeRequested && controller.stream.state === 'readable';
  const setUpDefaultController = (stream, controller, startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark, sizeAlgorithm) => {
    controller.stream = stream;
    resetQueue(controller);
    controller.started = false;
    controller.closeRequested = false;
    controller.pullAgain = false;
    controller.pulling = false;
    controller.strategySizeAlgorithm = sizeAlgorithm;
    controller.strategyHWM = highWaterMark;
    controller.pullAlgorithm = pullAlgorithm;
    controller.cancelAlgorithm = cancelAlgorithm;
    // [[CancelSteps]] / [[PullSteps]] / [[ReleaseSteps]]
    controller.cancelSteps = (reason) => {
      resetQueue(controller);
      const result = controller.cancelAlgorithm(reason);
      defaultControllerClearAlgorithms(controller);
      return result;
    };
    controller.pullSteps = (request) => {
      if (controller.queue.length > 0) {
        const chunk = dequeueValue(controller);
        if (controller.closeRequested && controller.queue.length === 0) {
          defaultControllerClearAlgorithms(controller);
          readableStreamClose(stream);
        } else {
          defaultControllerCallPullIfNeeded(controller);
        }
        request.chunk(chunk);
      } else {
        readableStreamAddReadRequest(stream, request);
        defaultControllerCallPullIfNeeded(controller);
      }
    };
    controller.releaseSteps = () => {};
    stream.controller = controller;
    const startResult = startAlgorithm();
    uponPromise(resolvedWith(startResult), () => {
      controller.started = true;
      defaultControllerCallPullIfNeeded(controller);
    }, (error) => defaultControllerError(controller, error));
  };
  const setUpDefaultControllerFromSource = (stream, source, dictionary, highWaterMark, sizeAlgorithm) => {
    const controller = newDefaultControllerRecord();
    let startAlgorithm = () => undefined;
    let pullAlgorithm = () => resolvedWith(undefined);
    let cancelAlgorithm = () => resolvedWith(undefined);
    if (dictionary.start !== undefined) startAlgorithm = () => Reflect.apply(dictionary.start, source, [controller.object]);
    if (dictionary.pull !== undefined) pullAlgorithm = () => promiseCall(dictionary.pull, source, [controller.object]);
    if (dictionary.cancel !== undefined) cancelAlgorithm = (reason) => promiseCall(dictionary.cancel, source, [reason]);
    setUpDefaultController(stream, controller, startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark, sizeAlgorithm);
  };

  // ---- ReadableByteStreamController (readable_byte_stream_controller.cc)
  // ----
  const newByteControllerRecord = () =>
    createRecord(Object.create(ReadableByteStreamController.prototype), 'ReadableByteStreamController', {});
  const byteControllerGetBYOBRequest = (controller) => {
    if (controller.byobRequest === null && controller.pendingPullIntos.length > 0) {
      const firstDescriptor = controller.pendingPullIntos[0];
      const view = new Uint8Array(
        firstDescriptor.buffer,
        firstDescriptor.byteOffset + firstDescriptor.bytesFilled,
        firstDescriptor.byteLength - firstDescriptor.bytesFilled);
      const request = createRecord(Object.create(ReadableStreamBYOBRequest.prototype), 'ReadableStreamBYOBRequest', {
        controller,
        view,
      });
      controller.byobRequest = request;
    }
    return controller.byobRequest;
  };
  const byteControllerGetDesiredSize = (controller) => {
    const state = controller.stream.state;
    if (state === 'errored') return null;
    if (state === 'closed') return 0;
    return controller.strategyHWM - controller.queueTotalSize;
  };
  const byteControllerShouldCallPull = (controller) => {
    const stream = controller.stream;
    if (stream.state !== 'readable') return false;
    if (controller.closeRequested) return false;
    if (!controller.started) return false;
    if (hasDefaultReader(stream) && getNumReadRequests(stream) > 0) return true;
    if (hasBYOBReader(stream) && getNumReadIntoRequests(stream) > 0) return true;
    return byteControllerGetDesiredSize(controller) > 0;
  };
  const byteControllerCallPullIfNeeded = (controller) => {
    if (!byteControllerShouldCallPull(controller)) return;
    if (controller.pulling) {
      controller.pullAgain = true;
      return;
    }
    controller.pulling = true;
    const pullPromise = controller.pullAlgorithm();
    uponPromise(pullPromise, () => {
      controller.pulling = false;
      if (controller.pullAgain) {
        controller.pullAgain = false;
        byteControllerCallPullIfNeeded(controller);
      }
    }, (error) => byteControllerError(controller, error));
  };
  const byteControllerClearAlgorithms = (controller) => {
    controller.pullAlgorithm = undefined;
    controller.cancelAlgorithm = undefined;
  };
  const byteControllerInvalidateBYOBRequest = (controller) => {
    if (controller.byobRequest === null) return;
    controller.byobRequest.controller = undefined;
    controller.byobRequest.view = null;
    controller.byobRequest = null;
  };
  const byteControllerClearPendingPullIntos = (controller) => {
    byteControllerInvalidateBYOBRequest(controller);
    controller.pendingPullIntos = [];
  };
  const byteControllerClose = (controller) => {
    const stream = controller.stream;
    if (controller.closeRequested || stream.state !== 'readable') return;
    if (controller.queueTotalSize > 0) {
      controller.closeRequested = true;
      return;
    }
    if (controller.pendingPullIntos.length > 0) {
      const firstPendingPullInto = controller.pendingPullIntos[0];
      if (firstPendingPullInto.bytesFilled % firstPendingPullInto.elementSize !== 0) {
        const error = new TypeError('Insufficient bytes to fill elements in the given buffer');
        byteControllerError(controller, error);
        throw error;
      }
    }
    byteControllerClearAlgorithms(controller);
    readableStreamClose(stream);
  };
  const byteControllerError = (controller, error) => {
    const stream = controller.stream;
    if (stream.state !== 'readable') return;
    byteControllerClearPendingPullIntos(controller);
    resetQueue(controller);
    byteControllerClearAlgorithms(controller);
    readableStreamError(stream, error);
  };
  const byteControllerEnqueueChunkToQueue = (controller, buffer, byteOffset, byteLength) => {
    controller.queue.push({ buffer, byteOffset, byteLength });
    controller.queueTotalSize += byteLength;
  };
  const byteControllerEnqueueClonedChunkToQueue = (controller, buffer, byteOffset, byteLength) => {
    let cloneResult;
    try {
      cloneResult = buffer.slice(byteOffset, byteOffset + byteLength);
    } catch (error) {
      byteControllerError(controller, error);
      throw error;
    }
    byteControllerEnqueueChunkToQueue(controller, cloneResult, 0, byteLength);
  };
  const byteControllerEnqueueDetachedPullIntoToQueue = (controller, pullIntoDescriptor) => {
    if (pullIntoDescriptor.bytesFilled > 0) {
      byteControllerEnqueueClonedChunkToQueue(
        controller, pullIntoDescriptor.buffer, pullIntoDescriptor.byteOffset, pullIntoDescriptor.bytesFilled);
    }
    byteControllerShiftPendingPullInto(controller);
  };
  const byteControllerShiftPendingPullInto = (controller) => controller.pendingPullIntos.shift();
  const convertPullIntoDescriptor = (pullIntoDescriptor) => {
    const { bytesFilled, elementSize } = pullIntoDescriptor;
    return new pullIntoDescriptor.viewConstructor(
      pullIntoDescriptor.buffer, pullIntoDescriptor.byteOffset, bytesFilled / elementSize);
  };
  const byteControllerCommitPullIntoDescriptor = (stream, pullIntoDescriptor) => {
    let done = false;
    if (stream.state === 'closed') done = true;
    const filledView = convertPullIntoDescriptor(pullIntoDescriptor);
    if (pullIntoDescriptor.readerType === 'default') {
      readableStreamFulfillReadRequest(stream, filledView, done);
    } else {
      readableStreamFulfillReadIntoRequest(stream, filledView, done);
    }
  };
  const byteControllerFillHeadPullIntoDescriptor = (controller, size, pullIntoDescriptor) => {
    pullIntoDescriptor.bytesFilled += size;
  };
  const byteControllerFillPullIntoDescriptorFromQueue = (controller, pullIntoDescriptor) => {
    const maxBytesToCopy = Math.min(controller.queueTotalSize, pullIntoDescriptor.byteLength - pullIntoDescriptor.bytesFilled);
    const maxBytesFilled = pullIntoDescriptor.bytesFilled + maxBytesToCopy;
    let totalBytesToCopyRemaining = maxBytesToCopy;
    let ready = false;
    const remainderBytes = maxBytesFilled % pullIntoDescriptor.elementSize;
    const maxAlignedBytes = maxBytesFilled - remainderBytes;
    if (maxAlignedBytes >= pullIntoDescriptor.minimumFill) {
      totalBytesToCopyRemaining = maxAlignedBytes - pullIntoDescriptor.bytesFilled;
      ready = true;
    }
    const queue = controller.queue;
    while (totalBytesToCopyRemaining > 0) {
      const headOfQueue = queue[0];
      const bytesToCopy = Math.min(totalBytesToCopyRemaining, headOfQueue.byteLength);
      const destStart = pullIntoDescriptor.byteOffset + pullIntoDescriptor.bytesFilled;
      copyBytes(pullIntoDescriptor.buffer, destStart, headOfQueue.buffer, headOfQueue.byteOffset, bytesToCopy);
      if (headOfQueue.byteLength === bytesToCopy) {
        queue.shift();
      } else {
        headOfQueue.byteOffset += bytesToCopy;
        headOfQueue.byteLength -= bytesToCopy;
      }
      controller.queueTotalSize -= bytesToCopy;
      byteControllerFillHeadPullIntoDescriptor(controller, bytesToCopy, pullIntoDescriptor);
      totalBytesToCopyRemaining -= bytesToCopy;
    }
    return ready;
  };
  const byteControllerFillReadRequestFromQueue = (controller, request) => {
    const entry = controller.queue.shift();
    controller.queueTotalSize -= entry.byteLength;
    byteControllerHandleQueueDrain(controller);
    request.chunk(new Uint8Array(entry.buffer, entry.byteOffset, entry.byteLength));
  };
  const byteControllerHandleQueueDrain = (controller) => {
    if (controller.queueTotalSize === 0 && controller.closeRequested) {
      byteControllerClearAlgorithms(controller);
      readableStreamClose(controller.stream);
    } else {
      byteControllerCallPullIfNeeded(controller);
    }
  };
  const byteControllerProcessPullIntoDescriptorsUsingQueue = (controller) => {
    while (controller.pendingPullIntos.length > 0) {
      if (controller.queueTotalSize === 0) return;
      const pullIntoDescriptor = controller.pendingPullIntos[0];
      if (byteControllerFillPullIntoDescriptorFromQueue(controller, pullIntoDescriptor)) {
        byteControllerShiftPendingPullInto(controller);
        byteControllerCommitPullIntoDescriptor(controller.stream, pullIntoDescriptor);
      }
    }
  };
  const byteControllerProcessReadRequestsUsingQueue = (controller) => {
    const reader = controller.stream.reader;
    while (reader.readRequests.length > 0) {
      if (controller.queueTotalSize === 0) return;
      const request = reader.readRequests.shift();
      byteControllerFillReadRequestFromQueue(controller, request);
    }
  };
  const byteControllerPullInto = (controller, view, min, readIntoRequest) => {
    const stream = controller.stream;
    let elementSize = 1;
    if (!(view instanceof DataView)) elementSize = view.constructor.BYTES_PER_ELEMENT;
    const minimumFill = min * elementSize;
    const ctor = viewConstructorOf(view);
    const byteOffset = view.byteOffset;
    const byteLength = view.byteLength;
    let buffer;
    try {
      buffer = transferBuffer(view.buffer);
    } catch (error) {
      readIntoRequest.error(error);
      return;
    }
    const pullIntoDescriptor = {
      buffer,
      bufferByteLength: buffer.byteLength,
      byteOffset,
      byteLength,
      bytesFilled: 0,
      minimumFill,
      elementSize,
      viewConstructor: ctor,
      readerType: 'byob',
    };
    if (controller.pendingPullIntos.length > 0) {
      controller.pendingPullIntos.push(pullIntoDescriptor);
      readableStreamAddReadIntoRequest(stream, readIntoRequest);
      return;
    }
    if (stream.state === 'closed') {
      const emptyView = new ctor(pullIntoDescriptor.buffer, pullIntoDescriptor.byteOffset, 0);
      readIntoRequest.close(emptyView);
      return;
    }
    if (controller.queueTotalSize > 0) {
      if (byteControllerFillPullIntoDescriptorFromQueue(controller, pullIntoDescriptor)) {
        const filledView = convertPullIntoDescriptor(pullIntoDescriptor);
        byteControllerHandleQueueDrain(controller);
        readIntoRequest.chunk(filledView);
        return;
      }
      if (controller.closeRequested) {
        const error = new TypeError('Insufficient bytes to fill elements in the given buffer');
        byteControllerError(controller, error);
        readIntoRequest.error(error);
        return;
      }
    }
    controller.pendingPullIntos.push(pullIntoDescriptor);
    readableStreamAddReadIntoRequest(stream, readIntoRequest);
    byteControllerCallPullIfNeeded(controller);
  };
  const byteControllerRespondInClosedState = (controller, firstDescriptor) => {
    if (firstDescriptor.readerType === 'none') byteControllerShiftPendingPullInto(controller);
    const stream = controller.stream;
    if (hasBYOBReader(stream)) {
      while (getNumReadIntoRequests(stream) > 0) {
        const pullIntoDescriptor = byteControllerShiftPendingPullInto(controller);
        byteControllerCommitPullIntoDescriptor(stream, pullIntoDescriptor);
      }
    }
  };
  const byteControllerRespondInReadableState = (controller, bytesWritten, pullIntoDescriptor) => {
    byteControllerFillHeadPullIntoDescriptor(controller, bytesWritten, pullIntoDescriptor);
    if (pullIntoDescriptor.readerType === 'none') {
      byteControllerEnqueueDetachedPullIntoToQueue(controller, pullIntoDescriptor);
      byteControllerProcessPullIntoDescriptorsUsingQueue(controller);
      return;
    }
    if (pullIntoDescriptor.bytesFilled < pullIntoDescriptor.minimumFill) return;
    byteControllerShiftPendingPullInto(controller);
    const remainderSize = pullIntoDescriptor.bytesFilled % pullIntoDescriptor.elementSize;
    if (remainderSize > 0) {
      const end = pullIntoDescriptor.byteOffset + pullIntoDescriptor.bytesFilled;
      byteControllerEnqueueClonedChunkToQueue(controller, pullIntoDescriptor.buffer, end - remainderSize, remainderSize);
    }
    pullIntoDescriptor.bytesFilled -= remainderSize;
    byteControllerCommitPullIntoDescriptor(controller.stream, pullIntoDescriptor);
    byteControllerProcessPullIntoDescriptorsUsingQueue(controller);
  };
  const byteControllerRespondInternal = (controller, bytesWritten) => {
    const firstDescriptor = controller.pendingPullIntos[0];
    byteControllerInvalidateBYOBRequest(controller);
    const state = controller.stream.state;
    if (state === 'closed') {
      byteControllerRespondInClosedState(controller, firstDescriptor);
    } else {
      byteControllerRespondInReadableState(controller, bytesWritten, firstDescriptor);
    }
    byteControllerCallPullIfNeeded(controller);
  };
  const byteControllerRespond = (controller, bytesWritten) => {
    const firstDescriptor = controller.pendingPullIntos[0];
    const state = controller.stream.state;
    if (state === 'closed') {
      if (bytesWritten !== 0) throw new TypeError('bytesWritten must be 0 when calling respond() on a closed stream');
    } else {
      if (bytesWritten === 0) throw new TypeError('bytesWritten must be greater than 0 when calling respond() on a readable stream');
      if (firstDescriptor.bytesFilled + bytesWritten > firstDescriptor.byteLength) {
        throw new RangeError('bytesWritten out of range');
      }
    }
    firstDescriptor.buffer = transferBuffer(firstDescriptor.buffer);
    byteControllerRespondInternal(controller, bytesWritten);
  };
  const byteControllerRespondWithNewView = (controller, view) => {
    const firstDescriptor = controller.pendingPullIntos[0];
    const state = controller.stream.state;
    if (state === 'closed') {
      if (view.byteLength !== 0) throw new TypeError('The view\'s length must be 0 when calling respondWithNewView() on a closed stream');
    } else if (view.byteLength === 0) {
      throw new TypeError('The view\'s length must be greater than 0 when calling respondWithNewView() on a readable stream');
    }
    if (firstDescriptor.byteOffset + firstDescriptor.bytesFilled !== view.byteOffset) {
      throw new RangeError('The region specified by view does not match byobRequest');
    }
    if (firstDescriptor.bufferByteLength !== view.buffer.byteLength) {
      throw new RangeError('The buffer of view has different capacity than byobRequest');
    }
    if (firstDescriptor.bytesFilled + view.byteLength > firstDescriptor.byteLength) {
      throw new RangeError('The region specified by view is larger than byobRequest');
    }
    const viewByteLength = view.byteLength;
    firstDescriptor.buffer = transferBuffer(view.buffer);
    byteControllerRespondInternal(controller, viewByteLength);
  };
  const byteControllerEnqueue = (controller, chunk) => {
    const stream = controller.stream;
    if (controller.closeRequested || stream.state !== 'readable') return;
    const { buffer, byteOffset, byteLength } = chunk;
    if (isDetached(buffer)) throw new TypeError('chunk\'s buffer is detached and so cannot be enqueued');
    const transferredBuffer = transferBuffer(buffer);
    if (controller.pendingPullIntos.length > 0) {
      const firstPendingPullInto = controller.pendingPullIntos[0];
      if (isDetached(firstPendingPullInto.buffer)) {
        throw new TypeError('The BYOB request\'s buffer has been detached and so cannot be filled with an enqueued chunk');
      }
      byteControllerInvalidateBYOBRequest(controller);
      firstPendingPullInto.buffer = transferBuffer(firstPendingPullInto.buffer);
      if (firstPendingPullInto.readerType === 'none') {
        byteControllerEnqueueDetachedPullIntoToQueue(controller, firstPendingPullInto);
      }
    }
    if (hasDefaultReader(stream)) {
      byteControllerProcessReadRequestsUsingQueue(controller);
      if (getNumReadRequests(stream) === 0) {
        byteControllerEnqueueChunkToQueue(controller, transferredBuffer, byteOffset, byteLength);
      } else {
        if (controller.pendingPullIntos.length > 0) byteControllerShiftPendingPullInto(controller);
        const transferredView = new Uint8Array(transferredBuffer, byteOffset, byteLength);
        readableStreamFulfillReadRequest(stream, transferredView, false);
      }
    } else if (hasBYOBReader(stream)) {
      byteControllerEnqueueChunkToQueue(controller, transferredBuffer, byteOffset, byteLength);
      byteControllerProcessPullIntoDescriptorsUsingQueue(controller);
    } else {
      byteControllerEnqueueChunkToQueue(controller, transferredBuffer, byteOffset, byteLength);
    }
    byteControllerCallPullIfNeeded(controller);
  };
  const setUpByteController = (stream, controller, startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark, autoAllocateChunkSize) => {
    controller.stream = stream;
    controller.pullAgain = false;
    controller.pulling = false;
    controller.byobRequest = null;
    resetQueue(controller);
    controller.closeRequested = false;
    controller.started = false;
    controller.strategyHWM = highWaterMark;
    controller.pullAlgorithm = pullAlgorithm;
    controller.cancelAlgorithm = cancelAlgorithm;
    controller.autoAllocateChunkSize = autoAllocateChunkSize;
    controller.pendingPullIntos = [];
    controller.cancelSteps = (reason) => {
      byteControllerClearPendingPullIntos(controller);
      resetQueue(controller);
      const result = controller.cancelAlgorithm(reason);
      byteControllerClearAlgorithms(controller);
      return result;
    };
    controller.pullSteps = (request) => {
      if (controller.queueTotalSize > 0) {
        byteControllerFillReadRequestFromQueue(controller, request);
        return;
      }
      const autoAllocate = controller.autoAllocateChunkSize;
      if (autoAllocate !== undefined) {
        let buffer;
        try {
          buffer = new ArrayBuffer(autoAllocate);
        } catch (error) {
          request.error(error);
          return;
        }
        controller.pendingPullIntos.push({
          buffer,
          bufferByteLength: autoAllocate,
          byteOffset: 0,
          byteLength: autoAllocate,
          bytesFilled: 0,
          minimumFill: 1,
          elementSize: 1,
          viewConstructor: Uint8Array,
          readerType: 'default',
        });
      }
      readableStreamAddReadRequest(stream, request);
      byteControllerCallPullIfNeeded(controller);
    };
    controller.releaseSteps = () => {
      if (controller.pendingPullIntos.length > 0) {
        const firstPendingPullInto = controller.pendingPullIntos[0];
        firstPendingPullInto.readerType = 'none';
        controller.pendingPullIntos = [firstPendingPullInto];
      }
    };
    stream.controller = controller;
    const startResult = startAlgorithm();
    uponPromise(resolvedWith(startResult), () => {
      controller.started = true;
      byteControllerCallPullIfNeeded(controller);
    }, (error) => byteControllerError(controller, error));
  };
  const setUpByteControllerFromSource = (stream, source, dictionary, highWaterMark) => {
    const controller = newByteControllerRecord();
    let startAlgorithm = () => undefined;
    let pullAlgorithm = () => resolvedWith(undefined);
    let cancelAlgorithm = () => resolvedWith(undefined);
    if (dictionary.start !== undefined) startAlgorithm = () => Reflect.apply(dictionary.start, source, [controller.object]);
    if (dictionary.pull !== undefined) pullAlgorithm = () => promiseCall(dictionary.pull, source, [controller.object]);
    if (dictionary.cancel !== undefined) cancelAlgorithm = (reason) => promiseCall(dictionary.cancel, source, [reason]);
    const autoAllocateChunkSize = dictionary.autoAllocateChunkSize;
    if (autoAllocateChunkSize === 0) throw new TypeError('autoAllocateChunkSize must be greater than 0');
    setUpByteController(stream, controller, startAlgorithm, pullAlgorithm, cancelAlgorithm, highWaterMark, autoAllocateChunkSize);
  };

  // ---- tee (ReadableStreamDefaultTee / ReadableByteStreamTee, tee_engine)
  // ----
  const readableStreamTee = (stream, cloneForBranch2) => {
    if (stream.controller.kind === 'ReadableByteStreamController') return readableByteStreamTee(stream);
    return readableStreamDefaultTee(stream, cloneForBranch2);
  };
  const readableStreamDefaultTee = (stream, cloneForBranch2) => {
    const reader = acquireDefaultReader(stream);
    let reading = false;
    let readAgain = false;
    let canceled1 = false;
    let canceled2 = false;
    let reason1;
    let reason2;
    let branch1;
    let branch2;
    const cancelPromise = newPromise();
    const pullAlgorithm = () => {
      if (reading) {
        readAgain = true;
        return resolvedWith(undefined);
      }
      reading = true;
      defaultReaderRead(reader, {
        chunk: (chunk) => {
          queueMicro(() => {
            readAgain = false;
            const chunk1 = chunk;
            let chunk2 = chunk;
            if (!canceled2 && cloneForBranch2) {
              try {
                chunk2 = structuredCloneOriginal(chunk2);
              } catch (error) {
                defaultControllerError(branch1.controller, error);
                defaultControllerError(branch2.controller, error);
                cancelPromise.resolve(readableStreamCancel(stream, error));
                return;
              }
            }
            if (!canceled1) defaultControllerEnqueue(branch1.controller, chunk1);
            if (!canceled2) defaultControllerEnqueue(branch2.controller, chunk2);
            reading = false;
            if (readAgain) pullAlgorithm();
          });
        },
        close: () => {
          reading = false;
          if (!canceled1) defaultControllerClose(branch1.controller);
          if (!canceled2) defaultControllerClose(branch2.controller);
          if (!canceled1 || !canceled2) cancelPromise.resolve(undefined);
        },
        error: () => {
          reading = false;
        },
      });
      return resolvedWith(undefined);
    };
    const cancel1Algorithm = (reason) => {
      canceled1 = true;
      reason1 = reason;
      if (canceled2) cancelPromise.resolve(readableStreamCancel(stream, [reason1, reason2]));
      return cancelPromise.promise;
    };
    const cancel2Algorithm = (reason) => {
      canceled2 = true;
      reason2 = reason;
      if (canceled1) cancelPromise.resolve(readableStreamCancel(stream, [reason1, reason2]));
      return cancelPromise.promise;
    };
    const startAlgorithm = () => undefined;
    branch1 = createReadableStream(startAlgorithm, pullAlgorithm, cancel1Algorithm);
    branch2 = createReadableStream(startAlgorithm, pullAlgorithm, cancel2Algorithm);
    uponRejection(reader.closed.promise, (error) => {
      defaultControllerError(branch1.controller, error);
      defaultControllerError(branch2.controller, error);
      if (!canceled1 || !canceled2) cancelPromise.resolve(undefined);
    });
    return [branch1, branch2];
  };
  const readableByteStreamTee = (stream) => {
    let reader = acquireDefaultReader(stream);
    let reading = false;
    let readAgainForBranch1 = false;
    let readAgainForBranch2 = false;
    let canceled1 = false;
    let canceled2 = false;
    let reason1;
    let reason2;
    let branch1;
    let branch2;
    const cancelPromise = newPromise();
    const forwardReaderError = (thisReader) => {
      uponRejection(thisReader.closed.promise, (error) => {
        if (thisReader !== reader) return;
        byteControllerError(branch1.controller, error);
        byteControllerError(branch2.controller, error);
        if (!canceled1 || !canceled2) cancelPromise.resolve(undefined);
      });
    };
    const pullWithDefaultReader = () => {
      if (reader.kind === 'ReadableStreamBYOBReader') {
        byobReaderRelease(reader);
        reader = acquireDefaultReader(stream);
        forwardReaderError(reader);
      }
      defaultReaderRead(reader, {
        chunk: (chunk) => {
          queueMicro(() => {
            readAgainForBranch1 = false;
            readAgainForBranch2 = false;
            const chunk1 = chunk;
            let chunk2 = chunk;
            if (!canceled1 && !canceled2) {
              try {
                chunk2 = cloneAsUint8Array(chunk);
              } catch (error) {
                byteControllerError(branch1.controller, error);
                byteControllerError(branch2.controller, error);
                cancelPromise.resolve(readableStreamCancel(stream, error));
                return;
              }
            }
            if (!canceled1) byteControllerEnqueue(branch1.controller, chunk1);
            if (!canceled2) byteControllerEnqueue(branch2.controller, chunk2);
            reading = false;
            if (readAgainForBranch1) pull1Algorithm();
            else if (readAgainForBranch2) pull2Algorithm();
          });
        },
        close: () => {
          reading = false;
          if (!canceled1) byteControllerClose(branch1.controller);
          if (!canceled2) byteControllerClose(branch2.controller);
          if (branch1.controller.pendingPullIntos.length > 0) byteControllerRespond(branch1.controller, 0);
          if (branch2.controller.pendingPullIntos.length > 0) byteControllerRespond(branch2.controller, 0);
          if (!canceled1 || !canceled2) cancelPromise.resolve(undefined);
        },
        error: () => {
          reading = false;
        },
      });
    };
    const pullWithBYOBReader = (view, forBranch2) => {
      if (reader.kind === 'ReadableStreamDefaultReader') {
        defaultReaderRelease(reader);
        reader = acquireBYOBReader(stream);
        forwardReaderError(reader);
      }
      const byobBranch = forBranch2 ? branch2 : branch1;
      const otherBranch = forBranch2 ? branch1 : branch2;
      byobReaderRead(reader, view, 1, {
        chunk: (chunk) => {
          queueMicro(() => {
            readAgainForBranch1 = false;
            readAgainForBranch2 = false;
            const byobCanceled = forBranch2 ? canceled2 : canceled1;
            const otherCanceled = forBranch2 ? canceled1 : canceled2;
            if (!otherCanceled) {
              let clonedChunk;
              try {
                clonedChunk = cloneAsUint8Array(chunk);
              } catch (error) {
                byteControllerError(byobBranch.controller, error);
                byteControllerError(otherBranch.controller, error);
                cancelPromise.resolve(readableStreamCancel(stream, error));
                return;
              }
              if (!byobCanceled) byteControllerRespondWithNewView(byobBranch.controller, chunk);
              byteControllerEnqueue(otherBranch.controller, clonedChunk);
            } else if (!byobCanceled) {
              byteControllerRespondWithNewView(byobBranch.controller, chunk);
            }
            reading = false;
            if (readAgainForBranch1) pull1Algorithm();
            else if (readAgainForBranch2) pull2Algorithm();
          });
        },
        close: (chunk) => {
          reading = false;
          const byobCanceled = forBranch2 ? canceled2 : canceled1;
          const otherCanceled = forBranch2 ? canceled1 : canceled2;
          if (!byobCanceled) byteControllerClose(byobBranch.controller);
          if (!otherCanceled) byteControllerClose(otherBranch.controller);
          if (chunk !== undefined) {
            if (!byobCanceled) byteControllerRespondWithNewView(byobBranch.controller, chunk);
            if (!otherCanceled && otherBranch.controller.pendingPullIntos.length > 0) {
              byteControllerRespond(otherBranch.controller, 0);
            }
          }
          if (!byobCanceled || !otherCanceled) cancelPromise.resolve(undefined);
        },
        error: () => {
          reading = false;
        },
      });
    };
    const pull1Algorithm = () => {
      if (reading) {
        readAgainForBranch1 = true;
        return resolvedWith(undefined);
      }
      reading = true;
      const byobRequest = byteControllerGetBYOBRequest(branch1.controller);
      if (byobRequest === null) pullWithDefaultReader();
      else pullWithBYOBReader(byobRequest.view, false);
      return resolvedWith(undefined);
    };
    const pull2Algorithm = () => {
      if (reading) {
        readAgainForBranch2 = true;
        return resolvedWith(undefined);
      }
      reading = true;
      const byobRequest = byteControllerGetBYOBRequest(branch2.controller);
      if (byobRequest === null) pullWithDefaultReader();
      else pullWithBYOBReader(byobRequest.view, true);
      return resolvedWith(undefined);
    };
    const cancel1Algorithm = (reason) => {
      canceled1 = true;
      reason1 = reason;
      if (canceled2) cancelPromise.resolve(readableStreamCancel(stream, [reason1, reason2]));
      return cancelPromise.promise;
    };
    const cancel2Algorithm = (reason) => {
      canceled2 = true;
      reason2 = reason;
      if (canceled1) cancelPromise.resolve(readableStreamCancel(stream, [reason1, reason2]));
      return cancelPromise.promise;
    };
    const startAlgorithm = () => undefined;
    branch1 = createReadableByteStream(startAlgorithm, pull1Algorithm, cancel1Algorithm);
    branch2 = createReadableByteStream(startAlgorithm, pull2Algorithm, cancel2Algorithm);
    forwardReaderError(reader);
    return [branch1, branch2];
  };

  // ---- pipeTo (ReadableStreamPipeTo, pipe_to_engine) ----
  const readableStreamPipeTo = (source, dest, preventClose, preventAbort, preventCancel, signal) => {
    const reader = acquireDefaultReader(source);
    const writer = acquireWritableStreamDefaultWriter(dest);
    source.disturbed = true;
    let shuttingDown = false;
    let currentWrite = resolvedWith(undefined);
    const promise = newPromise();
    let abortAlgorithm;
    const finalize = (isError, error) => {
      writableStreamDefaultWriterRelease(writer);
      defaultReaderRelease(reader);
      if (signal !== undefined) signal.removeEventListener('abort', abortAlgorithm);
      if (isError) promise.reject(error);
      else promise.resolve(undefined);
    };
    const waitForWritesToFinish = () => {
      const oldCurrentWrite = currentWrite;
      return transformPromiseWith(currentWrite,
        () => (oldCurrentWrite !== currentWrite ? waitForWritesToFinish() : undefined));
    };
    const shutdownWithAnAction = (action, originalIsError, originalError) => {
      if (shuttingDown) return;
      shuttingDown = true;
      const doTheRest = () => {
        uponPromise(action(),
          () => finalize(originalIsError, originalError),
          (newError) => finalize(true, newError));
      };
      if (dest.state === 'writable' && !writableStreamCloseQueuedOrInFlight(dest)) {
        uponFulfillment(waitForWritesToFinish(), doTheRest);
      } else {
        doTheRest();
      }
    };
    const shutdown = (isError, error) => {
      if (shuttingDown) return;
      shuttingDown = true;
      if (dest.state === 'writable' && !writableStreamCloseQueuedOrInFlight(dest)) {
        uponFulfillment(waitForWritesToFinish(), () => finalize(isError, error));
      } else {
        finalize(isError, error);
      }
    };
    if (signal !== undefined) {
      abortAlgorithm = () => {
        const error = signal.reason;
        const actions = [];
        if (!preventAbort) {
          actions.push(() => (dest.state === 'writable' ? writableStreamAbort(dest, error) : resolvedWith(undefined)));
        }
        if (!preventCancel) {
          actions.push(() => (source.state === 'readable' ? readableStreamCancel(source, error) : resolvedWith(undefined)));
        }
        shutdownWithAnAction(() => PromiseCtor.all(actions.map((action) => action())), true, error);
      };
      if (signal.aborted) {
        abortAlgorithm();
        return promise.promise;
      }
      signal.addEventListener('abort', abortAlgorithm);
    }
    const isOrBecomesErrored = (stream, streamPromise, action) => {
      if (stream.state === 'errored') action(stream.storedError);
      else uponRejection(streamPromise, action);
    };
    const isOrBecomesClosed = (stream, streamPromise, action) => {
      if (stream.state === 'closed') action();
      else uponFulfillment(streamPromise, action);
    };
    const pipeStep = () => {
      if (shuttingDown) return resolvedWith(true);
      return transformPromiseWith(writer.readyPromise.promise, () => {
        const read = newPromise();
        defaultReaderRead(reader, {
          chunk: (chunk) => {
            currentWrite = transformPromiseWith(writableStreamDefaultWriterWrite(writer, chunk), undefined, () => {});
            read.resolve(false);
          },
          close: () => read.resolve(true),
          error: read.reject,
        });
        return read.promise;
      });
    };
    const pipeLoop = () => {
      uponPromise(pipeStep(), (done) => {
        if (!done) pipeLoop();
      }, () => {});
    };
    // Errors must be propagated forward.
    isOrBecomesErrored(source, reader.closed.promise, (storedError) => {
      if (!preventAbort) shutdownWithAnAction(() => writableStreamAbort(dest, storedError), true, storedError);
      else shutdown(true, storedError);
    });
    // Errors must be propagated backward.
    isOrBecomesErrored(dest, writer.closedPromise.promise, (storedError) => {
      if (!preventCancel) shutdownWithAnAction(() => readableStreamCancel(source, storedError), true, storedError);
      else shutdown(true, storedError);
    });
    // Closing must be propagated forward.
    isOrBecomesClosed(source, reader.closed.promise, () => {
      if (!preventClose) shutdownWithAnAction(() => writableStreamDefaultWriterCloseWithErrorPropagation(writer));
      else shutdown();
    });
    // Closing must be propagated backward.
    if (writableStreamCloseQueuedOrInFlight(dest) || dest.state === 'closed') {
      const destClosed = new TypeError('the destination writable stream closed before all data could be piped to it');
      if (!preventCancel) shutdownWithAnAction(() => readableStreamCancel(source, destClosed), true, destClosed);
      else shutdown(true, destClosed);
    }
    setHandled(promise.promise);
    pipeLoop();
    return promise.promise;
  };

  // ---- the UnderlyingSource dictionary conversion ----
  const toUnderlyingSource = (source) => {
    const dictionary = {};
    if (source === null) return dictionary;
    const autoAllocateChunkSize = source.autoAllocateChunkSize;
    if (autoAllocateChunkSize !== undefined) {
      dictionary.autoAllocateChunkSize = toEnforcedULongLong(autoAllocateChunkSize, 'autoAllocateChunkSize');
    }
    dictionary.cancel = callbackMember(source, 'cancel', 'ReadableStream', 'UnderlyingSource');
    dictionary.pull = callbackMember(source, 'pull', 'ReadableStream', 'UnderlyingSource');
    dictionary.start = callbackMember(source, 'start', 'ReadableStream', 'UnderlyingSource');
    const type = source.type;
    if (type !== undefined) {
      const text = String(type);
      if (text !== 'bytes') {
        throw new TypeError(`Failed to construct 'ReadableStream': Failed to read the 'type' property from 'UnderlyingSource': The provided value '${text}' is not a valid enum value of type ReadableStreamType.`);
      }
      dictionary.type = text;
    }
    return dictionary;
  };

  class ReadableStream {
    constructor(underlyingSource = undefined, strategy = undefined) {
      let source = underlyingSource;
      if (source === undefined) source = null;
      else if (!isObject(source)) {
        throw new TypeError("Failed to construct 'ReadableStream': The provided value is not of type 'object'.");
      }
      const strategyDictionary = toStrategy(strategy, 'ReadableStream');
      const dictionary = toUnderlyingSource(source);
      const stream = initializeReadableStream(this);
      if (dictionary.type === 'bytes') {
        if (strategyDictionary.size !== undefined) {
          throw new RangeError('The strategy for a byte stream cannot have a size function');
        }
        const highWaterMark = extractHighWaterMark(strategyDictionary, 0);
        setUpByteControllerFromSource(stream, source, dictionary, highWaterMark);
      } else {
        const sizeAlgorithm = extractSizeAlgorithm(strategyDictionary);
        const highWaterMark = extractHighWaterMark(strategyDictionary, 1);
        setUpDefaultControllerFromSource(stream, source, dictionary, highWaterMark, sizeAlgorithm);
      }
    }
    static from(asyncIterable) {
      return readableStreamFromIterable(asyncIterable).object;
    }
    get locked() {
      return isLocked(brand(this, 'ReadableStream'));
    }
    cancel(reason = undefined) {
      const stream = brandPromise(this, 'ReadableStream');
      if (stream === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (isLocked(stream)) return rejectedWith(new TypeError('Cannot cancel a locked stream'));
      return readableStreamCancel(stream, reason);
    }
    getReader(options = undefined) {
      const stream = brand(this, 'ReadableStream');
      let mode;
      if (options !== undefined && options !== null) {
        if (!isObject(options)) {
          throw failed('ReadableStream', 'getReader', "The provided value is not of type 'ReadableStreamGetReaderOptions'.");
        }
        if (options.mode !== undefined) {
          mode = String(options.mode);
          if (mode !== 'byob') {
            throw failed('ReadableStream', 'getReader', `Failed to read the 'mode' property from 'ReadableStreamGetReaderOptions': The provided value '${mode}' is not a valid enum value of type ReadableStreamReaderMode.`);
          }
        }
      }
      if (mode === undefined) return acquireDefaultReader(stream).object;
      return acquireBYOBReader(stream).object;
    }
    pipeThrough(transform, options = undefined) {
      const stream = brand(this, 'ReadableStream');
      required('ReadableStream', 'pipeThrough', 1, arguments);
      if (!isObject(transform)) {
        throw failed('ReadableStream', 'pipeThrough', "The provided value is not of type 'ReadableWritablePair'.");
      }
      const readable = slotOf(transform.readable, 'ReadableStream');
      if (readable === undefined) {
        throw failed('ReadableStream', 'pipeThrough', "Failed to read the 'readable' property from 'ReadableWritablePair': Required member is undefined.");
      }
      const writable = slotOf(transform.writable, 'WritableStream');
      if (writable === undefined) {
        throw failed('ReadableStream', 'pipeThrough', "Failed to read the 'writable' property from 'ReadableWritablePair': Required member is undefined.");
      }
      const pipeOptions = toPipeOptions(options);
      if (isLocked(stream)) throw failed('ReadableStream', 'pipeThrough', 'Cannot pipe a locked stream');
      if (isWritableStreamLocked(writable)) throw failed('ReadableStream', 'pipeThrough', 'Cannot pipe to a locked stream');
      const promise = readableStreamPipeTo(stream, writable, pipeOptions.preventClose,
        pipeOptions.preventAbort, pipeOptions.preventCancel, pipeOptions.signal);
      setHandled(promise);
      return readable.object;
    }
    pipeTo(destination, options = undefined) {
      const stream = brandPromise(this, 'ReadableStream');
      if (stream === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      const dest = slotOf(destination, 'WritableStream');
      if (dest === undefined) {
        return rejectedWith(failed('ReadableStream', 'pipeTo', "parameter 1 is not of type 'WritableStream'."));
      }
      let pipeOptions;
      try {
        pipeOptions = toPipeOptions(options);
      } catch (error) {
        return rejectedWith(error);
      }
      if (isLocked(stream)) return rejectedWith(new TypeError('Cannot pipe a locked stream'));
      if (isWritableStreamLocked(dest)) return rejectedWith(new TypeError('Cannot pipe to a locked stream'));
      return readableStreamPipeTo(stream, dest, pipeOptions.preventClose,
        pipeOptions.preventAbort, pipeOptions.preventCancel, pipeOptions.signal);
    }
    tee() {
      const stream = brand(this, 'ReadableStream');
      return readableStreamTee(stream, false).map((branch) => branch.object);
    }
    values(options = undefined) {
      const stream = brand(this, 'ReadableStream');
      const preventCancel = !!(options !== undefined && options !== null && options.preventCancel);
      return createAsyncIterator(stream, preventCancel);
    }
  }
  const toPipeOptions = (options) => {
    if (options === undefined || options === null) {
      return { preventAbort: false, preventCancel: false, preventClose: false, signal: undefined };
    }
    if (!isObject(options)) throw new TypeError("The provided value is not of type 'StreamPipeOptions'.");
    const preventAbort = !!options.preventAbort;
    const preventCancel = !!options.preventCancel;
    const preventClose = !!options.preventClose;
    let signal = options.signal;
    if (signal !== undefined && !(signal instanceof global.AbortSignal)) {
      throw new TypeError("Failed to read the 'signal' property from 'StreamPipeOptions': The provided value is not of type 'AbortSignal'.");
    }
    return { preventAbort, preventCancel, preventClose, signal };
  };
  defineValue(ReadableStream.prototype, Symbol.asyncIterator, ReadableStream.prototype.values);

  // The async iterator (ReadableStreamAsyncIteratorPrototype).
  const AsyncIteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype);
  const iteratorState = new WeakMap();
  const ReadableStreamAsyncIteratorPrototype = Object.create(AsyncIteratorPrototype);
  const createAsyncIterator = (stream, preventCancel) => {
    const reader = acquireDefaultReader(stream);
    const iterator = Object.create(ReadableStreamAsyncIteratorPrototype);
    iteratorState.set(iterator, { reader, preventCancel, ongoing: undefined, finished: false });
    return iterator;
  };
  const iteratorNextSteps = (state) => {
    if (state.finished) return resolvedWith({ value: undefined, done: true });
    const reader = state.reader;
    if (reader.stream === undefined) {
      return rejectedWith(new TypeError('Cannot get the next iteration result once the reader has been released'));
    }
    const promise = newPromise();
    defaultReaderRead(reader, {
      chunk: (chunk) => promise.resolve({ value: chunk, done: false }),
      close: () => {
        defaultReaderRelease(reader);
        state.finished = true;
        promise.resolve({ value: undefined, done: true });
      },
      error: (error) => {
        defaultReaderRelease(reader);
        state.finished = true;
        promise.reject(error);
      },
    });
    return promise.promise;
  };
  const iteratorReturnSteps = (state, value) => {
    if (state.finished) return resolvedWith({ value, done: true });
    state.finished = true;
    const reader = state.reader;
    if (reader.stream === undefined) return resolvedWith({ value, done: true });
    if (!state.preventCancel) {
      const result = readerGenericCancel(reader, value);
      defaultReaderRelease(reader);
      return transformPromiseWith(result, () => ({ value, done: true }));
    }
    defaultReaderRelease(reader);
    return resolvedWith({ value, done: true });
  };
  defineValue(ReadableStreamAsyncIteratorPrototype, 'next', function next() {
    const state = iteratorState.get(this);
    if (!state) return rejectedWith(new TypeError('Illegal invocation'));
    const run = () => iteratorNextSteps(state);
    state.ongoing = state.ongoing ? transformPromiseWith(state.ongoing, run, run) : run();
    return state.ongoing;
  });
  defineValue(ReadableStreamAsyncIteratorPrototype, 'return', function return_(value = undefined) {
    const state = iteratorState.get(this);
    if (!state) return rejectedWith(new TypeError('Illegal invocation'));
    const run = () => iteratorReturnSteps(state, value);
    state.ongoing = state.ongoing ? transformPromiseWith(state.ongoing, run, run) : run();
    return state.ongoing;
  });
  Object.defineProperty(ReadableStreamAsyncIteratorPrototype, Symbol.toStringTag, {
    value: 'ReadableStream AsyncIterator', configurable: true,
  });

  // ReadableStreamFromIterable
  const readableStreamFromIterable = (asyncIterable) => {
    let method = asyncIterable === undefined || asyncIterable === null ? undefined : asyncIterable[Symbol.asyncIterator];
    let iterator;
    if (method === undefined || method === null) {
      const syncMethod = asyncIterable === undefined || asyncIterable === null ? undefined : asyncIterable[Symbol.iterator];
      if (typeof syncMethod !== 'function') {
        throw new TypeError("Failed to execute 'from' on 'ReadableStream': The provided value is not async iterable.");
      }
      const syncIterator = Reflect.apply(syncMethod, asyncIterable, []);
      if (!isObject(syncIterator)) throw new TypeError('The iterator is not an object');
      const syncNext = syncIterator.next;
      iterator = {
        next() {
          const result = Reflect.apply(syncNext, syncIterator, []);
          if (!isObject(result)) throw new TypeError('The iterator result is not an object');
          return transformPromiseWith(resolvedWith(result.value), (value) => ({ value, done: !!result.done }));
        },
        return(value) {
          const returnMethod = syncIterator.return;
          if (returnMethod === undefined || returnMethod === null) return resolvedWith({ value, done: true });
          return resolvedWith(Reflect.apply(returnMethod, syncIterator, [value]));
        },
      };
    } else {
      if (typeof method !== 'function') throw new TypeError('@@asyncIterator is not callable');
      iterator = Reflect.apply(method, asyncIterable, []);
      if (!isObject(iterator)) throw new TypeError('The iterator is not an object');
    }
    const nextMethod = iterator.next;
    let stream;
    const pullAlgorithm = () => {
      let nextResult;
      try {
        nextResult = Reflect.apply(nextMethod, iterator, []);
      } catch (error) {
        return rejectedWith(error);
      }
      return transformPromiseWith(resolvedWith(nextResult), (iterResult) => {
        if (!isObject(iterResult)) throw new TypeError('The promise returned by the iterator.next() method must fulfill with an object');
        if (iterResult.done) {
          defaultControllerClose(stream.controller);
        } else {
          defaultControllerEnqueue(stream.controller, iterResult.value);
        }
      });
    };
    const cancelAlgorithm = (reason) => {
      let returnMethod;
      try {
        returnMethod = iterator.return;
      } catch (error) {
        return rejectedWith(error);
      }
      if (returnMethod === undefined || returnMethod === null) return resolvedWith(undefined);
      let returnResult;
      try {
        returnResult = Reflect.apply(returnMethod, iterator, [reason]);
      } catch (error) {
        return rejectedWith(error);
      }
      return transformPromiseWith(resolvedWith(returnResult), (iterResult) => {
        if (!isObject(iterResult)) throw new TypeError('The promise returned by the iterator.return() method must fulfill with an object');
      });
    };
    stream = createReadableStream(() => undefined, pullAlgorithm, cancelAlgorithm, 0);
    return stream;
  };

  class ReadableStreamDefaultReader {
    constructor(stream) {
      required('ReadableStreamDefaultReader', 'constructor', 1, arguments);
      const record = slotOf(stream, 'ReadableStream');
      if (record === undefined) {
        throw new TypeError("Failed to construct 'ReadableStreamDefaultReader': parameter 1 is not of type 'ReadableStream'.");
      }
      const reader = createRecord(this, 'ReadableStreamDefaultReader', {});
      setUpDefaultReader(reader, record);
    }
    get closed() {
      const reader = brandPromise(this, 'ReadableStreamDefaultReader');
      if (reader === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      return reader.closed.promise;
    }
    cancel(reason = undefined) {
      const reader = brandPromise(this, 'ReadableStreamDefaultReader');
      if (reader === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (reader.stream === undefined) {
        return rejectedWith(new TypeError('This readable stream reader has been released and cannot be used to cancel its previous owner stream'));
      }
      return readerGenericCancel(reader, reason);
    }
    read() {
      const reader = brandPromise(this, 'ReadableStreamDefaultReader');
      if (reader === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (reader.stream === undefined) {
        return rejectedWith(new TypeError('This readable stream reader has been released and cannot be used to read from its previous owner stream'));
      }
      const promise = newPromise();
      defaultReaderRead(reader, {
        chunk: (chunk) => promise.resolve({ value: chunk, done: false }),
        close: () => promise.resolve({ value: undefined, done: true }),
        error: (error) => promise.reject(error),
      });
      return promise.promise;
    }
    releaseLock() {
      const reader = brand(this, 'ReadableStreamDefaultReader');
      if (reader.stream === undefined) return;
      defaultReaderRelease(reader);
    }
  }

  class ReadableStreamBYOBReader {
    constructor(stream) {
      required('ReadableStreamBYOBReader', 'constructor', 1, arguments);
      const record = slotOf(stream, 'ReadableStream');
      if (record === undefined) {
        throw new TypeError("Failed to construct 'ReadableStreamBYOBReader': parameter 1 is not of type 'ReadableStream'.");
      }
      const reader = createRecord(this, 'ReadableStreamBYOBReader', {});
      setUpBYOBReader(reader, record);
    }
    get closed() {
      const reader = brandPromise(this, 'ReadableStreamBYOBReader');
      if (reader === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      return reader.closed.promise;
    }
    cancel(reason = undefined) {
      const reader = brandPromise(this, 'ReadableStreamBYOBReader');
      if (reader === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (reader.stream === undefined) {
        return rejectedWith(new TypeError('This readable stream reader has been released and cannot be used to cancel its previous owner stream'));
      }
      return readerGenericCancel(reader, reason);
    }
    read(view, options = undefined) {
      const reader = brandPromise(this, 'ReadableStreamBYOBReader');
      if (reader === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (!ArrayBuffer.isView(view)) {
        return rejectedWith(failed('ReadableStreamBYOBReader', 'read', "parameter 1 is not of type 'ArrayBufferView'."));
      }
      let min = 1;
      if (options !== undefined && options !== null) {
        if (!isObject(options)) {
          return rejectedWith(failed('ReadableStreamBYOBReader', 'read', "The provided value is not of type 'ReadableStreamBYOBReaderReadOptions'."));
        }
        if (options.min !== undefined) {
          try {
            min = toEnforcedULongLong(options.min, 'min');
          } catch (error) {
            return rejectedWith(error);
          }
        }
      }
      if (view.byteLength === 0) return rejectedWith(new TypeError('This readable stream reader cannot be used to read as the view has byte length equal to 0'));
      if (view.buffer.byteLength === 0) return rejectedWith(new TypeError('This readable stream reader cannot be used to read as the viewed array buffer has 0 byte length'));
      if (isDetached(view.buffer)) return rejectedWith(new TypeError('This readable stream reader cannot be used to read as the viewed array buffer is detached'));
      if (min === 0) return rejectedWith(new TypeError('options.min must be greater than 0'));
      if (!(view instanceof DataView)) {
        if (min > view.length) return rejectedWith(new RangeError('options.min must be less than or equal to view\'s length'));
      } else if (min > view.byteLength) {
        return rejectedWith(new RangeError('options.min must be less than or equal to view\'s byteLength'));
      }
      if (reader.stream === undefined) {
        return rejectedWith(new TypeError('This readable stream reader has been released and cannot be used to read from its previous owner stream'));
      }
      const promise = newPromise();
      byobReaderRead(reader, view, min, {
        chunk: (chunk) => promise.resolve({ value: chunk, done: false }),
        close: (chunk) => promise.resolve({ value: chunk, done: true }),
        error: (error) => promise.reject(error),
      });
      return promise.promise;
    }
    releaseLock() {
      const reader = brand(this, 'ReadableStreamBYOBReader');
      if (reader.stream === undefined) return;
      byobReaderRelease(reader);
    }
  }

  class ReadableStreamDefaultController {
    constructor() {
      throw new TypeError('Illegal constructor');
    }
    get desiredSize() {
      return defaultControllerGetDesiredSize(brand(this, 'ReadableStreamDefaultController'));
    }
    close() {
      const controller = brand(this, 'ReadableStreamDefaultController');
      if (!defaultControllerCanCloseOrEnqueue(controller)) {
        throw failed('ReadableStreamDefaultController', 'close', controller.closeRequested
          ? 'Cannot close a readable stream that has already been requested to be closed'
          : 'Cannot close an errored readable stream');
      }
      defaultControllerClose(controller);
    }
    enqueue(chunk = undefined) {
      const controller = brand(this, 'ReadableStreamDefaultController');
      if (!defaultControllerCanCloseOrEnqueue(controller)) {
        throw failed('ReadableStreamDefaultController', 'enqueue', controller.closeRequested
          ? 'Cannot enqueue a chunk into a readable stream that is closed or has been requested to be closed'
          : controller.stream.state === 'errored'
            ? 'Cannot enqueue a chunk into an errored readable stream'
            : 'Cannot enqueue a chunk into a closed readable stream');
      }
      defaultControllerEnqueue(controller, chunk);
    }
    error(e = undefined) {
      defaultControllerError(brand(this, 'ReadableStreamDefaultController'), e);
    }
  }

  class ReadableByteStreamController {
    constructor() {
      throw new TypeError('Illegal constructor');
    }
    get byobRequest() {
      const request = byteControllerGetBYOBRequest(brand(this, 'ReadableByteStreamController'));
      return request === null ? null : request.object;
    }
    get desiredSize() {
      return byteControllerGetDesiredSize(brand(this, 'ReadableByteStreamController'));
    }
    close() {
      const controller = brand(this, 'ReadableByteStreamController');
      if (controller.closeRequested) throw failed('ReadableByteStreamController', 'close', 'The stream has already been closed.');
      if (controller.stream.state !== 'readable') {
        throw failed('ReadableByteStreamController', 'close', 'The stream is not in the readable state and cannot be closed');
      }
      byteControllerClose(controller);
    }
    enqueue(chunk) {
      const controller = brand(this, 'ReadableByteStreamController');
      required('ReadableByteStreamController', 'enqueue', 1, arguments);
      if (!ArrayBuffer.isView(chunk)) {
        throw failed('ReadableByteStreamController', 'enqueue', "parameter 1 is not of type 'ArrayBufferView'.");
      }
      if (chunk.byteLength === 0) throw failed('ReadableByteStreamController', 'enqueue', 'chunk is empty');
      if (chunk.buffer.byteLength === 0) throw failed('ReadableByteStreamController', 'enqueue', 'chunk\'s buffer is empty');
      if (controller.closeRequested) throw failed('ReadableByteStreamController', 'enqueue', 'close requested already');
      if (controller.stream.state !== 'readable') {
        throw failed('ReadableByteStreamController', 'enqueue', 'stream is not readable');
      }
      byteControllerEnqueue(controller, chunk);
    }
    error(e = undefined) {
      byteControllerError(brand(this, 'ReadableByteStreamController'), e);
    }
  }

  class ReadableStreamBYOBRequest {
    constructor() {
      throw new TypeError('Illegal constructor');
    }
    get view() {
      return brand(this, 'ReadableStreamBYOBRequest').view;
    }
    respond(bytesWritten) {
      const request = brand(this, 'ReadableStreamBYOBRequest');
      required('ReadableStreamBYOBRequest', 'respond', 1, arguments);
      const written = toEnforcedULongLong(bytesWritten, 'bytesWritten');
      if (request.controller === undefined) throw failed('ReadableStreamBYOBRequest', 'respond', 'This BYOB request has been invalidated');
      if (isDetached(request.view.buffer)) throw failed('ReadableStreamBYOBRequest', 'respond', 'The BYOB request\'s buffer has been detached and so cannot be used as a response');
      byteControllerRespond(request.controller, written);
    }
    respondWithNewView(view) {
      const request = brand(this, 'ReadableStreamBYOBRequest');
      required('ReadableStreamBYOBRequest', 'respondWithNewView', 1, arguments);
      if (!ArrayBuffer.isView(view)) {
        throw failed('ReadableStreamBYOBRequest', 'respondWithNewView', "parameter 1 is not of type 'ArrayBufferView'.");
      }
      if (request.controller === undefined) throw failed('ReadableStreamBYOBRequest', 'respondWithNewView', 'This BYOB request has been invalidated');
      if (isDetached(view.buffer)) throw failed('ReadableStreamBYOBRequest', 'respondWithNewView', 'The given view\'s buffer has been detached and so cannot be used as a response');
      byteControllerRespondWithNewView(request.controller, view);
    }
  }

  // =====================================================================
  // WritableStream (writable_stream.cc, writable_stream_default_writer.cc,
  // writable_stream_default_controller.cc)
  // =====================================================================
  const initializeWritableStream = (object) => createRecord(object, 'WritableStream', {
    state: 'writable',
    storedError: undefined,
    writer: undefined,
    controller: undefined,
    inFlightWriteRequest: undefined,
    closeRequest: undefined,
    inFlightCloseRequest: undefined,
    pendingAbortRequest: undefined,
    writeRequests: [],
    backpressure: false,
  });
  const isWritableStreamLocked = (stream) => stream.writer !== undefined;
  const createWritableStream = (startAlgorithm, writeAlgorithm, closeAlgorithm, abortAlgorithm, highWaterMark = 1, sizeAlgorithm = () => 1) => {
    const stream = initializeWritableStream(Object.create(WritableStream.prototype));
    const controller = createRecord(Object.create(WritableStreamDefaultController.prototype), 'WritableStreamDefaultController', {});
    setUpWritableStreamDefaultController(stream, controller, startAlgorithm, writeAlgorithm, closeAlgorithm, abortAlgorithm, highWaterMark, sizeAlgorithm);
    return stream;
  };
  const writableStreamAbort = (stream, reason) => {
    if (stream.state === 'closed' || stream.state === 'errored') return resolvedWith(undefined);
    stream.controller.abortController.abort(reason);
    const state = stream.state;
    if (state === 'closed' || state === 'errored') return resolvedWith(undefined);
    if (stream.pendingAbortRequest !== undefined) return stream.pendingAbortRequest.promise.promise;
    let wasAlreadyErroring = false;
    let abortReason = reason;
    if (state === 'erroring') {
      wasAlreadyErroring = true;
      abortReason = undefined;
    }
    const promise = newPromise();
    stream.pendingAbortRequest = { promise, reason: abortReason, wasAlreadyErroring };
    if (!wasAlreadyErroring) writableStreamStartErroring(stream, reason);
    return promise.promise;
  };
  const writableStreamClose = (stream) => {
    const state = stream.state;
    if (state === 'closed' || state === 'errored') {
      return rejectedWith(new TypeError(`The stream is not in the writable state and cannot be closed`));
    }
    const promise = newPromise();
    stream.closeRequest = promise;
    const writer = stream.writer;
    if (writer !== undefined && stream.backpressure && state === 'writable') writer.readyPromise.resolve(undefined);
    writableStreamDefaultControllerClose(stream.controller);
    return promise.promise;
  };
  const writableStreamAddWriteRequest = (stream) => {
    const promise = newPromise();
    stream.writeRequests.push(promise);
    return promise.promise;
  };
  const writableStreamDealWithRejection = (stream, error) => {
    if (stream.state === 'writable') {
      writableStreamStartErroring(stream, error);
      return;
    }
    writableStreamFinishErroring(stream);
  };
  const writableStreamStartErroring = (stream, reason) => {
    const controller = stream.controller;
    stream.state = 'erroring';
    stream.storedError = reason;
    const writer = stream.writer;
    if (writer !== undefined) writableStreamDefaultWriterEnsureReadyPromiseRejected(writer, reason);
    if (!writableStreamHasOperationMarkedInFlight(stream) && controller.started) writableStreamFinishErroring(stream);
  };
  const writableStreamFinishErroring = (stream) => {
    stream.state = 'errored';
    stream.controller.errorSteps();
    const storedError = stream.storedError;
    for (const writeRequest of stream.writeRequests) writeRequest.reject(storedError);
    stream.writeRequests = [];
    if (stream.pendingAbortRequest === undefined) {
      writableStreamRejectCloseAndClosedPromiseIfNeeded(stream);
      return;
    }
    const abortRequest = stream.pendingAbortRequest;
    stream.pendingAbortRequest = undefined;
    if (abortRequest.wasAlreadyErroring) {
      abortRequest.promise.reject(storedError);
      writableStreamRejectCloseAndClosedPromiseIfNeeded(stream);
      return;
    }
    const promise = stream.controller.abortSteps(abortRequest.reason);
    uponPromise(promise, () => {
      abortRequest.promise.resolve(undefined);
      writableStreamRejectCloseAndClosedPromiseIfNeeded(stream);
    }, (reason) => {
      abortRequest.promise.reject(reason);
      writableStreamRejectCloseAndClosedPromiseIfNeeded(stream);
    });
  };
  const writableStreamFinishInFlightWrite = (stream) => {
    stream.inFlightWriteRequest.resolve(undefined);
    stream.inFlightWriteRequest = undefined;
  };
  const writableStreamFinishInFlightWriteWithError = (stream, error) => {
    stream.inFlightWriteRequest.reject(error);
    stream.inFlightWriteRequest = undefined;
    writableStreamDealWithRejection(stream, error);
  };
  const writableStreamFinishInFlightClose = (stream) => {
    stream.inFlightCloseRequest.resolve(undefined);
    stream.inFlightCloseRequest = undefined;
    if (stream.state === 'erroring') {
      stream.storedError = undefined;
      if (stream.pendingAbortRequest !== undefined) {
        stream.pendingAbortRequest.promise.resolve(undefined);
        stream.pendingAbortRequest = undefined;
      }
    }
    stream.state = 'closed';
    const writer = stream.writer;
    if (writer !== undefined) writer.closedPromise.resolve(undefined);
  };
  const writableStreamFinishInFlightCloseWithError = (stream, error) => {
    stream.inFlightCloseRequest.reject(error);
    stream.inFlightCloseRequest = undefined;
    if (stream.pendingAbortRequest !== undefined) {
      stream.pendingAbortRequest.promise.reject(error);
      stream.pendingAbortRequest = undefined;
    }
    writableStreamDealWithRejection(stream, error);
  };
  const writableStreamCloseQueuedOrInFlight = (stream) =>
    stream.closeRequest !== undefined || stream.inFlightCloseRequest !== undefined;
  const writableStreamHasOperationMarkedInFlight = (stream) =>
    stream.inFlightWriteRequest !== undefined || stream.inFlightCloseRequest !== undefined;
  const writableStreamMarkCloseRequestInFlight = (stream) => {
    stream.inFlightCloseRequest = stream.closeRequest;
    stream.closeRequest = undefined;
  };
  const writableStreamMarkFirstWriteRequestInFlight = (stream) => {
    stream.inFlightWriteRequest = stream.writeRequests.shift();
  };
  const writableStreamRejectCloseAndClosedPromiseIfNeeded = (stream) => {
    if (stream.closeRequest !== undefined) {
      stream.closeRequest.reject(stream.storedError);
      stream.closeRequest = undefined;
    }
    const writer = stream.writer;
    if (writer !== undefined) {
      writer.closedPromise.reject(stream.storedError);
      setHandled(writer.closedPromise.promise);
    }
  };
  const writableStreamUpdateBackpressure = (stream, backpressure) => {
    const writer = stream.writer;
    if (writer !== undefined && backpressure !== stream.backpressure) {
      if (backpressure) writer.readyPromise = newPromise();
      else writer.readyPromise.resolve(undefined);
    }
    stream.backpressure = backpressure;
  };

  // ---- WritableStreamDefaultWriter ----
  const setUpWritableStreamDefaultWriter = (writer, stream) => {
    if (isWritableStreamLocked(stream)) {
      throw new TypeError('Cannot create writer when WritableStream is locked');
    }
    writer.stream = stream;
    stream.writer = writer;
    const state = stream.state;
    if (state === 'writable') {
      writer.readyPromise = newPromise();
      if (!writableStreamCloseQueuedOrInFlight(stream) && stream.backpressure) {
        // pending
      } else {
        writer.readyPromise.resolve(undefined);
      }
      writer.closedPromise = newPromise();
    } else if (state === 'erroring') {
      writer.readyPromise = newPromise();
      writer.readyPromise.reject(stream.storedError);
      setHandled(writer.readyPromise.promise);
      writer.closedPromise = newPromise();
    } else if (state === 'closed') {
      writer.readyPromise = newPromise();
      writer.readyPromise.resolve(undefined);
      writer.closedPromise = newPromise();
      writer.closedPromise.resolve(undefined);
    } else {
      const storedError = stream.storedError;
      writer.readyPromise = newPromise();
      writer.readyPromise.reject(storedError);
      setHandled(writer.readyPromise.promise);
      writer.closedPromise = newPromise();
      writer.closedPromise.reject(storedError);
      setHandled(writer.closedPromise.promise);
    }
  };
  const acquireWritableStreamDefaultWriter = (stream) => {
    const writer = createRecord(Object.create(WritableStreamDefaultWriter.prototype), 'WritableStreamDefaultWriter', {});
    setUpWritableStreamDefaultWriter(writer, stream);
    return writer;
  };
  const writableStreamDefaultWriterAbort = (writer, reason) => writableStreamAbort(writer.stream, reason);
  const writableStreamDefaultWriterClose = (writer) => writableStreamClose(writer.stream);
  const writableStreamDefaultWriterCloseWithErrorPropagation = (writer) => {
    const stream = writer.stream;
    const state = stream.state;
    if (writableStreamCloseQueuedOrInFlight(stream) || state === 'closed') return resolvedWith(undefined);
    if (state === 'errored') return rejectedWith(stream.storedError);
    return writableStreamDefaultWriterClose(writer);
  };
  const writableStreamDefaultWriterEnsureClosedPromiseRejected = (writer, error) => {
    if (writer.closedPromiseSettled) writer.closedPromise = newPromise();
    writer.closedPromise.reject(error);
    writer.closedPromiseSettled = true;
    setHandled(writer.closedPromise.promise);
  };
  const writableStreamDefaultWriterEnsureReadyPromiseRejected = (writer, error) => {
    writer.readyPromise = newPromise();
    writer.readyPromise.reject(error);
    setHandled(writer.readyPromise.promise);
  };
  const writableStreamDefaultWriterGetDesiredSize = (writer) => {
    const stream = writer.stream;
    const state = stream.state;
    if (state === 'errored' || state === 'erroring') return null;
    if (state === 'closed') return 0;
    return writableStreamDefaultControllerGetDesiredSize(stream.controller);
  };
  const writableStreamDefaultWriterRelease = (writer) => {
    const stream = writer.stream;
    const releasedError = new TypeError('This writable stream writer has been released and cannot be used to monitor the stream\'s state');
    writableStreamDefaultWriterEnsureReadyPromiseRejected(writer, releasedError);
    writer.closedPromise = newPromise();
    writer.closedPromise.reject(releasedError);
    setHandled(writer.closedPromise.promise);
    stream.writer = undefined;
    writer.stream = undefined;
  };
  const writableStreamDefaultWriterWrite = (writer, chunk) => {
    const stream = writer.stream;
    const controller = stream.controller;
    const chunkSize = writableStreamDefaultControllerGetChunkSize(controller, chunk);
    if (stream !== writer.stream) {
      return rejectedWith(new TypeError('This writable stream writer has been released and cannot be used to write'));
    }
    const state = stream.state;
    if (state === 'errored') return rejectedWith(stream.storedError);
    if (writableStreamCloseQueuedOrInFlight(stream) || state === 'closed') {
      return rejectedWith(new TypeError('The stream is closing or closed and cannot be written to'));
    }
    if (state === 'erroring') return rejectedWith(stream.storedError);
    const promise = writableStreamAddWriteRequest(stream);
    writableStreamDefaultControllerWrite(controller, chunk, chunkSize);
    return promise;
  };

  // ---- WritableStreamDefaultController ----
  const closeSentinel = {};
  const setUpWritableStreamDefaultController = (stream, controller, startAlgorithm, writeAlgorithm, closeAlgorithm, abortAlgorithm, highWaterMark, sizeAlgorithm) => {
    controller.stream = stream;
    stream.controller = controller;
    resetQueue(controller);
    controller.abortController = new global.AbortController();
    controller.started = false;
    controller.strategySizeAlgorithm = sizeAlgorithm;
    controller.strategyHWM = highWaterMark;
    controller.writeAlgorithm = writeAlgorithm;
    controller.closeAlgorithm = closeAlgorithm;
    controller.abortAlgorithm = abortAlgorithm;
    controller.abortSteps = (reason) => {
      const result = controller.abortAlgorithm(reason);
      writableStreamDefaultControllerClearAlgorithms(controller);
      return result;
    };
    controller.errorSteps = () => resetQueue(controller);
    const backpressure = writableStreamDefaultControllerGetBackpressure(controller);
    writableStreamUpdateBackpressure(stream, backpressure);
    const startResult = startAlgorithm();
    uponPromise(resolvedWith(startResult), () => {
      controller.started = true;
      writableStreamDefaultControllerAdvanceQueueIfNeeded(controller);
    }, (error) => {
      controller.started = true;
      writableStreamDealWithRejection(stream, error);
    });
  };
  const setUpWritableStreamDefaultControllerFromSink = (stream, sink, dictionary, highWaterMark, sizeAlgorithm) => {
    const controller = createRecord(Object.create(WritableStreamDefaultController.prototype), 'WritableStreamDefaultController', {});
    let startAlgorithm = () => undefined;
    let writeAlgorithm = () => resolvedWith(undefined);
    let closeAlgorithm = () => resolvedWith(undefined);
    let abortAlgorithm = () => resolvedWith(undefined);
    if (dictionary.start !== undefined) startAlgorithm = () => Reflect.apply(dictionary.start, sink, [controller.object]);
    if (dictionary.write !== undefined) writeAlgorithm = (chunk) => promiseCall(dictionary.write, sink, [chunk, controller.object]);
    if (dictionary.close !== undefined) closeAlgorithm = () => promiseCall(dictionary.close, sink, []);
    if (dictionary.abort !== undefined) abortAlgorithm = (reason) => promiseCall(dictionary.abort, sink, [reason]);
    setUpWritableStreamDefaultController(stream, controller, startAlgorithm, writeAlgorithm, closeAlgorithm, abortAlgorithm, highWaterMark, sizeAlgorithm);
  };
  const writableStreamDefaultControllerAdvanceQueueIfNeeded = (controller) => {
    const stream = controller.stream;
    if (!controller.started) return;
    if (stream.inFlightWriteRequest !== undefined) return;
    const state = stream.state;
    if (state === 'erroring') {
      writableStreamFinishErroring(stream);
      return;
    }
    if (controller.queue.length === 0) return;
    const value = peekQueueValue(controller);
    if (value === closeSentinel) writableStreamDefaultControllerProcessClose(controller);
    else writableStreamDefaultControllerProcessWrite(controller, value);
  };
  const writableStreamDefaultControllerClearAlgorithms = (controller) => {
    controller.writeAlgorithm = undefined;
    controller.closeAlgorithm = undefined;
    controller.abortAlgorithm = undefined;
    controller.strategySizeAlgorithm = undefined;
  };
  const writableStreamDefaultControllerClose = (controller) => {
    enqueueValueWithSize(controller, closeSentinel, 0);
    writableStreamDefaultControllerAdvanceQueueIfNeeded(controller);
  };
  const writableStreamDefaultControllerError = (controller, error) => {
    const stream = controller.stream;
    writableStreamDefaultControllerClearAlgorithms(controller);
    writableStreamStartErroring(stream, error);
  };
  const writableStreamDefaultControllerErrorIfNeeded = (controller, error) => {
    if (controller.stream.state === 'writable') writableStreamDefaultControllerError(controller, error);
  };
  const writableStreamDefaultControllerGetBackpressure = (controller) =>
    writableStreamDefaultControllerGetDesiredSize(controller) <= 0;
  const writableStreamDefaultControllerGetChunkSize = (controller, chunk) => {
    if (controller.strategySizeAlgorithm === undefined) return 1;
    try {
      return controller.strategySizeAlgorithm(chunk);
    } catch (error) {
      writableStreamDefaultControllerErrorIfNeeded(controller, error);
      return 1;
    }
  };
  const writableStreamDefaultControllerGetDesiredSize = (controller) =>
    controller.strategyHWM - controller.queueTotalSize;
  const writableStreamDefaultControllerProcessClose = (controller) => {
    const stream = controller.stream;
    writableStreamMarkCloseRequestInFlight(stream);
    dequeueValue(controller);
    const sinkClosePromise = controller.closeAlgorithm();
    writableStreamDefaultControllerClearAlgorithms(controller);
    uponPromise(sinkClosePromise,
      () => writableStreamFinishInFlightClose(stream),
      (reason) => writableStreamFinishInFlightCloseWithError(stream, reason));
  };
  const writableStreamDefaultControllerProcessWrite = (controller, chunk) => {
    const stream = controller.stream;
    writableStreamMarkFirstWriteRequestInFlight(stream);
    const sinkWritePromise = controller.writeAlgorithm(chunk);
    uponPromise(sinkWritePromise, () => {
      writableStreamFinishInFlightWrite(stream);
      const state = stream.state;
      dequeueValue(controller);
      if (!writableStreamCloseQueuedOrInFlight(stream) && state === 'writable') {
        const backpressure = writableStreamDefaultControllerGetBackpressure(controller);
        writableStreamUpdateBackpressure(stream, backpressure);
      }
      writableStreamDefaultControllerAdvanceQueueIfNeeded(controller);
    }, (reason) => {
      if (stream.state === 'writable') writableStreamDefaultControllerClearAlgorithms(controller);
      writableStreamFinishInFlightWriteWithError(stream, reason);
    });
  };
  const writableStreamDefaultControllerWrite = (controller, chunk, chunkSize) => {
    try {
      enqueueValueWithSize(controller, chunk, chunkSize);
    } catch (error) {
      writableStreamDefaultControllerErrorIfNeeded(controller, error);
      return;
    }
    const stream = controller.stream;
    if (!writableStreamCloseQueuedOrInFlight(stream) && stream.state === 'writable') {
      const backpressure = writableStreamDefaultControllerGetBackpressure(controller);
      writableStreamUpdateBackpressure(stream, backpressure);
    }
    writableStreamDefaultControllerAdvanceQueueIfNeeded(controller);
  };

  const toUnderlyingSink = (sink) => {
    const dictionary = {};
    if (sink === null) return dictionary;
    dictionary.abort = callbackMember(sink, 'abort', 'WritableStream', 'UnderlyingSink');
    dictionary.close = callbackMember(sink, 'close', 'WritableStream', 'UnderlyingSink');
    dictionary.start = callbackMember(sink, 'start', 'WritableStream', 'UnderlyingSink');
    const type = sink.type;
    if (type !== undefined) dictionary.type = type;
    dictionary.write = callbackMember(sink, 'write', 'WritableStream', 'UnderlyingSink');
    return dictionary;
  };

  class WritableStream {
    constructor(underlyingSink = undefined, strategy = undefined) {
      let sink = underlyingSink;
      if (sink === undefined) sink = null;
      else if (!isObject(sink)) {
        throw new TypeError("Failed to construct 'WritableStream': The provided value is not of type 'object'.");
      }
      const strategyDictionary = toStrategy(strategy, 'WritableStream');
      const dictionary = toUnderlyingSink(sink);
      if (dictionary.type !== undefined) throw new RangeError('Invalid type is specified');
      const stream = initializeWritableStream(this);
      const sizeAlgorithm = extractSizeAlgorithm(strategyDictionary);
      const highWaterMark = extractHighWaterMark(strategyDictionary, 1);
      setUpWritableStreamDefaultControllerFromSink(stream, sink, dictionary, highWaterMark, sizeAlgorithm);
    }
    get locked() {
      return isWritableStreamLocked(brand(this, 'WritableStream'));
    }
    abort(reason = undefined) {
      const stream = brandPromise(this, 'WritableStream');
      if (stream === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (isWritableStreamLocked(stream)) return rejectedWith(new TypeError('Cannot abort a locked stream'));
      return writableStreamAbort(stream, reason);
    }
    close() {
      const stream = brandPromise(this, 'WritableStream');
      if (stream === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (isWritableStreamLocked(stream)) return rejectedWith(new TypeError('Cannot close a locked stream'));
      if (writableStreamCloseQueuedOrInFlight(stream)) {
        return rejectedWith(new TypeError('Cannot close a stream that already has a close queued or in flight'));
      }
      return writableStreamClose(stream);
    }
    getWriter() {
      return acquireWritableStreamDefaultWriter(brand(this, 'WritableStream')).object;
    }
  }

  class WritableStreamDefaultWriter {
    constructor(stream) {
      required('WritableStreamDefaultWriter', 'constructor', 1, arguments);
      const record = slotOf(stream, 'WritableStream');
      if (record === undefined) {
        throw new TypeError("Failed to construct 'WritableStreamDefaultWriter': parameter 1 is not of type 'WritableStream'.");
      }
      const writer = createRecord(this, 'WritableStreamDefaultWriter', {});
      setUpWritableStreamDefaultWriter(writer, record);
    }
    get closed() {
      const writer = brandPromise(this, 'WritableStreamDefaultWriter');
      if (writer === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      return writer.closedPromise.promise;
    }
    get desiredSize() {
      const writer = brand(this, 'WritableStreamDefaultWriter');
      if (writer.stream === undefined) {
        throw new TypeError('This writable stream writer has been released and cannot be used to get the desired size');
      }
      return writableStreamDefaultWriterGetDesiredSize(writer);
    }
    get ready() {
      const writer = brandPromise(this, 'WritableStreamDefaultWriter');
      if (writer === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      return writer.readyPromise.promise;
    }
    abort(reason = undefined) {
      const writer = brandPromise(this, 'WritableStreamDefaultWriter');
      if (writer === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (writer.stream === undefined) {
        return rejectedWith(new TypeError('This writable stream writer has been released and cannot be used to abort'));
      }
      return writableStreamDefaultWriterAbort(writer, reason);
    }
    close() {
      const writer = brandPromise(this, 'WritableStreamDefaultWriter');
      if (writer === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      const stream = writer.stream;
      if (stream === undefined) {
        return rejectedWith(new TypeError('This writable stream writer has been released and cannot be used to close'));
      }
      if (writableStreamCloseQueuedOrInFlight(stream)) {
        return rejectedWith(new TypeError('Cannot close a stream that already has a close queued or in flight'));
      }
      return writableStreamDefaultWriterClose(writer);
    }
    releaseLock() {
      const writer = brand(this, 'WritableStreamDefaultWriter');
      if (writer.stream === undefined) return;
      writableStreamDefaultWriterRelease(writer);
    }
    write(chunk = undefined) {
      const writer = brandPromise(this, 'WritableStreamDefaultWriter');
      if (writer === undefined) return rejectedWith(new TypeError('Illegal invocation'));
      if (writer.stream === undefined) {
        return rejectedWith(new TypeError('This writable stream writer has been released and cannot be used to write'));
      }
      return writableStreamDefaultWriterWrite(writer, chunk);
    }
  }

  class WritableStreamDefaultController {
    constructor() {
      throw new TypeError('Illegal constructor');
    }
    get signal() {
      return brand(this, 'WritableStreamDefaultController').abortController.signal;
    }
    error(e = undefined) {
      const controller = brand(this, 'WritableStreamDefaultController');
      if (controller.stream.state !== 'writable') return;
      writableStreamDefaultControllerError(controller, e);
    }
  }

  // =====================================================================
  // TransformStream (transform_stream.cc,
  // transform_stream_default_controller.cc)
  // =====================================================================
  const initializeTransformStream = (stream, startPromise, writableHighWaterMark, writableSizeAlgorithm, readableHighWaterMark, readableSizeAlgorithm) => {
    const startAlgorithm = () => startPromise;
    const writeAlgorithm = (chunk) => transformStreamDefaultSinkWriteAlgorithm(stream, chunk);
    const abortAlgorithm = (reason) => transformStreamDefaultSinkAbortAlgorithm(stream, reason);
    const closeAlgorithm = () => transformStreamDefaultSinkCloseAlgorithm(stream);
    stream.writable = createWritableStream(startAlgorithm, writeAlgorithm, closeAlgorithm, abortAlgorithm,
      writableHighWaterMark, writableSizeAlgorithm);
    const pullAlgorithm = () => transformStreamDefaultSourcePullAlgorithm(stream);
    const cancelAlgorithm = (reason) => transformStreamDefaultSourceCancelAlgorithm(stream, reason);
    stream.readable = createReadableStream(startAlgorithm, pullAlgorithm, cancelAlgorithm,
      readableHighWaterMark, readableSizeAlgorithm);
    stream.backpressure = undefined;
    stream.backpressureChangePromise = undefined;
    transformStreamSetBackpressure(stream, true);
    stream.controller = undefined;
  };
  const transformStreamError = (stream, error) => {
    defaultControllerError(stream.readable.controller, error);
    transformStreamErrorWritableAndUnblockWrite(stream, error);
  };
  const transformStreamErrorWritableAndUnblockWrite = (stream, error) => {
    transformStreamDefaultControllerClearAlgorithms(stream.controller);
    writableStreamDefaultControllerErrorIfNeeded(stream.writable.controller, error);
    transformStreamUnblockWrite(stream);
  };
  const transformStreamUnblockWrite = (stream) => {
    if (stream.backpressure) transformStreamSetBackpressure(stream, false);
  };
  const transformStreamSetBackpressure = (stream, backpressure) => {
    if (stream.backpressureChangePromise !== undefined) stream.backpressureChangePromise.resolve(undefined);
    stream.backpressureChangePromise = newPromise();
    stream.backpressure = backpressure;
  };
  const setUpTransformStreamDefaultController = (stream, controller, transformAlgorithm, flushAlgorithm, cancelAlgorithm) => {
    controller.stream = stream;
    stream.controller = controller;
    controller.transformAlgorithm = transformAlgorithm;
    controller.flushAlgorithm = flushAlgorithm;
    controller.cancelAlgorithm = cancelAlgorithm;
    controller.finishPromise = undefined;
  };
  const newTransformControllerRecord = () =>
    createRecord(Object.create(TransformStreamDefaultController.prototype), 'TransformStreamDefaultController', {});
  const setUpTransformStreamDefaultControllerFromTransformer = (stream, transformer, dictionary) => {
    const controller = newTransformControllerRecord();
    let transformAlgorithm = (chunk) => {
      try {
        transformStreamDefaultControllerEnqueue(controller, chunk);
        return resolvedWith(undefined);
      } catch (error) {
        return rejectedWith(error);
      }
    };
    let flushAlgorithm = () => resolvedWith(undefined);
    let cancelAlgorithm = () => resolvedWith(undefined);
    if (dictionary.transform !== undefined) {
      transformAlgorithm = (chunk) => promiseCall(dictionary.transform, transformer, [chunk, controller.object]);
    }
    if (dictionary.flush !== undefined) {
      flushAlgorithm = () => promiseCall(dictionary.flush, transformer, [controller.object]);
    }
    if (dictionary.cancel !== undefined) {
      cancelAlgorithm = (reason) => promiseCall(dictionary.cancel, transformer, [reason]);
    }
    setUpTransformStreamDefaultController(stream, controller, transformAlgorithm, flushAlgorithm, cancelAlgorithm);
  };
  const transformStreamDefaultControllerClearAlgorithms = (controller) => {
    controller.transformAlgorithm = undefined;
    controller.flushAlgorithm = undefined;
    controller.cancelAlgorithm = undefined;
  };
  const transformStreamDefaultControllerEnqueue = (controller, chunk) => {
    const stream = controller.stream;
    const readableController = stream.readable.controller;
    if (!defaultControllerCanCloseOrEnqueue(readableController)) {
      throw new TypeError('Readable side is not in a state that permits enqueue');
    }
    try {
      defaultControllerEnqueue(readableController, chunk);
    } catch (error) {
      transformStreamErrorWritableAndUnblockWrite(stream, error);
      throw stream.readable.storedError;
    }
    const backpressure = defaultControllerHasBackpressure(readableController);
    if (backpressure !== stream.backpressure) transformStreamSetBackpressure(stream, true);
  };
  const transformStreamDefaultControllerError = (controller, error) => {
    transformStreamError(controller.stream, error);
  };
  const transformStreamDefaultControllerPerformTransform = (controller, chunk) => {
    const transformPromise = controller.transformAlgorithm(chunk);
    return transformPromiseWith(transformPromise, undefined, (reason) => {
      transformStreamError(controller.stream, reason);
      throw reason;
    });
  };
  const transformStreamDefaultControllerTerminate = (controller) => {
    const stream = controller.stream;
    const readableController = stream.readable.controller;
    defaultControllerClose(readableController);
    const error = new TypeError('The transform stream has been terminated');
    transformStreamErrorWritableAndUnblockWrite(stream, error);
  };
  const transformStreamDefaultSinkWriteAlgorithm = (stream, chunk) => {
    const controller = stream.controller;
    if (stream.backpressure) {
      const backpressureChangePromise = stream.backpressureChangePromise.promise;
      return transformPromiseWith(backpressureChangePromise, () => {
        const writable = stream.writable;
        const state = writable.state;
        if (state === 'erroring') throw writable.storedError;
        return transformStreamDefaultControllerPerformTransform(controller, chunk);
      });
    }
    return transformStreamDefaultControllerPerformTransform(controller, chunk);
  };
  const transformStreamDefaultSinkAbortAlgorithm = (stream, reason) => {
    const controller = stream.controller;
    if (controller.finishPromise !== undefined) return controller.finishPromise.promise;
    const readable = stream.readable;
    controller.finishPromise = newPromise();
    const cancelPromise = controller.cancelAlgorithm(reason);
    transformStreamDefaultControllerClearAlgorithms(controller);
    uponPromise(cancelPromise, () => {
      if (readable.state === 'errored') {
        controller.finishPromise.reject(readable.storedError);
      } else {
        defaultControllerError(readable.controller, reason);
        controller.finishPromise.resolve(undefined);
      }
    }, (r) => {
      defaultControllerError(readable.controller, r);
      controller.finishPromise.reject(r);
    });
    return controller.finishPromise.promise;
  };
  const transformStreamDefaultSinkCloseAlgorithm = (stream) => {
    const controller = stream.controller;
    if (controller.finishPromise !== undefined) return controller.finishPromise.promise;
    const readable = stream.readable;
    controller.finishPromise = newPromise();
    const flushPromise = controller.flushAlgorithm();
    transformStreamDefaultControllerClearAlgorithms(controller);
    uponPromise(flushPromise, () => {
      if (readable.state === 'errored') {
        controller.finishPromise.reject(readable.storedError);
      } else {
        defaultControllerClose(readable.controller);
        controller.finishPromise.resolve(undefined);
      }
    }, (r) => {
      defaultControllerError(readable.controller, r);
      controller.finishPromise.reject(r);
    });
    return controller.finishPromise.promise;
  };
  const transformStreamDefaultSourceCancelAlgorithm = (stream, reason) => {
    const controller = stream.controller;
    if (controller.finishPromise !== undefined) return controller.finishPromise.promise;
    const writable = stream.writable;
    controller.finishPromise = newPromise();
    const cancelPromise = controller.cancelAlgorithm(reason);
    transformStreamDefaultControllerClearAlgorithms(controller);
    uponPromise(cancelPromise, () => {
      if (writable.state === 'errored') {
        controller.finishPromise.reject(writable.storedError);
      } else {
        writableStreamDefaultControllerErrorIfNeeded(writable.controller, reason);
        transformStreamUnblockWrite(stream);
        controller.finishPromise.resolve(undefined);
      }
    }, (r) => {
      writableStreamDefaultControllerErrorIfNeeded(writable.controller, r);
      transformStreamUnblockWrite(stream);
      controller.finishPromise.reject(r);
    });
    return controller.finishPromise.promise;
  };
  const transformStreamDefaultSourcePullAlgorithm = (stream) => {
    transformStreamSetBackpressure(stream, false);
    return stream.backpressureChangePromise.promise;
  };
  // A TransformStream whose transformer is native (TransformStreamTransformer
  // in Blink: TextEncoderStream, TextDecoderStream, CompressionStream,
  // DecompressionStream): `transform(chunk, enqueue)` and `flush(enqueue)`
  // run synchronously and throw to error the stream.
  const createNativeTransformStream = (object, transformer) => {
    const stream = createRecord(object, 'TransformStream', {});
    const startPromise = newPromise();
    initializeTransformStream(stream, startPromise.promise, 1, () => 1, 0, () => 1);
    const controller = newTransformControllerRecord();
    const enqueue = (chunk) => transformStreamDefaultControllerEnqueue(controller, chunk);
    const transformAlgorithm = (chunk) => {
      try {
        transformer.transform(chunk, enqueue);
        return resolvedWith(undefined);
      } catch (error) {
        return rejectedWith(error);
      }
    };
    const flushAlgorithm = () => {
      try {
        transformer.flush(enqueue);
        return resolvedWith(undefined);
      } catch (error) {
        return rejectedWith(error);
      }
    };
    const cancelAlgorithm = () => {
      if (transformer.cancel) transformer.cancel();
      return resolvedWith(undefined);
    };
    setUpTransformStreamDefaultController(stream, controller, transformAlgorithm, flushAlgorithm, cancelAlgorithm);
    startPromise.resolve(undefined);
    return stream;
  };

  const toTransformer = (transformer) => {
    const dictionary = {};
    if (transformer === null) return dictionary;
    dictionary.cancel = callbackMember(transformer, 'cancel', 'TransformStream', 'Transformer');
    dictionary.flush = callbackMember(transformer, 'flush', 'TransformStream', 'Transformer');
    const readableType = transformer.readableType;
    if (readableType !== undefined) dictionary.readableType = readableType;
    dictionary.start = callbackMember(transformer, 'start', 'TransformStream', 'Transformer');
    dictionary.transform = callbackMember(transformer, 'transform', 'TransformStream', 'Transformer');
    const writableType = transformer.writableType;
    if (writableType !== undefined) dictionary.writableType = writableType;
    return dictionary;
  };

  class TransformStream {
    constructor(transformer = undefined, writableStrategy = undefined, readableStrategy = undefined) {
      let transformerObject = transformer;
      if (transformerObject === undefined) transformerObject = null;
      else if (!isObject(transformerObject)) {
        throw new TypeError("Failed to construct 'TransformStream': The provided value is not of type 'object'.");
      }
      const writableStrategyDictionary = toStrategy(writableStrategy, 'TransformStream');
      const readableStrategyDictionary = toStrategy(readableStrategy, 'TransformStream');
      const dictionary = toTransformer(transformerObject);
      if (dictionary.readableType !== undefined) throw new RangeError('Invalid readableType specified');
      if (dictionary.writableType !== undefined) throw new RangeError('Invalid writableType specified');
      const readableHighWaterMark = extractHighWaterMark(readableStrategyDictionary, 0);
      const readableSizeAlgorithm = extractSizeAlgorithm(readableStrategyDictionary);
      const writableHighWaterMark = extractHighWaterMark(writableStrategyDictionary, 1);
      const writableSizeAlgorithm = extractSizeAlgorithm(writableStrategyDictionary);
      const stream = createRecord(this, 'TransformStream', {});
      const startPromise = newPromise();
      initializeTransformStream(stream, startPromise.promise, writableHighWaterMark, writableSizeAlgorithm,
        readableHighWaterMark, readableSizeAlgorithm);
      setUpTransformStreamDefaultControllerFromTransformer(stream, transformerObject, dictionary);
      if (dictionary.start !== undefined) {
        startPromise.resolve(Reflect.apply(dictionary.start, transformerObject, [stream.controller.object]));
      } else {
        startPromise.resolve(undefined);
      }
    }
    get readable() {
      return brand(this, 'TransformStream').readable.object;
    }
    get writable() {
      return brand(this, 'TransformStream').writable.object;
    }
  }

  class TransformStreamDefaultController {
    constructor() {
      throw new TypeError('Illegal constructor');
    }
    get desiredSize() {
      const controller = brand(this, 'TransformStreamDefaultController');
      return defaultControllerGetDesiredSize(controller.stream.readable.controller);
    }
    enqueue(chunk = undefined) {
      transformStreamDefaultControllerEnqueue(brand(this, 'TransformStreamDefaultController'), chunk);
    }
    error(reason = undefined) {
      transformStreamDefaultControllerError(brand(this, 'TransformStreamDefaultController'), reason);
    }
    terminate() {
      transformStreamDefaultControllerTerminate(brand(this, 'TransformStreamDefaultController'));
    }
  }

  // =====================================================================
  // Queuing strategies (count_queuing_strategy.cc,
  // byte_length_queuing_strategy.cc)
  // =====================================================================
  const strategyHighWaterMark = (init, interfaceName) => {
    if (init === undefined || init === null || !isObject(init)) {
      throw new TypeError(`Failed to construct '${interfaceName}': 1 argument required, but only 0 present.`);
    }
    const highWaterMark = init.highWaterMark;
    if (highWaterMark === undefined) {
      throw new TypeError(`Failed to construct '${interfaceName}': Failed to read the 'highWaterMark' property from 'QueuingStrategyInit': Required member is undefined.`);
    }
    return Number(highWaterMark);
  };
  const countSize = function size() {
    return 1;
  };
  const byteLengthSize = function size(chunk) {
    return chunk.byteLength;
  };
  class CountQueuingStrategy {
    constructor(init) {
      required('CountQueuingStrategy', 'constructor', 1, arguments);
      createRecord(this, 'CountQueuingStrategy', { highWaterMark: strategyHighWaterMark(init, 'CountQueuingStrategy') });
    }
    get highWaterMark() {
      return brand(this, 'CountQueuingStrategy').highWaterMark;
    }
    get size() {
      brand(this, 'CountQueuingStrategy');
      return countSize;
    }
  }
  class ByteLengthQueuingStrategy {
    constructor(init) {
      required('ByteLengthQueuingStrategy', 'constructor', 1, arguments);
      createRecord(this, 'ByteLengthQueuingStrategy', { highWaterMark: strategyHighWaterMark(init, 'ByteLengthQueuingStrategy') });
    }
    get highWaterMark() {
      return brand(this, 'ByteLengthQueuingStrategy').highWaterMark;
    }
    get size() {
      brand(this, 'ByteLengthQueuingStrategy');
      return byteLengthSize;
    }
  }

  // =====================================================================
  // modules/encoding: TextEncoderStream (text_encoder_stream.cc) and
  // TextDecoderStream (text_decoder_stream.cc)
  // =====================================================================
  const RealmTextEncoder = I.TextEncoder;
  const RealmTextDecoder = I.TextDecoder;
  const generic = (object, kind) => brand(object, kind);
  class TextEncoderStream {
    constructor() {
      const encoder = new RealmTextEncoder();
      // TextEncoderStream::Transformer: a lead surrogate at the end of a
      // chunk waits for the next chunk; an unpaired one becomes U+FFFD.
      let pendingHighSurrogate = null;
      const transform = createNativeTransformStream(Object.create(TransformStream.prototype), {
        transform(chunk, enqueue) {
          let text = String(chunk);
          if (pendingHighSurrogate !== null) {
            text = pendingHighSurrogate + text;
            pendingHighSurrogate = null;
          }
          if (text.length > 0) {
            const last = text.charCodeAt(text.length - 1);
            if (last >= 0xd800 && last <= 0xdbff) {
              pendingHighSurrogate = text[text.length - 1];
              text = text.slice(0, -1);
            }
          }
          if (text.length > 0) enqueue(encoder.encode(text));
        },
        flush(enqueue) {
          if (pendingHighSurrogate !== null) enqueue(new Uint8Array([0xef, 0xbf, 0xbd]));
        },
      });
      createRecord(this, 'TextEncoderStream', { transform });
    }
    get encoding() {
      generic(this, 'TextEncoderStream');
      return 'utf-8';
    }
    get readable() {
      return generic(this, 'TextEncoderStream').transform.readable.object;
    }
    get writable() {
      return generic(this, 'TextEncoderStream').transform.writable.object;
    }
  }
  const bufferSourceBytes = (chunk, interfaceName) => {
    if (chunk instanceof ArrayBuffer) return chunk;
    if (ArrayBuffer.isView(chunk)) return chunk.buffer.slice(chunk.byteOffset, chunk.byteOffset + chunk.byteLength);
    if (typeof SharedArrayBuffer === 'function' && chunk instanceof SharedArrayBuffer) return chunk.slice(0);
    throw new TypeError(`Failed to execute 'transform' on '${interfaceName}': The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.`);
  };
  class TextDecoderStream {
    constructor(label = 'utf-8', options = undefined) {
      const fatal = !!(options !== undefined && options !== null && options.fatal);
      const ignoreBOM = !!(options !== undefined && options !== null && options.ignoreBOM);
      const decoder = new RealmTextDecoder(String(label), { fatal, ignoreBOM });
      const transform = createNativeTransformStream(Object.create(TransformStream.prototype), {
        transform(chunk, enqueue) {
          const text = decoder.decode(bufferSourceBytes(chunk, 'TextDecoderStream'), { stream: true });
          if (text.length > 0) enqueue(text);
        },
        flush(enqueue) {
          const text = decoder.decode();
          if (text.length > 0) enqueue(text);
        },
      });
      createRecord(this, 'TextDecoderStream', { transform, decoder });
    }
    get encoding() {
      return generic(this, 'TextDecoderStream').decoder.encoding;
    }
    get fatal() {
      return generic(this, 'TextDecoderStream').decoder.fatal;
    }
    get ignoreBOM() {
      return generic(this, 'TextDecoderStream').decoder.ignoreBOM;
    }
    get readable() {
      return generic(this, 'TextDecoderStream').transform.readable.object;
    }
    get writable() {
      return generic(this, 'TextDecoderStream').transform.writable.object;
    }
  }

  // =====================================================================
  // modules/compression: CompressionStream (compression_stream.cc) and
  // DecompressionStream (decompression_stream.cc) over the native
  // DeflateTransformer / InflateTransformer.
  // =====================================================================
  const codecRegistry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((id) => NC.CompressionRelease(id))
    : null;
  const compressionFormat = (format, interfaceName) => {
    if (format === undefined) {
      throw new TypeError(`Failed to construct '${interfaceName}': 1 argument required, but only 0 present.`);
    }
    const text = String(format);
    if (text !== 'deflate' && text !== 'deflate-raw' && text !== 'gzip') {
      throw new TypeError(`Failed to construct '${interfaceName}': The provided value '${text}' is not a valid enum value of type CompressionFormat.`);
    }
    return text;
  };
  const createCompressionTransform = (owner, format, decompress, interfaceName) => {
    const id = NC.CompressionCreate(format, decompress);
    const holder = { id, released: false };
    const release = () => {
      if (!holder.released) {
        holder.released = true;
        NC.CompressionRelease(holder.id);
      }
    };
    const emit = (buffer, enqueue) => {
      // Blink enqueues the output in kBufferSize pieces; one Uint8Array per
      // call keeps the same bytes.
      if (buffer.byteLength > 0) enqueue(new Uint8Array(buffer));
    };
    const transform = createNativeTransformStream(Object.create(TransformStream.prototype), {
      transform(chunk, enqueue) {
        const bytes = bufferSourceBytes(chunk, interfaceName);
        let output;
        try {
          output = NC.CompressionTransform(holder.id, bytes);
        } catch (error) {
          release();
          throw error;
        }
        emit(output, enqueue);
      },
      flush(enqueue) {
        let output;
        try {
          output = NC.CompressionFlush(holder.id);
        } finally {
          release();
        }
        emit(output, enqueue);
      },
      cancel() {
        release();
      },
    });
    if (codecRegistry) codecRegistry.register(owner, holder.id, holder);
    return transform;
  };
  class CompressionStream {
    constructor(format) {
      const text = compressionFormat(format, 'CompressionStream');
      createRecord(this, 'CompressionStream', {
        transform: createCompressionTransform(this, text, false, 'CompressionStream'),
      });
    }
    get readable() {
      return generic(this, 'CompressionStream').transform.readable.object;
    }
    get writable() {
      return generic(this, 'CompressionStream').transform.writable.object;
    }
  }
  class DecompressionStream {
    constructor(format) {
      const text = compressionFormat(format, 'DecompressionStream');
      createRecord(this, 'DecompressionStream', {
        transform: createCompressionTransform(this, text, true, 'DecompressionStream'),
      });
    }
    get readable() {
      return generic(this, 'DecompressionStream').transform.readable.object;
    }
    get writable() {
      return generic(this, 'DecompressionStream').transform.writable.object;
    }
  }

  // Blob.stream and BodyStreamBuffer share the worker's byte stream source.
  // Enqueue copies of the slices: the byte controller transfers each chunk.
  const streamFromBytes = (bytes) => {
    let offset = 0;
    const stream = createReadableByteStream(() => undefined, () => {
      const controller = stream.controller;
      const end = Math.min(offset + 65536, bytes.byteLength);
      byteControllerEnqueue(controller, bytes.slice(offset, end));
      offset = end;
      if (offset === bytes.byteLength) {
        byteControllerClose(controller);
        if (controller.pendingPullIntos.length > 0) byteControllerRespond(controller, 0);
      }
      return resolvedWith(undefined);
    }, () => resolvedWith(undefined));
    if (bytes.byteLength === 0) byteControllerClose(stream.controller);
    return stream;
  };
  Object.assign(I.bodyStreams, {
    fromBytes: streamFromBytes,
    isLocked,
    // BodyStreamBuffer::CloseAndLockAndDisturb (body_stream_buffer.cc:428-439).
    lockAndDisturb(stream) {
      byteControllerClose(stream.controller);
      acquireDefaultReader(stream);
      stream.disturbed = true;
    },
  });

  if (I.Blob && typeof I.Blob.prototype.stream !== 'function') {
    defineValue(I.Blob.prototype, 'stream', function stream() {
      return streamFromBytes(I.blobOf(this).bytes).object;
    }, false);
  }

  // The interface objects' @@toStringTag (Blink's class string) and
  // installation on the worker global.
  const interfaces = {
    ReadableStream, ReadableStreamDefaultReader, ReadableStreamBYOBReader, ReadableStreamDefaultController,
    ReadableByteStreamController, ReadableStreamBYOBRequest, WritableStream, WritableStreamDefaultWriter,
    WritableStreamDefaultController, TransformStream, TransformStreamDefaultController,
    CountQueuingStrategy, ByteLengthQueuingStrategy, TextEncoderStream, TextDecoderStream,
    CompressionStream, DecompressionStream,
  };
  for (const [name, value] of Object.entries(interfaces)) {
    Object.defineProperty(value.prototype, Symbol.toStringTag, { value: name, configurable: true });
    exposeGlobal(name, value);
  }
})();
