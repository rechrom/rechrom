//! Shared FrameSelection host leaves over the original Document/Layout owners.
//! Source: frame_selection.cc and selection_editor.cc. Selection algorithms stay
//! in Interaction; this assembly only routes native engine and platform effects.
//! The frame's `FrameClient` serves the main frame and every child frame:
//! each reads its own frame's `FrameDocument` (`FrameClient::BoundOwners`).
use super::frame_client::LocalFrameOwners;
use super::*;

impl FrameClient {
    fn SerializeEditingRange(
        &self,
        selection: layout::values::DOMSelection,
        options: interaction::embedder::editing::CreateMarkupOptions,
        constraining_ancestor: Option<u64>,
    ) -> Result<Vec<u16>, interaction::embedder::editing::SerializationError>{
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
            ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError>
            {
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
}
impl LocalFrameOwners {
    fn CurrentSelection(&self) -> Option<layout::values::DOMSelection> {
        let doc = self.Doc();
        let owner = doc.document.borrow();
        interaction::embedder::editing::CurrentDOMSelectionForFocus(
            owner.GetDocument(),
            &doc.editing.selections,
        )
    }
    /// FrameSelection::ScheduleSelectionchangeEvent / the text control's
    /// ScheduleSelectionchangeEvent (frame_selection.cc, text_control_element.cc):
    /// queue a selectionchange task at the Document or at the text control
    /// enclosing the selection, on the frame's Window.
    fn QueueSelectionchange(&self, text_control: bool) {
        // Each frame queues only once its Document's Window exists.
        let has_window = self.Doc().Window().is_some();
        if !has_window {
            return;
        }
        let doc = self.Doc();
        let target = if text_control {
            let selection = self.CurrentSelection();
            let mut owner = doc.document.borrow_mut();
            interaction::embedder::editing::EnclosingTextControlForSelectionForFocus(
                owner.GetDocumentMut(),
                selection,
            )
        } else {
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            Some(document.Node(document.Root()).Id())
        };
        if let Some(target) = target {
            self.DocOwner().QueueSelectionchangeEvent(target);
        }
    }
    /// FrameSelection's effects on the frame's own owners. Returns whether
    /// the frame needs a lifecycle update.
    fn ApplyEffect(&self, effect: interaction::embedder::editing::FrameSelectionEffect) -> bool {
        use interaction::embedder::editing::FrameSelectionEffect as E;
        let doc = self.Doc();
        if ApplySelectionLayoutEffect(&doc.layout, doc.document.borrow().GetDocument(), &effect) {
            return true;
        }
        match effect {
            // ChromeClient::SetCursor: the Page's widget cursor.
            E::SetPointerCursor => {
                self.page.view_client.borrow_mut().DidChangeCursor(Cursor::default());
                false
            }
            E::InvalidateInputCapsLockIndicatorPaint(_)
            | E::MarkSelectionEndpointPaintingLayerNeedsRepaint(_)
            | E::InvalidateCompositionMarkerPaint(_) => unreachable!("routed to Layout above"),
            E::NotifyDisplayLock { old, new } => {
                let mut owner = doc.document.borrow_mut();
                interaction::embedder::editing::NotifyDisplayLockForSelectionChangeForFocus(
                    owner.GetDocumentMut(),
                    old,
                    new,
                );
                true
            }
            E::SetContainsSelectionFocusFlag {
                owner,
                contains_focus,
            } => {
                let node = doc
                    .layout
                    .borrow_mut()
                    .SelectionMut()
                    .SetContainsSelectionFocusByIdentity(owner.0, contains_focus);
                if let Some(node_id) = node {
                    // The text-overflow relayout waits for the frame's next
                    // layout, on the frame's own Document.
                    doc.pending_text_overflow_layout_invalidations
                        .borrow_mut()
                        .push(node_id);
                }
                true
            }
            E::StopCaretBlinkTimer => doc.editing.caret.borrow_mut().StopCaretBlinkTimer(),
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
            E::ScheduleTextControlSelectionchange => {
                self.QueueSelectionchange(true);
                false
            }
            E::ScheduleDocumentSelectionchange | E::EnqueueLegacyDocumentSelectionchange => {
                self.QueueSelectionchange(false);
                false
            }
            E::SelectFrameElementInParentIfFullySelected => {
                // FrameSelection::SelectFrameElementInParentIfFullySelected
                // (frame_selection.cc) returns at once without a parent
                // frame (NativeFrameOwnerSelection::Parent).
                self.frame.SelectOwnerInParentIfFullySelected(&self.document);
                false
            }
            E::ScheduleVisualUpdateForVisualOverflow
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
                // Page owns no second editor cache. The retained Interaction
                // focus transaction handles focus itself.
                false
            }
        }
    }
}
impl
    interaction::embedder::editing::SelectionFocusEffects<
        interaction::embedder::editing::FrameSelectionValue,
    > for FrameClient
{
    fn PageIsActive(&self) -> bool {
        self.BoundOwners().is_some_and(|owners| {
            owners
                .page
                .FrameTree()
                .FocusControllerOwner()
                .is_some_and(|controller| controller.IsActive())
        })
    }
    fn PublishFocusState(&self, focused_and_active: bool, page_active: bool) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        // FrameSelection::FocusedOrActiveStateChanged (frame_selection.cc:1206-1231):
        // the focused element's :focus / :focus-visible match changes with
        // the frame/page activation; Style records the selector invalidation.
        let invalidation = owners.Doc().style.borrow_mut().Apply(
            &mut owners.Doc().document.borrow_mut(),
            style::mutation::StyleMutation::PageFocusChanged {
                focused_and_active,
                page_active,
            },
        );
        if invalidation.needs_lifecycle() {
            owners.MarkDirty();
        }
    }
    fn FocusedElementFocusStateChanged(&self) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        let mut owner = owners.Doc().document.borrow_mut();
        let document = owner.GetDocumentMut();
        // UserActionElementSet is the original focused-element owner; this
        // bounded set does not reconstruct a document or layout tree.
        let focused: Vec<_> = document.FocusedUserActionElements().collect();
        for node in focused {
            let has_layout = owners
                .Doc().layout
                .borrow()
                .EventRegistry()
                .EventRegistryLayout(Some(document.Node(node).Id()))
                .is_some();
            document.InvalidateFocusStateStyle(node, has_layout);
        }
        owners.MarkDirty();
    }
    fn HasLayoutView(&self) -> bool {
        self.BoundOwners()
            .is_some_and(|owners| owners.Doc().layout.borrow().Query().Output().is_some())
    }
    fn InvalidateStyleAndPaintForSelection(&self) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        let effects = owners
            .Doc().layout
            .borrow_mut()
            .SelectionMut()
            .InvalidateStyleAndPaintForSelection();
        let mut owner = owners.Doc().document.borrow_mut();
        let document = owner.GetDocumentMut();
        for node in effects.selection_pseudo_elements {
            if let Some(node) = document.FindNodeById(node) {
                document.InvalidateSelectionPseudo(node);
            }
        }
        owners.MarkDirty();
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        match self.BoundOwners() {
            Some(owners) => owners.Doc().document.borrow().GetDocument().Lifecycle().clone(),
            // A detached frame has no frame view: its lifecycle runs nothing.
            None => Rc::new(dom::document_lifecycle::DocumentLifecycle::Inactive()),
        }
    }
    fn DocumentIsEditable(&self) -> bool {
        self.BoundOwners().is_some_and(|owners| {
            let owner = owners.Doc().document.borrow();
            let document = owner.GetDocument();
            document.IsEditableForEditing(document.Root())
        })
    }
    fn SelectionAtBodyStart(
        &self,
    ) -> Option<interaction::embedder::editing::FrameSelectionValue> {
        let owners = self.BoundOwners()?;
        let owner = owners.Doc().document.borrow();
        let document = owner.GetDocument();
        let body = document.BodyElement()?;
        if !document.Node(body).IsHTMLElement("body") {
            return None;
        }
        interaction::embedder::editing::SelectionAtFirstPositionInOrBeforeNodeForFocus(
            document,
            document.Node(body).Id(),
        )
        .map(|selection| {
            interaction::embedder::editing::FrameSelectionValue(Some(selection))
        })
    }
    fn SetCaretEnabled(&self, enabled: bool) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        if owners.Doc().editing.caret.borrow_mut().SetCaretEnabled(enabled) {
            owners.MarkDirty();
        }
    }
    fn CapsLockStateMayHaveChanged(&self, frame_focused_and_active: bool) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        let focused = owners
            .Doc()
            .interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        interaction::embedder::event_handler::UpdatePasswordCapsLockIndicator(
            &owners.Doc().document.Handle(),
            focused,
            frame_focused_and_active,
            self,
        )
        .unwrap_or_else(|port| panic!("required keyboard port: {port}"));
    }
}
impl interaction::embedder::editing::PageFrameSelectionHost
    for FrameClient
{
    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<
        interaction::embedder::event_handler::NativeKeyboardModifiers,
        &'static str,
    > {
        let owners = self.BoundOwners()
            .ok_or("keyboard modifiers on detached frame")?;
        let result = owners.page.view_client.borrow().CurrentKeyboardModifiers();
        result
    }
    fn FocusEffects(
        &self,
    ) -> Rc<
        dyn interaction::embedder::editing::SelectionFocusEffects<
            interaction::embedder::editing::FrameSelectionValue,
        >,
    > {
        self.SelectionHostClient()
    }
    fn InteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        let owners = self.BoundOwners()?;
        let settings = owners.page.interaction_text_settings.borrow().clone();
        settings
    }
    fn SuppressScrollAnchoringForNode(
        &self,
        node: Option<u64>,
    ) -> layout::queries::SuppressScrollAnchorScope {
        let owners = self.BoundOwners().expect("live editing frame");
        let scope = owners
            .Doc().layout
            .borrow()
            .Scroll()
            .SuppressScrollAnchoringForNode(node);
        scope
    }

    fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn interaction::embedder::editing::MarkupSanitizationHost> {
        Rc::new(crate::markup_sanitization::BrowserMarkupSanitizationHost)
    }
    fn SelectedHtmlForClipboard(&self,selection:layout::values::DOMSelection)->Result<Vec<u16>,interaction::embedder::editing::SerializationError>{
        use interaction::embedder::editing::{ResolveUrls, CreateMarkupOptions};
        self.SerializeEditingRange(
            selection,
            CreateMarkupOptions {
                annotate_for_interchange: true,
                resolve_urls: ResolveUrls::NonLocal,
                ignore_css_text_transforms: true,
                skip_unselectable_content: true,
                ..Default::default()
            },
            None,
        )
    }
    fn SerializeParagraphForMove(&self, selection: layout::values::DOMSelection, constraining_ancestor: Option<u64>) -> Result<Vec<u16>, interaction::embedder::editing::SerializationError>{
        self.SerializeEditingRange(selection, interaction::embedder::editing::CreateMarkupOptions { convert_blocks_to_inlines: true, ..Default::default() }, constraining_ancestor)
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

    fn ClipboardAccessPolicy(
        &self,
    ) -> interaction::embedder::editing::ClipboardAccessPolicy
    {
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
    ) -> Result<
        (),
        interaction::embedder::editing::ClipboardHostError,
    > {
        use interaction::embedder::editing::ClipboardHostError;
        let state = self.BoundOwners().ok_or(ClipboardHostError::Unavailable)?;
        let result = state.page.client.borrow().WriteClipboard(snapshot);
        result
    }
    fn ApplyEffect(
        &self,
        effect: interaction::embedder::editing::FrameSelectionEffect,
    ) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        if owners.ApplyEffect(effect) {
            owners.MarkDirty();
        }
    }

    fn CurrentEventType(&self) -> Option<String> {
        None
    }

    fn EditorFrameClient(
        &self,
    ) -> Option<Rc<dyn interaction::embedder::editing::EditorFrameClient>> {
        None
    }

    fn IsFocusedOrMainFrame(&self) -> bool {
        let Some(owner) = self.BoundOwners() else {
            return false;
        };
        let domain = owner.page.FrameTree();
        let Some(controller) = domain.FocusControllerOwner() else {
            return false;
        };
        let Some(own) = domain.FocusFrame(owner.Token()) else {
            return false;
        };
        controller
            .FocusedOrMainFrame()
            .is_some_and(|focused| Rc::ptr_eq(&focused, &own))
    }
    fn AbsoluteSelectionBounds(&self) -> gfx::Rect {
        let Some(state) = self.BoundOwners() else {
            return Default::default();
        };
        state.EnsureLayoutOutput();
        let selection = state.CurrentSelection();
        let owner = state.Doc().document.borrow();
        let mut layout = state.Doc().layout.borrow_mut();
        interaction::embedder::editing::CommitLayoutSelectionForFocus(
            owner.GetDocument(),
            &mut layout,
            selection,
            false,
        );
        let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        layout.Query().AbsoluteLayoutSelectionBounds()
    }

    fn ScrollSelectionRectToVisible(
        &self,
        node_id: u64,
        rect: gfx::Rect,
        alignment: interaction::embedder::editing::SelectionAlignment,
    ) {
        use interaction::embedder::editing::SelectionAlignment as A;
        use layout::values::{ScrollAlignment, ScrollAlignmentBehavior, ScrollIntoViewParams};
        let Some(state) = self.BoundOwners() else {
            return;
        };
        let native_alignment = match alignment {
            A::CenterAlways => ScrollAlignment::CenterAlways(),
            A::CenterIfNeeded => ScrollAlignment::CenterIfNeeded(),
            A::TopAlways => ScrollAlignment {
                rect_visible: ScrollAlignmentBehavior::Top,
                rect_hidden: ScrollAlignmentBehavior::Top,
                rect_partial: ScrollAlignmentBehavior::Top,
            },
            A::EdgeIfNeeded => ScrollAlignment::ToEdgeIfNeeded(),
        };
        let result = {
            let mut layout = state.Doc().layout.borrow_mut();
            layout.ScrollMut().NativeScrollSource(node_id).map(|mut source| {
                source.ScrollRectToVisible(
                    layout::result::LayoutRect {
                        x: rect.x() as f64,
                        y: rect.y() as f64,
                        width: rect.width() as f64,
                        height: rect.height() as f64,
                    },
                    ScrollIntoViewParams {
                        align_x: native_alignment,
                        align_y: native_alignment,
                        ..Default::default()
                    },
                )
            })
        };
        if let Some(result) = result {
            state.ApplyNativeScrollResult(result);
        }
    }
}

