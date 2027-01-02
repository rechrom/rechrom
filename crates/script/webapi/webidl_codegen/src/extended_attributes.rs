//! The extended attributes the generator understands (Blink
//! bindings/IDLExtendedAttributes.md and
//! bindings/scripts/web_idl/extended_attribute.py). An attribute missing
//! from this table fails the build: either the generator learns its
//! semantics, or it is listed here as metadata whose behaviour lives
//! outside the dispatch (use counters, origin trials, GC hints).

use crate::model::{ExtAttr, ExtValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Interface,
    Member,
    Argument,
    Type,
    Dictionary,
    DictionaryMember,
    Enum,
    Callback,
    Typedef,
    Includes,
}

/// How the generator uses an attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Changes the generated trait, dispatch or registration entry.
    Applied,
    /// Recorded only: the behaviour belongs to the embedder (use counters,
    /// feature gating, wrapper caching) or to the bootstrap installer.
    Metadata,
}

use Position as P;

/// (name, positions, use)
pub const KNOWN: &[(&str, &[Position], Use)] = &[
    // Applied by the generator.
    ("RaisesException", &[P::Member], Use::Applied),
    ("ImplementedAs", &[P::Member, P::Interface, P::Dictionary, P::DictionaryMember], Use::Applied),
    ("LegacyNullToEmptyString", &[P::Type], Use::Applied),
    ("EnforceRange", &[P::Type], Use::Applied),
    ("Clamp", &[P::Type], Use::Applied),
    ("CEReactions", &[P::Member], Use::Applied),
    ("LegacyLenientThis", &[P::Member], Use::Applied),
    ("Replaceable", &[P::Member], Use::Applied),
    ("PutForwards", &[P::Member], Use::Applied),
    ("Unscopable", &[P::Member], Use::Applied),
    ("LegacyUnforgeable", &[P::Member, P::Interface], Use::Applied),
    ("Exposed", &[P::Interface, P::Member, P::Includes], Use::Applied),
    ("LegacyNoInterfaceObject", &[P::Interface], Use::Applied),
    // [Global] (Web IDL 3.7; Blink V8 global setup in
    // bindings/core/v8/v8_window custom installation and
    // platform/bindings/v8_per_context_data): the interface is the realm
    // global's. Its regular attributes and operations are installed on the
    // global object itself, the global's prototype is the interface
    // prototype object, and [LegacyUnforgeable] members become
    // non-configurable own properties of the global.
    ("Global", &[P::Interface], Use::Applied),
    // Rechrom adaptation (named in the copied .idl file's header): the
    // operation's buffer-view arguments and buffer-view result cross as
    // the views themselves (`R::IDLBufferView`), not as the copied bytes
    // the buffer-source wire carries, because the implementation writes
    // into the caller's view (Blink's Crypto::getRandomValues and
    // TextEncoder::encodeInto fill a DOMArrayBufferView in place, and
    // getRandomValues returns that same view).
    ("ViewReference", &[P::Member], Use::Applied),
    // Metadata: behaviour outside the dispatch.
    ("CachedAccessor", &[P::Member], Use::Metadata),
    ("SupportsTaskAttribution", &[P::Callback], Use::Metadata),
    // A non-object value converts as an empty dictionary instead of throwing
    // (Blink IDLExtendedAttributes.md; HTMLCanvasElement.getContext's
    // CanvasContextCreationAttributesModule).
    ("PermissiveDictionaryConversion", &[P::Dictionary], Use::Applied),
    // Metadata: Blink's bind_gen lets the dictionary's native class be
    // converted back to a V8 object (DOMPointInit); the wire always builds
    // the dictionary's Record.
    ("ConvertibleToObject", &[P::Dictionary], Use::Metadata),
    // Metadata: behaviour outside the dispatch.
    ("Affects", &[P::Member], Use::Metadata),
    ("CallWith", &[P::Member], Use::Metadata),
    ("SetterCallWith", &[P::Member], Use::Metadata),
    ("GetterCallWith", &[P::Member], Use::Metadata),
    ("NewObject", &[P::Member], Use::Metadata),
    ("SameObject", &[P::Member], Use::Metadata),
    ("SaveSameObject", &[P::Member], Use::Metadata),
    ("CachedAttribute", &[P::Member], Use::Metadata),
    ("Measure", &[P::Member, P::Interface], Use::Metadata),
    ("MeasureAs", &[P::Member, P::Interface], Use::Metadata),
    ("HighEntropy", &[P::Member], Use::Metadata),
    ("DeprecateAs", &[P::Member], Use::Metadata),
    ("LogActivity", &[P::Member], Use::Metadata),
    ("LogAllWorlds", &[P::Member], Use::Metadata),
    ("RuntimeCallStatsCounter", &[P::Member], Use::Metadata),
    ("RuntimeEnabled", &[P::Interface, P::Member, P::DictionaryMember, P::Includes], Use::Metadata),
    ("ContextEnabled", &[P::Interface, P::Member], Use::Metadata),
    ("SecureContext", &[P::Interface, P::Member, P::Includes], Use::Metadata),
    ("CrossOriginIsolated", &[P::Interface, P::Member], Use::Metadata),
    ("IsolatedContext", &[P::Interface, P::Member], Use::Metadata),
    ("Reflect", &[P::Member], Use::Metadata),
    ("ReflectEmpty", &[P::Member], Use::Metadata),
    ("ReflectInvalid", &[P::Member], Use::Metadata),
    ("ReflectMissing", &[P::Member], Use::Metadata),
    ("URL", &[P::Member], Use::Metadata),
    ("CheckSecurity", &[P::Member, P::Interface], Use::Metadata),
    ("CrossOrigin", &[P::Member], Use::Metadata),
    ("NotEnumerable", &[P::Member], Use::Metadata),
    ("PerWorldBindings", &[P::Member], Use::Metadata),
    ("NoAllocDirectCall", &[P::Member], Use::Metadata),
    ("HTMLConstructor", &[P::Member], Use::Metadata),
    ("LegacyLenientSetter", &[P::Member], Use::Metadata),
    ("LegacyWindowAlias", &[P::Interface], Use::Metadata),
    ("LegacyFactoryFunction", &[P::Interface], Use::Metadata),
    ("LegacyFactoryFunctionCallWith", &[P::Interface], Use::Metadata),
    ("LegacyFactoryFunctionRaisesException", &[P::Interface], Use::Metadata),
    ("LegacyOverrideBuiltIns", &[P::Interface], Use::Metadata),
    ("LegacyUnenumerableNamedProperties", &[P::Interface], Use::Metadata),
    ("LegacyTreatNonObjectAsNull", &[P::Callback], Use::Metadata),
    ("LegacyWindowAliasMeasure", &[P::Interface], Use::Metadata),
    ("ActiveScriptWrappable", &[P::Interface], Use::Metadata),
    ("Serializable", &[P::Interface], Use::Metadata),
    ("Transferable", &[P::Interface], Use::Metadata),
    ("ImplementedInPrivateScript", &[P::Member], Use::Metadata),
    ("AllowShared", &[P::Type], Use::Metadata),
    ("FlexibleArrayBufferView", &[P::Type], Use::Metadata),
    ("BufferSourceTypeNoSizeLimit", &[P::Type], Use::Metadata),
    ("PassAsSpan", &[P::Type], Use::Metadata),
    // Rechrom adaptation (named in the copied .idl file's header): the
    // union's interface members that another area binds (ElementInternals'
    // ControlValue: File, FormData) are told apart by their runtime brand
    // (`hasInterface`, the host's ImplementsDOMInterface) and cross as the
    // objects themselves, as Blink's union NativeValueTraits check every
    // member's wrapper type info.
    ("RechromObservableArray", &[P::Type], Use::Applied),
    ("CrossAreaUnion", &[P::Type], Use::Applied),
    ("StringContext", &[P::Type], Use::Metadata),
    ("DefaultValue", &[P::Argument], Use::Metadata),
    ("IsCodeLike", &[P::Interface], Use::Metadata),
    ("InjectionMitigated", &[P::Interface, P::Member], Use::Metadata),
    ("TargetOfExposed", &[P::Interface], Use::Metadata),
];

