//! The frame's FrameSelection host (`PageFrameSelectionHost`): the platform
//! (keyboard modifiers, clipboard, markup sanitization), Page::GetSettings,
//! the styled-markup serializer over the frame's StyleEngine, and the
//! FrameSelection effects on owners the Page holds (the FrameCaret Paint
//! reads, DocumentLoader's initial scroll state, the Window's selectionchange
//! tasks, the widget cursor, the visual update). Selection algorithms,
//! reads, the selection scroll, the LayoutSelection commit, the focus-state
//! invalidations and the parent frame's owner selection run in Interaction
//! over the frame's FrameHost. The frame's `FrameClient` serves
//! the main frame and every child frame.
use super::frame_client::LocalFrameOwners;
use super::*;

impl LocalFrameOwners {
    /// FrameSelection's effects on the frame's Page-held owners. Returns
    /// whether the frame needs a lifecycle update.
    fn ApplyEffect(&self, effect: interaction::embedder::editing::FrameSelectionEffect) -> bool {
        use interaction::embedder::editing::FrameSelectionEffect as E;
        let doc = self.Doc();
        match effect {
            // ChromeClient::SetCursor: the Page's widget cursor.
            E::SetPointerCursor => {
                self.page.view_client.borrow_mut().DidChangeCursor(Cursor::default());
                false
            }
            // The changed block's text-overflow relayout waits for the
            // frame's next layout, on the frame's own Document.
            E::TextOverflowSelectionFocusChanged(node) => {
                if let Some(node_id) = node {
                    doc.pending_text_overflow_layout_invalidations
                        .borrow_mut()
                        .push(node_id);
                }
                true
            }
            // FrameCaret, whose paint state Paint reads from the frame's
            // editing state.
            E::StopCaretBlinkTimer => doc.editing.caret.borrow_mut().StopCaretBlinkTimer(),
            E::SetCaretEnabled(enabled) => doc.editing.caret.borrow_mut().SetCaretEnabled(enabled),
            E::MarkInitialScrollWasScrolledByUser => {
                // DocumentLoader::GetInitialScrollState: the frame's own
                // DocumentLoader (an iframe's `loader`; the main frame's
                // owners as the Page's LoaderEngine published them).
                if let Some(loader) = &doc.loader {
                    loader.borrow().InitialScrollState().was_scrolled_by_user.set(true);
                } else if let Some(owners) = doc.document_loader_owners.borrow().as_ref() {
                    owners.initial_scroll.was_scrolled_by_user.set(true);
                }
                false
            }
            // The selectionchange task on the frame's Window, once it exists.
            E::ScheduleSelectionchange { target } => {
                if doc.Window().is_some() {
                    self.DocOwner().QueueSelectionchangeEvent(target);
                }
                false
            }
            E::NotifyDisplayLock
            | E::ScheduleVisualUpdate
            | E::ScheduleVisualUpdateForVisualOverflow
            | E::UpdateAppearance
            | E::NotifyCompositorForSelectionChange
            | E::NotifyEventHandlerForSelectionChange
            | E::RespondToChangedSelection
            | E::DidChangeSelectionAfterCommand { .. }
            | E::HandleAXEditableTextContentChanged { .. }
            | E::NotifyAccessibilityForSelectionChange
            | E::NotifyTextControlOfSelectionChange(_)
            | E::SpellCheckerRespondToChangedContents
            | E::SpellCheckerRespondToChangedSelection
            | E::FrameClientDidChangeContents => {
                // These source notifications converge on the frame's existing
                // selection/caret paint lifecycle. Disabled AX/spell/embedder
                // owners have no independent state in this embedding.
                true
            }
            E::CloseTyping | E::ClearTypingStyle | E::ClearDocumentCachedRange => {
                // Interaction synchronously closes the original typing command
                // and clears its Editor style owner before routing these facts.
                // Page owns no second editor cache.
                false
            }
        }
    }
}

impl interaction::embedder::editing::PageFrameSelectionHost for FrameClient {
    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<interaction::embedder::event_handler::NativeKeyboardModifiers, &'static str> {
        let owners = self.BoundOwners().ok_or("keyboard modifiers on detached frame")?;
        let result = owners.page.view_client.borrow().CurrentKeyboardModifiers();
        result
    }
    fn InteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        self.PageInteractionTextSettings()
    }
    /// StyledMarkupSerializer over the frame's Document, its updated
    /// LayoutView and StyleEngine: the serializer's style queries take the
    /// StyleEngine mutably during the Layout walk.
    fn SerializeEditingRange(
        &self,
        selection: layout::values::DOMSelection,
        options: interaction::embedder::editing::CreateMarkupOptions,
        constraining_ancestor: Option<u64>,
    ) -> Result<Vec<u16>, interaction::embedder::editing::SerializationError> {
        use interaction::embedder::editing::SerializationError;
        let state = self.BoundOwners().ok_or(SerializationError::MissingLayout)?;
        state.EnsureLayoutOutput();
        let doc = state.Doc();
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
    fn ReadPrimarySelection(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        use interaction::embedder::editing::ClipboardHostError;
        let state = self.BoundOwners().ok_or(ClipboardHostError::Unavailable)?;
        let result = state.page.client.borrow().ReadPrimarySelection();
        result
    }
    fn ClipboardAccessPolicy(&self) -> interaction::embedder::editing::ClipboardAccessPolicy {
        let Some(state) = self.BoundOwners() else {
            return Default::default();
        };
        let policy = state.page.client.borrow().ClipboardAccessPolicy();
        policy
    }
    fn ReadClipboard(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        use interaction::embedder::editing::ClipboardHostError;
        let state = self.BoundOwners().ok_or(ClipboardHostError::Unavailable)?;
        let result = state.page.client.borrow().ReadClipboard();
        result
    }
    fn WriteClipboard(
        &self,
        snapshot: &interaction::embedder::editing::PrimaryClipboardSnapshot,
    ) -> Result<(), interaction::embedder::editing::ClipboardHostError> {
        use interaction::embedder::editing::ClipboardHostError;
        let state = self.BoundOwners().ok_or(ClipboardHostError::Unavailable)?;
        let result = state.page.client.borrow().WriteClipboard(snapshot);
        result
    }
    fn ApplyEffect(&self, effect: interaction::embedder::editing::FrameSelectionEffect) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        if owners.ApplyEffect(effect) {
            owners.MarkDirty();
        }
    }
    // No EditorClient is attached to this embedding.
    fn EditorFrameClient(&self) -> Option<Rc<dyn interaction::embedder::editing::EditorFrameClient>> {
        None
    }
}
