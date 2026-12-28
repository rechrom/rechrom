//! JavaScriptHostRuntime primitives, backed by the current Worker's handles.
//! Release handle-table borrows before calling back into script.
use super::*;
use javascript::{JavaScriptSerializationError, SerializedScriptValue};

fn raw(v: Js) -> HostValue {
    HostValue::JavaScriptValue(v.value())
}
fn ok(value: HostValue) -> HostResult {
    HostResult {
        value,
        ..Default::default()
    }
}
fn result(v: Result<Js, Js>) -> HostResult {
    match v {
        Ok(v) => ok(raw(v)),
        Err(e) => HostResult {
            thrown: Some(raw(e)),
            ..Default::default()
        },
    }
}
fn function(f: &JavaScriptFunction) -> Js {
    f.Implementation::<Js>().cloned().unwrap_or_default()
}
impl Host {
    fn convert(&self, name: &str, v: &HostValue) -> HostResult {
        match self.run(name, &[self.encode(v)]) {
            Ok(v) => ok(self.decode(&v, HostArgumentPolicy::Values)),
            Err(e) => result(Err(e)),
        }
    }
}
impl JavaScriptHostRuntime for Host {
    fn CreateChildRealm(&mut self, b: Bindings) -> Result<JavaScriptRealm, JavaScriptException> {
        Ok(Self::create(b))
    }
    fn WithRealm(
        &mut self,
        r: &JavaScriptRealm,
        run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> Result<(), JavaScriptException> {
        run(&mut Host::realm(r));
        Ok(())
    }
    fn GlobalObject(&mut self) -> HostValue {
        raw(self.js("global", &[]))
    }
    fn GlobalPrototype(&mut self) -> HostValue {
        raw(self.js("globalPrototype", &[]))
    }
    fn IsSameObject(&mut self, l: &HostValue, r: &HostValue) -> bool {
        self.encode(l).same(&self.encode(r))
    }
    fn CreateHostObjectNamespace(
        &mut self,
        host: Bindings,
        initial: bool,
    ) -> Result<JavaScriptHostObjectNamespace, JavaScriptException> {
        let ns = if initial {
            self.0
                .root
                .owner
                .set(host.borrow().NativeObjectOwnerIdentity());
            self.0.root.host.replace(host);
            self.0.root.clone()
        } else {
            let ns = Namespace::new(Rc::downgrade(&self.0), host);
            self.0
                .spaces
                .borrow_mut()
                .insert(ns.key, Rc::downgrade(&ns));
            ns
        };
        Ok(JavaScriptHostObjectNamespace::new(ns))
    }
    fn SelectDocumentHostObjectNamespace(&mut self, ns: &JavaScriptHostObjectNamespace) {
        if let Some(ns) = ns.ImplementationOwner::<Namespace>() {
            self.0.selected.replace(ns);
        }
    }
    fn CallbackContext(&self) -> JavaScriptCallbackContext {
        self.0.context.clone()
    }
    fn IsExecutionTerminating(&self) -> bool {
        self.0.context.IsExecutionTerminating()
    }
    fn ExceptionMessage(&mut self, v: &HostValue) -> JavaScriptExceptionMessage {
        JavaScriptExceptionMessage {
            message: self
                .diagnostic(&self.encode(v))
                .message
                .encode_utf16()
                .collect(),
            location: None,
        }
    }
    fn TaskAttributionTracker(&self) -> Rc<TaskAttributionTracker> {
        self.0.tracker.clone()
    }
    fn IsInContext(&self) -> bool {
        self.0.context.ContextIsValid()
    }
    fn EnterHostObjectNamespace(
        &mut self,
        ns: &JavaScriptHostObjectNamespace,
    ) -> Box<dyn JavaScriptHostObjectNamespaceScope> {
        let owner = ns
            .ImplementationOwner::<Namespace>()
            .expect("host JS namespace");
        Box::new(Restore::set(&self.0.active, owner.key))
    }
    fn NewError(&mut self, k: JavaScriptExceptionKind, message: &str) -> HostValue {
        raw(self.error(k, message))
    }
    fn DeferMicrotaskCheckpoint(&mut self) -> Box<dyn JavaScriptMicrotaskCheckpointScope> {
        Box::new(Restore::set(&self.0.depth, self.0.depth.get() + 1))
    }
    fn RealmIdentity(&self) -> u64 {
        self.0.id.into()
    }
    fn IsUndefined(&mut self, v: &HostValue) -> bool {
        self.encode(v).kind() == 0
    }
    fn IsNull(&mut self, v: &HostValue) -> bool {
        self.encode(v).kind() == 1
    }
    fn IsCallable(&mut self, v: &HostValue) -> bool {
        self.encode(v).kind() == 5
    }
    fn CallableFunction(&mut self, v: &HostValue) -> Option<JavaScriptFunction> {
        let js = self.encode(v);
        (js.kind() == 5).then(|| js.function())
    }
    fn IsObject(&mut self, v: &HostValue) -> bool {
        matches!(self.encode(v).kind(), 5..=8)
    }
    fn GetProperty(&mut self, v: &HostValue, name: &str) -> HostResult {
        result(self.run("get", &[self.encode(v), Js::string(name)]))
    }
    fn SetProperty(&mut self, v: &HostValue, name: &str, value: &HostValue) -> HostResult {
        result(self.run(
            "set",
            &[self.encode(v), Js::string(name), self.encode(value)],
        ))
    }
    fn NewTypeError(&mut self, message: &[u16]) -> HostResult {
        result(self.run("error", &[Js::num(1.), Js::units(message)]))
    }
    fn EvaluateClassicScript(&mut self, source: &[u16], base: &str) -> HostResult {
        result(self.evaluate(Js::units(source), base))
    }
    fn PrimitiveString(&mut self, v: &HostValue) -> Option<Rc<[u16]>> {
        let js = self.encode(v);
        (js.kind() == 4).then(|| js.to_units().into())
    }
    fn CreateNativeFunction(&mut self, callback: Rc<dyn JavaScriptNativeFunction>) -> HostResult {
        let f = self.callback("", 0, move |h, values| {
            let args: Vec<_> = values.iter().cloned().map(raw).collect();
            let r = callback.Call(h, &args[0], &args[1..]);
            h.answer(r)
        });
        ok(raw(f))
    }
    fn HostArgument(&mut self, v: &HostValue) -> HostValue {
        self.decode(&self.encode(v), HostArgumentPolicy::Values)
    }
    fn CaptureExceptionStack(&mut self, v: &HostValue, _: &HostValue, _: &HostValue) -> HostResult {
        self.GetProperty(v, "stack")
    }
    fn CallValue(&mut self, f: &HostValue, this: &HostValue, args: &[HostValue]) -> HostResult {
        result(self.call(self.encode(f), this, args))
    }
    fn InvokeCallback(
        &mut self,
        f: &HostValue,
        this: &HostValue,
        args: &[HostValue],
    ) -> Result<(), (HostValue, JavaScriptException)> {
        self.call(self.encode(f), this, args)
            .map(|_| ())
            .map_err(|e| {
                let d = self.diagnostic(&e);
                (raw(e), d)
            })
    }
    fn NewPromiseCapability(&mut self) -> Result<JavaScriptPromiseCapability, JavaScriptException> {
        let cap = self
            .run("capability", &[])
            .map_err(|e| self.diagnostic(&e))?;
        let get = |key| self.js("get", &[cap.clone(), Js::string(key)]);
        Ok(JavaScriptPromiseCapability {
            promise: raw(get("promise")),
            resolve: get("resolve").function(),
            reject: get("reject").function(),
        })
    }
    fn PromiseResolve(&mut self, v: &HostValue) -> HostResult {
        result(self.run("resolve", &[self.encode(v)]))
    }
    fn PerformPromiseThen(
        &mut self,
        v: &HostValue,
        yes: &JavaScriptFunction,
        no: &JavaScriptFunction,
    ) -> HostResult {
        result(self.run("then", &[self.encode(v), function(yes), function(no)]))
    }
    fn MarkPromiseHandled(&mut self, v: &HostValue) -> HostResult {
        result(self.run("handled", &[self.encode(v)]))
    }
    fn CaptureSourceLocation(&self, _: usize) -> Option<JavaScriptSourceLocation> {
        None
    }
    fn ScriptToolInvocationId(&self) -> Option<[u64; 2]> {
        self.0.tool.get()
    }
    fn EnterScriptToolInvocation(
        &mut self,
        id: [u64; 2],
    ) -> Box<dyn JavaScriptScriptToolInvocationScope> {
        Box::new(Restore::set(&self.0.tool, Some(id)))
    }
    fn CreateHostFunction(&mut self, b: &HostFunctionBinding) -> HostResult {
        let m = b.callback.clone();
        let data: Vec<_> = b.data.iter().map(|v| self.encode(v)).collect();
        let f = self.callback(&b.name, b.length, move |h, values| {
            let mut args = vec![values[0].clone()];
            args.extend_from_slice(&data);
            args.extend_from_slice(&values[1..]);
            h.invoke(m.receiver, HostOperation::kCall, &m.name, None, &args)
        });
        ok(raw(f))
    }
    fn CreateNamedPropertiesObject(&mut self, b: &HostNamedPropertiesBinding) -> HostResult {
        let holder = self.encode(&b.holder);
        let Some((key, id)) = holder.object() else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "Expected a platform object",
            );
        };
        let replace = b.wrapper && id != 0;
        let mut args = vec![
            holder,
            self.encode(&b.prototype),
            Js::num(replace as u8 as f64),
            Js::num(match b.setter_conversion {
                HostNamedSetterConversion::Any => 0.,
                HostNamedSetterConversion::DOMString => 1.,
                HostNamedSetterConversion::LegacyNullToEmptyString => 2.,
            }),
        ];
        for name in [&b.getter, &b.setter, &b.query, &b.deleter, &b.enumerator] {
            if name.is_empty() {
                args.push(Js::default());
                continue;
            }
            let member = name.clone();
            // The holder is the native receiver. Only the name and optional
            // value are arguments of a named property interceptor.
            args.push(self.callback("", 0, move |h, a| {
                let _scope = Restore::set(&h.0.active, key);
                h.invoke(id, HostOperation::kCall, &member, None, &a[1..])
            }));
        }
        let value = self.run("named", &args);
        if replace {
            if let (Ok(wrapper), Some(ns)) = (&value, self.space(key)) {
                ns.wrappers.borrow_mut().insert(id, wrapper.clone());
            }
        }
        result(value)
    }
    fn DispatchException(&mut self, v: &HostValue, d: Option<&JavaScriptException>) -> bool {
        let handler = self
            .0
            .global
            .try_borrow()
            .ok()
            .and_then(|g| g.ExceptionHandler());
        handler.is_some_and(|handler| handler(self, v, d))
    }
    fn ReportExceptionAt(&mut self, v: &HostValue, d: Option<&JavaScriptException>) -> HostResult {
        if !self.DispatchException(v, d) {
            let e = d
                .cloned()
                .unwrap_or_else(|| self.diagnostic(&self.encode(v)));
            self.0.pending.borrow_mut().push(e);
        }
        HostResult::default()
    }
    fn IsProxy(&mut self, v: &HostValue) -> bool {
        self.js("proxy", &[self.encode(v)]).to_number() != 0.
    }
    fn IsConstructor(&mut self, v: &HostValue) -> bool {
        self.js("constructor", &[self.encode(v)]).to_number() != 0.
    }
    fn ToBoolean(&mut self, v: &HostValue) -> bool {
        self.js("boolean", &[self.encode(v)]).to_number() != 0.
    }
    fn Construct(
        &mut self,
        ctor: &HostValue,
        args: &[HostValue],
        target: &HostValue,
    ) -> HostResult {
        let mut a = vec![self.encode(ctor), self.encode(target)];
        a.extend(args.iter().map(|v| self.encode(v)));
        result(self.run("construct", &a))
    }
    fn GetPropertyWithKey(&mut self, v: &HostValue, k: &HostValue) -> HostResult {
        result(self.run("get", &[self.encode(v), self.encode(k)]))
    }
    fn WellKnownSymbol(&mut self, s: HostSymbol) -> HostValue {
        match s {
            HostSymbol::kIterator => raw(self.js("iterator", &[])),
            _ => HostValue::default(),
        }
    }
    fn IterateSequence(&mut self, v: &HostValue, method: &HostValue) -> HostResult {
        match self.run("iterate", &[self.encode(v), self.encode(method)]) {
            Ok(array) => {
                let len = self
                    .js("get", &[array.clone(), Js::string("length")])
                    .to_number() as usize;
                ok(HostValue::Array(
                    (0..len)
                        .map(|i| raw(self.js("get", &[array.clone(), Js::num(i as f64)])))
                        .collect(),
                ))
            }
            Err(e) => result(Err(e)),
        }
    }
    fn OwnEnumerablePropertyNames(&mut self, v: &HostValue) -> HostResult {
        match self.run("keys", &[self.encode(v)]) {
            Ok(array) => {
                let len = self
                    .js("get", &[array.clone(), Js::string("length")])
                    .to_number() as usize;
                ok(HostValue::Array(
                    (0..len)
                        .map(|i| {
                            HostValue::String(
                                self.js("get", &[array.clone(), Js::num(i as f64)]).text(),
                            )
                        })
                        .collect(),
                ))
            }
            Err(e) => result(Err(e)),
        }
    }
    fn SetPrototype(&mut self, v: &HostValue, proto: &HostValue) -> HostResult {
        result(self.run("setPrototype", &[self.encode(v), self.encode(proto)]))
    }
    fn CreateFrozenArray(&mut self, values: &[HostValue]) -> HostResult {
        result(self.run(
            "frozen",
            &values.iter().map(|v| self.encode(v)).collect::<Vec<_>>(),
        ))
    }
    fn CreateTypedArray(&mut self, kind: &str, b: &[u8]) -> HostResult {
        result(self.run("typed", &[Js::string(kind), Js::bytes(b)]))
    }
    fn PerformMicrotaskCheckpoint(&mut self) -> Vec<JavaScriptException> {
        self.checkpoint();
        self.0.pending.take()
    }
    fn RunMicrotasksAfterOutermostCallback(&mut self) {
        self.checkpoint()
    }
    fn Call(
        &mut self,
        f: &JavaScriptFunction,
        this: &HostValue,
        args: &[HostValue],
    ) -> JavaScriptResult {
        self.script_result(self.call(function(f), this, args), "")
    }
    fn ToString(&mut self, v: &HostValue) -> HostResult {
        self.convert("toString", v)
    }
    fn ToInt32(&mut self, v: &HostValue) -> HostResult {
        self.convert("int32", v)
    }
    fn ToNumber(&mut self, v: &HostValue) -> HostResult {
        self.convert("number", v)
    }
    fn SerializeForStorage(
        &mut self,
        _: &HostValue,
    ) -> Result<SerializedScriptValue, JavaScriptSerializationError> {
        Err(JavaScriptSerializationError::DataCloneError(
            "host scripting does not support persistent serialization".into(),
        ))
    }
    fn Deserialize(
        &mut self,
        _: &SerializedScriptValue,
    ) -> Result<HostValue, JavaScriptSerializationError> {
        Err(JavaScriptSerializationError::DataCloneError(
            "host scripting does not support persistent serialization".into(),
        ))
    }
    fn Clone(&mut self, v: &HostValue) -> HostResult {
        result(self.run("clone", &[self.encode(v)]))
    }
    fn EnqueueMicrotask(&mut self, f: &JavaScriptFunction) -> HostResult {
        let callback = f.clone();
        let realm = Rc::downgrade(&self.0);
        match self.0.Enqueue(Box::new(move |host| {
            if let (Some(host), Some(realm)) = (host, realm.upgrade()) {
                if let Some(error) = host.Call(&callback, &HostValue::default(), &[]).exception {
                    realm.pending.borrow_mut().push(error);
                }
            }
        })) {
            Ok(()) => HostResult::default(),
            Err(_) => HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "Microtask enqueue failed",
            ),
        }
    }
    fn TypedArrayInfo(&mut self, v: &HostValue) -> Option<(&'static str, usize)> {
        let js = self.encode(v);
        let name = self.js("typedName", std::slice::from_ref(&js)).text();
        let kinds = [
            "Uint8Array",
            "Uint8ClampedArray",
            "Int8Array",
            "Uint16Array",
            "Int16Array",
            "Uint32Array",
            "Int32Array",
            "Float16Array",
            "Float32Array",
            "Float64Array",
            "BigUint64Array",
            "BigInt64Array",
        ];
        let kind = kinds.into_iter().find(|&k| k == name)?;
        Some((kind, self.js("byteLength", &[js]).to_number() as usize))
    }
    fn WriteTypedArray(&mut self, v: &HostValue, b: &[u8]) -> bool {
        self.TypedArrayInfo(v)
            .is_some_and(|(_, len)| b.len() <= len)
            && self.run("write", &[self.encode(v), Js::bytes(b)]).is_ok()
    }
    fn ReadTypedArray(&mut self, v: &HostValue) -> Option<Vec<u8>> {
        let js = self.encode(v);
        self.TypedArrayInfo(v).map(|_| js.copy_bytes())
    }
}
