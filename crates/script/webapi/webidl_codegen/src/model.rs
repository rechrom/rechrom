//! The WebIDL model the generator emits from: `weedle2` definitions lowered
//! into owned values, with partial interfaces and dictionaries merged and
//! every extended attribute validated (Blink bindings/scripts/web_idl:
//! IdlCompiler's merge of partials and mixins, and
//! extended_attribute.py's validation against IDLExtendedAttributes.txt).

use weedle::argument::Argument as WArgument;
use weedle::attribute::{ExtendedAttribute, ExtendedAttributeList, IdentifierOrString};
use weedle::interface::{
    InterfaceMember, IterableInterfaceMember, Special as WSpecial, StringifierOrInheritOrStatic,
    StringifierOrStatic,
};
use weedle::literal::{ConstValue, DefaultValue, FloatLit, IntegerLit};
use weedle::mixin::MixinMember;
use weedle::types::{
    AttributedType, ConstType, FloatingPointType, IntegerType, NonAnyType, RecordKeyType,
    ReturnType, SingleType, Type, UnionMemberType,
};
use weedle::Definition;

use crate::extended_attributes::{Check, Position};

#[derive(Clone, Debug, PartialEq)]
pub enum ExtValue {
    None,
    Ident(String),
    List(Vec<String>),
    /// `[X(args)]` or `[X=Name(args)]`.
    Arguments(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtAttr {
    pub name: String,
    pub value: ExtValue,
}

pub fn Find<'a>(list: &'a [ExtAttr], name: &str) -> Option<&'a ExtAttr> {
    list.iter().find(|attribute| attribute.name == name)
}

pub fn Has(list: &[ExtAttr], name: &str) -> bool {
    Find(list, name).is_some()
}

