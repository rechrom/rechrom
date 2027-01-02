//! JavaScript emission: the interface objects and member installation of
//! the bound interfaces (Blink bindings/scripts/bind_gen/interface.py's
//! V8 template installation and the conversion half of its callbacks,
//! platform/bindings/idl_member_installer.cc).
//!
//! The output is spliced into the realm's DOM bootstrap
//! (`webapi_bindings::bootstrap`) and uses that bootstrap's IDL runtime
//! (`idlMember`, `install`, `hasInterface`, `requireInterface` and the
//! `idl*` helpers). Per interface it declares the interface object as a
//! class in the bootstrap's scope (the hand-written remainder extends it),
//! installs constants, attributes (native getters created by the host,
//! setters over the attribute's member function), operations (brand check,
//! argument count, the ECMAScript conversions that may call author code,
//! overload resolution, the member function call and DOMException
//! rethrow) and the constructor, and registers the prototype with the
//! host. Every host call is one member's own native function
//! (`idlMember(interface, index, kind)`, created once at installation:
//! Blink's generated per-member V8 callbacks), called with its receiver
//! first; no member name crosses per call.

use std::fmt::Write as _;

use crate::emit::{Bound, Emitter, Escape, MemberTarget, Required, Wire};
use crate::model::{Argument, ExtAttr, Has, IdentValue, IdlType, Interface, Kind, Member, Model, Operation};

pub(crate) fn EmitPartials(model: &Model, bindings: &[crate::Binding]) -> String {
    let emitter = Emitter { model, bindings: Some(bindings), reflect: false, out: String::new() };
    emitter.CheckBindings();
    let mut out = String::new();
    for binding in bindings {
        let name = binding.interface;
        let interface = model.interfaces.iter().find(|i| i.name == name).unwrap();
        let (operations, _) = Emitter::Groups(interface);
        let _ = writeln!(out, "{{ const P = {name}.prototype;");
        emitter.MembersJS(interface, &operations, true, &[], &mut out);
        let _ = writeln!(out, "}}");
    }
    out
}

pub fn EmitJS(model: &Model, options: &crate::emit::Options) -> String {
    EmitJSWithPartials(model, options, &[])
}

pub(crate) fn EmitJSWithPartials(
    model: &Model,
    options: &crate::emit::Options,
    partials: &[(&str, &[crate::Binding])],
) -> String {
    let emitter = Emitter {
        model,
        bindings: options.bindings.as_deref(),
        reflect: options.reflect,
        out: String::new(),
    };
    let mut out = String::new();
    // Parents first: an interface object extends its parent's.
    let mut done: Vec<&str> = Vec::new();
    let mut pending: Vec<&Interface> = model
        .interfaces
        .iter()
        .filter(|i| emitter.BindingOf(&i.name).is_some())
        .collect();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|interface| {
            let ready = interface.inherits.as_deref().is_none_or(|parent| {
                done.contains(&parent)
                    || !model
                        .interfaces
                        .iter()
                        .any(|i| i.name == parent && emitter.BindingOf(&i.name).is_some())
            });
            if ready {
                emitter.InterfaceJS(interface, partials, &mut out);
                done.push(&interface.name);
            }
            !ready
        });
        assert!(pending.len() < before, "webidl_codegen: inheritance cycle");
    }
    // Web IDL 3.10 legacy callback interface objects (Blink installs one
    // for a callback interface with constants, v8_node_filter.cc): a
    // function object that throws when called, has no prototype property
    // and carries the constants; a global property like an interface
    // object's.
    if options.bindings.is_some() {
        for (name, constants) in &model.callback_interface_constants {
            let q = Quote(name);
            let entries: Vec<String> = constants
                .iter()
                .map(|c| format!("[{}, {}]", Quote(&c.name), ConstantJS(&c.value)))
                .collect();
            let _ = writeln!(
                out,
                "{{
const C = ({{{name}() {{ throw new TypeError('Illegal constructor'); }}}}).{name};
Object.defineProperty(C, 'length', {{value: 0, configurable: true}});
for (const [constant, value] of [{}]) Object.defineProperty(C, constant, {{value, enumerable: true}});
Object.defineProperty(globalThis, {q}, {{value: C, writable: true, configurable: true}});
}}",
                entries.join(", ")
            );
        }
    }
    out
}

/// Where a conversion runs, for Blink's TypeError messages.
struct Site<'a> {
    interface: &'a str,
    member: &'a str,
    constructor: bool,
}

impl Site<'_> {
    fn Prefix(&self) -> String {
        if self.constructor {
            format!("Failed to construct '{}': ", self.interface)
        } else {
            format!("Failed to execute '{}' on '{}': ", self.member, self.interface)
        }
    }
}

fn Quote(text: &str) -> String {
    // escape_default also escapes the quote.
    format!("'{}'", Escape(text))
}

/// Context-free primitive conversions reused by ordinary installers and
/// dictionary readers. Annotated types go through the full ConvertJS path.
fn ScalarConverter(ty: &IdlType, ext: &[ExtAttr]) -> Option<&'static str> {
    if !ext.is_empty() {
        return None;
    }
    match ty {
        IdlType::Boolean => Some("idlBool"),
        IdlType::Float { .. } => Some("idlNumber"),
        IdlType::DOMString | IdlType::USVString | IdlType::ByteString => Some("idlDOMString"),
        _ => None,
    }
}

