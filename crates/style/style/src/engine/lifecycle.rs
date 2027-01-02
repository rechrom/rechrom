//! A live document supplies a weak binding and its own environment at construction.
use super::*;
use crate::mutation::StyleChangeSet;

/// Document::Shutdown releases resolver resources even when a frame client
/// still holds the retired engine. No later document can rebind it.
pub trait IStyleDocumentObserver {
    fn DidDetach(&mut self);
}

/// Query lends a shared view, including during reentrant frame reads.
/// AsMut lends the same query surface exclusively to resolve uncached styles.
pub trait IStyleEngine: IStyleDocumentObserver + AsMut<dyn StyleQueries> + 'static {
    fn RecalcStyle(&mut self) -> Result<StyleChangeSet, DocumentStyleError>;
    fn Query(&self) -> StyleQuery<'_>;
}

impl AsMut<dyn StyleQueries> for DocumentStyleEngine {
    fn as_mut(&mut self) -> &mut (dyn StyleQueries + 'static) {
        self
    }
}

impl IStyleDocumentObserver for DocumentStyleEngine {
    fn DidDetach(&mut self) {
        trace_event::with_provider(self.tracing.clone(), || DocumentStyleEngine::DidDetach(self));
    }
}

impl DocumentStyleEngine {
    pub(super) fn AttachedDocument(
        &self,
    ) -> Result<Rc<RefCell<StyleDocument>>, DocumentStyleError> {
        self.source
            .as_ref()
            .and_then(std::rc::Weak::upgrade)
            .ok_or(DocumentStyleError::DetachedDocument)
    }

    pub(super) fn BorrowForUpdate<'a>(
        &self,
        source: &'a RefCell<StyleDocument>,
    ) -> Result<std::cell::RefMut<'a, StyleDocument>, DocumentStyleError> {
        let document = source.borrow_mut();
        if document.Query(document.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        Ok(document)
    }
}

impl IStyleEngine for DocumentStyleEngine {
    fn RecalcStyle(&mut self) -> Result<StyleChangeSet, DocumentStyleError> {
        let owner = self.AttachedDocument()?;
        {
            let document = owner.borrow();
            if document.Query(document.Root()).DocumentInfo().handle != self.document {
                return Err(DocumentStyleError::WrongDocument);
            }
            if !self.NeedsStyleUpdate(&*document) {
                return Ok(StyleChangeSet::default());
            }
        }
        let result = {
            let mut document = self.BorrowForUpdate(owner.as_ref())?;
            trace_event::with_provider(self.tracing.clone(), || self.RecalcStyleForDocument(&mut *document))
        };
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

    fn Query(&self) -> StyleQuery<'_> {
        self
    }
}