pub fn Lookup(name: &str) -> Option<(&'static [Position], Use)> {
    KNOWN
        .iter()
        .find(|(known, _, _)| *known == name)
        .map(|(_, positions, usage)| (*positions, *usage))
}

/// Fail the build for an unknown attribute, one in the wrong position, or
/// an applied attribute with the wrong value form.
pub fn Check(attribute: &ExtAttr, position: Position, file: &str, owner: &str) {
    let Some((positions, _)) = Lookup(&attribute.name) else {
        panic!(
            "webidl_codegen: {file}: unknown extended attribute [{}] on {owner}; \
             teach crates/script/webapi/webidl_codegen/src/extended_attributes.rs its semantics",
            attribute.name
        );
    };
    if !positions.contains(&position) {
        panic!(
            "webidl_codegen: {file}: extended attribute [{}] is not supported on a {position:?} ({owner})",
            attribute.name
        );
    }
    let ident = matches!(attribute.value, ExtValue::Ident(_));
    let none = matches!(attribute.value, ExtValue::None);
    let well_formed = match attribute.name.as_str() {
        "ImplementedAs" | "PutForwards" => ident,
        // [RaisesException], or [RaisesException=Getter|Setter] on an
        // attribute.
        "RaisesException" => {
            none || matches!(&attribute.value, ExtValue::Ident(v) if v == "Getter" || v == "Setter")
        }
        "LegacyNullToEmptyString" | "EnforceRange" | "Clamp"
        | "LegacyLenientThis" | "Replaceable" | "LegacyUnforgeable"
        | "LegacyNoInterfaceObject" => none,
        "CEReactions" => none,
        "Exposed" | "Global" => ident || matches!(attribute.value, ExtValue::List(_)),
        _ => true,
    };
    if !well_formed {
        panic!(
            "webidl_codegen: {file}: extended attribute [{}] on {owner} has an unsupported value {:?}",
            attribute.name, attribute.value
        );
    }
}
