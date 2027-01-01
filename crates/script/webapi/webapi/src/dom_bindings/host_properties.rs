//! The host-intercepted property reads and writes of the bindings'
//! receivers (moved from the member-name router, `host_router.rs`, group
//! 13a): the realm global's host functions, the exotic receivers whose
//! properties the host answers (live collections' indexed properties and
//! `length`, result records, collection iterators: Blink's indexed and
//! named property interceptors), and the raw protocol of Node and Event
//! receivers before the generated bootstrap installed their
//! prototypes (event handler attributes, the legacy node getters and
//! setters, the Range / geometry / token list / DOM object fallbacks).
//! The generated members never come here: their member functions' typed
//! calls run in `member_calls`.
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
        let collections = self.collections.borrow();
        if let Some(collection) = collections.get(&receiver) {
            // HTMLOptionsCollection's own operations live on its generated
            // prototype.
            if collection.kind == "options" && matches!(member, "add" | "remove" | "selectedIndex") {
                return Self::unhandled();
            }
            if member == "item"
                || (member == "namedItem"
                    && CollectionDispatchInterface(&collection.kind) != "NodeList")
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
            // HTMLAllCollection has a named property getter in addition
            // to the indexed getter. A miss falls through to the prototype.
            if collection.kind == "all" && member != "length" {
                let root = collection.root;
                drop(collections);
                let result = self.DocumentAllItem(root, member, true);
                return if matches!(result.value, HostValue::Null(_)) {
                    Self::unhandled()
                } else {
                    result
                };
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
        drop(collections);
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
            // The realm's host functions of the generated bootstrap's
            // runtime (`HOST_FUNCTIONS`).
            if HOST_FUNCTIONS.contains(&member) {
                return self.method(0, member);
            }
            if member == "document" {
                let root = self.document.borrow().GetDocument().Root();
                let id = self.document.borrow().GetDocument().Node(root).Id();
                return Self::value(HostValue::Object(HostObjectRef { id }));
            }
            // DOMWindow::window / self / frames (dom_window.h: each returns
            // self(), the Window's WindowProxy); parent / top without a
            // Frame host (PrepareHostInvocation answers them with one).
            if matches!(member, "window" | "self" | "frames" | "parent" | "top") {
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
            // TextTrackList and TextTrackCueList expose only supported
            // array indices here. Ordinary names use the IDL prototype.
            if matches!(self.TrackInterface(receiver), Some("TextTrackList" | "TextTrackCueList")) {
                if let Ok(index) = member.parse::<u32>() {
                    if member == index.to_string() {
                        return self.TrackIndex(receiver, index as usize).unwrap_or_else(Self::unhandled);
                    }
                }
                return Self::unhandled();
            }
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
        if let Some(result) = webapi_dom::element::GetElementAttribute(document, index, member) {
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
                    as interaction::events::EventListenerRef,
            )
        } else {
            None
        };
        let added = listener.is_some();
        target.SetAttributeEventListener(event_type, listener);
        // EventTarget::SetAttributeEventListener adds the listener through
        // AddEventListenerInternal, so LocalDOMWindow::AddedEventListener
        // runs DOMWindowStorageController::DidAddEventListener
        // (dom_window_storage_controller.cc:37-50).
        if added && previous.is_none() {
            self.DidAddWindowEventListener(receiver, event_type);
        }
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

    pub(super) fn UsesOrdinaryHostProperties(&self, id: HostObjectId) -> bool {
        // Blink's ordinary IDL Node/Element wrappers use their installed
        // prototype descriptors. Collections and other exotic records still
        // require host property interception.
        (self.native_record_classes.borrow().contains_key(&id)
            && !self.native_store.IsInputIndexedObject(id)
            && !self.IsGeometryList(id)
            && self.TrackInterface(id) != Some("TextTrackList")
            && !self.IsTokenList(id)
            && !self.IsNamedNodeMap(id))
            || self.canvas_contexts.iter().any(|c| c.interface(id).is_some())
            || self.UsesOrdinaryNodeProperties(id)
            || self.css_wrappers.borrow().UsesOrdinaryProperties(id)
            // Event.idl has no indexed or named property handlers. Once its
            // interface is installed, use the instance and prototype chain
            // (idl_member_installer.cc:245-252), including author overrides.
            || (self.services.IsEvent(id)
                && self.WrapperInterface(id).is_some_and(|name| {
                    self.prototypes.contains_key::<str>(name.as_ref())
                }))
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
/// HTMLSelectElement.options' HTMLOptionsCollection, HTMLFormElement.
/// elements' HTMLFormControlsCollection, or an HTMLCollection.
pub(super) fn CollectionInterfaceName(kind: &str) -> &'static str {
    match kind {
        "all" => "HTMLAllCollection",
        "options" => "HTMLOptionsCollection",
        "formControls" => "HTMLFormControlsCollection",
        "radioNodeList" | "radioImgNodeList" => "RadioNodeList",
        "snapshot" | "childNodes" | "labels" | "getElementsByName" => "NodeList",
        _ => "HTMLCollection",
    }
}

/// The generated interface whose members a collection of `kind` answers
/// natively: NodeList, else HTMLCollection (HTMLOptionsCollection's own
/// members are the HTML area's; its inherited ones are HTMLCollection's).
pub(super) fn CollectionDispatchInterface(kind: &str) -> &'static str {
    match CollectionInterfaceName(kind) {
        "NodeList" | "RadioNodeList" => "NodeList",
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
            | "onvisibilitychange"
            | "onfullscreenchange"
            | "onfullscreenerror"
    )
}
