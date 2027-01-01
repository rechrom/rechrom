//! The host calls of the bindings: a generated member function's typed
//! call (Blink's generated per-member V8 callbacks, `webapi_bindings::
//! binding_member`; the member names its interface's registration entry,
//! the receiver is the first argument) and the realm's raw host members
//! (the brand check, the named property interceptor callbacks, the
//! Window store's internal members). Moved from the member-name router,
//! `host_router.rs`, whose `__domInvoke` string entry the member functions
//! replaced (group 13a).
use super::*;
use webapi_bindings::binding_member::BindingMemberRef;

impl DOMJavaScriptBindings {
    /// A generated member function's call (`HostCall::binding`): the
    /// member's host member (`BindingMemberRef::HostMember`) on the
    /// receiver the first argument names, with the remaining arguments.
    pub(super) fn CallBindingMember(
        &mut self,
        binding: &BindingMemberRef,
        arguments: &[HostValue],
    ) -> HostResult {
        let [HostValue::Object(object), rest @ ..] = arguments else {
            return Self::type_error("Illegal invocation");
        };
        self.call(object.id, binding.HostMember(), rest, Some(binding))
    }

    /// The host call `member` on `receiver`; `binding` is the generated
    /// member whose member function made it, which names the interface and
    /// attribute of a setter, the interface of a constructor or static
    /// member and the event type of an EventHandler accessor.
    pub(super) fn call(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
        binding: Option<&BindingMemberRef>,
    ) -> HostResult {
        // A generated attribute getter (`__domAttributeGetter`, a raw call
        // on the global, id 0; Blink's generated attribute callback calls
        // the receiver's C++ getter): every step below before
        // `AttributeGetter` declines it without effect, so it goes there
        // directly, inside the same opt-in profile scope:
        // - `NamedPropertyCallback::FromMember` names only the
        //   `__idlNamed*` members; `CallImportNodeOfAnotherDocument` only
        //   `importNode`; the CSS declaration, query-validity refresh,
        //   attachInternals, getTrackById, showPicker and form-validation
        //   branches only their own members;
        // - id 0 names no node (`FindNodeById` rejects 0) and no token list,
        //   so `global_attribute_getter` skips the CSS, events, internals
        //   and canvas probes.
        if receiver == 0 && member == "__domAttributeGetter" {
            let _profile = Self::ProfileDOMCall(receiver, member, arguments, binding);
            return self.AttributeGetter(arguments);
        }
        // A named property interceptor's callback (the generated named
        // property handler of the holder's interface,
        // `webapi_bindings::named_properties`): no other host operation can
        // claim these members, so they bypass the operation lookup below.
        if let Some(callback) = NamedPropertyCallback::FromMember(member) {
            return self.CallNamedProperty(receiver, callback, member, arguments);
        }
        // Document::importNode of a node of another Document
        // (`cross_document`).
        if let Some(result) = self.CallImportNodeOfAnotherDocument(receiver, member, arguments) {
            return result;
        }
        if matches!(member, "__cssStyleLength" | "__cssStyleItem") {
            return self.CallCSSStyleDeclaration(receiver, member, arguments);
        }
        // Whether the receiver is a node wrapper of this Document. Blink's
        // generated operation callback (bind_gen operation.py
        // `make_operation_callback_def`) calls the receiver's own C++
        // method; it never asks the other wrapper types first. A node's
        // wrapper id is its arena id (`FindNodeById` accepts only 1..=arena
        // length), and the receiver-keyed tables probed below allocate
        // from disjoint ranges (CSSOM and ElementInternals / CustomStateSet
        // wrappers from 1 << 62, WebGL contexts from 1 << 60), so those
        // probes answer no node id and a node receiver skips them. Arena
        // ids are never reused for those tables, so the answer stays valid
        // for the rest of this call. `false` while the Document is borrowed
        // keeps the full routing.
        let node_receiver = self.IsNodeWrapper(receiver);
        // Whether the receiver is a DOMTokenList wrapper (`token_lists`).
        // Blink's generated DOMTokenList callbacks call DOMTokenList's own
        // method; here its id is bound by the Window store from the
        // bindings' wrapper counter (1 << 62 up, never 0 or a node's arena
        // id; `DOMArea::TokenListFor`), and the store binds one native per
        // id, so the CSS table (counter ids and FontFaceSets' EventTarget
        // natives), the ElementInternals / CustomStateSet natives, the WebGL
        // contexts (1 << 60 up) and the Range / geometry natives probed on
        // the way answer no token list: it skips them and is dispatched
        // directly below. The answer stays valid for the rest of this call
        // (nothing here retires a store wrapper). A new branch that answers
        // a DOMTokenList receiver must be placed before that dispatch.
        let token_list_receiver = receiver != 0 && !node_receiver && self.IsTokenList(receiver);
        // A generated attribute getter (`__domAttributeGetter`, a raw call
        // on the global, id 0; Blink's generated attribute callback calls
        // the receiver's C++ getter): the CSS table and the ElementInternals
        // / CustomStateSet natives hold no id 0, the WebGL ids count from
        // 1 << 60, and no IDL interface declares a member of that name, so
        // the events area's most-derived selection (`DispatchMostDerived`)
        // finds none. It goes straight to `AttributeGetter` below.
        let global_attribute_getter = receiver == 0 && member == "__domAttributeGetter";
        let skips_wrapper_tables = node_receiver || token_list_receiver || global_attribute_getter;
        // Operations of the generated CSS interfaces (`css_wrappers`): the
        // CSS area answers only a CSS wrapper (`CSSArea::ReceiverOf`).
        if !skips_wrapper_tables {
            if let Some(result) = self.DispatchCSS(receiver, IDLOperation::Call, member, arguments) {
                return result;
            }
        }
        // Operations of the generated EventTarget and Event-family
        // interfaces (`webapi_events::bindings`). They run on nodes. A token
        // list is no EventTarget (the store's native is a NativeTokenList),
        // no DataTransfer-family native and no bound Event: the realm's
        // Event table takes ids from 1 << 63 or from the Window store, which
        // allocates from the same counter while it is this bindings' own
        // (`OwnsWindowStore`), so the token list skips the probe then.
        // A member no events-area interface declares (getAttribute,
        // querySelector, appendChild, ...) is answered by no receiver there
        // (`EventsAreaDeclares`), so its call skips the probe too, as
        // Blink's generated operation callback reaches Element's C++ method
        // without consulting EventTarget's.
        let skips_events = global_attribute_getter
            || (token_list_receiver && self.OwnsWindowStore())
            || !Self::EventsAreaDeclares(member);
        if !skips_events {
            if let Some(result) =
                self.DispatchEventsMember(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
        }
        if matches!(
            member,
            "querySelector" | "querySelectorAll" | "matches" | "closest"
        ) {
            if let Err(error) = self.form_validation_state.RefreshControlValidity(&self.document) {
                return Self::type_error(&format!("Form validation service required: {error:?}"));
            }
        }
        // HTMLElement.attachInternals and the generated ElementInternals /
        // CustomStateSet operations (`element_internals`).
        if member == "attachInternals" {
            return self.AttachInternals(receiver);
        }
        if crate::modules::HTMLMedia::AVAILABLE && matches!(member, "getTrackById" | "getCueById") {
            if let Some(result) = self.TrackById(receiver, member, arguments) {
                return result;
            }
        }
        // HTMLInputElement.showPicker (a host member of the generated
        // HTMLInputElement, `webapi_html::input_element::ShowPicker`) with
        // the frame's LocalFrame::HasTransientUserActivation.
        if member == "showPicker" {
            let frame = self.native_store.FrameInteraction();
            let activation = frame.as_ref().is_some_and(|frame| {
                let active = frame.engine.Query().HasTransientUserActivation();
                active
            });
            let checked = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                document
                    .FindNodeById(receiver)
                    .filter(|&index| document.Node(index).IsHTMLElement("input"))
                    .map(|index| webapi_html::input_element::ShowPicker(document, index, activation))
            };
            if let Some(checked) = checked {
                if let Some(exception) = checked {
                    return exception;
                }
                // html_input_element.cc:2661-2663: consume the activation
                // and open the type's picker on the frame's Interaction,
                // after the Document borrow is released.
                if let Some(frame) = frame {
                    frame.engine.ShowPicker(&frame.document, receiver);
                }
                return HostResult::default();
            }
        }
        // ElementInternals / CustomStateSet operations: the area answers
        // only its own native objects in the store (`InternalsArea::
        // Dispatch`), never a node id, a token list or id 0.
        if !skips_wrapper_tables {
            if let Some(result) =
                self.DispatchElementInternalsMember(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
        }
        // Constraint validation (Blink core/html/forms; `webapi_html`).
        if webapi_html::form_validation::IsFormValidationMember(member) {
            let emit = self.emit_mutation.clone();
            return webapi_html::form_validation::CallFormValidation(
                &self.document,
                &self.form_validation_state,
                &mut |mutation| (emit.borrow_mut())(mutation),
                receiver,
                member,
                arguments,
            );
        }
        if !skips_wrapper_tables {
            for contexts in &self.canvas_contexts {
                if let Some(result) = contexts.call(receiver, member, arguments, &mut |canvas| {
                    if let Some(dirty) = &self.canvas_dirty {
                        dirty(canvas);
                    }
                }) {
                    return result;
                }
            }
        }
        let _profile = Self::ProfileDOMCall(receiver, member, arguments, binding);
        if member == "__domAttributeGetter" {
            return self.AttributeGetter(arguments);
        }
        if member == "__domHasInterface" {
            return self.AttributeCall(receiver, member, arguments);
        }
        // A generated attribute setter's member function.
        if member == "__domAttributeSet" {
            return match binding.and_then(|binding| Some((binding.interface.name, binding.member?.name))) {
                Some((interface, attribute)) => {
                    self.AttributeSetter(receiver, interface, attribute, arguments)
                }
                None => Self::type_error("Invalid native attribute invocation"),
            };
        }
        if let Some(result) = self.CallDOMService(receiver, member, arguments) {
            return result;
        }
        if matches!(member, "__eventTargetHandlerGet" | "__eventTargetHandlerSet") {
            if !self.IsEventTargetReceiver(receiver) {
                return Self::type_error("Illegal EventTarget invocation");
            }
            // A generated EventHandler accessor's member function names its
            // attribute (the event type is its name minus `on`) and passes
            // the value; the raw member (a Window EventHandler global before
            // the bootstrap, `window_global::WindowEventHandlerAccess`)
            // passes the event type first.
            let (kind, values): (&str, &[HostValue]) =
                match binding.and_then(BindingMemberRef::EventType) {
                    Some(kind) => (kind, arguments),
                    None => match arguments {
                        [HostValue::String(kind), values @ ..] => (kind.as_str(), values),
                        _ => return Self::type_error("EventHandler requires an event type"),
                    },
                };
            if member == "__eventTargetHandlerSet" {
                self.SetEventHandler(receiver, kind, values);
                // MessagePort::setOnmessage (message_port.h): setting the
                // handler starts the port.
                if kind == "message"
                    && matches!(values.first(), Some(HostValue::JavaScriptFunction(_)))
                {
                    self.window_store.StartMessagePortForHandler(receiver);
                }
                return HostResult::default();
            }
            return self
                .ListenerTarget(receiver)
                .GetAttributeEventListener(kind)
                .and_then(|listener| Listener::From(listener.as_ref()).callback.Resolve())
                .map_or_else(
                    || Self::value(HostValue::Null(JavaScriptNull)),
                    |callback| Self::value(HostValue::JavaScriptFunction(callback)),
                );
        }
        let collections = self.collections.borrow();
        if let Some(collection) = collections.get(&receiver) {
            if collection.kind == "formControls" && member == "namedItem"
                && binding.is_some_and(|b| b.interface.name == "HTMLFormControlsCollection")
            {
                let root = collection.root;
                drop(collections);
                return self.FormControlsNamedItem(root, arguments);
            }
            if collection.kind == "all" && matches!(member, "item" | "namedItem") {
                let root = collection.root;
                drop(collections);
                let key = match arguments.first() {
                    Some(HostValue::String(name)) => name.clone(),
                    Some(HostValue::String16(name)) => String::from_utf16_lossy(name),
                    Some(HostValue::Number(index)) => index.to_string(),
                    Some(HostValue::Boolean(value)) => value.to_string(),
                    Some(HostValue::Null(_)) => "null".to_owned(),
                    _ => return Self::value(HostValue::Null(JavaScriptNull)),
                };
                return self.DocumentAllItem(root, &key, member == "item");
            }
            // NodeList / HTMLCollection item and namedItem: the generated
            // members over the collection's members (`collection_binding`).
            let nodes = self.collection_nodes(collection);
            let interface = CollectionDispatchInterface(&collection.kind);
            return self
                .DispatchCollection(interface, &nodes, IDLOperation::Call, member, arguments)
                .unwrap_or_else(|| Self::type_error("unknown collection method"));
        }
        drop(collections);
        // cpp: webapi/dom_bindings.cc:737-759
        if receiver == 0 {
            return match member {
                "hasAttributes"
                | "getAttributeNames"
                | "__validateImportNode"
                | "importNode" => Self::type_error("Illegal invocation"),
                // A constructor's (or legacy factory function's) member
                // function.
                "__idlConstruct" => match binding {
                    Some(binding) => self.IDLConstruct(binding.ConstructedInterface(), arguments),
                    None => Self::type_error("Illegal constructor"),
                },
                // A static member's member function: the CSS namespace's
                // operations (webapi_css css.idl), then the geometry
                // interfaces' static fromRect.
                "__idlStatic" => match binding {
                    Some(binding) if binding.interface.name == "CSS" => {
                        webapi_css::css_namespace::DispatchCSS(binding.DispatchName(), arguments)
                            .unwrap_or_else(|| Self::type_error("Illegal invocation"))
                    }
                    Some(binding) => self
                        .ConstructGeometry(
                            binding.interface.name,
                            IDLOperation::Call,
                            binding.DispatchName(),
                            arguments,
                        )
                        .unwrap_or_else(|| Self::type_error("Illegal invocation")),
                    None => Self::type_error("Illegal invocation"),
                },
                _ => Self::unhandled(),
            };
        }
        // Operations of the DOMTokenList wrappers, without the node lookup
        // and the CaretPosition / Range / geometry probes the non-node tail
        // below runs first: those answer only a node or their own natives,
        // and the store binds a NativeTokenList at this id.
        if token_list_receiver {
            return self
                .DispatchGeneratedTokenList(receiver, IDLOperation::Call, member, arguments)
                .or_else(|| self.DispatchDOMObject(receiver, IDLOperation::Call, member, arguments))
                .unwrap_or_else(|| Self::type_error("host object no longer exists"));
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            drop(owner);
            // Range.getClientRects / getBoundingClientRect: host members of
            // the generated Range answered over the Page's range geometry
            // door (range.cc:1681-1695).
            // CaretPosition.getClientRect: a host member answered over the
            // Page's range geometry door (caret_position.cc).
            if member == "getClientRect" {
                if let Some(result) = self.CaretPositionClientRect(receiver) {
                    return result;
                }
            }            if matches!(member, "getClientRects" | "getBoundingClientRect") {
                if let Some(result) = self.RangeGeometryCall(receiver, member) {
                    return result;
                }
            }
            // Operations of the generated Range interfaces, cloneRange and
            // createContextualFragment among them (`webapi_dom`).
            if let Some(result) =
                self.DispatchGeneratedRange(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            // Operations of the geometry wrappers (toJSON, item).
            if let Some(result) =
                self.DispatchGeneratedGeometry(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            // Operations of the DOMTokenList wrappers.
            if let Some(result) =
                self.DispatchGeneratedTokenList(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            // Operations of the DOM area's other objects (`dom_objects`).
            if let Some(result) =
                self.DispatchDOMObject(receiver, IDLOperation::Call, member, arguments)
            {
                return result;
            }
            return Self::type_error("host object no longer exists");
        };
        // Operations of the generated WebIDL interfaces (webidl_codegen).
        if let Some(operation) =
            DispatchGeneratedMember(self, document, index, receiver, IDLOperation::Call, member, arguments)
        {
            drop(owner);
            return self.RunGeneratedCall(receiver, operation);
        }
        // Node / Element / Document / ShadowRoot setters and methods live in
        // the DOM area; the mutation (if any) goes through the same emitter
        // after the read borrow is released.
        if let Some(operation) =
            webapi_dom::operations::CallNodeOperation(document, index, receiver, member, arguments)
        {
            drop(owner);
            return webapi_dom::operations::Run(&self.emit_mutation, operation);
        }
        Self::type_error("host method is not installed")
    }
}

impl DOMJavaScriptBindings {
    /// Opt-in attribution of read/query work hidden inside JS callbacks
    /// (`BROWSER_PROFILE_DOM_CALLS`, read once per process): the `DOM.Call`
    /// span over host call `member` while the returned guard lives.
    /// Recording observes this native binding only; it never calls JS.
    fn ProfileDOMCall(
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
        binding: Option<&BindingMemberRef>,
    ) -> Option<browser_tracing::Span> {
        enum CallProfile {
            Off,
            All,
            Layout,
        }
        static PROFILE_CALLS: std::sync::OnceLock<CallProfile> = std::sync::OnceLock::new();
        let mode = PROFILE_CALLS.get_or_init(|| {
            match std::env::var("BROWSER_PROFILE_DOM_CALLS").as_deref() {
                Ok("1") => CallProfile::All,
                Ok("layout") => CallProfile::Layout,
                _ => CallProfile::Off,
            }
        });
        let selected = matches!(mode, CallProfile::All)
            || (matches!(mode, CallProfile::Layout)
                && matches!(
                    member,
                    "getClientRects" | "getBoundingClientRect" | "metric" | "scrollOffset"
                        | "computedStyle"
                ));
        selected.then(|| {
            let trace = browser_tracing::span("dom", "DOM.Call");
            if browser_tracing::enabled() {
                let name = match (member, arguments) {
                    (
                        "__domAttributeGetter",
                        [_, HostValue::String(interface), HostValue::String(attribute), ..],
                    ) => format!("{interface}.{attribute}"),
                    ("__domAttributeSet", _) => binding.map_or_else(
                        || member.to_owned(),
                        |binding| {
                            format!(
                                "{}.{}",
                                binding.interface.name,
                                binding.member.map_or("", |entry| entry.name)
                            )
                        },
                    ),
                    (
                        "metric" | "computedStyle" | "scrollOffset",
                        [HostValue::String(property), ..],
                    ) => format!("{member}.{property}"),
                    _ => member.to_owned(),
                };
                browser_tracing::instant_with_text(
                    "dom",
                    "DOM.CallName",
                    &name,
                    &[("receiver", receiver as f64)],
                );
            }
            trace
        })
    }

    /// One named property callback on `holder`, answered by the area of
    /// the holder's interface: Storage (V8Storage, storage_area.cc:129-183,
    /// the Window area), CSSStyleDeclaration (V8CSSStyleDeclaration,
    /// css_style_declaration.cc:173-243, the CSS area), else DOMStringMap
    /// (V8DOMStringMap, dataset_dom_string_map.cc:153-203, the DOM area,
    /// which rejects any other holder).
    fn CallNamedProperty(
        &mut self,
        holder: HostObjectId,
        callback: NamedPropertyCallback,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        if self.StorageImplements(holder) {
            return self
                .window_store
                .StorageNamedProperty(holder, callback, arguments);
        }
        if self.css_wrappers.borrow().Key(holder).is_some() {
            return self.CallCSSStyleDeclaration(holder, member, arguments);
        }
        if let Some(result) = self.CollectionProperty(holder, callback, arguments) {
            return result;
        }
        self.CallDataset(holder, callback, arguments)
    }

    /// The host members answered with the realm's doors: the animation
    /// script's sample and a bound Event's methods
    /// (`webapi_events::realm_events`).
    pub(super) fn CallDOMService(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if member == "dispatchEvent" {
            // Without an active-runtime continuation, Source rejects dispatch.
            return Some(Self::type_error("Invalid event dispatch"));
        }
        if let Some(result) = webapi_events::realm_events::CallBoundEvent(&*self, receiver, member) {
            return Some(result);
        }
        None
    }
}
