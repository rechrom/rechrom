//! The realm's generated WebIDL registry (every area's webidl_codegen
//! entries; Blink's WrapperTypeInfo table), the area of each registered
//! interface, the most-derived generated dispatch of a node receiver and
//! the generated constructors (`__idlConstruct`).
use super::*;

/// The realm's WebIDL registry: every area's generated interface entries
/// (crates/script/webapi/webidl_codegen; Blink's WrapperTypeInfo table).
pub(super) fn GeneratedInterfaces() -> &'static IDLRegistry {
    &GeneratedBindings().registry
}

/// The area whose bindings implement a registered interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IDLArea {
    Events,
    Dom,
    Html,
    Css,
    /// AbortController / AbortSignal and Trusted Types (`fetch_bindings`).
    Fetch,
    /// HTMLCanvasElement (`webapi_canvas`), a node area.
    Canvas,
    /// The WebGL contexts and objects (`webapi_webgl`), wrappers of the
    /// realm's WebGL context table; never a node area.
    WebGL,
}

impl IDLArea {
    /// Inheritance between areas for node receivers: every html interface
    /// extends HTMLElement (hand-written, unregistered), which extends the
    /// dom area's Element. The events area's EventTarget is reached
    /// through registered inheritance (Node : EventTarget) and answered by
    /// `DispatchEventsMember`.
    pub(super) fn Rank(self) -> u8 {
        match self {
            IDLArea::Dom => 1,
            IDLArea::Html | IDLArea::Canvas => 2,
            IDLArea::Css | IDLArea::Events | IDLArea::Fetch | IDLArea::WebGL => 0,
        }
    }
}

pub(crate) struct GeneratedBindingTable {
    pub(crate) registry: IDLRegistry,
    areas: HashMap<&'static str, IDLArea>,
}

impl GeneratedBindingTable {
    pub(crate) fn Area(&self, interface: &str) -> Option<IDLArea> {
        self.areas.get(interface).copied()
    }
}

pub(crate) fn GeneratedBindings() -> &'static GeneratedBindingTable {
    static TABLE: std::sync::OnceLock<GeneratedBindingTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = GeneratedBindingTable {
            registry: IDLRegistry::default(),
            areas: HashMap::new(),
        };
        for (area, entries) in [
            (IDLArea::Events, webapi_events::bindings::INTERFACES),
            (IDLArea::Dom, webapi_dom::bindings::INTERFACES),
            (IDLArea::Html, webapi_html::bindings::INTERFACES),
            (IDLArea::Css, webapi_css::bindings::INTERFACES),
            (IDLArea::Fetch, webapi_fetch::bindings::INTERFACES),
            (IDLArea::Canvas, webapi_canvas::bindings::INTERFACES),
            (IDLArea::WebGL, webapi_webgl::bindings::INTERFACES),
        ] {
            table.registry.Register(entries);
            for entry in entries {
                table.areas.insert(entry.name, area);
            }
        }
        table
    })
}

/// The registration entry of `interface` among every interface the realm's
/// generated bootstrap installs (each area's `INTERFACES`, in
/// `crate::DOMBootstrapSource`'s order; Blink's WrapperTypeInfo of a
/// generated callback): the entry a member function names.
pub(crate) fn RealmInterface(interface: &str) -> Option<&'static IDLInterfaceEntry> {
    static TABLE: std::sync::OnceLock<HashMap<&'static str, &'static IDLInterfaceEntry>> =
        std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| {
            let mut table = HashMap::new();
            for entries in [
                webapi_events::bindings::INTERFACES,
                webapi_dom::bindings::INTERFACES,
                webapi_css::bindings::INTERFACES,
                webapi_html::bindings::INTERFACES,
                webapi_window::bindings::INTERFACES,
                webapi_webgpu::bindings::INTERFACES,
                webapi_fetch::bindings::INTERFACES,
                webapi_canvas::bindings::INTERFACES,
                webapi_webgl::bindings::INTERFACES,
                webapi_animation::bindings::INTERFACES,
                webapi_indexeddb::bindings::INTERFACES,
            ] {
                for &entry in entries {
                    table.entry(entry.name).or_insert(entry);
                }
            }
            table
        })
        .get(interface)
        .copied()
}

/// Whether node `index` implements the registered interface `interface`
/// (the area's own receiver check).
pub(crate) fn NodeImplements(interface: &str, document: &dom::Document, index: usize) -> bool {
    match GeneratedBindings().Area(interface) {
        Some(IDLArea::Dom) => webapi_dom::bindings::Implements(interface, document, index),
        Some(IDLArea::Html) => webapi_html::bindings::Implements(interface, document, index),
        // Event-family members of a node (EventTarget) are the events
        // area's (`DispatchEventsMember`), not a node area's.
        Some(IDLArea::Canvas) => webapi_canvas::bindings::Implements(interface, document, index),
        Some(IDLArea::Css)
        | Some(IDLArea::Events)
        | Some(IDLArea::Fetch)
        | Some(IDLArea::WebGL)
        | None => false,
    }
}

