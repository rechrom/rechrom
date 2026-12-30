// Optional part of worker_streams.js, in the same lexical scope.
// Blink core/streams pipe_to_engine, writable_stream, transform_stream,
// modules/encoding and modules/compression at 6c1d401f.
  const NC = {};
  for (const name of ['CompressionCreate', 'CompressionTransform', 'CompressionFlush', 'CompressionRelease']) {
    NC[name] = global['__worker' + name];
    delete global['__worker' + name];
  }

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

  // Install the partial interface without changing ReadableStream's brand.
  class ReadableStreamPipes {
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
  }
  for (const name of ['pipeThrough', 'pipeTo']) {
    Object.defineProperty(ReadableStream.prototype, name,
      Object.getOwnPropertyDescriptor(ReadableStreamPipes.prototype, name));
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

  exposeStreams({
    WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController,
    TransformStream, TransformStreamDefaultController, TextEncoderStream, TextDecoderStream,
    CompressionStream, DecompressionStream,
  });
