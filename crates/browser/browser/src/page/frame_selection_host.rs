//! StyledMarkupSerializer over a frame's own owners
//! (`EditingMarkupSerializer`): the serializer resolves its wrapping and
//! inline styles through the frame's StyleEngine mutably during its Layout
//! walk (styled_markup_serializer.cc CreateInlineStyle, EditingStyle::
//! CreateWrappingStyleForSerialization), which neither a borrowed FrameView
//! nor FrameHost::ComputeEditingStyle lends, so the Page runs the walk over
//! the frame's Document, updated LayoutView and StyleEngine, and stages
//! markup sanitization's Document (serialization.cc:783-824). Everything
//! else FrameSelection reaches (the platform, settings, FrameCaret, the
//! frame's visual update and outputs) goes through the frame's doors in
//! Interaction, for the main frame and every iframe.
use super::local_frame::FrameTree;
use super::*;

/// The Page's StyledMarkupSerializer, one for every frame of its tree.
pub(super) struct PageMarkupSerializer {
    tree: Weak<FrameTree>,
}

impl interaction::embedder::editing::EditingMarkupSerializer for PageMarkupSerializer {
    fn SerializeEditingRange(
        &self,
        frame: u64,
        selection: layout::values::DOMSelection,
        options: interaction::embedder::editing::CreateMarkupOptions,
        constraining_ancestor: Option<u64>,
    ) -> Result<Vec<u16>, interaction::embedder::editing::SerializationError> {
        use interaction::embedder::editing::SerializationError;
        let tree = self.tree.upgrade().ok_or(SerializationError::MissingLayout)?;
        let page = tree.main_frame.Page().ok_or(SerializationError::MissingLayout)?;
        // Document::UpdateStyleAndLayout of the frame (its ancestors' first).
        page.UpdateStyleAndLayoutForFrameOrFail(frame);
        let doc = tree.FrameDocument(frame).ok_or(SerializationError::MissingLayout)?;
        let layout = doc.layout.borrow();
        let output = layout.Query().Output().ok_or(SerializationError::MissingLayout)?;
        let owner = doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        struct Styles<'a> {
            engine: &'a RefCell<style::StyleEngine>,
            document: &'a dom::Document,
        }
        impl interaction::embedder::editing::MarkupStyleQueries for Styles<'_> {
            fn Query(
                &self,
                operation: cssom::editing_style::SerializationStyleOperation,
            ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
                style::editing_style::QuerySerializationEditingStyle(
                    &mut self.engine.borrow_mut(),
                    self.document,
                    operation,
                    None,
                )
            }
        }
        interaction::embedder::editing::SerializeMarkupRangeWithAncestor(
            owner.GetDocument(),
            output,
            &Styles {
                engine: &doc.style,
                document: owner.GetDocument(),
            },
            selection,
            options,
            constraining_ancestor,
        )
    }

    fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn interaction::embedder::editing::MarkupSanitizationHost> {
        Rc::new(crate::markup_sanitization::BrowserMarkupSanitizationHost)
    }
}

/// The Page's StyledMarkupSerializer over its frame tree, installed on
/// the Page's Interaction engine once, before its first frame attaches.
pub(super) fn InstallMarkupSerializer(
    engine: &interaction::InteractionEngine,
    tree: &Rc<super::local_frame::FrameTree>,
) {
    engine
        .Editing()
        .SetMarkupSerializer(Rc::new(PageMarkupSerializer {
            tree: Rc::downgrade(tree),
        }));
}
