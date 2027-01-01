//! ElementIntersectionObserverData and Document's canonical controller slot.
use super::*;
impl crate::supplementable::Supplement<DOMNode> for ElementIntersectionObserverState {}

#[derive(Default)]
pub(super) struct ElementIntersectionObserverState {
    data: Rc<intersection_observer::ElementIntersectionObserverData>,
    target: RefCell<Option<Rc<dyn intersection_observer::IntersectionObserverTarget>>>,
}
impl crate::supplementable::Supplement<crate::document_metadata::DocumentMetadata>
    for intersection_observer::IntersectionObserverController {}

impl PersistentDocument {
    /// Factory-retained HTMLImageElement class, shared by LazyMediaHelper.
    pub fn IsHTMLImageElement(&self, node: usize) -> bool {
        matches!(self.arena[node].class, DOMNodeClass::HTMLImageElement)
    }

    fn EnsureIntersectionObserverState(&self, node: usize) -> Rc<ElementIntersectionObserverState> {
        assert!(matches!(
            self.Node(node).Type(),
            DOMNodeType::kElement | DOMNodeType::kDocument
        ));
        self.arena[node].supplements.Ensure()
    }
    pub fn EnsureIntersectionObserverData(
        &self,
        node: usize,
    ) -> Rc<intersection_observer::ElementIntersectionObserverData> {
        self.EnsureIntersectionObserverState(node).data.clone()
    }
    pub fn IntersectionObserverTarget(
        &self,
        node: usize,
    ) -> Option<Rc<dyn intersection_observer::IntersectionObserverTarget>> {
        let state = self.arena[node].supplements.Get::<ElementIntersectionObserverState>()?;
        let target = state.target.borrow().clone();
        target
    }
    pub fn SetIntersectionObserverTarget(
        &self,
        node: usize,
        target: Rc<dyn intersection_observer::IntersectionObserverTarget>,
    ) {
        let state = self.EnsureIntersectionObserverState(node);
        assert!(Rc::ptr_eq(&target.Data(), &state.data));
        assert!(
            state.target.borrow().is_none(),
            "one canonical Node intersection target"
        );
        *state.target.borrow_mut() = Some(target);
    }
    pub fn IntersectionController(
        &self,
        document: crate::Node,
    ) -> Option<Rc<intersection_observer::IntersectionObserverController>> {
        let index = self.FindNodeById(document.Id())?;
        if self.NodeHandle(index) != document {
            return None;
        }
        self.document_metadata
            .get(&document.Id())?
            .supplements
            .Get()
    }
    pub fn SetIntersectionController(
        &self,
        document: crate::Node,
        controller: Rc<intersection_observer::IntersectionObserverController>,
    ) {
        let index = self
            .FindNodeById(document.Id())
            .expect("same Document identity");
        assert_eq!(self.NodeHandle(index), document);
        self.document_metadata
            .get(&document.Id())
            .expect("Document metadata allocated with owner")
            .supplements
            .Provide(controller);
    }
    pub fn IntersectionObserverOwnerDocument(&self, node: usize) -> crate::Node {
        if self.Node(node).Type() == DOMNodeType::kDocument {
            self.NodeHandle(node)
        } else {
            self.Node(node)
                .OwnerDocumentNode()
                .expect("canonical Node owner document")
        }
    }
    pub(super) fn RecordIntersectionObserverConnected(&self, node: usize) {
        if self.arena[node]
            .supplements
            .Get::<ElementIntersectionObserverState>()
            .is_some_and(|state| !state.data.IsEmpty())
        {
            self.AttributeLifecycle()
                .RecordIntersectionObserverConnected(self.Node(node).Id());
        }
    }
}
