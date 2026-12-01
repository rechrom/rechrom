//! The member-name router of the host-object namespace: the hand-written
//! remainder of the original host protocol that generated dispatch has not
//! replaced yet (crates/webapi/README.md, group 12a, lists each arm and
//! what it waits for). `DOMJavaScriptBindings`' JavaScriptHostBindings
//! methods delegate here: `PrepareHostInvocation` (the continuation of a
//! host call that needs the realm runtime), `InvokeHost` (get / set / call
//! of a receiver), `UsesOrdinaryHostProperties`.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn value(value: HostValue) -> HostResult {
        webapi_bindings::host_result::value(value)
    }

    pub(super) fn unhandled() -> HostResult {
        webapi_bindings::host_result::unhandled()
    }

    pub(super) fn popup_error(error: &dom::error::DOMException) -> HostResult {
        webapi_dom::dom_exception::ThrowDOMException(error)
    }
    pub(super) fn type_error(message: &str) -> HostResult {
        webapi_bindings::host_result::type_error(message)
    }

    pub(super) fn node(&self, id: HostObjectId) -> Option<usize> {
        self.document.borrow().GetDocument().FindNodeById(id)
    }

    pub(super) fn method(&self, receiver: HostObjectId, name: &str) -> HostResult {
        if let Some(wrapper) = self.method_wrappers.get(name) {
            return Self::value(HostValue::JavaScriptFunction(wrapper.clone()));
        }
        Self::value(HostValue::Method(HostMethodRef {
            receiver,
            name: name.into(),
        }))
    }

    pub(super) fn get(&self, receiver: HostObjectId, member: &str) -> HostResult {
        if receiver == 0 && member == "event" {
            return Self::value(self.current_event.borrow().clone().unwrap_or_default());
        }
        // cpp: webapi/dom_bindings.cc:269-300
        if let Some(record) = self.records.borrow().get(&receiver) {
            return record
                .get(member)
                .cloned()
                .map_or_else(Self::unhandled, Self::value);
        }
        if self.iterators.borrow().contains_key(&receiver) {
            return if member == "next" {
                self.method(receiver, member)
            } else {
                Self::unhandled()
            };
        }
        // cpp: webapi/dom_bindings.cc:278-285
        if is_event_handler(member) {
            return self
                .listeners
                .borrow()
                .get(&receiver)
                .and_then(|target| target.GetAttributeEventListener(&member[2..]))
                .and_then(|listener| Listener::From(listener.as_ref()).callback.Resolve())
                .map_or_else(
                    || Self::value(HostValue::Null(JavaScriptNull)),
                    |callback| Self::value(HostValue::JavaScriptFunction(callback)),
                );
        }
        if let Some(collection) = self.collections.borrow().get(&receiver) {
            // HTMLOptionsCollection's own operations live on its generated
            // prototype.
            if collection.kind == "options" && matches!(member, "add" | "remove" | "selectedIndex") {
                return Self::unhandled();
            }
            if member == "item"
                || (member == "namedItem"
                    && CollectionInterfaceName(&collection.kind) != "NodeList")
            {
                let class = CollectionInterfaceName(&collection.kind);
                if self.prototypes.contains_key(class) {
                    // The generated NodeList / HTMLCollection operations
                    // live on the real prototype. Preserve Reflect getter
                    // and error frames and own/prototype overrides;
                    // argument conversion runs before host traversal.
                    return Self::unhandled();
                }
                // Preserve the raw host protocol before bootstrap installation.
                return Self::value(HostValue::Method(HostMethodRef {
                    receiver,
                    name: member.into(),
                }));
            }
            let nodes = self.collection_nodes(collection);
            let interface = CollectionDispatchInterface(&collection.kind);
            if member == "length" {
                return self
                    .DispatchCollection(interface, &nodes, IDLOperation::Get, member, &[])
                    .unwrap_or_else(Self::unhandled);
            }
            // The indexed property interceptor (V8 IndexedPropertyGetter
            // callback of bind_gen interface.py): the interface's `getter`
            // operation; a null answer is not intercepted (undefined).
            // std::from_chars accepts decimal digits without leading +/-/space.
            if !member.is_empty() && member.bytes().all(|c| c.is_ascii_digit()) {
                if let Ok(index) = member.parse::<u32>() {
                    let getter = GeneratedInterfaces()
                        .SpecialOperation(interface, webapi_bindings::idl::IDLSpecial::IndexedGetter);
                    if let Some(result) = getter.and_then(|getter| {
                        self.DispatchCollection(
                            interface,
                            &nodes,
                            IDLOperation::Call,
                            getter,
                            &[HostValue::Number(f64::from(index))],
                        )
                    }) {
                        if matches!(result.value, HostValue::Object(_)) {
                            return result;
                        }
                    }
                }
            }
            return Self::unhandled();
        }
        // cpp: webapi/dom_bindings.cc:301-322
        if receiver == 0 {
            // cpp: webapi/dom_bindings.cc:302-309
            if matches!(
                member,
                "addEventListener" | "removeEventListener" | "dispatchEvent"
            ) {
                if let Some(wrapper) = self.method_wrappers.get(&format!("__window_{member}")) {
                    return Self::value(HostValue::JavaScriptFunction(wrapper.clone()));
                }
                return Self::value(HostValue::Method(HostMethodRef {
                    receiver: 0,
                    name: member.into(),
                }));
            }
            if member == "__domInvoke" {
                return self.method(0, member);
            }
            if member == "document" {
                let root = self.document.borrow().GetDocument().Root();
                let id = self.document.borrow().GetDocument().Node(root).Id();
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            if matches!(member, "window" | "self" | "parent" | "top") {
                return Self::value(HostValue::Object(HostObjectRef { id: 0 }));
            }
            if let Some(wrapper) = self.method_wrappers.get(member) {
                return Self::value(HostValue::JavaScriptFunction(wrapper.clone()));
            }
            return Self::unhandled();
        }
        if let Some(result) = webapi_events::realm_events::GetBoundEvent(&*self, receiver, member) {
            return result;
        }
        if self.document.borrow().GetDocument().FindNodeById(receiver).is_none() {
            // Attributes of the generated Range interfaces.
            if let Some(result) =
                self.DispatchGeneratedRange(receiver, IDLOperation::Get, member, &[])
            {
                return result;
            }
            // Attributes and DOMRectList indices of the geometry wrappers.
            if let Some(result) =
                self.DispatchGeneratedGeometry(receiver, IDLOperation::Get, member, &[])
            {
                return result;
            }
            // Attributes and indices of the DOMTokenList wrappers.
            if let Some(result) =
                self.DispatchGeneratedTokenList(receiver, IDLOperation::Get, member, &[])
            {
                return result;
            }
            // Attributes of the DOM area's other objects (`dom_objects`).
            if let Some(result) = self.DispatchDOMObject(receiver, IDLOperation::Get, member, &[]) {
                return result;
            }
            return Self::type_error("host object no longer exists");
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document
            .FindNodeById(receiver)
            .expect("checked above");
        let node = document.Node(index);
        if is_method(node.Type(), member) {
            return self.method(receiver, member);
        }
        // Attributes of the generated WebIDL interfaces (webidl_codegen).
        if let Some(operation) =
            DispatchGeneratedMember(self, document, index, receiver, IDLOperation::Get, member, &[])
        {
            drop(owner);
            return self.RunGenerated(receiver, operation);
        }
        if let Some(result) =
            webapi_dom::document::GetDocumentAttribute(document, index, receiver, node, member)
        {
            return result;
        }
        // HTMLImageElement attributes (Blink core/html).
        if let Some(result) = webapi_html::image::GetImageAttribute(document, index, node, member) {
            return result;
        }
        // Element, Node and CharacterData attributes (Blink core/dom).
        if let Some(result) = webapi_dom::element::GetElementAttribute(node, member) {
            return result;
        }
        if let Some(result) = webapi_dom::node::GetNodeAttribute(document, index, node, member) {
            return result;
        }
        // Form control attributes (Blink core/html/forms).
        webapi_html::forms::GetFormControlAttribute(document, index, node, member)
            .unwrap_or_else(Self::unhandled)
    }

    pub(super) fn IsEventTargetReceiver(&self, receiver: u64) -> bool {
        receiver == 0
            || self.node(receiver).is_some()
            || self.native_store.NativeTarget(receiver).is_some()
    }
    pub(super) fn SetEventHandler(&self, receiver: u64, event_type: &str, arguments: &[HostValue]) {
        let target = self.ListenerTarget(receiver);
        let previous = target.GetAttributeEventListener(event_type);
        let listener = if let Some(HostValue::JavaScriptFunction(callback)) = arguments.first() {
            let slot = self.NewListenerSlot();
            Some(
                Rc::new(Listener::new(
                    receiver,
                    self.StoreListenerCallback(receiver, slot, callback),
                    slot,
                    true,
                    self.callback_context.borrow().clone(),
                    self.callback_context.clone(),
                    { let weak = Rc::downgrade(&self.native_store); let weak: std::rc::Weak<dyn std::any::Any> = weak; weak },
                ))
                    as interaction::dispatch::core::dom::events::event_listener::EventListenerRef,
            )
        } else {
            None
        };
        target.SetAttributeEventListener(event_type, listener);
        // Replacing the callback keeps the RegisteredEventListener's place
        // in every source snapshot while updating its one traced edge.
        if let Some(previous) = previous {
            self.RemoveListenerReference(Listener::From(previous.as_ref()));
        }
    }
    pub(super) fn set(&mut self, receiver: HostObjectId, member: &str, arguments: &[HostValue]) -> HostResult {
        // An Event has no host-settable members; script fields of Event
        // subclasses (CustomEvent.detail, MessageEvent.data, ...) are
        // ordinary properties of the wrapper.
        // Setters of the generated CSS interfaces (`css_wrappers`).
        if let Some(result) = self.DispatchCSS(receiver, IDLOperation::Set, member, arguments) {
            return result;
        }
        // Setters of the geometry wrappers (DOMRect x / y / width / height).
        if let Some(result) =
            self.DispatchGeneratedGeometry(receiver, IDLOperation::Set, member, arguments)
        {
            return result;
        }
        // DOMTokenList.value's setter.
        if let Some(result) =
            self.DispatchGeneratedTokenList(receiver, IDLOperation::Set, member, arguments)
        {
            return result;
        }
        // TreeWalker.currentNode's setter (`dom_objects`).
        if let Some(result) = self.DispatchDOMObject(receiver, IDLOperation::Set, member, arguments) {
            return result;
        }
        if self.services.IsEvent(receiver) {
            return Self::unhandled();
        }
        // Setters of the generated WebIDL interfaces (webidl_codegen), ahead
        // of the hand-written setters below, which keep the members the
        // generated bindings do not bind.
        if receiver != 0 {
            let operation = {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                document.FindNodeById(receiver).and_then(|index| {
                    DispatchGeneratedMember(
                        &*self,
                        document,
                        index,
                        receiver,
                        IDLOperation::Set,
                        member,
                        arguments,
                    )
                })
            };
            if let Some(operation) = operation {
                return self.RunGenerated(receiver, operation);
            }
        }
        // HTMLOptionElement.selected (Blink core/html/forms).
        if member == "selected" {
            let index = self.node(receiver);
            // The read borrow ends with this statement, before the emitter
            // applies the mutation.
            let write = webapi_html::forms::SetOptionSelected(
                self.document.borrow().GetDocument(),
                index,
                receiver,
                arguments,
            );
            return match write {
                Ok(write) => {
                    (self.emit_mutation.borrow_mut())(&write.mutation);
                    write.result
                }
                Err(error) => error,
            };
        }
        // cpp: webapi/dom_bindings.cc:479-495
        if is_event_handler(member) {
            self.SetEventHandler(receiver, &member[2..], arguments);
            return HostResult::default();
        }
        // cpp: webapi/dom_bindings.cc:499-555
        if receiver == 0 {
            return Self::unhandled();
        }
        let Some(index) = self.node(receiver) else {
            return Self::unhandled();
        };
        let owner = self.document.borrow();
        let node = owner.GetDocument().Node(index);
        // HTMLInputElement.checked / indeterminate (Blink core/html/forms).
        if let Some(write) =
            webapi_html::forms::SetInputBooleanState(node, receiver, member, arguments)
        {
            return match write {
                Ok(write) => {
                    drop(owner);
                    (self.emit_mutation.borrow_mut())(&write.mutation);
                    write.result
                }
                Err(error) => error,
            };
        }
        if !matches!(
            member,
            "textContent" | "nodeValue" | "innerHTML" | "value" | "id" | "className"
        ) {
            return Self::unhandled();
        }
        // textContent / nodeValue / innerHTML / id / className: the
        // DOM area's setters.
        if let Some(operation) = webapi_dom::operations::SetNodeAttribute(
            owner.GetDocument(),
            index,
            receiver,
            member,
            arguments,
        ) {
            drop(owner);
            return webapi_dom::operations::Run(&self.emit_mutation, operation);
        }
        // HTMLInputElement / HTMLOptionElement.value. The form control value
        // setter for a UTF-16 DOMString (Blink core/html/forms).
        if let Some(write) = webapi_html::forms::SetControlValueUTF16(node, receiver, arguments) {
            drop(owner);
            (self.emit_mutation.borrow_mut())(&write.mutation);
            return write.result;
        }
        let Some(value) = dom_string_argument(arguments.first()) else {
            return Self::type_error(&format!("{member} requires a string-convertible value"));
        };
        let option_value = node.IsHTMLElement("option");
        let mutation_type = if option_value {
            DOMMutationType::kSetAttribute
        } else {
            if !is_control(node) {
                return Self::type_error("value is only writable on form controls");
            }
            DOMMutationType::kSetControlValue
        };
        drop(owner);
        let mut trace = browser_tracing::span("dom", "DOMMutationHost");
        trace.set("mutation_type", mutation_type as u8 as f64);
        (self.emit_mutation.borrow_mut())(&DOMMutation {
            mutation_type,
            target_node_id: receiver,
            name: if option_value { "value" } else { "" }.into(),
            value: value.clone(),
            utf16_value: match arguments.first() {
                Some(HostValue::String16(units)) => Some(units.clone()),
                _ => None,
            },
            ..Default::default()
        });
        Self::value(HostValue::String(value))
    }

    pub(super) fn call(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        // A named property interceptor's callback (the generated named
        // property handler of the holder's interface,
        // `webapi_bindings::named_properties`): no other host operation can
        // claim these members, so they bypass the operation lookup below.
        if let Some(callback) = NamedPropertyCallback::FromMember(member) {
            return self.CallNamedProperty(receiver, callback, member, arguments);
        }
        if matches!(member, "__cssStyleLength" | "__cssStyleItem") {
            return self.CallCSSStyleDeclaration(receiver, member, arguments);
        }
        // Operations of the generated CSS interfaces (`css_wrappers`).
        if let Some(result) = self.DispatchCSS(receiver, IDLOperation::Call, member, arguments) {
            return result;
        }
        // Operations of the generated EventTarget and Event-family
        // interfaces (`webapi_events::bindings`).
        if let Some(result) =
            self.DispatchEventsMember(receiver, IDLOperation::Call, member, arguments)
        {
            return result;
        }
        if matches!(
            member,
            "querySelector" | "querySelectorAll" | "matches" | "closest"
        ) {
            if let Err(error) = interaction::default_actions_unit::form_validation::RefreshControlValidity(
                &self.document,
                &self.form_validation_state,
            ) {
                return Self::type_error(&format!("Form validation service required: {error:?}"));
            }
        }
        // HTMLElement.attachInternals and the generated ElementInternals /
        // CustomStateSet operations (`element_internals`).
        if member == "attachInternals" {
            return self.AttachInternals(receiver);
        }
        if let Some(result) =
            self.DispatchElementInternalsMember(receiver, IDLOperation::Call, member, arguments)
        {
            return result;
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
        if self.webgl_contexts.Contains(receiver) {
            // The generated WebGLRenderingContextBase members
            // (modules/webgl), then the host-answered ones; draw calls mark
            // the canvas dirty through the Page handler.
            if let Some(result) = webapi_webgl::bindings::Dispatch(
                &self.webgl_contexts,
                receiver,
                IDLOperation::Call,
                member,
                arguments,
                &mut || self.NotifyCanvasDirty(receiver),
            ) {
                return result;
            }
            return webapi_webgl::bindings::CallHostMember(
                &self.webgl_contexts,
                receiver,
                member,
                arguments,
                &mut || self.NotifyCanvasDirty(receiver),
            );
        }
        // Opt-in attribution of read/query work hidden inside JS callbacks.
        // Recording observes this native binding only; it never calls JS.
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
        let _profile = selected.then(|| {
            let trace = browser_tracing::span("dom", "DOM.Call");
            if browser_tracing::enabled() {
                let name = match (member, arguments) {
                    (
                        "__domAttributeGetter",
                        [_, HostValue::String(interface), HostValue::String(attribute), ..],
                    ) => format!("{interface}.{attribute}"),
                    (
                        "__domAttributeSet",
                        [HostValue::String(interface), HostValue::String(attribute), ..],
                    ) => format!("{interface}.{attribute}"),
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
        });
        if member == "__domAttributeGetter" {
            return self.AttributeGetter(arguments);
        }
        if matches!(member, "__domHasInterface" | "__domAttributeSet") {
            return self.AttributeCall(receiver, member, arguments);
        }
        if let Some(result) = self.CallDOMService(receiver, member, arguments) {
            return result;
        }
        if matches!(member, "__eventTargetHandlerGet" | "__eventTargetHandlerSet") {
            if !self.IsEventTargetReceiver(receiver) {
                return Self::type_error("Illegal EventTarget invocation");
            }
            let Some(HostValue::String(kind)) = arguments.first() else {
                return Self::type_error("EventHandler requires an event type");
            };
            if member == "__eventTargetHandlerSet" {
                self.SetEventHandler(receiver, kind, &arguments[1..]);
                // MessagePort::setOnmessage (message_port.h): setting the
                // handler starts the port.
                if kind == "message"
                    && matches!(arguments.get(1), Some(HostValue::JavaScriptFunction(_)))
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
        // cpp: webapi/dom_bindings.cc:701-742
        if let Some(state) = self.iterators.borrow_mut().get_mut(&receiver) {
            if member == "@@iterator" {
                return Self::value(HostValue::Object(HostObjectRef { id: receiver }));
            }
            if member == "next" {
                let collections = self.collections.borrow();
                let nodes = self.collection_nodes(&collections[&state.collection]);
                // The iterator step is the DOM area's
                // (`CollectionIterator::Next`); the result record is this
                // realm's table.
                let next = state.Next(&nodes);
                let done = next.is_none();
                let value = next.map_or_else(HostValue::default, |id| {
                    HostValue::Object(HostObjectRef { id })
                });
                let id = self.allocate_collection_id();
                self.StoreRecord(
                    id,
                    HashMap::from([
                        ("done".into(), HostValue::Boolean(done)),
                        ("value".into(), value),
                    ]),
                );
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            return Self::type_error("unknown iterator method");
        }
        if let Some(collection) = self.collections.borrow().get(&receiver) {
            if member == "@@iterator" {
                let id = self.allocate_collection_id();
                self.host_graph.Iterator(id, receiver);
                self.iterators
                    .borrow_mut()
                    .insert(id, CollectionIterator::new(receiver));
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            // NodeList / HTMLCollection item and namedItem: the generated
            // members over the collection's members (`collection_binding`).
            let nodes = self.collection_nodes(collection);
            let interface = CollectionDispatchInterface(&collection.kind);
            return self
                .DispatchCollection(interface, &nodes, IDLOperation::Call, member, arguments)
                .unwrap_or_else(|| Self::type_error("unknown collection method"));
        }
        // cpp: webapi/dom_bindings.cc:737-759
        if receiver == 0 {
            return match member {
                "hasAttributes"
                | "getAttributeNames"
                | "__validateImportNode"
                | "importNode" => Self::type_error("Illegal invocation"),
                "__idlConstruct" => self.IDLConstruct(arguments),
                // The CSS namespace's operations (webapi_css css.idl), then
                // the geometry interfaces' static fromRect.
                "__idlStatic" => match arguments {
                    [HostValue::String(interface), HostValue::String(member), rest @ ..]
                        if interface == "CSS" =>
                    {
                        webapi_css::css_namespace::DispatchCSS(member, rest)
                            .unwrap_or_else(|| Self::type_error("Illegal invocation"))
                    }
                    [HostValue::String(interface), HostValue::String(member), rest @ ..] => self
                        .ConstructGeometry(interface, IDLOperation::Call, member, rest)
                        .unwrap_or_else(|| Self::type_error("Illegal invocation")),
                    _ => Self::type_error("Illegal invocation"),
                },
                "__domInvoke" => {
                    if let [HostValue::Object(object), HostValue::String(name), rest @ ..] =
                        arguments
                    {
                        self.call(object.id, name, rest)
                    } else {
                        Self::type_error("Illegal invocation")
                    }
                }
                _ => Self::unhandled(),
            };
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            drop(owner);
            // Range::cloneRange (range.cc): a new live Range wrapper.
            if member == "cloneRange" {
                if let Some(result) = self.CloneRange(receiver) {
                    return result;
                }
            }
            // Range::createContextualFragment (a host member: the DOM
            // area's fragment-parsing mutations).
            if member == "createContextualFragment" {
                if let Some(result) = self.CreateContextualFragment(receiver, arguments) {
                    return result;
                }
            }
            // Operations of the generated Range interfaces.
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

    pub(super) fn PrepareHostInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        // A FileList / DataTransferItemList wrapper's indexed reads; its
        // other property reads resolve the generated prototype members.
        if call.operation == HostOperation::kGet {
            let member = if call.symbol == HostSymbol::kNone { call.member } else { "" };
            if let Some(get) = webapi_events::data_transfer::PrepareInputIndexedGet(
                &self.native_store,
                call.receiver,
                member,
            ) {
                return Some(get);
            }
        }
        // Reads never dispatch JS or emit a mutation through this seam. Leave
        // their receiver validation to get(), instead of looking up every DOM
        // Proxy receiver once here and again in the actual property read.
        if call.symbol != HostSymbol::kNone || call.operation == HostOperation::kGet {
            return None;
        }
        // Window.localStorage / sessionStorage (window_local_storage.idl,
        // window_session_storage.idl: host members of the generated Window):
        // the Window store's areas, whose first read creates the
        // named-property wrapper.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                // LocalDOMWindow::history() and the Window's Navigation
                // (window.idl host members): the fetch area's wrappers in
                // the Window store, read with the script invocation.
                if interface == "Window" && member == "history" {
                    return self.native_store.Prepare(0, "__navigationHistoryWindow", &[]);
                }
                if interface == "Window" && member == "navigation" {
                    return self.native_store.Prepare(0, "__navigationWindow", &[]);
                }
                // LocalDOMWindow::customElements: the Window's registry.
                if interface == "Window" && member == "customElements" {
                    return Some(self.PrepareCustomElementsGetter());
                }
                // WindowOrWorkerGlobalScope::trustedTypes
                // (window_or_worker_global_scope_trusted_types.idl): the
                // Window's TrustedTypePolicyFactory (the fetch area's).
                if interface == "Window" && member == "trustedTypes" {
                    let document = {
                        let owner = self.document.borrow();
                        owner.GetDocument().Node(owner.GetDocument().Root()).Id()
                    };
                    return self.native_store.Prepare(document, "__trustedTypesFactory", &[]);
                }
                if interface == "Window" && matches!(member.as_str(), "localStorage" | "sessionStorage") {
                    let owner = self.window_store.clone();
                    let local = member == "localStorage";
                    let prototype = self.prototypes.get("Storage").cloned();
                    return Some(Box::new(move |runtime| owner.StorageWrapper(local, prototype, runtime)));
                }
            }
        }
        // ElementCSSInlineStyle::style (element_css_inline_style.idl, a host
        // member of the generated HTMLElement / SVGElement / MathMLElement):
        // the element's one InlineCSSStyleDeclaration.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: element }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                if member == "style"
                    && matches!(interface.as_str(), "HTMLElement" | "SVGElement" | "MathMLElement")
                {
                    if !self.ImplementsDOMInterface(*element, interface) {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    }
                    return Some(self.PrepareStyleDeclaration(CSSWrapperKey::InlineStyle(*element)));
                }
                // HTMLOrSVGOrMathMLElement::dataset: the element's
                // DOMStringMap (`dataset`).
                if member == "dataset"
                    && matches!(interface.as_str(), "HTMLElement" | "SVGElement" | "MathMLElement")
                {
                    if !self.ImplementsDOMInterface(*element, interface) {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    }
                    return Some(self.PrepareDataset(*element));
                }
            }
        }
        // The generated members on the Window store's wrappers, routed to
        // their areas: Storage, IdleDeadline and the Performance family
        // (webapi_window), the GPU (webapi_webgpu).
        let local = |value: &HostValue| self.LocalHostObject(value);
        let store = &self.window_store;
        if let Some(continuation) = window_members::PrepareStorageMember(store, call, &local)
            .or_else(|| window_members::PrepareIdleDeadlineMember(store, call, &local))
            .or_else(|| window_members::PreparePerformanceMember(store, call, &local))
            .or_else(|| webapi_webgpu::window_gpu::PrepareGPUMember(store, call, &local))
            .or_else(|| self.PrepareAnimationMember(call, &local))
        {
            return Some(continuation);
        }
        // The generated Window's fetch() host member.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domInvoke" {
            if let [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(member), arguments @ ..] =
                call.arguments
            {
                if member == "fetch" {
                    return Some(self.PrepareWindowFetch(arguments));
                }
                // The [HTMLConstructor] of the generated HTML element
                // interfaces (the Web IDL runtime's constructHTMLElement).
                if member == "__htmlConstruct" {
                    return Some(self.PrepareHTMLConstructor(arguments));
                }
                // Window::getComputedStyle (local_dom_window.cc): the
                // element's CSSComputedStyleDeclaration. The generated
                // binding checked the Element argument.
                if member == "getComputedStyle" {
                    // The Element crossed from the realm global host's
                    // namespace (a retained reference of this one).
                    let Some(element) = arguments.first().and_then(|value| self.LocalHostObject(value))
                    else {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    };
                    return Some(self.PrepareStyleDeclaration(CSSWrapperKey::ComputedStyle(element)));
                }
                if member == "matchMedia" {
                    let owner = self.window_store.clone();
                    let arguments = arguments.to_vec();
                    return Some(Box::new(move |_| owner.MatchMedia(&arguments)));
                }
            }
        }
        // WebGLRenderingContextBase getParameter / readPixels (generated
        // host members): typed-array results and the destination view need
        // the realm runtime (`webapi_webgl::bindings::PrepareContextMember`).
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domInvoke" {
            if let [value, HostValue::String(member), rest @ ..] = call.arguments {
                if let Some(id) = self.LocalHostObject(value).filter(|id| self.webgl_contexts.Contains(*id)) {
                    if let Some(continuation) =
                        webapi_webgl::bindings::PrepareContextMember(&self.webgl_contexts, id, member, rest)
                    {
                        return Some(continuation);
                    }
                }
            }
        }
        // HTMLElement.innerText's setter and HTMLOptionsCollection's
        // mutators (`webapi_html::html_element_text`, `options_collection`):
        // several DOM mutations, each applied before the next is computed.
        let options_root = |id: HostObjectId| {
            self.collections
                .borrow()
                .get(&id)
                .filter(|collection| collection.kind == "options")
                .map(|collection| collection.root)
        };
        let realm = webapi_html::text_and_options_members::TextAndOptionsRealm {
            document: &self.document,
            emit: &self.emit_mutation,
            options_root: &options_root,
            local: &|value| self.LocalHostObject(value),
            is_html_element: &|id| self.ImplementsDOMInterface(id, "HTMLElement"),
        };
        if let Some(continuation) =
            webapi_html::text_and_options_members::PrepareTextAndOptionsMember(&realm, call)
        {
            return Some(continuation);
        }
        // FontFaceSet.ready (a host member: the Document's ready property)
        // and the CSS area's promise-returning operations
        // (CSSStyleSheet.replace, FontFaceSet.load), whose value the area
        // answers and whose promise is ToResolvedPromise in the realm.
        match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver,
                interface: "FontFaceSet",
                member: "ready",
            }) => {
                if let Some(continuation) =
                    self.LocalHostObject(receiver).and_then(|id| self.PrepareFontFaceSetReady(id))
                {
                    return Some(continuation);
                }
            }
            Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
                receiver,
                member: member @ ("replace" | "load"),
                arguments,
            }) => {
                if let Some(id) = self.LocalHostObject(receiver).filter(|id| self.CSSReceiverOf(*id).is_some()) {
                    let mut result = self
                        .DispatchCSS(id, IDLOperation::Call, member, arguments)
                        .unwrap_or_else(Self::unhandled);
                    // The DOMException a member raised is thrown, which the
                    // generated promise wrapper turns into a rejection.
                    if let HostValue::Record(fields) = &result.value {
                        if let [(name_key, name), (message_key, message)] = fields.as_slice() {
                            if name_key == "exceptionName" && message_key == "message" {
                                let thrown =
                                    self.CreateNativeDOMExceptionValues(name.clone(), message.clone());
                                result = HostResult {
                                    thrown: Some(thrown),
                                    ..Default::default()
                                };
                            }
                        }
                    }
                    return Some(Box::new(move |runtime| {
                        webapi_bindings::host_result::ToResolvedPromise(result, runtime)
                    }));
                }
            }
            _ => {}
        }
        // The fetch area's generated members (AbortController, AbortSignal,
        // Trusted Types) run with the script invocation.
        if let Some(continuation) = self.PrepareFetchMember(call) {
            return Some(continuation);
        }
        // The generated Event attributes of a NavigateEvent read its native
        // event's base (the fetch area's `__navigationEventBase`).
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
            receiver,
            interface: "Event",
            member,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if matches!(
                member,
                "type" | "bubbles" | "cancelable" | "composed" | "isTrusted" | "defaultPrevented"
                    | "timeStamp"
            ) {
                if let Some(id) = self.LocalHostObject(receiver) {
                    if self.native_record_classes.borrow().get(&id) == Some(&"NavigateEvent") {
                        return self.native_store.Prepare(
                            id,
                            "__navigationEventBase",
                            &[HostValue::String(member.into())],
                        );
                    }
                }
            }
        }
        // The generated DataTransfer family (webapi_events data_transfer),
        // DataTransfer.setDragImage over the Page's doors.
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
            receiver,
            member: "setDragImage",
            arguments,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if let Some(id) = self.LocalHostObject(receiver) {
                if webapi_events::data_transfer::DataTransferInterfaceOf(&*self.native_store, id)
                    == Some("DataTransfer")
                {
                    let result = self.SetInputDataTransferDragImage(id, arguments);
                    return Some(Box::new(move |_| result));
                }
            }
        }
        if let Some(continuation) = webapi_events::data_transfer::PrepareDataTransferMember(
            &self.native_store,
            call,
            &|value| self.LocalHostObject(value),
        ) {
            return Some(continuation);
        }
        // The generated CustomElementRegistry (webapi_html
        // custom_element_registry.idl).
        if let Some(continuation) = self.PrepareCustomElementRegistryMember(call) {
            return Some(continuation);
        }
        // The generated CloseWatcher (webapi_html close_watcher.idl).
        if let Some(continuation) = webapi_html::close_watcher::PrepareCloseWatcherMember(
            &self.native_store,
            call,
            &|value| self.LocalHostObject(value),
        ) {
            return Some(continuation);
        }
        // The Window's generated History and MediaQueryLists (webapi_window
        // history.idl, media_query_list.idl).
        let local = |value: &HostValue| self.LocalHostObject(value);
        if let Some(continuation) =
            window_members::PrepareHistoryMember(&self.window_store, call, &local).or_else(|| {
                window_members::PrepareMediaQueryListMember(&self.window_store, call, &local)
            })
        {
            return Some(continuation);
        }
        // TreeWalker / NodeIterator traversals run the NodeFilter.
        if let Some(continuation) = self.PrepareTraversalMember(call) {
            return Some(continuation);
        }
        // Ordinary properties are resolved by the JavaScript engine. Do not
        // prepare a native mutation until an installed IDL setter is selected.
        if call.operation == HostOperation::kSet && self.UsesOrdinaryNodeProperties(call.receiver) {
            return None;
        }
        let (id, member) = if call.operation == HostOperation::kCall
            && call.receiver == 0
            && call.member == "__domInvoke"
        {
            if let [HostValue::Object(o), HostValue::String(n), ..] = call.arguments {
                (o.id, n.as_str())
            } else {
                return None;
            }
        } else {
            (call.receiver, call.member)
        };
        // A named CSSStyleDeclaration write (V8CSSStyleDeclaration's
        // NamedPropertySetterCallback -> AnonymousNamedSetter) is none of the
        // special operations below: go straight to its receiver check and
        // mutation scope.
        let named_style_write =
            call.operation == HostOperation::kCall
                && member == NAMED_SETTER
                && self.css_wrappers.borrow().Key(id).is_some();
        'operations: {
        if named_style_write {
            break 'operations;
        }
        if call.operation == HostOperation::kCall {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            if let Some(continuation) = self.PrepareRangeSelection(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareElementScroll(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareFullscreen(id, member) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareEditorCommand(id, member, arguments) {
                return Some(continuation);
            }
        }
        // HTMLFrameOwnerElement::contentWindow / contentDocument (host
        // members of the generated HTMLIFrameElement). Release the bindings
        // and DOM borrows before lazily initializing the child's
        // LocalWindowProxy (which can execute binding bootstrap).
        let frame_member = match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver: HostValue::Object(object),
                interface: "HTMLIFrameElement",
                member: member @ ("contentWindow" | "contentDocument"),
            }) => Some((object.id, member)),
            _ => None,
        };
        if let Some((id, member)) = frame_member {
            let valid = self.node(id).is_some_and(|index| {
                self.document
                    .borrow()
                    .GetDocument()
                    .Node(index)
                    .IsHTMLElement("iframe")
            });
            if !valid {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let property = if member == "contentWindow" {
                FrameProperty::ContentWindow
            } else {
                FrameProperty::ContentDocument
            };
            let getter = self.services.host.read_frame.clone();
            return Some(Box::new(move |runtime| {
                getter.as_ref().map_or_else(
                    || Self::value(HostValue::Null(JavaScriptNull)),
                    |getter| getter(id, property, runtime),
                )
            }));
        }
        if call.operation == HostOperation::kCall
            && (member.starts_with("__abort")
                || member.starts_with("__navigation")
                || member.starts_with("__trustedTypes")
                || (member.starts_with("__inputDataTransfer")
                    && member != "__inputDataTransferSetDragImage")
                || member == "__eventTargetCreate"
                || member == "__fetchStart")
        {
            let args = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            return self.native_store.Prepare(id, member, args);
        }
        // The generated DOMException constructor (webapi_dom
        // dom_exception.idl): DOMException::Create's native record, with
        // the current VM stack captured on it.
        if id == 0 && call.operation == HostOperation::kCall && member == "__idlConstruct" {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            if let [HostValue::String(interface), rest @ ..] = arguments {
                if interface == "DOMException" {
                    return Some(self.PrepareDOMExceptionConstructor(rest));
                }
            }
        }
        if call.operation == HostOperation::kCall && member == "__domCreateGetter" {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            return Some(Self::PrepareGetter(arguments));
        }
        // This internal getter only reads the tree. Validate its receiver in
        // call(), without a second node lookup or preparing a mutation emitter.
        if call.operation == HostOperation::kCall
            && matches!(
                member,
                "__sibling" | "__domHasInterface" | "__domAttributeGetter"
            )
        {
            return None;
        }
        // cpp: webapi/dom_bindings.cc:634-653
        // Synthetic dispatch can call back into this host. Prepare under the
        // host borrow, then enter Interaction on the active runtime after it
        // has been released (including Window's delegating host borrow).
        if call.operation == HostOperation::kCall && member == "dispatchEvent" {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            // The generated EventTarget.dispatchEvent passes the checked
            // Event alone (`webapi_events::bindings`).
            if let [event] = arguments {
                return Some(webapi_events::realm_events::PrepareGeneratedDispatch(&*self, id, event));
            }
            return Some(webapi_events::realm_events::PrepareSyntheticDispatch(&*self, id, arguments));
        }
        }
        // ElementInternals.checkValidity / reportValidity validate the
        // form-associated target element (element_internals.cc) through
        // the same FormValidationHandler continuation as a listed element.
        let internals_target = if call.operation == HostOperation::kCall
            && matches!(member, "checkValidity" | "reportValidity")
        {
            self.InternalsTarget(id)
        } else {
            None
        };
        if let Some(target) = internals_target {
            if let Err(error) =
                webapi_html::element_internals::RequireFormAssociated(&self.document, target)
            {
                return Some(Box::new(move |_| webapi_dom::dom_exception::ThrowDOMException(&error)));
            }
        }
        let id = internals_target.unwrap_or(id);
        // Preserve call routing: collections/bound events/invalid objects must
        // go through Invoke; source Node(receiver) precedes focus/blur.
        // cpp: webapi/dom_bindings.cc:773-774
        if self.node(id).is_none() {
            return None;
        }
        // Attribute writes only need the two-phase continuation when applying
        // the mutation can reenter JavaScript. Blink similarly skips mutation
        // observer record delivery when no observer has attribute interest.
        // Keep image request attributes on the scoped path because a cached
        // resource may synchronously dispatch its completion event.
        if call.operation == HostOperation::kCall
            && matches!(member, "setAttribute" | "removeAttribute")
            && !self
                .document
                .borrow()
                .GetDocument()
                .HasMutationObserversOfType(dom::mutation_observers::MutationType::Attributes)
            && !self
                .document
                .borrow()
                .GetDocument()
                .HasCustomElementDefinitions()
        {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            let resource_request = arguments.first().is_some_and(|value| {
                matches!(value, HostValue::String(name) if matches!(name.to_ascii_lowercase().as_str(), "src" | "srcset" | "sizes" | "referrerpolicy"))
            });
            if !resource_request {
                return None;
            }
        }
        // cpp: webapi/dom_bindings.cc:818-821
        // Copy callback out of bindings
        //
        // caller executes only after host/window/DOM borrows are released.
        if call.operation == HostOperation::kCall && matches!(member, "focus" | "blur") {
            let handler = self.change_focus.clone();
            let focus = member == "focus";
            return Some(Box::new(move |runtime| {
                if let Some(handler) = handler {
                    handler(id, focus, runtime);
                }
                HostResult::default()
            }));
        }
        // HTMLElement::click (a host member of the generated HTMLElement):
        // the Page's simulated click from script.
        if call.operation == HostOperation::kCall && member == "click" {
            if !self.ImplementsDOMInterface(id, "HTMLElement") {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let handler = self.simulated_click.clone();
            return Some(Box::new(move |runtime| {
                if let Some(handler) = handler {
                    handler(id, runtime);
                }
                HostResult::default()
            }));
        }
        if call.operation == HostOperation::kCall
            && matches!(member, "checkValidity" | "reportValidity")
        {
            if !webapi_html::form_validation::IsValidationTarget(&self.document, id) {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let handler = self.services.host.validate_form.clone();
            let report = member == "reportValidity";
            return Some(Box::new(move |runtime| match handler {
                Some(handler) => match handler(id, report, runtime) {
                    Ok(value) => Self::value(HostValue::Boolean(value)),
                    Err(error) => {
                        Self::type_error(&format!("Form validation service required: {error:?}"))
                    }
                },
                None => Self::type_error("Native validation dispatcher required"),
            }));
        }
        if call.operation == HostOperation::kCall && matches!(member, "submit" | "requestSubmit") {
            let arguments = if call.receiver == 0 && call.member == "__domInvoke" {
                &call.arguments[2..]
            } else {
                call.arguments
            };
            let submitter = arguments.first().and_then(|value| {
                if let HostValue::Object(object) = value {
                    Some(object.id)
                } else {
                    None
                }
            });
            // HTMLFormElement::requestSubmit's submitter checks
            // (html_form_element.cc).
            if member == "requestSubmit" {
                let checked = {
                    let owner = self.document.borrow();
                    webapi_html::form_controls::CheckSubmitter(owner.GetDocument(), id, submitter)
                };
                if let Err(error) = checked {
                    return Some(Box::new(move |_| error));
                }
            }
            let handler = self.services.host.submit_form.clone();
            let dispatch_event = member == "requestSubmit";
            return Some(Box::new(move |runtime| {
                if let Some(handler) = handler {
                    handler(id, submitter, dispatch_event, runtime);
                }
                HostResult::default()
            }));
        }
        self.PrepareScopedMutation(call, member)
    }

    pub(super) fn InvokeHostWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        struct WorldScope {
            slot: Rc<RefCell<Option<Rc<style::ProductionCSSDOMWrapperWorld>>>>,
            previous: Option<Rc<style::ProductionCSSDOMWrapperWorld>>,
        }
        impl Drop for WorldScope {
            fn drop(&mut self) {
                *self.slot.borrow_mut() = self.previous.take();
            }
        }
        struct CallbackScope {
            slot: Rc<RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>>,
            previous: Option<javascript::javascript_runtime::JavaScriptCallbackContext>,
        }
        impl Drop for CallbackScope {
            fn drop(&mut self) {
                *self.slot.borrow_mut() = self.previous.take();
            }
        }
        let callback_context = runtime.CallbackContext();
        let world_id = callback_context.WorldId();
        let slot = self.callback_context.clone();
        let previous = slot.borrow_mut().replace(callback_context);
        let _callback_scope = CallbackScope { slot, previous };
        let slot = self.cssom_world.clone();
        // This binding is installed only for the actual main-world ScriptState;
        // no isolated-world constructor is admitted by BindRuntime.
        let identity = runtime.RealmIdentity();
        let world = match &self.cssom_world_value {
            Some(world) if world.identity == identity && world.world_id == world_id => {
                world.clone()
            }
            _ => {
                let world = Rc::new(style::ProductionCSSDOMWrapperWorld { identity, world_id });
                self.cssom_world_value = Some(world.clone());
                world
            }
        };
        let previous = slot.borrow_mut().replace(world);
        let _scope = WorldScope { slot, previous };
        self.Invoke(call)
    }
    pub(super) fn InvokeHost(&mut self, call: &HostCall<'_>) -> HostResult {
        if self.DocumentHostObjectId() == Some(call.receiver)
            && call.operation == HostOperation::kGet
            && matches!(
                call.member,
                "URL" | "documentURI" | "domain" | "location" | "cookie"
            )
        {
            // An old Document remains in its original namespace after the
            // Window's current Document changes. Its URL and detached-Window
            // state must not be read from the new Window's equal native id.
            return self.get(call.receiver, call.member);
        }
        // Blink installs regular IDL attributes/methods on interface prototypes.
        // The wrapper's existing Reflect path must select the own/inherited
        // descriptor and carry the actual ECMAScript receiver. Only genuine
        // exotic records, collections, bound events and globals use projection.
        if matches!(call.operation, HostOperation::kGet | HostOperation::kSet)
            && (self.UsesOrdinaryNodeProperties(call.receiver))
        {
            return Self::unhandled();
        }
        if call.symbol != HostSymbol::kNone {
            if call.operation == HostOperation::kGet
                && call.symbol == HostSymbol::kIterator
                && (self.collections.borrow().contains_key(&call.receiver)
                    || self.iterators.borrow().contains_key(&call.receiver))
            {
                return Self::value(HostValue::Method(HostMethodRef {
                    receiver: call.receiver,
                    name: "@@iterator".into(),
                }));
            }
            return Self::unhandled();
        }
        // CSSRuleList's host property path (its indexed getter); a CSS
        // wrapper takes no host-intercepted writes.
        if matches!(call.operation, HostOperation::kGet | HostOperation::kSet)
            && self.css_wrappers.borrow().Key(call.receiver).is_some()
        {
            return if call.operation == HostOperation::kGet {
                self.CSSPropertyGet(call.receiver, call.member)
            } else {
                Self::unhandled()
            };
        }
        match call.operation {
            HostOperation::kGet => {
                // A bound Event's members: the generated events-area
                // attributes first, then the wrapper's dispatch state.
                if self.services.IsEvent(call.receiver) {
                    if let Some(result) = self.DispatchEventsMember(
                        call.receiver,
                        IDLOperation::Get,
                        call.member,
                        &[],
                    ) {
                        return result;
                    }
                }
                self.get(call.receiver, call.member)
            }
            HostOperation::kSet => self.set(call.receiver, call.member, call.arguments),
            HostOperation::kCall => self.call(call.receiver, call.member, call.arguments),
            HostOperation::kConstruct => Self::type_error("DOM constructors are not installed yet"),
        }
    }

    pub(super) fn UsesOrdinaryHostProperties(&self, id: HostObjectId) -> bool {
        if self.DocumentHostObjectId() == Some(id) {
            return false;
        }
        // Blink's ordinary IDL Node/Element wrappers use their installed
        // prototype descriptors. Collections and other exotic records still
        // require host property interception.
        (self.native_record_classes.borrow().contains_key(&id)
            && !self.native_store.IsInputIndexedObject(id)
            && !self.IsGeometryList(id)
            && !self.IsTokenList(id)
            && !self.IsNamedNodeMap(id))
            || self.webgl_contexts.WrapperInterfaceName(id).is_some()
            || self.UsesOrdinaryNodeProperties(id)
            || self.css_wrappers.borrow().UsesOrdinaryProperties(id)
    }
}

