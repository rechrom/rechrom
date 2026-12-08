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
    }
    /// LocalFrame::Detach's Page half: FocusController::FrameDetached and
    /// ValidationMessageClient::DocumentDetached for this frame, in its
    /// Page's Interaction.
    pub(super) fn DetachFocus(&self) {
        if let Some(page) = self.Page() {
            page.interaction_engine
                .Focus()
                .DetachFrame(self.state.Identity());
        }
    }
}

impl FrameDocument {
    /// This frame's MediaValues under the Page's color-scheme and
    /// forced-colors preferences.
    fn FrameMediaValues(
        &self,
        preferred_color_scheme: PreferredColorScheme,
        forced_colors: ForcedColors,
    ) -> style::media_queries::media_values_cached::MediaValuesCachedData {
        crate::page::lifecycle::style_step::MediaValuesForLayout(
            &self.constraints.borrow(),
            preferred_color_scheme,
            forced_colors,
        )
    }
    /// StyleEngine::StyleEngine / the Document attaching to this frame: bind
    /// the Page's CSSFontSelector and this frame's LayoutTheme and MediaValues
    /// (crate::page::lifecycle::style_step::AttachStyleEnvironment).
    pub(super) fn AttachStyleEnvironment(
        &self,
        environment: &super::frame_api::FrameStyleEnvironment,
    ) {
        let media = self.FrameMediaValues(
            environment.preferred_color_scheme,
            environment.forced_colors,
        );
        let invalidation = crate::page::lifecycle::style_step::AttachStyleEnvironment(
            &mut self.style.borrow_mut(),
            &mut self.document.borrow_mut(),
            &self.constraints.borrow(),
            media,
            environment.main_document.StyleFontMetrics(),
        );
        // The frame's next style update recalcs (PageState::UpdateFrameStyle).
        if invalidation.style {
            self.styles_resolved.set(false);
        }
    }
    /// Document::MediaQueryAffectingValueChanged (core/dom/document.cc:1204-1211) for
    /// this frame's Document.
    pub(super) fn MediaQueryAffectingValueChanged(
        &self,
        environment: &super::frame_api::FrameStyleEnvironment,
    ) {
        let media = self.FrameMediaValues(
            environment.preferred_color_scheme,
            environment.forced_colors,
        );
        let invalidation = crate::page::lifecycle::style_step::MediaQueryAffectingValueChanged(
            &mut self.style.borrow_mut(),
            &mut self.document.borrow_mut(),
            media,
        );
        // The frame's next style update recalcs (PageState::UpdateFrameStyle).
        if invalidation.style {
            self.styles_resolved.set(false);
        }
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
                .DocumentHasFocus(page.page_focused.get(), page.page_focused.get()),
        })
    }
}
