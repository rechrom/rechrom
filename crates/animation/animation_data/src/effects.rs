use cssom::CSSDeclaration;
use css_animation_update::CSSAnimationUpdate;
use std::time::Instant;

/// Cascade bucket that owns an already-sampled effect value.
///
/// This is the package-boundary equivalent of Blink's two retained
/// `CSSAnimationUpdate` maps. Sampling stays with the producer; Style uses the
/// origin only to establish animation-versus-transition cascade priority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationCascadeOrigin {
    #[default]
    Animation,
    Transition,
}

#[derive(Clone, Default)]
pub struct AnimationStyleSample {
    pub node_id: u64,
    pub effect_id: u64,
    pub cascade_origin: AnimationCascadeOrigin,
    pub declarations: Vec<CSSDeclaration>,
}

/// ViewTimeline::CalculateOffsets (view_timeline.cc:303-378).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTimelineOffsets {
    pub start: f64,
    pub end: f64,
    pub entry_crossing_distance: f64,
    pub exit_crossing_distance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollTimelineSnapshot {
    /// Distance from the scroll origin, before subtracting the cover start.
    pub current: f64,
    /// The full scroll limits are [0, extent], also on a view timeline.
    pub extent: f64,
    pub view: Option<ViewTimelineOffsets>,
}

/// One event CSSAnimations' event delegates queue with
/// Document::EnqueueAnimationFrameEvent: TransitionEventDelegate::EnqueueEvent
/// (css_animations.cc:3688-3702) and AnimationEventDelegate::MaybeDispatch
/// (css_animations.cc:3493-3517). The Page hands it to the Document; the
/// Window creates the TransitionEvent / AnimationEvent when it dispatches.
#[derive(Clone, Debug, PartialEq)]
pub struct CSSAnimationEvent {
    pub node_id: u64,
    pub event_type: &'static str,
    pub detail: CSSAnimationEventDetail,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CSSAnimationEventDetail {
    /// TransitionEvent: the transition's property name and elapsed time in
    /// seconds.
    Transition {
        property_name: String,
        elapsed_time: f64,
    },
    /// AnimationEvent: the animation-name and elapsed time in seconds.
    Animation {
        animation_name: String,
        elapsed_time: f64,
    },
}

/// Typed marker for declarations that the current vertical slice cannot
/// interpolate without inventing a property-specific animation type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedInterpolation {
    pub node_id: u64,
    pub effect_id: u64,
    pub property: String,
}

#[derive(Clone, Default)]
pub struct AnimationTick {
    pub monotonic_time: f64,
    pub begin_frame_source_id: u64,
    pub begin_frame_sequence: u64,
    pub samples: Vec<AnimationStyleSample>,
    pub has_active_animations: bool,
}

pub enum AnimationMutation {
    BeginFrame {
        source_id: u64,
        begin_frame_sequence: u64,
        frame_time: Instant,
    },
    Tick(AnimationTick),
    /// CSSAnimations::MaybeApplyPendingUpdate for every element Style's
    /// recalc gave a pending update (PostStyleUpdateScope::ApplyAnimations):
    /// starts, updates and cancels only those elements' CSS animations.
    ApplyCSSAnimationUpdate(CSSAnimationUpdate),
    /// LocalFrame::UpdatePostLayoutSnapshotClients. One result per retained
    /// source, in ScrollTimelineSources order, including inactive sources.
    UpdateScrollTimelines(Vec<Option<ScrollTimelineSnapshot>>),
    InvalidatePaintBatch,
    CommitPaint,
    /// DocumentAnimations::UpdateAnimationTimingForAnimationFrame at a
    /// rendering opportunity, before requestAnimationFrame callbacks
    /// (PageAnimator::ServiceScriptedAnimations): the document timeline's
    /// clock takes `timeline_time` (the frame time as a DOMHighResTimeStamp,
    /// milliseconds since the time origin) and the script animations update
    /// their finished state and sample.
    UpdateAnimationTimingForAnimationFrame {
        timeline_time: f64,
    },
    /// PageAnimator::PostAnimate after the frame's callbacks.
    PostAnimate {
        next_frame_has_pending_raf: bool,
    },
    /// PendingAnimations::Update after paint: the pending play / pause
    /// tasks of script animations commit.
    UpdatePendingAnimations,
    /// The end of the frame's rendering update (LocalFrameView::
    /// UpdateLifecyclePhases after paint, where PendingAnimations::Update
    /// starts the CSS transitions that update played at the frame's
    /// timeline time). A style update after it runs between frames: the
    /// transitions it plays stay pending until the next frame.
    RenderingUpdateFinished,
}

#[derive(Clone)]
pub enum DocumentMutation {
    ApplyStyleBatch(Vec<AnimationStyleSample>),
    SetPropertyFlags(Vec<AnimationPropertyFlags>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimationPropertyFlags {
    pub node_id: u64,
    pub transform: bool,
    pub opacity: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaintMutation {
    SetTargetedProperties { node_ids: Vec<u64> },
    Commit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationEffect {
    RequestBeginFrame,
}

#[derive(Default)]
pub struct AnimationOutput {
    pub document: Vec<DocumentMutation>,
    pub paint: Vec<PaintMutation>,
    pub effects: Vec<AnimationEffect>,
    pub unsupported: Vec<UnsupportedInterpolation>,
    /// The CSS transition and animation events to queue on the Document
    /// for the next animation frame, in order.
    pub events: Vec<CSSAnimationEvent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationError {
    InvalidTime,
    OutOfOrderFrame,
}
impl AnimationOutput {
    pub fn Merge(&mut self, mut other: Self) {
        self.document.append(&mut other.document);
        self.paint.append(&mut other.paint);
        self.effects.append(&mut other.effects);
        self.unsupported.append(&mut other.unsupported);
        self.events.append(&mut other.events);
    }
}
// All local documents share a compositor AnimationHost. Its keyframe
// models must not alias the first effect of another document. Keep the
// high bit reserved for CSS effects as distinct from script animations.
pub fn NextCSSEffectId() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1u64 << 63);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
