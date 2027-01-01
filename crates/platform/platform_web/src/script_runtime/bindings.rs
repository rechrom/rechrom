//! The generated WebIDL installers and native calls follow the same contract
//! as QuickJsJavaScriptRuntime. The JS adapter never interprets DOM methods.
use super::*;
use std::any::Any;

impl Host {
    pub fn callback(
        &self,
        name: &str,
        length: u32,
        f: impl Fn(&mut Host, &[Js]) -> Result<Js, Js> + 'static,
    ) -> Js {
        let index = {
            let mut list = self.0.callbacks.borrow_mut();
            let id = list.len();
            list.push(Rc::new(f));
            id
        };
        self.js(
            "callback",
            &[
                Js::num(index as f64),
                Js::string(name),
                Js::num(length as f64),
            ],
        )
    }

    // Generated WebIDL code consumes and removes these three temporary
    // functions. Never index the caller's arguments before checking arity.
    pub fn install(&mut self) {
        self.js("init", &[Js::num(self.0.root.key as f64)]);
        let install = self.callback("__idlInstall", 2, |h, args| {
            if args.len() < 3 {
                return Err(Js::string("missing WebIDL binding arguments"));
            }
            h.0.global
                .borrow_mut()
                .InstallInterfacePrototype(&args[1].text(), args[2].clone().value());
            Ok(Js::default())
        });
        let register = self.callback("__idlRegister", 2, |h, args| {
            if args.len() < 3 {
                return Err(Js::string("missing WebIDL binding arguments"));
            }
            h.0.global
                .borrow_mut()
                .RegisterBindingFunction(&args[1].text(), args[2].clone().function());
            Ok(Js::default())
        });
        let member = self.callback("__idlMember", 3, |h, args| {
            if args.len() < 4 {
                return Err(Js::string("missing WebIDL binding arguments"));
            }
            let interface = args[1].text();
            let index = args[2].to_number() as u32;
            let kind = HostBindingKind::FromIndex(args[3].to_number() as u32)
                .ok_or_else(|| Js::string("invalid member kind"))?;
            let binding =
                h.0.global
                    .borrow()
                    .BindingMember(&interface, index, kind)
                    .ok_or_else(|| Js::string(&format!("unknown member {interface}[{index}]")))?;
            Ok(h.callback("", 0, move |h, args| {
                h.invoke(0, HostOperation::kCall, "", Some(binding), &args[1..])
            }))
        });
        self.js("install", &[install, register, member]);
        let names = self.0.global.borrow().GlobalNames();
        for name in names {
            let num = self.0.global.borrow().GlobalNativeNumberOperation(&name);
            if let Some((op, f)) = num {
                let callback = self.callback(op, 0, move |_, _| Ok(Js::num(f())));
                self.js("define", &[Js::string(&name), callback]);
            } else if self.0.global.borrow().IsGlobalOperation(&name) {
                let method = self.method(0, &name);
                self.js("define", &[Js::string(&name), method]);
            } else {
                let key = Js::string(&name);
                let get = name.clone();
                let read = self.callback("", 0, move |h, _| {
                    h.invoke(0, HostOperation::kGet, &get, None, &[])
                });
                let write = self.callback("", 1, move |h, args| {
                    h.invoke(0, HostOperation::kSet, &name, None, &args[1..])
                });
                self.js("accessor", &[key, read, write]);
            }
        }
    }
    fn method(&self, id: u64, name: &str) -> Js {
        let method = name.to_owned();
        self.callback(name, 0, move |h, args| {
            h.invoke(id, HostOperation::kCall, &method, None, &args[1..])
        })
    }
    pub fn space(&self, key: u32) -> Option<Rc<Namespace>> {
        self.0.spaces.borrow().get(&key)?.upgrade()
    }
    fn tagged(&self, tag: &Rc<dyn Any>) -> Option<Rc<Namespace>> {
        if let Some(owner) = tag.downcast_ref::<HostObjectOwnerIdentity>() {
            return self
                .0
                .spaces
                .borrow()
                .values()
                .filter_map(Weak::upgrade)
                .find(|ns| ns.owner.get() == Some(*owner));
        }
        let ns = tag
            .downcast_ref::<WeakJavaScriptHostObjectNamespace>()
            .or_else(|| {
                tag.downcast_ref::<JavaScriptNativeObjectReference>()
                    .map(|v| v.Namespace())
            })?;
        ns.Upgrade()?.ImplementationOwner::<Namespace>()
    }
    fn active(&self) -> Rc<Namespace> {
        self.space(self.0.active.get())
            .unwrap_or_else(|| self.0.selected.borrow().clone())
    }
    fn owner(&self, ns: &Namespace, id: u64) -> Bindings {
        let g = &self.0.global;
        if id == 0
            || g.try_borrow().is_ok_and(|host| {
                host.OwnsGlobalHostObject(id)
                    || (host.DocumentHostObjectId() == Some(id)
                        && ns.key == self.0.selected.borrow().key)
            })
        {
            g.clone()
        } else {
            ns.host.borrow().clone()
        }
    }
    fn wrapper(&self, id: u64) -> Js {
        if id == 0 {
            return self.js("global", &[]);
        }
        let ns = if self
            .0
            .global
            .try_borrow()
            .is_ok_and(|h| h.OwnsGlobalHostObject(id))
        {
            self.0.root.clone()
        } else {
            self.active()
        };
        let existing = ns.wrappers.borrow().get(&id).cloned();
        let host = self.owner(&ns, id);
        let value = existing.unwrap_or_else(|| {
            let ordinary = host
                .try_borrow()
                .is_ok_and(|h| h.UsesOrdinaryProperties(id));
            let mut args = vec![Js::num(ns.key as f64), Js::string(&id.to_string())];
            let indexed = host.try_borrow().ok().and_then(|h| h.IndexedAndNamedProperties(id));
            if let Some(config) = indexed {
                let key = ns.key;
                for member in [config.getter, config.query, config.enumerator] {
                    args.push(self.callback("", 0, move |h, a| {
                        let _scope = Restore::set(&h.0.active, key);
                        h.invoke(id, HostOperation::kCall, member, None, &a[1..])
                    }));
                }
                args.push(Js::num(config.override_builtins as u8 as f64));
                args.push(Js::num(config.enumerable_names as u8 as f64));
            } else if !ordinary {
                let key = ns.key;
                args.push(self.callback("", 1, move |h, a| {
                    let _scope = Restore::set(&h.0.active, key);
                    let op = if a.len() > 2 {
                        HostOperation::kSet
                    } else {
                        HostOperation::kGet
                    };
                    h.invoke(id, op, &a[1].text(), None, &a[2..])
                }));
            }
            let wrapper = self.js("wrapper", &args);
            ns.wrappers.borrow_mut().insert(id, wrapper.clone());
            wrapper
        });
        let proto = host.try_borrow_mut().ok().map(|mut h| h.PrototypeFor(id));
        if let Some(HostResult {
            value: HostValue::JavaScriptValue(proto),
            ..
        }) = proto
        {
            if let Some(proto) = proto.Implementation::<Js>() {
                self.js("prototype", &[value.clone(), proto.clone()]);
            }
        }
        value
    }
    pub fn encode(&self, v: &HostValue) -> Js {
        match v {
            HostValue::Undefined(_) => Js::default(),
            HostValue::Null(_) => self.js("null", &[]),
            HostValue::Boolean(b) => self.js(if *b { "true" } else { "false" }, &[]),
            HostValue::Number(n) => Js::num(*n),
            HostValue::String(s) => Js::string(s),
            HostValue::String16(s) => Js::units(s),
            HostValue::Bytes(b) => Js::bytes(b),
            HostValue::Object(o) => self.wrapper(o.id),
            HostValue::JavaScriptFunction(f) => {
                f.Implementation::<Js>().cloned().unwrap_or_default()
            }
            HostValue::JavaScriptValue(v) => v.Implementation::<Js>().cloned().unwrap_or_default(),
            HostValue::Method(m) => self.method(m.receiver, &m.name),
            HostValue::Array(values) => self.js(
                "array",
                &values.iter().map(|v| self.encode(v)).collect::<Vec<_>>(),
            ),
            HostValue::Record(entries) => self.js(
                "record",
                &entries
                    .iter()
                    .flat_map(|(k, v)| [Js::string(k), self.encode(v)])
                    .collect::<Vec<_>>(),
            ),
            HostValue::Retained(tag, value) => {
                let namespace = self.tagged(tag);
                let _scope = namespace.map(|n| Restore::set(&self.0.active, n.key));
                self.encode(value)
            }
        }
    }

