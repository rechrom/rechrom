use crate::model::{IdlType, Lower, Member};
use crate::{Generate, Options, Source};

// third_party/blink/renderer/core/dom/character_data.idl at the pinned
// Chromium revision (license header elided).
const CHARACTER_DATA: &str = r#"
// https://dom.spec.whatwg.org/#interface-characterdata
[
  Exposed=Window
] interface CharacterData : Node {
    attribute [LegacyNullToEmptyString] DOMString data;
    readonly attribute unsigned long length;
    [RaisesException] DOMString substringData(unsigned long offset, unsigned long count);
    undefined appendData(DOMString data);
    [RaisesException] undefined insertData(unsigned long offset, DOMString data);
    [RaisesException] undefined deleteData(unsigned long offset, unsigned long count);
    [RaisesException] undefined replaceData(unsigned long offset, unsigned long count, DOMString data);
};

CharacterData includes ChildNode;
CharacterData includes NonDocumentTypeChildNode;
"#;

// third_party/blink/renderer/core/dom/text.idl.
const TEXT: &str = r#"
[
    Exposed=Window
] interface Text : CharacterData {
    [CallWith=Document] constructor(optional DOMString data = "");
    [NewObject, RaisesException] Text splitText(unsigned long offset);
    [MeasureAs=TextWholeText] readonly attribute DOMString wholeText;
    [ImplementedAs=assignedSlotForBinding] readonly attribute HTMLSlotElement? assignedSlot;
};
"#;

fn generate(sources: &[(&str, &str)]) -> String {
    let sources: Vec<Source<'_>> = sources
        .iter()
        .map(|(file, text)| Source { file, text })
        .collect();
    Generate(&sources, &Options::default())
}

#[test]
fn lowers_character_data() {
    let model = Lower(&[Source {
        file: "character_data.idl",
        text: CHARACTER_DATA,
    }]);
    let interface = &model.interfaces[0];
    assert_eq!(interface.name, "CharacterData");
    assert_eq!(interface.inherits.as_deref(), Some("Node"));
    assert_eq!(interface.members.len(), 7);
    assert_eq!(
        interface.unresolved_includes,
        ["ChildNode", "NonDocumentTypeChildNode"]
    );
    let Member::Attribute(data) = &interface.members[0] else {
        panic!("data is an attribute");
    };
    assert_eq!(data.ty.ty, IdlType::DOMString);
    assert_eq!(data.ty.ext[0].name, "LegacyNullToEmptyString");
    assert!(!data.readonly);
}

#[test]
fn emits_character_data_trait_dispatch_and_entry() {
    let code = generate(&[("character_data.idl", CHARACTER_DATA)]);
    for expected in [
        "pub trait CharacterDataImpl {",
        "fn data(&self) -> R::IDLResult<R::DOMString>;",
        "fn setData(&mut self, value: R::DOMString) -> R::IDLResult<()>;",
        "fn length(&self) -> R::IDLResult<u32>;",
        "fn substringData(&mut self, offset: u32, count: u32) -> R::IDLResult<R::DOMString>;",
        "fn appendData(&mut self, data: R::DOMString) -> R::IDLResult<()>;",
        "R::ConvertLegacyNullToEmptyString(v0, &ctx)",
        "R::CheckArity(arguments, 2,",
        "R::ReturnValue(imp.substringData(a0, a1), true)",
        "R::ReturnValue(imp.appendData(a0), false)",
        "pub fn DispatchCharacterData(imp: &mut dyn CharacterDataImpl, operation: R::IDLOperation, member: &str, arguments: &[R::HostValue]) -> Option<R::HostResult>",
        "key.Resolve(&CharacterData_INTERFACE, &",
        "(R::IDLOperation::Set, 0) => CharacterData_set_0(imp, index, arguments),",
        "pub static CharacterData_INTERFACE: R::IDLInterfaceEntry",
        "inherits: Some(\"Node\"),",
        "unresolved_includes: &[\"ChildNode\", \"NonDocumentTypeChildNode\"],",
        "exposed: &[\"Window\"],",
        "name: \"substringData\", metadata: &R::IDLMemberMetadata { dispatch_override: None, kind: R::IDLMemberKind::Operation { length: 2 }",
        "pub static INTERFACES: &[&R::IDLInterfaceEntry] = &[&CharacterData_INTERFACE];",
    ] {
        assert!(code.contains(expected), "missing `{expected}` in:\n{code}");
    }
    // `length` is readonly: no setter.
    assert!(!code.contains("setLength"));
}

