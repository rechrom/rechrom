//! Public page operations. Document interaction handles and the widget
//! input queue remain tied to their owners on the document sequence.
use super::InteractionEngine as NativeInteractionEngine;
use super::*;
use crate::hit_testing_unit::cursor::ResidentCursorError;

// Kept: the Page borrows the installed engine’s own widget and hit-test observations.
pub trait PageInteractionQueries {
    fn IsActive(&self) -> bool;
    fn IsFocused(&self) -> bool;
    fn CurrentCursor(&self) -> crate::cursor::Cursor;
    #[doc(hidden)]
    fn ControllerLivenessForTesting(
        &self,
        _frame: InteractionFrameId,
    ) -> Option<Box<dyn Fn() -> (bool, bool)>> {
        None
    }
    fn ScrollableContainerAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError>;
    fn NodesAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError>;
    fn VisualNodeAtPoint(
        &self,
        view: &interaction_hit_testing::frame::FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError>;
    fn CaretPositionAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError>;
    fn BlockBoundsAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError>;
}

impl PageInteractionQueries for NativeInteractionEngine {
    fn IsActive(&self) -> bool {
        self.Query().IsActive()
    }
    fn IsFocused(&self) -> bool {
        self.Query().IsFocused()
    }
    fn CurrentCursor(&self) -> crate::cursor::Cursor {
        self.Query().CurrentCursor()
    }
    fn ControllerLivenessForTesting(
        &self,
        frame: InteractionFrameId,
    ) -> Option<Box<dyn Fn() -> (bool, bool)>> {
        self.Query()
            .ControllerLivenessForTesting(frame)
            .map(|f| Box::new(f) as _)
    }
    fn ScrollableContainerAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
        self.Query().ScrollableContainerAt(root, point_in_viewport)
    }
    fn NodesAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError> {
        self.Query().NodesAtPoint(frame, point, list_based)
    }
    fn VisualNodeAtPoint(
        &self,
        view: &interaction_hit_testing::frame::FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError> {
        self.Query().VisualNodeAtPoint(view, point)
    }
    fn CaretPositionAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError> {
        self.Query().CaretPositionAtPoint(frame, point)
    }
    fn BlockBoundsAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError> {
        self.Query().BlockBoundsAt(root, point)
    }
}

// Kept: hosts supply a live interaction implementation per Page.
pub trait IInteractionEngine: 'static {
    fn NeedsAppearanceUpdate(&self, frame: InteractionFrameId) -> bool;
    fn SetOutput(&self, output: PageOutputSink);
    fn Output(&self) -> Option<PageOutputSink>;
    fn Query(&self) -> &dyn PageInteractionQueries;
    fn Bind(&self, binding: crate::mutation::PageBinding);
    fn ApplyPage(&self, mutation: crate::mutation::PageInteractionMutation<'_>);
    fn WidgetInput(&self) -> crate::input_events::WidgetInput<'_>;
    fn UpdateCursor(
        &self,
        root: InteractionFrameId,
        force: bool,
        failures: &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> crate::event_handling_unit::CursorUpdate;
    fn LastKnownMousePosition(&self, frame: InteractionFrameId) -> Option<gfx::PointF>;
    fn DetachFrame(&self, frame: &InteractionFrameId);
    /// Called once per Document in the Page dispatcher's registration scope.
    fn RegisterDefaultActions(&self, registry: &mut crate::embedder::DocumentDefaultActions);
    fn Attach(
        &self,
        frame: InteractionFrameId,
        document: &InteractionDocument,
        events: crate::embedder::DocumentEventRegistration,
        attachment: FrameAttachment,
    ) -> Interaction<'static>;
    fn ApplyInTurn(
        &self,
        frame: InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<(), InteractionError>;
    fn Apply(
        &self,
        frame: InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<InteractionResult, InteractionError>;
    fn CompleteFormSubmissions(
        &self,
        frame: InteractionFrameId,
        turn: TurnScope<'_>,
    ) -> Result<(), InteractionError>;
    fn HasPendingFormSubmissions(&self, frame: InteractionFrameId) -> bool;
    fn UpdateAppearance(&self, frame: InteractionFrameId, restart_blink: bool) -> bool;
    fn TickAnimations(
        &self,
        now: interaction_scrolling::core::frame::local_frame_scroll::TimeTicks,
    ) -> bool;
    fn EnsureScrollOwners(&self);
    fn AutoscrollAnimationFrame(&self) -> Option<InteractionFrameId>;
    fn HoverStateDirty(&self, frame: InteractionFrameId) -> bool;
    fn MayUpdateHoverWhenContentUnderMouseChanged(&self, frame: InteractionFrameId) -> bool;
    fn ClearFocusedElementIfNeeded(&self, frame: InteractionFrameId);
    fn IsMousePositionUnknown(&self, frame: InteractionFrameId) -> bool;
    fn ScrollableContainerAt(
        &self,
        frame: InteractionFrameId,
        point: layout::values::Offset,
    ) -> Result<Option<foundation::CompositorElementId>, InteractionError>;
    fn DidUpdateLifecycle(&self, frame: InteractionFrameId);
}

impl IInteractionEngine for NativeInteractionEngine {
    fn NeedsAppearanceUpdate(&self, frame: InteractionFrameId) -> bool {
        NativeInteractionEngine::NeedsAppearanceUpdate(self, frame)
    }
    #[inline]
    fn SetOutput(&self, output: PageOutputSink) {
        NativeInteractionEngine::SetOutput(self, output)
    }
    fn Output(&self) -> Option<PageOutputSink> {
        NativeInteractionEngine::Output(self)
    }
    #[inline]
    fn Query(&self) -> &dyn PageInteractionQueries {
        self
    }
    #[inline]
    fn Bind(&self, binding: crate::mutation::PageBinding) {
        NativeInteractionEngine::Bind(self, binding)
    }
    #[inline]
    fn ApplyPage(&self, mutation: crate::mutation::PageInteractionMutation<'_>) {
        NativeInteractionEngine::ApplyPage(self, mutation)
    }
    #[inline]
    fn WidgetInput(&self) -> crate::input_events::WidgetInput<'_> {
        NativeInteractionEngine::WidgetInput(self)
    }
    #[inline]
    fn UpdateCursor(
        &self,
        root: InteractionFrameId,
        force: bool,
        failures: &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> crate::event_handling_unit::CursorUpdate {
        NativeInteractionEngine::UpdateCursor(self, root, force, failures)
    }
    #[inline]
    fn LastKnownMousePosition(&self, frame: InteractionFrameId) -> Option<gfx::PointF> {
        NativeInteractionEngine::LastKnownMousePosition(self, frame)
    }
    #[inline]
    fn DetachFrame(&self, frame: &InteractionFrameId) {
        NativeInteractionEngine::DetachFrame(self, frame)
    }
    fn RegisterDefaultActions(&self, registry: &mut crate::embedder::DocumentDefaultActions) {
        self.components.RegisterDefaultActions(registry);
    }
    #[inline]
    fn Attach(
        &self,
        frame: InteractionFrameId,
        document: &InteractionDocument,
        events: crate::embedder::DocumentEventRegistration,
        attachment: FrameAttachment,
    ) -> Interaction<'static> {
        NativeInteractionEngine::Attach(self, frame, document, events, attachment)
    }
    #[inline]
    fn ApplyInTurn(
        &self,
        frame: InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<(), InteractionError> {
        NativeInteractionEngine::ApplyInTurn(self, frame, mutation, turn)
    }
    #[inline]
    fn Apply(
        &self,
        frame: InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<InteractionResult, InteractionError> {
        NativeInteractionEngine::Apply(self, frame, mutation, turn)
    }
    #[inline]
    fn CompleteFormSubmissions(
        &self,
        frame: InteractionFrameId,
        turn: TurnScope<'_>,
    ) -> Result<(), InteractionError> {
        NativeInteractionEngine::CompleteFormSubmissions(self, frame, turn)
    }
    #[inline]
    fn HasPendingFormSubmissions(&self, frame: InteractionFrameId) -> bool {
        NativeInteractionEngine::HasPendingFormSubmissions(self, frame)
    }
    #[inline]
    fn UpdateAppearance(&self, frame: InteractionFrameId, restart_blink: bool) -> bool {
        NativeInteractionEngine::UpdateAppearance(self, frame, restart_blink)
    }
    #[inline]
    fn TickAnimations(
        &self,
        now: interaction_scrolling::core::frame::local_frame_scroll::TimeTicks,
    ) -> bool {
        NativeInteractionEngine::TickAnimations(self, now)
    }
    #[inline]
    fn EnsureScrollOwners(&self) {
        NativeInteractionEngine::EnsureScrollOwners(self)
    }
    #[inline]
    fn AutoscrollAnimationFrame(&self) -> Option<InteractionFrameId> {
        NativeInteractionEngine::AutoscrollAnimationFrame(self)
    }
    #[inline]
    fn HoverStateDirty(&self, frame: InteractionFrameId) -> bool {
        NativeInteractionEngine::HoverStateDirty(self, frame)
    }
    #[inline]
    fn MayUpdateHoverWhenContentUnderMouseChanged(&self, frame: InteractionFrameId) -> bool {
        NativeInteractionEngine::MayUpdateHoverWhenContentUnderMouseChanged(self, frame)
    }
    #[inline]
    fn ClearFocusedElementIfNeeded(&self, frame: InteractionFrameId) {
        NativeInteractionEngine::ClearFocusedElementIfNeeded(self, frame)
    }
    #[inline]
    fn IsMousePositionUnknown(&self, frame: InteractionFrameId) -> bool {
        NativeInteractionEngine::IsMousePositionUnknown(self, frame)
    }
    #[inline]
    fn ScrollableContainerAt(
        &self,
        frame: InteractionFrameId,
        point: layout::values::Offset,
    ) -> Result<Option<foundation::CompositorElementId>, InteractionError> {
        NativeInteractionEngine::ScrollableContainerAt(self, frame, point)
    }
    #[inline]
    fn DidUpdateLifecycle(&self, frame: InteractionFrameId) {
        NativeInteractionEngine::DidUpdateLifecycle(self, frame)
    }
}
