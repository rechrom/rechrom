//! The named property interceptor of the generated bindings (Blink
//! bindings/scripts/bind_gen/interface.py `make_named_property_handler`
//! installs one NamedPropertyHandlerConfiguration on an interface whose IDL
//! declares a named `getter`: its getter / setter / deleter callbacks call
//! the interface's named getter / setter / deleter special operations, the
//! query and enumerator its supported property names; v8_dom_string_map.cc,
//! v8_storage.cc and v8_css_style_declaration.cc are generated that way at
//! 6c1d401f). Every interceptor of a realm calls its holder with the host
//! members below; the holder's interface selects the area that answers.

use javascript::javascript_runtime::{
    HostNamedPropertiesBinding, HostNamedSetterConversion, HostObjectRef, HostValue,
};

use crate::idl::{IDLInterfaceEntry, IDLSpecial};

/// The host members of the callbacks (`NamedPropertyCallback::Member`).
pub const NAMED_GETTER: &str = "__idlNamedGetter";
pub const NAMED_SETTER: &str = "__idlNamedSetter";
pub const NAMED_QUERY: &str = "__idlNamedQuery";
pub const NAMED_DELETER: &str = "__idlNamedDeleter";
pub const NAMED_ENUMERATOR: &str = "__idlNamedEnumerator";

/// One named property handler callback (V8 NamedPropertyGetterCallback,
/// NamedPropertySetterCallback, NamedPropertyQueryCallback,
/// NamedPropertyDeleterCallback, NamedPropertyEnumeratorCallback).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedPropertyCallback {
    Getter,
    Setter,
    Query,
    Deleter,
    Enumerator,
}

impl NamedPropertyCallback {
    pub const ALL: [Self; 5] = [
        Self::Getter,
        Self::Setter,
        Self::Query,
        Self::Deleter,
        Self::Enumerator,
    ];

    /// The host member the runtime's interceptor calls on the holder.
    pub fn Member(self) -> &'static str {
        match self {
            Self::Getter => NAMED_GETTER,
            Self::Setter => NAMED_SETTER,
            Self::Query => NAMED_QUERY,
            Self::Deleter => NAMED_DELETER,
            Self::Enumerator => NAMED_ENUMERATOR,
        }
    }

    /// The callback a host member names, if it is one.
    pub fn FromMember(member: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|callback| callback.Member() == member)
    }
}

/// Whether `entry` declares the special operation `special`.
fn Declares(entry: &IDLInterfaceEntry, special: IDLSpecial) -> bool {
    entry.members.iter().any(|member| member.special == Some(special))
}

/// The named property handler of a wrapper of interface `entry` (whose IDL
/// declares a named getter): the getter and query always, the setter and
/// deleter when the interface declares the named setter / deleter special
/// operation, the enumerator when `enumerate` (the implementation lists its
/// supported property names). `holder` is the wrapper the callbacks
/// receive, `prototype` its interface prototype object, `setter_conversion`
/// the setter value's IDL conversion.
pub fn NamedPropertiesBinding(
    entry: &IDLInterfaceEntry,
    holder: HostValue,
    prototype: HostValue,
    setter_conversion: HostNamedSetterConversion,
    enumerate: bool,
) -> HostNamedPropertiesBinding {
    debug_assert!(
        Declares(entry, IDLSpecial::NamedGetter),
        "{} declares no named getter",
        entry.name
    );
    let callback = |present: bool, callback: NamedPropertyCallback| {
        if present {
            callback.Member().to_owned()
        } else {
            String::new()
        }
    };
    HostNamedPropertiesBinding {
        wrapper: true,
        holder,
        prototype,
        getter: NamedPropertyCallback::Getter.Member().into(),
        setter: callback(Declares(entry, IDLSpecial::NamedSetter), NamedPropertyCallback::Setter),
        query: NamedPropertyCallback::Query.Member().into(),
        setter_conversion,
        deleter: callback(Declares(entry, IDLSpecial::NamedDeleter), NamedPropertyCallback::Deleter),
        enumerator: callback(enumerate, NamedPropertyCallback::Enumerator),
        named_properties_object: None,
    }
}

/// The Window's named properties object (Web IDL 3.7.4; Blink's
/// WindowProperties, window_properties.idl:9-13, whose prototype object
/// carries the named handler, bind_gen/interface.py:5991-5994): its getter
/// is WindowProperties::AnonymousNamedGetter on the realm global
/// (window_properties.cc:22-112). window_properties.idl's getter is
/// [NotEnumerable] with no setter, deleter or query (interface.py:3743-3745),
/// so only the getter is installed. `prototype` is the new object's
/// [[Prototype]] (EventTarget.prototype).
pub fn WindowPropertiesBinding(prototype: HostValue) -> HostNamedPropertiesBinding {
    HostNamedPropertiesBinding {
        wrapper: false,
        holder: HostValue::Object(HostObjectRef { id: 0 }),
        prototype,
        getter: NamedPropertyCallback::Getter.Member().into(),
        setter: String::new(),
        query: String::new(),
        setter_conversion: HostNamedSetterConversion::Any,
        deleter: String::new(),
        enumerator: String::new(),
        named_properties_object: Some("WindowProperties".into()),
    }
}