#[test]
fn emits_text_constructor_defaults_and_implemented_as() {
    let code = generate(&[("character_data.idl", CHARACTER_DATA), ("text.idl", TEXT)]);
    for expected in [
        "fn Constructor(&mut self, data: R::DOMString) -> R::IDLResult<R::HostObjectRef>;",
        "if R::IsMissing(arguments, 0) { R::DOMString::Text(\"\".into()) }",
        "fn splitText(&mut self, offset: u32) -> R::IDLResult<R::HostObjectRef>;",
        "fn assignedSlotForBinding(&self) -> R::IDLResult<Option<R::HostObjectRef>>;",
        "(R::IDLOperation::Construct, _) => Text_construct(imp, arguments),",
        "name: \"constructor\", metadata: &R::IDLMemberMetadata { dispatch_override: None, kind: R::IDLMemberKind::Constructor { length: 0 }",
    ] {
        assert!(code.contains(expected), "missing `{expected}` in:\n{code}");
    }
}

#[test]
fn emits_enums_dictionaries_and_containers() {
    let code = generate(&[(
        "scroll.idl",
        r#"
        enum ScrollBehavior { "auto", "instant", "smooth" };
        dictionary ScrollOptions { ScrollBehavior behavior = "auto"; };
        dictionary ScrollToOptions : ScrollOptions {
            unrestricted double left;
            required unrestricted double top;
        };
        callback FrameRequestCallback = undefined (DOMHighResTimeStamp time);
        typedef double DOMHighResTimeStamp;
        [Exposed=(Window,Worker)] interface Scroller {
            undefined scrollTo(optional ScrollToOptions options = {});
            long request(FrameRequestCallback callback);
            undefined add(DOMString... tokens);
            sequence<DOMString>? names([EnforceRange] unsigned long long count, [Clamp] octet level);
            attribute ScrollBehavior? mode;
            const unsigned short KIND = 0x10;
        };
        "#,
    )]);
    for expected in [
        "pub enum ScrollBehavior {",
        "    Instant,",
        "pub const VALUES: &'static [&'static str] = &[\"auto\", \"instant\", \"smooth\"];",
        "pub struct ScrollToOptions {",
        "    pub behavior: ScrollBehavior,",
        "    pub left: Option<f64>,",
        "    pub top: f64,",
        "None => ScrollBehavior::Auto",
        "required member top is undefined.",
        "fn scrollTo(&mut self, options: ScrollToOptions) -> R::IDLResult<()>;",
        "ScrollToOptions::ReadDictionary(R::DictionaryInput::Slots { values: arguments.get(0..).unwrap_or(&[]), tail: 3 }, &ctx)?",
        "let base = ScrollOptions::ReadMembers(input, ctx)?;",
        "behavior: base.behavior,",
        "input.Member(0, \"behavior\")",
        "input.Member(1, \"left\")",
        "input.Member(2, \"top\")",
        "Self::ReadDictionary(R::DictionaryInput::Record(value), context)",
        "fn request(&mut self, callback: R::JavaScriptFunction) -> R::IDLResult<i32>;",
        "fn add(&mut self, tokens: Vec<R::DOMString>) -> R::IDLResult<()>;",
        "for index in 0..arguments.len()",
        "fn names(&mut self, count: u64, level: u8) -> R::IDLResult<Option<Vec<R::DOMString>>>;",
        "R::ConvertInteger::<u64>(v0, R::IntegerConversion::EnforceRange, &ctx)",
        "R::ConvertInteger::<u8>(v0, R::IntegerConversion::Clamp, &ctx)",
        "fn mode(&self) -> R::IDLResult<Option<ScrollBehavior>>;",
        "R::IDLMemberKind::Constant(R::IDLConstantValue::Integer(16))",
        "exposed: &[\"Window\", \"Worker\"],",
    ] {
        assert!(code.contains(expected), "missing `{expected}` in:\n{code}");
    }
}

