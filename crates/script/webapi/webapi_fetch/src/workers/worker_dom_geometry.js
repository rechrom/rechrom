  // Optional DOMGeometry in the worker_canvas.js scope.
  const pointState = new WeakMap();
  const pt = (object) => {
    const state = pointState.get(object);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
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

  makeTransform = (values) => makeMatrix(DOMMatrix.prototype, from2D(...values), true);
  if (typeof registerCloneHooks === 'function') {
    const POINT_TAGS = { Q: DOMPoint, W: DOMPointReadOnly };
    registerCloneHooks((object) => {
      const point = pointState.get(object);
      if (point) {
        const out = writer(object instanceof DOMPoint ? 'Q' : 'W');
        for (const value of [point.x, point.y, point.z, point.w]) out.double(value);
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
        case 'Q':
        case 'W':
          return makePoint(POINT_TAGS[letter].prototype, r.double(), r.double(), r.double(), r.double());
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
    }, 'QWTYUIO', DOMPointReadOnly.prototype, DOMQuad.prototype, DOMMatrixReadOnly.prototype);
  }
  for (const [name, value] of Object.entries({ DOMMatrixReadOnly, DOMMatrix, DOMPointReadOnly, DOMPoint, DOMQuad })) {
    exposeGlobal(name, value);
  }
