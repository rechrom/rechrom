//! The frame-facing Style lifecycle. Document and environment updates are
//! synchronous. No layout engine or browser service is retained here.
use super::*;
use crate::mutation::{StyleChangeSet, StyleFrameUpdate, StyleTreeUpdate};

pub trait IStyleEngine: 'static {
    fn UpdateTree(&mut self, update: StyleTreeUpdate<'_>) -> LifecycleInvalidation;
    fn UpdateFrame<'a>(&'a mut self, update: StyleFrameUpdate<'a, '_>) -> LifecycleInvalidation;
    fn RecalcStyle(&mut self) -> Result<StyleChangeSet, DocumentStyleError>;
    fn Query(&self) -> crate::queries::StyleQuery<'_>;
}

impl DocumentStyleEngine {
    fn AttachedDocument(&self) -> Result<Rc<RefCell<DOM>>, DocumentStyleError> {
        self.arena.upgrade().ok_or(DocumentStyleError::DetachedDocument)
    }

    fn ApplyAttached(&mut self, mutation: StyleMutation<'_>) -> LifecycleInvalidation {
        let Ok(owner) = self.AttachedDocument() else {
            return LifecycleInvalidation::NONE;
        };
        let invalidation = self.Apply(&mut owner.borrow_mut(), mutation);
        self.pending_style_update |= invalidation.style;
        invalidation
    }
}

impl IStyleEngine for DocumentStyleEngine {
    fn UpdateTree(&mut self, update: StyleTreeUpdate<'_>) -> LifecycleInvalidation {
        use StyleTreeUpdate::*;
        match update {
            Attach(owner) => {
                assert!(!self.detached && self.document == owner.borrow().GetDocument().RootHandle());
                self.arena = Rc::downgrade(owner);
            }
            Detach => self.DidDetach(),
            // LocalFrame publishes the current state even on a clean frame.
            // Avoid upgrading and mutably borrowing the DOM for a no-op.
            InteractionStateChanged(state) if self.selectors.borrow().interaction == state => {}
            InteractionStateChanged(state) => {
                return self.ApplyAttached(StyleMutation::InteractionStateChanged(state));
            }
            ContainerSizesChangedForNodes(sizes) => {
                return self.ApplyAttached(StyleMutation::ContainerSizesChangedForNodes(sizes));
            }
            EnsureElement { element, result } => {
                *result = self.AttachedDocument().and_then(|doc| {
                    self.UpdateForElement(&mut doc.borrow_mut(), element)
                });
            }
            FirstLine { document, request, result } => {
                *result = self.ResolveFirstLineStyle(document, request);
            }
            Scrollbar { node, part, result } => {
                *result = self.AttachedDocument().and_then(|doc| {
                    let mut dom = doc.borrow_mut();
                    match part {
                        Some((part, state)) => self.StyleForScrollbarPart(&mut dom, node, part, state),
                        None => self.StyleForScrollCorner(&mut dom, node),
                    }
                });
            }
            Serialization { document, operation, result } => {
                *result = Some(crate::editing_style::QuerySerializationEditingStyle(self, document, operation, None));
            }
            Replacement { document, operation, result } => {
                *result = Some(crate::editing_style::QueryReplacementEditingStyle(self, document, operation, None));
            }
            #[cfg(feature = "inspector")]
            InspectorDeclarations { sheet_id, range, text, result } => {
                return self.ApplyAttached(StyleMutation::InspectorDeclarations { sheet_id, range, text, result });
            }
            #[cfg(feature = "inspector")]
            InspectorRules { document, index, result } => {
                *result = self.InspectorRulesForElement(document, index);
            }
        }
        LifecycleInvalidation::NONE
    }

    fn UpdateFrame<'a>(&'a mut self, update: StyleFrameUpdate<'a, '_>) -> LifecycleInvalidation {
        use StyleFrameUpdate::*;
        let mutation = match update {
            AttachFontEngine(fonts) => StyleMutation::AttachFontEngine(fonts),
            FrameMediaChanged(facts) => StyleMutation::FrameMediaChanged(facts),
            PageFocusChanged { focused_and_active, page_active } => {
                StyleMutation::PageFocusChanged { focused_and_active, page_active }
            }
            FontsNeedUpdate => StyleMutation::FontsNeedUpdate,
            PrintPageStyles { document, result } => {
                *result = self.BindPrintPageStyles(document);
                return LifecycleInvalidation::NONE;
            }
        };
        self.ApplyAttached(mutation)
    }

    fn RecalcStyle(&mut self) -> Result<StyleChangeSet, DocumentStyleError> {
        let owner = self.AttachedDocument()?;
        if !self.NeedsStyleUpdate(owner.borrow().GetDocument()) {
            return Ok(StyleChangeSet::default());
        }
        let result = self.Update(&mut owner.borrow_mut());
        let font_metrics_pending = self.TakeFontMetricsPending();
        match result {
            Ok(impact) => Ok(StyleChangeSet {
                impact,
                font_pending: false,
                font_metrics_pending,
                animation: self.TakePendingAnimationUpdate(),
            }),
            Err(DocumentStyleError::FontPending) => Ok(StyleChangeSet {
                font_pending: true,
                font_metrics_pending,
                ..Default::default()
            }),
            Err(error) => Err(error),
        }
    }

    fn Query(&self) -> crate::queries::StyleQuery<'_> {
        DocumentStyleEngine::Query(self)
    }
}