pub fn IdentValue(list: &[ExtAttr], name: &str) -> Option<String> {
    match &Find(list, name)?.value {
        ExtValue::Ident(value) => Some(value.clone()),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IdlType {
    Undefined,
    Any,
    Object,
    Symbol,
    Boolean,
    /// Integer types by IDL name ("unsigned long", ...).
    Integer(&'static str),
    Float { double: bool, unrestricted: bool },
    DOMString,
    USVString,
    ByteString,
    /// ArrayBuffer, typed arrays, BufferSource, DataView, Error.
    Buffer(&'static str),
    Sequence(Box<IdlType>),
    FrozenArray(Box<IdlType>),
    /// `record<K, V>`: the key's string type and the value type.
    Record(Box<IdlType>, Box<IdlType>),
    Promise(Box<IdlType>),
    Union(Vec<IdlType>),
    Nullable(Box<IdlType>),
    /// An interface, enum, dictionary, callback or typedef name.
    Named(String),
    /// A union member type with extended attributes written on it
    /// (`(TrustedHTML or [LegacyNullToEmptyString] DOMString)`).
    Annotated(Box<IdlType>, Vec<ExtAttr>),
}

impl IdlType {
    pub fn Display(&self) -> String {
        match self {
            Self::Undefined => "undefined".into(),
            Self::Any => "any".into(),
            Self::Object => "object".into(),
            Self::Symbol => "symbol".into(),
            Self::Boolean => "boolean".into(),
            Self::Integer(name) => (*name).into(),
            Self::Float { double, unrestricted } => format!(
                "{}{}",
                if *unrestricted { "unrestricted " } else { "" },
                if *double { "double" } else { "float" }
            ),
            Self::DOMString => "DOMString".into(),
            Self::USVString => "USVString".into(),
            Self::ByteString => "ByteString".into(),
            Self::Buffer(name) => (*name).into(),
            Self::Sequence(inner) => format!("sequence<{}>", inner.Display()),
            Self::FrozenArray(inner) => format!("FrozenArray<{}>", inner.Display()),
            Self::Record(key, value) => format!("record<{}, {}>", key.Display(), value.Display()),
            Self::Promise(inner) => format!("Promise<{}>", inner.Display()),
            Self::Union(members) => format!(
                "({})",
                members
                    .iter()
                    .map(IdlType::Display)
                    .collect::<Vec<_>>()
                    .join(" or ")
            ),
            Self::Nullable(inner) => format!("{}?", inner.Display()),
            Self::Named(name) => name.clone(),
            Self::Annotated(inner, _) => inner.Display(),
        }
    }
}

/// An IDL type with the extended attributes written on it
/// (`[LegacyNullToEmptyString] DOMString`, `[EnforceRange] long`).
#[derive(Clone, Debug, PartialEq)]
pub struct TypeRef {
    pub ty: IdlType,
    pub ext: Vec<ExtAttr>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Null,
    EmptySequence,
    EmptyDictionary,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Argument {
    pub name: String,
    pub ty: TypeRef,
    pub optional: bool,
    pub variadic: bool,
    pub default: Option<Literal>,
    pub ext: Vec<ExtAttr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Getter,
    Setter,
    Deleter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub ty: TypeRef,
    pub readonly: bool,
    pub is_static: bool,
    pub stringifier: bool,
    pub ext: Vec<ExtAttr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Operation {
    pub name: String,
    pub ret: IdlType,
    pub args: Vec<Argument>,
    pub is_static: bool,
    pub stringifier: bool,
    pub special: Option<Special>,
    pub ext: Vec<ExtAttr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Constant {
    pub name: String,
    pub ty: IdlType,
    pub value: Literal,
    pub ext: Vec<ExtAttr>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Member {
    Attribute(Attribute),
    Operation(Operation),
    Constructor(Operation),
    Constant(Constant),
    /// `stringifier;`; `raises` is its [RaisesException]
    /// (DOMMatrixReadOnly's, which throws InvalidStateError).
    Stringifier { raises: bool },
    /// `iterable<V>` (`key` is `None`) or `iterable<K, V>`.
    Iterable {
        key: Option<TypeRef>,
        value: TypeRef,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Interface {
    pub name: String,
    pub file: String,
    pub inherits: Option<String>,
    pub ext: Vec<ExtAttr>,
    pub members: Vec<Member>,
    pub includes: Vec<String>,
    pub unresolved_includes: Vec<String>,
    /// A namespace (Web IDL 2.6): no interface object or prototype; its
    /// operations are static members of the namespace object.
    pub namespace: bool,
    /// [LegacyFactoryFunction=Name(arguments)] (Web IDL 3.7.2; Blink
    /// bind_gen's legacy factory function): a second constructor-like
    /// global function (`Image`, `Audio`) whose prototype property is this
    /// interface's prototype object; the operation's name is the
    /// function's.
    pub factory: Option<Operation>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mixin {
    pub name: String,
    pub file: String,
    pub ext: Vec<ExtAttr>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DictionaryMember {
    pub name: String,
    pub ty: TypeRef,
    pub required: bool,
    pub default: Option<Literal>,
    pub ext: Vec<ExtAttr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dictionary {
    pub name: String,
    pub file: String,
    pub inherits: Option<String>,
    pub members: Vec<DictionaryMember>,
    /// [PermissiveDictionaryConversion]: a non-object value converts as an
    /// empty dictionary instead of throwing a TypeError.
    pub permissive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Enum {
    pub name: String,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub interfaces: Vec<Interface>,
    pub mixins: Vec<Mixin>,
    pub dictionaries: Vec<Dictionary>,
    pub enums: Vec<Enum>,
    /// Callback functions and callback interfaces: JavaScriptFunction.
    pub callbacks: Vec<String>,
    /// Callback interfaces (a subset of `callbacks`) and the name of their
    /// single operation (Blink V8 callback interfaces: a function, or an
    /// object whose operation is looked up when it is called).
    pub callback_interfaces: Vec<(String, String)>,
    /// The constants of callback interfaces that declare some (Web IDL
    /// 3.10 legacy callback interface objects: NodeFilter).
    pub callback_interface_constants: Vec<(String, Vec<Constant>)>,
    pub typedefs: Vec<(String, TypeRef)>,
}

pub enum Kind<'a> {
    Interface(&'a Interface),
    Dictionary(&'a Dictionary),
    Enum(&'a Enum),
    Callback,
    Typedef(&'a TypeRef),
    /// Not declared in this idl/ directory: an interface of another area.
    External,
}

impl Model {
    pub fn Lookup(&self, name: &str) -> Kind<'_> {
        if let Some(interface) = self.interfaces.iter().find(|i| i.name == name) {
            return Kind::Interface(interface);
        }
        if let Some(dictionary) = self.dictionaries.iter().find(|d| d.name == name) {
            return Kind::Dictionary(dictionary);
        }
        if let Some(e) = self.enums.iter().find(|e| e.name == name) {
            return Kind::Enum(e);
        }
        // Web IDL 2.13 defines `callback Function = any (any... arguments);`
        // itself; Blink's bind_gen knows it without an .idl file.
        if self.callbacks.iter().any(|c| c == name) || name == "Function" {
            return Kind::Callback;
        }
        if let Some((_, ty)) = self.typedefs.iter().find(|(n, _)| n == name) {
            return Kind::Typedef(ty);
        }
        Kind::External
    }

    /// The operation of callback interface `name` (`None`: not a callback
    /// interface).
    pub fn CallbackInterfaceOperation(&self, name: &str) -> Option<&str> {
        self.callback_interfaces
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, operation)| operation.as_str())
    }
}

/// A source file to lower: its display name and IDL text.
pub struct Source<'a> {
    pub file: &'a str,
    pub text: &'a str,
}

pub fn Lower(sources: &[Source<'_>]) -> Model {
    let mut model = Model::default();
    let mut partial_interfaces = Vec::new();
    let mut partial_mixins = Vec::new();
    let mut partial_dictionaries = Vec::new();
    let mut includes = Vec::new();
    for source in sources {
        // Blink's IDL still spells some return types `void`, which its
        // parser reads as `undefined` (web_idl/idl_type.py); weedle2 accepts
        // only `undefined`.
        // Web IDL [Exposed=*] (exposed in every global) is not in weedle2's
        // grammar: it parses as an identifier and lowers back to `*`.
        // weedle2 also lacks ObservableArray<T>. Preserve that attribute
        // type for the exotic object installer, with sequence<T>'s element
        // conversion and native list representation.
        let text = NormalizeVoid(source.text)
            .replace("Exposed=*", "Exposed=RechromExposedEverywhere")
            .replace("attribute ObservableArray<", "attribute [RechromObservableArray] sequence<");
        let definitions = match weedle::parse(&text) {
            Ok(definitions) => definitions,
            Err(error) => panic!("webidl_codegen: {}: WebIDL parse error: {error:?}", source.file),
        };
        let file = source.file;
        for definition in &definitions {
            match definition {
                Definition::Interface(d) => {
                    let ext = Ext(&d.attributes, Position::Interface, file, d.identifier.0);
                    model.interfaces.push(Interface {
                        name: d.identifier.0.into(),
                        file: file.into(),
                        inherits: d.inheritance.map(|i| i.identifier.0.into()),
                        ext,
                        members: InterfaceMembers(&d.members.body, file, d.identifier.0),
                        includes: Vec::new(),
                        unresolved_includes: Vec::new(),
                        namespace: false,
                        factory: LegacyFactoryFunction(&d.attributes, file, d.identifier.0),
                    });
                }
                Definition::Namespace(d) => {
                    let ext = Ext(&d.attributes, Position::Interface, file, d.identifier.0);
                    model.interfaces.push(Interface {
                        name: d.identifier.0.into(),
                        file: file.into(),
                        inherits: None,
                        ext,
                        members: NamespaceMembers(&d.members.body, file, d.identifier.0),
                        includes: Vec::new(),
                        unresolved_includes: Vec::new(),
                        namespace: true,
                        factory: None,
                    });
                }
                Definition::PartialInterface(d) => {
                    let ext = Ext(&d.attributes, Position::Interface, file, d.identifier.0);
                    partial_interfaces.push((
                        d.identifier.0.to_string(),
                        file.to_string(),
                        ext,
                        InterfaceMembers(&d.members.body, file, d.identifier.0),
                    ));
                }
                Definition::InterfaceMixin(d) => {
                    let ext = Ext(&d.attributes, Position::Interface, file, d.identifier.0);
                    model.mixins.push(Mixin {
                        name: d.identifier.0.into(),
                        file: file.into(),
                        ext,
                        members: MixinMembers(&d.members.body, file, d.identifier.0),
                    });
                }
                Definition::PartialInterfaceMixin(d) => {
                    Ext(&d.attributes, Position::Interface, file, d.identifier.0);
                    partial_mixins.push((
                        d.identifier.0.to_string(),
                        file.to_string(),
                        MixinMembers(&d.members.body, file, d.identifier.0),
                    ));
                }
                Definition::Dictionary(d) => {
                    let ext = Ext(&d.attributes, Position::Dictionary, file, d.identifier.0);
                    model.dictionaries.push(Dictionary {
                        name: d.identifier.0.into(),
                        file: file.into(),
                        inherits: d.inheritance.map(|i| i.identifier.0.into()),
                        members: DictionaryMembers(&d.members.body, file, d.identifier.0),
                        permissive: Has(&ext, "PermissiveDictionaryConversion"),
                    });
                }
                Definition::PartialDictionary(d) => {
                    Ext(&d.attributes, Position::Dictionary, file, d.identifier.0);
                    partial_dictionaries.push((
                        d.identifier.0.to_string(),
                        DictionaryMembers(&d.members.body, file, d.identifier.0),
                    ));
                }
                Definition::Enum(d) => {
                    Ext(&d.attributes, Position::Enum, file, d.identifier.0);
                    model.enums.push(Enum {
                        name: d.identifier.0.into(),
                        values: d.values.body.list.iter().map(|v| v.value.0.to_string()).collect(),
                    });
                }
                Definition::Callback(d) => {
                    Ext(&d.attributes, Position::Callback, file, d.identifier.0);
                    model.callbacks.push(d.identifier.0.into());
                }
                Definition::CallbackInterface(d) => {
                    Ext(&d.attributes, Position::Callback, file, d.identifier.0);
                    model.callbacks.push(d.identifier.0.into());
                    // Web IDL 2.4: a callback interface has exactly one
                    // regular operation (its constants are not bound).
                    let operations: Vec<&str> = d
                        .members
                        .body
                        .iter()
                        .filter_map(|member| match member {
                            InterfaceMember::Operation(o) => o.identifier.map(|i| i.0),
                            _ => None,
                        })
                        .collect();
                    let [operation] = operations.as_slice() else {
                        panic!(
                            "webidl_codegen: {file}: callback interface {} must declare one operation",
                            d.identifier.0
                        );
                    };
                    model
                        .callback_interfaces
                        .push((d.identifier.0.into(), (*operation).into()));
                    let constants: Vec<Constant> = d
                        .members
                        .body
                        .iter()
                        .filter_map(|member| match member {
                            InterfaceMember::Const(c) => Some(Constant {
                                name: c.identifier.0.into(),
                                ty: ConstTypeOf(&c.const_type),
                                value: ConstLiteral(&c.const_value),
                                ext: Ext(
                                    &c.attributes,
                                    Position::Member,
                                    file,
                                    &format!("{}.{}", d.identifier.0, c.identifier.0),
                                ),
                            }),
                            _ => None,
                        })
                        .collect();
                    if !constants.is_empty() {
                        model
                            .callback_interface_constants
                            .push((d.identifier.0.into(), constants));
                    }
                }
                Definition::Typedef(d) => {
                    Ext(&d.attributes, Position::Typedef, file, d.identifier.0);
                    model.typedefs.push((
                        d.identifier.0.into(),
                        AttributedTypeRef(&d.type_, file, d.identifier.0),
                    ));
                }
                Definition::IncludesStatement(d) => {
                    Ext(&d.attributes, Position::Includes, file, d.lhs_identifier.0);
                    includes.push((
                        d.lhs_identifier.0.to_string(),
                        d.rhs_identifier.0.to_string(),
                        file.to_string(),
                    ));
                }
                Definition::PartialNamespace(d) => panic!(
                    "webidl_codegen: {file}: partial namespace {} is not supported yet",
                    d.identifier.0
                ),
                Definition::Implements(d) => panic!(
                    "webidl_codegen: {file}: obsolete `implements` statement for {}",
                    d.lhs_identifier.0
                ),
            }
        }
    }
    for (name, file, members) in partial_mixins {
        let Some(mixin) = model.mixins.iter_mut().find(|m| m.name == name) else {
            panic!("webidl_codegen: {file}: partial interface mixin {name} has no mixin in this idl/ directory");
        };
        mixin.members.extend(members);
    }
    for (name, file, ext, members) in partial_interfaces {
        let Some(interface) = model.interfaces.iter_mut().find(|i| i.name == name) else {
            panic!("webidl_codegen: {file}: partial interface {name} has no interface in this idl/ directory");
        };
        // Partial-level attributes (RuntimeEnabled, ...) apply to their
        // members in Blink; they carry no dispatch semantics here.
        let _ = ext;
        interface.members.extend(members);
    }
    for (name, members) in partial_dictionaries {
        let Some(dictionary) = model.dictionaries.iter_mut().find(|d| d.name == name) else {
            panic!("webidl_codegen: partial dictionary {name} has no dictionary in this idl/ directory");
        };
        dictionary.members.extend(members);
    }
    for (lhs, rhs, file) in includes {
        let mixin_members = model
            .mixins
            .iter()
            .find(|m| m.name == rhs)
            .map(|m| m.members.clone());
        let Some(interface) = model.interfaces.iter_mut().find(|i| i.name == lhs) else {
            panic!("webidl_codegen: {file}: `{lhs} includes {rhs}` names no interface in this idl/ directory");
        };
        interface.includes.push(rhs.clone());
        match mixin_members {
            Some(members) => interface.members.extend(members),
            None => interface.unresolved_includes.push(rhs),
        }
    }
    for interface in &model.interfaces {
        CheckDuplicateMembers(interface);
    }
    model
}

/// Replace the identifier `void` with `undefined`.
fn NormalizeVoid(text: &str) -> String {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut i = 0;
    while let Some(found) = text[i..].find("void") {
        let at = i + found;
        let end = at + 4;
        if (at == 0 || !word(bytes[at - 1])) && bytes.get(end).is_none_or(|&b| !word(b)) {
            out.push_str(&text[last..at]);
            out.push_str("undefined");
            last = end;
        }
        i = end;
    }
    out.push_str(&text[last..]);
    out
}

fn CheckDuplicateMembers(interface: &Interface) {
    let mut seen: Vec<(&str, bool)> = Vec::new();
    for member in &interface.members {
        let (name, operation) = match member {
            Member::Attribute(a) => (a.name.as_str(), false),
            Member::Operation(o) => (o.name.as_str(), true),
            Member::Constant(c) => (c.name.as_str(), false),
            _ => continue,
        };
        if let Some(&(_, previous)) = seen.iter().find(|(n, _)| *n == name) {
            // Operations may be overloaded; nothing else may share a name.
            if !(previous && operation) {
                panic!(
                    "webidl_codegen: {}: {}.{} is declared twice",
                    interface.file, interface.name, name
                );
            }
        }
        seen.push((name, operation));
    }
}

fn Ext(list: &Option<ExtendedAttributeList<'_>>, position: Position, file: &str, owner: &str) -> Vec<ExtAttr> {
    let lowered = RawExt(list);
    for attribute in &lowered {
        Check(attribute, position, file, owner);
    }
    lowered
}

/// Attributes written before an argument: the grammar attaches
/// `[EnforceRange] long x` to the argument, but type attributes
/// (EnforceRange, Clamp, LegacyNullToEmptyString, ...) apply to its type.
fn ArgumentExt(
    list: &Option<ExtendedAttributeList<'_>>,
    ty: &mut TypeRef,
    file: &str,
    owner: &str,
) -> Vec<ExtAttr> {
    let mut argument = Vec::new();
    for attribute in RawExt(list) {
        let on_type = crate::extended_attributes::Lookup(&attribute.name)
            .is_some_and(|(positions, _)| {
                positions.contains(&Position::Type) && !positions.contains(&Position::Argument)
            });
        if on_type {
            Check(&attribute, Position::Type, file, owner);
            ty.ext.push(attribute);
        } else {
            Check(&attribute, Position::Argument, file, owner);
            argument.push(attribute);
        }
    }
    argument
}

/// The interface's [LegacyFactoryFunction=Name(arguments)] as an operation
/// named `Name` returning the interface.
fn LegacyFactoryFunction(
    list: &Option<ExtendedAttributeList<'_>>,
    file: &str,
    owner: &str,
) -> Option<Operation> {
    list.as_ref()?.body.list.iter().find_map(|attribute| match attribute {
        ExtendedAttribute::NamedArgList(a) if a.lhs_identifier.0 == "LegacyFactoryFunction" => {
            let name = a.rhs_identifier.0;
            let qualified = format!("{owner}.{name}");
            Some(Operation {
                name: name.into(),
                ret: IdlType::Named(owner.into()),
                args: Arguments(&a.args.body.list, file, &qualified),
                is_static: true,
                stringifier: false,
                special: None,
                ext: Vec::new(),
            })
        }
        _ => None,
    })
}

fn RawExt(list: &Option<ExtendedAttributeList<'_>>) -> Vec<ExtAttr> {
    let Some(list) = list else {
        return Vec::new();
    };
    list.body
        .list
        .iter()
        .map(|attribute| match attribute {
            ExtendedAttribute::NoArgs(a) => ExtAttr {
                name: (a.0).0.into(),
                value: ExtValue::None,
            },
            ExtendedAttribute::Ident(a) => ExtAttr {
                name: a.lhs_identifier.0.into(),
                value: ExtValue::Ident(match a.rhs {
                    IdentifierOrString::Identifier(i) if i.0 == "RechromExposedEverywhere" => "*".into(),
                    IdentifierOrString::Identifier(i) => i.0.into(),
                    IdentifierOrString::String(s) => s.0.into(),
                }),
            },
            ExtendedAttribute::IdentList(a) => ExtAttr {
                name: a.identifier.0.into(),
                value: ExtValue::List(a.list.body.list.iter().map(|i| i.0.to_string()).collect()),
            },
            ExtendedAttribute::ArgList(a) => ExtAttr {
                name: a.identifier.0.into(),
                value: ExtValue::Arguments(None),
            },
            ExtendedAttribute::NamedArgList(a) => ExtAttr {
                name: a.lhs_identifier.0.into(),
                value: ExtValue::Arguments(Some(a.rhs_identifier.0.into())),
            },
        })
        .collect()
}

/// A namespace's members (Web IDL 2.6): its regular operations and
/// read-only attributes lower as static members (the namespace object has
/// no prototype; Blink's bind_gen installs them on the namespace object).
fn NamespaceMembers(
    members: &[weedle::namespace::NamespaceMember<'_>],
    file: &str,
    owner: &str,
) -> Vec<Member> {
    use weedle::namespace::NamespaceMember;
    let mut lowered = Vec::new();
    for member in members {
        match member {
            NamespaceMember::Operation(o) => {
                let Some(identifier) = o.identifier else {
                    panic!("webidl_codegen: {file}: unnamed namespace operation on {owner}");
                };
                let name = identifier.0;
                let qualified = format!("{owner}.{name}");
                lowered.push(Member::Operation(Operation {
                    name: name.into(),
                    ret: ReturnTypeOf(&o.return_type, file, &qualified),
                    args: Arguments(&o.args.body.list, file, &qualified),
                    is_static: true,
                    stringifier: false,
                    special: None,
                    ext: Ext(&o.attributes, Position::Member, file, &qualified),
                }));
            }
            NamespaceMember::Attribute(a) => {
                let name = a.identifier.0;
                let qualified = format!("{owner}.{name}");
                lowered.push(Member::Attribute(Attribute {
                    name: name.into(),
                    ty: AttributedTypeRef(&a.type_, file, &qualified),
                    readonly: true,
                    is_static: true,
                    stringifier: false,
                    ext: Ext(&a.attributes, Position::Member, file, &qualified),
                }));
            }
        }
    }
    lowered
}

fn InterfaceMembers(members: &[InterfaceMember<'_>], file: &str, owner: &str) -> Vec<Member> {
    let mut lowered = Vec::new();
    for member in members {
        match member {
            InterfaceMember::Const(c) => {
                let name = c.identifier.0;
                lowered.push(Member::Constant(Constant {
                    name: name.into(),
                    ty: ConstTypeOf(&c.const_type),
                    value: ConstLiteral(&c.const_value),
                    ext: Ext(&c.attributes, Position::Member, file, &format!("{owner}.{name}")),
                }));
            }
            InterfaceMember::Attribute(a) => {
                let name = a.identifier.0;
                let qualified = format!("{owner}.{name}");
                let (is_static, stringifier) = match a.modifier {
                    None => (false, false),
                    Some(StringifierOrInheritOrStatic::Static(_)) => (true, false),
                    Some(StringifierOrInheritOrStatic::Stringifier(_)) => (false, true),
                    // `inherit attribute` (Web IDL 2.5.2: the getter is the
                    // inherited attribute's): Blink installs the derived
                    // interface's own accessor pair (DOMRect.x over
                    // DOMRectReadOnly's), so it lowers as a regular
                    // attribute of this interface.
                    Some(StringifierOrInheritOrStatic::Inherit(_)) => (false, false),
                };
                lowered.push(Member::Attribute(Attribute {
                    name: name.into(),
                    ty: AttributedTypeRef(&a.type_, file, &qualified),
                    readonly: a.readonly.is_some(),
                    is_static,
                    stringifier,
                    ext: Ext(&a.attributes, Position::Member, file, &qualified),
                }));
            }
            InterfaceMember::Constructor(c) => {
                let qualified = format!("{owner}.constructor");
                lowered.push(Member::Constructor(Operation {
                    name: "constructor".into(),
                    ret: IdlType::Named(owner.into()),
                    args: Arguments(&c.args.body.list, file, &qualified),
                    is_static: true,
                    stringifier: false,
                    special: None,
                    ext: Ext(&c.attributes, Position::Member, file, &qualified),
                }));
            }
            InterfaceMember::Operation(o) => {
                // Rechrom adaptation: an unnamed special operation is bound
                // under the name of its implementation and installs no
                // member (`RechromUnnamed`); the host's indexed and named
                // property interceptors call it. The name is its
                // [ImplementedAs] (Blink's DataTransferItemList
                // `[ImplementedAs=item] getter DataTransferItem (unsigned
                // long index)`), else the C++ method Blink's bindings call
                // for an unnamed special (bind_gen's AnonymousIndexedGetter /
                // AnonymousIndexedSetter / AnonymousNamedGetter /
                // AnonymousNamedSetter / AnonymousNamedDeleter, the
                // implementations of css_style_declaration.h and
                // dataset_dom_string_map.h).
                let unnamed_name = if o.identifier.is_none()
                    && matches!(
                        o.special,
                        Some(WSpecial::Getter(_) | WSpecial::Setter(_) | WSpecial::Deleter(_))
                    )
                {
                    let probe =
                        Ext(&o.attributes, Position::Member, file, &format!("{owner}.<special>"));
                    match Find(&probe, "ImplementedAs").map(|a| &a.value) {
                        Some(ExtValue::Ident(name)) => Some(name.clone()),
                        _ => {
                            let arguments =
                                Arguments(&o.args.body.list, file, &format!("{owner}.<special>"));
                            let indexed = arguments.first().is_some_and(|argument| {
                                matches!(argument.ty.ty, IdlType::Integer("unsigned long"))
                            });
                            let kind = if indexed { "Indexed" } else { "Named" };
                            let operation = match o.special {
                                Some(WSpecial::Getter(_)) => "Getter",
                                Some(WSpecial::Setter(_)) => "Setter",
                                _ => "Deleter",
                            };
                            Some(format!("Anonymous{kind}{operation}"))
                        }
                    }
                } else {
                    None
                };
                let identifier_name = match (o.identifier, &unnamed_name) {
                    (Some(identifier), _) => identifier.0.to_owned(),
                    (None, Some(name)) => name.clone(),
                    (None, None) => panic!(
                        "webidl_codegen: {file}: unnamed special operation on {owner} is not supported"
                    ),
                };
                // Web IDL 2.2: a leading underscore escapes a keyword-like
                // identifier (AbortSignal `_any`) and is not part of it.
                let name = identifier_name
                    .strip_prefix('_')
                    .unwrap_or(&identifier_name)
                    .to_owned();
                let name = name.as_str();
                let qualified = format!("{owner}.{name}");
                let special = o.special.map(|special| match special {
                    WSpecial::Getter(_) => Special::Getter,
                    WSpecial::Setter(_) => Special::Setter,
                    WSpecial::Deleter(_) => Special::Deleter,
                    WSpecial::LegacyCaller(_) => {
                        panic!("webidl_codegen: {file}: legacycaller {qualified} is not supported")
                    }
                });
                let (is_static, stringifier) = match o.modifier {
                    None => (false, false),
                    Some(StringifierOrStatic::Static(_)) => (true, false),
                    Some(StringifierOrStatic::Stringifier(_)) => (false, true),
                };
                let mut ext = Ext(&o.attributes, Position::Member, file, &qualified);
                if unnamed_name.is_some() {
                    ext.push(ExtAttr {
                        name: "RechromUnnamed".into(),
                        value: ExtValue::None,
                    });
                }
                lowered.push(Member::Operation(Operation {
                    name: name.into(),
                    ret: ReturnTypeOf(&o.return_type, file, &qualified),
                    args: Arguments(&o.args.body.list, file, &qualified),
                    is_static,
                    stringifier,
                    special,
                    ext,
                }));
            }
            InterfaceMember::Iterable(iterable) => {
                let qualified = format!("{owner}.iterable");
                let (attributes, key, value) = match iterable {
                    IterableInterfaceMember::Single(i) => {
                        (&i.attributes, None, AttributedTypeRef(&i.generics.body, file, &qualified))
                    }
                    IterableInterfaceMember::Double(i) => {
                        let (key, _, value) = &i.generics.body;
                        (
                            &i.attributes,
                            Some(AttributedTypeRef(key, file, &qualified)),
                            AttributedTypeRef(value, file, &qualified),
                        )
                    }
                };
                Ext(attributes, Position::Member, file, &qualified);
                lowered.push(Member::Iterable { key, value });
            }
            InterfaceMember::Stringifier(s) => {
                let ext = Ext(&s.attributes, Position::Member, file, &format!("{owner}.stringifier"));
                lowered.push(Member::Stringifier { raises: Has(&ext, "RaisesException") });
            }
            InterfaceMember::AsyncIterable(_) => {
                panic!("webidl_codegen: {file}: async iterable on {owner} is not supported yet")
            }
            InterfaceMember::Maplike(_) => {
                panic!("webidl_codegen: {file}: maplike on {owner} is not supported yet")
            }
            InterfaceMember::Setlike(_) => {
                panic!("webidl_codegen: {file}: setlike on {owner} is not supported yet")
            }
        }
    }
    lowered
}

fn MixinMembers(members: &[MixinMember<'_>], file: &str, owner: &str) -> Vec<Member> {
    let mut lowered = Vec::new();
    for member in members {
        match member {
            MixinMember::Const(c) => {
                let name = c.identifier.0;
                lowered.push(Member::Constant(Constant {
                    name: name.into(),
                    ty: ConstTypeOf(&c.const_type),
                    value: ConstLiteral(&c.const_value),
                    ext: Ext(&c.attributes, Position::Member, file, &format!("{owner}.{name}")),
                }));
            }
            MixinMember::Attribute(a) => {
                let name = a.identifier.0;
                let qualified = format!("{owner}.{name}");
                lowered.push(Member::Attribute(Attribute {
                    name: name.into(),
                    ty: AttributedTypeRef(&a.type_, file, &qualified),
                    readonly: a.readonly.is_some(),
                    is_static: false,
                    stringifier: a.stringifier.is_some(),
                    ext: Ext(&a.attributes, Position::Member, file, &qualified),
                }));
            }
            MixinMember::Operation(o) => {
                let Some(identifier) = o.identifier else {
                    panic!("webidl_codegen: {file}: unnamed mixin operation on {owner}");
                };
                let name = identifier.0;
                let qualified = format!("{owner}.{name}");
                lowered.push(Member::Operation(Operation {
                    name: name.into(),
                    ret: ReturnTypeOf(&o.return_type, file, &qualified),
                    args: Arguments(&o.args.body.list, file, &qualified),
                    is_static: false,
                    stringifier: o.stringifier.is_some(),
                    special: None,
                    ext: Ext(&o.attributes, Position::Member, file, &qualified),
                }));
            }
            MixinMember::Stringifier(s) => {
                let ext = Ext(&s.attributes, Position::Member, file, &format!("{owner}.stringifier"));
                lowered.push(Member::Stringifier { raises: Has(&ext, "RaisesException") });
            }
        }
    }
    lowered
}

fn DictionaryMembers(
    members: &[weedle::dictionary::DictionaryMember<'_>],
    file: &str,
    owner: &str,
) -> Vec<DictionaryMember> {
    members
        .iter()
        .map(|m| {
            let name = m.identifier.0;
            let qualified = format!("{owner}.{name}");
            let mut ty = TypeRef {
                ty: TypeOf(&m.type_, file, &qualified),
                ext: Vec::new(),
            };
            // As for arguments (ArgumentExt): `[EnforceRange] unsigned long
            // count;` attaches the attribute to the member in the grammar,
            // but type attributes apply to its type (WebIDL §3.3.4).
            let mut ext = Vec::new();
            for attribute in RawExt(&m.attributes) {
                let on_type = crate::extended_attributes::Lookup(&attribute.name)
                    .is_some_and(|(positions, _)| {
                        positions.contains(&Position::Type)
                            && !positions.contains(&Position::DictionaryMember)
                    });
                if on_type {
                    Check(&attribute, Position::Type, file, &qualified);
                    ty.ext.push(attribute);
                } else {
                    Check(&attribute, Position::DictionaryMember, file, &qualified);
                    ext.push(attribute);
                }
            }
            DictionaryMember {
                name: name.into(),
                ty,
                required: m.required.is_some(),
                default: m.default.map(|d| DefaultLiteral(&d.value)),
                ext,
            }
        })
        .collect()
}

fn Arguments(arguments: &[WArgument<'_>], file: &str, owner: &str) -> Vec<Argument> {
    let lowered: Vec<Argument> = arguments
        .iter()
        .map(|argument| match argument {
            WArgument::Single(a) => {
                let name = a.identifier.0;
                let qualified = format!("{owner}({name})");
                let mut ty = AttributedTypeRef(&a.type_, file, &qualified);
                let ext = ArgumentExt(&a.attributes, &mut ty, file, &qualified);
                Argument {
                    name: name.into(),
                    ty,
                    optional: a.optional.is_some(),
                    variadic: false,
                    default: a.default.map(|d| DefaultLiteral(&d.value)),
                    ext,
                }
            }
            WArgument::Variadic(a) => {
                let name = a.identifier.0;
                let qualified = format!("{owner}({name}...)");
                let mut ty = TypeRef {
                    ty: TypeOf(&a.type_, file, &qualified),
                    ext: Vec::new(),
                };
                let ext = ArgumentExt(&a.attributes, &mut ty, file, &qualified);
                Argument {
                    name: name.into(),
                    ty,
                    optional: false,
                    variadic: true,
                    default: None,
                    ext,
                }
            }
        })
        .collect();
    if let Some(position) = lowered.iter().position(|a| a.variadic) {
        assert!(
            position + 1 == lowered.len(),
            "webidl_codegen: {file}: {owner}: a variadic argument must be last"
        );
    }
    lowered
}

fn AttributedTypeRef(ty: &AttributedType<'_>, file: &str, owner: &str) -> TypeRef {
    TypeRef {
        ty: TypeOf(&ty.type_, file, owner),
        ext: Ext(&ty.attributes, Position::Type, file, owner),
    }
}

fn ReturnTypeOf(ty: &ReturnType<'_>, file: &str, owner: &str) -> IdlType {
    match ty {
        ReturnType::Undefined(_) => IdlType::Undefined,
        // Blink's .idl files still spell many return types `void`, which
        // its parser treats as `undefined`
        // (bindings/scripts/web_idl/idl_type.py); weedle2 parses it as an
        // identifier.
        ReturnType::Type(ty) => match TypeOf(ty, file, owner) {
            IdlType::Named(name) if name == "void" => IdlType::Undefined,
            ty => ty,
        },
    }
}

fn Nullable(ty: IdlType, nullable: bool) -> IdlType {
    if nullable {
        IdlType::Nullable(Box::new(ty))
    } else {
        ty
    }
}

fn IntegerName(ty: &IntegerType) -> &'static str {
    match ty {
        IntegerType::LongLong(t) if t.unsigned.is_some() => "unsigned long long",
        IntegerType::LongLong(_) => "long long",
        IntegerType::Long(t) if t.unsigned.is_some() => "unsigned long",
        IntegerType::Long(_) => "long",
        IntegerType::Short(t) if t.unsigned.is_some() => "unsigned short",
        IntegerType::Short(_) => "short",
    }
}

fn FloatOf(ty: &FloatingPointType) -> IdlType {
    match ty {
        FloatingPointType::Float(t) => IdlType::Float {
            double: false,
            unrestricted: t.unrestricted.is_some(),
        },
        FloatingPointType::Double(t) => IdlType::Float {
            double: true,
            unrestricted: t.unrestricted.is_some(),
        },
    }
}

pub(crate) fn TypeOf(ty: &Type<'_>, file: &str, owner: &str) -> IdlType {
    match ty {
        Type::Single(SingleType::Any(_)) => IdlType::Any,
        Type::Single(SingleType::NonAny(ty)) => NonAnyOf(ty, file, owner),
        Type::Union(union) => Nullable(
            IdlType::Union(UnionMembers(&union.type_.body.list, file, owner)),
            union.q_mark.is_some(),
        ),
    }
}

fn UnionMembers(members: &[UnionMemberType<'_>], file: &str, owner: &str) -> Vec<IdlType> {
    members
        .iter()
        .map(|member| match member {
            UnionMemberType::Single(single) => {
                let ext = Ext(&single.attributes, Position::Type, file, owner);
                let ty = NonAnyOf(&single.type_, file, owner);
                if ext.is_empty() {
                    ty
                } else {
                    IdlType::Annotated(Box::new(ty), ext)
                }
            }
            UnionMemberType::Union(inner) => Nullable(
                IdlType::Union(UnionMembers(&inner.type_.body.list, file, owner)),
                inner.q_mark.is_some(),
            ),
        })
        .collect()
}

fn NonAnyOf(ty: &NonAnyType<'_>, file: &str, owner: &str) -> IdlType {
    macro_rules! simple {
        ($t:expr, $value:expr) => {
            Nullable($value, $t.q_mark.is_some())
        };
    }
    match ty {
        NonAnyType::Promise(p) => IdlType::Promise(Box::new(ReturnTypeOf(&p.generics.body, file, owner))),
        NonAnyType::Integer(t) => simple!(t, IdlType::Integer(IntegerName(&t.type_))),
        NonAnyType::FloatingPoint(t) => simple!(t, FloatOf(&t.type_)),
        NonAnyType::Boolean(t) => simple!(t, IdlType::Boolean),
        NonAnyType::Byte(t) => simple!(t, IdlType::Integer("byte")),
        NonAnyType::Octet(t) => simple!(t, IdlType::Integer("octet")),
        NonAnyType::ByteString(t) => simple!(t, IdlType::ByteString),
        NonAnyType::DOMString(t) => simple!(t, IdlType::DOMString),
        NonAnyType::USVString(t) => simple!(t, IdlType::USVString),
        NonAnyType::Sequence(t) => simple!(
            t,
            IdlType::Sequence(Box::new(TypeOf(&t.type_.generics.body, file, owner)))
        ),
        NonAnyType::Object(t) => simple!(t, IdlType::Object),
        NonAnyType::Symbol(t) => simple!(t, IdlType::Symbol),
        NonAnyType::Error(t) => simple!(t, IdlType::Buffer("Error")),
        NonAnyType::ArrayBuffer(t) => simple!(t, IdlType::Buffer("ArrayBuffer")),
        NonAnyType::DataView(t) => simple!(t, IdlType::Buffer("DataView")),
        NonAnyType::Int8Array(t) => simple!(t, IdlType::Buffer("Int8Array")),
        NonAnyType::Int16Array(t) => simple!(t, IdlType::Buffer("Int16Array")),
        NonAnyType::Int32Array(t) => simple!(t, IdlType::Buffer("Int32Array")),
        NonAnyType::Uint8Array(t) => simple!(t, IdlType::Buffer("Uint8Array")),
        NonAnyType::Uint16Array(t) => simple!(t, IdlType::Buffer("Uint16Array")),
        NonAnyType::Uint32Array(t) => simple!(t, IdlType::Buffer("Uint32Array")),
        NonAnyType::Uint8ClampedArray(t) => simple!(t, IdlType::Buffer("Uint8ClampedArray")),
        NonAnyType::Float32Array(t) => simple!(t, IdlType::Buffer("Float32Array")),
        NonAnyType::Float64Array(t) => simple!(t, IdlType::Buffer("Float64Array")),
        NonAnyType::ArrayBufferView(t) => simple!(t, IdlType::Buffer("ArrayBufferView")),
        NonAnyType::BufferSource(t) => simple!(t, IdlType::Buffer("BufferSource")),
        NonAnyType::FrozenArrayType(t) => simple!(
            t,
            IdlType::FrozenArray(Box::new(TypeOf(&t.type_.generics.body, file, owner)))
        ),
        NonAnyType::RecordType(t) => {
            let (key, _, value) = &t.type_.generics.body;
            let key = match **key {
                RecordKeyType::Byte(_) => IdlType::ByteString,
                RecordKeyType::DOM(_) => IdlType::DOMString,
                RecordKeyType::USV(_) => IdlType::USVString,
                RecordKeyType::NonAny(_) => {
                    panic!("webidl_codegen: {file}: {owner}: record keys must be string types")
                }
            };
            simple!(
                t,
                IdlType::Record(Box::new(key), Box::new(TypeOf(value, file, owner)))
            )
        }
        NonAnyType::Identifier(t) => simple!(t, IdlType::Named(t.type_.0.into())),
    }
}

fn ConstTypeOf(ty: &ConstType<'_>) -> IdlType {
    match ty {
        ConstType::Integer(t) => Nullable(IdlType::Integer(IntegerName(&t.type_)), t.q_mark.is_some()),
        ConstType::FloatingPoint(t) => Nullable(FloatOf(&t.type_), t.q_mark.is_some()),
        ConstType::Boolean(t) => Nullable(IdlType::Boolean, t.q_mark.is_some()),
        ConstType::Byte(t) => Nullable(IdlType::Integer("byte"), t.q_mark.is_some()),
        ConstType::Octet(t) => Nullable(IdlType::Integer("octet"), t.q_mark.is_some()),
        ConstType::Identifier(t) => Nullable(IdlType::Named(t.type_.0.into()), t.q_mark.is_some()),
    }
}

fn IntegerValue(literal: &IntegerLit<'_>) -> i64 {
    let (text, radix) = match literal {
        IntegerLit::Dec(d) => (d.0, 10),
        IntegerLit::Hex(h) => (h.0, 16),
        IntegerLit::Oct(o) => (o.0, 8),
    };
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let digits = match radix {
        16 => &digits[2..],
        8 if digits.len() > 1 => &digits[1..],
        _ => digits,
    };
    let magnitude = i64::from_str_radix(if digits.is_empty() { "0" } else { digits }, radix)
        .unwrap_or_else(|_| panic!("webidl_codegen: integer literal {text} is out of range"));
    if negative {
        -magnitude
    } else {
        magnitude
    }
}

fn FloatValue(literal: &FloatLit<'_>) -> f64 {
    match literal {
        FloatLit::Value(v) => v.0.parse().expect("WebIDL float literal"),
        FloatLit::NegInfinity(_) => f64::NEG_INFINITY,
        FloatLit::Infinity(_) => f64::INFINITY,
        FloatLit::NaN(_) => f64::NAN,
    }
}

fn ConstLiteral(value: &ConstValue<'_>) -> Literal {
    match value {
        ConstValue::Boolean(b) => Literal::Boolean(b.0),
        ConstValue::Float(f) => Literal::Float(FloatValue(f)),
        ConstValue::Integer(i) => Literal::Integer(IntegerValue(i)),
        ConstValue::Null(_) => Literal::Null,
    }
}

fn DefaultLiteral(value: &DefaultValue<'_>) -> Literal {
    match value {
        DefaultValue::Boolean(b) => Literal::Boolean(b.0),
        DefaultValue::EmptyArray(_) => Literal::EmptySequence,
        DefaultValue::EmptyDictionary(_) => Literal::EmptyDictionary,
        DefaultValue::Float(f) => Literal::Float(FloatValue(f)),
        DefaultValue::Integer(i) => Literal::Integer(IntegerValue(i)),
        DefaultValue::Null(_) => Literal::Null,
        DefaultValue::String(s) => Literal::String(s.0.into()),
    }
}
