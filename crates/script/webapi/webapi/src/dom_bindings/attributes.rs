//! Native identity and property access for installed ordinary IDL descriptors.
//!
//! Blink: bindings/scripts/bind_gen/interface.py (member location/receiver),
//! platform/bindings/idl_member_installer.cc (SetAccessorProperty/signature),
//! core/dom/{node,element,character_data}.idl and core/html/forms/*.idl.
//! The JavaScript engine owns property resolution; the DOM remains the only
//! owner of node identity, attributes, control state and typed mutations.
//!
//! What remains here is cross-area routing: the generated getter / setter
//! wire and the brand check (`ImplementsDOMInterface`) select the area that
//! answers a receiver (events, fetch, window, webgpu, css, html, dom,
//! webgl), which no single area may name. The answers live in the areas
//! (`webapi_dom::geometry_wrappers` for Element's CSSOM View attributes,
//! `webapi_dom::bindings::LegacyNodeImplements`,
//! `webapi_html::html_element_text::InnerText`).
use super::*;

impl DOMJavaScriptBindings {
    // IDLMemberInstaller::InstallAttribute installs an actual native accessor
    // on the ordinary prototype. The runtime owns/traces captures; the DOM
    // callback retains declaring-interface validation and property semantics.
    pub(crate) fn PrepareGetter(features: &crate::WebApiFeatures, arguments: &[HostValue]) -> HostContinuation {
        let [HostValue::String(interface), HostValue::String(member), HostValue::Boolean(lenient), ..] =
            arguments
        else {
            return Box::new(|_| Self::type_error("Invalid native getter definition"));
        };
        let binding = HostFunctionBinding {
            name: format!("get {member}"),
            length: 0,
            callback: HostMethodRef {
                receiver: 0,
                name: "__domAttributeGetter".into(),
            },
            data: vec![
                HostValue::String(interface.clone()),
                HostValue::String(member.clone()),
                HostValue::Boolean(*lenient),
            ],
            // The getter's ExceptionContext (kAttributeGet on the declaring
            // interface): "Failed to read the 'm' property from 'I': ".
            exception_context: features.interface(interface).and_then(|entry| {
                webapi_bindings::binding_member::AttributeGetterContext(entry, member)
            }),
        };
        Box::new(move |runtime| runtime.CreateHostFunction(&binding))
    }

    /// A generated native attribute getter (`__domAttributeGetter`). A
    /// [RaisesException] getter's DOMException (the `{exceptionName,
    /// message}` record an operation's wrapper rethrows) is thrown as the
    /// realm's DOMException: a getter has no script wrapper to rethrow it
    /// (Blink's generated attribute callbacks throw through ExceptionState).
    pub(super) fn AttributeGetter(&mut self, arguments: &[HostValue]) -> HostResult {
        let result = self.NativeAttributeGetter(arguments);
        if let HostValue::Record(fields) = &result.value {
            if let [(name_key, name @ (HostValue::String(_) | HostValue::String16(_))), (message_key, message)] =
                fields.as_slice()
            {
                if name_key == "exceptionName" && message_key == "message" {
                    // ExceptionState::ThrowDOMException adds the getter's
                    // ExceptionContext to the message (exception_state.cc).
                    let context = match arguments {
                        [_, HostValue::String(interface), HostValue::String(member), ..] => {
                            self.services.host.web_api.interface(interface).and_then(|entry| {
                                webapi_bindings::binding_member::AttributeGetterContext(entry, member)
                            })
                        }
                        _ => None,
                    };
                    let message = match (context, message) {
                        (Some(context), HostValue::String(text)) => {
                            HostValue::String(context.AddExceptionContext(text))
                        }
                        (Some(context), HostValue::String16(text)) => HostValue::String(
                            context.AddExceptionContext(&String::from_utf16_lossy(text)),
                        ),
                        _ => message.clone(),
                    };
                    let thrown = self.CreateNativeDOMExceptionValues(name.clone(), message);
                    return HostResult {
                        thrown: Some(thrown),
                        ..Default::default()
                    };
                }
            }
        }
        result
    }

