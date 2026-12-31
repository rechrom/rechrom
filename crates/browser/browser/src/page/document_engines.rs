//! Document, style, layout and animation instances installed together in a frame.
use super::*;

/// Move the supplied engines into the first Document. Replacement Documents
/// inherit the implementation choices without sharing live document state.
pub struct DocumentEngines {
    pub document: Rc<dyn document::engine::IDocumentEngine>,
    pub style: Option<Rc<dyn PageStyle>>,
    pub layout: Option<Rc<dyn PageLayout>>,
    pub animation: Box<dyn animation::IAnimationEngine>,
}

impl DocumentEngines {
    pub fn new(
        document: Rc<dyn document::engine::IDocumentEngine>,
        style: Option<Rc<dyn PageStyle>>,
        layout: Option<Rc<dyn PageLayout>>,
        animation: Box<dyn animation::IAnimationEngine>,
    ) -> Self {
        Self {
            document,
            style,
            layout,
            animation,
        }
    }

    pub fn default_in(
        allocator: &crate::MemoryAllocator,
        components: crate::StyleComponents,
    ) -> Self {
        let dom = DOM::new_in(allocator.child("DOM")).WithoutEditingMutationQueue();
        let document = Rc::new(DocumentEngine::new(
            Rc::new(RefCell::new(dom)),
            crate::DocumentComponents::default(),
        ));
        let style = style::StyleEngine::new(&document.borrow(), components);
        let layout =
            layout::LayoutEngine::new_in(&crate::CreateLayoutRegistry(), allocator.child("Layout"));
        Self::new(
            document,
            Some(Rc::new(RefCell::new(style))),
            Some(Rc::new(RefCell::new(layout))),
            Box::new(animation::AnimationEngine::WithoutScript()),
        )
    }
}
