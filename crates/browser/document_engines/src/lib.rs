//! Assemble live engines for the first document. Only the algorithm
//! selection is shared with new documents, never the layout tree.
#![allow(non_snake_case)]

mod registry;
pub use registry::CreateLayoutRegistry;

use ::layout::{lifecycle::ILayoutEngine, LayoutEngine, LayoutRegistry};
use ::style::{embedder::StyleComponents, queries::IStyleEngine, StyleEngine};
use document::engine::IDocumentEngine;
use style::embedder::StyleEnvironment;
use document::{DocumentComponents, DocumentEngine};
use dom::DOM;
use memory_allocator::MemoryAllocator;
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Keep the selected algorithms across commits without borrowing a retired
/// engine. The initial instance and every replacement own distinct state.
pub type StyleInstances = (
    Rc<RefCell<dyn IStyleEngine>>,
    Rc<dyn Fn(&Rc<RefCell<DOM>>, Rc<StyleEnvironment>) -> Rc<RefCell<dyn IStyleEngine>>>,
    Rc<StyleEnvironment>,
);

pub fn style_instances(owner: &Rc<RefCell<DOM>>, components: StyleComponents) -> StyleInstances {
    let create = move |owner: &Rc<RefCell<DOM>>, inputs: Rc<StyleEnvironment>| -> Rc<RefCell<dyn IStyleEngine>> {
        let source = Rc::downgrade(owner);
        Rc::new(RefCell::new(StyleEngine::new(source, inputs, components.clone())))
    };
    let inputs = Rc::new(StyleEnvironment::default());
    (create(owner, inputs.clone()), Rc::new(create), inputs)
}

/// Initial live instance and the assembly code for later documents.
/// Only the first element is installed in a frame's layout slot.
pub type LayoutInstances = (
    Rc<RefCell<dyn ILayoutEngine>>,
    Rc<dyn Fn(MemoryAllocator) -> Rc<RefCell<dyn ILayoutEngine>>>,
);

pub fn layout_instances(registry: LayoutRegistry, allocator: MemoryAllocator) -> LayoutInstances {
    let registry = Arc::new(registry);
    let create = move |allocator| -> Rc<RefCell<dyn ILayoutEngine>> {
        Rc::new(RefCell::new(LayoutEngine::new_in(registry.clone(), allocator)))
    };
    (create(allocator), Rc::new(create))
}

/// Construct a matched DOM, style, layout and animation set. The host
/// supplies its constructor so this package never owns frame services.
pub fn assemble<T>(
    allocator: &MemoryAllocator,
    components: StyleComponents,
    install: impl FnOnce(
        Rc<dyn document::engine::IDocumentEngine>,
        Option<StyleInstances>,
        Option<LayoutInstances>,
        Box<dyn animation::IAnimationEngine>,
    ) -> T,
) -> T {
    let dom = DOM::new_in(allocator.child("DOM")).WithoutEditingMutationQueue();
    let document = Rc::new(DocumentEngine::new(
        Rc::new(RefCell::new(dom)),
        DocumentComponents::default(),
    ));
    let style = style_instances(document.arena(), components);
    let layout = layout_instances(CreateLayoutRegistry(), allocator.child("Layout"));
    install(
        document,
        Some(style),
        Some(layout),
        Box::new(animation::AnimationEngine::WithoutScript()),
    )
}
