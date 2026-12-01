//! The Window's native wrapper store as an area sees it, and the generated
//! bindings' host-call wire.
//!
//! The facade owns one store per Window execution context (Blink's
//! DOMDataStore plus the ScriptWrappable trace graph and the
//! ExecutionContext). An area borrows it through [`NativeObjectStore`],
//! generic over the native object type (the areas name
//! `interaction`'s `ScriptNativeObject`; this runtime layer names no
//! engine), and keeps its own per-API state and logic.
//!
//! [`GeneratedCall`] reads one host call of the generated bootstrap
//! (`webidl_codegen`'s `emit_js`): an attribute getter
//! (`__domAttributeGetter`), and through `__domInvoke` a constructor
//! (`__idlConstruct`), a static member (`__idlStatic`), an attribute setter
//! (`__domAttributeSet`) or an operation.

use javascript::javascript_runtime::{HostCall, HostObjectTraceChange, HostOperation, HostValue};
use std::rc::Rc;

/// Wrapper identity, tracing and the ExecutionContext facts of the
/// Window's store.
pub trait NativeObjectStore: 'static {
    /// The native object type the store binds (`dyn ScriptNativeObject`).
    type Native: ?Sized;
    /// A fresh host object id.
    fn Allocate(&self) -> u64;
    /// Bind `object` to the wrapper `id`.
    fn StoreAt(&self, id: u64, object: Rc<Self::Native>);
    /// The wrapper id of `object`, binding a new one if it has none.
    fn EnsureObject(&self, object: Rc<Self::Native>) -> u64;
    /// Publish `object`'s trace edges (and its native children's).
    fn Trace(&self, object: Rc<Self::Native>);
    /// Publish trace-graph changes.
    fn Publish(&self, changes: Vec<HostObjectTraceChange>);
    /// The script value of the wrapper `id` in the Window's namespace.
    fn NativeValue(&self, id: u64) -> HostValue;
    /// The native object bound to the wrapper `id`.
    fn ScriptObject(&self, id: u64) -> Option<Rc<Self::Native>>;
    /// The wrapper id bound to a native object identity, if any.
    fn WrapperId(&self, identity: usize) -> Option<u64>;
    /// ExecutionContext::IsContextDestroyed.
    fn IsContextDestroyed(&self) -> bool;
    /// Whether the store's host object namespace exists yet.
    fn HasNamespace(&self) -> bool;
    /// The DOMException factory (name, message).
    fn Exception(&self, name: &str, message: &str) -> HostValue;
}

/// One host call of the generated bootstrap.
#[derive(Clone, Copy)]
pub enum GeneratedCall<'a> {
    /// `__domAttributeGetter(receiver, interface, member, ...)`.
    Getter {
        receiver: &'a HostValue,
        interface: &'a str,
        member: &'a str,
    },
    /// `__domInvoke(receiver, "__domAttributeSet", interface, member,
    /// value, ...)`.
    Setter {
        receiver: &'a HostValue,
        interface: &'a str,
        member: &'a str,
        value: &'a HostValue,
    },
    /// `__domInvoke(_, "__idlConstruct", interface, arguments...)`.
    Construct {
        interface: &'a str,
        arguments: &'a [HostValue],
    },
    /// `__domInvoke(_, "__idlStatic", interface, member, arguments...)`.
    Static {
        interface: &'a str,
        member: &'a str,
        arguments: &'a [HostValue],
    },
    /// `__domInvoke(receiver, member, arguments...)`.
    Operation {
        receiver: &'a HostValue,
        member: &'a str,
        arguments: &'a [HostValue],
    },
}

impl<'a> GeneratedCall<'a> {
    /// The generated call `call` carries: a global `kCall` of
    /// `__domAttributeGetter` or `__domInvoke` with its receiver first.
    pub fn Read(call: &HostCall<'a>) -> Option<Self> {
        if call.receiver != 0 || call.operation != HostOperation::kCall {
            return None;
        }
        Self::FromWire(call.member, call.arguments)
    }

    /// The generated call of host member `member` with `arguments`.
    pub fn FromWire(member: &'a str, arguments: &'a [HostValue]) -> Option<Self> {
        match (member, arguments) {
            (
                "__domAttributeGetter",
                [receiver, HostValue::String(interface), HostValue::String(member), ..],
            ) => Some(Self::Getter {
                receiver,
                interface,
                member,
            }),
            ("__domInvoke", [_, HostValue::String(kind), HostValue::String(interface), rest @ ..])
                if kind == "__idlConstruct" =>
            {
                Some(Self::Construct {
                    interface,
                    arguments: rest,
                })
            }
            (
                "__domInvoke",
                [_, HostValue::String(kind), HostValue::String(interface), HostValue::String(member), rest @ ..],
            ) if kind == "__idlStatic" => Some(Self::Static {
                interface,
                member,
                arguments: rest,
            }),
            (
                "__domInvoke",
                [receiver, HostValue::String(kind), HostValue::String(interface), HostValue::String(member), value, ..],
            ) if kind == "__domAttributeSet" => Some(Self::Setter {
                receiver,
                interface,
                member,
                value,
            }),
            ("__domInvoke", [receiver, HostValue::String(member), rest @ ..]) => {
                Some(Self::Operation {
                    receiver,
                    member,
                    arguments: rest,
                })
            }
            _ => None,
        }
    }
}