impl Emitter<'_> {
    // cpp: bind_gen/interface.py:5206-5241. Only an interface declaring
    // an unscopable member gets an own table. Include inherited members
    // in that case so it does not hide the parent's entries.
    fn InstallUnscopablePropertyNames(&self, interface: &Interface, out: &mut String) {
        let mut names = std::collections::BTreeSet::new();
        let mut current = Some(interface);
        while let Some(owner) = current {
            for member in &owner.members {
                match member {
                    Member::Attribute(a) if Has(&a.ext, "Unscopable") => names.insert(&a.name),
                    Member::Operation(o) if Has(&o.ext, "Unscopable") => names.insert(&o.name),
                    _ => continue,
                };
            }
            if names.is_empty() {
                return;
            }
            current = owner.inherits.as_ref().and_then(|parent| {
                self.model.interfaces.iter().find(|i| &i.name == parent)
            });
        }

        // cpp: bindings/core/v8/generated_code_helper.cc:351-380. Each
        // entry is an ordinary data property on a null-prototype object.
        let _ = writeln!(out, "const unscopables = Object.create(null);");
        for name in names {
            let _ = writeln!(out, "unscopables[{}] = true;", Quote(name));
        }
        let _ = writeln!(out, "Object.defineProperty(P, Symbol.unscopables, {{value: unscopables, configurable: true}});");
    }

    fn InterfaceJS(&self, interface: &Interface, partials: &[(&str, &[crate::Binding])], out: &mut String) {
        let name = &interface.name;
        let q = Quote(name);
        let (operations, constructors) = Self::Groups(interface);
        let constructor_bound = self.MemberBound(name, "constructor").is_some() && !constructors.is_empty();
        if interface.namespace {
            // A namespace (Web IDL 3.13; Blink installs it as an ordinary
            // object, bind_gen namespace.py): its operations and attributes
            // are static members of the namespace object.
            let _ = writeln!(
                out,
                "// IDL namespace {name} ({})\nconst {name} = {{}};\nidlNamespace({name}, {q});\n{{",
                interface.file
            );
            self.StaticMembersJS(interface, &operations, out);
            let _ = writeln!(out, "}}");
            return;
        }
        let extends = interface
            .inherits
            .as_ref()
            .map_or(String::new(), |parent| format!(" extends {parent}"));
        let length;
        if constructor_bound {
            let installed = self.Installed(&constructors);
            length = installed.iter().map(|o| Required(&o.args)).min().unwrap_or(0);
            let max = installed.iter().map(|o| o.args.len()).max().unwrap_or(0);
            let site = Site {
                interface: name,
                member: "constructor",
                constructor: true,
            };
            // The constructor's member function (Blink's generated
            // ConstructorCallback): one native function, called with the
            // global object as its receiver.
            let _ = writeln!(
                out,
                "const {name}$construct = idlMember({q}, {}, IDL_CONSTRUCTOR);",
                Self::MemberIndex(interface, MemberTarget::Constructor)
            );
            let _ = writeln!(
                out,
                "class {name}{extends} {{\n  constructor({}) {{",
                Params(max)
            );
            let context = Quote(&site.Prefix());
            let call = |wire: &str| {
                format!(
                    "const object = idlRaise({name}$construct(globalThis{wire}), {context});\n    if (new.target !== {name}) Object.setPrototypeOf(object, new.target.prototype);\n    return object;"
                )
            };
            self.OperationBodyJS(&installed, &site, &call, out);
            let _ = writeln!(out, "  }}\n}}");
        } else if constructors.iter().any(|c| Has(&c.ext, "HTMLConstructor")) {
            // [HTMLConstructor] (html.spec "HTML element constructors";
            // Blink V8HTMLConstructor::HtmlConstructor): the bootstrap's
            // constructHTMLElement upgrades the element the custom element
            // construction stack names, checked against this interface's
            // local name.
            length = 0;
            let _ = writeln!(
                out,
                "class {name}{extends} {{\n  constructor() {{ return constructHTMLElement(new.target, {name}, {}); }}\n}}",
                Quote(&HTMLConstructorLocalName(name))
            );
        } else {
            length = 0;
            let _ = writeln!(
                out,
                "class {name}{extends} {{\n  constructor() {{ throw new TypeError('Illegal constructor'); }}\n}}"
            );
        }
        // An interface behind a disabled runtime feature keeps its place in
        // the prototype chain but has no global property.
        let global = !Has(&interface.ext, "LegacyNoInterfaceObject") && !Has(&interface.ext, "RuntimeEnabled");
        let _ = writeln!(out, "idlInterface({name}, {q}, {length}, {global});");
        // [LegacyWindowAlias=Name] / [LegacyWindowAlias=(A, B)] (Web IDL
        // 3.7 "legacy window alias"; DOMMatrix's WebKitCSSMatrix): each
        // alias is a property of the Window whose value is the interface
        // object, writable, configurable and not enumerable, as the
        // interface's own global property.
        if global {
            let aliases = match crate::model::Find(&interface.ext, "LegacyWindowAlias").map(|a| &a.value) {
                Some(crate::model::ExtValue::Ident(alias)) => vec![alias.clone()],
                Some(crate::model::ExtValue::List(aliases)) => aliases.clone(),
                _ => Vec::new(),
            };
            for alias in aliases {
                let _ = writeln!(
                    out,
                    "Object.defineProperty(globalThis, {}, {{value: {name}, writable: true, configurable: true}});",
                    Quote(&alias)
                );
            }
        }
        // Web IDL 3.14.1: the DOMException prototype object's [[Prototype]]
        // is %Error.prototype% (Blink's V8DOMException template inherits
        // the Error prototype).
        if name == "DOMException" {
            let _ = writeln!(out, "Object.setPrototypeOf({name}.prototype, Error.prototype);");
        }
        // [LegacyFactoryFunction=Name(...)] (Web IDL 3.7.2; Blink
        // V8<Interface>::InstallLegacyFactoryFunction): a constructor-only
        // global function whose `prototype` is this interface's prototype
        // object (writable, enumerable and configurable false); its call
        // is the interface's legacy factory member function.
        if let Some(factory) = interface
            .factory
            .as_ref()
            .filter(|f| self.MemberBound(name, &f.name).is_some())
        {
            let function = &factory.name;
            let fq = Quote(function);
            let site = Site {
                interface: function,
                member: "constructor",
                constructor: true,
            };
            let _ = writeln!(
                out,
                "{{\nconst FM = idlMember({q}, 0, IDL_FACTORY);\nconst F = function {function}({}) {{\n  if (new.target === undefined) throw new TypeError(\"Failed to construct '{function}': Please use the 'new' operator, this DOM object constructor cannot be called as a function.\");",
                Params(factory.args.len())
            );
            let context = Quote(&site.Prefix());
            let call = |wire: &str| {
                format!(
                    "const object = idlRaise(FM(globalThis{wire}), {context});\n    if (new.target !== F) Object.setPrototypeOf(object, new.target.prototype);\n    return object;"
                )
            };
            self.OperationBodyJS(&[factory], &site, &call, out);
            let _ = writeln!(
                out,
                "}};\nObject.defineProperty(F, 'length', {{value: {}, configurable: true}});\nObject.defineProperty(F, 'prototype', {{value: {name}.prototype, writable: false, enumerable: false, configurable: false}});\nObject.defineProperty(globalThis, {fq}, {{value: F, writable: true, configurable: true}});\n}}",
                Required(&factory.args)
            );
        }
        let _ = writeln!(out, "{{\nconst P = {name}.prototype;");
        // [Global] (Web IDL 3.7.1, 3.7.6, 3.7.7; Blink installs a global
        // interface's members on its instance template): the realm global
        // object is the interface's one instance. Its [[Prototype]] is the
        // interface prototype object, and the regular attributes and
        // operations are its own properties, so `this` is the global (an
        // undefined or null receiver also selects it).
        let is_global = Has(&interface.ext, "Global");
        if is_global {
            let _ = writeln!(out, "Object.setPrototypeOf(globalThis, P);");
        }
        let constants: Vec<String> = interface
            .members
            .iter()
            .filter_map(|m| match m {
                Member::Constant(c) => Some(format!("[{}, {}]", Quote(&c.name), ConstantJS(&c.value))),
                _ => None,
            })
            .collect();
        if !constants.is_empty() {
            let _ = writeln!(out, "idlConstants({name}, [{}]);", constants.join(", "));
        }
        self.MembersJS(interface, &operations, false, partials, out);
        self.InstallUnscopablePropertyNames(interface, out);
        let has_stringifier = interface.members.iter().any(|m| match m {
            Member::Stringifier { .. } => true,
            Member::Attribute(a) => a.stringifier,
            _ => false,
        });
        if has_stringifier && self.MemberBound(name, "toString").is_some() {
            // A [RaisesException] `stringifier;` (DOMMatrixReadOnly's
            // InvalidStateError) rethrows the implementation's DOMException.
            let raises = interface
                .members
                .iter()
                .any(|m| matches!(m, Member::Stringifier { raises: true }));
            let call = if raises {
                format!("idlRaise(M(this), {})", Quote(&format!("Failed to execute 'toString' on '{name}': ")))
            } else {
                "M(this)".to_string()
            };
            let _ = writeln!(
                out,
                "{{ const M = idlMember({q}, 0, IDL_STRINGIFIER);\nidlOperation(P, 'toString', 0, {{invoke() {{\n    requireInterface(this, {q});\n    return {call};\n}}}}.invoke, false); }}"
            );
        }
        // Web IDL 3.7.9 iterable declarations: a value iterator over an
        // indexed getter uses %Array.prototype%'s methods; any other
        // iterable gets entries / keys / values / forEach / @@iterator and a
        // "<Name> Iterator" prototype whose next() asks the native for the
        // item at its index (`__idlIterate`).
        let iterable = interface.members.iter().find_map(|m| match m {
            Member::Iterable { key, .. } => Some(key.is_some()),
            _ => None,
        });
        // An interface that supports indexed properties (an indexed
        // property getter) has @@iterator = %Array.prototype.values% even
        // without an iterable declaration (Web IDL 3.7.10; Blink's
        // interface template installs it for DOMRectList, NodeList, ...).
        let indexed_getter = interface.members.iter().find_map(|m| match m {
            Member::Operation(o) if o.special == Some(crate::model::Special::Getter)
                && o.args.first().is_some_and(|a| matches!(self.Unalias(&a.ty.ty), IdlType::Integer(_))) =>
            {
                Some(o.name.as_str())
            }
            _ => None,
        });
        // HTMLAllCollection's indexed getter is anonymous and handled by
        // the property interceptor. Its public item() also accepts names.
        if iterable.is_none() && indexed_getter.is_some_and(|n| {
            self.MemberBound(name, n).is_some()
                || (n == "AnonymousIndexedGetter" && self.MemberBound(name, "item").is_some())
        }) {
            let _ = writeln!(
                out,
                "Object.defineProperty(P, Symbol.iterator, {{value: Array.prototype.values, writable: true, configurable: true}});"
            );
        }
        if let Some(pair) = iterable {
            if self.MemberBound(name, "iterable").is_some() {
                let indexed = interface.members.iter().any(|m| {
                    matches!(m, Member::Operation(o) if o.special == Some(crate::model::Special::Getter)
                        && o.args.first().is_some_and(|a| matches!(self.Unalias(&a.ty.ty), IdlType::Integer(_))))
                });
                if !pair && indexed {
                    let _ = writeln!(out, "idlArrayIterable(P);");
                } else {
                    let _ = writeln!(out, "idlIterable(P, {q}, {pair});");
                }
            }
        }
        // Register the complete instance template before deriving another
        // interface from this one (bind_gen/interface.py:4469-4474).
        let _ = writeln!(out, "idlInstallInterface({q}, P);\n}}");
    }

    fn MembersJS(
        &self,
        interface: &Interface,
        operations: &[(String, Vec<&Operation>)],
        partial: bool,
        deferred: &[(&str, &[crate::Binding])],
        out: &mut String,
    ) {
        let name = &interface.name;
        let q = Quote(name);
        let is_global = Has(&interface.ext, "Global");
        let receiver_check = |out: &mut String| {
            if is_global {
                let _ = writeln!(out, "  idlGlobalReceiver(this);");
            } else {
                let _ = writeln!(out, "  requireInterface(this, {q});");
            }
        };
        let deferred_member = |member: &str| deferred.iter().any(|(_, group)| {
            group.iter().any(|b| b.interface == name
                && (b.native.contains(&member) || b.host.contains(&member)))
        });
        let member_target = if is_global { "globalThis" } else { "P" };
        // Flush before every custom installer so own-property enumeration
        // and partial-interface boundaries retain their original order.
        let mut attributes = Vec::<String>::new();
        let flush = |out: &mut String, entries: &mut Vec<String>| {
            if !entries.is_empty() {
                let _ = writeln!(out, "idlAttributes({member_target},{q},[{}],{is_global});", entries.join(","));
                entries.clear();
            }
        };
        for member in &interface.members {
            let Member::Attribute(attribute) = member else {
                continue;
            };
            if deferred_member(&attribute.name) {
                continue;
            }
            if Self::IsEventHandler(attribute) {
                // Blink's event handler IDL attributes (bind_gen
                // attribute.py, `is_event_handler`): the receiver's
                // attribute event listener for the name minus `on`, through
                // the attribute's two member functions.
                let install = if partial {
                    self.MemberBound(name, &attribute.name).is_some()
                } else {
                    self.EventHandlerBound(name, attribute)
                };
                if install {
                    let index = Self::MemberIndex(interface, MemberTarget::Attribute(&attribute.name));
                    let lenient = Has(&attribute.ext, "LegacyLenientThis");
                    attributes.push(format!("[{},{index},{lenient}]", Quote(&attribute.name)));
                }
                continue;
            }
            if self.MemberBound(name, &attribute.name).is_none() {
                continue;
            }
            // The attribute's index in the registration entry: its member
            // functions' (`idlMember`).
            let index = Self::MemberIndex(interface, MemberTarget::Attribute(&attribute.name));
            // Blink bind_gen/observable_array.py. The owner gets one
            // observable array per attribute. Its entries may belong to a
            // different bindings area, so use the runtime interface brand.
            if Has(&attribute.ty.ext, "RechromObservableArray") {
                let IdlType::Sequence(item) = &attribute.ty.ty else { unreachable!() };
                let IdlType::Named(element) = self.Unalias(item) else {
                    panic!("webidl_codegen: expected an observable array of interfaces");
                };
                assert!(!attribute.is_static && !attribute.readonly && !is_global);
                flush(out, &mut attributes);
                let _ = writeln!(
                    out,
                    "idlObservableArrayAttribute({member_target}, {q}, {}, {index}, {});",
                    Quote(&attribute.name),
                    Quote(element),
                );
                continue;
            }
            // A static attribute (Web IDL 3.7.6) is an accessor of the
            // interface object; its getter is a static member function, like
            // a static operation's. A FrozenArray value is frozen, and a
            // [SameObject] one is returned again on later reads (Blink
            // caches it per world).
            if attribute.is_static {
                flush(out, &mut attributes);
                let member_q = Quote(&attribute.name);
                let mut value = "M(globalThis)".to_string();
                if crate::emit::RaisesOn(&attribute.ext, "Getter") {
                    value = format!(
                        "idlRaise({value}, {})",
                        Quote(&format!(
                            "Failed to read the '{}' property from '{name}': ",
                            attribute.name
                        ))
                    );
                }
                if matches!(self.Unalias(&attribute.ty.ty), IdlType::FrozenArray(_)) {
                    value = format!("Object.freeze({value})");
                }
                let body = if Has(&attribute.ext, "SameObject") {
                    format!("let cache; Object.defineProperty({name}, {member_q}, {{get: function() {{ return cache ??= {value}; }}, enumerable: true, configurable: true}});")
                } else {
                    format!("Object.defineProperty({name}, {member_q}, {{get: function() {{ return {value}; }}, enumerable: true, configurable: true}});")
                };
                let _ = writeln!(out, "{{ const M = idlMember({q}, {index}, IDL_STATIC); {body} }}");
                continue;
            }
            let member_q = Quote(&attribute.name);
            let lenient = Has(&attribute.ext, "LegacyLenientThis");
            let unforgeable = Has(&attribute.ext, "LegacyUnforgeable");
            let element_array = matches!(
                self.Unalias(&attribute.ty.ty),
                IdlType::Nullable(inner) if matches!(
                    self.Unalias(inner),
                    IdlType::FrozenArray(item) if matches!(self.Unalias(item), IdlType::Named(n) if n == "Element")
                )
            );
            let ordinary = !is_global && !lenient && !unforgeable && !element_array;
            let mut check = String::new();
            receiver_check(&mut check);
            let this = if is_global { "globalThis" } else { "this" };
            // Whether the setter calls the attribute's setter member
            // function `S` (Blink's generated AttributeSetCallback).
            let mut setter_member = false;
            let setter = if let Some(forward) = IdentValue(&attribute.ext, "PutForwards") {
                format!(
                    "function(value) {{\n{check}  const target = {this}[{member_q}];\n  if (target === null || (typeof target !== 'object' && typeof target !== 'function')) throw new TypeError('Illegal invocation');\n  Reflect.set(target, {}, value);\n}}",
                    Quote(&forward)
                )
            } else if Has(&attribute.ext, "Replaceable") {
                format!(
                    "function(value) {{\n{check}  Object.defineProperty({this}, {member_q}, {{value, writable:true, enumerable:true, configurable:true}});\n}}"
                )
            } else if attribute.readonly {
                if ordinary {
                    attributes.push(member_q);
                    continue;
                }
                "undefined".into()
            } else {
                let site = Site {
                    interface: name,
                    member: &attribute.name,
                    constructor: false,
                };
                let prefix = format!(
                    "Failed to set the '{}' property on '{}': The provided value",
                    attribute.name, name
                );
                let (mut statements, value) = self.ConvertJS(&attribute.ty.ty, &attribute.ty.ext, "value", &prefix, &site);
                let check = if is_global {
                    "idlGlobalReceiver(this);".to_string()
                } else if lenient {
                    format!("if (!hasInterface(this, {q})) return;")
                } else {
                    format!("requireInterface(this, {q});")
                };
                // A sequence-typed attribute crosses as its length,
                // then the [CEReactions] flag, then the converted elements,
                // as an operation's last sequence argument does.
                let sequence_item = match self.Unalias(&attribute.ty.ty) {
                    IdlType::FrozenArray(item) | IdlType::Sequence(item) => Some(item.clone()),
                    _ => None,
                };
                // A nullable sequence-typed attribute (FrozenArray<T>?, such
                // as ariaLabelledByElements): null / undefined cross as null,
                // any other value runs the sequence conversion (Web IDL
                // 3.2.27: @@iterator, each element converted) and crosses
                // as the converted array the generated dispatch reads.
                let nullable_sequence_item = match self.Unalias(&attribute.ty.ty) {
                    IdlType::Nullable(inner) if !self.IsStructured(inner) => match self.Unalias(inner) {
                        IdlType::FrozenArray(item) | IdlType::Sequence(item) => Some(item.clone()),
                        _ => None,
                    },
                    _ => None,
                };
                if ordinary && statements.is_empty() && sequence_item.is_none() && nullable_sequence_item.is_none() {
                    let reactions = Has(&attribute.ext, "CEReactions");
                    let raises = crate::emit::RaisesOn(&attribute.ext, "Setter");
                    let convert = ScalarConverter(&attribute.ty.ty, &attribute.ty.ext)
                        .map_or_else(|| format!("value=>{value}"), str::to_owned);
                    attributes.push(format!("[{member_q},{index},{convert},{reactions},{raises}]"));
                    continue;
                }
                let call = if let Some(item) = nullable_sequence_item {
                    // An interface element that fails its brand check throws
                    // NativeValueTraits' ExceptionMessages::
                    // FailedToConvertJSValue ("Failed to convert value to
                    // 'T'.") after the setter's context.
                    let (inner, converted) = match self.Unalias(&item) {
                        IdlType::Named(item_name)
                            if matches!(self.model.Lookup(item_name), Kind::Interface(_)) =>
                        {
                            (
                                String::new(),
                                format!(
                                    "idlInterfaceValue(v, {}, {})",
                                    Quote(item_name),
                                    Quote(&format!(
                                        "Failed to set the '{}' property on '{}': Failed to convert value to '{item_name}'.",
                                        attribute.name, name
                                    ))
                                ),
                            )
                        }
                        _ => self.ConvertJS(&item, &[], "v", &prefix, &site),
                    };
                    statements = format!(
                        "  const items = value == null ? null : idlSequence(value, v => {{\n{inner}    return {converted}; }}, {});\n",
                        Quote(&format!("{prefix} cannot be converted to a sequence."))
                    );
                    let ce = Has(&attribute.ext, "CEReactions");
                    format!("(items === null ? S({this}, null, {ce}) : S({this}, items.length, {ce}, ...items))")
                } else if let Some(item) = sequence_item {
                    let (inner, converted) = self.ConvertJS(&item, &[], "v", &prefix, &site);
                    statements.push_str(&format!(
                        "  const items = idlSequence(value, v => {{\n{inner}    return {converted}; }}, {});\n",
                        Quote(&format!("{prefix} cannot be converted to a sequence."))
                    ));
                    format!(
                        "S({this}, items.length, {}, ...items)",
                        Has(&attribute.ext, "CEReactions")
                    )
                } else {
                    format!("S({this}, {value}, {})", Has(&attribute.ext, "CEReactions"))
                };
                let call = if crate::emit::RaisesOn(&attribute.ext, "Setter") {
                    format!(
                        "idlRaise({call}, {})",
                        Quote(&format!(
                            "Failed to set the '{}' property on '{}': ",
                            attribute.name, name
                        ))
                    )
                } else {
                    call
                };
                setter_member = true;
                format!("function(value) {{\n  {check}\n{statements}  {call};\n}}")
            };
            // A FrozenArray<Element>? attribute is an element-array
            // reflection (Element::GetElementArrayAttribute): its getter
            // keeps the cached frozen array while the elements are unchanged.
            flush(out, &mut attributes);
            let installer = if element_array { "idlElementArrayAttribute" } else { "idlAttribute" };
            if setter_member {
                let _ = writeln!(
                    out,
                    "{{ const S = idlMember({q}, {index}, IDL_SETTER);\n{installer}({member_target}, {q}, {member_q}, {lenient}, {setter}, {unforgeable}); }}"
                );
            } else {
                let _ = writeln!(
                    out,
                    "{installer}({member_target}, {q}, {member_q}, {lenient}, {setter}, {unforgeable});"
                );
            }
        }
        flush(out, &mut attributes);
        for (op_name, group) in operations {
            if deferred_member(op_name) || self.MemberBound(name, op_name).is_none() {
                continue;
            }
            // An unnamed indexed getter (model.rs `RechromUnnamed`) has no
            // operation of its own; the host's indexed reads call it.
            if group.iter().all(|o| Has(&o.ext, "RechromUnnamed")) {
                continue;
            }
            let installed = self.Installed(group);
            let is_static = installed[0].is_static;
            let length = installed.iter().map(|o| Required(&o.args)).min().unwrap_or(0);
            let max = installed.iter().map(|o| o.args.len()).max().unwrap_or(0);
            let site = Site {
                interface: name,
                member: op_name,
                constructor: false,
            };
            // A promise-returning operation's implementation may raise; the
            // PromiseBody turns the raised DOMException into a rejection.
            let raises = installed
                .iter()
                .any(|o| Has(&o.ext, "RaisesException") || matches!(o.ret, IdlType::Promise(_)));
            let op_q = Quote(op_name);
            // The operation's member function `M` (Blink's generated
            // OperationCallback), called with its receiver first. A static
            // operation has no platform object receiver (Blink installs it
            // on the interface object's template): its member function is
            // a static one, called with the global object.
            let index = Self::MemberIndex(interface, MemberTarget::Operation(op_name, is_static));
            let kind = if is_static { "IDL_STATIC" } else { "IDL_OPERATION" };
            // bind_gen/interface.py:413-435. A native Window operation runs
            // on its Web IDL receiver, even when borrowed from another realm.
            let window_operation = is_global && !is_static && name == "Window"
                && matches!(self.MemberBound(name, op_name), Some(Bound::Native));
            // Window inherits EventTarget. Its methods accept a WindowProxy
            // as well as ordinary native EventTarget wrappers.
            let event_target_operation = !is_static && name == "EventTarget";
            let callee = if window_operation || event_target_operation {
                "M(receiver"
            } else if is_static || is_global {
                "M(globalThis"
            } else {
                "M(this"
            };
            // A typed-array return value (TextEncoder.encode's Uint8Array)
            // crosses as its bytes (`HostValue::Bytes`, an ArrayBuffer);
            // the wrapper returns the declared view over that buffer, as
            // Blink's ToV8 of a NotShared<DOMUint8Array> does.
            let view = match &installed[0].ret {
                IdlType::Buffer(name)
                    if crate::emit::SpanElement(name).is_some()
                        && !Has(&installed[0].ext, "ViewReference") =>
                {
                    Some(*name)
                }
                _ => None,
            };
            // Only the ordinary OperationCallback wire can use the
            // shared installer. Reuse ConvertJS, including its exception
            // context and extended attributes, for each argument.
            let op = installed[0];
            if !is_global && !is_static && !event_target_operation && installed.len() == 1 && max <= 2
                && view.is_none() && !Has(&op.ext, "LegacyUnforgeable")
                && !matches!(op.ret, IdlType::Promise(_))
            {
                if let Some(converters) = self.MethodConverters(op, &site) {
                    let _ = writeln!(out, "idlMethod(P,{q},{op_q},{index},{length},{raises}{converters});");
                    continue;
                }
            }
            let context = Quote(&site.Prefix());
            let call = |wire: &str| {
                let call = format!("{callee}{wire})");
                let call = if raises { format!("idlRaise({call}, {context})") } else { call };
                match view {
                    Some(view) => format!("return new {view}({call});"),
                    None => format!("return {call};"),
                }
            };
            let mut body = String::new();
            if window_operation {
                body.push_str("    const receiver = idlWindowOperationReceiver(this);\n");
            } else if event_target_operation {
                body.push_str("    const receiver = idlEventTargetReceiver(this);\n");
            } else if !is_static {
                body.push_str("  ");
                receiver_check(&mut body);
            }
            self.OperationBodyJS(&installed, &site, &call, &mut body);
            let body = PromiseBody(matches!(installed[0].ret, IdlType::Promise(_)), body);
            let target = if is_static { name.as_str() } else { member_target };
            let _ = writeln!(
                out,
                "{{ const M = idlMember({q}, {index}, {kind});\nidlOperation({target}, {op_q}, {length}, {{invoke({}) {{\n{body}}}}}.invoke, {}); }}",
                Params(max),
                installed.iter().any(|o| Has(&o.ext, "LegacyUnforgeable"))
            );
        }
    }

    fn MethodConverters(&self, op: &Operation, site: &Site<'_>) -> Option<String> {
        let mut converters = String::new();
        for (i, argument) in op.args.iter().enumerate() {
            if argument.variadic || !matches!(self.WireAt(&op.args, i), Wire::Plain) {
                return None;
            }
            let prefix = format!("{}parameter {}", site.Prefix(), i + 1);
            let mut ext = argument.ty.ext.clone();
            ext.extend(op.ext.iter().filter(|e| e.name == "ViewReference").cloned());
            if !argument.optional {
                if let Some(convert) = ScalarConverter(&argument.ty.ty, &ext) {
                    let _ = write!(converters, ",{convert}");
                    continue;
                }
            }
            let (inner, value) = self.ConvertJS(&argument.ty.ty, &ext, "v", &prefix, site);
            if !inner.is_empty() {
                return None;
            }
            converters.push_str(",v=>");
            if argument.optional {
                converters.push_str("v===undefined?undefined:");
            }
            converters.push_str(&value);
        }
        Some(converters)
    }

    /// The bound operations of namespace `interface` (Web IDL 3.13.1:
    /// writable, enumerable, configurable properties of the namespace
    /// object): each calls its static member function, like a static
    /// operation.
    fn StaticMembersJS(&self, interface: &Interface, operations: &[(String, Vec<&Operation>)], out: &mut String) {
        let name = &interface.name;
        let q = Quote(name);
        for member in &interface.members {
            if let Member::Attribute(attribute) = member {
                assert!(
                    self.MemberBound(name, &attribute.name).is_none(),
                    "webidl_codegen: namespace attribute {name}.{} is not supported",
                    attribute.name
                );
            }
        }
        for (op_name, group) in operations {
            if self.MemberBound(name, op_name).is_none() {
                continue;
            }
            let installed = self.Installed(group);
            let length = installed.iter().map(|o| Required(&o.args)).min().unwrap_or(0);
            let max = installed.iter().map(|o| o.args.len()).max().unwrap_or(0);
            let site = Site {
                interface: name,
                member: op_name,
                constructor: false,
            };
            // A promise-returning operation's implementation may raise; the
            // PromiseBody turns the raised DOMException into a rejection.
            let raises = installed
                .iter()
                .any(|o| Has(&o.ext, "RaisesException") || matches!(o.ret, IdlType::Promise(_)));
            let index = Self::MemberIndex(interface, MemberTarget::Operation(op_name, group[0].is_static));
            let context = Quote(&site.Prefix());
            let call = |wire: &str| {
                let call = format!("M(globalThis{wire})");
                let call = if raises { format!("idlRaise({call}, {context})") } else { call };
                format!("return {call};")
            };
            let mut body = String::new();
            self.OperationBodyJS(&installed, &site, &call, &mut body);
            let body = PromiseBody(matches!(installed[0].ret, IdlType::Promise(_)), body);
            let _ = writeln!(
                out,
                "{{ const M = idlMember({q}, {index}, IDL_STATIC);\nidlOperation({name}, {}, {length}, {{invoke({}) {{\n{body}}}}}.invoke, false); }}",
                Quote(op_name),
                Params(max)
            );
        }
    }

    /// The statements of an operation or constructor body after the brand
    /// check: argument count, overload resolution, conversions and the host
    /// call built by `call` from the wire argument list (", a, b").
    fn OperationBodyJS(
        &self,
        group: &[&Operation],
        site: &Site<'_>,
        call: &dyn Fn(&str) -> String,
        out: &mut String,
    ) {
        let required = group.iter().map(|o| Required(&o.args)).min().unwrap_or(0);
        if required > 0 {
            let _ = writeln!(
                out,
                "    idlArity(arguments.length, {required}, {});",
                Quote(&site.Prefix())
            );
        }
        if group.len() == 1 {
            let (statements, wire) = self.ArgumentsJS(group[0], site);
            out.push_str(&statements);
            let _ = writeln!(out, "    {}", call(&wire));
            return;
        }
        // Web IDL overload resolution (3.7.7): the effective argument count
        // selects the candidates; a distinguishing argument's type selects
        // among them.
        let max = group.iter().map(|o| o.args.len()).max().unwrap_or(0);
        let _ = writeln!(out, "    const count = Math.min(arguments.length, {max});\n    let index = -1;");
        for count in 0..=max {
            let candidates: Vec<usize> = group
                .iter()
                .enumerate()
                .filter(|(_, o)| crate::emit::Accepts(o, count))
                .map(|(i, _)| i)
                .collect();
            if candidates.is_empty() {
                continue;
            }
            if candidates.len() == 1 {
                let _ = writeln!(out, "    if (count === {count}) index = {};", candidates[0]);
                continue;
            }
            let distinguishing = (0..count)
                .find(|&d| {
                    let first = group[candidates[0]].args.get(d).map(|a| &a.ty.ty);
                    candidates
                        .iter()
                        .any(|&c| group[c].args.get(d).map(|a| &a.ty.ty) != first)
                })
                .unwrap_or(0);
            let value = format!("arguments[{distinguishing}]");
            let mut tests: Vec<(u8, String, usize)> = Vec::new();
            for &candidate in &candidates {
                let ty = group[candidate].args.get(distinguishing).map(|a| &a.ty.ty);
                let (rank, test) = match ty {
                    Some(ty) => self.TypeTestJS(ty, &value),
                    None => (9, "true".into()),
                };
                tests.push((rank, test, candidate));
            }
            tests.sort_by_key(|(rank, _, _)| *rank);
            let chain: Vec<String> = tests
                .iter()
                .map(|(_, test, candidate)| format!("if ({test}) index = {candidate};"))
                .collect();
            let _ = writeln!(out, "    if (count === {count}) {{ {} }}", chain.join(" else "));
        }
        let _ = writeln!(
            out,
            "    switch (index) {{"
        );
        for (index, o) in group.iter().enumerate() {
            let (statements, wire) = self.ArgumentsJS(o, site);
            let _ = writeln!(out, "    case {index}: {{\n{statements}    {}\n    }}", call(&format!(", {index}{wire}")));
        }
        let _ = writeln!(
            out,
            "    }}\n    throw new TypeError({});",
            Quote(&format!("{}No function was found that matched the signature provided.", site.Prefix()))
        );
    }

    /// (rank, test) of an overload's distinguishing argument type; lower
    /// ranks are tested first (interfaces, callbacks, iterable objects for
    /// sequences, dictionaries / records / objects, booleans, numbers,
    /// strings, anything).
    fn TypeTestJS(&self, ty: &IdlType, value: &str) -> (u8, String) {
        match self.Unalias(ty) {
            IdlType::Nullable(inner) => {
                let (rank, test) = self.TypeTestJS(inner, value);
                (rank, format!("({value} === null || {test})"))
            }
            IdlType::Named(name) => match self.model.Lookup(name) {
                Kind::Interface(_) => (0, format!("hasInterface({value}, {})", Quote(name))),
                // An interface of another area (or a union typedef of one):
                // its brand is not visible here.
                Kind::External => (0, "false".into()),
                Kind::Callback if self.model.CallbackInterfaceOperation(name).is_some() => (
                    1,
                    format!("(typeof {value} === 'function' || ({value} !== null && typeof {value} === 'object'))"),
                ),
                Kind::Callback => (1, format!("typeof {value} === 'function'")),
                Kind::Dictionary(_) => (
                    3,
                    format!("({value} == null || typeof {value} === 'object')"),
                ),
                Kind::Enum(_) => (6, "true".into()),
                Kind::Typedef(_) => (9, "true".into()),
            },
            // Web IDL 3.7.7 step 12.4-12.7: an object with [[ArrayBufferData]]
            // / [[ViewedArrayBuffer]] (or [[TypedArrayName]]) selects the
            // buffer overload before object, sequence or dictionary types.
            IdlType::Buffer(name) if *name != "Error" => {
                (0, format!("idlIsBufferSource({value}, {})", Quote(name)))
            }
            // Web IDL 3.7.7 step 12.6: an object whose @@iterator is not
            // undefined selects the sequence overload, ahead of record,
            // dictionary and object types (12.7-12.8), so postMessage(m,
            // {transfer}) selects the StructuredSerializeOptions overload.
            IdlType::Sequence(_) | IdlType::FrozenArray(_) => (
                2,
                format!("({value} !== null && typeof {value} === 'object' && {value}[Symbol.iterator] !== undefined)"),
            ),
            IdlType::Object | IdlType::Record(..) => {
                (3, format!("({value} !== null && typeof {value} === 'object')"))
            }
            IdlType::Boolean => (4, format!("typeof {value} === 'boolean'")),
            IdlType::Integer(_) | IdlType::Float { .. } => (5, format!("typeof {value} === 'number'")),
            IdlType::DOMString | IdlType::USVString | IdlType::ByteString => (6, "true".into()),
            IdlType::Union(_) => (7, "true".into()),
            _ => (9, "true".into()),
        }
    }

    /// Conversion statements and the wire list (", c0, c1") of one
    /// overload's arguments.
    fn ArgumentsJS(&self, o: &Operation, site: &Site<'_>) -> (String, String) {
        let mut statements = String::new();
        // The fixed-width values in argument order, then the dynamic-width
        // argument's (`Emitter::WireOrder`); the conversions still run in
        // argument order.
        let mut fixed = String::new();
        let mut dynamic = String::new();
        for (index, argument) in o.args.iter().enumerate() {
            let a = format!("a{index}");
            let c = format!("c{index}");
            let prefix = format!("{}parameter {}", site.Prefix(), index + 1);
            let at = self.WireAt(&o.args, index);
            let mut tail_piece: Vec<String> = Vec::new();
            let wire = if self.IsDynamic(&at) && !matches!(at, Wire::Dictionary(..)) {
                &mut dynamic
            } else {
                &mut fixed
            };
            match at {
                Wire::Sequence => {
                    let item = match self.Unalias(&argument.ty.ty) {
                        IdlType::Sequence(item) | IdlType::FrozenArray(item) => item,
                        other => panic!("webidl_codegen: {other:?} is not a sequence"),
                    };
                    let (inner, value) = self.ConvertJS(item, &[], "v", &prefix, site);
                    let _ = writeln!(
                        statements,
                        "    const {c} = idlSequence({a}, v => {{\n{inner}    return {value}; }}, {});",
                        Quote(&format!("{prefix} cannot be converted to a sequence."))
                    );
                    let _ = write!(wire, ", ...{c}");
                }
                Wire::Variadic => {
                    let (inner, value) = self.ConvertJS(&argument.ty.ty, &argument.ty.ext, "v", &prefix, site);
                    let _ = writeln!(
                        statements,
                        "    const {c} = [];\n    for (let i = {index}; i < arguments.length; i++) {{ const v = arguments[i];\n{inner}    {c}.push({value}); }}"
                    );
                    let _ = write!(wire, ", ...{c}");
                }
                Wire::Dictionary(dictionary, members) => {
                    let mut tail = Vec::new();
                    let slots = self.DictionaryJS(&dictionary, &members, &a, &c, &prefix, site, &mut statements, Some(&mut tail));
                    for slot in slots {
                        let _ = write!(wire, ", {slot}");
                    }
                    tail_piece = tail;
                }
                Wire::UnionDictionary(dictionary, members) => {
                    let _ = writeln!(statements, "    let {c}_is, {c}_v;");
                    let names: Vec<String> = (0..members.len()).map(|i| format!("{c}_{i}")).collect();
                    let _ = writeln!(statements, "    let {};", names.join(", "));
                    let mut alternatives = Vec::new();
                    self.UnionMembers(&argument.ty.ty, &mut alternatives);
                    let nullable = self.UnionMembers(&argument.ty.ty, &mut Vec::new());
                    let mut interfaces = Vec::new();
                    for member in &alternatives {
                        if let IdlType::Named(n) = member {
                            if matches!(self.model.Lookup(n), Kind::Interface(_)) {
                                interfaces.push(format!("hasInterface({a}, {})", Quote(n)));
                            }
                        }
                    }
                    let _ = writeln!(statements, "    if ({a} === undefined && {}) {{}}", argument.optional);
                    if nullable {
                        let _ = writeln!(statements, "    else if ({a} === null) {{ {c}_is = false; {c}_v = null; }}");
                    }
                    if !interfaces.is_empty() {
                        let _ = writeln!(statements, "    else if ({}) {{ {c}_is = false; {c}_v = {a}; }}", interfaces.join(" || "));
                    }
                    let mut dictionary_statements = String::new();
                    let d = format!("{a}_d");
                    let _ = writeln!(dictionary_statements, "    const {d} = {a};");
                    let slots = self.DictionaryJS(&dictionary, &members, &d, &format!("{c}_d"), &prefix, site, &mut dictionary_statements, None);
                    for (name, slot) in names.iter().zip(&slots) {
                        let _ = writeln!(dictionary_statements, "    {name} = {slot};");
                    }
                    let _ = writeln!(
                        statements,
                        "    else if ({a} == null || typeof {a} === 'object' || typeof {a} === 'function') {{ {c}_is = true;\n{dictionary_statements}    }}"
                    );
                    let primitive = self.PrimitiveUnionJS(&alternatives, &a, &prefix);
                    let _ = writeln!(statements, "    else {{ {c}_is = false; {c}_v = {primitive}; }}");
                    let _ = write!(wire, ", {c}_is, {c}_v");
                    for name in names {
                        let _ = write!(wire, ", {name}");
                    }
                }
                Wire::Structured => {
                    let converter = self.StructuredJS(&argument.ty.ty, &argument.ty.ext, &prefix, site);
                    let _ = writeln!(
                        statements,
                        "    const {c} = [];\n    if ({a} !== undefined || !{}) ({converter})({a}, {c});",
                        argument.optional
                    );
                    let _ = write!(wire, ", ...{c}");
                }
                Wire::Plain => {
                    // [ViewReference]: a buffer view crosses as the view.
                    let mut ext = argument.ty.ext.clone();
                    ext.extend(o.ext.iter().filter(|e| e.name == "ViewReference").cloned());
                    let (inner, value) = self.ConvertJS(&argument.ty.ty, &ext, &a, &prefix, site);
                    if argument.optional {
                        if inner.is_empty() {
                            let _ = writeln!(statements, "    const {c} = {a} === undefined ? undefined : {value};");
                        } else {
                            let _ = writeln!(statements, "    let {c};\n    if ({a} !== undefined) {{\n{inner}    {c} = {value}; }}");
                        }
                    } else {
                        statements.push_str(&inner);
                        let _ = writeln!(statements, "    const {c} = {value};");
                    }
                    let _ = write!(wire, ", {c}");
                }
            }
            for tail in tail_piece {
                let _ = write!(dynamic, ", ...{tail}");
            }
        }
        (statements, fixed + &dynamic)
    }

    /// Read and convert a dictionary's members from `value` in member
    /// order; returns the slot expressions.
    #[allow(clippy::too_many_arguments)]
    fn DictionaryJS(
        &self,
        dictionary: &str,
        members: &[String],
        value: &str,
        c: &str,
        prefix: &str,
        site: &Site<'_>,
        out: &mut String,
        mut tail: Option<&mut Vec<String>>,
    ) -> Vec<String> {
        let Kind::Dictionary(d) = self.model.Lookup(dictionary) else {
            unreachable!()
        };
        // The structured member (`Emitter::DictionaryTail`) of a dictionary
        // argument: its slot is `true` when present and its tagged form goes
        // to the end of the wire.
        // Several such members append their tagged forms in slot order
        // (`Emitter::DictionaryTails`).
        let tail_members = if tail.is_some() { self.DictionaryTails(dictionary) } else { Vec::new() };
        let all = self.DictionaryMembers(d);
        let value = if d.permissive {
            // [PermissiveDictionaryConversion] (Blink bind_gen): a value that
            // is not an object converts as the empty dictionary.
            let object = format!("{c}_o");
            let _ = writeln!(
                out,
                "    const {object} = ({value} !== null && (typeof {value} === 'object' || typeof {value} === 'function')) ? {value} : undefined;"
            );
            object
        } else {
            let _ = writeln!(
                out,
                "    if ({value} != null && typeof {value} !== 'object' && typeof {value} !== 'function') throw new TypeError({});",
                Quote(&format!("{prefix} is not of type '{dictionary}'."))
            );
            value.to_owned()
        };
        let value = value.as_str();
        let mut slots = Vec::new();
        for (index, name) in members.iter().enumerate() {
            let member = all.iter().find(|m| &m.name == name).expect("dictionary member");
            let raw = format!("{c}_r{index}");
            let slot = format!("{c}_{index}");
            // Type attributes hoisted off the member (model.rs DictionaryMembers).
            let member_ext: Vec<ExtAttr> = member.ty.ext.iter().chain(member.ext.iter()).cloned().collect();
            if !member.required {
                if let Some(convert) = ScalarConverter(&member.ty.ty, &member_ext) {
                    let _ = writeln!(out, "    const {slot}=idlField({value},{},{convert});", Quote(name));
                    slots.push(slot);
                    continue;
                }
            }
            let _ = writeln!(out, "    const {raw} = {value} == null ? undefined : {value}[{}];", Quote(name));
            if member.required {
                let _ = writeln!(
                    out,
                    "    if ({raw} === undefined) throw new TypeError({});",
                    Quote(&format!("{prefix}: Failed to read the '{name}' property from '{dictionary}': Required member is undefined."))
                );
            }
            let member_prefix = format!("{prefix}: The '{name}' member of '{dictionary}'");
            if tail_members.contains(name) {
                let converter = self.StructuredJS(&member.ty.ty, &member_ext, &member_prefix, site);
                // One tail buffer per sequence member: a dictionary may hold
                // several (TouchEventInit's touches / targetTouches /
                // changedTouches), each a distinct const in one scope.
                let tagged = format!("{c}_t{index}");
                let _ = writeln!(
                    out,
                    "    const {tagged} = [];\n    if ({raw} !== undefined) ({converter})({raw}, {tagged});\n    const {slot} = {raw} === undefined ? undefined : true;"
                );
                if let Some(tail) = tail.as_deref_mut() {
                    tail.push(tagged);
                }
                slots.push(slot);
                continue;
            }
            let (inner, mut converted) = self.ConvertJS(&member.ty.ty, &member_ext, &raw, &member_prefix, site);
            // Web IDL 3.2.24 converts each member before the next is read,
            // and an enumeration (3.2.20) rejects a value outside the
            // enumeration with a TypeError, so an invalid member throws
            // before a later member's getter runs (Blink's generated
            // dictionary decoders, NativeValueTraits<IDLEnum>).
            if let IdlType::Named(name) = self.Unalias(&member.ty.ty) {
                if let Kind::Enum(e) = self.model.Lookup(name) {
                    let values = e.values.iter().map(|v| Quote(v)).collect::<Vec<_>>().join(", ");
                    converted = format!(
                        "idlEnumValue({converted}, [{values}], {}, {})",
                        Quote(&format!("{prefix}: Failed to read the '{}' property from '{dictionary}': ", member.name)),
                        Quote(name)
                    );
                }
            }
            if inner.is_empty() {
                let _ = writeln!(out, "    const {slot} = {raw} === undefined ? undefined : {converted};");
            } else {
                let _ = writeln!(out, "    let {slot};\n    if ({raw} !== undefined) {{\n{inner}    {slot} = {converted}; }}");
            }
            slots.push(slot);
        }
        slots
    }

    /// The non-object branch of a union conversion (Web IDL 3.2.24 steps
    /// 11-17): boolean, number, string, in that preference.
    fn PrimitiveUnionJS(&self, members: &[&IdlType], value: &str, prefix: &str) -> String {
        let has = |test: &dyn Fn(&IdlType) -> bool| members.iter().any(|m| test(m));
        let boolean = has(&|t| matches!(t, IdlType::Boolean));
        let numeric = members
            .iter()
            .find(|t| matches!(t, IdlType::Integer(_) | IdlType::Float { .. }))
            .map(|t| NumberJS(t, &[], value));
        let string = members.iter().find_map(|t| match self.Unalias(t) {
            IdlType::DOMString | IdlType::USVString | IdlType::ByteString => {
                let mut ext = Vec::new();
                if let IdlType::Annotated(_, attributes) = t {
                    ext.extend(attributes.iter().cloned());
                }
                Some(StringJS(&ext, value))
            }
            IdlType::Named(n) if matches!(self.model.Lookup(n), Kind::Enum(_)) => {
                Some(format!("idlDOMString({value})"))
            }
            _ => None,
        });
        let fail = format!("idlThrow({})", Quote(&format!("{prefix} is not of the expected type.")));
        let mut expression = match (&string, &numeric) {
            (Some(s), _) => s.clone(),
            (None, Some(n)) => n.clone(),
            (None, None) if boolean => format!("!!{value}"),
            _ => fail,
        };
        if let Some(n) = &numeric {
            expression = format!("(typeof {value} === 'number' ? {n} : {expression})");
        }
        if boolean {
            expression = format!("(typeof {value} === 'boolean' ? {value} : {expression})");
        }
        expression
    }

    /// The converter of a structured-wire type (`Wire::Structured`): a
    /// function `(v, out)` that runs the Web IDL conversion of `v` and
    /// appends its tagged result to `out` (`R::WireStructured` reads it):
    /// sequences (3.2.27) iterate @@iterator, records (3.2.28) read the
    /// enumerable own properties, and a union selects its sequence member
    /// for an object with @@iterator, else its record member (3.2.24 steps
    /// 12-13), else converts as its other members.
    fn StructuredJS(&self, ty: &IdlType, ext: &[ExtAttr], prefix: &str, site: &Site<'_>) -> String {
        let leaf = |ty: &IdlType, ext: &[ExtAttr]| {
            let (statements, value) = self.ConvertJS(ty, ext, "v", prefix, site);
            format!("(v, out) => {{\n{statements}    out.push(0, {value}); }}")
        };
        match self.Unalias(ty) {
            IdlType::Sequence(inner) | IdlType::FrozenArray(inner) => format!(
                "(v, out) => idlSequenceFlat(v, {}, {}, out)",
                self.StructuredJS(inner, &[], prefix, site),
                Quote(&format!("{prefix} cannot be converted to a sequence."))
            ),
            IdlType::Record(key, value) => {
                let (key_statements, key_value) = self.ConvertJS(key, &[], "k", prefix, site);
                format!(
                    "(v, out) => idlRecordFlat(v, k => {{\n{key_statements}    return {key_value}; }}, {}, {}, out)",
                    self.StructuredJS(value, &[], prefix, site),
                    Quote(&format!("{prefix} cannot be converted to a record."))
                )
            }
            IdlType::Nullable(inner) if self.IsStructured(inner) || self.IsSequence(inner) => format!(
                "(v, out) => {{ if (v == null) out.push(0, null); else ({})(v, out); }}",
                self.StructuredJS(inner, &[], prefix, site)
            ),
            IdlType::Union(_) if self.IsStructured(ty) => {
                let mut members = Vec::new();
                self.UnionMembers(ty, &mut members);
                let sequence = members
                    .iter()
                    .find(|m| matches!(self.Unalias(m), IdlType::Sequence(_) | IdlType::FrozenArray(_)))
                    .map_or("null".to_string(), |m| self.StructuredJS(m, &[], prefix, site));
                let record = members
                    .iter()
                    .find(|m| matches!(self.Unalias(m), IdlType::Record(..)))
                    .map_or("null".to_string(), |m| self.StructuredJS(m, &[], prefix, site));
                let others: Vec<IdlType> = members
                    .iter()
                    .filter(|m| {
                        !matches!(
                            self.Unalias(m),
                            IdlType::Sequence(_) | IdlType::FrozenArray(_) | IdlType::Record(..)
                        )
                    })
                    .map(|m| (*m).clone())
                    .collect();
                let other = match others.as_slice() {
                    [] => format!(
                        "(v, out) => idlThrow({})",
                        Quote(&format!("{prefix} is not of type '{}'.", ty.Display()))
                    ),
                    [single] => leaf(single, ext),
                    _ => leaf(&IdlType::Union(others.clone()), ext),
                };
                format!("(v, out) => idlUnionFlat(v, {sequence}, {record}, {other}, out)")
            }
            other => leaf(other, ext),
        }
    }

    /// The ECMAScript half of the Web IDL conversion of `value` to `ty`:
    /// (statements, expression). Only steps that may call author code or
    /// that need the JavaScript value's type run here; the generated
    /// dispatch applies the IDL rules to the resulting primitive.
    fn ConvertJS(
        &self,
        ty: &IdlType,
        ext: &[ExtAttr],
        value: &str,
        prefix: &str,
        site: &Site<'_>,
    ) -> (String, String) {
        let mut ext = ext.to_vec();
        match ty {
            IdlType::Annotated(inner, attributes) => {
                ext.extend(attributes.iter().cloned());
                return self.ConvertJS(inner, &ext, value, prefix, site);
            }
            IdlType::Nullable(inner) => {
                let (statements, converted) = self.ConvertJS(inner, &ext, value, prefix, site);
                if statements.is_empty() {
                    return (String::new(), format!("({value} == null ? null : {converted})"));
                }
                return (
                    format!("    let {value}_n = null;\n    if ({value} != null) {{\n{statements}    {value}_n = {converted}; }}\n"),
                    format!("{value}_n"),
                );
            }
            _ => {}
        }
        let expression = match ty {
            IdlType::Any | IdlType::Promise(_) | IdlType::Buffer("Error") | IdlType::Symbol => {
                value.to_owned()
            }
            // A buffer view of a [ViewReference] operation: the brand check,
            // then the view itself crosses (`R::IDLBufferView`), so the
            // implementation writes into the caller's view.
            IdlType::Buffer(name) if Has(&ext, "ViewReference") => format!(
                "idlBufferView({value}, {}, {})",
                Quote(name),
                Quote(&format!("{prefix} is not of type '{name}'."))
            ),
            // ArrayBuffer / ArrayBufferView / BufferSource / typed arrays
            // (Blink NativeValueTraits<DOMArrayBuffer...>, [AllowShared]):
            // the brand check, then the bytes cross as a copied ArrayBuffer
            // (`HostValue::Bytes`, read by `R::ConvertBufferSource`).
            IdlType::Buffer(name) => format!(
                "idlBufferSource({value}, {}, {})",
                Quote(name),
                Quote(&format!("{prefix} is not of type '{name}'."))
            ),
            // A [PassAsSpan] union of a typed array and a sequence of its
            // element type (WebGL's Float32List): either branch crosses as
            // that typed array's bytes (`R::ConvertSpan`), as Blink hands the
            // implementation one span for both.
            IdlType::Union(_) if Has(&ext, "PassAsSpan") => {
                let mut members = Vec::new();
                self.UnionMembers(ty, &mut members);
                let typed = members.iter().find_map(|member| match member {
                    IdlType::Buffer(name) => Some(*name),
                    _ => None,
                });
                match typed {
                    Some(name) if crate::emit::SpanElement(name).is_some() => format!(
                        "idlSpan({value}, {}, {})",
                        Quote(name),
                        Quote(&format!("{prefix} is not of type '{}'.", ty.Display()))
                    ),
                    Some(name) => format!(
                        "idlBufferSource({value}, {}, {})",
                        Quote(name),
                        Quote(&format!("{prefix} is not of type '{name}'."))
                    ),
                    None => value.to_owned(),
                }
            }
            IdlType::Object => format!(
                "idlObject({value}, {})",
                Quote(&format!("{prefix} is not of type 'object'."))
            ),
            IdlType::Boolean => format!("!!{value}"),
            IdlType::Integer(_) | IdlType::Float { .. } => NumberJS(ty, &ext, value),
            IdlType::DOMString | IdlType::USVString | IdlType::ByteString => StringJS(&ext, value),
            // Sequences, records and nested dictionaries cross unconverted;
            // the dispatch rejects them until the wire carries them.
            IdlType::Sequence(_) | IdlType::FrozenArray(_) | IdlType::Record(..) => value.to_owned(),
            IdlType::Union(_) => {
                let mut members = Vec::new();
                let nullable = self.UnionMembers(ty, &mut members);
                let mut checks = Vec::new();
                // Web IDL 3.2.24 steps 4-5: an object with [[ArrayBufferData]]
                // or [[ViewedArrayBuffer]] converts to the union's buffer
                // member, after its interface members (BodyInit's BufferSource).
                let mut buffers = Vec::new();
                let mut interfaces = Vec::new();
                for member in &members {
                    match member {
                        // Another area's interface (Element.innerHTML's
                        // TrustedHTML) still converts by its other members.
                        IdlType::Named(n) if matches!(self.model.Lookup(n), Kind::Interface(_)) => {
                            interfaces.push(format!("hasInterface({value}, {})", Quote(n)));
                        }
                        IdlType::Named(n)
                            if Has(&ext, "CrossAreaUnion")
                                && matches!(self.model.Lookup(n), Kind::External) =>
                        {
                            interfaces.push(format!("hasInterface({value}, {})", Quote(n)));
                        }
                        IdlType::Buffer(name) if *name != "Error" => {
                            buffers.push(format!("idlIsBufferSource({value}, {})", Quote(name)));
                        }
                        IdlType::Named(n) if matches!(self.model.Lookup(n), Kind::Callback) => {
                            checks.push(if self.model.CallbackInterfaceOperation(n).is_some() {
                                format!("(typeof {value} === 'function' || ({value} !== null && typeof {value} === 'object'))")
                            } else {
                                format!("typeof {value} === 'function'")
                            });
                        }
                        IdlType::Object | IdlType::Any => {
                            checks.push(format!("({value} !== null && typeof {value} === 'object')"));
                        }
                        _ => {}
                    }
                }
                let mut expression = self.PrimitiveUnionJS(&members, value, prefix);
                if !checks.is_empty() {
                    expression = format!("(({}) ? {value} : {expression})", checks.join(" || "));
                }
                // The bytes cross as a copied ArrayBuffer (`HostValue::Bytes`),
                // as an argument of a buffer type does.
                if !buffers.is_empty() {
                    expression = format!(
                        "(({}) ? idlBufferSource({value}, 'BufferSource', '') : {expression})",
                        buffers.join(" || ")
                    );
                }
                if !interfaces.is_empty() {
                    expression = format!("(({}) ? {value} : {expression})", interfaces.join(" || "));
                }
                if nullable {
                    expression = format!("({value} == null ? null : {expression})");
                }
                expression
            }
            IdlType::Named(name) => match self.model.Lookup(name) {
                Kind::Interface(_) => format!(
                    "idlInterfaceValue({value}, {}, {})",
                    Quote(name),
                    Quote(&format!("{prefix} is not of type '{name}'."))
                ),
                // A callback interface (Blink V8 callback interfaces,
                // callback_interface_base.cc): a function, or an object whose
                // operation is looked up each time it is called. The host
                // holds one function per object and operation, so removal
                // finds the registration.
                Kind::Callback => match self.model.CallbackInterfaceOperation(name) {
                    Some(operation) => format!(
                        "idlCallbackInterface({value}, {}, {})",
                        Quote(operation),
                        Quote(&format!("{prefix} is not an object."))
                    ),
                    None => format!(
                        "idlCallback({value}, {})",
                        Quote(&format!("{prefix} is not a function."))
                    ),
                },
                Kind::Enum(_) => format!("idlDOMString({value})"),
                Kind::Typedef(typedef) => {
                    let mut ext = ext.clone();
                    ext.extend(typedef.ext.iter().cloned());
                    return self.ConvertJS(&typedef.ty.clone(), &ext, value, prefix, site);
                }
                // Another area's interface: its brand is checked by the
                // receiving native implementation.
                Kind::External | Kind::Dictionary(_) => value.to_owned(),
            },
            IdlType::Undefined | IdlType::Nullable(_) | IdlType::Annotated(..) => value.to_owned(),
        };
        (String::new(), expression)
    }
}