/// A generated member's answer for a node receiver, run by
/// `DOMJavaScriptBindings::RunGenerated` once the document borrow is
/// released.
pub(crate) enum GeneratedOperation {
    Dom(webapi_dom::bindings::NodeOperation),
    Html(webapi_html::bindings::HTMLOperation),
    Canvas(webapi_canvas::bindings::CanvasOperation),
}

/// Dispatch `member` of node `index` through the most derived generated
/// interface that declares it and that the node implements (Blink installs
/// a member once, on its declaring interface's prototype), with that
/// interface's area. `None` leaves the member to the hand-written dispatch.
pub(super) fn DispatchGeneratedMember(
    bindings: &DOMJavaScriptBindings,
    document: &dom::Document,
    index: usize,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<GeneratedOperation> {
    let table = GeneratedBindings();
    let registry = &table.registry;
    let rank = |name: &str| table.Area(name).map_or(0, IDLArea::Rank);
    let mut selected: Option<&IDLInterfaceEntry> = None;
    for &entry in registry.Declaring(member) {
        if !NodeImplements(entry.name, document, index) {
            continue;
        }
        let derived = |current: &IDLInterfaceEntry| {
            registry.Inherits(entry.name, current.name) || rank(entry.name) > rank(current.name)
        };
        if selected.map_or(true, derived) {
            selected = Some(entry);
        }
    }
    let selected = selected?.name;
    match table.Area(selected)? {
        IDLArea::Dom => webapi_dom::bindings::Dispatch(
            selected, document, index, receiver, operation, member, arguments, bindings,
        )
        .map(GeneratedOperation::Dom),
        IDLArea::Html => webapi_html::bindings::Dispatch(
            selected, document, index, receiver, operation, member, arguments,
        )
        .map(GeneratedOperation::Html),
        IDLArea::Canvas => webapi_canvas::bindings::Dispatch(
            selected, document, index, receiver, operation, member, arguments, bindings,
        )
        .map(GeneratedOperation::Canvas),
        IDLArea::Css | IDLArea::Events | IDLArea::Fetch | IDLArea::WebGL => None,
    }
}

impl DOMJavaScriptBindings {
    /// Finish a generated member of a node receiver after the document
    /// borrow is released: emit its mutation, run its deferred validity
    /// work, return its result.
    pub(super) fn RunGenerated(&self, receiver: HostObjectId, operation: GeneratedOperation) -> HostResult {
        use webapi_html::bindings::HTMLOperation;
        match operation {
            GeneratedOperation::Dom(webapi_dom::bindings::NodeOperation::Operation(operation)) => {
                webapi_dom::operations::Run(&self.emit_mutation, operation)
            }
            GeneratedOperation::Dom(webapi_dom::bindings::NodeOperation::PointerCapture {
                operation,
                pointer_id,
                element,
            }) => self.RunPointerCapture(operation, pointer_id, element),
            GeneratedOperation::Dom(webapi_dom::bindings::NodeOperation::Deferred(request)) => {
                self.RunNodeRequest(receiver, request)
            }
            GeneratedOperation::Html(HTMLOperation::Done(result)) => result,
            // HTMLSelectElement::options: the receiver's cached live
            // collection (NodeListsNodeData).
            GeneratedOperation::Html(HTMLOperation::LiveCollection { kind }) => {
                Self::value(HostValue::Object(self.collection(receiver, kind, "")))
            }
            GeneratedOperation::Canvas(webapi_canvas::bindings::CanvasOperation::Done(result)) => {
                result
            }
            // HTMLCanvasElement::setWidth / setHeight: the content
            // attribute mutation.
            GeneratedOperation::Canvas(webapi_canvas::bindings::CanvasOperation::Mutate {
                mutation,
                result,
            }) => {
                (self.emit_mutation.borrow_mut())(&mutation);
                result
            }
            // A dialog / popover algorithm's DOMException becomes the
            // script exception (`popup_error`).
            GeneratedOperation::Html(HTMLOperation::Mutate {
                mutation,
                result,
                popup_exceptions,
            }) => webapi_dom::operations::Run(
                &self.emit_mutation,
                webapi_dom::operations::DOMOperation::Mutate {
                    mutation,
                    result,
                    trace: true,
                    catch_dom_exception: popup_exceptions,
                },
            ),
            // Image() / Audio(): the new element and its attributes.
            GeneratedOperation::Html(HTMLOperation::MutateAll { mutations, result }) => {
                for mutation in &mutations {
                    (self.emit_mutation.borrow_mut())(mutation);
                }
                result
            }
            // TextControlElement::setRangeText (text_control_element.cc:
            // 413-479): the value write through the DOM owner, then the
            // selection through the frame's Interaction.
            GeneratedOperation::Html(HTMLOperation::TextSelection(
                webapi_html::text_control_selection::SelectionRequest::SetRangeText {
                    replacement,
                    range,
                    mode,
                },
            )) => {
                let value: Vec<u16> = {
                    let owner = self.document.borrow();
                    let document = owner.GetDocument();
                    document
                        .FindNodeById(receiver)
                        .map(|index| document.ControlValueUTF16(index).to_vec())
                        .unwrap_or_default()
                };
                let replacement: Vec<u16> = match replacement.Units() {
                    Some(units) => units.to_vec(),
                    None => replacement.ToText().encode_utf16().collect(),
                };
                let host = self.TextControlSelectionHost();
                let emit = self.emit_mutation.clone();
                webapi_html::text_control_selection::RunSetRangeText(
                    &replacement,
                    range,
                    mode,
                    receiver,
                    &value,
                    &|id| host.as_ref().and_then(|host| (host.read)(id)),
                    &|id, start, end, backward| {
                        host.as_ref()
                            .is_some_and(|host| (host.write)(id, start, end, backward))
                    },
                    &mut |mutation| (emit.borrow_mut())(mutation),
                )
            }
            // TextControlElement selection through the frame's Interaction
            // (its retained SelectionState).
            GeneratedOperation::Html(HTMLOperation::TextSelection(request)) => {
                let host = self.TextControlSelectionHost();
                webapi_html::text_control_selection::Run(
                    request,
                    receiver,
                    &|id| host.as_ref().and_then(|host| (host.read)(id)),
                    &|id, start, end, backward| {
                        host.as_ref()
                            .is_some_and(|host| (host.write)(id, start, end, backward))
                    },
                )
            }
            GeneratedOperation::Html(HTMLOperation::FormValidation { member, arguments }) => {
                let emit = self.emit_mutation.clone();
                webapi_html::form_validation::CallFormValidation(
                    &self.document,
                    &self.form_validation_state,
                    &mut |mutation| (emit.borrow_mut())(mutation),
                    receiver,
                    member,
                    &arguments,
                )
            }
            // checkValidity / reportValidity run the FormValidationHandler
            // door from `PrepareInvocation`, which needs the runtime; a
            // direct host call has none.
            GeneratedOperation::Html(HTMLOperation::CheckValidity { .. }) => {
                Self::type_error("Native validation dispatcher required")
            }
        }
    }
}

impl DOMJavaScriptBindings {
    /// The constructor of generated interface `interface` (`new
    /// Text(data)`, or a legacy factory function's name: `Image`), called
    /// by its constructor member function with the converted arguments
    /// `rest`. [CallWith=Document]: the window's document creates the
    /// object.
    pub(super) fn IDLConstruct(&mut self, interface: &str, rest: &[HostValue]) -> HostResult {
        // The events area's constructors (Event::Create, CustomEvent,
        // UIEvent, MouseEvent, EventTarget::Create).
        if GeneratedBindings().Area(interface) == Some(IDLArea::Events) {
            let interface = interface.to_owned();
            return webapi_events::bindings::Dispatch(
                &interface,
                self,
                0,
                IDLOperation::Construct,
                "constructor",
                rest,
            )
            .filter(|result| result.handled)
            .unwrap_or_else(|| Self::type_error("Illegal constructor"));
        }
        let root = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.Node(document.Root()).Id()
        };
        // [LegacyFactoryFunction] Image() / Audio() / Option() (webapi_html).
        if matches!(interface, "Image" | "Audio" | "Option") {
            let operation = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                webapi_html::bindings::ConstructFactory(
                    interface,
                    document,
                    document.Root(),
                    root,
                    rest,
                )
            };
            return match operation {
                Some(operation) => self.RunGenerated(root, GeneratedOperation::Html(operation)),
                None => Self::type_error("Illegal constructor"),
            };
        }
        if let Some(result) =
            self.ConstructGeometry(interface, IDLOperation::Construct, "constructor", rest)
        {
            return result;
        }
        if interface == "CSSStyleSheet" {
            return self.ConstructCSSStyleSheet(rest);
        }
        if interface == "FontFace" {
            return self.ConstructFontFace(rest);
        }
        if let Some(result) = self.ConstructDOMObject(interface, rest) {
            return result;
        }
        let operation = {
            let owner = self.document.borrow();
            webapi_dom::bindings::Construct(interface, owner.GetDocument(), rest)
        };
        match operation {
            Some(operation) => webapi_dom::operations::Run(&self.emit_mutation, operation),
            None => Self::type_error("Illegal constructor"),
        }
    }
}