    pub fn decode(&self, v: &Js, policy: HostArgumentPolicy) -> HostValue {
        let identity = || HostValue::JavaScriptValue(v.clone().value());
        if matches!(policy, HostArgumentPolicy::Identity) {
            return identity();
        }
        if let Some((key, id)) = v.object() {
            let Some(owner) = self.space(key) else {
                return identity();
            };
            let object = HostValue::Object(HostObjectRef { id });
            if id == 0 {
                return object;
            }
            let ns = JavaScriptHostObjectNamespace::new(owner.clone());
            if matches!(policy, HostArgumentPolicy::NativeIdentity) {
                let native = self
                    .owner(&owner, id)
                    .try_borrow()
                    .ok()
                    .and_then(|b| b.NativeObject(id))
                    .unwrap_or_else(|| Rc::new(HostObjectRef { id }));
                return HostValue::Retained(
                    Rc::new(JavaScriptNativeObjectReference::new(
                        ns.Downgrade(),
                        native,
                        v.clone().value(),
                    )),
                    Box::new(object),
                );
            }
            return if self.active().key == key {
                object
            } else {
                ns.Wrap(object)
            };
        }
        if matches!(policy, HostArgumentPolicy::NativeIdentity) {
            return identity();
        }
        match v.kind() {
            0 => HostValue::default(),
            1 => HostValue::Null(JavaScriptNull),
            2 => HostValue::Boolean(v.to_number() != 0.),
            3 => HostValue::Number(v.to_number()),
            4 => {
                let units = v.to_units();
                String::from_utf16(&units)
                    .map(HostValue::String)
                    .unwrap_or_else(|_| HostValue::String16(units.into()))
            }
            5 => HostValue::JavaScriptFunction(v.clone().function()),
            7 if matches!(policy, HostArgumentPolicy::Values) => {
                HostValue::Bytes(v.copy_bytes().into())
            }
            _ => identity(),
        }
    }