/// Integer conversions that call no author code beyond ToNumber run here
/// in full (ECMAScript ToInt32 / ToUint32 / ToInt16 ... equal Web IDL's
/// modulo conversion); [EnforceRange], [Clamp] and 64-bit integers keep the
/// ToNumber result for the dispatch.
fn NumberJS(ty: &IdlType, ext: &[ExtAttr], value: &str) -> String {
    let number = format!("(+{value})");
    if Has(ext, "EnforceRange") || Has(ext, "Clamp") {
        return number;
    }
    match ty {
        IdlType::Integer("long") => format!("({number} | 0)"),
        IdlType::Integer("unsigned long") => format!("({number} >>> 0)"),
        IdlType::Integer("short") => format!("(({number} << 16) >> 16)"),
        IdlType::Integer("unsigned short") => format!("({number} & 0xFFFF)"),
        IdlType::Integer("byte") => format!("(({number} << 24) >> 24)"),
        IdlType::Integer("octet") => format!("({number} & 0xFF)"),
        _ => number,
    }
}

fn StringJS(ext: &[ExtAttr], value: &str) -> String {
    if Has(ext, "LegacyNullToEmptyString") {
        format!("({value} === null ? '' : idlDOMString({value}))")
    } else {
        format!("idlDOMString({value})")
    }
}

