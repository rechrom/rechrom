// The worker realm's URLPattern (core/url_pattern url_pattern.idl,
// [Exposed=(Window,Worker)], at 6c1d401f) part of the bootstrap (see
// worker_global_scope.js `__workerInternals`).
//
// The interface over the natives the Window binds too
// (`webapi_fetch::url_pattern::URLPattern`), run by
// `workers::worker_url_pattern`: this part performs the Web IDL
// conversions of the generated V8URLPattern callbacks (the constructor's
// overload resolution, the (USVString or URLPatternInit) union, the
// URLPatternInit and URLPatternOptions dictionaries read in member order)
// and calls `__workerURLPattern(operation, ...)`. The component regular
// expressions run on this realm's intrinsic RegExp with the 'v' flag
// (ScriptRegexp, url_pattern_component.cc:278-283), registered as the
// `urlpatternregexp` entry point before any worker script runs.
(() => {
  'use strict';
  const global = globalThis;
  const I = global.__workerInternals;
  const native = global.__workerURLPattern;
  delete global.__workerURLPattern;
  const { exposeGlobal, N } = I;

  // ScriptRegexp (webapi_fetch `url_pattern::script_regexp`): op 0 whether
  // `source` compiles; op 1 the capture values (undefined for a group that
  // did not participate) of a match of `input` at index 0, or null.
  const IntrinsicRegExp = RegExp, regExpExec = RegExp.prototype.exec;
  const apply = Reflect.apply, IntrinsicMap = Map;
  const mapGet = Map.prototype.get, mapSet = Map.prototype.set;
  let cache = new IntrinsicMap(), cached = 0;
  N.Register('urlpatternregexp', (op, source, ignoreCase, input) => {
    const flags = ignoreCase ? 'vi' : 'v', key = flags + '/' + source;
    let re = apply(mapGet, cache, [key]);
    if (re === undefined) {
      try {
        re = new IntrinsicRegExp(source, flags);
      } catch (_) {
        return op === 0 ? false : null;
      }
      if (++cached > 1024) {
        cache = new IntrinsicMap();
        cached = 1;
      }
      apply(mapSet, cache, [key, re]);
    }
    if (op === 0) return true;
    const match = apply(regExpExec, re, [input]);
    if (match === null || match.index !== 0) return null;
    const groups = [];
    for (let i = 1; i < match.length; ++i) groups[i - 1] = match[i];
    return groups;
  });

  // Web IDL USVString conversion (ToString, then lone surrogates replaced).
  const usv = (value) => {
    const text = `${value}`;
    return typeof text.toWellFormed === 'function' ? text.toWellFormed() : text;
  };
  const isObject = (value) => (typeof value === 'object' && value !== null) || typeof value === 'function';

  // URLPatternInit (url_pattern_init.idl): members read in lexicographic
  // order; the natives take them in component order.
  const INIT_ORDER = ['protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash', 'baseURL'];
  const READ_ORDER = ['baseURL', 'hash', 'hostname', 'password', 'pathname', 'port', 'protocol', 'search', 'username'];
  // The (USVString or URLPatternInit) union: undefined, null and objects are
  // the dictionary, anything else the string. Encoded as `0, string` or
  // `1, ...members`.
  const encodeInput = (value) => {
    if (value !== undefined && value !== null && !isObject(value)) return [0, usv(value)];
    const init = {};
    if (value !== undefined && value !== null) {
      for (const name of READ_ORDER) {
        const member = value[name];
        if (member !== undefined) init[name] = usv(member);
      }
    }
    return [1, ...INIT_ORDER.map((name) => init[name])];
  };
  // URLPatternOptions (url_pattern_options.idl): ignoreCase = false.
  const readIgnoreCase = (options, member, index) => {
    if (options === undefined || options === null) return false;
    if (!isObject(options)) {
      throw new TypeError(`Failed to ${member}: parameter ${index} is not of type 'URLPatternOptions'.`);
    }
    const ignoreCase = options.ignoreCase;
    return ignoreCase === undefined ? false : !!ignoreCase;
  };

  const patterns = new WeakMap();
  // A collected URLPattern releases its native pattern.
  const registry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((id) => native('release', id))
    : null;
  const stateOf = (pattern) => {
    const state = patterns.get(pattern);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  const match = (operation, pattern, input, baseURL) => {
    const state = stateOf(pattern);
    const encoded = encodeInput(input);
    const hasBaseURL = baseURL !== undefined;
    return native(operation, state.id, hasBaseURL, hasBaseURL ? usv(baseURL) : undefined, ...encoded);
  };

  class URLPattern {
    // constructor(URLPatternInput input, USVString baseURL, optional
    // URLPatternOptions options = {}) and constructor(optional
    // URLPatternInput input = {}, optional URLPatternOptions options = {}):
    // Web IDL overload resolution (3.7.7) by the argument count, then the
    // second argument (undefined, null and objects select the options).
    constructor(input = undefined, baseURLOrOptions = undefined, options = undefined) {
      const second = arguments[1];
      const withBaseURL = arguments.length >= 3 ||
        (arguments.length === 2 && second !== undefined && second !== null && !isObject(second));
      let created;
      if (withBaseURL) {
        const encoded = encodeInput(input);
        const baseURL = usv(baseURLOrOptions);
        const ignoreCase = readIgnoreCase(options, "construct 'URLPattern'", 3);
        created = native('create', true, baseURL, ignoreCase, ...encoded);
      } else {
        const encoded = encodeInput(input);
        const ignoreCase = readIgnoreCase(baseURLOrOptions, "construct 'URLPattern'", 2);
        created = native('create', false, undefined, ignoreCase, ...encoded);
      }
      patterns.set(this, {
        id: created[0],
        protocol: created[1],
        username: created[2],
        password: created[3],
        hostname: created[4],
        port: created[5],
        pathname: created[6],
        search: created[7],
        hash: created[8],
        hasRegExpGroups: created[9],
      });
      if (registry) registry.register(this, created[0]);
    }
    test(input = undefined, baseURL = undefined) {
      return match('test', this, input, baseURL);
    }
    exec(input = undefined, baseURL = undefined) {
      return match('exec', this, input, baseURL);
    }
    get protocol() { return stateOf(this).protocol; }
    get username() { return stateOf(this).username; }
    get password() { return stateOf(this).password; }
    get hostname() { return stateOf(this).hostname; }
    get port() { return stateOf(this).port; }
    get pathname() { return stateOf(this).pathname; }
    get search() { return stateOf(this).search; }
    get hash() { return stateOf(this).hash; }
    get hasRegExpGroups() { return stateOf(this).hasRegExpGroups; }
  }
  Object.defineProperty(URLPattern.prototype, Symbol.toStringTag, {
    value: 'URLPattern', writable: false, enumerable: false, configurable: true,
  });
  exposeGlobal('URLPattern', URLPattern);
})();
