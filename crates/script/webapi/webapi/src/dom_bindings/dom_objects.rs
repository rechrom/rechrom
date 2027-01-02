//! Handoffs to the DOM area's platform objects
//! (`webapi_dom::platform_objects`): this realm lends its per-area state as
//! a `DOMArea`, and the Window store is the area's `ObserverHost`.
use super::*;
pub(super) use webapi_dom::platform_objects::{MutationObserverScriptHost, SelectionOwner};
use webapi_dom::platform_objects::DOMArea;
use webapi_dom::script_wrappers as wrappers;

/// The Window store as the DOM area's observers borrow it
/// (`webapi_dom::observers`).
impl webapi_dom::observers::ObserverHost for window_store::WindowWrapperStore {
    fn ObserverState(&self) -> &webapi_dom::observers::WindowObservers {
        &self.observers
    }
    fn ForeignElement(&self, value: &HostValue) -> Option<webapi_dom::observers::ForeignObserverElement> {
        let foreign = cross_document::ForeignNode::Resolve(value, &self.Document()?)?.ok()?;
        Some(foreign.ObserverElement())
    }
    fn Wrap(&self, interface: &'static str, object: Rc<dyn std::any::Any>) -> u64 {
        wrappers::WrapObserverObject(self, interface, object)
    }
    fn Native(&self, id: u64) -> Option<Rc<dyn std::any::Any>> {
        webapi_dom::wrappers::DOMWrapperStore::Native(self, id)
    }
    fn WrapRect(&self, rect: Rc<webapi_dom::geometry::DOMRectNative>) -> u64 {
        use webapi_dom::geometry::{GeometryObject, GeometryWrappers};
        self.GeometryWrapper(GeometryObject::Rect(rect)).id
    }
    fn SetObserving(&self, observer: u64, observing: bool) {
        webapi_fetch::wrapper_store::NativeWrapperStore::PublishChange(
            self,
            javascript::javascript_runtime::HostObjectTraceChange::Root {
                id: observer,
                reason: webapi_dom::platform_objects::OBSERVING_ROOT_REASON,
                rooted: observing,
            },
        );
    }
    fn ScriptValue(&self, value: HostValue) -> HostValue {
        self.NamespaceValue(value)
    }
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        self.PostWindowTask(task)
    }
    fn IsContextDestroyed(&self) -> bool {
        webapi_bindings::wrapper_store::NativeObjectStore::IsContextDestroyed(self)
    }
    fn Document(&self) -> Option<Rc<RefCell<DOM>>> {
        webapi_fetch::wrapper_store::FetchExecutionContext::Document(self)
    }
}

impl DOMJavaScriptBindings {
    /// This realm's state of the DOM area, lent for one host call.
    pub(super) fn DOMArea(&self) -> DOMArea<'_, window_store::WindowWrapperStore> {
        DOMArea {
            xpath: self.native_store.xpath,
            document: &self.document,
            store: &self.native_store,
            emit_mutation: &self.emit_mutation,
            mutation_observers: &self.native_mutation_observers,
            attr_nodes: &self.attr_nodes,
            dom_implementations: &self.dom_implementations,
            selection_object: &self.selection_object,
            token_lists: &self.token_lists,
            datasets: &self.datasets,
            dataset_wrappers: &self.dataset_wrappers,
            svg_properties: self.svg_properties.as_ref(),
        }
    }

    pub(super) fn DOMObjectImplements(&self, receiver: HostObjectId, interface: &str) -> Option<bool> {
        self.DOMArea().DOMObjectImplements(receiver, interface)
    }

    pub(super) fn DispatchDOMObject(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        self.DOMArea().DispatchDOMObject(
            receiver,
            operation,
            member,
            arguments,
            &|nodes| self.StaticNodeList(nodes),
            &|| self.native_store.FrameForDocument(&self.document),
        )
    }

    pub(super) fn ConstructDOMObject(&self, interface: &str, arguments: &[HostValue]) -> Option<HostResult> {
        self.DOMArea().ConstructDOMObject(interface, arguments, &|nodes| self.StaticNodeList(nodes))
    }

    pub(super) fn PrepareTraversalMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        self.DOMArea().PrepareTraversalMember(call, &|value| self.LocalHostObject(value))
    }

    pub(super) fn PrepareXPathMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if !crate::modules::XPath::AVAILABLE || !self.native_store.xpath {
            return None;
        }
        self.DOMArea().PrepareXPathMember(call, &|value| self.LocalHostObject(value))
    }

    pub(super) fn CreateTraversal(&self, member: &str, arguments: &[HostValue]) -> HostResult {
        self.DOMArea().CreateTraversal(member, arguments)
    }

    pub(super) fn DocumentImplementation(&self, document: HostObjectId) -> HostResult {
        self.DOMArea().DocumentImplementation(document)
    }

    pub(super) fn DocumentSelection(&self) -> HostResult {
        self.DOMArea().DocumentSelection()
    }

    pub(crate) fn SelectionWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        self.DOMArea().SelectionWrapperSource()
    }

    pub(super) fn IsDOMObjectInterface(interface: &str) -> bool {
        webapi_dom::platform_objects::IsDOMObjectInterface(interface)
    }

    pub(super) fn ElementAttributes(&self, element: HostObjectId) -> HostResult {
        self.DOMArea().ElementAttributes(element)
    }

    pub(super) fn IsNamedNodeMap(&self, receiver: HostObjectId) -> bool {
        self.DOMArea().DOMObjectInterface(receiver) == Some("NamedNodeMap")
    }

    pub(super) fn AttrNodeMember(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        self.DOMArea().AttrNodeMember(receiver, operation, member, arguments)
    }

    pub(super) fn IsDocumentNode(&self, receiver: HostObjectId) -> bool {
        self.DOMArea().IsDocumentNode(receiver)
    }
}
