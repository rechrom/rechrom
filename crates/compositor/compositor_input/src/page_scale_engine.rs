//! Per-host timed zoom policy. The host applies each scale and scroll
//! sample to the active tree and owns BeginFrame and completion delivery.
use crate::page_scale_animation::{PageScaleAnimation, PageScaleRequest, PageScaleSample};
use scroll_animation::TimeTicks;

// Kept: cc::PageScaleAnimation (cc/input/page_scale_animation.h:37-94).
pub trait IPageScaleAnimationEngine {
    /// Replace any previous zoom. The clock starts on the first tick.
    fn Start(&mut self, request: &PageScaleRequest);
    fn IsActive(&self) -> bool;
    /// Return None when idle. A final sample completes the current request.
    fn Tick(&mut self, time: TimeTicks) -> Option<PageScaleSample>;
    fn Detach(&mut self);
}

#[derive(Default)]
pub struct PageScaleAnimationEngine {
    animation: Option<PageScaleAnimation>,
}

impl IPageScaleAnimationEngine for PageScaleAnimationEngine {
    fn Start(&mut self, request: &PageScaleRequest) {
        self.animation = Some(PageScaleAnimation::FromRequest(request));
    }

    fn IsActive(&self) -> bool {
        self.animation.is_some()
    }

    fn Tick(&mut self, time: TimeTicks) -> Option<PageScaleSample> {
        let animation = self.animation.as_mut()?;
        if !animation.IsAnimationStarted() {
            animation.StartAnimation(time);
        }
        let sample = animation.Sample(time);
        if sample.complete {
            self.animation = None;
        }
        Some(sample)
    }

    fn Detach(&mut self) {
        self.animation = None;
    }
}