fn ConstantJS(value: &crate::model::Literal) -> String {
    use crate::model::Literal;
    match value {
        Literal::Integer(n) => n.to_string(),
        Literal::Float(f) if f.is_nan() => "NaN".into(),
        Literal::Float(f) if f.is_infinite() => {
            if *f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
        }
        Literal::Float(f) => format!("{f:?}"),
        Literal::Boolean(b) => b.to_string(),
        _ => "null".into(),
    }
}

/// The local name an [HTMLConstructor] interface constructs (Blink
/// html_tag_names.json5 `interfaceName`; the rest are
/// HTML<Name>Element -> <name>).
fn HTMLConstructorLocalName(interface: &str) -> String {
    match interface {
        "HTMLElement" => String::new(),
        "HTMLImageElement" => "img".into(),
        "HTMLAnchorElement" => "a".into(),
        "HTMLParagraphElement" => "p".into(),
        "HTMLOListElement" => "ol".into(),
        "HTMLUListElement" => "ul".into(),
        "HTMLDListElement" => "dl".into(),
        "HTMLTableRowElement" => "tr".into(),
        "HTMLTableCaptionElement" => "caption".into(),
        "HTMLOptGroupElement" => "optgroup".into(),
        "HTMLTextAreaElement" => "textarea".into(),
        "HTMLIFrameElement" => "iframe".into(),
        "HTMLLIElement" => "li".into(),
        "HTMLBRElement" => "br".into(),
        "HTMLHRElement" => "hr".into(),
        "HTMLModElement" => "ins".into(),
        "HTMLQuoteElement" => "q".into(),
        "HTMLHeadingElement" => "h1".into(),
        "HTMLTableSectionElement" => "tbody".into(),
        "HTMLTableCellElement" => "td".into(),
        "HTMLTableColElement" => "col".into(),
        "HTMLDirectoryElement" => "dir".into(),
        other => other
            .strip_prefix("HTML")
            .and_then(|rest| rest.strip_suffix("Element"))
            .unwrap_or_else(|| panic!("webidl_codegen: [HTMLConstructor] on {other}"))
            .to_ascii_lowercase(),
    }
}

/// An operation body; for a promise-returning operation, one whose
/// exceptions (receiver check, argument conversion, the implementation's)
/// become a rejected promise (Web IDL 3.7.7 step 4 "If an exception was
/// thrown and the operation's return type is a promise type"; Blink's
/// ExceptionToRejectPromiseScope).
fn PromiseBody(promise: bool, body: String) -> String {
    if promise {
        format!("  try {{\n{body}  }} catch (error) {{ return idlRejected(error); }}\n")
    } else {
        body
    }
}

fn Params(count: usize) -> String {
    (0..count).map(|i| format!("a{i}")).collect::<Vec<_>>().join(", ")
}

#[allow(dead_code)]
fn Unused(_: &Argument, _: Bound) {}
