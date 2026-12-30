//! A LocalFrame's focus edges in the assembly: the frame → Interaction
//! lookup routing uses, the frame's scroll-result routing, the Page's
//! FocusController::FrameDetached on LocalFrame::Detach, the frame's style
//! environment and the Window's focus queries. FocusController, the Page's
//! frames as focus identities (`FocusPage` / `FocusFrame` over the FrameHost
//! tree doors), the Document focus transaction, FrameSelection and the
//! ValidationMessageClient all live in Interaction and serve the main frame
//! and every iframe alike. Chromium: focus_controller.cc:1911-1914,
//! local_frame.cc Detach, document.cc:6257-6351.
use super::local_frame::{LocalFrame, FrameTree};
use super::*;

impl FrameTree {
    /// The Interaction (EventHandler, FrameSelection, Editor) of frame
    /// `token`'s current Document, the main frame's as an iframe's.
    pub(super) fn FocusInteraction(&self, token: u64) -> Option<interaction::Interaction<'static>> {
        self.FrameDocument(token)?.Interaction()
    }
}

impl LocalFrame {
    pub(super) fn IsCurrentRuntime(&self, runtime: &Rc<FrameDocument>) -> bool {
        self.state.Lifecycle().GetState() == dom::frame_lifecycle::FrameLifecycleState::Attached
            && self
                .runtime
                .borrow()
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, runtime))
    }
    pub(super) fn ApplyNativeScrollResult(
        &self,
        runtime: &Rc<FrameDocument>,
        result: layout::values::NativeScrollResult,
    ) {
        // The areas `result.offsets` names already ran UpdateScrollOffset,
        // whose ScrollingCoordinator::UpdateCompositorScrollOffset writes the
        // main cc ScrollTree in the same call (paint_layer_scrollable_area.cc:
        // 478-482).
        runtime.UpdateCompositorScrollOffsets();
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        // `result.offsets` already moved the child's resident
        // PaintLayerScrollableAreas, the offsets' only owners; each moved
        // scroller's event is enqueued on the child's own Document
        // (EnqueueScrollEventIfNeeded -> Document::EnqueueScrollEventForNode),
        // as the main frame's PageState::ApplyNativeScrollResult does.
        for update in &result.offsets {
            runtime.document.EnqueueScrollEventForScroller(update.node_id);
        }
        for request in result.programmatic_requests {
            self.SetProgrammaticScrollOffset(
                runtime,
                request.node_id,
                Offset {
                    x: request.offset.x() as f64,
                    y: request.offset.y() as f64,
                },
                if request.behavior
                    == layout_style::style::scroll_enums::mojom::blink::ScrollBehavior::kSmooth
                {
                    ViewportScrollBehavior::Smooth
                } else {
                    ViewportScrollBehavior::Instant
                },
                request.source_type,
            );
        }
        if result.did_scroll {
            runtime.document.borrow_mut().InvalidatePaint();
            self.ScheduleVisualUpdate();
        }
        if let Some(bubble) = result.bubble {
            self.ScrollRectToVisibleInParentFrame(runtime, bubble);
        }
    }
    /// scroll_into_view_util.cc PerformBubblingScrollIntoViewWithResult past
    /// this frame's LayoutView (cc:449-476): GetScrollParent (cc:218-255)
    /// continues the walk at the owner element's EnclosingBox in the parent
    /// frame's Document, unless AllowedToPropagateToParent (cc:178-212)
    /// refuses: a parent that cannot access this frame's origin stops a
    /// scroll that may not cross origin boundaries. A display:none owner
    /// has no LayoutObject and the scroll stops (cc:243-246). The local root
    /// has no parent: Rechrom has no remote frames, so
    /// ScrollRectToVisibleInRemoteParent (cc:615-620) never applies. The
    /// parent's layout is clean: Document::UpdateStyleAndLayout of this
    /// frame updated its ancestors first (PageState::
    /// UpdateStyleAndLayoutForFrame).
    fn ScrollRectToVisibleInParentFrame(
        &self,
        runtime: &Rc<FrameDocument>,
        bubble: layout::values::NativeScrollBubble,
    ) {
        let Some(owner) = self.state.Owner() else {
            return;
        };
        let Some(parent) = self.Parent() else {
            return;
        };
        let Some(parent_document) = parent.CurrentDocument() else {
            return;
        };
        if !bubble.params.cross_origin_boundaries {
            let can_access = parent_document
                .document
                .borrow()
                .GetDocument()
                .SecurityContext()
                .Origin()
                .CanAccess(
                    runtime
                        .document
                        .borrow()
                        .GetDocument()
                        .SecurityContext()
                        .Origin()
                        .as_ref(),
                );
            if !can_access {
                return;
            }
        }
        let owner_id = owner.Id();
        let result = parent_document
            .layout
            .borrow_mut()
            .ScrollMut()
            .NativeScrollSource(owner_id)
            .map(|mut source| source.ScrollRectToVisibleFromChildFrame(bubble));
        if let Some(result) = result {
            parent.ApplyNativeScrollResult(&parent_document, result);
        }
    }
    /// LocalFrame::Detach's Page half: FocusController::FrameDetached and
    /// ValidationMessageClient::DocumentDetached for this frame, in its
    /// Page's Interaction.
    pub(super) fn DetachFocus(&self) {
        if let Some(page) = self.Page() {
            page.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::DetachFocus(self.state.Identity()));
        }
    }
}