    fn NativeAttributeGetter(&mut self, arguments: &[HostValue]) -> HostResult {
        let [receiver, HostValue::String(interface), HostValue::String(member), HostValue::Boolean(lenient), ..] =
            arguments
        else {
            return Self::type_error("Invalid native attribute invocation");
        };
        // What the steps below resolve by name from the (interface, member)
        // pair alone (`GetterPlan`: the interface's area for the brand
        // check, whether an events-area interface declares the member, the
        // member's declaring interfaces for the generated dispatch), once
        // per pair rather than on every call. Pure lookups in the static
        // generated table, so computing them here first changes nothing.
        let plan = GetterPlan::For(interface, member);
        let receiver = match receiver {
            HostValue::Object(object)
                if self.ImplementsDOMInterfaceIn(object.id, interface, plan.interface_area) =>
            {
                object.id
            }
            _ if *lenient => return HostResult::default(),
            _ => return Self::type_error("Illegal invocation"),
        };
        // HTMLOptionsCollection::selectedIndex (html_options_collection.cc:83-85).
        // Brand check the collection first, then ask the owner select. The
        // generated getter plan resolves the declaring interface on that node.
        if interface == "HTMLOptionsCollection" && member == "selectedIndex" {
            let Some(select) = self.OptionsCollectionOwner(receiver) else {
                return Self::type_error("Illegal invocation");
            };
            return self.GeneratedAttributeGetter(select, member, &plan);
        }
        if interface == "RadioNodeList" && member == "value" {
            return self.RadioListValue(receiver, None);
        }
        if interface == "DOMException" {
            return self.DOMExceptionMember(receiver, member);
        }
        // DOMTokenList.length / value (V8DOMTokenList's generated getters
        // call DOMTokenList::length / value directly). The brand check above
        // accepted the receiver as a token list (`ImplementsDOMInterface`
        // answers "DOMTokenList" with `IsTokenList` alone), so every branch
        // below up to the generated getter's token-list dispatch declines:
        // the interface-keyed ones name other interfaces, the CSS table, the
        // collection table and the node arena hold no token list id (the
        // bindings' counter allocates it once, for the store's
        // NativeTokenList), the events area's interfaces, the bound Events
        // (ids from 1 << 63, or from that counter while the Window store is
        // the bindings' own) and the Range / geometry natives answer no
        // NativeTokenList. A new branch that answers a DOMTokenList getter
        // must be placed before this one.
        if interface == "DOMTokenList" && self.OwnsWindowStore() {
            let result = self
                .DispatchGeneratedTokenList(receiver, IDLOperation::Get, member, &[])
                .or_else(|| self.DispatchDOMObject(receiver, IDLOperation::Get, member, &[]))
                .unwrap_or_else(|| Self::type_error("host object no longer exists"));
            return if result.handled {
                result
            } else {
                Self::type_error("Native attribute is not implemented")
            };
        }
        // An Attr's Node attributes (attr.idl: `Attr : Node`).
        if interface == "Node" {
            if let Some(result) = self.AttrNodeMember(receiver, IDLOperation::Get, member, &[]) {
                return result;
            }
        }
        // Host members of the generated Element / Document / ShadowRoot
        // whose objects live in other areas or the Window's store:
        // Element.attributes (NamedNodeMap), FontFaceSource.fonts,
        // DocumentOrShadowRoot.styleSheets / adoptedStyleSheets.
        match (interface.as_str(), member.as_str()) {
            ("Element", "attributes") => return self.ElementAttributes(receiver),
            // Old and detached Documents remain in their own namespace.
            // Read their own URL and origin, never a new Window's document
            // with the same local id (document.cc:5004-5009,6846-6874).
            ("Document", "URL" | "documentURI" | "domain") => return self.get(receiver, member),
            // Document::location returns null without a frame (document.cc:1292-1297).
            ("Document", "location") => return Self::value(HostValue::Null(JavaScriptNull)),
            ("Document", "cookie") => return Self::value(HostValue::String(String::new())),
            ("Document", "fonts") if dom::font_loading::FONT_LOADING_API => {
                return self.DocumentFonts(receiver);
            }
            ("Document" | "ShadowRoot", "styleSheets") => return self.StyleSheetListOf(receiver),
            ("Document" | "ShadowRoot", "adoptedStyleSheets") => {
                return self.AdoptedStyleSheetsOf(receiver)
            }
            _ => {}
        }
        if let Some(result) = self.ElementScrollAttribute(receiver, interface, member, None) {
            return result;
        }
        if let Some(result) = self.HTMLHostAttribute(receiver, interface, member) {
            return result;
        }
        // The generated ElementInternals / CustomStateSet
        // (`element_internals`).
        if matches!(interface.as_str(), "ElementInternals" | "CustomStateSet") {
            let member = member.clone();
            return self
                .DispatchElementInternalsMember(receiver, IDLOperation::Get, &member, &[])
                .unwrap_or_else(|| Self::type_error("Illegal invocation"));
        }
        // The generated ValidityState's flags (`validity_states`).
        if interface == "ValidityState" {
            let member = member.clone();
            return self
                .DispatchValidityState(receiver, IDLOperation::Get, &member, &[])
                .unwrap_or_else(|| Self::type_error("Illegal invocation"));
        }
        // Attributes of the generated CSS interfaces (`css_wrappers`), then
        // of the generated events-area interfaces, then the generated
        // getter of the area that owns the receiver. A node receiver is no
        // CSS wrapper (the CSS wrapper table's ids are allocated from
        // 1 << 62, never a node's arena id), so its getter skips that
        // probe, as Blink's generated callback reaches the receiver's own
        // C++ getter without trying other wrapper types.
        let css = if self.IsNodeWrapper(receiver) {
            None
        } else {
            self.DispatchCSS(receiver, IDLOperation::Get, member, &[])
        };
        let result = match css {
            Some(result) => result,
            None => match self.DispatchEventsAttribute(receiver, member, plan.events_declares) {
                Some(result) => result,
                None => self.GeneratedAttributeGetter(receiver, member, &plan),
            },
        };
        if result.handled {
            result
        } else {
            Self::type_error("Native attribute is not implemented")
        }
    }

