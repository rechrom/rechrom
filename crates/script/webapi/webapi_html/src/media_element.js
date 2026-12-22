// HTMLMediaElement's playback members, MediaError and TimeRanges
// (third_party/blink/renderer/core/html/media/html_media_element.idl,
// media_error.idl and core/html/time_ranges.idl at 6c1d401f), installed on
// the generated HTMLMediaElement interface over the realm's `__media`
// native (`html_media_element::WindowMediaElements::Invoke`).
//
// Every native call returns [value, settlements]: the play() promises the
// call settled synchronously (HTMLMediaElement::InvokeLoadAlgorithm resolves
// or rejects the pending ones at once) are settled here before the member
// returns; later settlements arrive through the dispatcher `install` hands
// the native. A value {__mediaError: name, message} is thrown as that
// DOMException (or TypeError).
(global, native) => {
  'use strict';
  const HTMLMediaElement = global.HTMLMediaElement;
  if (typeof HTMLMediaElement !== 'function' || typeof native !== 'function') return;
  const DOMExceptionClass = global.DOMException;
  const PromiseClass = global.Promise;
  const ObjectDefineProperty = Object.defineProperty;
  const NumberIsFinite = Number.isFinite;
  const WeakMapClass = WeakMap;
  const MapClass = Map;

  const promises = new MapClass();
  let nextPromise = 1;
  const settleOne = (kind, id, name, message) => {
    const entry = promises.get(id);
    if (!entry) return;
    promises.delete(id);
    if (kind === 'resolve') entry.resolve(undefined);
    else entry.reject(new DOMExceptionClass(message, name));
  };
  native('install', (kind, id, name, message) => settleOne(kind, id, name, message));

  const raise = (value) => {
    if (value !== null && typeof value === 'object' && !Array.isArray(value) && value.__mediaError !== undefined) {
      if (value.__mediaError === 'TypeError') throw new TypeError(value.message);
      throw new DOMExceptionClass(value.message, value.__mediaError);
    }
    return value;
  };
  const call = (op, receiver, ...args) => {
    const result = native(op, receiver, ...args);
    const settlements = result[1];
    if (Array.isArray(settlements)) {
      for (const s of settlements) settleOne(s[0], s[1], s[2], s[3]);
    }
    return raise(result[0]);
  };
  const finiteDouble = (value, property) => {
    const number = +value;
    if (!NumberIsFinite(number)) {
      throw new TypeError(`Failed to set the '${property}' property on 'HTMLMediaElement': The provided double value is non-finite.`);
    }
    return number;
  };

  // ---- TimeRanges ----
  const RANGES = new WeakMapClass();
  class TimeRanges {
    constructor() { throw new TypeError('Illegal constructor'); }
    get length() {
      const ranges = RANGES.get(this);
      if (!ranges) throw new TypeError('Illegal invocation');
      return ranges.length / 2;
    }
    start(index) {
      const ranges = RANGES.get(this);
      if (!ranges) throw new TypeError('Illegal invocation');
      if (arguments.length < 1) throw new TypeError("Failed to execute 'start' on 'TimeRanges': 1 argument required, but only 0 present.");
      const i = index >>> 0;
      const length = ranges.length / 2;
      if (i >= length) {
        throw new DOMExceptionClass(`Failed to execute 'start' on 'TimeRanges': The index provided (${i}) is greater than or equal to the maximum bound (${length}).`, 'IndexSizeError');
      }
      return ranges[2 * i];
    }
    end(index) {
      const ranges = RANGES.get(this);
      if (!ranges) throw new TypeError('Illegal invocation');
      if (arguments.length < 1) throw new TypeError("Failed to execute 'end' on 'TimeRanges': 1 argument required, but only 0 present.");
      const i = index >>> 0;
      const length = ranges.length / 2;
      if (i >= length) {
        throw new DOMExceptionClass(`Failed to execute 'end' on 'TimeRanges': The index provided (${i}) is greater than or equal to the maximum bound (${length}).`, 'IndexSizeError');
      }
      return ranges[2 * i + 1];
    }
  }
  ObjectDefineProperty(TimeRanges.prototype, Symbol.toStringTag, { value: 'TimeRanges', configurable: true });
  const makeRanges = (flat) => {
    const ranges = Object.create(TimeRanges.prototype);
    RANGES.set(ranges, Array.isArray(flat) ? flat : []);
    return ranges;
  };

  // ---- MediaError ----
  const ERRORS = new WeakMapClass();
  class MediaError {
    constructor() { throw new TypeError('Illegal constructor'); }
    get code() {
      const error = ERRORS.get(this);
      if (!error) throw new TypeError('Illegal invocation');
      return error.code;
    }
    get message() {
      const error = ERRORS.get(this);
      if (!error) throw new TypeError('Illegal invocation');
      return error.message;
    }
  }
  const ERROR_CODES = [['MEDIA_ERR_ABORTED', 1], ['MEDIA_ERR_NETWORK', 2], ['MEDIA_ERR_DECODE', 3], ['MEDIA_ERR_SRC_NOT_SUPPORTED', 4]];
  for (const [name, value] of ERROR_CODES) {
    ObjectDefineProperty(MediaError, name, { value, enumerable: true });
    ObjectDefineProperty(MediaError.prototype, name, { value, enumerable: true });
  }
  ObjectDefineProperty(MediaError.prototype, Symbol.toStringTag, { value: 'MediaError', configurable: true });
  // The element's MediaError object, the same until the error changes.
  const elementErrors = new WeakMapClass();
  const errorOf = (element, value) => {
    if (!Array.isArray(value)) return null;
    const cached = elementErrors.get(element);
    if (cached && cached.serial === value[2]) return cached.object;
    const object = Object.create(MediaError.prototype);
    ERRORS.set(object, { code: value[0], message: value[1] });
    elementErrors.set(element, { serial: value[2], object });
    return object;
  };

  // ---- HTMLMediaElement members ----
  const proto = HTMLMediaElement.prototype;
  const accessor = (name, get, set) => {
    const descriptor = { get, enumerable: true, configurable: true };
    if (set) descriptor.set = set;
    ObjectDefineProperty(proto, name, descriptor);
  };
  const method = (name, fn) => {
    ObjectDefineProperty(proto, name, { value: fn, writable: true, enumerable: true, configurable: true });
  };

  accessor('error', function () { return errorOf(this, call('error', this)); });
  accessor('currentSrc', function () { return call('currentSrc', this); });
  accessor('networkState', function () { return call('networkState', this); });
  accessor('preload', function () { return call('preload', this); },
    function (value) { call('isMedia', this); this.setAttribute('preload', String(value)); });
  accessor('buffered', function () { return makeRanges(call('buffered', this)); });
  accessor('readyState', function () { return call('readyState', this); });
  accessor('seeking', function () { return call('seeking', this); });
  accessor('currentTime', function () { return call('currentTime', this); },
    function (value) { call('setCurrentTime', this, finiteDouble(value, 'currentTime')); });
  accessor('duration', function () { return call('duration', this); });
  accessor('paused', function () { return call('paused', this); });
  accessor('defaultPlaybackRate', function () { return call('defaultPlaybackRate', this); },
    function (value) { call('setDefaultPlaybackRate', this, finiteDouble(value, 'defaultPlaybackRate')); });
  accessor('playbackRate', function () { return call('playbackRate', this); },
    function (value) { call('setPlaybackRate', this, finiteDouble(value, 'playbackRate')); });
  accessor('preservesPitch', function () { return call('preservesPitch', this); },
    function (value) { call('setPreservesPitch', this, !!value); });
  accessor('played', function () { return makeRanges(call('played', this)); });
  accessor('seekable', function () { return makeRanges(call('seekable', this)); });
  accessor('ended', function () { return call('ended', this); });
  accessor('volume', function () { return call('volume', this); },
    function (value) { call('setVolume', this, finiteDouble(value, 'volume')); });
  accessor('muted', function () { return call('muted', this); },
    function (value) { call('setMuted', this, !!value); });
  // srcObject: no MediaStream or MediaSourceHandle exists, so only null.
  accessor('srcObject', function () { call('isMedia', this); return null; },
    function (value) {
      call('isMedia', this);
      if (value !== null && value !== undefined) {
        throw new TypeError("Failed to set the 'srcObject' property on 'HTMLMediaElement': The provided value is not of type '(MediaSourceHandle or MediaStream)'.");
      }
      call('setSrcObject', this);
    });

  method('load', function load() { call('load', this); });
  method('canPlayType', function canPlayType(type) {
    if (arguments.length < 1) {
      throw new TypeError("Failed to execute 'canPlayType' on 'HTMLMediaElement': 1 argument required, but only 0 present.");
    }
    call('isMedia', this);
    return call('canPlayType', this, String(type));
  });
  method('play', function play() {
    const id = nextPromise++;
    const promise = new PromiseClass((resolve, reject) => { promises.set(id, { resolve, reject }); });
    try {
      const failure = call('play', this, id);
      if (Array.isArray(failure)) settleOne('reject', id, failure[0], failure[1]);
    } catch (error) {
      const entry = promises.get(id);
      promises.delete(id);
      if (entry) entry.reject(error);
    }
    return promise;
  });
  method('pause', function pause() { call('pause', this); });

  // ---- VideoPlaybackQuality (core/html/media/video_playback_quality.idl)
  // and HTMLVideoElement.getVideoPlaybackQuality ----
  const QUALITY = new WeakMapClass();
  class VideoPlaybackQuality {
    constructor() { throw new TypeError('Illegal constructor'); }
    get creationTime() {
      const quality = QUALITY.get(this);
      if (!quality) throw new TypeError('Illegal invocation');
      return quality.creationTime;
    }
    get totalVideoFrames() {
      const quality = QUALITY.get(this);
      if (!quality) throw new TypeError('Illegal invocation');
      return quality.totalVideoFrames;
    }
    get droppedVideoFrames() {
      const quality = QUALITY.get(this);
      if (!quality) throw new TypeError('Illegal invocation');
      return quality.droppedVideoFrames;
    }
    get corruptedVideoFrames() {
      const quality = QUALITY.get(this);
      if (!quality) throw new TypeError('Illegal invocation');
      return 0;
    }
  }
  ObjectDefineProperty(VideoPlaybackQuality.prototype, Symbol.toStringTag, { value: 'VideoPlaybackQuality', configurable: true });
  const exposed = { TimeRanges, MediaError, VideoPlaybackQuality };
  const HTMLVideoElement = global.HTMLVideoElement;
  if (typeof HTMLVideoElement === 'function') {
    ObjectDefineProperty(HTMLVideoElement.prototype, 'getVideoPlaybackQuality', {
      value: function getVideoPlaybackQuality() {
        const counts = call('videoPlaybackQuality', this);
        const quality = Object.create(VideoPlaybackQuality.prototype);
        const performance = global.performance;
        QUALITY.set(quality, {
          creationTime: performance && typeof performance.now === 'function' ? performance.now() : 0,
          totalVideoFrames: counts[0],
          droppedVideoFrames: counts[1],
        });
        return quality;
      },
      writable: true, enumerable: true, configurable: true,
    });
    // HTMLVideoElement.requestVideoFrameCallback / cancelVideoFrameCallback
    // (modules/video_rvfc/html_video_element_video_frame_callback.idl):
    // the callback runs in the rendering steps with (now, metadata) for the
    // next presented frame.
    ObjectDefineProperty(HTMLVideoElement.prototype, 'requestVideoFrameCallback', {
      value: function requestVideoFrameCallback(callback) {
        if (arguments.length < 1) {
          throw new TypeError("Failed to execute 'requestVideoFrameCallback' on 'HTMLVideoElement': 1 argument required, but only 0 present.");
        }
        if (typeof callback !== 'function') {
          throw new TypeError("Failed to execute 'requestVideoFrameCallback' on 'HTMLVideoElement': The callback provided as parameter 1 is not a function.");
        }
        return call('requestVideoFrameCallback', this, callback);
      },
      writable: true, enumerable: true, configurable: true,
    });
    ObjectDefineProperty(HTMLVideoElement.prototype, 'cancelVideoFrameCallback', {
      value: function cancelVideoFrameCallback(handle) {
        if (arguments.length < 1) {
          throw new TypeError("Failed to execute 'cancelVideoFrameCallback' on 'HTMLVideoElement': 1 argument required, but only 0 present.");
        }
        call('cancelVideoFrameCallback', this, handle >>> 0);
      },
      writable: true, enumerable: true, configurable: true,
    });
  }
  for (const name of Object.keys(exposed)) {
    ObjectDefineProperty(global, name, { value: exposed[name], writable: true, enumerable: false, configurable: true });
  }
}
