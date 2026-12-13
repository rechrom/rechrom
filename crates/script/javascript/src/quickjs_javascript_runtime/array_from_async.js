(() => {
    'use strict';
    // Array.fromAsync (ECMA-262 2024, 23.1.2.2; V8 src/builtins/
    // array-from-async.tq), installed on each realm's Array constructor
    // before author code runs: the intrinsics it uses are captured here.
    const ArrayConstructor = Array;
    const ObjectConstructor = Object;
    const ProxyConstructor = Proxy;
    const TypeErrorConstructor = TypeError;
    const apply = Reflect.apply;
    const defineProperty = Object.defineProperty;
    const trunc = Math.trunc;
    const min = Math.min;
    const asyncIteratorSymbol = Symbol.asyncIterator;
    const iteratorSymbol = Symbol.iterator;
    const MAX_SAFE_INTEGER = 9007199254740991;

    // IsConstructor: only a constructor's Proxy has [[Construct]]; the trap
    // answers without reading the target's prototype.
    const constructTrap = {__proto__: null, construct() { return constructTrap; }};
    function IsConstructor(value) {
        if (typeof value !== 'function') return false;
        try {
            new (new ProxyConstructor(value, constructTrap))();
            return true;
        } catch {
            return false;
        }
    }
    // GetMethod (7.3.10).
    function GetMethod(value, key) {
        const method = value[key];
        if (method === undefined || method === null) return undefined;
        if (typeof method !== 'function') {
            throw new TypeErrorConstructor('Array.fromAsync: the iterator method is not callable');
        }
        return method;
    }
    // ToLength (7.1.20) of LengthOfArrayLike.
    function ToLength(value) {
        const number = +value;
        if (!(number > 0)) return 0;
        return min(trunc(number), MAX_SAFE_INTEGER);
    }
    // CreateDataPropertyOrThrow (7.3.7).
    function CreateDataPropertyOrThrow(object, key, value) {
        defineProperty(object, key, {
            __proto__: null, value, writable: true, enumerable: true, configurable: true,
        });
    }

    // The async function is fromAsyncClosure run by AsyncFunctionStart over
    // a new %Promise% capability: every abrupt step rejects the promise.
    async function fromAsync(asyncItems, mapfn = undefined, thisArg = undefined) {
        const C = this;
        let mapping = false;
        if (mapfn !== undefined) {
            if (typeof mapfn !== 'function') {
                throw new TypeErrorConstructor('Array.fromAsync: the mapper is not a function');
            }
            mapping = true;
        }
        const usingAsyncIterator = GetMethod(asyncItems, asyncIteratorSymbol);
        const usingSyncIterator =
            usingAsyncIterator === undefined ? GetMethod(asyncItems, iteratorSymbol) : undefined;
        if (usingAsyncIterator !== undefined || usingSyncIterator !== undefined) {
            const A = IsConstructor(C) ? new C() : new ArrayConstructor(0);
            // GetIteratorFromMethod with the method read above (and
            // CreateAsyncFromSyncIterator for a sync iterator): for-await
            // over a holder whose one method lends that iterator. A throw in
            // the body runs AsyncIteratorClose, as IfAbruptCloseAsyncIterator.
            const holder = {__proto__: null};
            if (usingAsyncIterator !== undefined) {
                holder[asyncIteratorSymbol] = () => apply(usingAsyncIterator, asyncItems, []);
            } else {
                holder[iteratorSymbol] = () => apply(usingSyncIterator, asyncItems, []);
            }
            let k = 0;
            for await (const nextValue of holder) {
                if (k >= MAX_SAFE_INTEGER) {
                    throw new TypeErrorConstructor('Array.fromAsync: too many items');
                }
                const mappedValue = mapping ? await apply(mapfn, thisArg, [nextValue, k]) : nextValue;
                CreateDataPropertyOrThrow(A, k, mappedValue);
                k++;
            }
            A.length = k;
            return A;
        }
        // The array-like path: ToObject, LengthOfArrayLike, each value and
        // mapped value awaited.
        const arrayLike = ObjectConstructor(asyncItems);
        const len = ToLength(arrayLike.length);
        const A = IsConstructor(C) ? new C(len) : new ArrayConstructor(len);
        for (let k = 0; k < len; k++) {
            const kValue = await arrayLike[k];
            const mappedValue = mapping ? await apply(mapfn, thisArg, [kValue, k]) : kValue;
            CreateDataPropertyOrThrow(A, k, mappedValue);
        }
        A.length = len;
        return A;
    }
    defineProperty(ArrayConstructor, 'fromAsync', {
        __proto__: null, value: fromAsync, writable: true, enumerable: false, configurable: true,
    });
})