#[test]
fn merges_partials_and_mixins_and_selects_overloads_by_count() {
    let code = generate(&[(
        "merge.idl",
        r#"
        interface mixin ChildNode { [CEReactions, RaisesException] undefined remove(); };
        interface Thing { undefined go(); undefined go(long a, optional long b); };
        partial interface Thing { readonly attribute boolean ready; };
        Thing includes ChildNode;
        "#,
    )]);
    for expected in [
        "fn remove(&mut self) -> R::IDLResult<()>;",
        "fn ready(&self) -> R::IDLResult<bool>;",
        "fn go(&mut self) -> R::IDLResult<()>;",
        "fn go_1(&mut self, a: i32, b: Option<i32>) -> R::IDLResult<()>;",
        "Some(R::HostValue::Number(n)) if *n == 0.0 => Thing_call_go_0(imp, &arguments[1..]),",
        "Some(R::HostValue::Number(n)) if *n == 1.0 => Thing_call_go_1(imp, &arguments[1..]),",
        "includes: &[\"ChildNode\"],",
        "unresolved_includes: &[],",
        "name: \"remove\", metadata: &R::IDLMemberMetadata { dispatch_override: None, kind: R::IDLMemberKind::Operation { length: 0 }, is_static: false, ce_reactions: true, raises_exception: true",
    ] {
        assert!(code.contains(expected), "missing `{expected}` in:\n{code}");
    }
}

#[test]
#[should_panic(expected = "unknown extended attribute [Bogus]")]
fn unknown_extended_attribute_fails() {
    generate(&[("bad.idl", "interface A { [Bogus] attribute long x; };")]);
}

#[test]
#[should_panic(expected = "is not supported on a Interface")]
fn misplaced_extended_attribute_fails() {
    generate(&[("bad.idl", "[RaisesException] interface A { };")]);
}

#[test]
fn resolves_same_count_overloads_by_type_in_javascript() {
    let sources = [Source {
        file: "a.idl",
        text: "interface Node {}; interface A { undefined f(Node a); undefined f(DOMString a); };",
    }];
    let js = crate::GenerateJS(&sources, &Options::default());
    for expected in [
        "if (count === 1) { if (hasInterface(arguments[0], 'Node')) index = 0; else if (true) index = 1; }",
        "case 1: {",
        "const M = idlMember('A', 0, IDL_OPERATION);",
        "M(this, 1, c0)",
    ] {
        assert!(js.contains(expected), "missing `{expected}` in:\n{js}");
    }
}

#[test]
fn unscopables_include_inherited_names_only_with_an_own_member() {
    let js = crate::GenerateJS(&[Source {
        file: "sample.idl",
        text: "interface A { [Unscopable] undefined remove(); };
               interface B : A { attribute DOMString ordinary; };
               interface C : B { [Unscopable] attribute DOMString slot; };",
    }], &Options::default());
    assert_eq!(js.matches("Object.defineProperty(P, Symbol.unscopables").count(), 2);
    assert_eq!(js.matches("unscopables['remove'] = true").count(), 2);
    assert_eq!(js.matches("unscopables['slot'] = true").count(), 1);
    assert!(!js.contains("unscopables['ordinary']"));
}

#[test]
fn emits_bootstrap_for_dom_idl() {
    // The DOM area's copied Chromium files, every member bound: exercises
    // the parser, the attribute table and both emitters on real IDL.
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../webapi_dom/idl");
    let mut texts = Vec::new();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        texts.push((
            path.file_name().unwrap().to_string_lossy().into_owned(),
            std::fs::read_to_string(&path).unwrap(),
        ));
    }
    texts.sort();
    let sources: Vec<Source<'_>> = texts.iter().map(|(file, text)| Source { file, text }).collect();
    let rust = Generate(&sources, &Options::default());
    let js = crate::GenerateJS(&sources, &Options::default());
    if let Ok(dump) = std::env::var("WEBIDL_DUMP") {
        std::fs::write(format!("{dump}/webidl.rs"), &rust).unwrap();
        std::fs::write(format!("{dump}/webidl.js"), &js).unwrap();
    }
    assert!(js.contains("class Node extends EventTarget"));
}

