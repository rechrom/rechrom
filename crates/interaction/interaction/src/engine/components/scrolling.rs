use super::*;
use crate::embedder::{scroll::ScrollSourceType, InteractionTimeTicks};
use crate::mutation::ScrollbarTimerTask;
pub use interaction_scrolling::core::scroll::programmatic_scroll_animator::ScrollAnimationCompletion;

pub use interaction_scrolling::core::frame::local_frame_scroll::{
    FrameScrollInput, IFrameScrollInput,
};

/// The document selected for this pass. Match its identity as well as its
/// frame id when callbacks may have replaced a document at the same id.
pub struct ScrollFrame<'a> {
    pub id: InteractionFrameId,
    pub frame: &'a Interaction<'static>,
    pub autoscroll: Option<&'a Rc<dyn layout::queries::LayoutAutoscrollController>>,
}

// Kept: the embedder can install independent scroll owners and animation ticks.
pub trait IScrollingEngine: 'static {
    fn StopAutoscroll(&self, _ctx: &FocusContext<'_>, _release: &dyn Fn(u64)) {}
    fn ElementRemoved(&self, _ctx: &ObservedDocument<'_>, _node: usize) {}
    /// Return the input source for this document. A programmatic-only
    /// engine does not have to provide native widget input.
    fn Attach(&self, _ctx: AttachedFrame<'_>) -> Option<Rc<dyn IFrameScrollInput>> {
        None
    }
    fn Detach(&self, _id: InteractionFrameId) {}
    fn EnsureFrameScroll(&self, _frame: ScrollFrame<'_>) {}
    fn SetProgrammaticScrollOffset(
        &self,
        frame: InteractionFrameId,
        node: u64,
        offset: gfx::Vector2dF,
        smooth: bool,
        source: ScrollSourceType,
    );
    fn TickAnimations(&self, _now: InteractionTimeTicks) -> bool {
        false
    }
    fn UpdateCompositorScrollAnimations(&self) {}
    fn NotifyScrollAnimationFinished(&self, _completion: ScrollAnimationCompletion) {}
    fn Timer(
        &self,
        _frame: &Interaction<'_>,
        _task: ScrollbarTimerTask,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn Activities(
        &self,
        _frame: &Interaction<'_>,
        _activities: Vec<layout::values::NativeScrollbarActivity>,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    #[doc(hidden)]
    fn AnimatorLiveness(&self, _frame: InteractionFrameId) -> Option<Box<dyn Fn() -> bool>> {
        None
    }
}

#[derive(Default)]
pub struct ScrollingEngine(crate::scrolling_unit::ScrollingUnit);
impl IScrollingEngine for ScrollingEngine {
    fn StopAutoscroll(&self, ctx: &FocusContext<'_>, release: &dyn Fn(u64)) {
        if let Some(owner) = ctx.units.Input().and_then(|input| input.AutoscrollServices()) {
            owner.StopAutoscrollWithNodeRelease(release);
        }
    }
    fn ElementRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        if let Some(input) = ctx.units.scrolling.Input() {
            let target = ctx.targets.Target(ctx.document.NodeHandle(node));
            input.Routing().WheelElementRemoved(Some(&target));
        }
    }
    fn Attach(&self, ctx: AttachedFrame<'_>) -> Option<Rc<dyn IFrameScrollInput>> {
        Some(self.0.InstallFrame(
            Rc::downgrade(&ctx.frame.units),
            interaction_scrolling::core::frame::local_frame_scroll::FrameScrollDoors {
                frame: ctx.id,
                host: ctx.services.host.clone(),
                scheduler: ctx.services.scheduler.clone(),
            },
            ctx.document.borrow().GetDocument().RootHandle(),
        ))
    }
    fn Detach(&self, id: InteractionFrameId) {
        self.0.DetachFrame(id);
    }
    fn EnsureFrameScroll(&self, frame: ScrollFrame<'_>) {
        self.0.EnsureFrameScroll(frame.id, frame.frame, frame.autoscroll);
    }
    fn SetProgrammaticScrollOffset(
        &self,
        frame: InteractionFrameId,
        node: u64,
        offset: gfx::Vector2dF,
        smooth: bool,
        source: ScrollSourceType,
    ) {
        self.0
            .SetProgrammaticScrollOffset(frame, node, offset, smooth, source);
    }
    fn TickAnimations(&self, now: InteractionTimeTicks) -> bool {
        self.0.TickAnimations(now)
    }
    fn UpdateCompositorScrollAnimations(&self) {
        self.0.UpdateCompositorScrollAnimations()
    }
    fn NotifyScrollAnimationFinished(&self, completion: ScrollAnimationCompletion) {
        self.0.NotifyScrollAnimationFinished(completion)
    }
    fn Timer(
        &self,
        frame: &Interaction<'_>,
        task: ScrollbarTimerTask,
    ) -> Result<(), InteractionError> {
        frame
            .RunScrollbarTimerTask(task)
            .map_err(|e| InteractionError::SourceInput(e.to_string()))
    }
    fn Activities(
        &self,
        frame: &Interaction<'_>,
        activities: Vec<layout::values::NativeScrollbarActivity>,
    ) -> Result<(), InteractionError> {
        frame
            .HandleNativeScrollbarActivities(activities)
            .map_err(|e| InteractionError::SourceInput(e.to_string()))
    }
    fn AnimatorLiveness(&self, frame: InteractionFrameId) -> Option<Box<dyn Fn() -> bool>> {
        let scroll = Rc::downgrade(&self.0.UserScrollAnimators(frame)?);
        Some(Box::new(move || scroll.strong_count() != 0))
    }
}