    /// The generated getter of `member` (an installed IDL attribute whose
    /// interface `receiver` implements) in the area that owns the
    /// receiver: Blink's generated attribute callback calls the
    /// receiver's C++ getter (bind_gen attribute.py
    /// `make_attribute_get_callback_def`), so no member-name routing
    /// remains here. `plan` is the getter's `GetterPlan`.
    fn GeneratedAttributeGetter(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        plan: &GetterPlan,
    ) -> HostResult {
        // A node: the most derived generated interface that declares the
        // attribute, in its area (dom, html, canvas). Asked first: a node's
        // arena id is never a bound Event's (1 << 63 up) or a live
        // collection's (1 << 62 up) wrapper id, so the probes below answer
        // no node. One Document read decides it: `true` reads it with
        // try_borrow and answers `None` exactly when `IsNodeWrapper` would
        // be false (the Document borrowed, or no node with this id), so the
        // node check and the node's dispatch share one lookup.
        if let Some(result) = self.GeneratedNodeAttributeGetter(receiver, member, plan, true) {
            return result;
        }
        // A bound Event whose generated getter declines (UIEvent.view
        // projecting a WindowProxy of another realm, or a dispatch-state
        // read of the wrapper): the events area's projection of its
        // translated Event (`realm_events::GetBoundEvent`).
        if let Some(result) = webapi_events::realm_events::GetBoundEvent(&*self, receiver, member) {
            return result;
        }
        // NodeList / HTMLCollection / HTMLOptionsCollection: the generated
        // collection getters over the live collection's current members
        // (`webapi_dom::collection_binding`; HTMLOptionsCollection's length
        // is HTMLCollection::length, html_options_collection.h).
        let collection = {
            let collections = self.collections.borrow();
            collections.get(&receiver).map(|collection| {
                let nodes = self.collection_nodes(collection);
                let interface = CollectionDispatchInterface(&collection.kind);
                self.DispatchCollection(interface, &nodes, IDLOperation::Get, member, &[])
            })
        };
        if let Some(result) = collection {
            return result.unwrap_or_else(Self::unhandled);
        }
        // A node the first check could not read (the Document was borrowed).
        if let Some(result) = self.GeneratedNodeAttributeGetter(receiver, member, plan, false) {
            return result;
        }
        // The DOM area's other wrappers: live Ranges, the geometry
        // interfaces, DOMTokenLists and its platform objects
        // (`dom_objects`).
        self.DispatchGeneratedRange(receiver, IDLOperation::Get, member, &[])
            .or_else(|| self.DispatchGeneratedGeometry(receiver, IDLOperation::Get, member, &[]))
            .or_else(|| self.DispatchGeneratedTokenList(receiver, IDLOperation::Get, member, &[]))
            .or_else(|| self.DispatchDOMObject(receiver, IDLOperation::Get, member, &[]))
            .unwrap_or_else(|| Self::type_error("host object no longer exists"))
    }

    /// The generated getter of `member` on node `receiver`: the most derived
    /// generated interface that declares it and that the node implements,
    /// in its area (dom, html, canvas). `None` when `receiver` is no node
    /// of this Document, or, with `try_borrow`, while the Document is
    /// borrowed (as `IsNodeWrapper` answers then). `plan` is the getter's
    /// `GetterPlan` (`DispatchGeneratedGetter`).
    fn GeneratedNodeAttributeGetter(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        plan: &GetterPlan,
        try_borrow: bool,
    ) -> Option<HostResult> {
        let operation = {
            let owner = if try_borrow {
                self.document.try_borrow().ok()?
            } else {
                self.document.borrow()
            };
            let document = owner.GetDocument();
            document.FindNodeById(receiver).map(|index| {
                DispatchGeneratedGetter(&*self, document, index, receiver, member, plan)
            })
        }?;
        Some(match operation {
            Some(operation) => self.RunGenerated(receiver, operation),
            None => Self::unhandled(),
        })
    }

    /// Whether `receiver` is a node wrapper of this Document (its arena
    /// id); `false` while the Document is borrowed, so the caller keeps its
    /// full routing.
    pub(super) fn IsNodeWrapper(&self, receiver: HostObjectId) -> bool {
        self.document
            .try_borrow()
            .is_ok_and(|owner| owner.GetDocument().FindNodeById(receiver).is_some())
    }

    /// An attribute of the generated events-area interfaces
    /// (`DispatchEventsMember`). Its most-derived selection accepts only an
    /// events-area interface that declares `member`; when none does, it
    /// answers no receiver, so the getter skips it without the per-entry
    /// area scan (most node attributes: nodeType, parentElement, ...).
    /// `declares` is `EventsAreaDeclares(member)`, which depends on the
    /// member alone (the getter's `GetterPlan` resolves it once).
    fn DispatchEventsAttribute(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        declares: bool,
    ) -> Option<HostResult> {
        if !declares {
            return None;
        }
        self.DispatchEventsMember(receiver, IDLOperation::Get, member, &[])
    }