/// The FrameSelection effects that are Layout invalidations (the caps-lock
/// indicator, the selection endpoints' painting layers and document-marker
/// paint), routed through the frame's Layout door. Root and child frames
/// share it; false for every other effect.
fn ApplySelectionLayoutEffect(
    layout: &RefCell<layout::LayoutEngine>,
    document: &dom::Document,
    effect: &interaction::embedder::editing::FrameSelectionEffect,
) -> bool {
    use interaction::embedder::editing::FrameSelectionEffect as E;
    use layout::mutation::LayoutMutation;
    use layout::queries::{form_control::FormControlMutation, selection::SelectionMutation};
    let mutation = match *effect {
        E::InvalidateInputCapsLockIndicatorPaint(node) => LayoutMutation::FormControl(
            FormControlMutation::InvalidateInputCapsLockIndicatorPaint { node_id: node },
        ),
        E::MarkSelectionEndpointPaintingLayerNeedsRepaint(node) => LayoutMutation::Selection(
            SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint { node_id: node },
        ),
        E::InvalidateCompositionMarkerPaint(node) => {
            LayoutMutation::Selection(SelectionMutation::InvalidateDocumentMarkerPaint { id: node })
        }
        _ => return false,
    };
    layout.borrow_mut().Apply(document, mutation);
    true
}