impl DOMJavaScriptBindings {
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

pub(super) fn is_method(node_type: DOMNodeType, member: &str) -> bool {
    if member == "isEqualNode" {
        return true;
    }
    if matches!(member, "addEventListener" | "removeEventListener") {
        return matches!(node_type, DOMNodeType::kDocument | DOMNodeType::kElement);
    }
    if matches!(
        member,
        "querySelector" | "querySelectorAll" | "getElementsByTagName" | "getElementsByClassName"
    ) {
        return matches!(
            node_type,
            DOMNodeType::kDocument | DOMNodeType::kElement | DOMNodeType::kDocumentFragment
        );
    }
    if matches!(member, "matches" | "closest") {
        return node_type == DOMNodeType::kElement;
    }
    if matches!(
        member,
        "setPointerCapture" | "releasePointerCapture" | "hasPointerCapture"
    ) {
        return node_type == DOMNodeType::kElement;
    }
    if member == "getElementById" {
        return node_type == DOMNodeType::kDocument;
    }
    if member == "requestFullscreen" {
        return node_type == DOMNodeType::kElement;
    }
    if member == "exitFullscreen" {
        return node_type == DOMNodeType::kDocument;
    }
    if matches!(
        member,
        "getAttribute" | "hasAttribute" | "setAttribute" | "setAttributeNS" | "removeAttribute"
    ) {
        return node_type == DOMNodeType::kElement;
    }
    false
}

/// The interface of a live collection of `kind`: the static and live
/// NodeLists (selector snapshots, childNodes, labels, getElementsByName),
/// HTMLSelectElement.options' HTMLOptionsCollection, or an HTMLCollection.
pub(super) fn CollectionInterfaceName(kind: &str) -> &'static str {
    match kind {
        "options" => "HTMLOptionsCollection",
        "snapshot" | "childNodes" | "labels" | "getElementsByName" => "NodeList",
        _ => "HTMLCollection",
    }
}

/// The generated interface whose members a collection of `kind` answers
/// natively: NodeList, else HTMLCollection (HTMLOptionsCollection's own
/// members are the HTML area's; its inherited ones are HTMLCollection's).
pub(super) fn CollectionDispatchInterface(kind: &str) -> &'static str {
    match CollectionInterfaceName(kind) {
        "NodeList" => "NodeList",
        _ => "HTMLCollection",
    }
}

// cpp: webapi/dom_bindings.cc:189-197
pub(super) fn is_event_handler(name: &str) -> bool {
    matches!(
        name,
        "onload"
            | "onerror"
            | "onabort"
            | "onnavigate"
            | "onnavigatesuccess"
            | "onnavigateerror"
            | "oncurrententrychange"
            | "ondispose"
            | "oninput"
            | "onchange"
            | "onclick"
            | "onkeydown"
            | "onkeyup"
            | "onkeypress"
            | "onfocus"
            | "onblur"
            | "onsubmit"
            | "onreset"
            | "onmousedown"
            | "onmouseup"
            | "onmousemove"
            | "onreadystatechange"
            | "onfullscreenchange"
            | "onfullscreenerror"
    )
}