    /// Whether an interface of the events area declares `member`. When none
    /// does, `DispatchEventsMember` answers `None` for every receiver and
    /// operation without effect: its `MostDerivedDeclaring` accepts only an
    /// entry of the core or optional event interfaces among the entries
    /// declaring `member` (testing that before the receiver's `Implements`),
    /// and those are exactly the entries whose area is `IDLArea::Events`
    /// (`GeneratedBindings` registers each area's entries under its area,
    /// and the registry rejects a name registered twice). A hash lookup
    /// here replaces the scan of the events area's interface list per
    /// declaring entry.
    pub(super) fn EventsAreaDeclares(member: &str) -> bool {
        let table = GeneratedBindings();
        table
            .registry
            .Declaring(member)
            .iter()
            .any(|entry| table.Area(entry.interface.name) == Some(IDLArea::Events))
    }

    pub(super) fn UsesOrdinaryNodeProperties(&self, receiver: HostObjectId) -> bool {
        // Prototype registration marks the installed public binding surface.
        // Preserve the raw host protocol for embedders before bootstrap only.
        self.prototypes.contains_key("Node") && self.node(receiver).is_some()
    }

    pub(super) fn ImplementsDOMInterface(&self, receiver: HostObjectId, interface: &str) -> bool {
        // A node wrapper of this Document and a node interface it
        // implements: V8Node::HasInstance / V8HTMLElement::HasInstance read
        // the wrapper's own WrapperTypeInfo chain (wrapper_type_info.h
        // WrapperTypeInfo::IsSubclass), never every other kind of object.
        // A node's wrapper id is its monotonic id in the Document arena.
        // Every other wrapper id of these bindings comes
        // from a disjoint range (the global is 0, WebGL wrappers count from
        // 1 << 60, collections, records, CSSOM and Window-store wrappers
        // from 1 << 62, bound Events from 1 << 63), so no receiver-keyed
        // check below answers a node id. No name-keyed check below names an
        // interface `NodeImplements` accepts (the dom / html / canvas node
        // interfaces) except "Node", whose `DOMObjectImplements` answers
        // `None` for a node id. The positive answer is therefore the tail's;
        // every other case keeps the full routing below.
        if let Ok(owner) = self.document.try_borrow() {
            let document = owner.GetDocument();
            if document
                .FindNodeById(receiver)
                .is_some_and(|index| NodeImplements(interface, document, index))
            {
                return true;
            }
        }
        self.ImplementsDOMInterfaceTail(receiver, interface)
    }

    /// `ImplementsDOMInterface` for a generated getter, with `area`, which
    /// must be `GeneratedBindings().Area(interface)`, already resolved
    /// (the getter's `GetterPlan` resolves it once per attribute). The node
    /// check is `ImplementsDOMInterface`'s with `NodeImplements(interface,
    /// ..)` as `NodeImplementsIn(area, interface, ..)` (the same area
    /// lookup, done once); the rest is the same tail. Only the getter
    /// takes this path; every other caller keeps `ImplementsDOMInterface`,
    /// whose area lookups stay where they were (lazy).
    pub(super) fn ImplementsDOMInterfaceIn(
        &self,
        receiver: HostObjectId,
        interface: &str,
        area: Option<IDLArea>,
    ) -> bool {
        if let Ok(owner) = self.document.try_borrow() {
            let document = owner.GetDocument();
            if document
                .FindNodeById(receiver)
                .is_some_and(|index| NodeImplementsIn(area, interface, document, index))
            {
                return true;
            }
        }
        self.ImplementsDOMInterfaceTail(receiver, interface)
    }

