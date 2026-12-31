//! Document, style, layout and animation instances installed together in a frame.
//! The same assembly owns the initial instances, replacement and detach.
//! The frame supplies the arena and schedules rendering on the live instances.
#![allow(non_snake_case)]

mod layout;
mod registry;
mod style;

pub use self::layout::PageLayout;
pub use self::style::PageStyle;
pub use registry::CreateLayoutRegistry;

use ::layout::LayoutEngine;
use ::style::{embedder::StyleComponents, StyleEngine};
use document::{DocumentComponents, DocumentEngine};
use dom::DOM;
use memory_allocator::MemoryAllocator;
use std::{cell::RefCell, io, rc::Rc};

/// Move the supplied engines into the first Document. Replacement Documents
/// inherit the implementation choices without sharing live document state.
pub struct DocumentEngines {
    pub document: Rc<dyn document::engine::IDocumentEngine>,
    pub style: Option<Rc<dyn PageStyle>>,
    pub layout: Option<Rc<dyn PageLayout>>,
    pub animation: RefCell<Box<dyn animation::IAnimationEngine>>,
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
            animation: RefCell::new(animation),
        }
    }

    pub fn default_in(allocator: &MemoryAllocator, components: StyleComponents) -> Self {
        let dom = DOM::new_in(allocator.child("DOM")).WithoutEditingMutationQueue();
        let document = Rc::new(DocumentEngine::new(
            Rc::new(RefCell::new(dom)),
            DocumentComponents::default(),
        ));
        let style = StyleEngine::new(&document.borrow(), components);
        let layout = LayoutEngine::new_in(&CreateLayoutRegistry(), allocator.child("Layout"));
        Self::new(
            document,
            Some(Rc::new(RefCell::new(style))),
            Some(Rc::new(RefCell::new(layout))),
            Box::new(animation::AnimationEngine::WithoutScript()),
        )
    }

    /// Check the document-local dependencies before attaching any host services.
    pub fn validate(&self) -> io::Result<()> {
        if let Some(style) = &self.style {
            if !style
                .style()
                .borrow()
                .Query()
                .BelongsTo(self.document.borrow().GetDocument())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "StyleEngine must belong to its Document",
                ));
            }
        } else if self.layout.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "layout requires style",
            ));
        }
        Ok(())
    }

    /// LocalFrame::Init (local_frame.cc:425) and DocumentLoader::CommitNavigation
    /// (document_loader.cc:3180). Use the incoming arena while this document is
    /// still current. A failed replacement must leave the current engines intact.
    pub fn for_document(
        &self,
        arena: Rc<RefCell<DOM>>,
        allocator: MemoryAllocator,
    ) -> io::Result<Self> {
        let document = self.document.for_document(arena.clone());
        if !Rc::ptr_eq(&arena, document.arena()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "document must adopt the loader arena",
            ));
        }
        let style = self.style.as_ref().map(|s| s.for_document(&arena.borrow()));
        let layout = if let Some(previous) = &self.layout {
            let layout = previous.for_document(allocator);
            if std::ptr::addr_eq(previous.layout(), layout.layout()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a replacement Document requires its own LayoutEngine",
                ));
            }
            Some(layout)
        } else {
            None
        };
        let animation = self.animation.borrow().for_document();
        let next = Self::new(document, style, layout, animation);
        next.validate()?;
        Ok(next)
    }

    /// Document::Shutdown (core/dom/document.cc:3428-3432) detaches layout
    /// before style. The outer frame has already disconnected resource clients.
    pub fn detach(&self) {
        if self
            .style
            .as_ref()
            .is_some_and(|s| s.style().borrow().Query().IsDetached())
        {
            return;
        }
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            if let Some(layout) = &self.layout {
                layout.Detach(&self.document.borrow());
            }
            if let Some(style) = &self.style {
                style.Detach(&self.document);
            }
        }
        // Post the owner's low-priority collection after leaving the detach scope.
        foundation::RequestLayoutHeapCollection();
    }
}
