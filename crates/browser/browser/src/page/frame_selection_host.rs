//! A live frame lends its clean LayoutView and mutable style queries to
//! the editing module. The editing module chooses the serialization walk.
use super::local_frame::FrameTree;
use super::*;
use interaction::embedder::editing::{MarkupWriter, SerializationError};

/// The Page's markup host, one for every frame of its tree.
pub(super) struct PageMarkupHost {
    tree: Weak<FrameTree>,
    fonts: crate::FontComponents,
}

impl interaction::embedder::editing::EditingMarkupHost for PageMarkupHost {
    fn WithMarkupView(
        &self,
        frame: u64,
        write: &MarkupWriter<'_, SerializationError>,
    ) -> Result<Vec<u16>, SerializationError> {
        let tree = self
            .tree
            .upgrade()
            .ok_or(SerializationError::MissingLayout)?;
        let page = tree
            .main_frame
            .Page()
            .ok_or(SerializationError::MissingLayout)?;
        // Document::UpdateStyleAndLayout of the frame (its ancestors' first).
        page.UpdateStyleAndLayoutForFrameOrFail(frame);
        let doc = tree
            .FrameDocument(frame)
            .ok_or(SerializationError::MissingLayout)?;
        let layout = doc.Layout().borrow();
        let output = layout
            .Query()
            .Output()
            .ok_or(SerializationError::MissingLayout)?;
        let owner = doc.engines.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        write(
            owner.GetDocument(),
            output,
            &crate::markup_sanitization::MarkupStyles {
                style: doc.Style(),
                document: owner.GetDocument(),
            },
        )
    }

    fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn interaction::embedder::editing::MarkupSanitizationHost> {
        Rc::new(crate::markup_sanitization::BrowserMarkupSanitizationHost(self.fonts.clone()))
    }
}

/// The Page's markup host over its frame tree, installed on
/// the Page's Interaction engine once, before its first frame attaches.
pub(super) fn InstallMarkupHost(
    engine: &dyn interaction::embedder::IInteractionEngine,
    tree: &Rc<super::local_frame::FrameTree>,
    fonts: crate::FontComponents,
) {
    engine.Bind(interaction::mutation::PageBinding::MarkupHost(Rc::new(
        PageMarkupHost {
            tree: Rc::downgrade(tree),
            fonts,
        },
    )));
}
