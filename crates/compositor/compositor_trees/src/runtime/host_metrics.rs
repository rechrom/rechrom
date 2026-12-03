//! Actual external metrics owners. The canonical host retains only these native
//! allocations; all cc management decisions remain in the translated owner.
//! No implementation or substitute metric state is supplied by this module.
use crate::cc::trees::layer_tree_host_impl::services::*;

pub struct ReportingController(pub std::sync::Arc<super::metrics::CpuReportingController>);

pub struct FrameSequenceTrackers(pub std::sync::Arc<super::metrics::CpuFrameSequenceTrackers>);
impl FrameSequenceTrackers {
    pub fn StopDrawSequence(&self, kind: HostDrawSequence) {
        self.0.StopDrawSequence(kind)
    }
}

// The custom tracker result values the impl reports to the main thread
// (cc/metrics/frame_sequence_metrics.h) are cc shared values.
pub use compositor_values::frame_sequence_metrics::{CustomReportData, CustomTrackerResults, Jank};
// Source dependency: cc/metrics/event_metrics.h:39-74,272-278,725-729.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum EventType {
    kMousePressed,
    kMouseReleased,
    kMouseWheel,
    kKeyPressed,
    kKeyReleased,
    kTouchPressed,
    kTouchReleased,
    kTouchMoved,
    kGestureScrollBegin,
    kGestureScrollUpdate,
    kGestureScrollEnd,
    kGestureDoubleTap,
    kGestureLongPress,
    kGestureLongTap,
    kGestureShowPress,
    kGestureTap,
    kGestureTapCancel,
    kGestureTapDown,
    kGestureTapUnconfirmed,
    kGestureTwoFingerTap,
    kFirstGestureScrollUpdate,
    kMouseDragged,
    kGesturePinchBegin,
    kGesturePinchEnd,
    kGesturePinchUpdate,
    kInertialGestureScrollUpdate,
    kMouseMoved,
    kInertialGestureScrollEnd,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ScrollType {
    kAutoscroll,
    kScrollbar,
    kTouchscreen,
    kWheel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum PinchType {
    kTouchpad,
    kTouchscreen,
}
// Source dependency: cc/metrics/event_latency_tracker.h:25-46. Preserve native
// variant alternatives rather than conflating scroll and pinch numeric values.
pub enum EventInputType {
    None,
    Scroll(ScrollType),
    Pinch(PinchType),
}
pub struct EventLatencyData {
    pub event_type: EventType,
    pub total_latency: compositor_scheduler::TimeDelta,
    pub input_type: EventInputType,
}
