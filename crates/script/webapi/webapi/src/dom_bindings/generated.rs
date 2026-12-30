//! The realm's generated WebIDL registry (every area's webidl_codegen
//! entries; Blink's WrapperTypeInfo table), the area of each registered
//! interface, the most-derived generated dispatch of a node receiver and
//! the generated constructors (`__idlConstruct`).
use super::*;
use webapi_bindings::idl::IDLDeclaration;
use memory_allocator::MemoryAllocator;

type InterfaceMap<T> = std::collections::HashMap<
    &'static str, T, foundation::TrustedIdentityBuildHasher, MemoryAllocator,
>;

static TABLE_OWNER: std::sync::OnceLock<MemoryAllocator> = std::sync::OnceLock::new();

/// For hosts that own the entire runtime. Both immutable lookup tables are
/// shared by all realms. The first access fixes their owner, even if untracked.
pub fn set_binding_table_allocator(owner: MemoryAllocator) -> Result<(), MemoryAllocator> {
    TABLE_OWNER.set(owner)
}

fn interface_map<T>() -> InterfaceMap<T> {
    let owner = TABLE_OWNER.get_or_init(Default::default);
    InterfaceMap::with_hasher_in(Default::default(), owner.clone())
}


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
            IDLArea::Css | IDLArea::Events | IDLArea::Fetch => 0,
        }
    }
}

