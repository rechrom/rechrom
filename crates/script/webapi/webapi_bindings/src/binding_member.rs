//! The generated binding members' typed host calls.
//!
//! The generated bootstrap installs one native function per member
//! (`__idlMember(interface, member, kind)`, idl_runtime.js `idlMember`):
//! Blink's generated per-member V8 callbacks, each installed with its own
//! function template by IDLMemberInstaller
//! (third_party/blink/renderer/platform/bindings/idl_member_installer.cc:
//! 120-205 at 6c1d401f) and naming its WrapperTypeInfo and C++ method
//! statically. The realm's host resolves the member once, at installation
//! ([`BindingMemberOf`]); every call of the function is one host call
//! whose `HostCall::binding` names that member (the interface's
//! registration entry, the member's index in it, the callback kind) and
//! whose first argument is the receiver. [`BindingMemberRef`] reads it back.

use std::any::Any;

use javascript::javascript_runtime::{
    HostBindingKind, HostBindingMember, HostCall, HostExceptionContext, HostExceptionContextType,
};

use crate::idl::{IDLInterfaceEntry, IDLMemberEntry, IDLMemberKind};

/// The typed member of interface `interface` at `member` with callback
/// `kind`, or `None` when the registration has no such member (the
/// generated bootstrap and its registration disagree).
pub fn BindingMemberOf(
    interface: &'static IDLInterfaceEntry,
    member: u32,
    kind: HostBindingKind,
) -> Option<HostBindingMember> {
    let entry = interface.members.get(member as usize);
    let valid = match kind {
        // The interface's own declarations: no member entry.
        HostBindingKind::Stringifier => interface.stringifier,
        HostBindingKind::Iterate => interface.iterable.is_some(),
        HostBindingKind::LegacyFactoryFunction => interface.legacy_factory_function.is_some(),
        HostBindingKind::Constructor => {
            matches!(entry.map(|entry| entry.metadata.kind), Some(IDLMemberKind::Constructor { .. }))
        }
        HostBindingKind::Operation | HostBindingKind::Static => {
            matches!(entry.map(|entry| entry.metadata.kind), Some(IDLMemberKind::Operation { .. } | IDLMemberKind::Attribute { .. }))
        }
        HostBindingKind::Setter
        | HostBindingKind::EventHandlerGetter
        | HostBindingKind::EventHandlerSetter => {
            matches!(entry.map(|entry| entry.metadata.kind), Some(IDLMemberKind::Attribute { .. }))
        }
    };
    valid.then(|| HostBindingMember {
        interface: interface as &'static dyn Any,
        member,
        kind,
        context: ExceptionContextOf(interface, entry, kind),
    })
}

/// The ExceptionContext Blink's generated callback of the member gives its
/// ExceptionState (bind_gen's `exception_context` per callback kind:
/// kConstructorOperationInvoke for a constructor and a legacy factory
/// function, kOperationInvoke for an operation and the stringifier,
/// kAttributeGet / kAttributeSet for attribute accessors). The iterable's
/// step has none.
fn ExceptionContextOf(
    interface: &'static IDLInterfaceEntry,
    entry: Option<&'static IDLMemberEntry>,
    kind: HostBindingKind,
) -> Option<HostExceptionContext> {
    let attribute = matches!(entry.map(|entry| entry.metadata.kind), Some(IDLMemberKind::Attribute { .. }));
    let (kind, class_name, property_name) = match kind {
        HostBindingKind::Constructor => {
            (HostExceptionContextType::kConstructorOperationInvoke, interface.name, "constructor")
        }
        HostBindingKind::LegacyFactoryFunction => (
            HostExceptionContextType::kConstructorOperationInvoke,
            interface.legacy_factory_function.unwrap_or(interface.name),
            "constructor",
        ),
        HostBindingKind::Stringifier => (HostExceptionContextType::kOperationInvoke, interface.name, "toString"),
        HostBindingKind::Iterate => return None,
        HostBindingKind::Setter | HostBindingKind::EventHandlerSetter => {
            (HostExceptionContextType::kAttributeSet, interface.name, entry?.name)
        }
        HostBindingKind::EventHandlerGetter => (HostExceptionContextType::kAttributeGet, interface.name, entry?.name),
        HostBindingKind::Operation | HostBindingKind::Static if attribute => {
            (HostExceptionContextType::kAttributeGet, interface.name, entry?.name)
        }
        HostBindingKind::Operation | HostBindingKind::Static => {
            (HostExceptionContextType::kOperationInvoke, interface.name, entry?.name)
        }
    };
    Some(HostExceptionContext {
        kind,
        class_name,
        property_name,
    })
}