    /// `ImplementsDOMInterface` after its node check: every case the node
    /// check did not answer `true`. Inlined into both callers so
    /// `ImplementsDOMInterface` compiles as the one function it was.
    #[inline(always)]
    fn ImplementsDOMInterfaceTail(&self, receiver: HostObjectId, interface: &str) -> bool {
        // A NavigateEvent of the Window store implements Event
        // (navigate_event.idl: `interface NavigateEvent : Event`).
        if interface == "Event"
            && self.native_record_classes.borrow().get(&receiver) == Some(&"NavigateEvent")
        {
            return true;
        }
        // The generated DOMException (webapi_dom dom_exception.idl): a
        // native DOMException record.
        if interface == "DOMException" {
            return self.native_record_classes.borrow().get(&receiver) == Some(&"DOMException");
        }
        // EventTarget and the Event family (`webapi_events::bindings`).
        if GeneratedBindings().Area(interface) == Some(IDLArea::Events) {
            return webapi_events::bindings::Implements(interface, self, receiver);
        }
        // AbortController / AbortSignal and Trusted Types
        // (`webapi_fetch::bindings`): the native object's interface.
        if GeneratedBindings().Area(interface) == Some(IDLArea::Fetch) {
            return self.FetchImplements(receiver, interface);
        }
        // DOMRectReadOnly / DOMRect / DOMRectList wrappers (`geometry_wrappers`).
        if webapi_dom::geometry::IsGeometryInterface(interface) {
            return self.GeometryImplements(receiver, interface);
        }
        if interface == "DOMTokenList" {
            return self.IsTokenList(receiver);
        }
        if matches!(interface, "TextTrackList" | "TextTrack" | "TextTrackCueList") {
            return self.TrackInterface(receiver) == Some(interface);
        }
        if interface == "ValidityState" {
            return self.IsValidityState(receiver);
        }
        // The Window's CustomElementRegistry (webapi_html
        // custom_element_registry.idl).
        if interface == "CustomElementRegistry" {
            return self.IsCustomElementRegistry(receiver);
        }
        if let Some(implements) = self.ElementInternalsImplements(receiver, interface) {
            return implements;
        }
        // NodeList / HTMLCollection / HTMLOptionsCollection (generated, host
        // members): a live collection of the facade's table.
        if matches!(
            interface,
            "NodeList" | "RadioNodeList" | "HTMLCollection" | "HTMLAllCollection" | "HTMLOptionsCollection" | "HTMLFormControlsCollection"
        ) {
            return self.collections.borrow().get(&receiver).is_some_and(|collection| {
                let name = CollectionInterfaceName(&collection.kind);
                name == interface
                    || (interface == "NodeList" && name == "RadioNodeList")
                    || (interface == "HTMLCollection"
                        && matches!(name, "HTMLOptionsCollection" | "HTMLFormControlsCollection"))
            });
        }
        // TreeWalker, NodeIterator, MutationObserver, MutationRecord,
        // XMLSerializer, DOMImplementation, StaticRange and Selection
        // (`dom_objects`); a live Range answers the range interfaces below.
        if Self::IsDOMObjectInterface(interface) {
            if let Some(implements) = self.DOMObjectImplements(receiver, interface) {
                return implements;
            }
        }
        // CloseWatcher wrappers (webapi_html close_watcher.idl).
        if interface == "CloseWatcher" {
            return self.CloseWatcherImplements(receiver);
        }
        // The Window's History (webapi_window history.idl).
        if interface == "History" {
            return self.HistoryImplements(receiver);
        }
        // requestIdleCallback's IdleDeadlines (webapi_window idle_deadline.idl).
        if interface == "IdleDeadline" {
            return self.IdleDeadlineImplements(receiver);
        }
        // The Window's Performance, its entries, observers and entry lists
        // (webapi_window performance*.idl).
        if webapi_window::performance::PerformanceInterface(interface).is_some() {
            return self.PerformanceObjectImplements(receiver, interface);
        }
        // The Window's Animation / KeyframeEffect / DocumentTimeline
        // (webapi_animation).
        if let Some(implements) = self.AnimationImplements(receiver, interface) {
            return implements;
        }
        if let Some(implements) = self.supplements.iter().find_map(|s| s.implements(receiver, interface)) {
            return implements;
        }
        // The Document's Path2D objects (webapi_canvas path_2d.idl).
        if crate::modules::Canvas2D::AVAILABLE && self.canvas_modules.drawing {
            if let Some(implements) =
                webapi_canvas::path_2d::Implements(&*self.native_store, receiver, interface)
            {
                return implements;
            }
        }
        // The Document's 2D contexts, gradients, patterns, TextMetrics and
        // ImageData (webapi_canvas canvas_rendering_context_2d.idl ...).
        if self.canvas_modules.any() {
            if let Some(implements) = webapi_canvas::canvas_rendering_context_2d::Implements(
                &*self.native_store,
                receiver,
                interface,
            ) {
                return implements;
            }
        }
        // The Window's Storage areas (webapi_window storage.idl).
        if interface == "Storage" {
            return self.StorageImplements(receiver);
        }
        // The Window's MediaQueryLists (webapi_window media_query_list.idl).
        if interface == "MediaQueryList" {
            return self.MediaQueryListImplements(receiver);
        }
        // The Window's supplements (webapi_window `window_supplements`).
        if let Some(implements) = self.SupplementImplements(receiver, interface) {
            return implements;
        }
        if let Some(implements) = self.CSSImplements(receiver, interface) {
            return implements;
        }
        if webapi_dom::bindings::IsRangeInterface(interface) {
            return self.IsNativeRange(receiver);
        }
        if let Some(implements) = self.canvas_contexts.iter().find_map(|c| c.implements(receiver, interface)) {
            return implements;
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            return false;
        };
        if GeneratedInterfaces().Interface(interface).is_some() {
            return NodeImplements(interface, document, index);
        }
        webapi_dom::bindings::LegacyNodeImplements(document, index, interface)
    }

