//! One native control registry per widget document. The wheel path retains
//! only the scrollbar interface. Pointer capture and hit testing share the
//! same registry with scrollbar activities and timers in a full widget.
#![allow(non_snake_case)]

mod controls;

use controls::{ScrollControlRegistry, ScrollbarRegistry};
use interaction_hit_testing::FrameHostBinding;
use interaction_input::host::input_preferences::ScrollPreferences;
use interaction_scrolling::core::scroll::{
    frame_scrollbars::ScrollbarTimerTask, scrollbar::ScrollbarGesture,
};
use std::{io, rc::Rc, time::Duration};

pub use interaction_input_frame::core::frame::local_frame_view::FrameScrollControls;
pub use interaction_scrolling::core::scroll::frame_scrollbars::IFrameScrollbars;

/// The live document lends its view and scheduler on demand. Implementations
/// must not keep the document alive after a navigation.
// Kept: LocalFrameView and FrameScheduler calls from Scrollbar and
// PaintLayerScrollableArea (scrollbar.cc, paint_layer_scrollable_area.cc).
pub trait IScrollControlsClient {
    fn Host(&self) -> Option<FrameHostBinding>;
    fn MousePositionInRootFrame(&self) -> Option<gfx::Point>;
    fn Preferences(&self) -> ScrollPreferences;
    fn DesiredTargetOffset(&self, area: usize) -> Option<gfx::Vector2dF>;
    fn ApplyMutation(&self, mutation: dom::dom_mutation::DOMMutation) -> io::Result<()>;
    fn MonotonicTimeMicros(&self) -> i64;
    fn ScheduleVisualUpdate(&self);
    fn StartScrollbarTimer(&self, delay: Duration, task: ScrollbarTimerTask) -> io::Result<u64>;
    fn CancelScrollbarTimer(&self, token: u64);
    fn InjectScrollbarGesture(&self, request: ScrollbarGesture) -> io::Result<()>;
}

/// The widget chooses the interface it can consume at assembly. A wheel-only
/// implementation never has to implement pointer capture or layout resize.
// Kept: the widget installs the frame's controls at document attachment.
pub trait IScrollControlsEngine<C: IFrameScrollbars + ?Sized = dyn FrameScrollControls>:
    'static
{
    fn Attach(&self, client: Box<dyn IScrollControlsClient>) -> Rc<C>;
}

pub struct ScrollControlsEngine;

impl IScrollControlsEngine for ScrollControlsEngine {
    fn Attach(&self, client: Box<dyn IScrollControlsClient>) -> Rc<dyn FrameScrollControls> {
        Rc::new(ScrollControlRegistry::new(client))
    }
}

impl IScrollControlsEngine<dyn IFrameScrollbars> for ScrollControlsEngine {
    fn Attach(&self, client: Box<dyn IScrollControlsClient>) -> Rc<dyn IFrameScrollbars> {
        Rc::new(ScrollbarRegistry::new(client))
    }
}
