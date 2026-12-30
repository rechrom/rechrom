//! Rust emission (Blink bindings/scripts/bind_gen/interface.py,
//! dictionary.py, enumeration.py): per bound interface an `<Name>Impl`
//! trait and a `Dispatch<Name>` function, per interface a `<Name>_INTERFACE`
//! registration entry; per dictionary a struct with its reader and writer;
//! per enumeration a Rust enum. The JavaScript half (interface objects and
//! member installation) is `emit_js`.
//!
//! The host protocol between the generated JavaScript and the generated
//! dispatch ("wire"): every argument of an operation crosses as one host
//! value after the wrapper ran its ECMAScript conversion, except
//!
//! - a dictionary argument, which crosses as one value per dictionary member
//!   (Web IDL member order: inherited dictionaries first, each dictionary's
//!   own members sorted by name), `undefined` for a member not present;
//! - a union argument with a dictionary member, which crosses as
//!   `[is_dictionary, value, member values...]`;
//! - a variadic argument, which crosses as the remaining values;
//! - an overloaded operation, whose wrapper runs the overload resolution
//!   and passes the selected overload's index first.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::model::{
    Argument, Attribute, Dictionary, DictionaryMember, Enum, ExtAttr, ExtValue, Find, Has,
    IdentValue, IdlType, Interface, Kind, Literal, Member, Model, Operation, Special,
};

/// Members with identical conversion and exception rules use one typed
/// callback body. Only the call to the implementation varies. Keep that
/// call direct: a closure per accessor would need its own Wasm vtable.
#[derive(Default)]
struct Accessors(Vec<(usize, String)>);

impl Accessors {
    fn Pattern(&self) -> String {
        self.0.iter().map(|(index, _)| index.to_string()).collect::<Vec<_>>().join(" | ")
    }

    fn Call(&self, argument: &str) -> String {
        if let [(_, method)] = self.0.as_slice() {
            return format!("imp.{method}({argument})");
        }
        let mut call = String::from("match index {\n");
        for (index, method) in &self.0 {
            let _ = writeln!(call, "                {index} => imp.{method}({argument}),");
        }
        call.push_str("                _ => unreachable!(),\n            }");
        call
    }
}

/// Which members of an interface an area binds. Blink installs every IDL
/// member whose runtime feature is enabled; an area that moves onto
/// generated bindings one member at a time names the members it serves (the
/// analogue of Blink's runtime-enabled feature table).
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    pub interface: &'static str,
    /// Members the area implements: `<Name>Impl` methods and `Dispatch<Name>`
    /// arms, installed by the generated bootstrap. `"constructor"` binds the
    /// constructor operation, `"toString"` the stringifier, `"iterable"` the
    /// iterable declaration (entries / keys / values / forEach /
    /// @@iterator over `<Name>Impl::iterationItem`).
    pub native: &'static [&'static str],
    /// Members installed by the generated bootstrap whose host call is still
    /// answered by the facade's own dispatch (no trait method).
    pub host: &'static [&'static str],
}

pub struct Options {
    /// Path of the runtime module (`webapi_bindings::idl`).
    pub runtime: String,
    /// The bound interfaces. `None` binds every member of every interface
    /// natively (the generator's own tests).
    pub bindings: Option<Vec<Binding>>,
    /// [Reflect] (Blink bind_gen attribute.py: a reflected getter and setter
    /// call Element's FastGetAttribute / setAttribute family directly, not
    /// an implementation method). With `reflect`, a natively bound
    /// reflected attribute of type DOMString / USVString (with [URL],
    /// Element::GetURLAttribute), boolean, long or unsigned long gets
    /// default trait methods over the runtime's `R::Reflection`, which
    /// becomes the trait's supertrait and which the area implements once for
    /// its element receiver. A reflected attribute with an enumerated
    /// keyword set ([ReflectEmpty] / [ReflectInvalid] / [ReflectMissing])
    /// stays a required trait method.
    pub reflect: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            runtime: "::webapi_bindings::idl".into(),
            bindings: None,
            reflect: false,
        }
    }
}

/// A member of an interface's registration entry (`Emitter::MemberIndex`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum MemberTarget<'a> {
    Attribute(&'a str),
    /// An operation group by identifier and static-ness.
    Operation(&'a str, bool),
    Constructor,
}

/// How an interface member is bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    Native,
    Host,
}

/// A resolved IDL type: what the Rust side holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Res {
    Undefined,
    Bool,
    Int(&'static str, &'static str),
    Float { double: bool, unrestricted: bool },
    Str(&'static str),
    Value,
    Object,
    Function,
    Enum(String),
    Dict(String),
    Nullable(Box<Res>),
    Seq(Box<Res>),
    Record(Box<Res>),
    /// ArrayBuffer, ArrayBufferView, BufferSource or a typed array: the
    /// bytes the bootstrap copied (`R::IDLBufferSource`; Blink's
    /// DOMArrayBuffer / DOMArrayBufferView / typed-array NativeValueTraits).
    Buffer,
    /// A buffer view of a [ViewReference] operation: the view itself
    /// (`R::IDLBufferView`), which the implementation reads and writes in
    /// place through the runtime.
    View,
    /// A [PassAsSpan] union of a typed array and a sequence of its element
    /// type (WebGL's Float32List): the elements, by Rust element type
    /// (Blink passes `base::span<const T>` for either branch).
    Span(&'static str),
}

/// The Rust element type of a typed array, for [PassAsSpan] unions.
pub(crate) fn SpanElement(typed_array: &str) -> Option<&'static str> {
    Some(match typed_array {
        "Int8Array" => "i8",
        "Uint8Array" | "Uint8ClampedArray" => "u8",
        "Int16Array" => "i16",
        "Uint16Array" => "u16",
        "Int32Array" => "i32",
        "Uint32Array" => "u32",
        "Float32Array" => "f32",
        "Float64Array" => "f64",
        _ => return None,
    })
}

const ALLOW: &str =
    "#[allow(non_snake_case, non_camel_case_types, non_upper_case_globals, unused_variables, unused_mut, dead_code, clippy::all)]";

fn RustInteger(name: &str) -> &'static str {
    match name {
        "byte" => "i8",
        "octet" => "u8",
        "short" => "i16",
        "unsigned short" => "u16",
        "long" => "i32",
        "unsigned long" => "u32",
        "long long" => "i64",
        "unsigned long long" => "u64",
        _ => panic!("webidl_codegen: unknown integer type {name}"),
    }
}

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "else", "enum", "extern", "false", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static",
    "struct", "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await",
    "dyn", "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof",
    "unsized", "virtual", "yield", "try",
];

/// A Rust identifier for an IDL name.
pub fn RustIdent(name: &str) -> String {
    let name = name.replace('-', "_");
    if matches!(name.as_str(), "self" | "Self" | "super" | "crate") {
        format!("{name}_")
    } else if KEYWORDS.contains(&name.as_str()) {
        format!("r#{name}")
    } else {
        name
    }
}

fn SetterName(name: &str) -> String {
    let mut chars = name.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or_default();
    format!("set{first}{}", chars.as_str()).replace('-', "_")
}

pub(crate) fn Escape(text: &str) -> String {
    text.escape_default().to_string()
}

/// Rust enum variant names for an IDL enumeration's values.
pub fn VariantName(value: &str) -> String {
    if value.is_empty() {
        return "Empty".into();
    }
    let mut name = String::new();
    for part in value.split(|c: char| !c.is_ascii_alphanumeric()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            name.push(first.to_ascii_uppercase());
            name.push_str(chars.as_str());
        }
    }
    if name.is_empty() {
        name = format!("Value{}", value.len());
    }
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, 'V');
    }
    name
}

/// How one IDL argument crosses the host boundary (see the module comment).
#[derive(Clone, Debug)]
pub(crate) enum Wire {
    Plain,
    /// A dictionary argument: its flattened members.
    Dictionary(String, Vec<String>),
    /// A union with this dictionary member.
    UnionDictionary(String, Vec<String>),
    Variadic,
    /// A sequence argument (the last one): the wrapper iterates and
    /// converts it (Web IDL 3.2.27) and its elements cross as the remaining
    /// values, as a variadic argument's do.
    Sequence,
    /// A record, a sequence of sequences or records, or a union with a
    /// sequence or record member (the last argument; Headers' HeadersInit):
    /// the wrapper runs the Web IDL conversion (3.2.27 sequences, 3.2.28
    /// records, 3.2.24 union steps 12-13) and its result crosses as the
    /// remaining values in a tagged form (`R::WireStructured`): `0, value`
    /// for a converted leaf, `1, count, items...` for a sequence, `2, count,
    /// key, value...` for a record. Nothing crosses for a missing optional
    /// argument.
    Structured,
}

impl Wire {
    pub(crate) fn Width(&self) -> usize {
        match self {
            Self::Plain | Self::Variadic => 1,
            // Any number of values, including none: no required width.
            Self::Sequence | Self::Structured => 0,
            Self::Dictionary(_, members) => members.len(),
            Self::UnionDictionary(_, members) => members.len() + 2,
        }
    }
}

pub(crate) struct Emitter<'a> {
    pub(crate) model: &'a Model,
    pub(crate) bindings: Option<&'a [Binding]>,
    pub(crate) reflect: bool,
    pub(crate) out: String,
}

pub fn Emit(model: &Model, options: &Options) -> String {
    let mut code = Declarations(model, options);
    Registry(&mut code, model, "");
    code
}

