//! The scrollbar paint invalidation whose routing the Page owns: a Mac
//! overlay-scrollbar animation step's values go to the composited scrollbar
//! layer (Layerize), or the owning frame runs Blink's targeted scrollbar
//! paint invalidation. Every read, the overlay-fade timers, the resize and
//! Layout's mutations are Interaction's (FrameView, FrameScheduler,
//! FrameHost::ApplyLayout).
use super::*;
use interaction::{
    embedder::scroll::{PagePointerScrollControls, ScrollbarPaintInvalidation},
    mutation::ScrollbarTimerTask,
};
impl PageState {
    /// The scrollbar has no resident composited PaintedScrollbarLayer:
    /// Blink's ordinary targeted scrollbar paint invalidation, in the owning
    /// frame, then the pending compositor scroll offsets of that main frame.
    fn InvalidateCompositedScrollbarPaint(&self, element: foundation::CompositorElementId) {
        let frames = self.FrameTree();
        let requested_main_frame = frames.InvalidateCompositorScrollbarElement(element) || {
            let target = {
                let lease_main = self.MainDocument();
                let _document_lease = super::LeaseLayoutDocument(&lease_main.document);
                let target = self.MainDocument().layout.borrow().Query().CompositorScrollbarOwner(element);
                target
            };
            let invalidated = target
                .is_some_and(|target| self.MainDocument().document.borrow_mut().InvalidatePaintForNode(target));
            if invalidated {
                self.ScheduleFrame();
            }
            invalidated
        };
        if requested_main_frame {
            frames.CommitCompositorScrollOffsets();
        }
    }
}
/// The Page task a frame's scrollbar timer runs as.
pub(super) fn TimerTask(
    client: &FrameClient,
    task: ScrollbarTimerTask,
) -> super::popup_tasks::PageInteractionTask {
    // The main frame's scrollbar timers are the Page's own task; a child's
    // carry its frame identity and generation.
    if client.IsMainFrame() {
        super::popup_tasks::PageInteractionTask::Scrollbar(task)
    } else {
        let frame = client.Frame().expect("retained pointer Frame");
        super::popup_tasks::PageInteractionTask::ChildScrollbar {
            frame: frame.state.Identity(),
            generation: frame.generation.get(),
            task,
        }
    }
}

impl PagePointerScrollControls for FrameClient {
    fn SetScrollbarNeedsPaintInvalidation(&self, update: ScrollbarPaintInvalidation) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        // The composited scrollbar layer takes the values in this task
        // (S1b-8d); without one, Blink's targeted scrollbar paint
        // invalidation runs instead.
        if !owners.page.ApplyScrollbarPaint(
            compositor_values::input_types::ElementId::new(
                update.compositor_element_id.GetInternalValue(),
            ),
            update.painted_opacity,
            update.painted_thumb_width,
            update.needs_repaint,
        ) {
            owners
                .page
                .InvalidateCompositedScrollbarPaint(update.compositor_element_id);
        }
        // Scrollbar visibility lives in the scroll property tree rather
        // than the painted layer snapshot. Admit only its native owner to
        // Paint; ordinary opacity/width animation stays compositor-direct.
        if update.hidden_changed
            && owners
                .document
                .document
                .borrow_mut()
                .InvalidatePaintForNode(update.target_node_id)
            && !owners.is_main
        {
            owners.frame.ScheduleVisualUpdate();
        }
        owners.page.ScheduleFrame();
    }
}
