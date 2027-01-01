//! ScrollableArea::SetScrollOffset(kProgrammaticScroll) requests the Page's
//! Document-side callers make (scroll restoration, element.scrollTop,
//! window.scroll, Layout's smooth ScrollRectToVisible requests). The frame
//! view's ProgrammaticScrollAnimators are Interaction's (its ScrollingUnit,
//! scrollable_area.cc:283-330 ProgrammaticScrollHelper); a request goes to
//! the frame's animators and their offsets come back through
//! `FrameMutation::ScrollOffset`.
use super::*;
impl local_frame::LocalFrame {
    /// A frame's programmatic scroll, dropped once `runtime` is no longer
    /// the frame's current Document.
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
        runtime: &DocumentEngines,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        self.SetProgrammaticScrollOffsetInDocument(runtime, node, offset, behavior, source_type);
    }
    /// ScrollableArea::SetScrollOffset(kProgrammaticScroll) on `_runtime`, a
    /// Document the caller knows is this frame's current one (the main
    /// frame's included): the frame view's ProgrammaticScrollAnimator takes
    /// the request.
    pub(super) fn SetProgrammaticScrollOffsetInDocument(
        &self,
        _runtime: &DocumentEngines,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        let Some(page) = self.Page() else {
            return;
        };
        let mut trace = browser_tracing::span("input", "Page.SetProgrammaticScrollOffset");
        trace.set("node", node as f64);
        trace.set("requested_y", offset.y);
        trace.set("smooth", (behavior == ViewportScrollBehavior::Smooth) as u8 as f64);
        page.ApplyPageInteraction(
            interaction::mutation::PageInteractionMutation::SetProgrammaticScrollOffset {
                frame: self.state.Identity(),
                node,
                offset: gfx::Vector2dF::new(offset.x as f32, offset.y as f32),
                smooth: behavior == ViewportScrollBehavior::Smooth,
                source_type,
            },
        );
    }
}