    /// The host attributes of the generated HTML interfaces (webapi_html
    /// build.rs `host` lists) that the facade answers: HTMLElement's CSSOM
    /// View offsets (the Layout metric door), the listed elements'
    /// ValidityState, HTMLFormElement's elements / length (the
    /// form-controls collection), HTMLIFrameElement.sandbox and the
    /// relList / sizes / blocking / htmlFor lists (the element's
    /// DOMTokenLists over their attributes).
    fn HTMLHostAttribute(
        &mut self,
        receiver: HostObjectId,
        interface: &str,
        member: &str,
    ) -> Option<HostResult> {
        match (interface, member) {
            // html_element.cc offsetTopForBinding ... offsetHeightForBinding.
            ("HTMLElement", "offsetTop" | "offsetLeft" | "offsetWidth" | "offsetHeight") => {
                Some(self.UsedMetric(receiver, member))
            }
            // html_element.idl:65 `[ImplementedAs=unclosedOffsetParent]
            // readonly attribute Element? offsetParent`.
            ("HTMLElement", "offsetParent") => Some(self.UnclosedOffsetParent(receiver)),
            // html_image_element.cc:668-708 width() / height() of a rendered
            // image; without a LayoutObject the generated native getter
            // answers (`webapi_html::image_element`).
            ("HTMLImageElement", "width" | "height") => {
                self.ImageLayoutBoxDimension(receiver, member)
            }
            (
                "HTMLInputElement" | "HTMLSelectElement" | "HTMLTextAreaElement"
                | "HTMLButtonElement" | "HTMLFieldSetElement" | "HTMLObjectElement"
                | "HTMLOutputElement",
                "validity",
            ) => Some(self.ValidityStateFor(receiver)),
            // LabelableElement::labels (labelable_element.cc): the element's
            // LabelsNodeList, a live collection of the live collection table.
            (
                "HTMLInputElement" | "HTMLSelectElement" | "HTMLTextAreaElement"
                | "HTMLButtonElement" | "HTMLMeterElement" | "HTMLOutputElement"
                | "HTMLProgressElement",
                "labels",
            ) => Some(Self::value(HostValue::Object(self.collection(receiver, "labels", "")))),
            // HTMLInputElement::files (html_input_element.cc): the file
            // input's FileList (FileInputType::Files), null for another type.
            ("HTMLInputElement", "files") => Some(self.InputFilesOf(receiver)),
            // LinkStyle::sheet (HTMLStyleElement / HTMLLinkElement::sheet,
            // style_element.cc / link_style.cc): the owner's sheet in its
            // tree scope's style sheet list, null without one.
            ("HTMLStyleElement" | "HTMLLinkElement", "sheet") => Some(self.OwnedStyleSheet(receiver)),
            // HTMLFormElement::elements ([SameObject]
            // HTMLFormControlsCollection) and length (its length).
            ("HTMLFormElement", "elements") => Some(Self::value(HostValue::Object(
                self.collection(receiver, "formControls", ""),
            ))),
            ("HTMLFormElement", "length") => {
                let collection = self.collection(receiver, "formControls", "");
                let length = {
                    let collections = self.collections.borrow();
                    collections
                        .get(&collection.id)
                        .map_or(0, |collection| self.collection_nodes(collection).len())
                };
                Some(Self::value(HostValue::Number(length as f64)))
            }
            ("HTMLIFrameElement", "sandbox") => Some(self.TokenListFor(receiver, "sandbox")),
            // relList: the element's [SameObject] RelList over `rel`
            // (html_link_element.cc:66; html_anchor_element.cc:94, the
            // HTMLAnchorElementBase of <a> and <area>;
            // html_form_element.cc:126; rel_list.cc:21-22).
            (
                "HTMLLinkElement" | "HTMLAnchorElement" | "HTMLAreaElement" | "HTMLFormElement",
                "relList",
            ) => Some(self.TokenListFor(receiver, "rel")),
            // HTMLLinkElement::sizes: a plain DOMTokenList over `sizes`
            // (html_link_element.cc:65).
            ("HTMLLinkElement", "sizes") => Some(self.TokenListFor(receiver, "sizes")),
            // blocking: the element's BlockingAttribute over `blocking`
            // (html_link_element.cc:67, html_script_element.cc:60,
            // html_style_element.cc:40).
            ("HTMLLinkElement" | "HTMLScriptElement" | "HTMLStyleElement", "blocking") => {
                Some(self.TokenListFor(receiver, "blocking"))
            }
            // HTMLOutputElement::htmlFor: a plain DOMTokenList over `for`
            // (html_output_element.cc:44).
            ("HTMLOutputElement", "htmlFor") => Some(self.TokenListFor(receiver, "for")),
            ("HTMLMediaElement", "textTracks") | ("HTMLTrackElement", "track")
            | ("TextTrackList" | "TextTrack" | "TextTrackCueList", _)
                if crate::modules::HTMLMedia::AVAILABLE => self.TrackAttribute(receiver, interface, member),
            // HTMLSelectElement::length (html_select_element.cc): the
            // number of the select's option list items (its setter is
            // `options_collection::SetLength` through
            // `text_and_options_members`).
            ("HTMLSelectElement", "length") => {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                let length = document
                    .FindNodeById(receiver)
                    .map_or(0, |index| document.SelectOptionNodeIds(index).len());
                Some(Self::value(HostValue::Number(length as f64)))
            }
            // Element::innerText (element_inner_text.cc:502-513) through
            // the Page's ElementInnerTextCollector door; without a Page,
            // the textContent of an element that is not being rendered.
            // HTMLElement::outerText (html_element.h: innerText()).
            ("HTMLElement", "innerText" | "outerText") => Some(webapi_html::html_element_text::InnerText(&self.document, self.services.host.read_inner_text.as_mut(), receiver)),
            _ => None,
        }
    }