#[test]
fn converts_callback_interfaces_and_returns_sequences() {
    // event_listener.idl / event_target.idl / event.idl shapes.
    let sources = [Source {
        file: "a.idl",
        text: "callback interface EventListener { undefined handleEvent(Event event); };
               interface Event { sequence<Event> composedPath(); };
               interface EventTarget { undefined addEventListener(DOMString type, EventListener? listener); };",
    }];
    let js = crate::GenerateJS(&sources, &Options::default());
    assert!(
        js.contains("v=>(v == null ? null : idlCallbackInterface(v, 'handleEvent', "),
        "callback interface conversion in:\n{js}"
    );
    let rust = Generate(&sources, &Options::default());
    for expected in [
        "fn composedPath(&mut self) -> R::IDLResult<Vec<R::HostObjectRef>>;",
        "listener: Option<R::JavaScriptFunction>",
    ] {
        assert!(rust.contains(expected), "missing `{expected}` in:\n{rust}");
    }
}

#[test]
#[should_panic(expected = "maplike on A is not supported yet")]
fn maplike_fails() {
    generate(&[("bad.idl", "interface A { maplike<DOMString, long>; };")]);
}

#[test]
fn emits_bootstrap_for_window_idl() {
    // The Window area's copied Chromium files ([Global] Window, its mixins
    // and partials, [Exposed=*]), every member bound.
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../webapi_window/idl");
    let mut texts = Vec::new();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        texts.push((
            path.file_name().unwrap().to_string_lossy().into_owned(),
            std::fs::read_to_string(&path).unwrap(),
        ));
    }
    texts.sort();
    let sources: Vec<Source<'_>> = texts.iter().map(|(file, text)| Source { file, text }).collect();
    let _ = Generate(&sources, &Options::default());
    let js = crate::GenerateJS(&sources, &Options::default());
    assert!(js.contains("class Window extends WindowProperties"));
    assert!(js.contains("idlOperation(globalThis, 'setTimeout', 1,"));
    // EventHandler attributes bind to the attribute event listener.
    assert!(js.contains("idlAttributes(globalThis,'Window',["));
    assert!(js.contains("['onsearch',"));
}

#[test]
fn emits_global_interface_members_on_the_global() {
    // window.idl shapes: [Global], [Replaceable], [LegacyUnforgeable].
    let sources = [Source {
        file: "window.idl",
        text: "[Global=Window, Exposed=Window] interface Window {
                   [Replaceable] readonly attribute long innerWidth;
                   [LegacyUnforgeable] readonly attribute Window window;
                   long requestAnimationFrame(FrameRequestCallback callback);
               };
               callback FrameRequestCallback = undefined (double time);",
    }];
    let js = crate::GenerateJS(&sources, &Options::default());
    for expected in [
        "Object.setPrototypeOf(globalThis, P);",
        "idlAttribute(globalThis, 'Window', 'innerWidth', false, function(value) {\n  idlGlobalReceiver(this);\n  Object.defineProperty(globalThis, 'innerWidth'",
        "idlAttribute(globalThis, 'Window', 'window', false, undefined, true);",
        "idlOperation(globalThis, 'requestAnimationFrame', 1, {invoke(a0) {\n    const receiver = idlWindowOperationReceiver(this);",
        "{ const M = idlMember('Window', 2, IDL_OPERATION);\nidlOperation(globalThis, 'requestAnimationFrame'",
        "return M(receiver, c0);",
    ] {
        assert!(js.contains(expected), "missing `{expected}` in:\n{js}");
    }
}

