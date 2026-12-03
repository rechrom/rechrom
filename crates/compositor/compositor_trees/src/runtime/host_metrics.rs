//! Actual external metrics owners. The canonical host retains only these native
//! allocations; all cc management decisions remain in the translated owner.
//! No implementation or substitute metric state is supplied by this module.
use crate::cc::trees::layer_tree_host_impl::services::*;

pub trait ReportingControllerBackend:
    compositor_scheduler::scheduler_host::CompositorFrameReportingController<
    crate::cc::scheduler::scheduler::FacadeSchedulerTypes,
>
{
    fn ReportingSetScrollJankOsReporter(&self, owner: HostImplWeak);
    fn ReportingSetFrameSorter(&self, sorter: &mut crate::runtime::host_owners::FrameSorter);
    fn ReportingSetFrameSequenceTrackerCollection(
        &self,
        trackers: &mut crate::runtime::host_metrics::FrameSequenceTrackers,
    );
    fn ReportingSetEventLatencyTracker(
        &self,
        owner: Option<crate::cc::trees::layer_tree_impl::services::LayerTreeHostId>,
    );
    fn ReportingClearFrameSequenceTrackerCollection(&self);
    fn ReportingSetNeedsRasterPropertiesAnimated(&self, animated: bool);
    fn ReportingSetVisible(&self, visible: bool);
}
pub struct ReportingController(
    pub std::sync::Arc<dyn ReportingControllerBackend>,
);

pub trait FrameSequenceTrackersBackend {
    fn GetScrollingThread(&self) -> super::input::SmoothEffectDrivingThread;
    fn StartMainSequence(
        &self,
        sequence: crate::cc::trees::client_layer_tree_host_impl::services::ClientSequence,
    );
    fn StartCustomSequence(&self, id: usize);
    fn StopCustomSequence(&self, id: usize);

    fn TrackersUpdateSmoothMainThreadHistory(&self, modifier: i32);
    fn TrackersSetCustomResultsAddedCallback(&self, callback: HostImplWeak);
    fn FrameSequenceTrackerActiveTypes(&self) -> compositor_tree::commit_types::ActiveFrameSequenceTrackers;
    fn TrackersStartPinchZoom(&self);
    fn TrackersStopPinchZoom(&self);
    fn TrackersStartSequence(&self, kind: HostAnimationSequence);
    fn TrackersStopSequence(&self, kind: HostAnimationSequence);
    fn TrackersNotifyBeginImplFrame(&self, args: &compositor_scheduler::begin_frame::BeginFrameArgs);
    fn TrackersNotifyFrameEnd(
        &self,
        current: &compositor_scheduler::begin_frame::BeginFrameArgs,
        args: &compositor_scheduler::begin_frame::BeginFrameArgs,
    );
    fn FrameTrackersNotifyPauseFrameProduction(&self);
    fn FrameTrackersClearAll(&self);
    fn FrameTrackersStartScrollSequence(
        &self,
        sequence: crate::runtime::input::FrameSequenceTrackerType,
        thread: crate::runtime::input::SmoothEffectDrivingThread,
    );
    fn FrameTrackersStopSequence(&self, sequence: crate::runtime::input::FrameSequenceTrackerType);
    fn StopDrawSequence(&self, kind: HostDrawSequence);
}
pub struct FrameSequenceTrackers(
    pub std::sync::Arc<dyn FrameSequenceTrackersBackend>,
);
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