    /// Element's CSSOM View attributes (`webapi_dom::geometry_wrappers`).
    fn ElementScrollAttribute(&mut self, receiver: HostObjectId, interface: &str, member: &str, setter: Option<&[HostValue]>) -> Option<HostResult> {
        let host = &mut self.services.host;
        webapi_dom::geometry_wrappers::ElementScrollAttribute(&self.document, host.read_metric.as_mut(), host.write_scroll.as_mut(), receiver, interface, member, setter)
    }

    /// The generated bootstrap's brand check (`__domHasInterface(value,
    /// interface)`).
    pub(super) fn AttributeCall(
        &mut self,
        _receiver: HostObjectId,
        operation: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        if operation == "__domHasInterface" {
            let implements = match arguments {
                // V8PerIsolateData::HasInstance (v8_per_isolate_data.cc:236-254)
                // tests the native receiver, even when the method comes from
                // another same-origin Window. The generated History member
                // enters the receiver's namespace for the actual operation
                // (history.cc:242-307). Never resolve its id in this Window.
                [value @ HostValue::Retained(..), HostValue::String(interface), ..]
                    if interface == "History" =>
                {
                    webapi_bindings::native_reference::RetainedNativeOwner::<
                        interaction::navigation::History,
                    >(value).is_some()
                }
                // EventTarget members enter the receiver's namespace
                // after conversion. Validate a native wrapper in its own
                // store, and an Event by the native reference dispatch
                // consumes (realm_events::ArgumentEvent). Nodes keep
                // their own wrapper check below.
                [value @ HostValue::Retained(..), HostValue::String(interface), ..]
                    if (interface == "EventTarget"
                        || webapi_window::performance::PerformanceInterface(interface).is_some())
                        && self.LocalHostObject(value).is_none()
                        && !webapi_bindings::native_reference::NamesNodeOfAnotherDocument(value) =>
                {
                    cross_document::CrossDocumentPort::NativeImplements(value, interface)
                }
                [value @ HostValue::Retained(..), HostValue::String(interface), ..]
                    if interface == "Event"
                        && webapi_bindings::native_reference::RetainedNativeOwner::<
                            interaction::events::EventRef,
                        >(value).is_some() =>
                {
                    true
                }
                // A node of another Document (a same-origin frame's): one
                // heap in Blink, so V8Node::HasInstance accepts it and the
                // member runs its cross-document algorithm
                // (`cross_document`). Its interfaces are read in its own
                // arena.
                [value, HostValue::String(interface), ..] => match self.ForeignNodeArgument(value) {
                    Some(Ok(foreign)) => Self::ForeignNodeImplements(&foreign, interface),
                    Some(Err(_)) => false,
                    None => self
                        .LocalHostObject(value)
                        .is_some_and(|id| self.ImplementsDOMInterface(id, interface)),
                },
                _ => false,
            };
            return Self::value(HostValue::Boolean(implements));
        }
        Self::type_error("Invalid native attribute invocation")
    }

    /// A generated attribute setter's member function (Blink's generated
    /// AttributeSetCallback): `interface`'s attribute `member` of
    /// `receiver`, with the converted value and the [CEReactions] flag
    /// first in `rest`.
    pub(super) fn AttributeSetter(
        &mut self,
        receiver: HostObjectId,
        interface: &str,
        member: &str,
        rest: &[HostValue],
    ) -> HostResult {
        if !self.ImplementsDOMInterface(receiver, interface) {
            return Self::type_error("Illegal invocation");
        }
        // The current Window handled its own Document in PrepareInvocation.
        // Without a browsing context, setCookie does nothing and setDomain
        // throws (document.cc:6876-6878,6934-6942).
        if interface == "Document" {
            match member {
                "cookie" => return HostResult::default(),
                "domain" => return HostResult {
                    thrown: Some(self.CreateNativeDOMExceptionValues(
                        HostValue::String("SecurityError".into()),
                        HostValue::String("A browsing context is required to set a domain.".into()),
                    )),
                    ..Default::default()
                },
                _ => {}
            }
        }
        if crate::modules::HTMLMedia::AVAILABLE && interface == "TextTrack" && member == "mode" {
            return self.SetTrackMode(receiver, rest).unwrap_or_else(Self::unhandled);
        }
        // An Attr's Node setters (nodeValue / textContent set its value).
        if interface == "Node" {
            if let Some(result) = self.AttrNodeMember(receiver, IDLOperation::Set, member, rest) {
                return result;
            }
        }
        if member == "adoptedStyleSheets" && matches!(interface, "Document" | "ShadowRoot") {
            let Some(change) = webapi_bindings::arguments::ObservableArrayMutation::FromArguments(rest) else {
                return Self::type_error("Invalid observable array mutation");
            };
            return self.SetAdoptedStyleSheets(receiver, change);
        }
        // Setters of the generated events-area interfaces
        // (Event.returnValue / cancelBubble).
        if GeneratedBindings().Area(interface) == Some(IDLArea::Events) {
            return self
                .DispatchEventsMember(receiver, IDLOperation::Set, member, rest)
                .unwrap_or_else(|| Self::type_error("Native attribute is not implemented"));
        }
        if let Some(result) =
            self.ElementScrollAttribute(receiver, interface, member, Some(rest))
        {
            return result;
        }
        // HTMLOptionsCollection::setSelectedIndex (html_options_collection.cc:87-89).
        // The generated setter already converted its argument to a WebIDL long.
        if interface == "HTMLOptionsCollection" && member == "selectedIndex" {
            let Some(select) = self.OptionsCollectionOwner(receiver) else {
                return Self::type_error("Illegal invocation");
            };
            return self.set(select, member, rest);
        }
        if interface == "RadioNodeList" && member == "value" {
            return self.RadioListValue(receiver, Some(rest));
        }
        if interface == "HTMLInputElement" && member == "files" {
            return self.SetInputFiles(receiver, rest.first());
        }
        // No second state owner and no fallback after a selected native member:
        // use the existing getter/typed setter and preserve its exception.
        let result = self.set(receiver, member, rest);
        if result.handled {
            result
        } else {
            Self::type_error("Native attribute is not implemented")
        }
    }
}