/// The ExceptionContext of interface `interface`'s generated attribute
/// getter `member` (the native getter `__domCreateGetter` creates):
/// kAttributeGet, naming the registration's own strings.
pub fn AttributeGetterContext(
    interface: &'static IDLInterfaceEntry,
    member: &str,
) -> Option<HostExceptionContext> {
    let entry = interface.Member(member)?;
    Some(HostExceptionContext {
        kind: HostExceptionContextType::kAttributeGet,
        class_name: interface.name,
        property_name: entry.name,
    })
}

/// The generated member a typed host call names.
#[derive(Clone, Copy, Debug)]
pub struct BindingMemberRef {
    /// The registration entry of the member's interface.
    pub interface: &'static IDLInterfaceEntry,
    /// The member's registration entry (none for a bare stringifier, the
    /// iterable and the legacy factory function).
    pub member: Option<&'static IDLMemberEntry>,
    pub kind: HostBindingKind,
}

impl BindingMemberRef {
    /// The member `binding` names, when this runtime created it.
    pub fn From(binding: HostBindingMember) -> Option<Self> {
        let interface: &'static IDLInterfaceEntry = binding.interface.downcast_ref()?;
        let member = interface.members.get(binding.member as usize);
        Some(Self {
            interface,
            member: match binding.kind {
                HostBindingKind::Stringifier
                | HostBindingKind::Iterate
                | HostBindingKind::LegacyFactoryFunction => None,
                _ => Some(member?),
            },
            kind: binding.kind,
        })
    }

    /// The member a typed host call names (`HostCall::binding`).
    pub fn Of(call: &HostCall<'_>) -> Option<Self> {
        Self::From(call.binding?)
    }

    /// The member's key in its interface's generated `Dispatch<Name>`:
    /// the declared name (`static <name>` for a static operation sharing a
    /// regular one's identifier), `toString` for the stringifier,
    /// `__idlIterate` for the iterable's step, `constructor` for the
    /// constructor and the function's name for a legacy factory function.
    pub fn DispatchName(&self) -> &'static str {
        match self.kind {
            HostBindingKind::Stringifier => "toString",
            HostBindingKind::Iterate => "__idlIterate",
            HostBindingKind::LegacyFactoryFunction => {
                self.interface.legacy_factory_function.unwrap_or("constructor")
            }
            _ => self.member.map_or("", IDLMemberEntry::DispatchName),
        }
    }

    /// The interface a constructor call constructs: the interface, or its
    /// legacy factory function's name (`Image`, which the area's
    /// constructor dispatch names).
    pub fn ConstructedInterface(&self) -> &'static str {
        match self.kind {
            HostBindingKind::LegacyFactoryFunction => {
                self.interface.legacy_factory_function.unwrap_or(self.interface.name)
            }
            _ => self.interface.name,
        }
    }

    /// The event type of an EventHandler attribute accessor: the
    /// attribute's name minus `on` (bind_gen attribute.py, event handler
    /// attributes: EventTarget::GetAttributeEventListener /
    /// SetAttributeEventListener).
    pub fn EventType(&self) -> Option<&'static str> {
        match self.kind {
            HostBindingKind::EventHandlerGetter | HostBindingKind::EventHandlerSetter => {
                self.member.and_then(|member| member.name.strip_prefix("on"))
            }
            _ => None,
        }
    }

    /// The host member the call stands for in the host's member-keyed
    /// dispatch: the dispatch name of an operation, a static member or the
    /// stringifier / iterable step, and for the other kinds the host entry
    /// of their algorithm: `__domAttributeSet` (an attribute setter),
    /// `__idlConstruct` (a constructor), `__eventTargetHandlerGet` /
    /// `__eventTargetHandlerSet` (an EventHandler attribute).
    pub fn HostMember(&self) -> &'static str {
        match self.kind {
            HostBindingKind::Setter => "__domAttributeSet",
            HostBindingKind::Static => "__idlStatic",
            HostBindingKind::Constructor | HostBindingKind::LegacyFactoryFunction => {
                "__idlConstruct"
            }
            HostBindingKind::EventHandlerGetter => "__eventTargetHandlerGet",
            HostBindingKind::EventHandlerSetter => "__eventTargetHandlerSet",
            HostBindingKind::Operation | HostBindingKind::Stringifier | HostBindingKind::Iterate => {
                self.DispatchName()
            }
        }
    }

    /// Whether the call runs inside a CEReactionsScope: the member's
    /// [CEReactions] (custom_element_reaction_stack.cc).
    pub fn CEReactions(&self) -> bool {
        self.member.is_some_and(|member| member.metadata.ce_reactions)
    }
}
