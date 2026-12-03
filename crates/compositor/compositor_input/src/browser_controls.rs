//! Host-service boundary for browser-controls input policy.

use crate::browser_controls_state::BrowserControlsState;
use scroll_animation::{TimeDelta, TimeTicks};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserControlsFeature {
    ScrollSnapAnimation,
    HeightChangeCancelAnimations,
    SmoothScroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserControlsDiagnostic {
    UpdateConstraints {
        constraints: BrowserControlsState,
        current: BrowserControlsState,
    },
    RatiosUnchanged,
    HasExistingAnimation(bool),
}

// Kept: the BrowserControlsOffsetManagerClient reads (cc/input/
// browser_controls_offset_manager_client.h) plus base::Feature/TimeTicks::Now.
pub trait BrowserControlsReadEnvironment {
    type BeginMainFrameReason;
    fn OtherBeginMainFrameReason(&self) -> Self::BeginMainFrameReason;
    fn FeatureEnabled(&self, feature: BrowserControlsFeature) -> bool;
    fn MonotonicTimeNow(&self) -> TimeTicks;
}

// Kept: the BrowserControlsOffsetManagerClient trace sink (same header).
pub trait BrowserControlsEnvironment: BrowserControlsReadEnvironment {
    fn EmitDiagnostic(&mut self, event: BrowserControlsDiagnostic);
}

pub use compositor_animation::tween::{Tween, TweenType};

pub fn InMillisecondsF(delta: TimeDelta) -> f64 {
    delta.InMicrosecondsF() / 1000.0
}