#[test]
fn emits_pair_iterable_and_structured_record_arguments() {
    // headers.idl shapes: iterable<K, V> and a sequence-or-record union.
    let sources = [Source {
        file: "headers.idl",
        text: "typedef (sequence<sequence<ByteString>> or record<ByteString, ByteString>) HeadersInit;
               interface Headers {
                   constructor(optional HeadersInit init);
                   iterable<ByteString, ByteString>;
               };",
    }];
    let js = crate::GenerateJS(&sources, &Options::default());
    for expected in [
        "idlIterable(P, 'Headers', true);",
        "(v, out) => idlUnionFlat(v, (v, out) => idlSequenceFlat(v, (v, out) => idlSequenceFlat(",
        "idlRecordFlat(v, k => {",
        "if (a0 !== undefined || !true)",
        "const Headers$construct = idlMember('Headers', 0, IDL_CONSTRUCTOR);",
        "Headers$construct(globalThis, ...c0)",
    ] {
        assert!(js.contains(expected), "missing `{expected}` in:\n{js}");
    }
    let rust = Generate(&sources, &Options::default());
    for expected in [
        "fn iterationItem(&mut self, index: u32) -> R::IDLResult<Option<(R::DOMString, R::DOMString)>>;",
        "fn Constructor(&mut self, init: Option<R::HostValue>) -> R::IDLResult<R::HostObjectRef>;",
        "R::WireStructured(&arguments[0..])",
        "(R::IDLOperation::Call, \"__idlIterate\") => Headers_iterate(imp, arguments),",
        "iterable: Some(R::IDLIterable::Pair)",
    ] {
        assert!(rust.contains(expected), "missing `{expected}` in:\n{rust}");
    }
}

#[test]
fn emits_reflected_defaults_and_legacy_factory_functions() {
    // html_image_element.idl / html_li_element.idl shapes: [Reflect] with
    // [URL] and a content attribute name, integer reflection, an enumerated
    // reflection that stays an implementation method, and
    // [LegacyFactoryFunction].
    let sources = [Source {
        file: "html_image_element.idl",
        text: "[Exposed=Window, LegacyFactoryFunction=Image(optional unsigned long width, optional unsigned long height)]
               interface HTMLImageElement {
                   [CEReactions, Reflect, URL] attribute DOMString src;
                   [CEReactions, Reflect=usemap] attribute DOMString useMap;
                   [CEReactions, Reflect] attribute boolean isMap;
                   [CEReactions, Reflect] attribute long hspace;
                   [CEReactions, Reflect] attribute unsigned long vspace;
                   [CEReactions, Reflect, ReflectMissing=\"auto\"] attribute DOMString decoding;
               };",
    }];
    let options = Options {
        reflect: true,
        ..Options::default()
    };
    let rust = Generate(&sources, &options);
    for expected in [
        "pub trait HTMLImageElementImpl: R::Reflection {",
        "fn src(&self) -> R::IDLResult<R::DOMString> { R::Reflection::ReflectedURL(self, \"src\") }",
        "fn setUseMap(&mut self, value: R::DOMString) -> R::IDLResult<()> { R::Reflection::SetReflectedString(self, \"usemap\", value) }",
        "{ R::Reflection::ReflectedBoolean(self, \"ismap\") }",
        "{ R::Reflection::SetReflectedLong(self, \"hspace\", value) }",
        "{ R::Reflection::ReflectedUnsignedLong(self, \"vspace\") }",
        "fn decoding(&self) -> R::IDLResult<R::DOMString>;",
        "fn Image(&mut self, width: Option<u32>, height: Option<u32>) -> R::IDLResult<R::HostObjectRef>;",
        "(R::IDLOperation::Construct, \"Image\") => HTMLImageElement_factory(imp, arguments),",
        "legacy_factory_function: Some(\"Image\"),",
    ] {
        assert!(rust.contains(expected), "missing `{expected}` in:\n{rust}");
    }
    let js = crate::GenerateJS(&sources, &options);
    for expected in [
        "const F = function Image(a0, a1) {",
        "const FM = idlMember('HTMLImageElement', 0, IDL_FACTORY);",
        "idlRaise(FM(globalThis",
        "Object.defineProperty(F, 'prototype', {value: HTMLImageElement.prototype, writable: false, enumerable: false, configurable: false});",
        "Object.defineProperty(globalThis, 'Image', {value: F, writable: true, configurable: true});",
    ] {
        assert!(js.contains(expected), "missing `{expected}` in:\n{js}");
    }
    let plain = Generate(&sources, &Options::default());
    assert!(plain.contains("fn src(&self) -> R::IDLResult<R::DOMString>;"), "{plain}");
}
