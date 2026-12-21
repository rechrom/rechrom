// Blink modules/crypto at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
// SubtleCrypto (subtle_crypto.cc / subtle_crypto.idl), CryptoKey
// (crypto_key.cc / crypto_key.idl), the algorithm normalization of
// normalize_algorithm.cc and the promise settlement of
// crypto_result_impl.cc, shared by the Window and the dedicated worker
// bootstraps (`webapi_bindings::web_crypto`).
//
// The expression is an installer: (global, native, isSecureContext). Each
// operation converts its arguments (the IDL conversions, whose TypeErrors
// carry the "Failed to execute" prefix), normalizes the algorithm, checks
// the key's algorithm and usages (CryptoKey::CanBeUsedForAlgorithm) and
// hands the operation as flat (name, value) pairs to `native`, which runs it
// on the WebCrypto thread (components/webcrypto, the `webcrypto` crate) and
// calls back in a task of the global's event loop with (ok, value). Every
// failure rejects the operation's promise. wrapKey / unwrapKey / deriveKey
// chain the export or derive step and the encrypt or import step as
// components/webcrypto/algorithm_dispatch.cc does. A CryptoKey's handle is
// its key material (the serialization Chromium's structured clone uses).
(function installSubtleCrypto(global, native, isSecureContext) {
  'use strict';
  if (typeof native !== 'function') return;
  const DOMExceptionClass = global.DOMException;
  const PromiseClass = Promise;
  const TypeErrorClass = TypeError;
  const objectToString = Object.prototype.toString;
  const hasOwn = (object, key) => Object.prototype.hasOwnProperty.call(object, key);
  const isView = ArrayBuffer.isView;
  const promiseThen = Promise.prototype.then;
  const reflectApply = Reflect.apply;
  const startsWith = Function.prototype.call.bind(String.prototype.startsWith);
  // The exceptions SubtleCrypto itself creates (its ExceptionState and its
  // CryptoResultImpl's rejections), as opposed to an author exception
  // thrown by a getter while an argument converts, which rejects unchanged.
  // Only NormalizeAlgorithm's errors are raised through the operation's
  // ExceptionState (subtle_crypto.cc: NormalizeAlgorithm(..., exception_state))
  // and so carry its context prefix; key checks and the backend's Status
  // errors reject through CryptoResultImpl::CompleteWithError without one.
  // Argument-conversion errors build their own prefix.
  const ownErrors = new WeakSet();
  let normalizing = 0;
  const own = (error) => { if (normalizing > 0) ownErrors.add(error); return error; };
  const domException = (name, message) => own(new DOMExceptionClass(message, name));
  const newTypeError = (message) => own(new TypeErrorClass(message));
  const dataError = (message) => domException('DataError', message);

  const USAGES = ['encrypt', 'decrypt', 'sign', 'verify', 'deriveKey', 'deriveBits', 'wrapKey', 'unwrapKey'];
  const FORMATS = ['raw', 'spki', 'pkcs8', 'jwk'];
  const NAMES = [
    'AES-CBC', 'AES-CTR', 'AES-GCM', 'AES-KW', 'HMAC', 'SHA-1', 'SHA-256', 'SHA-384', 'SHA-512',
    'RSASSA-PKCS1-v1_5', 'RSA-PSS', 'RSA-OAEP', 'ECDSA', 'ECDH', 'HKDF', 'PBKDF2', 'Ed25519', 'X25519',
  ];
  const asciiUpper = (text) => text.replace(/[a-z]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 32));
  const UPPER_NAMES = NAMES.map(asciiUpper);

  // WebCryptoAlgorithmInfo::operation_to_params_type: the params dictionary
  // of each algorithm per operation ('' is the plain Algorithm).
  const ENCRYPT = { 'RSA-OAEP': 'RsaOaepParams', 'AES-CTR': 'AesCtrParams', 'AES-CBC': 'AesCbcParams', 'AES-GCM': 'AesGcmParams' };
  const SIGN = { 'RSASSA-PKCS1-v1_5': '', 'RSA-PSS': 'RsaPssParams', ECDSA: 'EcdsaParams', HMAC: '', Ed25519: '' };
  const WRAP = Object.assign({ 'AES-KW': '' }, ENCRYPT);
  const OPERATIONS = {
    encrypt: ENCRYPT,
    decrypt: ENCRYPT,
    sign: SIGN,
    verify: SIGN,
    digest: { 'SHA-1': '', 'SHA-256': '', 'SHA-384': '', 'SHA-512': '' },
    generateKey: {
      'RSASSA-PKCS1-v1_5': 'RsaHashedKeyGenParams', 'RSA-PSS': 'RsaHashedKeyGenParams', 'RSA-OAEP': 'RsaHashedKeyGenParams',
      ECDSA: 'EcKeyGenParams', ECDH: 'EcKeyGenParams', HMAC: 'HmacKeyGenParams',
      'AES-CTR': 'AesKeyGenParams', 'AES-CBC': 'AesKeyGenParams', 'AES-GCM': 'AesKeyGenParams', 'AES-KW': 'AesKeyGenParams',
      Ed25519: '', X25519: '',
    },
    importKey: {
      'RSASSA-PKCS1-v1_5': 'RsaHashedImportParams', 'RSA-PSS': 'RsaHashedImportParams', 'RSA-OAEP': 'RsaHashedImportParams',
      ECDSA: 'EcKeyImportParams', ECDH: 'EcKeyImportParams', HMAC: 'HmacImportParams',
      'AES-CTR': '', 'AES-CBC': '', 'AES-GCM': '', 'AES-KW': '', PBKDF2: '', HKDF: '', Ed25519: '', X25519: '',
    },
    deriveBits: { ECDH: 'EcdhKeyDeriveParams', X25519: 'EcdhKeyDeriveParams', HKDF: 'HkdfParams', PBKDF2: 'Pbkdf2Params' },
    wrapKey: WRAP,
    unwrapKey: WRAP,
    'get key length': {
      'AES-CTR': 'AesDerivedKeyParams', 'AES-CBC': 'AesDerivedKeyParams', 'AES-GCM': 'AesDerivedKeyParams',
      'AES-KW': 'AesDerivedKeyParams', HMAC: 'HmacImportParams', HKDF: '', PBKDF2: '',
    },
  };

  // The usages a key of each algorithm and type may have
  // (components/webcrypto/algorithms/*: all_key_usages / the public and
  // private usage masks).
  const ENCRYPT_USAGES = ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'];
  const DERIVE_USAGES = ['deriveKey', 'deriveBits'];
  const SIGNATURE_USAGES = { public: ['verify'], private: ['sign'] };
  const ALLOWED = {
    'AES-CBC': { secret: ENCRYPT_USAGES }, 'AES-CTR': { secret: ENCRYPT_USAGES }, 'AES-GCM': { secret: ENCRYPT_USAGES },
    'AES-KW': { secret: ['wrapKey', 'unwrapKey'] },
    HMAC: { secret: ['sign', 'verify'] },
    HKDF: { secret: DERIVE_USAGES }, PBKDF2: { secret: DERIVE_USAGES },
    'RSASSA-PKCS1-v1_5': SIGNATURE_USAGES, 'RSA-PSS': SIGNATURE_USAGES, ECDSA: SIGNATURE_USAGES, Ed25519: SIGNATURE_USAGES,
    'RSA-OAEP': { public: ['encrypt', 'wrapKey'], private: ['decrypt', 'unwrapKey'] },
    ECDH: { public: [], private: DERIVE_USAGES }, X25519: { public: [], private: DERIVE_USAGES },
  };
  const familyOf = (name) => {
    if (name.startsWith('AES-')) return 'AES';
    if (name === 'HMAC') return 'HMAC';
    if (name === 'HKDF' || name === 'PBKDF2') return 'KDF';
    if (name.startsWith('RSA')) return 'RSA';
    if (name === 'ECDSA' || name === 'ECDH') return 'EC';
    return 'OKP';
  };
  const IMPORT_FORMATS = {
    AES: ['raw', 'jwk'], HMAC: ['raw', 'jwk'], KDF: ['raw'],
    RSA: ['spki', 'pkcs8', 'jwk'], EC: ['raw', 'spki', 'pkcs8', 'jwk'], OKP: ['raw', 'spki', 'pkcs8', 'jwk'],
  };
  const BLOCK_BITS = { 'SHA-1': 512, 'SHA-256': 512, 'SHA-384': 1024, 'SHA-512': 1024 };

  // ---- BufferSource ----
  const isArrayBuffer = (value) => objectToString.call(value) === '[object ArrayBuffer]';
  const isBufferSource = (value) => isArrayBuffer(value) || isView(value);
  // WebCryptoUtil CopyBytes: the operation works on a copy.
  const copyBuffer = (value) => {
    const view = isView(value)
      ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
      : new Uint8Array(value);
    return new Uint8Array(view).buffer;
  };
  const utf8Encode = (text) => {
    const out = [];
    for (const character of text) {
      const c = character.codePointAt(0);
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return new Uint8Array(out).buffer;
  };
  const utf8Decode = (buffer) => {
    const bytes = new Uint8Array(buffer);
    let text = '';
    for (let index = 0; index < bytes.length;) {
      const lead = bytes[index];
      let count = 0;
      let code = lead;
      if (lead >= 0xf0) { count = 3; code = lead & 7; } else if (lead >= 0xe0) { count = 2; code = lead & 15; } else if (lead >= 0xc0) { count = 1; code = lead & 31; } else if (lead >= 0x80) { throw new SyntaxError('bad UTF-8'); }
      if (index + count >= bytes.length + (count ? 0 : 1)) throw new SyntaxError('bad UTF-8');
      for (let next = 1; next <= count; next++) {
        const byte = bytes[index + next];
        if ((byte & 0xc0) !== 0x80) throw new SyntaxError('bad UTF-8');
        code = (code << 6) | (byte & 63);
      }
      text += String.fromCodePoint(code);
      index += count + 1;
    }
    return text;
  };

  // ---- the IDL conversions of SubtleCrypto's arguments ----
  const typeError = (method, message) =>
    newTypeError(`Failed to execute '${method}' on 'SubtleCrypto': ${message}`);
  const requireArguments = (method, count, present) => {
    if (present < count) {
      throw typeError(method, `${count} argument${count === 1 ? '' : 's'} required, but only ${present} present.`);
    }
  };
  const isObject = (value) => value !== null && (typeof value === 'object' || typeof value === 'function');
  // AlgorithmIdentifier: (object or DOMString).
  const algorithmArgument = (value) => (isObject(value) ? value : String(value));
  const bufferArgument = (method, value) => {
    if (!isBufferSource(value)) {
      throw typeError(method, "The provided value is not of type '(ArrayBuffer or ArrayBufferView)'.");
    }
    return copyBuffer(value);
  };
  const enumArgument = (method, value, values, type) => {
    const text = String(value);
    if (!values.includes(text)) {
      throw typeError(method, `The provided value '${text}' is not a valid enum value of type ${type}.`);
    }
    return text;
  };
  const sequenceOf = (method, value, convert) => {
    if (!isObject(value)) throw typeError(method, 'The provided value cannot be converted to a sequence.');
    const iterator = value[Symbol.iterator];
    if (typeof iterator !== 'function') throw typeError(method, 'The object must have a callable @@iterator property.');
    const items = [];
    for (const item of { [Symbol.iterator]: () => iterator.call(value) }) items.push(convert(item));
    return items;
  };
  const usagesArgument = (method, value) =>
    sequenceOf(method, value, (item) => enumArgument(method, item, USAGES, 'KeyUsage'));
  const keyArgument = (method, value, index) => {
    const state = keyState.get(value);
    if (!state) throw typeError(method, `parameter ${index} is not of type 'CryptoKey'.`);
    return state;
  };
  // JsonWebKey (json_web_key.idl), its members read in lexicographic order.
  const JWK_MEMBERS = ['alg', 'crv', 'd', 'dp', 'dq', 'e', 'ext', 'k', 'key_ops', 'kty', 'n', 'oth', 'p', 'q', 'qi', 'use', 'x', 'y'];
  const JWK_KEY_MEMBERS = ['crv', 'd', 'dp', 'dq', 'e', 'k', 'n', 'p', 'q', 'qi', 'x', 'y'];
  const jwkArgument = (method, value) => {
    const jwk = {};
    if (value === undefined || value === null) return jwk;
    for (const name of JWK_MEMBERS) {
      const member = value[name];
      if (member === undefined) continue;
      if (name === 'ext') jwk.ext = !!member;
      else if (name === 'key_ops') jwk.key_ops = sequenceOf(method, member, String);
      else if (name === 'oth') jwk.oth = true;
      else jwk[name] = String(member);
    }
    return jwk;
  };

  // ---- normalize_algorithm.cc ----
  const missing = (context, name) => newTypeError(`${context}: ${name}: Missing required property`);
  const requiredBuffer = (context, raw, name) => {
    const value = raw[name];
    if (value === undefined) throw missing(context, name);
    if (!isBufferSource(value)) throw newTypeError(`${context}: ${name}: Not a BufferSource`);
    return copyBuffer(value);
  };
  const optionalBuffer = (context, raw, name) => {
    const value = raw[name];
    if (value === undefined) return undefined;
    if (!isBufferSource(value)) throw newTypeError(`${context}: ${name}: Not a BufferSource`);
    return copyBuffer(value);
  };
  // An [EnforceRange] integer member.
  const integer = (context, raw, name, max, required) => {
    const value = raw[name];
    if (value === undefined) {
      if (required) throw missing(context, name);
      return undefined;
    }
    const number = Math.trunc(Number(value));
    if (!Number.isFinite(number) || number < 0 || number > max) {
      throw newTypeError(`${context}: ${name}: Outside of numeric range`);
    }
    return number;
  };
  const hashMember = (context, raw) => {
    const value = raw.hash;
    if (value === undefined) throw newTypeError(`${context}: hash: Missing or not an AlgorithmIdentifier`);
    return normalize('digest', algorithmArgument(value)).name;
  };
  const namedCurveMember = (context, raw) => {
    const value = raw.namedCurve;
    if (value === undefined) throw missing(context, 'namedCurve');
    const curve = String(value);
    if (curve !== 'P-256' && curve !== 'P-384' && curve !== 'P-521') {
      throw domException('NotSupportedError', `${context}: namedCurve: Unrecognized namedCurve`);
    }
    return curve;
  };
  // BigInteger (a Uint8Array, big-endian).
  const bigIntegerMember = (context, raw, name) => {
    const value = raw[name];
    if (value === undefined) throw missing(context, name);
    if (objectToString.call(value) !== '[object Uint8Array]') {
      throw newTypeError(`${context}: ${name}: Not a Uint8Array`);
    }
    return copyBuffer(value);
  };
  const keyMember = (context, raw, name) => {
    const value = raw[name];
    if (value === undefined) throw missing(context, name);
    const state = keyState.get(value);
    if (!state) throw newTypeError(`${context}: ${name}: Must be a CryptoKey`);
    return state;
  };
  const READERS = {
    AesCbcParams: (raw, out, c) => { out.iv = requiredBuffer(c, raw, 'iv'); },
    AesCtrParams: (raw, out, c) => {
      out.counter = requiredBuffer(c, raw, 'counter');
      out.length = integer(c, raw, 'length', 255, true);
    },
    AesGcmParams: (raw, out, c) => {
      out.iv = requiredBuffer(c, raw, 'iv');
      out.tagLength = integer(c, raw, 'tagLength', 255, false);
      out.additionalData = optionalBuffer(c, raw, 'additionalData');
    },
    RsaOaepParams: (raw, out, c) => { out.label = optionalBuffer(c, raw, 'label'); },
    RsaPssParams: (raw, out, c) => { out.saltLength = integer(c, raw, 'saltLength', 0xffffffff, true); },
    EcdsaParams: (raw, out, c) => { out.hash = hashMember(c, raw); },
    RsaHashedKeyGenParams: (raw, out, c) => {
      out.modulusLength = integer(c, raw, 'modulusLength', 0xffffffff, true);
      out.publicExponent = bigIntegerMember(c, raw, 'publicExponent');
      out.hash = hashMember(c, raw);
    },
    RsaHashedImportParams: (raw, out, c) => { out.hash = hashMember(c, raw); },
    EcKeyGenParams: (raw, out, c) => { out.namedCurve = namedCurveMember(c, raw); },
    EcKeyImportParams: (raw, out, c) => { out.namedCurve = namedCurveMember(c, raw); },
    HmacKeyGenParams: (raw, out, c) => {
      out.hash = hashMember(c, raw);
      out.length = integer(c, raw, 'length', 0xffffffff, false);
    },
    HmacImportParams: (raw, out, c) => {
      out.hash = hashMember(c, raw);
      out.length = integer(c, raw, 'length', 0xffffffff, false);
    },
    AesKeyGenParams: (raw, out, c) => { out.length = integer(c, raw, 'length', 0xffff, true); },
    AesDerivedKeyParams: (raw, out, c) => { out.length = integer(c, raw, 'length', 0xffff, true); },
    EcdhKeyDeriveParams: (raw, out, c) => { out.public = keyMember(c, raw, 'public'); },
    HkdfParams: (raw, out, c) => {
      out.hash = hashMember(c, raw);
      out.salt = requiredBuffer(c, raw, 'salt');
      out.info = requiredBuffer(c, raw, 'info');
    },
    Pbkdf2Params: (raw, out, c) => {
      out.salt = requiredBuffer(c, raw, 'salt');
      out.iterations = integer(c, raw, 'iterations', 0xffffffff, true);
      out.hash = hashMember(c, raw);
    },
  };
  // NormalizeAlgorithm: the algorithm's canonical name and the members of
  // its params dictionary for `operation`.
  function normalize(operation, algorithm) {
    normalizing++;
    try {
      return normalizeAlgorithm(operation, algorithm);
    } finally {
      normalizing--;
    }
  }
  function normalizeAlgorithm(operation, algorithm) {
    const raw = typeof algorithm === 'string' ? { name: algorithm } : algorithm;
    if (!isObject(raw)) throw newTypeError('Algorithm: Not an object');
    const rawName = raw.name;
    if (rawName === undefined) throw newTypeError('Algorithm: name: Missing or not a string');
    const index = UPPER_NAMES.indexOf(asciiUpper(String(rawName)));
    if (index < 0) throw domException('NotSupportedError', 'Algorithm: Unrecognized name');
    const name = NAMES[index];
    const table = OPERATIONS[operation];
    if (!hasOwn(table, name)) {
      throw domException('NotSupportedError', `${name}: Unsupported operation: ${operation}`);
    }
    const normalized = { name };
    const dictionary = table[name];
    if (dictionary) READERS[dictionary](raw, normalized, dictionary);
    return normalized;
  }

  // ---- CryptoKey (crypto_key.cc) ----
  const keyState = new WeakMap();
  const stateOf = (key) => {
    const state = keyState.get(key);
    if (!state) throw newTypeError('Illegal invocation');
    return state;
  };
  const canonicalUsages = (usages) => USAGES.filter((usage) => usages.includes(usage));
  const createKey = (type, extractable, algorithm, usages, material) => {
    const key = Object.create(CryptoKey.prototype);
    keyState.set(key, {
      type, extractable, algorithm, usages: canonicalUsages(usages), material,
      algorithmObject: null, usagesObject: null,
    });
    return key;
  };
  // The key algorithm (blink::WebCryptoKeyAlgorithm) of a key the backend
  // created: the normalized members plus what the key data determines.
  const keyAlgorithm = (normalized, record) => {
    const name = normalized.name;
    const algorithm = { name };
    switch (familyOf(name)) {
      case 'AES':
        algorithm.length = record.length;
        break;
      case 'HMAC':
        algorithm.hash = normalized.hash;
        algorithm.length = record.length;
        break;
      case 'RSA':
        algorithm.modulusLength = record.modulusLength;
        algorithm.publicExponent = record.publicExponent;
        algorithm.hash = normalized.hash;
        break;
      case 'EC':
        algorithm.namedCurve = record.namedCurve;
        break;
      default:
        break;
    }
    return algorithm;
  };
  // CryptoKey::algorithm's dictionary (KeyAlgorithm, AesKeyAlgorithm,
  // HmacKeyAlgorithm, RsaHashedKeyAlgorithm, EcKeyAlgorithm).
  const algorithmObject = (algorithm) => {
    const object = { name: algorithm.name };
    if (algorithm.length !== undefined) object.length = algorithm.length;
    if (algorithm.modulusLength !== undefined) {
      object.modulusLength = algorithm.modulusLength;
      object.publicExponent = new Uint8Array(copyBuffer(algorithm.publicExponent));
    }
    if (algorithm.hash !== undefined) object.hash = { name: algorithm.hash };
    if (algorithm.namedCurve !== undefined) object.namedCurve = algorithm.namedCurve;
    return object;
  };
  class CryptoKey {
    constructor() { throw newTypeError('Illegal constructor'); }
    get type() { return stateOf(this).type; }
    get extractable() { return stateOf(this).extractable; }
    get algorithm() {
      const state = stateOf(this);
      if (!state.algorithmObject) state.algorithmObject = algorithmObject(state.algorithm);
      return state.algorithmObject;
    }
    get usages() {
      const state = stateOf(this);
      if (!state.usagesObject) state.usagesObject = state.usages.slice();
      return state.usagesObject;
    }
  }

  // ---- structured serialization (V8ScriptValueSerializerForModules::
  // WriteCryptoKey / V8ScriptValueDeserializerForModules::ReadCryptoKey,
  // bindings/modules/v8/serialization): kCryptoKeyTag ('K'), then the key's
  // type, extractability, usages, algorithm and key data, in the payload
  // layout of `javascript::serialized_script_value::script_value_serializer`
  // (fixed-width little-endian fields, UTF-8 strings with their length) ----
  const registerCloneHooks = global.__structuredCloneHooks;
  if (typeof registerCloneHooks === 'function') {
    const DataViewClass = DataView;
    const Uint8ArrayClass = Uint8Array;
    const fromCharCode = String.fromCharCode;
    const binaryUTF8 = (text) => unescape(encodeURIComponent(text));
    const cloneWriter = (tag) => {
      const parts = [];
      let small = [tag.charCodeAt(0)];
      const flush = () => {
        if (small.length) parts.push(Uint8ArrayClass.from(small));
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
      return {
        uint32,
        string(text) {
          const bytes = binaryUTF8(String(text));
          uint32(bytes.length);
          for (let index = 0; index < bytes.length; index++) small.push(bytes.charCodeAt(index));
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
          const out = new Uint8ArrayClass(total);
          let offset = 0;
          for (const part of parts) {
            out.set(part, offset);
            offset += part.byteLength;
          }
          return out;
        },
      };
    };
    const cloneReader = (bytes) => {
      let offset = 0;
      const view = new DataViewClass(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      const need = (count) => {
        if (offset + count > bytes.byteLength) {
          throw new DOMExceptionClass('Unable to deserialize cloned data.', 'DataCloneError');
        }
      };
      const uint32 = () => {
        need(4);
        const value = view.getUint32(offset, true);
        offset += 4;
        return value;
      };
      const uint64 = () => {
        const low = uint32();
        return uint32() * 4294967296 + low;
      };
      return {
        uint32,
        string() {
          const count = uint32();
          need(count);
          let text = '';
          for (let index = 0; index < count; index++) text += fromCharCode(bytes[offset + index]);
          offset += count;
          return decodeURIComponent(escape(text));
        },
        raw() {
          const count = uint64();
          need(count);
          const out = bytes.slice(offset, offset + count);
          offset += count;
          return out;
        },
      };
    };
    registerCloneHooks((object) => {
      const state = keyState.get(object);
      if (!state) return undefined;
      const algorithm = state.algorithm;
      const writer = cloneWriter('K');
      writer.string(state.type);
      writer.uint32(state.extractable ? 1 : 0);
      writer.string(state.usages.join(','));
      writer.string(algorithm.name);
      writer.uint32(algorithm.length === undefined ? 0xFFFFFFFF : algorithm.length);
      writer.string(algorithm.hash === undefined ? '' : algorithm.hash);
      writer.uint32(algorithm.modulusLength === undefined ? 0 : algorithm.modulusLength);
      writer.raw(algorithm.publicExponent === undefined
        ? new Uint8ArrayClass(0) : new Uint8ArrayClass(copyBuffer(algorithm.publicExponent)));
      writer.string(algorithm.namedCurve === undefined ? '' : algorithm.namedCurve);
      writer.raw(new Uint8ArrayClass(copyBuffer(state.material)));
      return writer.finish();
    }, (tag, bytes) => {
      const reader = cloneReader(bytes);
      const type = reader.string();
      const extractable = reader.uint32() !== 0;
      const usages = reader.string();
      const algorithm = { name: reader.string() };
      const length = reader.uint32();
      if (length !== 0xFFFFFFFF) algorithm.length = length;
      const hash = reader.string();
      if (hash) algorithm.hash = hash;
      const modulusLength = reader.uint32();
      const publicExponent = reader.raw();
      if (modulusLength) {
        algorithm.modulusLength = modulusLength;
        algorithm.publicExponent = publicExponent.buffer;
      }
      const namedCurve = reader.string();
      if (namedCurve) algorithm.namedCurve = namedCurve;
      const material = reader.raw().buffer;
      return createKey(type, extractable, algorithm, usages ? usages.split(',') : [], material);
    }, 'K', CryptoKey.prototype);
  }

  // ---- the operations ----
  // CryptoKey::CanBeUsedForAlgorithm.
  const checkKey = (state, normalized, usage) => {
    if (state.algorithm.name !== normalized.name) {
      throw domException('InvalidAccessError', 'key.algorithm does not match that of operation');
    }
    if (!state.usages.includes(usage)) {
      throw domException('InvalidAccessError', 'key.usages does not permit this operation');
    }
  };
  const operationParams = (op, normalized) => {
    const params = { op };
    for (const name of Object.keys(normalized)) {
      if (name !== 'public') params[name] = normalized[name];
    }
    return params;
  };
  const keyParams = (prefix, state, params) => {
    params[`${prefix}.type`] = state.type;
    params[`${prefix}.algorithm`] = state.algorithm.name;
    params[`${prefix}.material`] = state.material;
    if (state.algorithm.hash !== undefined) params[`${prefix}.hash`] = state.algorithm.hash;
    if (state.algorithm.namedCurve !== undefined) params[`${prefix}.namedCurve`] = state.algorithm.namedCurve;
  };
  // Post the operation to the WebCrypto thread; CryptoResultImpl settles
  // the promise in a task of this global.
  const run = (params) => new PromiseClass((resolve, reject) => {
    const args = [(ok, value) => {
      if (ok) {
        resolve(value);
      } else {
        reject(value[0] === 'TypeError' ? newTypeError(value[1]) : domException(value[0], value[1]));
      }
    }];
    for (const name of Object.keys(params)) {
      const value = params[name];
      if (value !== undefined) args.push(name, value);
    }
    native(...args);
  });

  // The JWK "alg" of a key (jwk.cc and the algorithms' JWK names).
  const jwkAlgorithm = (name, hash, length) => {
    const hashBits = hash === undefined ? undefined : hash.slice(4);
    switch (name) {
      case 'AES-CBC': return `A${length}CBC`;
      case 'AES-CTR': return `A${length}CTR`;
      case 'AES-GCM': return `A${length}GCM`;
      case 'AES-KW': return `A${length}KW`;
      case 'HMAC': return `HS${hashBits}`;
      case 'RSASSA-PKCS1-v1_5': return `RS${hashBits}`;
      case 'RSA-PSS': return `PS${hashBits}`;
      case 'RSA-OAEP': return hash === 'SHA-1' ? 'RSA-OAEP' : `RSA-OAEP-${hashBits}`;
      case 'Ed25519': return 'Ed25519';
      default: return undefined;
    }
  };
  // JwkReader::Init: kty, ext, use, key_ops and alg against the call.
  const checkJwk = (jwk, normalized, extractable, usages, family) => {
    const kty = { AES: 'oct', HMAC: 'oct', RSA: 'RSA', EC: 'EC', OKP: 'OKP' }[family];
    if (jwk.kty === undefined) throw dataError('The required JWK member "kty" was missing');
    if (jwk.kty !== kty) throw dataError(`The JWK "kty" member was not "${kty}"`);
    if (jwk.ext === false && extractable) {
      throw dataError('The "ext" member of the JWK dictionary is inconsistent what that specified by the Web Crypto call');
    }
    let useUsages;
    if (jwk.use !== undefined) {
      if (jwk.use === 'enc') useUsages = ENCRYPT_USAGES;
      else if (jwk.use === 'sig') useUsages = ['sign', 'verify'];
      else throw dataError('The JWK "use" member could not be parsed');
      if (usages.some((usage) => !useUsages.includes(usage))) {
        throw dataError('The JWK "use" member was inconsistent with that specified by the Web Crypto call. The JWK usage must be a superset of those requested');
      }
    }
    if (jwk.key_ops !== undefined) {
      const operations = jwk.key_ops;
      if (operations.some((operation, index) => operations.indexOf(operation) !== index)) {
        throw dataError('The "key_ops" member of the JWK dictionary contains duplicate usages.');
      }
      if (usages.some((usage) => !operations.includes(usage))) {
        throw dataError('The JWK "key_ops" member was inconsistent with that specified by the Web Crypto call. The JWK usage must be a superset of those requested');
      }
      if (useUsages && operations.some((operation) => USAGES.includes(operation) && !useUsages.includes(operation))) {
        throw dataError('The JWK "use" and "key_ops" properties were both found but are inconsistent with each other.');
      }
    }
    if (jwk.alg !== undefined) {
      let expected;
      if (family === 'AES') {
        const k = jwk.k === undefined ? '' : jwk.k;
        expected = jwkAlgorithm(normalized.name, undefined, Math.floor((k.length * 6) / 8) * 8);
      } else {
        expected = jwkAlgorithm(normalized.name, normalized.hash);
      }
      const accepted = normalized.name === 'Ed25519' ? jwk.alg === 'Ed25519' || jwk.alg === 'EdDSA' : jwk.alg === expected;
      if (expected !== undefined && !accepted) {
        throw dataError('The JWK "alg" member was inconsistent with that specified by the Web Crypto call');
      }
    }
  };
  const usagesError = () => domException('SyntaxError', 'Cannot create a key using the specified key usages.');
  const emptyUsagesError = () => domException('SyntaxError', 'Usages cannot be empty when creating a key.');

  // algorithm_dispatch.cc GenerateKey.
  const generateKeyWith = async (normalized, extractable, usages) => {
    const allowed = ALLOWED[normalized.name];
    const all = [].concat(allowed.secret || [], allowed.public || [], allowed.private || []);
    if (usages.some((usage) => !all.includes(usage))) throw usagesError();
    const result = await run(operationParams('generateKey', normalized));
    if (allowed.secret) {
      if (usages.length === 0) throw emptyUsagesError();
      return createKey('secret', extractable, keyAlgorithm(normalized, result), usages, result.material);
    }
    const privateUsages = usages.filter((usage) => allowed.private.includes(usage));
    const publicUsages = usages.filter((usage) => allowed.public.includes(usage));
    if (privateUsages.length === 0) throw emptyUsagesError();
    const publicKey = createKey('public', true, keyAlgorithm(normalized, result.publicKey), publicUsages, result.publicKey.material);
    const privateKey = createKey('private', extractable, keyAlgorithm(normalized, result.privateKey), privateUsages, result.privateKey.material);
    return { publicKey, privateKey };
  };

  // algorithm_dispatch.cc ImportKey.
  const importKeyWith = async (format, bytes, jwk, normalized, extractable, usages) => {
    const name = normalized.name;
    const family = familyOf(name);
    if (!IMPORT_FORMATS[family].includes(format)) {
      throw domException('NotSupportedError', 'Unsupported import key format for algorithm');
    }
    const allowed = ALLOWED[name];
    let type;
    if (allowed.secret) type = 'secret';
    else if (format === 'spki' || format === 'raw') type = 'public';
    else if (format === 'pkcs8') type = 'private';
    else type = jwk.d !== undefined ? 'private' : 'public';
    if (usages.some((usage) => !allowed[type].includes(usage))) throw usagesError();
    if (family === 'KDF' && extractable) throw domException('SyntaxError', 'KDF keys must set extractable=false');
    const params = operationParams('importKey', normalized);
    params.format = format;
    if (format === 'jwk') {
      checkJwk(jwk, normalized, extractable, usages, family);
      for (const member of JWK_KEY_MEMBERS) {
        if (jwk[member] !== undefined) params[`jwk.${member}`] = jwk[member];
      }
      if (jwk.oth) params['jwk.oth'] = '1';
    } else {
      params.keyData = bytes;
    }
    const record = await run(params);
    if (record.type !== 'public' && usages.length === 0) throw emptyUsagesError();
    return createKey(record.type, extractable, keyAlgorithm(normalized, record), usages, record.material);
  };

  // algorithm_dispatch.cc ExportKey: a JWK gets alg, key_ops and ext, its
  // members in the order of the backend's JSON dictionary.
  const exportKeyWith = async (format, state) => {
    if (!state.extractable) throw domException('InvalidAccessError', 'key is not extractable');
    const params = { op: 'exportKey', format };
    keyParams('key', state, params);
    const result = await run(params);
    if (format !== 'jwk') return result;
    const members = Object.assign({}, result);
    const alg = jwkAlgorithm(state.algorithm.name, state.algorithm.hash, state.algorithm.length);
    if (alg !== undefined) members.alg = alg;
    members.key_ops = state.usages.slice();
    members.ext = state.extractable;
    const jwk = {};
    for (const name of Object.keys(members).sort()) jwk[name] = members[name];
    return jwk;
  };

  const deriveBitsWith = (normalized, state, length) => {
    const params = operationParams('deriveBits', normalized);
    keyParams('key', state, params);
    if (normalized.public) keyParams('public', normalized.public, params);
    params.length = length;
    return run(params);
  };

  // GetKeyLength of deriveKey's derived key type (aes.cc / hmac.cc /
  // the KDFs' null length).
  const keyLength = (algorithm) => {
    const family = familyOf(algorithm.name);
    if (family === 'AES') {
      if (algorithm.length === 128 || algorithm.length === 256) return algorithm.length;
      if (algorithm.length === 192) throw domException('OperationError', '192-bit AES keys are not supported');
      throw domException('OperationError', 'AES key length must be 128 or 256 bits');
    }
    if (family === 'HMAC') {
      if (algorithm.length === undefined) return BLOCK_BITS[algorithm.hash];
      if (algorithm.length === 0) throw newTypeError('HMAC key length must not be zero');
      return algorithm.length;
    }
    return null;
  };

  const brand = (receiver) => {
    if (receiver !== subtle) throw newTypeError('Illegal invocation');
  };

  class SubtleCrypto {
    constructor() { throw newTypeError('Illegal constructor'); }
    async encrypt(algorithm, key, data) {
      brand(this);
      requireArguments('encrypt', 3, arguments.length);
      algorithm = algorithmArgument(algorithm);
      const state = keyArgument('encrypt', key, 2);
      data = bufferArgument('encrypt', data);
      const normalized = normalize('encrypt', algorithm);
      checkKey(state, normalized, 'encrypt');
      const params = operationParams('encrypt', normalized);
      keyParams('key', state, params);
      params.data = data;
      return run(params);
    }
    async decrypt(algorithm, key, data) {
      brand(this);
      requireArguments('decrypt', 3, arguments.length);
      algorithm = algorithmArgument(algorithm);
      const state = keyArgument('decrypt', key, 2);
      data = bufferArgument('decrypt', data);
      const normalized = normalize('decrypt', algorithm);
      checkKey(state, normalized, 'decrypt');
      const params = operationParams('decrypt', normalized);
      keyParams('key', state, params);
      params.data = data;
      return run(params);
    }
    async sign(algorithm, key, data) {
      brand(this);
      requireArguments('sign', 3, arguments.length);
      algorithm = algorithmArgument(algorithm);
      const state = keyArgument('sign', key, 2);
      data = bufferArgument('sign', data);
      const normalized = normalize('sign', algorithm);
      checkKey(state, normalized, 'sign');
      const params = operationParams('sign', normalized);
      keyParams('key', state, params);
      params.data = data;
      return run(params);
    }
    async verify(algorithm, key, signature, data) {
      brand(this);
      requireArguments('verify', 4, arguments.length);
      algorithm = algorithmArgument(algorithm);
      const state = keyArgument('verify', key, 2);
      signature = bufferArgument('verify', signature);
      data = bufferArgument('verify', data);
      const normalized = normalize('verify', algorithm);
      checkKey(state, normalized, 'verify');
      const params = operationParams('verify', normalized);
      keyParams('key', state, params);
      params.signature = signature;
      params.data = data;
      return run(params);
    }
    async digest(algorithm, data) {
      brand(this);
      requireArguments('digest', 2, arguments.length);
      algorithm = algorithmArgument(algorithm);
      data = bufferArgument('digest', data);
      const params = operationParams('digest', normalize('digest', algorithm));
      params.data = data;
      return run(params);
    }
    async generateKey(algorithm, extractable, keyUsages) {
      brand(this);
      requireArguments('generateKey', 3, arguments.length);
      algorithm = algorithmArgument(algorithm);
      extractable = !!extractable;
      const usages = usagesArgument('generateKey', keyUsages);
      return generateKeyWith(normalize('generateKey', algorithm), extractable, usages);
    }
    async deriveKey(algorithm, baseKey, derivedKeyType, extractable, keyUsages) {
      brand(this);
      requireArguments('deriveKey', 5, arguments.length);
      algorithm = algorithmArgument(algorithm);
      const state = keyArgument('deriveKey', baseKey, 2);
      derivedKeyType = algorithmArgument(derivedKeyType);
      extractable = !!extractable;
      const usages = usagesArgument('deriveKey', keyUsages);
      const normalized = normalize('deriveBits', algorithm);
      const importAlgorithm = normalize('importKey', derivedKeyType);
      const lengthAlgorithm = normalize('get key length', derivedKeyType);
      checkKey(state, normalized, 'deriveKey');
      const length = keyLength(lengthAlgorithm);
      const bits = await deriveBitsWith(normalized, state, length);
      return importKeyWith('raw', bits, undefined, importAlgorithm, extractable, usages);
    }
    async deriveBits(algorithm, baseKey) {
      brand(this);
      requireArguments('deriveBits', 2, arguments.length);
      algorithm = algorithmArgument(algorithm);
      const state = keyArgument('deriveBits', baseKey, 2);
      const rawLength = arguments[2];
      const length = rawLength === undefined || rawLength === null ? null : Number(rawLength) >>> 0;
      const normalized = normalize('deriveBits', algorithm);
      checkKey(state, normalized, 'deriveBits');
      return deriveBitsWith(normalized, state, length);
    }
    async importKey(format, keyData, algorithm, extractable, keyUsages) {
      brand(this);
      requireArguments('importKey', 5, arguments.length);
      format = enumArgument('importKey', format, FORMATS, 'KeyFormat');
      let bytes;
      let jwk;
      if (isBufferSource(keyData)) {
        bytes = copyBuffer(keyData);
      } else if (keyData === undefined || keyData === null || isObject(keyData)) {
        jwk = jwkArgument('importKey', keyData);
      } else {
        throw typeError('importKey', "The provided value is not of type '(ArrayBuffer or ArrayBufferView or JsonWebKey)'.");
      }
      algorithm = algorithmArgument(algorithm);
      extractable = !!extractable;
      const usages = usagesArgument('importKey', keyUsages);
      if (format === 'jwk') {
        if (!jwk) throw newTypeError('Key data must be an object for JWK import');
      } else if (!bytes) {
        throw newTypeError('Key data must be a BufferSource for non-JWK formats');
      }
      const normalized = normalize('importKey', algorithm);
      return importKeyWith(format, bytes, jwk, normalized, extractable, usages);
    }
    async exportKey(format, key) {
      brand(this);
      requireArguments('exportKey', 2, arguments.length);
      format = enumArgument('exportKey', format, FORMATS, 'KeyFormat');
      const state = keyArgument('exportKey', key, 2);
      return exportKeyWith(format, state);
    }
    async wrapKey(format, key, wrappingKey, wrapAlgorithm) {
      brand(this);
      requireArguments('wrapKey', 4, arguments.length);
      format = enumArgument('wrapKey', format, FORMATS, 'KeyFormat');
      const state = keyArgument('wrapKey', key, 2);
      const wrapping = keyArgument('wrapKey', wrappingKey, 3);
      wrapAlgorithm = algorithmArgument(wrapAlgorithm);
      const normalized = normalize('wrapKey', wrapAlgorithm);
      checkKey(wrapping, normalized, 'wrapKey');
      if (!state.extractable) throw domException('InvalidAccessError', 'key is not extractable');
      const exported = await exportKeyWith(format, state);
      const params = operationParams('encrypt', normalized);
      keyParams('key', wrapping, params);
      params.data = format === 'jwk' ? utf8Encode(JSON.stringify(exported)) : exported;
      return run(params);
    }
    async unwrapKey(format, wrappedKey, unwrappingKey, unwrapAlgorithm, unwrappedKeyAlgorithm, extractable, keyUsages) {
      brand(this);
      requireArguments('unwrapKey', 7, arguments.length);
      format = enumArgument('unwrapKey', format, FORMATS, 'KeyFormat');
      const wrapped = bufferArgument('unwrapKey', wrappedKey);
      const unwrapping = keyArgument('unwrapKey', unwrappingKey, 3);
      unwrapAlgorithm = algorithmArgument(unwrapAlgorithm);
      unwrappedKeyAlgorithm = algorithmArgument(unwrappedKeyAlgorithm);
      extractable = !!extractable;
      const usages = usagesArgument('unwrapKey', keyUsages);
      const normalized = normalize('unwrapKey', unwrapAlgorithm);
      const importAlgorithm = normalize('importKey', unwrappedKeyAlgorithm);
      checkKey(unwrapping, normalized, 'unwrapKey');
      const params = operationParams('decrypt', normalized);
      keyParams('key', unwrapping, params);
      params.data = wrapped;
      const bytes = await run(params);
      if (format !== 'jwk') return importKeyWith(format, bytes, undefined, importAlgorithm, extractable, usages);
      let parsed;
      try {
        parsed = JSON.parse(utf8Decode(bytes));
      } catch (_) {
        throw dataError('JWK input could not be parsed to a JSON dictionary');
      }
      if (!isObject(parsed) || Array.isArray(parsed)) throw dataError('JWK input could not be parsed to a JSON dictionary');
      return importKeyWith(format, undefined, jwkArgument('unwrapKey', parsed), importAlgorithm, extractable, usages);
    }
  }

  // Each operation's ScriptPromiseResolver and ExceptionState carry its
  // ExceptionContext (kOperationInvoke, "SubtleCrypto", the operation), so
  // every exception SubtleCrypto creates rejects with ExceptionState's
  // AddExceptionContext prefix (exception_state.cc;
  // ScriptPromiseResolverBase::RejectWithDOMException / RejectWithTypeError
  // with the resolver's exception context). A message that already names its
  // context, and the receiver check's "Illegal invocation", stay as they are.
  const withContext = (operation, error) => {
    if (!ownErrors.has(error)) return error;
    const message = error.message;
    if (message === '' || startsWith(message, 'Failed to ') || message === 'Illegal invocation') return error;
    const prefixed = `Failed to execute '${operation}' on 'SubtleCrypto': ${message}`;
    return error instanceof DOMExceptionClass ? new DOMExceptionClass(prefixed, error.name) : new TypeErrorClass(prefixed);
  };
  for (const name of Object.getOwnPropertyNames(SubtleCrypto.prototype)) {
    if (name === 'constructor') continue;
    const operation = SubtleCrypto.prototype[name];
    const method = { [name](...args) {
      return reflectApply(promiseThen, reflectApply(operation, this, args), [undefined, (error) => {
        throw withContext(name, error);
      }]);
    } }[name];
    Object.defineProperty(method, 'length', { value: operation.length, configurable: true });
    Object.defineProperty(SubtleCrypto.prototype, name, { value: method, writable: true, configurable: true });
  }

  // Web IDL: operations and attributes are enumerable, and the interface
  // prototypes carry their class string.
  for (const prototype of [SubtleCrypto.prototype, CryptoKey.prototype]) {
    for (const name of Object.getOwnPropertyNames(prototype)) {
      if (name === 'constructor') continue;
      const descriptor = Object.getOwnPropertyDescriptor(prototype, name);
      descriptor.enumerable = true;
      Object.defineProperty(prototype, name, descriptor);
    }
  }
  Object.defineProperty(SubtleCrypto.prototype, Symbol.toStringTag, { value: 'SubtleCrypto', configurable: true });
  Object.defineProperty(CryptoKey.prototype, Symbol.toStringTag, { value: 'CryptoKey', configurable: true });

  const subtle = Object.create(SubtleCrypto.prototype);
  for (const [name, value] of [['SubtleCrypto', SubtleCrypto], ['CryptoKey', CryptoKey]]) {
    Object.defineProperty(global, name, { value, writable: true, configurable: true, enumerable: false });
  }
  // Crypto.subtle ([SecureContext, SameObject]).
  const CryptoInterface = global.Crypto;
  if (typeof CryptoInterface === 'function' && isObject(CryptoInterface.prototype)) {
    const getter = Object.getOwnPropertyDescriptor({
      get subtle() { return isSecureContext() ? subtle : undefined; },
    }, 'subtle').get;
    Object.defineProperty(CryptoInterface.prototype, 'subtle', { get: getter, enumerable: true, configurable: true });
  }
})
