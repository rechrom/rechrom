use super::*;

/// A synchronous focus notification. Do not retain the frame or borrow its DOM
/// across a callback into script.
pub struct FocusContext<'a> {
    pub id: InteractionFrameId,
    pub document: &'a InteractionDocument,
    pub(crate) units: &'a crate::frame::FrameUnits,
}

// Kept: separate the Page's focus controller from input routing.
pub trait IFocusEngine: 'static {
    /// Lend this document's input operations for one synchronous call.
    fn BindInput<'call>(
        &'call self,
        _turn: DispatchContext<'call, '_, '_>,
    ) -> Option<&'call dyn IInputFocus> {
        None
    }
    /// Widget routing precedes binding the target frame's listener turn.
    fn FocusedFrame(
        &self,
        root: InteractionFrameId,
        main_frame_fallback: bool,
    ) -> Option<InteractionFrameId> {
        main_frame_fallback.then_some(root)
    }
    fn ActiveElement(&self, _frame: &Interaction<'_>) -> Option<u64> {
        None
    }
    fn DocumentHasFocus(&self, _frame: &Interaction<'_>, _active: bool, _focused: bool) -> bool {
        false
    }

    fn FocusFragment(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _anchor: u64,
    ) {
    }
    /// Host and script focus use this document's listener turn. A zero
    /// target refers to the currently focused element.
    fn Targeted(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _event: &crate::input_events::FocusEvent,
    ) -> InteractionResult {
        InteractionResult::default()
    }
    fn Attach(&self, _ctx: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn IsActive(&self) -> bool;
    fn IsFocused(&self) -> bool;
    fn SetPageActive(&self, frame: &Interaction<'_>, document: &InteractionDocument, active: bool);
    fn ClearIfNeeded(&self, _frame: &Interaction<'_>) {}
    fn ClearTimer(&self, _frame: &Interaction<'_>, _document: &InteractionDocument) {}
    fn FlushAutofocus(&self, _frame: &Interaction<'_>, _document: &InteractionDocument) {}
    fn RemoveSubtree(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _node: u64,
        _children_only: bool,
    ) {
    }
}

#[derive(Default)]
pub struct FocusEngine(crate::focus_unit::FocusUnit);
impl IFocusEngine for FocusEngine {
    fn BindInput<'call>(
        &'call self,
        turn: DispatchContext<'call, '_, '_>,
    ) -> Option<&'call dyn IInputFocus> {
        turn.0.focus_services.as_ref()?;
        Some(turn.0)
    }
    fn FocusedFrame(
        &self,
        root: InteractionFrameId,
        main_frame_fallback: bool,
    ) -> Option<InteractionFrameId> {
        let Some(controller) = self.0.Controller() else {
            return main_frame_fallback.then_some(root);
        };
        let frame = if main_frame_fallback {
            controller.FocusedOrMainFrame()?
        } else {
            controller.FocusedFrame()?
        };
        if !frame.IsLocalFrame() || frame.LocalFrameRoot().Id() != root {
            return None;
        }
        if frame.Id() == root {
            return Some(root);
        }
        // Resolve the live owner again after a listener may have replaced the subframe.
        let child = frame
            .Page()?
            .ContentFrame(frame.Parent()?.Id(), frame.Owner()?.Id())?;
        Some(child.Id())
    }
    fn ActiveElement(&self, frame: &Interaction<'_>) -> Option<u64> {
        frame.units.focus.Navigation()?.ActiveElementNode()
    }
    fn DocumentHasFocus(&self, frame: &Interaction<'_>, active: bool, focused: bool) -> bool {
        frame
            .units
            .focus
            .Navigation()
            .is_some_and(|owner| owner.DocumentHasFocus(active, focused))
    }

    fn FocusFragment(&self, frame: &Interaction<'_>, document: &InteractionDocument, anchor: u64) {
        frame.FocusFragment(document, anchor)
    }
    fn Targeted(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        event: &crate::input_events::FocusEvent,
    ) -> InteractionResult {
        let _emit_state = frame.ExitGuard();
        let result = frame.Dispatcher(document, None).DispatchHostFocus(event);
        InteractionResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            propagation_stopped: result.propagation_stopped,
            input_result: None,
        }
    }
    fn Attach(&self, ctx: AttachedFrame<'_>) {
        self.0.AttachFrame(ctx);
    }
    fn Detach(&self, id: InteractionFrameId) {
        self.0.DetachFrame(id);
    }
    fn IsActive(&self) -> bool {
        self.0.Controller().is_some_and(|c| c.IsActive())
    }
    fn IsFocused(&self) -> bool {
        self.0.Controller().is_some_and(|c| c.IsFocused())
    }
    fn SetPageActive(&self, frame: &Interaction<'_>, document: &InteractionDocument, active: bool) {
        frame.SetPageActive(document, active)
    }
    fn ClearIfNeeded(&self, frame: &Interaction<'_>) {
        frame.ClearFocusedElementIfNeeded()
    }
    fn ClearTimer(&self, frame: &Interaction<'_>, document: &InteractionDocument) {
        frame.ClearFocusedElementTimerFired(document)
    }
    fn FlushAutofocus(&self, frame: &Interaction<'_>, document: &InteractionDocument) {
        frame.FlushAutofocusCandidates(document)
    }
    fn RemoveSubtree(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        node: u64,
        children_only: bool,
    ) {
        frame.RemoveFocusedElementOfSubtree(document, node, children_only)
    }
}