    pub fn invoke(
        &mut self,
        receiver: u64,
        operation: HostOperation,
        name: &str,
        binding: Option<HostBindingMember>,
        raw: &[Js],
    ) -> Result<Js, Js> {
        let (ns, id) = raw
            .first()
            .and_then(|v| v.object())
            .filter(|_| binding.is_some())
            .and_then(|(key, id)| self.space(key).map(|ns| (ns, id)))
            .unwrap_or_else(|| (self.active(), receiver));
        let host = self.owner(&ns, id);
        let policy = {
            let host = host
                .try_borrow()
                .map_err(|_| Js::string("reentrant host operation"))?;
            match binding {
                Some(member) => host.BindingArgumentPolicy(id, member),
                None => host.ArgumentPolicy(receiver, name),
            }
        };
        let mut args: Vec<_> = raw
            .iter()
            .enumerate()
            .map(|(i, v)| {
                self.decode(
                    v,
                    if i == 0 && binding.is_some() {
                        HostArgumentPolicy::Values
                    } else {
                        policy
                    },
                )
            })
            .collect();
        let call = HostCall {
            receiver,
            operation,
            member: name,
            symbol: HostSymbol::kNone,
            arguments: &args,
            binding,
        };
        let requested = host
            .borrow()
            .ArgumentNamespace(&call)
            .and_then(|n| n.ImplementationOwner::<Namespace>());
        let localize = requested.is_some() || !Rc::ptr_eq(&host, &self.0.global);
        let origin = requested.unwrap_or(ns);
        let _scope = Restore::set(&self.0.active, origin.key);
        // Host arguments here are individual JS values, never copied
        // arrays. Strip only tags borrowed from the invoked namespace.
        if localize || origin.key != self.0.root.key {
            for arg in &mut args {
                if let HostValue::Retained(tag, inner) = arg {
                    if self
                        .tagged(tag)
                        .is_some_and(|owner| owner.key == origin.key)
                    {
                        *arg = std::mem::take(inner);
                    }
                }
            }
        }
        let call = HostCall {
            receiver,
            operation,
            member: name,
            symbol: HostSymbol::kNone,
            arguments: &args,
            binding,
        };
        let continuation = host.borrow_mut().PrepareInvocation(&call);
        let result = if let Some(run) = continuation {
            run(self)
        } else {
            host.borrow_mut().InvokeWithRuntime(&call, self)
        };
        self.answer(result)
    }
    pub fn answer(&self, r: HostResult) -> Result<Js, Js> {
        if let Some(v) = r.thrown {
            return Err(self.encode(&v));
        }
        if let Some(e) = r.exception {
            return Err(self.error(e.kind, &e.message));
        }
        if !r.handled {
            return Ok(self.js("unhandled", &[]));
        }
        Ok(self.encode(&r.value))
    }
    pub fn error(&self, kind: JavaScriptExceptionKind, message: &str) -> Js {
        self.js("error", &[Js::num(kind as u8 as f64), Js::string(message)])
    }
}