impl FrameDocument {
    /// StyleEngine::MediaQueryAffectingValueChanged with this frame's media
    /// facts (Document::MediaQueryAffectingValueChanged, core/dom/
    /// document.cc:1204-1211): the frame's LayoutTheme and MediaValues under
    /// the Page's color-scheme and forced-colors preferences. The Document's
    /// own CSSFontSelector is kept (its StyleEngine created it).
    fn ApplyFrameMediaFacts(&self, environment: &super::frame_api::FrameStyleEnvironment) {
        let facts = crate::page::lifecycle::FrameMediaFactsFor(
            &self.view,
            &environment.frame_environment,
            environment.preferred_color_scheme,
            environment.forced_colors,
            environment.pointer_device,
        );
        let invalidation = self.style.borrow_mut().Apply(
            &mut self.document.borrow_mut(),
            style::mutation::StyleMutation::FrameMediaChanged(&facts),
        );
        // The frame's next style update recalcs.
        if invalidation.style {
            self.document.borrow().GetDocument().Lifecycle().ScheduleVisualUpdate();
        }
    }
    /// StyleEngine::StyleEngine / the Document attaching to this frame: bind
    /// this frame's LayoutTheme and MediaValues.
    pub(super) fn AttachStyleEnvironment(
        &self,
        environment: &super::frame_api::FrameStyleEnvironment,
    ) {
        self.ApplyFrameMediaFacts(environment);
    }
    /// Document::MediaQueryAffectingValueChanged (core/dom/document.cc:1204-1211) for
    /// this frame's Document.
    pub(super) fn MediaQueryAffectingValueChanged(
        &self,
        environment: &super::frame_api::FrameStyleEnvironment,
    ) {
        self.ApplyFrameMediaFacts(environment);
    }
}

impl FrameTree {
    pub(super) fn DocumentFocusState(
        &self,
        token: u64,
        document_node: dom::Node,
    ) -> Option<webapi::dom_bindings::DocumentFocusState> {
        let page = self.main_frame.Page()?;
        let document = self.Document(token)?;
        if document.borrow().GetDocument().RootHandle() != document_node {
            return None;
        }
        let engine = self.FocusInteraction(token)?;
        Some(webapi::dom_bindings::DocumentFocusState {
            active_element: engine.Query().DocumentActiveElementNode(),
            has_focus: engine
                .Query()
                .DocumentHasFocus(page.IsPageActive(), page.IsPageFocused()),
        })
    }
}
