//! Document-bound scrollbar activity and scheduler notifications. The frame
//! keeps the same scrollbar identities for these calls and for pointer capture.
use super::scrollbar_animation as animation;
use layout::values::NativeScrollbarActivity;
use std::io;

#[derive(Clone, Copy)]
pub struct ScrollbarTimerTask {
    pub scrollbar_identity: usize,
    pub generation: u64,
    pub kind: ScrollbarTimerKind,
}
#[derive(Clone, Copy)]
pub enum ScrollbarTimerKind {
    Autoscroll,
    Mac(animation::Timer),
    OverlayFade,
}

// Kept: LocalFrameView's native scrollbar activity and timer client
// (scrollbar.cc, scrollable_area.cc). Wheel-only widgets need no pointer view.
pub trait IFrameScrollbars {
    fn Clear(&self);
    fn RunTimer(&self, task: ScrollbarTimerTask) -> io::Result<()>;
    fn HandleNativeActivities(&self, activities: Vec<NativeScrollbarActivity>) -> io::Result<()>;
}