pub(crate) struct GeneratedBindingTable {
    pub(crate) registry: IDLRegistry,
    // Probed by interface name on every host call: WTF-style string hashing.
    areas: InterfaceMap<IDLArea>,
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
            registry: IDLRegistry::new_in(TABLE_OWNER.get_or_init(Default::default).clone()),
            areas: interface_map(),
        };
        for (area, entries) in [
            (IDLArea::Events, webapi_events::bindings::INTERFACES),
            (IDLArea::Events, if crate::modules::WebAnimations::AVAILABLE {
                webapi_events::idl::WEB_ANIMATIONS_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Dom, webapi_dom::bindings::INTERFACES),
            (IDLArea::Dom, if crate::modules::SVGDOM::AVAILABLE {
                webapi_dom::idl::SVG_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Dom, if crate::modules::DOMGeometry::AVAILABLE {
                webapi_dom::idl::DOM_GEOMETRY_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Dom, if crate::modules::XPath::AVAILABLE {
                webapi_dom::idl::XPATH_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Html, webapi_html::bindings::INTERFACES),
            (IDLArea::Html, if crate::modules::HTMLMedia::AVAILABLE {
                webapi_html::idl::HTML_MEDIA_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Css, webapi_css::bindings::INTERFACES),
            // Native receiver dispatch only. The Window's installed
            // interfaces are selected separately by WebApiFeatures.
            (IDLArea::Css, if dom::font_loading::FONT_LOADING_API {
                webapi_css::idl::FONT_LOADING_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Fetch, webapi_fetch::bindings::INTERFACES),
            (IDLArea::Fetch, if crate::modules::StreamPipes::AVAILABLE {
                webapi_fetch::streams::STREAM_PIPES_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Fetch, if crate::modules::URLPattern::AVAILABLE {
                webapi_fetch::url_pattern::URL_PATTERN_INTERFACES
            } else {
                &[]
            }),
            (IDLArea::Canvas, webapi_canvas::bindings::INTERFACES),
            (IDLArea::Canvas, if crate::modules::Canvas2D::AVAILABLE {
                webapi_canvas::idl::CANVAS_2D_INTERFACES
            } else {
                &[]
            }),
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
    static TABLE: std::sync::OnceLock<InterfaceMap<&'static IDLInterfaceEntry>> =
        std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| {
            let mut table = interface_map();
            for entries in [
                webapi_events::bindings::INTERFACES,
                webapi_dom::bindings::INTERFACES,
                webapi_css::bindings::INTERFACES,
                webapi_html::bindings::INTERFACES,
                webapi_window::bindings::INTERFACES,
                webapi_fetch::bindings::INTERFACES,
                webapi_canvas::bindings::INTERFACES,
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
        | None => false,
    }
}

/// `NodeImplements` with `area`, which must be
/// `GeneratedBindings().Area(interface)`, already resolved (a generated
/// getter's `GetterPlan` resolves it once per attribute): the same match
/// on the same value. Only the getter path calls it, so `NodeImplements`
/// keeps its own body (and inlining) on every other path.
pub(crate) fn NodeImplementsIn(
    area: Option<IDLArea>,
    interface: &str,
    document: &dom::Document,
    index: usize,
) -> bool {
    match area {
        Some(IDLArea::Dom) => webapi_dom::bindings::Implements(interface, document, index),
        Some(IDLArea::Html) => webapi_html::bindings::Implements(interface, document, index),
        // Event-family members of a node (EventTarget) are the events
        // area's (`DispatchEventsMember`), not a node area's.
        Some(IDLArea::Canvas) => webapi_canvas::bindings::Implements(interface, document, index),
        Some(IDLArea::Css)
        | Some(IDLArea::Events)
        | Some(IDLArea::Fetch)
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
    let mut selected: Option<IDLDeclaration> = None;
    for &entry in registry.Declaring(member) {
        let name = entry.interface.name;
        if !NodeImplements(name, document, index) {
            continue;
        }
        let derived = |current: IDLDeclaration| {
            registry.Inherits(name, current.interface.name) || rank(name) > rank(current.interface.name)
        };
        if selected.map_or(true, derived) {
            selected = Some(entry);
        }
    }
    let selected = selected?;
    DispatchInArea(
        table.Area(selected.interface.name)?, selected, bindings, document, index,
        receiver, operation, arguments,
    )
}

/// Both the cached getter plan and dynamic operation lookup select a
/// declaration. Carry its own index all the way to the generated callback.
fn DispatchInArea(
    area: IDLArea,
    declaration: IDLDeclaration,
    bindings: &DOMJavaScriptBindings,
    document: &dom::Document,
    index: usize,
    receiver: HostObjectId,
    operation: IDLOperation,
    arguments: &[HostValue],
) -> Option<GeneratedOperation> {
    let selected = declaration.interface.name;
    let member = declaration.member;
    match area {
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
        IDLArea::Css | IDLArea::Events | IDLArea::Fetch => None,
    }
}

/// The most declaring interfaces of one member a `GetterPlan` resolves
/// (the pairwise most-derived relation is one `u16` mask per entry).
const GETTER_PLAN_DECLARING: usize = 16;

/// What a generated attribute getter (`__domAttributeGetter(receiver,
/// interface, member)`) needs of its (interface, member) pair alone,
/// resolved once per pair instead of by name on every call. Blink binds
/// one C++ callback per attribute at bootstrap (bind_gen attribute.py
/// `make_attribute_get_callback_def`), whose WrapperTypeInfo and declaring
/// interface are compile-time constants; no per-call name resolution has
/// a Blink counterpart.
///
/// Every field is a pure function of the pair over `GeneratedBindings()`,
/// a `OnceLock` table that is never changed once built, so a plan stays
/// exact for its pair for the rest of the process; nothing that depends
/// on the receiver (which node, its most-derived interface) is in it.
#[derive(Clone, Copy)]
pub(super) struct GetterPlan {
    /// `GeneratedBindings().Area(interface)`.
    pub(super) interface_area: Option<IDLArea>,
    /// `DOMJavaScriptBindings::EventsAreaDeclares(member)`.
    pub(super) events_declares: bool,
    /// The declaring interfaces of `member`, when there are at most
    /// `GETTER_PLAN_DECLARING`.
    declaring: Option<DeclaringPlan>,
}

/// `GeneratedBindings().registry.Declaring(member)` with what
/// `DispatchGeneratedMember`'s selection asks of each entry by name.
#[derive(Clone, Copy)]
struct DeclaringPlan {
    /// The registry's slice, in its order.
    entries: &'static [IDLDeclaration],
    /// `GeneratedBindings().Area(entries[i].interface.name)`.
    areas: [Option<IDLArea>; GETTER_PLAN_DECLARING],
    /// Bit `j` of `derived[i]`: `DispatchGeneratedMember`'s `derived` of
    /// entry `i` over the current selection `j`, `registry.Inherits(
    /// entries[i].interface.name, entries[j].interface.name) || rank(i) > rank(j)`.
    derived: [u16; GETTER_PLAN_DECLARING],
}

impl GetterPlan {
    /// The plan of the pair (`interface`, `member`), from the thread's
    /// small cache: a direct-mapped table of pairs compared by string
    /// equality (never by pointer), so a hit is the plan `Compute` would
    /// build and a collision only recomputes.
    pub(super) fn For(interface: &str, member: &str) -> GetterPlan {
        struct Slot {
            interface: Box<str>,
            member: Box<str>,
            plan: GetterPlan,
        }
        const SLOTS: usize = 64;
        const EMPTY: Option<Slot> = None;
        thread_local! {
            static PLANS: std::cell::RefCell<[Option<Slot>; SLOTS]> =
                const { std::cell::RefCell::new([EMPTY; SLOTS]) };
        }
        let slot = {
            let byte = |bytes: &[u8], at: usize| bytes.get(at).map_or(0, |&byte| usize::from(byte));
            let (i, m) = (interface.as_bytes(), member.as_bytes());
            m.len()
                .wrapping_mul(7)
                .wrapping_add(byte(m, 0).wrapping_mul(3))
                .wrapping_add(byte(m, m.len() / 2).wrapping_mul(5))
                .wrapping_add(byte(m, m.len().wrapping_sub(1)))
                .wrapping_add(i.len().wrapping_mul(11))
                .wrapping_add(byte(i, i.len() / 2).wrapping_mul(13))
                % SLOTS
        };
        PLANS
            .try_with(|plans| {
                // Compute reads only the static tables, so nothing below
                // reenters this cache; a failed borrow just computes.
                let Ok(mut plans) = plans.try_borrow_mut() else {
                    return Self::Compute(interface, member);
                };
                if let Some(cached) = &plans[slot] {
                    if &*cached.interface == interface && &*cached.member == member {
                        return cached.plan;
                    }
                }
                let plan = Self::Compute(interface, member);
                plans[slot] = Some(Slot {
                    interface: interface.into(),
                    member: member.into(),
                    plan,
                });
                plan
            })
            .unwrap_or_else(|_| Self::Compute(interface, member))
    }

    /// The plan of (`interface`, `member`), each field computed exactly as
    /// the name-keyed code it replaces computes it.
    fn Compute(interface: &str, member: &str) -> GetterPlan {
        let table = GeneratedBindings();
        let registry = &table.registry;
        let entries = registry.Declaring(member);
        let declaring = (entries.len() <= GETTER_PLAN_DECLARING).then(|| {
            let mut areas = [None; GETTER_PLAN_DECLARING];
            for (i, entry) in entries.iter().enumerate() {
                areas[i] = table.Area(entry.interface.name);
            }
            let rank = |i: usize| areas[i].map_or(0, IDLArea::Rank);
            let mut derived = [0u16; GETTER_PLAN_DECLARING];
            for i in 0..entries.len() {
                for j in 0..entries.len() {
                    if registry.Inherits(entries[i].interface.name, entries[j].interface.name) || rank(i) > rank(j) {
                        derived[i] |= 1u16 << j;
                    }
                }
            }
            DeclaringPlan {
                entries,
                areas,
                derived,
            }
        });
        GetterPlan {
            interface_area: table.Area(interface),
            events_declares: DOMJavaScriptBindings::EventsAreaDeclares(member),
            declaring,
        }
    }
}

/// `DispatchGeneratedMember(bindings, document, index, receiver,
/// IDLOperation::Get, member, &[])` with `plan`, the `GetterPlan` of the
/// getter's pair, supplying what that selection resolves by name.
///
/// Equivalent: `plan.declaring` holds the same registry slice in the same
/// order; entry `i`'s `NodeImplements(entry.name, ..)` is
/// `NodeImplementsIn(areas[i], ..)` (the same area lookup, done once);
/// the selection's `derived(current)` for the current selection `j` is
/// bit `j` of `derived[i]` (the same `Inherits` / rank expression, which
/// depends only on the two entries); and the final `table.Area(selected)?`
/// is `areas[selected]?`. Only `NodeImplementsIn` reads the receiver, per
/// call, as before. A member with more declaring interfaces than the plan
/// keeps takes `DispatchGeneratedMember` itself.
pub(super) fn DispatchGeneratedGetter(
    bindings: &DOMJavaScriptBindings,
    document: &dom::Document,
    index: usize,
    receiver: HostObjectId,
    member: &str,
    plan: &GetterPlan,
) -> Option<GeneratedOperation> {
    let Some(declaring) = &plan.declaring else {
        return DispatchGeneratedMember(
            bindings,
            document,
            index,
            receiver,
            IDLOperation::Get,
            member,
            &[],
        );
    };
    let mut selected: Option<usize> = None;
    for (i, entry) in declaring.entries.iter().enumerate() {
        if !NodeImplementsIn(declaring.areas[i], entry.interface.name, document, index) {
            continue;
        }
        if selected.map_or(true, |current| declaring.derived[i] & (1u16 << current) != 0) {
            selected = Some(i);
        }
    }
    let selected = selected?;
    DispatchInArea(
        declaring.areas[selected]?,
        declaring.entries[selected],
        bindings,
        document,
        index,
        receiver,
        IDLOperation::Get,
        &[],
    )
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
        if dom::font_loading::FONT_LOADING_API && interface == "FontFace" {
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