/// Generate shared types and native dispatch once, independent of which
/// installation group owns an interface.
pub(crate) fn Declarations(model: &Model, options: &Options) -> String {
    let mut emitter = Emitter {
        model,
        bindings: options.bindings.as_deref(),
        reflect: options.reflect,
        out: String::new(),
    };
    emitter.CheckBindings();
    let _ = writeln!(
        emitter.out,
        "// Generated by crates/script/webapi/webidl_codegen. Do not edit.\n#[allow(unused_imports)]\nuse {} as R;\n",
        options.runtime
    );
    for e in &model.enums {
        emitter.Enum(e);
    }
    for d in &model.dictionaries {
        emitter.Dictionary(d);
    }
    for i in &model.interfaces {
        emitter.Interface(i);
    }
    emitter.out
}

pub(crate) fn Registry(code: &mut String, model: &Model, prefix: &str) {
    let _ = writeln!(
        code,
        "pub static {prefix}INTERFACES: &[&R::IDLInterfaceEntry] = &[{}];",
        model
            .interfaces
            .iter()
            .map(|i| format!("&{}_INTERFACE", i.name))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

impl Emitter<'_> {
    /// Fail the build for a binding naming an unknown interface or member.
    pub(crate) fn CheckBindings(&self) {
        let Some(bindings) = self.bindings else {
            return;
        };
        for binding in bindings {
            let Some(interface) = self.model.interfaces.iter().find(|i| i.name == binding.interface)
            else {
                panic!("webidl_codegen: binding names unknown interface {}", binding.interface);
            };
            for member in binding.native.iter().chain(binding.host) {
                let known = match *member {
                    "constructor" => interface.members.iter().any(|m| matches!(m, Member::Constructor(_))),
                    "iterable" => interface.members.iter().any(|m| matches!(m, Member::Iterable { .. })),
                    name if interface.factory.as_ref().is_some_and(|f| f.name == name) => true,
                    "toString" => interface.members.iter().any(|m| match m {
                        Member::Stringifier { .. } => true,
                        Member::Attribute(a) => a.stringifier,
                        Member::Operation(o) => o.stringifier || o.name == "toString",
                        _ => false,
                    }),
                    name => interface.members.iter().any(|m| match m {
                        Member::Attribute(a) => a.name == name,
                        Member::Operation(o) => o.name == name,
                        _ => false,
                    }),
                };
                if !known {
                    panic!(
                        "webidl_codegen: binding of {} names {member}, which its IDL does not declare",
                        binding.interface
                    );
                }
            }
        }
    }

    /// The interface's binding (`None`: not bound; the bootstrap keeps its
    /// hand-written part).
    pub(crate) fn BindingOf(&self, interface: &str) -> Option<Option<&Binding>> {
        match self.bindings {
            None => Some(None),
            Some(bindings) => bindings.iter().find(|b| b.interface == interface).map(Some),
        }
    }

    pub(crate) fn MemberBound(&self, interface: &str, member: &str) -> Option<Bound> {
        match self.BindingOf(interface)? {
            None => Some(Bound::Native),
            Some(binding) => {
                if binding.native.contains(&member) {
                    Some(Bound::Native)
                } else if binding.host.contains(&member) {
                    Some(Bound::Host)
                } else {
                    None
                }
            }
        }
    }

    /// An `EventHandler` attribute (Blink's event handler IDL attribute:
    /// EventHandler, OnErrorEventHandler, OnBeforeUnloadEventHandler).
    /// Blink binds it to the receiver's attribute event listener
    /// (EventTarget::GetAttributeEventListener / SetAttributeEventListener
    /// with the attribute name minus `on`), not to an implementation
    /// method, so it never gets an `<Name>Impl` method.
    pub(crate) fn IsEventHandler(attribute: &Attribute) -> bool {
        let mut ty = &attribute.ty.ty;
        while let IdlType::Annotated(inner, _) | IdlType::Nullable(inner) = ty {
            ty = inner;
        }
        matches!(ty, IdlType::Named(name) if matches!(name.as_str(),
            "EventHandler" | "OnErrorEventHandler" | "OnBeforeUnloadEventHandler"))
            && attribute.name.starts_with("on")
    }

    /// Whether a bound interface installs an EventHandler attribute: every
    /// one Blink installs (all but those behind a [RuntimeEnabled] feature,
    /// which a binding enables by naming the attribute).
    pub(crate) fn EventHandlerBound(&self, interface: &str, attribute: &Attribute) -> bool {
        if attribute.is_static {
            return false;
        }
        match self.BindingOf(interface) {
            None => false,
            Some(None) => true,
            Some(Some(binding)) => {
                !Has(&attribute.ext, "RuntimeEnabled")
                    || binding.native.iter().chain(binding.host).any(|m| *m == attribute.name)
            }
        }
    }

    pub(crate) fn Resolve(&self, ty: &IdlType, ext: &mut Vec<ExtAttr>) -> Res {
        match ty {
            IdlType::Undefined => Res::Undefined,
            IdlType::Any | IdlType::Object | IdlType::Symbol | IdlType::Buffer("Error") => {
                Res::Value
            }
            IdlType::Buffer(_) if Has(ext, "ViewReference") => Res::View,
            IdlType::Buffer(_) => Res::Buffer,
            IdlType::Union(_) if Has(ext, "PassAsSpan") => self.SpanOf(ty),
            IdlType::Promise(_) | IdlType::Union(_) => Res::Value,
            IdlType::Annotated(inner, attributes) => {
                ext.extend(attributes.iter().cloned());
                self.Resolve(inner, ext)
            }
            IdlType::Boolean => Res::Bool,
            IdlType::Integer(name) => Res::Int(RustInteger(name), name),
            IdlType::Float {
                double,
                unrestricted,
            } => Res::Float {
                double: *double,
                unrestricted: *unrestricted,
            },
            IdlType::DOMString => Res::Str("DOMString"),
            IdlType::USVString => Res::Str("USVString"),
            IdlType::ByteString => Res::Str("ByteString"),
            IdlType::Sequence(inner) | IdlType::FrozenArray(inner) => {
                Res::Seq(Box::new(self.Resolve(inner, &mut Vec::new())))
            }
            IdlType::Record(_, inner) => {
                Res::Record(Box::new(self.Resolve(inner, &mut Vec::new())))
            }
            IdlType::Nullable(inner) => match self.Resolve(inner, ext) {
                // `any` / unions already carry null.
                Res::Value => Res::Value,
                inner => Res::Nullable(Box::new(inner)),
            },
            IdlType::Named(name) => match self.model.Lookup(name) {
                Kind::Interface(_) | Kind::External => Res::Object,
                Kind::Dictionary(_) => Res::Dict(name.clone()),
                Kind::Enum(_) => Res::Enum(name.clone()),
                Kind::Callback => Res::Function,
                Kind::Typedef(typedef) => {
                    ext.extend(typedef.ext.iter().cloned());
                    self.Resolve(&typedef.ty, ext)
                }
            },
        }
    }

    /// The type behind typedefs and annotations.
    pub(crate) fn Unalias<'t>(&'t self, ty: &'t IdlType) -> &'t IdlType {
        match ty {
            IdlType::Annotated(inner, _) => self.Unalias(inner),
            IdlType::Named(name) => match self.model.Lookup(name) {
                Kind::Typedef(typedef) => self.Unalias(&typedef.ty),
                _ => ty,
            },
            _ => ty,
        }
    }

    /// The members of a union type, flattened through nested unions,
    /// typedefs and nullables; `true` when the union is nullable.
    pub(crate) fn UnionMembers<'t>(&'t self, ty: &'t IdlType, out: &mut Vec<&'t IdlType>) -> bool {
        let mut nullable = false;
        match self.Unalias(ty) {
            IdlType::Union(members) => {
                for member in members {
                    nullable |= self.UnionMembers(member, out);
                }
            }
            IdlType::Nullable(inner) => {
                self.UnionMembers(inner, out);
                nullable = true;
            }
            other => out.push(other),
        }
        nullable
    }

    /// A [PassAsSpan] union (Blink bind_gen passes `base::span<const T>`
    /// for both its typed-array and its sequence branch): the typed-array
    /// member's elements, or the bytes of a BufferSource member.
    pub(crate) fn SpanOf(&self, ty: &IdlType) -> Res {
        let mut members = Vec::new();
        self.UnionMembers(ty, &mut members);
        for member in members {
            if let IdlType::Buffer(name) = member {
                return SpanElement(name).map_or(Res::Buffer, Res::Span);
            }
        }
        Res::Value
    }

    /// The single dictionary member of a union type, if any.
    pub(crate) fn UnionDictionary(&self, ty: &IdlType) -> Option<String> {
        if !matches!(self.Unalias(ty), IdlType::Union(_))
            && !matches!(self.Unalias(ty), IdlType::Nullable(inner) if matches!(self.Unalias(inner), IdlType::Union(_)))
        {
            return None;
        }
        let mut members = Vec::new();
        self.UnionMembers(ty, &mut members);
        members.into_iter().find_map(|member| match member {
            IdlType::Named(name) if matches!(self.model.Lookup(name), Kind::Dictionary(_)) => {
                Some(name.clone())
            }
            _ => None,
        })
    }

    /// The wire of argument `index` of `arguments`: a sequence crosses
    /// spread only as the last argument; an earlier one crosses as one
    /// value (which the dispatch rejects until the wire carries it).
    ///
    /// A dynamic-width argument (a sequence, a structured value, or a
    /// dictionary with a structured member) that is not the last one
    /// crosses at the end of the wire when it is the operation's only
    /// dynamic-width argument ([`Self::WireOrder`]; Blob's `optional
    /// sequence<BlobPart> blobParts` before its options dictionary, File's
    /// fileBits before its name): the wrapper still converts the arguments
    /// in order. With another dynamic-width argument it crosses as one
    /// value, as before.
    pub(crate) fn WireAt(&self, arguments: &[Argument], index: usize) -> Wire {
        let wire = self.WireOf(&arguments[index]);
        if index + 1 == arguments.len() || !self.IsDynamic(&wire) {
            return wire;
        }
        let other = (0..arguments.len())
            .filter(|&i| i != index)
            .any(|i| self.IsDynamic(&self.WireOf(&arguments[i])));
        match wire {
            Wire::Sequence | Wire::Structured if other => Wire::Plain,
            Wire::Dictionary(name, _) if other => panic!(
                "webidl_codegen: dictionary {name} has a structured member and is not the only dynamic-width argument"
            ),
            wire => wire,
        }
    }

    /// Whether `wire` takes a variable number of values: the remaining
    /// ones of the wire.
    pub(crate) fn IsDynamic(&self, wire: &Wire) -> bool {
        match wire {
            Wire::Sequence | Wire::Structured | Wire::Variadic => true,
            Wire::Dictionary(name, _) => self.DictionaryTail(name).is_some(),
            _ => false,
        }
    }

    /// The order in which the arguments cross: the fixed-width ones in
    /// argument order, then the dynamic-width one (at most one; see
    /// [`Self::WireAt`]).
    pub(crate) fn WireOrder(&self, arguments: &[Argument]) -> Vec<usize> {
        let dynamic: Vec<bool> = (0..arguments.len())
            .map(|i| self.IsDynamic(&self.WireAt(arguments, i)))
            .collect();
        (0..arguments.len())
            .filter(|&i| !dynamic[i])
            .chain((0..arguments.len()).filter(|&i| dynamic[i]))
            .collect()
    }

    /// The member of dictionary `name` (or of a dictionary it inherits)
    /// whose type takes the structured wire (RequestInit / ResponseInit's
    /// HeadersInit `headers`): it crosses after the dictionary's slots, in
    /// the tagged form of [`Wire::Structured`], and its slot carries
    /// `true` when it is present. A plain
    /// (nullable) sequence member (MutationObserverInit.attributeFilter)
    /// takes it too: a single value slot cannot carry the converted
    /// elements, which `R::WireStructured` rebuilds as the Array the
    /// sequence conversion reads. The first such member; see
    /// [`Self::DictionaryTails`] for a dictionary with several.
    pub(crate) fn DictionaryTail(&self, name: &str) -> Option<String> {
        self.DictionaryTails(name).into_iter().next()
    }

    /// Every member of dictionary `name` that takes the structured wire
    /// (TouchEventInit's touches / targetTouches / changedTouches): each
    /// present one appends its tagged form after the slots, in slot order,
    /// and `R::DictionaryInput` reads them back in that order (an
    /// absent member, whose slot is undefined, appends nothing).
    pub(crate) fn DictionaryTails(&self, name: &str) -> Vec<String> {
        let Kind::Dictionary(d) = self.model.Lookup(name) else {
            return Vec::new();
        };
        self.DictionaryMembers(d)
            .iter()
            .filter(|m| self.IsStructured(&m.ty.ty) || self.IsSequence(&m.ty.ty))
            .map(|m| m.name.clone())
            .collect()
    }

    /// Whether `ty` (through typedefs and a nullable) is a sequence or
    /// frozen array.
    pub(crate) fn IsSequence(&self, ty: &IdlType) -> bool {
        match self.Unalias(ty) {
            IdlType::Nullable(inner) => self.IsSequence(inner),
            IdlType::Sequence(_) | IdlType::FrozenArray(_) => true,
            _ => false,
        }
    }

    /// Whether `ty` needs the structured wire: a record, a sequence whose
    /// elements are sequences or records, or a union with a sequence or
    /// record member.
    pub(crate) fn IsStructured(&self, ty: &IdlType) -> bool {
        let container = |ty: &IdlType| {
            matches!(
                self.Unalias(ty),
                IdlType::Sequence(_) | IdlType::FrozenArray(_) | IdlType::Record(..)
            )
        };
        match self.Unalias(ty) {
            IdlType::Nullable(inner) => self.IsStructured(inner),
            IdlType::Record(..) => true,
            IdlType::Sequence(inner) | IdlType::FrozenArray(inner) => container(inner),
            IdlType::Union(_) => {
                let mut members = Vec::new();
                self.UnionMembers(ty, &mut members);
                members.into_iter().any(container)
            }
            _ => false,
        }
    }

    pub(crate) fn WireOf(&self, argument: &Argument) -> Wire {
        if argument.variadic {
            return Wire::Variadic;
        }
        if self.IsStructured(&argument.ty.ty) {
            return Wire::Structured;
        }
        let mut ext = argument.ty.ext.clone();
        if matches!(self.Resolve(&argument.ty.ty, &mut ext.clone()), Res::Seq(_)) {
            // An optional sequence takes the structured wire, which tells a
            // missing argument (nothing crosses) from an empty sequence.
            return if argument.optional { Wire::Structured } else { Wire::Sequence };
        }
        if let Res::Dict(name) = self.Resolve(&argument.ty.ty, &mut ext) {
            let names = self.DictionaryMemberNames(&name);
            return Wire::Dictionary(name, names);
        }
        if let Some(name) = self.UnionDictionary(&argument.ty.ty) {
            let names = self.DictionaryMemberNames(&name);
            return Wire::UnionDictionary(name, names);
        }
        Wire::Plain
    }

    pub(crate) fn DictionaryMemberNames(&self, name: &str) -> Vec<String> {
        let Kind::Dictionary(d) = self.model.Lookup(name) else {
            panic!("webidl_codegen: {name} is not a dictionary");
        };
        self.DictionaryMembers(d).iter().map(|m| m.name.clone()).collect()
    }

    pub(crate) fn RustType(res: &Res) -> String {
        match res {
            Res::Undefined => "()".into(),
            Res::Bool => "bool".into(),
            Res::Int(rust, _) => (*rust).into(),
            Res::Float { double: true, .. } => "f64".into(),
            Res::Float { double: false, .. } => "f32".into(),
            Res::Str(_) => "R::DOMString".into(),
            Res::Value => "R::HostValue".into(),
            Res::Object => "R::HostObjectRef".into(),
            Res::Function => "R::JavaScriptFunction".into(),
            Res::Enum(name) | Res::Dict(name) => name.clone(),
            Res::Nullable(inner) => format!("Option<{}>", Self::RustType(inner)),
            Res::Seq(inner) => format!("Vec<{}>", Self::RustType(inner)),
            Res::Record(inner) => format!("R::IDLRecord<{}>", Self::RustType(inner)),
            Res::Buffer => "R::IDLBufferSource".into(),
            Res::View => "R::IDLBufferView".into(),
            Res::Span(element) => format!("Vec<{element}>"),
        }
    }

    pub(crate) fn TypeOf(&self, ty: &IdlType, ext: &[ExtAttr]) -> (Res, Vec<ExtAttr>) {
        let mut ext = ext.to_vec();
        let res = self.Resolve(ty, &mut ext);
        (res, ext)
    }

    /// An expression of type `R::IDLResult<T>` converting `&R::HostValue`
    /// `v{depth}` with `ctx` in scope.
    fn Convert(res: &Res, ext: &[ExtAttr], depth: usize) -> String {
        Self::SpecialConversion(res, ext, depth).unwrap_or_else(|| {
            format!(
                "<{} as R::FromIDLValue>::FromIDLValue(v{depth}, &ctx)",
                Self::RustType(res)
            )
        })
    }

    /// None selects the shared FromIDLValue path for this type.
    fn SpecialConversion(res: &Res, ext: &[ExtAttr], depth: usize) -> Option<String> {
        let v = format!("v{depth}");
        Some(match res {
            Res::Undefined => panic!("webidl_codegen: `undefined` is not an argument type"),
            Res::Int(rust, _) => {
                let mode = if Has(ext, "EnforceRange") {
                    "EnforceRange"
                } else if Has(ext, "Clamp") {
                    "Clamp"
                } else {
                    return None;
                };
                format!("R::ConvertInteger::<{rust}>({v}, R::IntegerConversion::{mode}, &ctx)")
            }
            Res::Float {
                double,
                unrestricted: true,
            } => format!(
                "R::ConvertUnrestricted{}({v}, &ctx)",
                if *double { "Double" } else { "Float" }
            ),
            Res::Str("USVString") => format!("R::ConvertUSVString({v}, &ctx)"),
            Res::Str("ByteString") => format!("R::ConvertByteString({v}, &ctx)"),
            Res::Str(_) if Has(ext, "LegacyNullToEmptyString") => {
                format!("R::ConvertLegacyNullToEmptyString({v}, &ctx)")
            }
            Res::Buffer => format!("R::ConvertBufferSource({v}, &ctx)"),
            Res::Span(element) => format!("R::ConvertSpan::<{element}>({v}, &ctx)"),
            Res::Nullable(inner) => format!(
                "(if R::IsNullish({v}) {{ Ok(None) }} else {{ ({}).map(Some) }})",
                Self::Convert(inner, ext, depth)
            ),
            Res::Seq(inner) => {
                let item = format!("v{}", depth + 1);
                format!(
                    "(match {v} {{ R::HostValue::Array(items) => items.iter().map(|{item}| {}).collect::<R::IDLResult<Vec<_>>>(), _ => Err(ctx.TypeError(\"The provided value cannot be converted to a sequence.\")) }})",
                    Self::Convert(inner, &[], depth + 1)
                )
            }
            _ => return None,
        })
    }

    /// The Rust expression for an IDL default value of `res`.
    fn Default(&self, res: &Res, literal: &Literal, owner: &str) -> String {
        let fail = || -> ! {
            panic!("webidl_codegen: {owner}: default {literal:?} does not fit type {res:?}")
        };
        match (res, literal) {
            (Res::Value, Literal::Null) => "R::HostValue::Null(R::JavaScriptNull)".into(),
            (Res::Value, Literal::Boolean(b)) => format!("R::HostValue::Boolean({b})"),
            (Res::Value, Literal::Integer(n)) => format!("R::HostValue::Number({n} as f64)"),
            (Res::Value, Literal::Float(f)) => format!("R::HostValue::Number({})", FloatExpr(*f)),
            (Res::Value, Literal::String(s)) => {
                format!("R::HostValue::String(\"{}\".into())", Escape(s))
            }
            (Res::Value, Literal::EmptySequence) => "R::HostValue::Array(Vec::new())".into(),
            (Res::Value, Literal::EmptyDictionary) => "R::HostValue::Record(Vec::new())".into(),
            (Res::Nullable(_), Literal::Null) => "None".into(),
            (Res::Nullable(inner), literal) => format!("Some({})", self.Default(inner, literal, owner)),
            (Res::Bool, Literal::Boolean(b)) => b.to_string(),
            (Res::Int(rust, _), Literal::Integer(n)) => format!("{n}{rust}"),
            (Res::Float { double, .. }, Literal::Integer(n)) => {
                format!("{n} as {}", if *double { "f64" } else { "f32" })
            }
            (Res::Float { double, .. }, Literal::Float(f)) => {
                format!("{} as {}", FloatExpr(*f), if *double { "f64" } else { "f32" })
            }
            (Res::Str(_), Literal::String(s)) => {
                format!("R::DOMString::Text(\"{}\".into())", Escape(s))
            }
            (Res::Enum(name), Literal::String(s)) => {
                let Kind::Enum(e) = self.model.Lookup(name) else { fail() };
                if !e.values.contains(s) {
                    fail();
                }
                format!("{name}::{}", VariantName(s))
            }
            (Res::Seq(_), Literal::EmptySequence) => "Vec::new()".into(),
            // A dictionary declared in another area's idl/ directory: its
            // members are unknown here, so the member cannot be bound.
            (Res::Object, Literal::EmptyDictionary) => {
                "return Err(R::IDLException::NotImplemented)".into()
            }
            (Res::Dict(name), Literal::EmptyDictionary) => {
                format!("<{name} as R::FromIDLValue>::FromIDLValue(&undefined, &ctx)?")
            }
            _ => fail(),
        }
    }

    fn Enum(&mut self, e: &Enum) {
        let variants: Vec<String> = e.values.iter().map(|v| VariantName(v)).collect();
        for (i, variant) in variants.iter().enumerate() {
            if variants[..i].contains(variant) {
                panic!("webidl_codegen: enum {} has two values named {variant}", e.name);
            }
        }
        let name = &e.name;
        let out = &mut self.out;
        let _ = writeln!(out, "/// IDL enumeration {name}.\n{ALLOW}\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum {name} {{");
        for variant in &variants {
            let _ = writeln!(out, "    {variant},");
        }
        let _ = writeln!(out, "}}\n{ALLOW}\nimpl {name} {{\n    pub const VALUES: &'static [&'static str] = &[{}];\n    pub fn AsStr(self) -> &'static str {{\n        match self {{",
            e.values.iter().map(|v| format!("\"{}\"", Escape(v))).collect::<Vec<_>>().join(", "));
        for (value, variant) in e.values.iter().zip(&variants) {
            let _ = writeln!(out, "            Self::{variant} => \"{}\",", Escape(value));
        }
        let _ = writeln!(out, "        }}\n    }}\n}}\n{ALLOW}\nimpl R::FromIDLValue for {name} {{\n    fn FromIDLValue(value: &R::HostValue, context: &R::IDLContext) -> R::IDLResult<Self> {{\n        let ctx = R::IDLContext {{ type_name: \"{name}\", ..*context }};\n        Ok(match R::ConvertEnum(value, Self::VALUES, &ctx)? {{");
        for (value, variant) in e.values.iter().zip(&variants) {
            let _ = writeln!(out, "            \"{}\" => Self::{variant},", Escape(value));
        }
        let _ = writeln!(out, "            _ => unreachable!(),\n        }})\n    }}\n}}\n{ALLOW}\nimpl R::IntoIDLValue for {name} {{\n    fn IntoIDLValue(self) -> R::HostValue {{\n        R::HostValue::String(self.AsStr().into())\n    }}\n}}\n");
    }

    /// Web IDL dictionary member order: the inherited dictionaries' members
    /// first, each dictionary's own members sorted by name.
    pub(crate) fn DictionaryMembers<'m>(&'m self, d: &'m Dictionary) -> Vec<&'m DictionaryMember> {
        let mut members = Vec::new();
        if let Some(parent) = &d.inherits {
            let Kind::Dictionary(parent) = self.model.Lookup(parent) else {
                panic!(
                    "webidl_codegen: {}: dictionary {} inherits {parent}, which is not a dictionary in this idl/ directory",
                    d.file, d.name
                );
            };
            members.extend(self.DictionaryMembers(parent));
        }
        let mut own: Vec<&DictionaryMember> = d.members.iter().collect();
        own.sort_by(|a, b| a.name.cmp(&b.name));
        members.extend(own);
        members
    }

    fn Dictionary(&mut self, d: &Dictionary) {
        let members = self.DictionaryMembers(d);
        let name = &d.name;
        let tails = self.DictionaryTails(name);
        // Blink dictionary.py reads base members first. Share that reader
        // across descendants, keeping their flat Rust fields and wire offsets.
        let inherited = members.len() - d.members.len();
        let mut fields = String::new();
        let mut reads = String::new();
        let mut writes = String::new();
        for (index, member) in members.into_iter().enumerate() {
            let owner = format!("{name}.{}", member.name);
            // The member's own attributes plus the type attributes hoisted
            // off it (model.rs DictionaryMembers).
            let member_ext: Vec<ExtAttr> =
                member.ty.ext.iter().chain(member.ext.iter()).cloned().collect();
            let (res, ext) = self.TypeOf(&member.ty.ty, &member_ext);
            let field = RustIdent(&member.name);
            let convert = Self::Convert(&res, &ext, 0);
            let key = Escape(&member.name);
            let structured = tails.contains(&member.name);
            let plain = !structured && Self::SpecialConversion(&res, &ext, 0).is_none();
            let lookup = if structured {
                format!("input.StructuredMember({index}, \"{key}\").as_deref()")
            } else {
                format!("input.Member({index}, \"{key}\")")
            };
            let (ty, read) = if member.required {
                (
                    Self::RustType(&res),
                    format!(
                        "match {lookup} {{ Some(v0) => ({convert})?, None => return Err(ctx.TypeError(\"required member {} is undefined.\")) }}",
                        Escape(&member.name)
                    ),
                )
            } else if let (Res::Bool, Some(Literal::Boolean(default))) = (&res, &member.default) {
                // Shared by the inherited fields of the EventInit dictionaries.
                ("bool".into(), format!("input.BooleanMember({index}, \"{key}\", {default})"))
            } else if let Some(default) = &member.default {
                if let (true, Res::Str("DOMString"), Literal::String(text)) = (plain, &res, default) {
                    let text = Escape(text);
                    (Self::RustType(&res), format!(r#"input.StringMember({index}, "{key}", "{text}", ctx)?"#))
                } else if plain && matches!(res, Res::Int(..) | Res::Float { .. }) {
                    let value = self.Default(&res, default, &owner);
                    (Self::RustType(&res), format!("input.NumericMember({index}, \"{key}\", {value}, &ctx)?"))
                } else {
                    (
                        Self::RustType(&res),
                        format!(
                            "match {lookup} {{ Some(v0) => ({convert})?, None => {} }}",
                            self.Default(&res, default, &owner)
                        ),
                    )
                }
            } else if plain {
                let ty = Self::RustType(&res);
                (format!("Option<{ty}>"), format!(r#"input.OptionalMember::<{ty}>({index}, "{key}", ctx)?"#))
            } else {
                (
                    format!("Option<{}>", Self::RustType(&res)),
                    format!("match {lookup} {{ Some(v0) => Some(({convert})?), None => None }}"),
                )
            };
            let _ = writeln!(fields, "    pub {field}: {ty},");
            if index < inherited {
                let _ = writeln!(reads, "            {field}: base.{field},");
            } else {
                let _ = writeln!(reads, "            {field}: {read},");
            }
            if member.required || member.default.is_some() {
                let _ = writeln!(writes, "        fields.push((\"{}\".into(), R::IntoIDLValue::IntoIDLValue(self.{field})));", Escape(&member.name));
            } else {
                let _ = writeln!(writes, "        if let Some(value) = self.{field} {{ fields.push((\"{}\".into(), R::IntoIDLValue::IntoIDLValue(value))); }}", Escape(&member.name));
            }
        }
        // [PermissiveDictionaryConversion]: a non-object value reads as the
        // empty dictionary (`R::DictionaryMember` finds no member in it).
        let check = if d.permissive {
            ""
        } else {
            "        if let R::DictionaryInput::Record(value) = &input { R::CheckDictionary(value, &ctx)?; }\n"
        };
        // Check the record once using the most-derived dictionary's policy.
        // Its context and mutable structured-tail cursor span the whole chain.
        let base = d.inherits.as_ref().map_or(String::new(), |parent| {
            format!("        let base = {parent}::ReadMembers(input, ctx)?;\n")
        });
        let share = if self.model.dictionaries.iter().any(|child| child.inherits.as_ref() == Some(name)) {
            "    #[inline(never)]\n"
        } else {
            ""
        };
        let _ = writeln!(
            self.out,
            "/// IDL dictionary {name} ({}).\n{ALLOW}\n#[derive(Clone)]\npub struct {name} {{\n{fields}}}\n\
             {ALLOW}\nimpl {name} {{\n    fn ReadDictionary(mut input: R::DictionaryInput<'_>, context: &R::IDLContext) -> R::IDLResult<Self> {{\n        let ctx = R::IDLContext {{ type_name: \"{name}\", ..*context }};\n{check}        Self::ReadMembers(&mut input, &ctx)\n    }}\n\n{share}    fn ReadMembers(input: &mut R::DictionaryInput<'_>, ctx: &R::IDLContext) -> R::IDLResult<Self> {{\n{base}        let undefined = R::HostValue::Undefined(R::JavaScriptUndefined);\n        Ok(Self {{\n{reads}        }})\n    }}\n}}\n\
             {ALLOW}\nimpl R::FromIDLValue for {name} {{\n    fn FromIDLValue(value: &R::HostValue, context: &R::IDLContext) -> R::IDLResult<Self> {{\n        Self::ReadDictionary(R::DictionaryInput::Record(value), context)\n    }}\n}}\n\
             {ALLOW}\nimpl R::IntoIDLValue for {name} {{\n    fn IntoIDLValue(self) -> R::HostValue {{\n        let mut fields = Vec::new();\n{writes}        R::HostValue::Record(fields)\n    }}\n}}\n",
            d.file
        );
    }

    /// The overloads of an operation group Blink would install: overloads
    /// gated by a [RuntimeEnabled] feature are dropped when an ungated
    /// overload exists (the generator enables no experimental feature).
    pub(crate) fn Installed<'o>(&self, group: &[&'o Operation]) -> Vec<&'o Operation> {
        let ungated: Vec<&Operation> = group
            .iter()
            .copied()
            .filter(|o| !Has(&o.ext, "RuntimeEnabled"))
            .collect();
        if ungated.is_empty() {
            group.to_vec()
        } else {
            ungated
        }
    }

    /// Operations (grouped by name and static-ness, first-seen order) and
    /// constructors. A static and a regular operation may share an
    /// identifier (Response.json and the Body mixin's json()); they are
    /// separate members, not overloads.
    pub(crate) fn Groups<'i>(interface: &'i Interface) -> (Vec<(String, Vec<&'i Operation>)>, Vec<&'i Operation>) {
        let mut operations: Vec<(String, Vec<&Operation>)> = Vec::new();
        let mut constructors: Vec<&Operation> = Vec::new();
        for member in &interface.members {
            match member {
                Member::Operation(o) => match operations
                    .iter_mut()
                    .find(|(n, group)| *n == o.name && group[0].is_static == o.is_static)
                {
                    Some((_, group)) => group.push(o),
                    None => operations.push((o.name.clone(), vec![o])),
                },
                Member::Constructor(c) => constructors.push(c),
                _ => {}
            }
        }
        (operations, constructors)
    }

    /// The member name a static operation group dispatches under: its
    /// identifier, or `static <identifier>` when a regular operation shares
    /// it (the registration entry's `DispatchName()`, which the static
    /// member function's call dispatches under).
    pub(crate) fn DispatchKey(operations: &[(String, Vec<&Operation>)], name: &str, is_static: bool) -> String {
        let shared = operations
            .iter()
            .any(|(n, group)| n == name && group[0].is_static != is_static);
        if is_static && shared {
            format!("static {name}")
        } else {
            name.to_owned()
        }
    }

    fn Interface(&mut self, interface: &Interface) {
        let name = interface.name.clone();
        let bound = self.BindingOf(&name).is_some();
        let native = |this: &Self, member: &str| this.MemberBound(&name, member) == Some(Bound::Native);
        let mut trait_methods = String::new();
        let mut method_names: Vec<String> = Vec::new();
        let mut helpers = String::new();
        let mut arms = String::new();
        let mut indexed = String::new();
        let mut getters = BTreeMap::new();
        let mut setters = BTreeMap::new();
        let mut native_indices = Vec::new();
        let mut entries = String::new();
        // A reflected attribute got default methods over `R::Reflection`.
        let mut reflection = false;
        // Members sharing an [ImplementedAs] target (Document.URL and
        // documentURI -> urlForBinding) share one trait method, as they
        // share one C++ method in Blink.
        let mut claim = |method: &str| -> bool {
            if method_names.iter().any(|m| m == method) {
                return false;
            }
            method_names.push(method.to_string());
            true
        };

        let (operations, constructors) = Self::Groups(interface);
        let mut stringifier = false;
        // [RaisesException] on `stringifier;` (DOMMatrixReadOnly).
        let mut stringifier_raises = false;
        let mut iterable = None;
        for member in &interface.members {
            match member {
                Member::Stringifier { raises } => {
                    stringifier = true;
                    stringifier_raises = *raises;
                }
                Member::Iterable { key, value } => {
                    iterable = Some(if key.is_some() { "Pair" } else { "Value" });
                    // Web IDL 3.7.9 iterable declarations (Blink bind_gen
                    // interface.py make_iterable / IterationSource): the
                    // generated iterator asks for the value pair (or value)
                    // at `index` of the current list each time its next()
                    // runs, and `None` ends the iteration.
                    if native(self, "iterable") {
                        let value_type = Self::RustType(&self.TypeOf(&value.ty, &value.ext).0);
                        let item = match key {
                            Some(key) => format!(
                                "({}, {value_type})",
                                Self::RustType(&self.TypeOf(&key.ty, &key.ext).0)
                            ),
                            None => value_type,
                        };
                        if claim("iterationItem") {
                            let _ = writeln!(
                                trait_methods,
                                "    /// `iterable<...>`: the item at `index` of the values to iterate over.\n    fn iterationItem(&mut self, index: u32) -> R::IDLResult<Option<{item}>>;"
                            );
                        }
                        let _ = writeln!(
                            helpers,
                            "{ALLOW}\nfn {name}_iterate(imp: &mut dyn {name}Impl, arguments: &[R::HostValue]) -> R::IDLResult<R::HostValue> {{\n    let ctx = R::IDLContext {{ interface: \"{name}\", member: \"iterable\", operation: R::IDLOperation::Call, argument: 1, type_name: \"unsigned long\" }};\n    let index = match arguments.first() {{ Some(R::HostValue::Number(n)) if *n >= 0.0 && *n <= u32::MAX as f64 => *n as u32, _ => return Err(ctx.TypeError(\"Illegal iterator index.\")) }};\n    R::ReturnValue(imp.iterationItem(index), false)\n}}"
                        );
                        let _ = writeln!(arms, "        (R::IDLOperation::Call, \"__idlIterate\") => {name}_iterate(imp, arguments),");
                    }
                }
                _ => {}
            }
        }

        for member in &interface.members {
            match member {
                Member::Attribute(attribute) => {
                    let raises_get = RaisesOn(&attribute.ext, "Getter");
                    let raises_set = RaisesOn(&attribute.ext, "Setter");
                    if native(self, &attribute.name) && !Self::IsEventHandler(attribute) {
                        let (getter, setter) = self.AttributeMethods(&name, attribute);
                        let (res, ext) = self.TypeOf(&attribute.ty.ty, &attribute.ty.ext);
                        let reflected = self.ReflectedDefaults(attribute, &res);
                        if reflected.is_some() {
                            reflection = true;
                        }
                        if claim(&getter) {
                        let _ = writeln!(
                            trait_methods,
                            "    /// `{}attribute {} {}`\n    fn {getter}(&self) -> R::IDLResult<{}>{}",
                            if attribute.readonly { "readonly " } else { "" },
                            attribute.ty.ty.Display(),
                            attribute.name,
                            Self::RustType(&res),
                            reflected.as_ref().map_or(";".into(), |(get, _)| format!(" {{ {get} }}"))
                        );
                        }
                        let index = Self::MemberIndex(interface, MemberTarget::Attribute(&attribute.name));
                        native_indices.push((attribute.name.clone(), index));
                        if attribute.stringifier && native(self, "toString") {
                            let _ = writeln!(arms, "        (R::IDLOperation::Call, \"toString\") => R::ReturnValue(imp.{getter}(), {raises_get}),");
                        }
                        getters.entry((Self::RustType(&res), raises_get))
                            .or_insert_with(Accessors::default).0.push((index, getter));
                        if !attribute.readonly {
                            if claim(&setter) {
                                let _ = writeln!(
                                    trait_methods,
                                    "    fn {setter}(&mut self, value: {}) -> R::IDLResult<()>{}",
                                    Self::RustType(&res),
                                    reflected.as_ref().map_or(";".into(), |(_, set)| format!(" {{ {set} }}"))
                                );
                            }
                            // A nullable sequence attribute (FrozenArray<T>?):
                            // emit_js sends null, or the length, the
                            // [CEReactions] flag and the converted elements
                            // (the sequence wire), so the elements are read
                            // from the third value on.
                            let nullable_sequence = match &res {
                                Res::Nullable(inner) => match inner.as_ref() {
                                    Res::Seq(item) if !self.IsStructured(&attribute.ty.ty) => Some(item.as_ref().clone()),
                                    _ => None,
                                },
                                _ => None,
                            };
                            let read = if let Some(item) = nullable_sequence {
                                format!(
                                    "if R::IsNullish(v0) {{ None }} else {{\n        let mut items = Vec::new();\n        for v1 in arguments.iter().skip(2) {{ items.push(({})?); }}\n        Some(items)\n    }}",
                                    Self::Convert(&item, &[], 1)
                                )
                            } else {
                                format!("({})?", Self::Convert(&res, &ext, 0))
                            };
                            // The IDL spelling is part of the conversion error.
                            // Clamp, EnforceRange and null policies can differ
                            // even for setters with the same Rust parameter.
                            let signature = (attribute.ty.ty.Display(), read, raises_set);
                            setters.entry(signature).or_insert_with(Accessors::default)
                                .0.push((index, setter));
                        }
                    }
                    let _ = writeln!(
                        entries,
                        "        R::IDLMemberEntry {{ name: \"{0}\", metadata: &R::IDLMemberMetadata {{ dispatch_override: None, kind: R::IDLMemberKind::Attribute {{ readonly: {1}, lenient_this: {2}, replaceable: {3}, put_forwards: {4} }}, is_static: {5}, ce_reactions: {6}, raises_exception: {7}, unforgeable: {8}, special: None, stringifier: {9} }} }},",
                        attribute.name,
                        attribute.readonly,
                        Has(&attribute.ext, "LegacyLenientThis"),
                        Has(&attribute.ext, "Replaceable"),
                        IdentValue(&attribute.ext, "PutForwards")
                            .map_or("None".into(), |p| format!("Some(\"{p}\")")),
                        attribute.is_static,
                        Has(&attribute.ext, "CEReactions"),
                        raises_get || raises_set,
                        Has(&attribute.ext, "LegacyUnforgeable"),
                        attribute.stringifier,
                    );
                }
                Member::Constant(constant) => {
                    let value = match constant.value {
                        Literal::Integer(n) => format!("R::IDLConstantValue::Integer({n})"),
                        Literal::Float(f) => format!("R::IDLConstantValue::Float({})", FloatExpr(f)),
                        Literal::Boolean(b) => format!("R::IDLConstantValue::Boolean({b})"),
                        Literal::Null => "R::IDLConstantValue::Null".into(),
                        ref other => panic!("webidl_codegen: constant {} has value {other:?}", constant.name),
                    };
                    let _ = writeln!(
                        entries,
                        "        R::IDLMemberEntry {{ name: \"{0}\", metadata: &R::IDLMemberMetadata {{ dispatch_override: None, kind: R::IDLMemberKind::Constant({value}), is_static: true, ce_reactions: false, raises_exception: false, unforgeable: false, special: None, stringifier: false }} }},",
                        constant.name
                    );
                }
                _ => {}
            }
        }

        for ((_, raises), group) in getters {
            let pattern = group.Pattern();
            let call = group.Call("");
            let _ = writeln!(indexed, "            (R::IDLOperation::Get, {pattern}) => R::ReturnValue({call}, {raises}),");
        }
        for ((ty, read, raises), group) in setters {
            let pattern = group.Pattern();
            let call = group.Call("value");
            let helper = format!("{name}_set_{}", group.0[0].0);
            let _ = writeln!(
                helpers,
                "{ALLOW}\nfn {helper}(imp: &mut dyn {name}Impl, index: u16, arguments: &[R::HostValue]) -> R::IDLResult<R::HostValue> {{\n    let undefined = R::HostValue::Undefined(R::JavaScriptUndefined);\n    let member = {name}_INTERFACE.members[usize::from(index)].name;\n    let ctx = R::IDLContext {{ interface: \"{name}\", member, operation: R::IDLOperation::Set, argument: 0, type_name: \"{}\" }};\n    let v0 = arguments.first().unwrap_or(&undefined);\n    let value = {read};\n    R::ReturnValue({call}, {raises})\n}}",
                Escape(&ty)
            );
            let _ = writeln!(indexed, "            (R::IDLOperation::Set, {pattern}) => {helper}(imp, index, arguments),");
        }

        for (op_name, group) in &operations {
            let installed = self.Installed(group);
            if native(self, op_name) {
                let base = IdentValue(&installed[0].ext, "ImplementedAs").unwrap_or_else(|| op_name.clone());
                let key = Self::DispatchKey(&operations, op_name, installed[0].is_static);
                let helper = format!(
                    "{name}_{}_{}",
                    if key == *op_name { "call" } else { "static" },
                    op_name.replace('-', "_")
                );
                self.Overloads(&name, op_name, &base, &installed, &helper, false, &mut trait_methods, &mut helpers, &mut claim);
                let index = Self::MemberIndex(interface, MemberTarget::Operation(op_name, group[0].is_static));
                if key == *op_name {
                    native_indices.push((key, index));
                    let _ = writeln!(indexed, "            (R::IDLOperation::Call, {index}) => {helper}(imp, arguments),");
                } else {
                    // Resolve the rare static/instance collision like other
                    // protocol keys. Ordinary binary search needs only names.
                    let _ = writeln!(arms, "        (R::IDLOperation::Call, \"{key}\") => {helper}(imp, arguments),");
                }
            }
            let first = group[0];
            let special = first.special.map(|special| {
                let indexed = matches!(
                    first.args.first().map(|a| self.TypeOf(&a.ty.ty, &a.ty.ext).0),
                    Some(Res::Int(..))
                );
                match (special, indexed) {
                    (Special::Getter, true) => "Some(R::IDLSpecial::IndexedGetter)",
                    (Special::Getter, false) => "Some(R::IDLSpecial::NamedGetter)",
                    (Special::Setter, true) => "Some(R::IDLSpecial::IndexedSetter)",
                    (Special::Setter, false) => "Some(R::IDLSpecial::NamedSetter)",
                    (Special::Deleter, _) => "Some(R::IDLSpecial::NamedDeleter)",
                }
            });
            let dispatch_name = Self::DispatchKey(&operations, op_name, first.is_static);
            let dispatch_override = if dispatch_name == *op_name {
                "None".to_string()
            } else {
                format!("Some(\"{dispatch_name}\")")
            };
            let _ = writeln!(
                entries,
                "        R::IDLMemberEntry {{ name: \"{op_name}\", metadata: &R::IDLMemberMetadata {{ dispatch_override: {dispatch_override}, kind: R::IDLMemberKind::Operation {{ length: {} }}, is_static: {}, ce_reactions: {}, raises_exception: {}, unforgeable: {}, special: {}, stringifier: {} }} }},",
                installed.iter().map(|o| Required(&o.args)).min().unwrap_or(0),
                first.is_static,
                group.iter().any(|o| Has(&o.ext, "CEReactions")),
                group.iter().any(|o| Has(&o.ext, "RaisesException")),
                group.iter().any(|o| Has(&o.ext, "LegacyUnforgeable")),
                special.unwrap_or("None"),
                first.stringifier,
            );
        }

        if stringifier && native(self, "toString") {
            let _ = claim("stringifier");
            let _ = writeln!(trait_methods, "    /// `stringifier`\n    fn stringifier(&mut self) -> R::IDLResult<R::DOMString>;");
            let _ = writeln!(
                helpers,
                "{ALLOW}\nfn {name}_stringifier(imp: &mut dyn {name}Impl) -> R::IDLResult<R::HostValue> {{\n    R::ReturnValue(imp.stringifier(), {stringifier_raises})\n}}"
            );
            let _ = writeln!(arms, "        (R::IDLOperation::Call, \"toString\") => {name}_stringifier(imp),");
        }

        // [LegacyFactoryFunction] (`Image`): bound by naming the function;
        // its construct call names the function instead of the interface.
        if let Some(factory) = interface.factory.as_ref().filter(|f| native(self, &f.name)) {
            let helper = format!("{name}_factory");
            self.Overloads(&name, &factory.name, &factory.name, &[factory], &helper, true, &mut trait_methods, &mut helpers, &mut claim);
            let _ = writeln!(arms, "        (R::IDLOperation::Construct, \"{}\") => {helper}(imp, arguments),", factory.name);
        }

        if !constructors.is_empty() {
            let installed = self.Installed(&constructors);
            if native(self, "constructor") {
                let helper = format!("{name}_construct");
                self.Overloads(&name, "constructor", "Constructor", &installed, &helper, true, &mut trait_methods, &mut helpers, &mut claim);
                let _ = writeln!(arms, "        (R::IDLOperation::Construct, _) => {helper}(imp, arguments),");
            }
            let _ = writeln!(
                entries,
                "        R::IDLMemberEntry {{ name: \"constructor\", metadata: &R::IDLMemberMetadata {{ dispatch_override: None, kind: R::IDLMemberKind::Constructor {{ length: {} }}, is_static: true, ce_reactions: {}, raises_exception: {}, unforgeable: false, special: None, stringifier: false }} }},",
                installed.iter().map(|o| Required(&o.args)).min().unwrap_or(0),
                constructors.iter().any(|o| Has(&o.ext, "CEReactions")),
                constructors.iter().any(|o| Has(&o.ext, "RaisesException")),
            );
        }

        let exposed: Vec<String> = match Find(&interface.ext, "Exposed").map(|e| &e.value) {
            Some(ExtValue::Ident(global)) => vec![global.clone()],
            Some(ExtValue::List(globals)) => globals.clone(),
            _ => Vec::new(),
        };
        let strs = |list: &[String]| {
            list.iter()
                .map(|s| format!("\"{s}\""))
                .collect::<Vec<_>>()
                .join(", ")
        };
        // Constructors, iterators and stringifiers have protocol keys
        // outside the normal member table. Handle those before lookup.
        if !native_indices.is_empty() {
            native_indices.sort_unstable_by(|(a, _), (b, _)| a.len().cmp(&b.len()).then(a.cmp(b)));
            let indices: Vec<_> = native_indices.iter().map(|(_, i)| *i).collect();
            let _ = writeln!(arms,
                "        _ => {{\n            let index = key.Resolve(&{name}_INTERFACE, &{indices:?})?;\n            match (operation, index) {{\n{indexed}            _ => return None,\n            }}\n        }},"
            );
        } else if !arms.is_empty() {
            arms.push_str("        _ => return None,\n");
        }
        let out = &mut self.out;
        if bound && arms.is_empty() {
            // An interface bound only for its interface object.
            let _ = writeln!(
                out,
                "/// The native implementation of IDL interface {name} ({}): no native members.\n{ALLOW}\npub trait {name}Impl {{}}\n\n/// {name} binds no member natively.\n{ALLOW}\n#[inline]\npub fn Dispatch{name}(imp: &mut dyn {name}Impl, operation: R::IDLOperation, member: &str, arguments: &[R::HostValue]) -> Option<R::HostResult> {{\n    Dispatch{name}At(imp, operation, R::IDLDispatchKey::Named(member), arguments)\n}}\n{ALLOW}\npub fn Dispatch{name}At(imp: &mut dyn {name}Impl, operation: R::IDLOperation, key: R::IDLDispatchKey<'_>, arguments: &[R::HostValue]) -> Option<R::HostResult> {{\n    let member = key.name;\n    None\n}}\n",
                interface.file
            );
        } else if bound {
            let _ = writeln!(
                out,
                "/// The native implementation of IDL interface {name} ({}).\n{ALLOW}\npub trait {name}Impl{} {{\n{trait_methods}}}\n",
                interface.file,
                if reflection { ": R::Reflection" } else { "" }
            );
            let _ = writeln!(out, "{helpers}");
            let _ = writeln!(
                out,
                "/// Dispatch one host-protocol access of a {name} member to `imp`.\n/// `None` when {name} binds no such member natively (the caller continues\n/// with the inherited interface or its own fallback).\n{ALLOW}\n#[inline]\npub fn Dispatch{name}(imp: &mut dyn {name}Impl, operation: R::IDLOperation, member: &str, arguments: &[R::HostValue]) -> Option<R::HostResult> {{\n    Dispatch{name}At(imp, operation, R::IDLDispatchKey::Named(member), arguments)\n}}\n{ALLOW}\npub fn Dispatch{name}At(imp: &mut dyn {name}Impl, operation: R::IDLOperation, key: R::IDLDispatchKey<'_>, arguments: &[R::HostValue]) -> Option<R::HostResult> {{\n    let member = key.name;\n    let result = match (operation, member) {{\n{arms}    }};\n    Some(R::CompleteDispatch(result))\n}}\n"
            );
        }
        let _ = writeln!(
            out,
            "/// Registration entry of IDL interface {name}.\n{ALLOW}\npub static {name}_INTERFACE: R::IDLInterfaceEntry = R::IDLInterfaceEntry {{\n    name: \"{name}\",\n    inherits: {},\n    includes: &[{}],\n    unresolved_includes: &[{}],\n    exposed: &[{}],\n    is_callback_interface: false,\n    no_interface_object: {},\n    stringifier: {},\n    iterable: {},\n    legacy_factory_function: {},\n    members: &[\n{entries}    ],\n}};\n",
            interface
                .inherits
                .as_ref()
                .map_or("None".into(), |p| format!("Some(\"{p}\")")),
            strs(&interface.includes),
            strs(&interface.unresolved_includes),
            strs(&exposed),
            Has(&interface.ext, "LegacyNoInterfaceObject"),
            stringifier
                || interface.members.iter().any(|m| match m {
                    Member::Attribute(a) => a.stringifier,
                    Member::Operation(o) => o.stringifier,
                    _ => false,
                }),
            iterable.map_or("None".into(), |i| format!("Some(R::IDLIterable::{i})")),
            interface
                .factory
                .as_ref()
                .map_or("None".into(), |f| format!("Some(\"{}\")", f.name)),
        );
    }

    /// The index of a member in its interface's registration entry
    /// (`<Name>_INTERFACE.members`, the order `Interface` writes them:
    /// attributes and constants in declaration order, then the operation
    /// groups, then the constructor): the member function's index the
    /// generated bootstrap passes to `__idlMember`.
    pub(crate) fn MemberIndex(interface: &Interface, target: MemberTarget<'_>) -> usize {
        let mut index = 0;
        for member in &interface.members {
            match member {
                Member::Attribute(attribute) => {
                    if matches!(target, MemberTarget::Attribute(name) if name == attribute.name) {
                        return index;
                    }
                    index += 1;
                }
                Member::Constant(_) => index += 1,
                _ => {}
            }
        }
        let (operations, constructors) = Self::Groups(interface);
        for (name, group) in &operations {
            if matches!(target, MemberTarget::Operation(op, is_static) if op == name.as_str() && is_static == group[0].is_static) {
                return index;
            }
            index += 1;
        }
        assert!(
            matches!(target, MemberTarget::Constructor) && !constructors.is_empty(),
            "webidl_codegen: {} has no member {target:?}",
            interface.name
        );
        index
    }

    /// The default getter and setter bodies of a [Reflect] attribute (see
    /// `Options::reflect`): Blink bind_gen's reflected attribute callbacks
    /// (FastGetAttribute / GetURLAttribute / FastHasAttribute /
    /// GetIntegralAttribute / GetUnsignedIntegralAttribute and their
    /// setters) over the content attribute named by [Reflect=name], or the
    /// lowercase IDL name.
    fn ReflectedDefaults(&self, attribute: &Attribute, res: &Res) -> Option<(String, String)> {
        if !self.reflect || !Has(&attribute.ext, "Reflect") {
            return None;
        }
        if ["ReflectEmpty", "ReflectInvalid", "ReflectMissing"]
            .iter()
            .any(|keyword| Has(&attribute.ext, keyword))
        {
            return None;
        }
        // [Reflect=accept_charset] names Blink's html_names::kAcceptCharsetAttr
        // ("accept-charset"): an underscore spells a hyphen.
        let content = IdentValue(&attribute.ext, "Reflect")
            .map(|name| name.replace('_', "-"))
            .unwrap_or_else(|| attribute.name.to_ascii_lowercase());
        let content = Escape(&content);
        let (get, set) = match res {
            Res::Str(_) if Has(&attribute.ext, "URL") => ("ReflectedURL", "SetReflectedString"),
            Res::Str(_) => ("ReflectedString", "SetReflectedString"),
            Res::Bool => ("ReflectedBoolean", "SetReflectedBoolean"),
            Res::Int("i32", _) => ("ReflectedLong", "SetReflectedLong"),
            Res::Int("u32", _) => ("ReflectedUnsignedLong", "SetReflectedUnsignedLong"),
            _ => return None,
        };
        Some((
            format!("R::Reflection::{get}(self, \"{content}\")"),
            format!("R::Reflection::{set}(self, \"{content}\", value)"),
        ))
    }

    fn AttributeMethods(&self, _interface: &str, attribute: &Attribute) -> (String, String) {
        let implemented = IdentValue(&attribute.ext, "ImplementedAs").unwrap_or_else(|| attribute.name.clone());
        (RustIdent(&implemented), SetterName(&implemented))
    }

    /// Emit the trait methods and helpers of one operation's overload set.
    /// With several overloads the generated wrapper has run the Web IDL
    /// overload resolution (3.7.7) and passes the selected index first.
    #[allow(clippy::too_many_arguments)]
    fn Overloads(
        &self,
        interface: &str,
        member: &str,
        base: &str,
        group: &[&Operation],
        helper: &str,
        constructor: bool,
        trait_methods: &mut String,
        helpers: &mut String,
        claim: &mut dyn FnMut(&str) -> bool,
    ) {
        let context_member = if constructor { "constructor" } else { member };
        let operation = if constructor { "Construct" } else { "Call" };
        // A method already declared (a shared [ImplementedAs] target) is
        // declared once.
        let mut shared = String::new();
        if group.len() == 1 {
            let method = RustIdent(base);
            let methods = if claim(&method) { &mut *trait_methods } else { &mut shared };
            self.OperationBody(interface, context_member, operation, &method, group[0], helper, constructor, methods, helpers);
            return;
        }
        let mut select = String::new();
        for (index, o) in group.iter().enumerate() {
            let method = if index == 0 {
                RustIdent(base)
            } else {
                format!("{}_{index}", base.replace('-', "_"))
            };
            let methods = if claim(&method) { &mut *trait_methods } else { &mut shared };
            let overload_helper = format!("{helper}_{index}");
            self.OperationBody(interface, context_member, operation, &method, o, &overload_helper, constructor, methods, helpers);
            let _ = writeln!(select, "        Some(R::HostValue::Number(n)) if *n == {index}.0 => {overload_helper}(imp, &arguments[1..]),");
        }
        let _ = writeln!(
            helpers,
            "{ALLOW}\nfn {helper}(imp: &mut dyn {interface}Impl, arguments: &[R::HostValue]) -> R::IDLResult<R::HostValue> {{\n    let ctx = R::IDLContext {{ interface: \"{interface}\", member: \"{context_member}\", operation: R::IDLOperation::{operation}, argument: 0, type_name: \"\" }};\n    match arguments.first() {{\n{select}        _ => Err(ctx.TypeError(\"No function was found that matched the signature provided.\")),\n    }}\n}}"
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn OperationBody(
        &self,
        interface: &str,
        member: &str,
        operation: &str,
        method: &str,
        o: &Operation,
        helper: &str,
        constructor: bool,
        trait_methods: &mut String,
        helpers: &mut String,
    ) {
        let owner = format!("{interface}.{member}");
        let mut parameters = Vec::new();
        let mut body = String::new();
        let mut call = Vec::new();
        let mut required_wire = 0;
        let required = Required(&o.args);
        // Each argument's first wire value: in `WireOrder` (the dynamic-width
        // argument last).
        let mut offsets = vec![0; o.args.len()];
        let mut next = 0;
        for index in self.WireOrder(&o.args) {
            offsets[index] = next;
            next += self.WireAt(&o.args, index).Width();
        }
        // [ViewReference]: the buffer views cross as the views themselves.
        let view_reference: Vec<ExtAttr> =
            o.ext.iter().filter(|a| a.name == "ViewReference").cloned().collect();
        for (index, argument) in o.args.iter().enumerate() {
            let offset = offsets[index];
            let mut argument_ext = argument.ty.ext.clone();
            argument_ext.extend(view_reference.iter().cloned());
            let (res, ext) = self.TypeOf(&argument.ty.ty, &argument_ext);
            let ident = format!("a{index}");
            let context = format!(
                "R::IDLContext {{ interface: \"{interface}\", member: \"{member}\", operation: R::IDLOperation::{operation}, argument: {}, type_name: \"{}\" }}",
                if argument.variadic { format!("index - {offset} + {}", index + 1) } else { (index + 1).to_string() },
                Escape(&argument.ty.ty.Display())
            );
            let wire = self.WireAt(&o.args, index);
            let convert = Self::Convert(&res, &ext, 0);
            let (ty, code) = if matches!(wire, Wire::Plain) && argument.default.is_none()
                && !argument.variadic && Self::SpecialConversion(&res, &ext, 0).is_none()
            {
                let ty = Self::RustType(&res);
                let (reader, parameter) = if argument.optional {
                    ("ReadOptionalArgument", format!("Option<{ty}>"))
                } else {
                    ("ReadArgument", ty.clone())
                };
                let code = format!("    let {ident} = R::{reader}::<{ty}>(arguments, {offset}, &{context})?;\n");
                (parameter, code)
            } else {
                ArgumentCode(self, argument, &res, &wire, offset, &ident, &context, &convert, &owner)
            };
            parameters.push(format!("{}: {ty}", RustIdent(&argument.name)));
            body.push_str(&code);
            call.push(ident);
            if index < required {
                required_wire = required_wire.max(offset + wire.Width());
            }
        }
        let (ret, raises) = if constructor {
            ("R::HostObjectRef".to_string(), Has(&o.ext, "RaisesException"))
        } else {
            let (res, _) = self.TypeOf(&o.ret, &view_reference);
            // A promise-returning operation turns every exception into a
            // rejection (Web IDL 3.7.7 step 4; Blink's
            // ExceptionToRejectPromiseScope), so its implementation may
            // raise as a [RaisesException] member does.
            (
                Self::RustType(&res),
                Has(&o.ext, "RaisesException") || matches!(o.ret, IdlType::Promise(_)),
            )
        };
        let _ = writeln!(
            trait_methods,
            "    /// `{}({})`\n    fn {method}(&mut self{}) -> R::IDLResult<{ret}>;",
            member,
            o.args
                .iter()
                .map(|a| format!(
                    "{}{}{} {}",
                    if a.optional { "optional " } else { "" },
                    a.ty.ty.Display(),
                    if a.variadic { "..." } else { "" },
                    a.name
                ))
                .collect::<Vec<_>>()
                .join(", "),
            parameters.iter().map(|p| format!(", {p}")).collect::<String>()
        );
        let mut arity = String::new();
        if required_wire != 0 {
            let _ = writeln!(arity,
                "    R::CheckArity(arguments, {required_wire}, &R::IDLContext {{ interface: \"{interface}\", member: \"{member}\", operation: R::IDLOperation::{operation}, argument: 0, type_name: \"\" }})?;"
            );
        }
        let _ = writeln!(
            helpers,
            "{ALLOW}\nfn {helper}(imp: &mut dyn {interface}Impl, arguments: &[R::HostValue]) -> R::IDLResult<R::HostValue> {{\n    let undefined = R::HostValue::Undefined(R::JavaScriptUndefined);\n{arity}{body}    R::ReturnValue(imp.{method}({}), {raises})\n}}",
            call.join(", ")
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn ArgumentCode(
    emitter: &Emitter<'_>,
    argument: &Argument,
    res: &Res,
    wire: &Wire,
    offset: usize,
    ident: &str,
    context: &str,
    convert: &str,
    owner: &str,
) -> (String, String) {
    let rust = Emitter::RustType(res);
    let names = |members: &[String]| {
        members
            .iter()
            .map(|m| format!("\"{}\"", Escape(m)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match wire {
        Wire::Sequence => {
            let Res::Seq(item) = res else {
                unreachable!("webidl_codegen: a sequence wire carries a sequence type")
            };
            let item = Emitter::Convert(item, &[], 0);
            return (
                rust.clone(),
                format!(
                    "    let mut {ident}: {rust} = Vec::new();\n    for index in {offset}..arguments.len() {{\n        let ctx = {context};\n        let v0 = &arguments[index];\n        {ident}.push(({item})?);\n    }}\n"
                ),
            );
        }
        Wire::Variadic => {
            return (
                format!("Vec<{rust}>"),
                format!(
                    "    let mut {ident}: Vec<{rust}> = Vec::new();\n    for index in {offset}..arguments.len() {{\n        let ctx = {context};\n        let v0 = &arguments[index];\n        {ident}.push(({convert})?);\n    }}\n"
                ),
            );
        }
        Wire::Dictionary(dictionary, members) => {
            let read = format!(
                "{dictionary}::ReadDictionary(R::DictionaryInput::Slots {{ values: arguments.get({offset}..).unwrap_or(&[]), tail: {} }}, &ctx)?",
                members.len()
            );
            return match (&argument.default, argument.optional) {
                (None, true) => (
                    format!("Option<{rust}>"),
                    format!("    let {ident} = {{\n        let ctx = {context};\n        if arguments.len() <= {offset} {{ None }} else {{ Some({read}) }}\n    }};\n"),
                ),
                _ => (rust, format!("    let {ident} = {{\n        let ctx = {context};\n        {read}\n    }};\n")),
            };
        }
        Wire::UnionDictionary(_, members) => {
            let value = format!(
                "R::WireUnionDictionary(arguments.get({offset}..).unwrap_or(&[]), &[{}])",
                names(members)
            );
            if !argument.optional {
                return (
                    rust,
                    format!("    let {ident} = {{\n        let ctx = {context};\n        let union = {value};\n        let v0 = &union;\n        ({convert})?\n    }};\n"),
                );
            }
            return match &argument.default {
                Some(default) => (
                    rust,
                    format!(
                        "    let {ident} = {{\n        let ctx = {context};\n        if R::IsMissing(arguments, {offset}) {{ {} }} else {{ let union = {value}; let v0 = &union; ({convert})? }}\n    }};\n",
                        emitter.Default(res, default, owner)
                    ),
                ),
                None => (
                    format!("Option<{rust}>"),
                    format!("    let {ident} = {{\n        let ctx = {context};\n        if R::IsMissing(arguments, {offset}) {{ None }} else {{ let union = {value}; let v0 = &union; Some(({convert})?) }}\n    }};\n"),
                ),
            };
        }
        Wire::Structured => {
            let read = format!(
                "let structured = R::WireStructured(&arguments[{offset}..]); let v0 = &structured;"
            );
            return match (&argument.default, argument.optional) {
                (_, false) => (
                    rust,
                    format!("    let {ident} = {{\n        let ctx = {context};\n        if arguments.len() <= {offset} {{ return Err(ctx.NotOfType()); }}\n        {read} ({convert})?\n    }};\n"),
                ),
                (Some(default), true) => (
                    rust,
                    format!(
                        "    let {ident} = {{\n        let ctx = {context};\n        if arguments.len() <= {offset} {{ {} }} else {{ {read} ({convert})? }}\n    }};\n",
                        emitter.Default(res, default, owner)
                    ),
                ),
                (None, true) => (
                    format!("Option<{rust}>"),
                    format!("    let {ident} = {{\n        let ctx = {context};\n        if arguments.len() <= {offset} {{ None }} else {{ {read} Some(({convert})?) }}\n    }};\n"),
                ),
            };
        }
        Wire::Plain => {}
    }
    if !argument.optional {
        return (
            rust,
            format!(
                "    let {ident} = {{\n        let ctx = {context};\n        let v0 = arguments.get({offset}).unwrap_or(&undefined);\n        ({convert})?\n    }};\n"
            ),
        );
    }
    match &argument.default {
        Some(default) => (
            rust,
            format!(
                "    let {ident} = {{\n        let ctx = {context};\n        if R::IsMissing(arguments, {offset}) {{ {} }} else {{ let v0 = &arguments[{offset}]; ({convert})? }}\n    }};\n",
                emitter.Default(res, default, owner)
            ),
        ),
        None => (
            format!("Option<{rust}>"),
            format!(
                "    let {ident} = {{\n        let ctx = {context};\n        if R::IsMissing(arguments, {offset}) {{ None }} else {{ let v0 = &arguments[{offset}]; Some(({convert})?) }}\n    }};\n"
            ),
        ),
    }
}

/// [RaisesException] on a member, or [RaisesException=Getter|Setter] on
/// the given accessor.
pub(crate) fn RaisesOn(ext: &[ExtAttr], accessor: &str) -> bool {
    match Find(ext, "RaisesException").map(|e| &e.value) {
        Some(ExtValue::None) => true,
        Some(ExtValue::Ident(which)) => which == accessor,
        _ => false,
    }
}

pub(crate) fn Required(arguments: &[Argument]) -> usize {
    arguments
        .iter()
        .take_while(|a| !a.optional && !a.variadic)
        .count()
}

pub(crate) fn Accepts(o: &Operation, count: usize) -> bool {
    let required = Required(&o.args);
    if o.args.last().is_some_and(|a| a.variadic) {
        count >= required
    } else {
        (required..=o.args.len()).contains(&count)
    }
}

fn FloatExpr(f: f64) -> String {
    if f.is_nan() {
        "f64::NAN".into()
    } else if f == f64::INFINITY {
        "f64::INFINITY".into()
    } else if f == f64::NEG_INFINITY {
        "f64::NEG_INFINITY".into()
    } else {
        format!("{f:?}f64")
    }
}