impl DOMJavaScriptBindings {
    /// A used metric of an element (`webapi_dom::geometry_wrappers`).
    fn UsedMetric(&mut self, receiver: HostObjectId, name: &str) -> HostResult {
        webapi_dom::geometry_wrappers::UsedMetric(&self.document, self.services.host.read_metric.as_mut(), receiver, name)
    }

    /// HTMLImageElement::width() / height() (html_image_element.cc:668-708)
    /// with a LayoutObject: the Page's door runs UpdateStyleAndLayoutForNode,
    /// then LayoutBoxWidth / LayoutBoxHeight (html_image_element.cc:731-745):
    /// the box's PhysicalContentBoxRect size, unzoomed, rounded. `None`
    /// without a layout box (or without the door), for the generated
    /// getter's attribute / natural-size branch.
    fn ImageLayoutBoxDimension(&mut self, receiver: HostObjectId, member: &str) -> Option<HostResult> {
        let element = webapi_dom::geometry::ElementFor(&self.document, receiver)?;
        let read = self.services.host.read_metric.as_mut()?;
        let metric = if member == "width" { "contentWidth" } else { "contentHeight" };
        let value = read(element, metric)?;
        // The door updated style and layout; GetLayoutObject() is null for
        // an image that generates no box.
        let generates_box = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .FindNodeById(receiver)
                .and_then(|index| document.ResolvedStyleFor(index))
                .is_some_and(|resolved| resolved.generates_box)
        };
        if !generates_box {
            return None;
        }
        Some(Self::value(HostValue::Number(value.max(0.0).round())))
    }

    /// HTMLElement::unclosedOffsetParent (html_element.cc:4378-4387)
    /// through the Page's door (UpdateStyleAndLayoutForNode, then
    /// LayoutObject::OffsetParent(this)); null without a LayoutObject or a
    /// Page.
    fn UnclosedOffsetParent(&mut self, receiver: HostObjectId) -> HostResult {
        let element = webapi_dom::geometry::ElementFor(&self.document, receiver);
        let parent = element
            .zip(self.services.host.read_offset_parent.as_mut())
            .and_then(|(element, read)| read(element));
        Self::value(match parent {
            Some(id) => HostValue::Object(HostObjectRef { id }),
            None => HostValue::Null(JavaScriptNull),
        })
    }

    /// HTMLInputElement::files (html_input_element.cc): `input_type_->
    /// IsFileInputType() ? FileInputType::Files() : nullptr`. The DOM owner
    /// keeps the element's one FileList, so the events area's FileList
    /// wrapper is the same object until the list is replaced.
    fn InputFilesOf(&mut self, receiver: HostObjectId) -> HostResult {
        let files = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .FindNodeById(receiver)
                .and_then(|index| document.InputFiles(index))
        };
        Self::value(match files {
            Some(files) => self.native_store.InputTransferFilesValue(files),
            None => HostValue::Null(JavaScriptNull),
        })
    }

    /// HTMLInputElement::setFiles (html_input_element.cc) →
    /// FileInputType::SetFiles (file_input_type.cc:438-460): a file input
    /// takes the FileList (no input / change event); a null value and any
    /// other input type change nothing (InputType::SetFiles is a no-op).
    fn SetInputFiles(&mut self, receiver: HostObjectId, value: Option<&HostValue>) -> HostResult {
        let Some(files) = value.and_then(|value| self.native_store.InputFileListFromValue(value))
        else {
            return HostResult::default();
        };
        let is_file_input = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.FindNodeById(receiver).is_some_and(|index| {
                document.InputType(index) == Some(dom::persistent_document::DOMInputType::kFile)
            })
        };
        if is_file_input {
            (self.emit_mutation.borrow_mut())(&dom::dom_mutation::DOMMutation {
                mutation_type: dom::dom_mutation::DOMMutationType::kSetInputFiles,
                target_node_id: receiver,
                file_list: Some(dom::dom_mutation::DOMFileListValue(files)),
                ..Default::default()
            });
        }
        HostResult::default()
    }
}
