#![allow(non_snake_case)]

//! Frame-aligned CSS animation sample routing.
//!
//! The engine owns animation-frame ordering and paint-invalidation
//! classification. It does not read a clock, mutate a document, run style or
//! paint, or know which thread hosts those engines.

use compositor_animation::keyframed_animation_curve::{
    CanInterpolateTransformOperations, TransformOperation, TransformOperations,
};
use cssom::CSSDeclaration;
use foundation::{FloatValueForLength, LayoutSize, Length};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

pub mod script_animation;

/// Build availability. The embedding still selects Web Animations per Window.
pub const WEB_ANIMATIONS_ENABLED: bool = foundation::WEB_MODULES.api.web_animations;

/// Only stylesheet-driven effects need the CSS animation state and the
/// compositor bindings it produces. Script effects share the document clock.
pub const CSS_ANIMATIONS_ENABLED: bool = style_values::css_registry::CSS_REGISTRY
    .Contains(style_values::css_registry::CSSModule::Animations);

pub const DOCUMENT_ANIMATIONS_ENABLED: bool = CSS_ANIMATIONS_ENABLED || WEB_ANIMATIONS_ENABLED;

/// CompositorAnimations: the CSS animations' cc KeyframeModels
/// (core/animation/compositor_animations.cc).
pub mod compositor_animations;
/// CSS transitions (CSSAnimations::transitions_ and their CSSTransitions).
pub mod css_transitions;
/// CSSAnimation / CSSTransition: the script objects of the CSS animations
/// and transitions (core/animation/css/css_animation.cc, css_transition.cc).
pub mod css_animation_objects;
pub use css_animation_objects::{CSSAnimationObjectInfo, CSSAnimationObjectKind, CSSAnimationObjects};
use css_animation_objects::CSSAnimationObjectState;
pub use css_transitions::{
    CSSTransitionPropertyUpdate, CSSTransitionTiming, ElementCSSTransitionUpdate,
};
use css_transitions::{CalculatePhase, Phase};
use script_animation::ScriptAnimations;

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

/// Stable CSS animation identity. Chromium keys CSSAnimationUpdate entries by
/// the originating element and animation-list position; the animation name is
/// data and changing it replaces the effect at this key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CSSAnimationKey {
    pub node_id: u64,
    pub list_index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSPlaybackDirection {
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSFillMode {
    None,
    Forwards,
    Backwards,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSPlayState {
    Running,
    Paused,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CSSTimingFunction {
    Linear,
    CubicBezier([f64; 4]),
    Steps { count: u32, jump_at_start: bool },
}

impl Default for CSSTimingFunction {
    fn default() -> Self {
        Self::Linear
    }
}

fn SameTimingNumber(left: f64, right: f64) -> bool {
    left == right || (left.is_nan() && right.is_nan())
}

fn SameTimingFunction(left: &CSSTimingFunction, right: &CSSTimingFunction) -> bool {
    match (left, right) {
        (CSSTimingFunction::Linear, CSSTimingFunction::Linear) => true,
        (CSSTimingFunction::CubicBezier(left), CSSTimingFunction::CubicBezier(right)) => left
            .iter()
            .zip(right)
            .all(|(left, right)| SameTimingNumber(*left, *right)),
        (
            CSSTimingFunction::Steps {
                count: left_count,
                jump_at_start: left_jump,
            },
            CSSTimingFunction::Steps {
                count: right_count,
                jump_at_start: right_jump,
            },
        ) => left_count == right_count && left_jump == right_jump,
        _ => false,
    }
}

fn SameAnimationTiming(left: &CSSAnimationTiming, right: &CSSAnimationTiming) -> bool {
    SameTimingNumber(left.delay, right.delay)
        && SameTimingNumber(left.duration, right.duration)
        && SameTimingNumber(left.iterations, right.iterations)
        && left.direction == right.direction
        && left.fill == right.fill
        && left.play_state == right.play_state
        && SameTimingFunction(&left.easing, &right.easing)
}

fn AnimationTimingDifferenceMask(left: &CSSAnimationTiming, right: &CSSAnimationTiming) -> u32 {
    u32::from(!SameTimingNumber(left.delay, right.delay))
        | (u32::from(!SameTimingNumber(left.duration, right.duration)) << 1)
        | (u32::from(!SameTimingNumber(left.iterations, right.iterations)) << 2)
        | (u32::from(left.direction != right.direction) << 3)
        | (u32::from(left.fill != right.fill) << 4)
        | (u32::from(left.play_state != right.play_state) << 5)
        | (u32::from(!SameTimingFunction(&left.easing, &right.easing)) << 6)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CSSAnimationTiming {
    pub delay: f64,
    pub duration: f64,
    pub iterations: f64,
    pub direction: CSSPlaybackDirection,
    pub fill: CSSFillMode,
    pub play_state: CSSPlayState,
    pub easing: CSSTimingFunction,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CSSKeyframe {
    pub offset: f64,
    pub declarations: Vec<CSSDeclaration>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CSSAnimationDefinition {
    pub key: CSSAnimationKey,
    pub name: String,
    pub timing: CSSAnimationTiming,
    pub keyframes: Vec<CSSKeyframe>,
}

mod image_sample;
pub use image_sample::ImageAnimationSample;

/// One element's part of a CSSAnimationUpdate
/// (core/animation/css/css_animation_update.h), computed by Style's
/// CSSAnimations::CalculateAnimationUpdate when the element's style recalc
/// changed its animation list or its @keyframes rule: the element's complete
/// CSS animation list, in animation-name order. An empty list cancels every
/// CSS animation of the element (CSSAnimations::Cancel).
#[derive(Clone, Debug, PartialEq)]
pub struct ElementCSSAnimationUpdate {
    pub node_id: u64,
    pub animations: Vec<CSSAnimationDefinition>,
}

/// The pending CSSAnimationUpdates of one style update, applied after it by
/// `AnimationMutation::ApplyCSSAnimationUpdate`
/// (CSSAnimations::MaybeApplyPendingUpdate, run from
/// PostStyleUpdateScope::ApplyAnimations, post_style_update_scope.cc).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CSSAnimationUpdate {
    pub elements: Vec<ElementCSSAnimationUpdate>,
    /// The transition half (CSSAnimationUpdate's new / cancelled
    /// transitions), per element whose before-change and after-change
    /// styles differ or which left the document.
    pub transitions: Vec<ElementCSSTransitionUpdate>,
}

impl CSSAnimationUpdate {
    pub fn IsEmpty(&self) -> bool {
        self.elements.is_empty() && self.transitions.is_empty()
    }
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
    Transition { property_name: String, elapsed_time: f64 },
    /// AnimationEvent: the animation-name and elapsed time in seconds.
    Animation { animation_name: String, elapsed_time: f64 },
}

#[derive(Clone, Debug)]
pub enum CompositorPropertyCurve {
    Opacity(Vec<(f64, f32)>),
    Transform(CompositorTransformCurve),
}

// CompositorKeyframeTransform retains the computed lengths until the
// target's transform reference box is known (compositor_animations.cc:
// 895-906,1015-1021). cc only receives resolved gfx operations.
#[derive(Clone, Debug)]
enum KeyframeTransformOperation {
    Translate { x: Length, y: Length, z: f64 },
    Fixed(TransformOperation),
}

#[derive(Clone, Debug, Default)]
pub struct CompositorTransformCurve {
    keyframes: Vec<(f64, Vec<KeyframeTransformOperation>)>,
    depends_on_width: bool,
    depends_on_height: bool,
}

impl CompositorTransformCurve {
    // KeyframeEffect::UpdateBoxSizeAndCheckTransformAxisAlignment
    // (keyframe_effect.cc:615-656). Only a change on a dependent axis
    // requires a new compositor model. A missing box isn't a zero-size box.
    fn DependentBoxSize(&self, reference: Option<LayoutSize>) -> Option<LayoutSize> {
        Some(LayoutSize {
            width: if self.depends_on_width { reference?.width } else { 0.0 },
            height: if self.depends_on_height { reference?.height } else { 0.0 },
        })
    }

    // ToGfxTransformOperations (animation_translation_util.cc:41-72).
    pub fn Resolve(&self, size: LayoutSize) -> Vec<(f64, TransformOperations)> {
        self.keyframes.iter().map(|(offset, operations)| {
            let values = operations.iter().map(|operation| match operation {
                KeyframeTransformOperation::Translate { x, y, z } => TransformOperation::Translate {
                    x: FloatValueForLength(x, size.width as f32) as f64,
                    y: FloatValueForLength(y, size.height as f32) as f64,
                    z: *z,
                },
                KeyframeTransformOperation::Fixed(value) => value.clone(),
            }).collect();
            (*offset, values)
        }).collect()
    }
}

#[derive(Clone, Debug)]
pub struct CompositorAnimationCandidate {
    pub key: CSSAnimationKey,
    pub effect_id: u64,
    /// Changes whenever an installed compositor model must be replaced even
    /// though the CSS animation-list slot retained its source identity.
    pub generation: u64,
    pub timing: CSSAnimationTiming,
    pub local_time: f64,
    pub sample_time: Option<Instant>,
    pub curves: Vec<CompositorPropertyCurve>,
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
    InvalidatePaintBatch,
    CommitPaint,
    /// DocumentAnimations::UpdateAnimationTimingForAnimationFrame at a
    /// rendering opportunity, before requestAnimationFrame callbacks
    /// (PageAnimator::ServiceScriptedAnimations): the document timeline's
    /// clock takes `timeline_time` (the frame time as a DOMHighResTimeStamp,
    /// milliseconds since the time origin) and the script animations update
    /// their finished state and sample.
    UpdateAnimationTimingForAnimationFrame { timeline_time: f64 },
    /// PageAnimator::PostAnimate after the frame's callbacks.
    PostAnimate { next_frame_has_pending_raf: bool },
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

// CSS effects can be sampled without a Window observing their promises
// or playback events. Only a registered script consumer owns this queue.
#[derive(Default)]
pub(crate) struct ScriptAnimationSlot {
    // The zero-length build also eliminates the drop glue for script objects.
    state: [Option<Box<ScriptAnimations>>; WEB_ANIMATIONS_ENABLED as usize],
}

impl ScriptAnimationSlot {
    fn Get(&self) -> Option<&ScriptAnimations> {
        self.state.first()?.as_deref()
    }

    fn GetMut(&mut self) -> Option<&mut ScriptAnimations> {
        self.state.first_mut()?.as_deref_mut()
    }

    fn Notify(&mut self, notification: script_animation::ScriptAnimationNotification) {
        if let Some(script) = self.GetMut() {
            script.Notify(notification);
        }
    }
}

pub struct AnimationEngine {
    last_time: f64,
    last_begin_frame: Option<(u64, u64)>,
    last_frame_time: Option<Instant>,
    targeted_nodes: BTreeSet<u64>,
    targeted_batch_compatible: bool,
    /// The Web Animations API animations of the document timeline
    /// (`script_animation`).
    script: ScriptAnimationSlot,
    // Script animations use the same document clock and paint batching even
    // when the stylesheet supplies no animation or transition effects.
    css: style_values::css_module_storage!(Animations, CSSAnimationState),
}

#[derive(Default)]
struct CSSAnimationState {
    css_timeline_origin: Option<Instant>,
    css_time: f64,
    css_animations: BTreeMap<CSSAnimationKey, RetainedCSSAnimation>,
    published_property_flags: Vec<AnimationPropertyFlags>,
    /// Which CSS animation properties run on the compositor
    /// (`compositor_animations`).
    compositor: compositor_animations::CompositorAnimations,
    /// The CSS transitions of the document timeline (`css_transitions`).
    transitions: css_transitions::CSSTransitions,
    /// A BeginFrame opened the rendering update `css_time` belongs to and
    /// `RenderingUpdateFinished` has not closed it.
    in_rendering_update: bool,
    /// DocumentTimelineTiming's one-shot timer (WakeAfter) for the CSS
    /// animations: when the timeline must be serviced again although no
    /// frame was requested (compositor-driven or delayed animations).
    next_service: Option<Instant>,
    /// The document timeline's time (milliseconds since the time origin) of
    /// the CSS timeline's zero, learned at the first frame's
    /// UpdateAnimationTimingForAnimationFrame: CSSAnimation /
    /// CSSTransition start times are document timeline times.
    css_timeline_offset: Option<f64>,
}

struct RetainedCSSAnimation {
    effect_id: u64,
    compositor_generation: u64,
    definition: CSSAnimationDefinition,
    /// Animation::start_time_ on the CSS timeline (seconds); `None` while
    /// the play is pending (Animation::PlayInternal leaves the start time
    /// unresolved and the hold time set until PendingAnimations::Update
    /// resolves it at a frame's timeline time, animation.cc /
    /// pending_animations.cc).
    start_time: Option<f64>,
    hold_time: f64,
    last_sample: Vec<CSSDeclaration>,
    /// AnimationEventDelegate::previous_phase_ / previous_iteration_
    /// (css_animations.cc:3524-3597).
    previous_phase: Phase,
    previous_iteration: Option<f64>,
    compositor_driven: BTreeSet<String>,
    compositor_eligible: BTreeSet<String>,
    /// Compositor keyframe snapshot of `definition.keyframes`.
    compositor_curves: Option<Vec<CompositorPropertyCurve>>,
    /// The CSSAnimation's Animation state script sees
    /// (`css_animation_objects`).
    object: CSSAnimationObjectState,
}

impl RetainedCSSAnimation {
    /// Animation::CurrentTimeInternal on the CSS timeline at `now`: the
    /// hold time while paused or while the play is pending, else the
    /// timeline time since the start time.
    fn LocalTime(&self, now: f64) -> f64 {
        self.Playback().LocalTime(now)
    }
}

impl Default for AnimationEngine {
    fn default() -> Self {
        let mut engine = Self::WithoutScript();
        engine.EnableScriptAnimations();
        engine
    }
}

impl AnimationEngine {
    /// A Document starts without a Window. Attaching an animation host
    /// installs script state without disturbing already-running CSS effects.
    pub fn WithoutScript() -> Self {
        Self {
            last_time: 0.0,
            last_begin_frame: None,
            last_frame_time: None,
            targeted_nodes: BTreeSet::new(),
            targeted_batch_compatible: true,
            script: ScriptAnimationSlot::default(),
            css: Default::default(),
        }
    }
}

// All local documents share a compositor AnimationHost. Its keyframe
// models must not alias the first effect of another document. Keep the
// high bit reserved for CSS effects as distinct from script animations.
fn NextCSSEffectId() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1u64 << 63);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl AnimationEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn EnableScriptAnimations(&mut self) {
        if let Some(slot) = self.script.state.first_mut() {
            slot.get_or_insert_with(Box::default);
        }
    }

    pub fn HasScriptAnimations(&self) -> bool {
        WEB_ANIMATIONS_ENABLED && self.script.Get().is_some()
    }

    pub fn LastTime(&self) -> f64 {
        self.last_time
    }

    /// An SVG image reuses its isolated document while drawing at different
    /// container sizes (SVGImage::PaintRecordForCurrentFrame). A media rule
    /// can disappear and reappear during one frame. Sample newly selected
    /// effects from the resource's timeline origin so drawing a second use
    /// cannot restart the first one's animation.
    pub fn ApplyImageAnimationUpdate(&mut self, update: CSSAnimationUpdate) -> AnimationOutput {
        self.ApplyCSSAnimationUpdate(update, Some(0.0))
    }

    /// CSSAnimations::MaybeApplyPendingUpdate (css_animations.cc) for the
    /// elements of one style update's CSSAnimationUpdate: only those
    /// elements' animations are started, updated or cancelled.
    fn ApplyCSSAnimationUpdate(
        &mut self,
        update: CSSAnimationUpdate,
        start_time: Option<f64>,
    ) -> AnimationOutput {
        if self.css.is_empty() || update.IsEmpty() {
            return AnimationOutput::default();
        }
        let CSSAnimationUpdate {
            elements,
            transitions,
        } = update;
        let mut output = AnimationOutput::default();
        if !elements.is_empty() {
            let affected = elements
                .iter()
                .map(|element| element.node_id)
                .collect::<BTreeSet<_>>();
            let definitions = elements
                .into_iter()
                .flat_map(|element| element.animations)
                .collect::<Vec<_>>();
            output.Merge(self.UpdateCSSAnimations(definitions, Some(&affected), start_time));
        }
        if !transitions.is_empty() {
            // MaybeApplyPendingUpdate's transition half: cancelled and new
            // CSSTransitions, then their first sample on the document
            // timeline (Animation::Update(kTimingUpdateOnDemand)).
            let mut transition_output = AnimationOutput::default();
            let css = self.css.first_mut().unwrap();
            let timeline_time = css.CSSTimelineTime();
            css.transitions.ApplyUpdate(
                transitions,
                css.css_time,
                css.in_rendering_update,
                &mut self.script,
                timeline_time,
                &mut transition_output,
            );
            if css.transitions.Sample(
                css.css_time,
                &mut self.script,
                timeline_time,
                &mut transition_output,
            ) {
                transition_output
                    .effects
                    .push(AnimationEffect::RequestBeginFrame);
            }
            self.RecordTransitionSamples(&mut transition_output);
            output.Merge(transition_output);
        }
        // A CSSAnimation / CSSTransition the update cancelled settles its
        // promises and dispatches its cancel event with the next frame's
        // animation events (a style update outside a frame has no other
        // frame to wait for).
        if self.script.Get().is_some_and(ScriptAnimations::HasNotifications) {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }

    /// The paint-property classification of a transition sample batch, as
    /// CSS animation samples have (`RecordTargetedProperties`).
    fn RecordTransitionSamples(&mut self, output: &mut AnimationOutput) {
        let samples = output
            .document
            .iter()
            .filter_map(|mutation| match mutation {
                DocumentMutation::ApplyStyleBatch(samples) => Some(samples.as_slice()),
                _ => None,
            })
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        self.RecordTargetedProperties(&samples, output);
    }

    /// Start, update and cancel CSS animations to match `definitions`.
    /// `affected` names the elements the definitions are complete for; an
    /// animation of another element is left as it is. `None` means the
    /// definitions are the whole document's.
    fn UpdateCSSAnimations(
        &mut self,
        definitions: Vec<CSSAnimationDefinition>,
        affected: Option<&BTreeSet<u64>>,
        start_time: Option<f64>,
    ) -> AnimationOutput {
        let Some(css) = self.css.first_mut() else {
            return AnimationOutput::default();
        };
        let mut trace = browser_tracing::span("animation", "Animation.SynchronizeCSSAnimations");
        trace.set("existing", css.css_animations.len() as f64);
        trace.set("incoming", definitions.len() as f64);
        trace.set(
            "affected_elements",
            affected.map_or(-1.0, |nodes| nodes.len() as f64),
        );
        let mut incoming = definitions
            .into_iter()
            .map(|definition| (definition.key, definition))
            .collect::<BTreeMap<_, _>>();
        let removed = css
            .css_animations
            .keys()
            .filter(|key| {
                affected.is_none_or(|nodes| nodes.contains(&key.node_id))
                    && !incoming.contains_key(key)
            })
            .copied()
            .collect::<Vec<_>>();
        trace.set("removed", removed.len() as f64);
        let mut output = AnimationOutput::default();
        let timeline_time = css.CSSTimelineTime();
        for key in removed {
            if let Some(mut effect) = css.css_animations.remove(&key) {
                // Animation::cancel (CSSAnimations::MaybeApplyPendingUpdate's
                // cancelled animations): the CSSAnimation's finished promise
                // rejects and its cancel event queues.
                let pending = effect.Playback().Pending();
                effect
                    .object
                    .Cancel(&mut self.script, effect.effect_id, pending, timeline_time);
                // Animation::cancel -> AnimationEventDelegate::OnEventCondition
                // with kPhaseNone: animationcancel unless it had finished.
                let local_time = effect.LocalTime(css.css_time);
                OnAnimationEventCondition(&mut effect, Phase::None, None, local_time, &mut output.events);
                if !effect.last_sample.is_empty() {
                    output.document.push(DocumentMutation::ApplyStyleBatch(vec![
                        AnimationStyleSample {
                            node_id: key.node_id,
                            effect_id: effect.effect_id,
                            cascade_origin: AnimationCascadeOrigin::Animation,
                            declarations: Vec::new(),
                        },
                    ]));
                }
            }
        }
        let mut retained = 0usize;
        let mut timing_changed = 0usize;
        let mut timing_change_mask = 0u32;
        let mut replaced = 0usize;
        for (key, definition) in incoming.iter_mut() {
            let replacing = css.css_animations.contains_key(key);
            if let Some(current) = css.css_animations.get_mut(key) {
                if current.definition.name == definition.name
                    && current.definition.keyframes == definition.keyframes
                {
                    retained += 1;
                    let was_paused = current.definition.timing.play_state == CSSPlayState::Paused;
                    let is_paused = definition.timing.play_state == CSSPlayState::Paused;
                    // CSSAnimation::ignore_css_play_state_ (css_animation.h):
                    // after script's play() / pause() the
                    // animation-play-state no longer drives the animation,
                    // nor does it revive one script cancelled.
                    let follows_css_play_state = current.object.play_state_override.is_none()
                        && !current.object.cancelled;
                    if was_paused != is_paused && follows_css_play_state {
                        if is_paused {
                            // Animation::pause: the hold time is the current
                            // time (the hold time itself while the play was
                            // still pending).
                            current.hold_time = current.LocalTime(css.css_time).max(0.0);
                            current.start_time = None;
                        } else {
                            // Animation::play from paused: pending again; the
                            // start time is the ready time minus the hold time
                            // (Animation::CommitPendingPlay), now when this
                            // style update runs in a rendering update, else at
                            // the next frame (ResolvePendingCSSAnimationStartTimes).
                            current.start_time = css
                                .in_rendering_update
                                .then(|| css.css_time - current.hold_time);
                        }
                    }
                    if !SameAnimationTiming(&current.definition.timing, &definition.timing) {
                        timing_changed += 1;
                        let difference = AnimationTimingDifferenceMask(
                            &current.definition.timing,
                            &definition.timing,
                        );
                        timing_change_mask |= difference;
                        browser_tracing::instant(
                            "animation",
                            "Animation.CSSAnimationTimingChanged",
                            &[
                                ("node_id", key.node_id as f64),
                                ("list_index", key.list_index as f64),
                                ("difference_mask", difference as f64),
                                (
                                    "old_play_state",
                                    (current.definition.timing.play_state == CSSPlayState::Paused)
                                        as u8 as f64,
                                ),
                                (
                                    "new_play_state",
                                    (definition.timing.play_state == CSSPlayState::Paused) as u8
                                        as f64,
                                ),
                                (
                                    "compositor_owned_properties",
                                    current.compositor_driven.len() as f64,
                                ),
                                (
                                    "compositor_curve_count",
                                    current
                                        .compositor_curves
                                        .as_ref()
                                        .map_or(0, |curves| curves.len())
                                        as f64,
                                ),
                                ("generation", current.compositor_generation as f64),
                            ],
                        );
                        // Chromium updates the existing KeyframeModel when CSS
                        // timing changes. Rechrom replaces that model through
                        // the same stable animation identity and retained
                        // property-tree element. Ownership stays on the
                        // compositor so pause/resume cannot create a one-frame
                        // document-sequence fallback.
                        current.compositor_generation =
                            current.compositor_generation.wrapping_add(1).max(1);
                    }
                    current.definition = definition.clone();
                    continue;
                }
            }
            replaced += usize::from(replacing);
            // A different animation at this list position: the old
            // CSSAnimation is cancelled (CancelAnimation in
            // CalculateAnimationUpdate) and its effect leaves the cascade.
            if let Some(mut old) = css.css_animations.remove(key) {
                let pending = old.Playback().Pending();
                old.object
                    .Cancel(&mut self.script, old.effect_id, pending, timeline_time);
                let local_time = old.LocalTime(css.css_time);
                OnAnimationEventCondition(&mut old, Phase::None, None, local_time, &mut output.events);
                if !old.last_sample.is_empty() {
                    output.document.push(DocumentMutation::ApplyStyleBatch(vec![
                        AnimationStyleSample {
                            node_id: key.node_id,
                            effect_id: old.effect_id,
                            cascade_origin: AnimationCascadeOrigin::Animation,
                            declarations: Vec::new(),
                        },
                    ]));
                }
            }
            let effect_id = NextCSSEffectId();
            // cpp: third_party/blink/renderer/core/animation/keyframe_effect_model.cc
            //      KeyframeEffectModelBase::SnapshotAllCompositorKeyframesIfNecessary
            // The compositor keyframe values are snapshotted once per keyframe
            // model; a retained animation (equal keyframes) keeps them.
            let compositor_curves = CompositorCurves(definition);
            browser_tracing::instant(
                "animation",
                "Animation.CSSAnimationPlayed",
                &[
                    ("node_id", key.node_id as f64),
                    ("list_index", key.list_index as f64),
                    ("timeline_time", css.css_time),
                    ("start_pending", start_time.is_none() as u8 as f64),
                    ("duration", definition.timing.duration),
                    ("delay", definition.timing.delay),
                ],
            );
            css.css_animations.insert(
                *key,
                RetainedCSSAnimation {
                    effect_id,
                    compositor_generation: 1,
                    definition: definition.clone(),
                    start_time,
                    hold_time: 0.0,
                    last_sample: Vec::new(),
                    previous_phase: Phase::None,
                    previous_iteration: None,
                    compositor_driven: BTreeSet::new(),
                    compositor_eligible: compositor_curves
                        .iter()
                        .flatten()
                        .map(|curve| match curve {
                            CompositorPropertyCurve::Transform(_) => "transform".to_owned(),
                            CompositorPropertyCurve::Opacity(_) => "opacity".to_owned(),
                        })
                        .collect(),
                    compositor_curves,
                    object: CSSAnimationObjectState::default(),
                },
            );
        }
        trace.set("retained", retained as f64);
        trace.set("timing_changed", timing_changed as f64);
        trace.set("timing_change_mask", timing_change_mask as f64);
        trace.set("replaced", replaced as f64);
        trace.set(
            "compositor_owned",
            css.css_animations
                .values()
                .map(|effect| effect.compositor_driven.len())
                .sum::<usize>() as f64,
        );
        let mut flags = BTreeMap::<u64, (bool, bool)>::new();
        for effect in css.css_animations.values() {
            for declaration in effect
                .definition
                .keyframes
                .iter()
                .flat_map(|keyframe| &keyframe.declarations)
            {
                let entry = flags.entry(effect.definition.key.node_id).or_default();
                match declaration.property.as_str() {
                    "transform" => entry.0 = true,
                    "opacity" => entry.1 = true,
                    _ => {}
                }
            }
        }
        let flags = flags
            .into_iter()
            .filter_map(|(node_id, (transform, opacity))| {
                (transform || opacity).then_some(AnimationPropertyFlags {
                    node_id,
                    transform,
                    opacity,
                })
            })
            .collect::<Vec<_>>();
        if flags != css.published_property_flags {
            css.published_property_flags = flags.clone();
            output
                .document
                .push(DocumentMutation::SetPropertyFlags(flags));
        }
        output.Merge(self.SampleCSSAnimations());
        output
    }

    pub fn CompositorCandidates(&self) -> Vec<CompositorAnimationCandidate> {
        let Some(css) = self.css.first() else {
            return Vec::new();
        };
        css.css_animations
            .values()
            .filter_map(|effect| {
                // An idle (script-cancelled) CSSAnimation has no effect.
                if effect.object.cancelled {
                    return None;
                }
                let curves = effect.compositor_curves.clone()?;
                let local_time = effect.LocalTime(css.css_time);
                // A running animation whose play is still pending has no
                // start time to hand the compositor: cc resolves it at its
                // first tick (KeyframeModel STARTING without a start time,
                // as Animation::StartAnimationOnCompositor passes no start
                // time for a pending animation).
                let pending = effect.Playback().Pending();
                // The play state the animation runs with: animation-play-
                // state, or script's after play() / pause().
                let mut timing = effect.definition.timing.clone();
                timing.play_state = if effect.IsPaused() {
                    CSSPlayState::Paused
                } else {
                    CSSPlayState::Running
                };
                Some(CompositorAnimationCandidate {
                    key: effect.definition.key,
                    effect_id: effect.effect_id,
                    generation: effect.compositor_generation,
                    timing,
                    local_time,
                    sample_time: if pending { None } else { self.last_frame_time },
                    curves,
                })
            })
            .collect()
    }

    pub fn SetCompositorDriven(
        &mut self,
        key: CSSAnimationKey,
        properties: impl IntoIterator<Item = String>,
    ) {
        let Some(css) = self.css.first_mut() else {
            return;
        };
        if let Some(effect) = css.css_animations.get_mut(&key) {
            effect.compositor_driven.extend(properties);
        }
    }

    /// PendingAnimations::Update -> Animation::NotifyReady(ready_time) ->
    /// CommitPendingPlay (animation.cc): each running CSS animation whose
    /// play is pending takes the start time `css_time - hold_time`.
    fn ResolvePendingCSSAnimationStartTimes(&mut self) {
        let Some(css) = self.css.first_mut() else {
            return;
        };
        let now = css.css_time;
        for effect in css.css_animations.values_mut() {
            if !effect.Playback().Pending() {
                continue;
            }
            let start_time = now - effect.hold_time;
            effect.start_time = Some(start_time);
            // CommitPendingPlay resolves the CSSAnimation's ready promise.
            effect.object.ResolveReady(&mut self.script, effect.effect_id);
            browser_tracing::instant(
                "animation",
                "Animation.CSSAnimationStartTimeResolved",
                &[
                    ("node_id", effect.definition.key.node_id as f64),
                    ("list_index", effect.definition.key.list_index as f64),
                    ("timeline_time", now),
                    ("start_time", start_time),
                    ("duration", effect.definition.timing.duration),
                ],
            );
        }
    }

    fn SampleCSSAnimations(&mut self) -> AnimationOutput {
        let Some(css) = self.css.first_mut() else {
            return AnimationOutput::default();
        };
        let mut output = AnimationOutput::default();
        let mut active = false;
        let mut time_to_next_effect: Option<f64> = None;
        let mut changed_samples = Vec::new();
        let timeline_time = css.CSSTimelineTime();
        for effect in css.css_animations.values_mut() {
            if effect.object.cancelled {
                // An idle (script-cancelled) CSSAnimation: no effect, no
                // events (its cancel already reached the event delegate).
                if !effect.last_sample.is_empty() {
                    effect.last_sample.clear();
                    let sample = AnimationStyleSample {
                        node_id: effect.definition.key.node_id,
                        effect_id: effect.effect_id,
                        cascade_origin: AnimationCascadeOrigin::Animation,
                        declarations: Vec::new(),
                    };
                    changed_samples.push(sample.clone());
                    output
                        .document
                        .push(DocumentMutation::ApplyStyleBatch(vec![sample]));
                }
                continue;
            }
            let local_time = effect.LocalTime(css.css_time);
            // The timeline update's event conditions
            // (AnimationEffect::UpdateInheritedTime -> EventDelegate::
            // OnEventCondition).
            let (phase, iteration) = AnimationPhaseAndIteration(&effect.definition.timing, local_time);
            OnAnimationEventCondition(effect, phase, iteration, local_time, &mut output.events);
            // Animation::Update -> UpdateFinishedState for the
            // CSSAnimation (animation.cc:2029-2133): its finished promise
            // and finish event.
            let finished = effect.Playback().Finished(css.css_time);
            effect.object.UpdateFinishedState(
                &mut self.script,
                effect.effect_id,
                finished,
                Some(local_time * 1000.0),
                timeline_time,
            );
            let mut sample = SampleCSSAnimation(effect, local_time, &mut output.unsupported);
            // A compositor-owned property keeps the computed-style value from
            // the handoff commit. Chromium stops main-thread interpolation;
            // it does not remove the animation-origin declaration or the
            // active-animation bit which owns the paint property node. Keep
            // that base value stable while continuing to sample any sibling
            // properties which remain on the document sequence.
            for declaration in &mut sample.declarations {
                if effect.compositor_driven.contains(&declaration.property) {
                    if let Some(retained) = effect
                        .last_sample
                        .iter()
                        .find(|retained| retained.property == declaration.property)
                    {
                        *declaration = retained.clone();
                    }
                }
            }
            let has_main_thread_property = sample
                .declarations
                .iter()
                .any(|declaration| !effect.compositor_driven.contains(&declaration.property));
            active |= sample.active && !effect.IsPaused() && has_main_thread_property;
            // DocumentTimeline::ScheduleNextService's per-animation
            // Animation::TimeToEffectChange: an animation whose properties
            // all run on the compositor still needs the main thread at its
            // next phase or iteration change, to queue its events and drop
            // its effect.
            if let Some(time) = TimeToEffectChange(effect, phase, local_time, !has_main_thread_property)
            {
                time_to_next_effect =
                    Some(time_to_next_effect.map_or(time, |next: f64| next.min(time)));
            }
            if sample.declarations != effect.last_sample {
                effect.last_sample = sample.declarations.clone();
                let sample = AnimationStyleSample {
                    node_id: effect.definition.key.node_id,
                    effect_id: effect.effect_id,
                    cascade_origin: AnimationCascadeOrigin::Animation,
                    declarations: sample.declarations,
                };
                changed_samples.push(sample.clone());
                output
                    .document
                    .push(DocumentMutation::ApplyStyleBatch(vec![sample]));
            }
        }
        // DocumentTimeline::ScheduleNextService (document_timeline.cc:
        // 111-135): an effect change closer than kMinimumDelay services on
        // the next frame, a later one wakes the timeline kMinimumDelay
        // before it (DocumentTimelineTiming::WakeAfter).
        css.next_service = None;
        if let Some(delay) = time_to_next_effect {
            if delay < DOCUMENT_TIMELINE_MINIMUM_DELAY {
                active = true;
            } else if let Some(frame_time) = self.last_frame_time {
                // `css_time` is the timeline time of the last frame.
                css.next_service = Some(
                    frame_time
                        + std::time::Duration::from_secs_f64(
                            delay - DOCUMENT_TIMELINE_MINIMUM_DELAY,
                        ),
                );
            } else {
                active = true;
            }
            browser_tracing::instant(
                "animation",
                "Animation.ScheduleNextService",
                &[
                    ("timeline_time", css.css_time),
                    ("time_to_next_effect", delay),
                    ("next_frame", (delay < DOCUMENT_TIMELINE_MINIMUM_DELAY) as u8 as f64),
                ],
            );
        }
        self.RecordTargetedProperties(&changed_samples, &mut output);
        if active {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }

    /// DocumentTimelineTiming's timer: the time the document timeline asked
    /// to be serviced again (`ScheduleNextService`'s WakeAfter), if any.
    /// The embedding wakes its event loop then and calls
    /// [`Self::TakeDueService`].
    pub fn NextServiceDeadline(&self) -> Option<Instant> {
        self.css.first().and_then(|css| css.next_service)
    }

    /// DocumentTimelineTiming::TimerFired -> ScheduleServiceOnNextFrame:
    /// when the wake time is due at `now`, it is consumed and the caller
    /// schedules the next animation frame.
    pub fn TakeDueService(&mut self, now: Instant) -> bool {
        let Some(css) = self.css.first_mut() else {
            return false;
        };
        if css.next_service.is_some_and(|deadline| deadline <= now) {
            css.next_service = None;
            return true;
        }
        false
    }

    /// Blink keeps transform/opacity animation samples on the paint-property
    /// update path. CSS animations produced by this engine must use the same
    /// classification as externally supplied animation ticks; otherwise the
    /// identical declarations fall back to a full document paint walk.
    fn RecordTargetedProperties(
        &mut self,
        samples: &[AnimationStyleSample],
        output: &mut AnimationOutput,
    ) {
        if samples.is_empty() {
            return;
        }
        let targeted = samples.iter().all(|sample| {
            sample.declarations.iter().all(|declaration| {
                matches!(
                    declaration.property.as_str(),
                    "opacity" | "transform" | "transform-origin"
                )
            })
        }) && self.targeted_batch_compatible;

        if targeted {
            self.targeted_nodes
                .extend(samples.iter().map(|sample| sample.node_id));
        } else {
            self.targeted_nodes.clear();
            self.targeted_batch_compatible = false;
        }
        output.paint.push(PaintMutation::SetTargetedProperties {
            node_ids: self.targeted_nodes.iter().copied().collect(),
        });
    }

    pub fn ApplyMutation(
        &mut self,
        mutation: AnimationMutation,
    ) -> Result<AnimationOutput, AnimationError> {
        match mutation {
            AnimationMutation::BeginFrame {
                source_id,
                begin_frame_sequence,
                frame_time,
            } => {
                if self
                    .last_begin_frame
                    .is_some_and(|(last_source, last_sequence)| {
                        last_source == source_id && begin_frame_sequence < last_sequence
                    })
                    || self
                        .last_frame_time
                        .is_some_and(|last_time| frame_time < last_time)
                {
                    return Err(AnimationError::OutOfOrderFrame);
                }
                self.last_begin_frame = Some((source_id, begin_frame_sequence));
                self.last_frame_time = Some(frame_time);
                let Some(css) = self.css.first_mut() else {
                    return Ok(AnimationOutput::default());
                };
                let origin = *css.css_timeline_origin.get_or_insert(frame_time);
                css.css_time = frame_time.saturating_duration_since(origin).as_secs_f64();
                css.in_rendering_update = true;
                // PendingAnimations::Update for the CSS animations a style
                // update between frames played: they start at this frame's
                // timeline time, before the frame samples them.
                self.ResolvePendingCSSAnimationStartTimes();
                let mut output = self.SampleCSSAnimations();
                // The CSS transitions of the same document timeline update;
                // those a style update between frames played start with
                // this frame (pending_animations.cc).
                let css = self.css.first_mut().unwrap();
                css.transitions
                    .ResolvePendingStartTimes(css.css_time, &mut self.script);
                let mut transition_output = AnimationOutput::default();
                let timeline_time = css.CSSTimelineTime();
                if css.transitions.Sample(
                    css.css_time,
                    &mut self.script,
                    timeline_time,
                    &mut transition_output,
                ) {
                    transition_output
                        .effects
                        .push(AnimationEffect::RequestBeginFrame);
                }
                self.RecordTransitionSamples(&mut transition_output);
                output.Merge(transition_output);
                Ok(output)
            }
            AnimationMutation::Tick(tick) => self.ApplyTick(tick),
            AnimationMutation::ApplyCSSAnimationUpdate(update) => {
                // PendingAnimations::Update starts a newly played CSS animation
                // at this frame's time. Between frames leave its play pending
                // until ResolvePendingCSSAnimationStartTimes at the next frame.
                let start_time = self.css.first().and_then(|css| {
                    css.in_rendering_update.then_some(css.css_time)
                });
                Ok(self.ApplyCSSAnimationUpdate(update, start_time))
            }
            AnimationMutation::InvalidatePaintBatch => {
                self.targeted_nodes.clear();
                self.targeted_batch_compatible = false;
                Ok(AnimationOutput {
                    paint: vec![PaintMutation::SetTargetedProperties {
                        node_ids: Vec::new(),
                    }],
                    ..Default::default()
                })
            }
            AnimationMutation::CommitPaint => {
                self.targeted_nodes.clear();
                self.targeted_batch_compatible = true;
                Ok(AnimationOutput {
                    paint: vec![PaintMutation::Commit],
                    ..Default::default()
                })
            }
            // The shared mutation dispatcher also serves CSS-only builds.
            // Keep script sampling unreachable even across codegen units.
            AnimationMutation::UpdateAnimationTimingForAnimationFrame { .. }
            | AnimationMutation::PostAnimate { .. }
            | AnimationMutation::UpdatePendingAnimations if !WEB_ANIMATIONS_ENABLED => {
                Ok(AnimationOutput::default())
            }
            AnimationMutation::UpdateAnimationTimingForAnimationFrame { timeline_time } => {
                if !timeline_time.is_finite() {
                    return Err(AnimationError::InvalidTime);
                }
                let _trace = browser_tracing::span(
                    "animation",
                    "Animation.UpdateAnimationTimingForAnimationFrame",
                );
                // The CSS timeline counts from the first frame; this frame's
                // BeginFrame set `css_time` to the same frame time.
                if let Some(css) = self.css.first_mut().filter(|css| css.css_timeline_origin.is_some()) {
                    let css_time = css.css_time;
                    css.css_timeline_offset
                        .get_or_insert(timeline_time - css_time * 1000.0);
                }
                let Some(script) = self.script.GetMut() else {
                    return Ok(AnimationOutput::default());
                };
                script.UpdateTime(timeline_time);
                script.UpdateAnimationTimingForAnimationFrame();
                Ok(self.ScriptOutput())
            }
            AnimationMutation::PostAnimate {
                next_frame_has_pending_raf,
            } => {
                if let Some(script) = self.script.GetMut() {
                    script.PostAnimate(next_frame_has_pending_raf);
                }
                Ok(AnimationOutput::default())
            }
            AnimationMutation::UpdatePendingAnimations => {
                let Some(script) = self.script.GetMut() else {
                    return Ok(AnimationOutput::default());
                };
                script.UpdatePendingAnimations();
                Ok(self.ScriptOutput())
            }
            AnimationMutation::RenderingUpdateFinished => {
                if let Some(css) = self.css.first_mut() {
                    css.in_rendering_update = false;
                }
                Ok(AnimationOutput::default())
            }
        }
    }

    /// Run one script (Web Animations API) operation on the document's
    /// script animations at `now` (milliseconds since the time origin; the
    /// animation clock follows it when it may update dynamically). The
    /// returned output carries the changed samples for the Animation
    /// cascade bucket; the notifications stay queued for
    /// [`ScriptAnimations::TakeNotifications`].
    pub fn RunScriptAnimations(
        &mut self,
        now: f64,
        operation: &mut dyn FnMut(&mut ScriptAnimations),
    ) -> AnimationOutput {
        let Some(script) = self.script.GetMut() else {
            return AnimationOutput::default();
        };
        if now.is_finite() {
            script.UpdateDynamicTime(now);
        }
        operation(script);
        self.ScriptOutput()
    }

    /// The document's script animations, for reads after HasScriptAnimations().
    pub fn ScriptAnimations(&self) -> &ScriptAnimations {
        self.script.Get().expect("script animations enabled")
    }

    /// The script animations' queued samples as an output, with a frame
    /// request while one of them needs servicing.
    fn ScriptOutput(&mut self) -> AnimationOutput {
        let script = self.script.GetMut().expect("script animations enabled");
        let needs_frame = script.NeedsAnimationFrame();
        let samples = script.TakeSamples();
        let mut output = AnimationOutput::default();
        if !samples.is_empty() {
            output
                .document
                .push(DocumentMutation::ApplyStyleBatch(samples.clone()));
            self.RecordTargetedProperties(&samples, &mut output);
        }
        if needs_frame {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }

    fn ApplyTick(&mut self, tick: AnimationTick) -> Result<AnimationOutput, AnimationError> {
        if !tick.monotonic_time.is_finite() || tick.monotonic_time < self.last_time {
            return Err(AnimationError::InvalidTime);
        }
        if tick.begin_frame_source_id != 0 && tick.begin_frame_sequence != 0 {
            if self
                .last_begin_frame
                .is_some_and(|(last_source, last_sequence)| {
                    last_source == tick.begin_frame_source_id
                        && tick.begin_frame_sequence < last_sequence
                })
            {
                return Err(AnimationError::OutOfOrderFrame);
            }
            self.last_begin_frame = Some((tick.begin_frame_source_id, tick.begin_frame_sequence));
        }
        self.last_time = tick.monotonic_time;

        let mut output = AnimationOutput::default();
        if !tick.samples.is_empty() {
            output
                .document
                .push(DocumentMutation::ApplyStyleBatch(tick.samples.clone()));
            self.RecordTargetedProperties(&tick.samples, &mut output);
        }
        if tick.has_active_animations {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        Ok(output)
    }
}

impl AnimationOutput {
    fn Merge(&mut self, mut other: Self) {
        self.document.append(&mut other.document);
        self.paint.append(&mut other.paint);
        self.effects.append(&mut other.effects);
        self.unsupported.append(&mut other.unsupported);
        self.events.append(&mut other.events);
    }
}

struct CSSSample {
    declarations: Vec<CSSDeclaration>,
    active: bool,
}

/// The CSS animation's active duration (Timing::CalculateNormalizedTiming:
/// iteration duration times iteration count).
fn ActiveDuration(timing: &CSSAnimationTiming) -> f64 {
    let duration = timing.duration.max(0.0);
    if duration == 0.0 {
        0.0
    } else {
        duration * timing.iterations.max(0.0)
    }
}

/// DocumentTimeline::kMinimumDelay (document_timeline.cc:68), in seconds.
const DOCUMENT_TIMELINE_MINIMUM_DELAY: f64 = 0.04;

/// Animation::TimeToEffectChange (animation.cc:3362-3385) over
/// KeyframeEffect::CalculateTimeToEffectChange (keyframe_effect.cc:811-870)
/// for a forwards-playing CSS animation in `phase` at `local_time`
/// (seconds). `None` while the start time is unresolved or the animation
/// is held (pending or paused), or when no later change exists. An
/// animation sampled on the main thread needs every frame while active.
/// Rechrom queues every animation event (no Document::HasListenerType), so
/// iteration events are always required (RequiresIterationEvents).
fn TimeToEffectChange(
    effect: &RetainedCSSAnimation,
    phase: Phase,
    local_time: f64,
    runs_on_compositor: bool,
) -> Option<f64> {
    let timing = &effect.definition.timing;
    if effect.start_time.is_none() || effect.IsPaused() || effect.object.cancelled {
        return None;
    }
    let start_delay = timing.delay;
    let after_time = start_delay + ActiveDuration(timing);
    match phase {
        Phase::None => None,
        Phase::Before => Some((start_delay - local_time).max(0.0)),
        Phase::Active if !runs_on_compositor => Some(0.0),
        Phase::Active => {
            let time_to_end = after_time - local_time;
            let duration = timing.duration.max(0.0);
            let time_to_next_iteration = if duration > 0.0 {
                duration - (local_time - start_delay).max(0.0).rem_euclid(duration)
            } else {
                f64::INFINITY
            };
            Some(time_to_end.min(time_to_next_iteration).max(0.0))
        }
        // No end delay for CSS animations: the after phase needs no tick.
        Phase::After => None,
    }
}

/// TimingCalculations::CalculatePhase and CalculateCurrentIteration
/// (timing_calculations.h) at `local_time` (seconds): the iteration is
/// null before the active interval without a backwards fill and after it
/// without a forwards fill.
fn AnimationPhaseAndIteration(timing: &CSSAnimationTiming, local_time: f64) -> (Phase, Option<f64>) {
    let active_duration = ActiveDuration(timing);
    let phase = CalculatePhase(local_time, timing.delay, active_duration);
    let duration = timing.duration.max(0.0);
    let iteration = match phase {
        Phase::Before => matches!(timing.fill, CSSFillMode::Backwards | CSSFillMode::Both)
            .then_some(0.0),
        Phase::Active => Some(if duration == 0.0 {
            0.0
        } else {
            ((local_time - timing.delay) / duration).floor().max(0.0)
        }),
        Phase::After => matches!(timing.fill, CSSFillMode::Forwards | CSSFillMode::Both).then(|| {
            if timing.iterations.is_infinite() {
                0.0
            } else {
                (timing.iterations.ceil().max(1.0) - 1.0).max(0.0)
            }
        }),
        Phase::None => None,
    };
    (phase, iteration)
}

/// CSSAnimations::AnimationEventDelegate::OnEventCondition
/// (css_animations.cc:3524-3597) with IntervalStart / IntervalEnd /
/// IterationElapsedTime (css_animations.cc:730-762). Rechrom has no
/// Document::HasListenerType: every event is queued. The animationcancel
/// elapsed time is the active time at the cancel (AnimationEffect::
/// GetCancelTime).
fn OnAnimationEventCondition(
    effect: &mut RetainedCSSAnimation,
    current_phase: Phase,
    current_iteration: Option<f64>,
    local_time: f64,
    events: &mut Vec<CSSAnimationEvent>,
) {
    let timing = &effect.definition.timing;
    let active_duration = ActiveDuration(timing);
    let previous_phase = effect.previous_phase;
    let node_id = effect.definition.key.node_id;
    let name = &effect.definition.name;
    let mut dispatch = |event_type: &'static str, elapsed_time: f64| {
        browser_tracing::instant(
            "animation",
            "Animation.CSSAnimationEventQueued",
            &[
                ("node_id", node_id as f64),
                ("end", (event_type == "animationend") as u8 as f64),
                ("start", (event_type == "animationstart") as u8 as f64),
                ("local_time", local_time),
                ("elapsed_time", elapsed_time),
            ],
        );
        events.push(CSSAnimationEvent {
            node_id,
            event_type,
            detail: CSSAnimationEventDetail::Animation {
                animation_name: name.clone(),
                elapsed_time,
            },
        });
    };
    let interval_start = {
        let start_delay = if timing.delay != 0.0 { -timing.delay } else { 0.0 };
        start_delay.min(active_duration).max(0.0)
    };
    let interval_end = {
        let target_effect_end = (timing.delay + active_duration).max(0.0);
        (target_effect_end - timing.delay).min(active_duration).max(0.0)
    };
    let phase_change = previous_phase != current_phase;
    let was_idle_or_before = matches!(previous_phase, Phase::None | Phase::Before);
    let is_active_or_after = matches!(current_phase, Phase::Active | Phase::After);
    let is_active_or_before = matches!(current_phase, Phase::Active | Phase::Before);
    let was_after = previous_phase == Phase::After;
    if phase_change && ((was_idle_or_before && is_active_or_after) || (was_after && is_active_or_before)) {
        dispatch(
            "animationstart",
            if was_after { interval_end } else { interval_start },
        );
    }
    let was_active_or_after = matches!(previous_phase, Phase::Active | Phase::After);
    let is_after = current_phase == Phase::After;
    let is_before = current_phase == Phase::Before;
    if phase_change && (is_after || (was_active_or_after && is_before)) {
        dispatch(
            "animationend",
            if is_after { interval_end } else { interval_start },
        );
    }
    if phase_change && current_phase == Phase::None && previous_phase != Phase::After {
        let cancel_time = (local_time - timing.delay).clamp(0.0, active_duration.max(0.0));
        dispatch("animationcancel", cancel_time);
    }
    if !phase_change && current_phase == Phase::Active && effect.previous_iteration != current_iteration {
        if let (Some(previous), Some(current)) = (effect.previous_iteration, current_iteration) {
            // IterationElapsedTime: the boundary between the two iterations.
            let boundary = if previous > current { current + 1.0 } else { current };
            dispatch("animationiteration", timing.duration.max(0.0) * boundary);
        }
    }
    effect.previous_iteration = current_iteration;
    effect.previous_phase = current_phase;
}

fn ApplyEasing(function: &CSSTimingFunction, value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    match function {
        CSSTimingFunction::Linear => value,
        CSSTimingFunction::Steps {
            count,
            jump_at_start,
        } => {
            let count = (*count).max(1) as f64;
            let step = (value * count).floor() + u8::from(*jump_at_start) as f64;
            (step / count).clamp(0.0, 1.0)
        }
        CSSTimingFunction::CubicBezier([x1, y1, x2, y2]) => {
            let curve = |t: f64, a: f64, b: f64| {
                3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
            };
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..24 {
                let middle = (low + high) * 0.5;
                if curve(middle, *x1, *x2) < value {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            curve((low + high) * 0.5, *y1, *y2)
        }
    }
}

fn DirectedProgress(progress: f64, iteration: u64, direction: CSSPlaybackDirection) -> f64 {
    let reverse = match direction {
        CSSPlaybackDirection::Normal => false,
        CSSPlaybackDirection::Reverse => true,
        CSSPlaybackDirection::Alternate => iteration % 2 == 1,
        CSSPlaybackDirection::AlternateReverse => iteration % 2 == 0,
    };
    if reverse {
        1.0 - progress
    } else {
        progress
    }
}

fn SampleCSSAnimation(
    effect: &RetainedCSSAnimation,
    local_time: f64,
    unsupported: &mut Vec<UnsupportedInterpolation>,
) -> CSSSample {
    let timing = &effect.definition.timing;
    let duration = timing.duration.max(0.0);
    let active_duration = if duration == 0.0 {
        0.0
    } else {
        duration * timing.iterations.max(0.0)
    };
    let active_time = local_time - timing.delay;
    let (progress, active) = if active_time < 0.0 {
        if matches!(timing.fill, CSSFillMode::Backwards | CSSFillMode::Both) {
            (Some(DirectedProgress(0.0, 0, timing.direction)), true)
        } else {
            (None, true)
        }
    } else if active_time < active_duration || active_duration.is_infinite() {
        if duration == 0.0 {
            (Some(DirectedProgress(1.0, 0, timing.direction)), false)
        } else {
            let overall = active_time / duration;
            let iteration = overall.floor().max(0.0) as u64;
            (
                Some(DirectedProgress(
                    overall.fract(),
                    iteration,
                    timing.direction,
                )),
                true,
            )
        }
    } else if matches!(timing.fill, CSSFillMode::Forwards | CSSFillMode::Both) {
        let final_iteration = timing.iterations.ceil().max(1.0) as u64 - 1;
        (
            Some(DirectedProgress(1.0, final_iteration, timing.direction)),
            false,
        )
    } else {
        (None, false)
    };
    let Some(progress) = progress else {
        return CSSSample {
            declarations: Vec::new(),
            active,
        };
    };
    let progress = ApplyEasing(&timing.easing, progress);
    CSSSample {
        declarations: SampleKeyframes(effect, progress, unsupported),
        active,
    }
}

fn SampleKeyframes(
    effect: &RetainedCSSAnimation,
    progress: f64,
    unsupported: &mut Vec<UnsupportedInterpolation>,
) -> Vec<CSSDeclaration> {
    let mut properties = BTreeSet::new();
    for frame in &effect.definition.keyframes {
        properties.extend(
            frame
                .declarations
                .iter()
                .map(|value| value.property.clone()),
        );
    }
    let mut result = Vec::new();
    for property in properties {
        let values = effect
            .definition
            .keyframes
            .iter()
            .filter_map(|frame| {
                frame
                    .declarations
                    .iter()
                    .rev()
                    .find(|value| value.property == property && !value.important)
                    .map(|value| (frame.offset, value.value.as_str()))
            })
            .collect::<Vec<_>>();
        if values.first().is_none_or(|value| value.0 > 0.0)
            || values.last().is_none_or(|value| value.0 < 1.0)
        {
            unsupported.push(UnsupportedInterpolation {
                node_id: effect.definition.key.node_id,
                effect_id: effect.effect_id,
                property,
            });
            continue;
        }
        let upper = values
            .iter()
            .position(|value| value.0 >= progress)
            .unwrap_or(values.len() - 1);
        let lower = upper.saturating_sub(1);
        let (start_offset, start) = values[lower];
        let (end_offset, end) = values[upper];
        let interval = if end_offset == start_offset {
            1.0
        } else {
            (progress - start_offset) / (end_offset - start_offset)
        };
        let interval = interval.clamp(0.0, 1.0);
        // A pair the interpolation types cannot merge (different keywords,
        // functions or unresolved var() references) is not dropped: Blink's
        // InvalidatableInterpolation falls back to a FlipPrimitiveInterpolation
        // (core/animation/invalidatable_interpolation.cc MaybeConvertPairwise
        // returning null; primitive_interpolation.h FlipPrimitiveInterpolation::
        // InterpolateValue: `fraction < 0.5 ? start : end`), as
        // CSSDefaultInterpolationType does for every non-interpolable value.
        let value = InterpolateValue(&property, start, end, interval)
            .unwrap_or_else(|| (if interval < 0.5 { start } else { end }).to_owned());
        result.push(CSSDeclaration {
            property,
            value,
            important: false,
        });
    }
    result
}

fn ParseNumber(value: &str) -> Option<f64> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
}

fn ParseLengthPx(value: &str) -> Option<f64> {
    let value = value.trim();
    if value == "0" {
        return Some(0.0);
    }
    ParseNumber(value.strip_suffix("px")?)
}

fn ParseAngleDegrees(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Some(value) = value.strip_suffix("deg") {
        ParseNumber(value)
    } else if let Some(value) = value.strip_suffix("turn") {
        Some(ParseNumber(value)? * 360.0)
    } else if value == "0" {
        Some(0.0)
    } else {
        None
    }
}

fn ParseTranslationLength(value: &str) -> Option<Length> {
    if let Some(percent) = value.strip_suffix('%') {
        return ParseNumber(percent).map(Length::Percent);
    }
    ParseLengthPx(value).map(Length::Fixed)
}

fn ParseTransformOperations(value: &str) -> Option<Vec<KeyframeTransformOperation>> {
    use KeyframeTransformOperation::{Fixed, Translate};
    let value = value.trim();
    if value == "none" {
        return Some(Vec::new());
    }
    let mut operations = Vec::new();
    let mut rest = value;
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let open = rest.find('(')?;
        let close = rest[open + 1..].find(')')? + open + 1;
        let name = rest[..open].trim();
        let arguments = rest[open + 1..close]
            .split(',')
            .flat_map(|part| part.split_ascii_whitespace())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let operation = match name {
            "translateY" if arguments.len() == 1 => Translate {
                x: Length::Fixed(0),
                y: ParseTranslationLength(arguments[0])?,
                z: 0.0,
            },
            "translateX" if arguments.len() == 1 => Translate {
                x: ParseTranslationLength(arguments[0])?,
                y: Length::Fixed(0),
                z: 0.0,
            },
            "translate" if (1..=2).contains(&arguments.len()) => Translate {
                x: ParseTranslationLength(arguments[0])?,
                y: ParseTranslationLength(arguments.get(1).copied().unwrap_or("0"))?,
                z: 0.0,
            },
            "translate3d" if arguments.len() == 3 => Translate {
                x: ParseTranslationLength(arguments[0])?,
                y: ParseTranslationLength(arguments[1])?,
                z: ParseLengthPx(arguments[2])?,
            },
            "scale" if (1..=2).contains(&arguments.len()) => {
                let x = ParseNumber(arguments[0])?;
                Fixed(TransformOperation::Scale {
                    x,
                    y: arguments.get(1).map_or(Some(x), |value| ParseNumber(value))?,
                    z: 1.0,
                })
            }
            "scaleX" if arguments.len() == 1 => Fixed(TransformOperation::Scale {
                x: ParseNumber(arguments[0])?,
                y: 1.0,
                z: 1.0,
            }),
            "scaleY" if arguments.len() == 1 => Fixed(TransformOperation::Scale {
                x: 1.0,
                y: ParseNumber(arguments[0])?,
                z: 1.0,
            }),
            "rotate" | "rotateZ" if arguments.len() == 1 => Fixed(TransformOperation::RotateZ {
                degrees: ParseAngleDegrees(arguments[0])?,
            }),
            _ => return None,
        };
        operations.push(operation);
        rest = &rest[close + 1..];
    }
    Some(operations)
}

fn CompatibleTransformKeyframes(values: &[(f64, TransformOperations)]) -> bool {
    if values.is_empty() {
        return false;
    }
    values
        .windows(2)
        .all(|pair| CanInterpolateTransformOperations(&pair[0].1, &pair[1].1))
}

fn TraceCompositorCurveRejection(
    definition: &CSSAnimationDefinition,
    reason: u8,
    property: u8,
    parsed_keyframes: usize,
    left_operations: usize,
    right_operations: usize,
) {
    browser_tracing::instant(
        "animation",
        "Animation.CompositorCurveRejected",
        &[
            ("node_id", definition.key.node_id as f64),
            ("list_index", definition.key.list_index as f64),
            ("reason", reason as f64),
            ("property", property as f64),
            ("source_keyframes", definition.keyframes.len() as f64),
            ("parsed_keyframes", parsed_keyframes as f64),
            ("left_operations", left_operations as f64),
            ("right_operations", right_operations as f64),
        ],
    );
}

fn CompositorCurves(definition: &CSSAnimationDefinition) -> Option<Vec<CompositorPropertyCurve>> {
    let mut properties = BTreeSet::new();
    for frame in &definition.keyframes {
        properties.extend(
            frame
                .declarations
                .iter()
                .map(|value| value.property.as_str()),
        );
    }
    if properties.is_empty() {
        TraceCompositorCurveRejection(definition, 1, 0, 0, 0, 0);
        return None;
    }
    if properties
        .iter()
        .any(|property| !matches!(*property, "opacity" | "transform"))
    {
        TraceCompositorCurveRejection(definition, 2, 0, 0, 0, 0);
        return None;
    }
    let mut curves = Vec::new();
    for property in properties {
        if property == "opacity" {
            let values = definition
                .keyframes
                .iter()
                .filter_map(|frame| {
                    frame
                        .declarations
                        .iter()
                        .rev()
                        .find(|value| value.property == property && !value.important)
                        .and_then(|value| value.value.parse::<f32>().ok())
                        .map(|value| (frame.offset, value))
                })
                .collect::<Vec<_>>();
            if values.first().is_none_or(|value| value.0 != 0.0)
                || values.last().is_none_or(|value| value.0 != 1.0)
            {
                TraceCompositorCurveRejection(definition, 3, 1, values.len(), 0, 0);
                return None;
            }
            curves.push(CompositorPropertyCurve::Opacity(values));
        } else {
            let mut curve = CompositorTransformCurve::default();
            for frame in &definition.keyframes {
                let Some(value) = frame.declarations.iter().rev()
                    .find(|value| value.property == property && !value.important)
                else {
                    continue;
                };
                // Never skip an unsupported intermediate transform and
                // silently interpolate across the missing keyframe.
                let Some(operations) = ParseTransformOperations(&value.value) else {
                    TraceCompositorCurveRejection(definition, 4, 2, curve.keyframes.len(), 0, 0);
                    return None;
                };
                for operation in &operations {
                    if let KeyframeTransformOperation::Translate { x, y, .. } = operation {
                        curve.depends_on_width |= x.MayHavePercentDependence();
                        curve.depends_on_height |= y.MayHavePercentDependence();
                    }
                }
                curve.keyframes.push((frame.offset, operations));
            }
            if curve.keyframes.first().is_none_or(|value| value.0 != 0.0)
                || curve.keyframes.last().is_none_or(|value| value.0 != 1.0)
            {
                TraceCompositorCurveRejection(definition, 4, 2, curve.keyframes.len(), 0, 0);
                return None;
            }
            // Compatibility depends on operation types alone.
            let values = curve.Resolve(LayoutSize::default());
            if !CompatibleTransformKeyframes(&values) {
                let incompatible = values
                    .windows(2)
                    .find(|pair| !CanInterpolateTransformOperations(&pair[0].1, &pair[1].1));
                let (left, right) =
                    incompatible.map_or((0, 0), |pair| (pair[0].1.len(), pair[1].1.len()));
                TraceCompositorCurveRejection(definition, 5, 2, values.len(), left, right);
                return None;
            }
            curves.push(CompositorPropertyCurve::Transform(curve));
        }
    }
    Some(curves)
}

/// The interpolation of one property's two values at `progress` through the
/// interpolation type CSSInterpolationTypesMap::Get selects for it
/// (core/animation/css_interpolation_types_map.cc): visibility
/// (CSSVisibilityInterpolationType), colours (CSSColorInterpolationType),
/// a transform list against `none` (CSSTransformInterpolationType's
/// identity-padded list) and the numeric template of the other types.
/// `None` when the pair has no smooth interpolation (MaybeMergeSingles
/// fails); the caller then flips at 0.5.
fn InterpolateValue(property: &str, start: &str, end: &str, progress: f64) -> Option<String> {
    let (start, end) = (start.trim(), end.trim());
    if start == end {
        return Some(start.to_owned());
    }
    match property {
        "visibility" => return InterpolateVisibility(start, end, progress),
        "transform" if start == "none" || end == "none" => {
            let (identity, other) = if start == "none" {
                (IdentityTransformList(end)?, end)
            } else {
                (IdentityTransformList(start)?, start)
            };
            return if start == "none" {
                InterpolateCSSValue(property, &identity, other, progress)
            } else {
                InterpolateCSSValue(property, other, &identity, progress)
            };
        }
        _ => {}
    }
    if let (Some(from), Some(to)) = (ParseColor(start), ParseColor(end)) {
        return Some(InterpolateColor(from, to, progress));
    }
    InterpolateCSSValue(property, start, end, progress)
}

/// css_visibility_interpolation_type.cc:29-36, 163-184: one side must be
/// `visible`; strictly between the ends the value is `visible`.
fn InterpolateVisibility(start: &str, end: &str, progress: f64) -> Option<String> {
    if start != "visible" && end != "visible" {
        return None;
    }
    Some(
        if progress <= 0.0 {
            start
        } else if progress >= 1.0 {
            end
        } else {
            "visible"
        }
        .to_owned(),
    )
}

/// The identity transform function list matching `list`'s functions
/// (TransformOperations::Blend with an empty list: each operation blends
/// with its identity, transform_operations.cc BlendRemainingByUsingMatrix-
/// free path). A matrix becomes the identity matrix; `None` for a function
/// without an identity form here.
fn IdentityTransformList(list: &str) -> Option<String> {
    // The list's own text with each function's numbers replaced by their
    // identity values, so the separators match the numeric template.
    let mut output = String::new();
    let mut rest = list.trim();
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest[open + 1..].find(')')? + open + 1;
        let name = rest[..open].trim();
        let arguments = &rest[open + 1..close];
        if arguments.contains('(') {
            return None;
        }
        let argument_count = arguments.split(',').count();
        // The identity value of the function's `index`th number; `None`
        // keeps the number (rotate3d's axis).
        let identity = |index: usize| -> Option<Option<&'static str>> {
            Some(match name {
                "scale" | "scaleX" | "scaleY" | "scaleZ" | "scale3d" => Some("1"),
                "translate" | "translateX" | "translateY" | "translateZ" | "translate3d"
                | "rotate" | "rotateX" | "rotateY" | "rotateZ" | "skew" | "skewX" | "skewY" => {
                    Some("0")
                }
                "rotate3d" if argument_count == 4 => (index == 3).then_some("0"),
                "matrix" if argument_count == 6 => {
                    Some(if index == 0 || index == 3 { "1" } else { "0" })
                }
                _ => return None,
            })
        };
        output.push_str(&rest[..open + 1]);
        let bytes = arguments.as_bytes();
        let mut index = 0;
        let mut number = 0;
        while index < bytes.len() {
            let start = index;
            if matches!(bytes[index], b'+' | b'-') {
                index += 1;
            }
            let digits = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            if index == digits {
                output.push(bytes[start] as char);
                index = start + 1;
                continue;
            }
            // An exponent only when digits follow (`1em` is a length).
            if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
                let mut exponent = index + 1;
                if exponent < bytes.len() && matches!(bytes[exponent], b'+' | b'-') {
                    exponent += 1;
                }
                if exponent < bytes.len() && bytes[exponent].is_ascii_digit() {
                    index = exponent;
                    while index < bytes.len() && bytes[index].is_ascii_digit() {
                        index += 1;
                    }
                }
            }
            match identity(number)? {
                Some(value) => output.push_str(value),
                None => output.push_str(&arguments[start..index]),
            }
            number += 1;
        }
        output.push(')');
        rest = &rest[close + 1..];
        let trimmed = rest.trim_start();
        output.push_str(&rest[..rest.len() - trimmed.len()]);
        rest = trimmed;
    }
    (!output.is_empty()).then_some(output)
}

/// A legacy sRGB colour of a computed value: `rgb()` / `rgba()` with
/// comma-separated components, `#rgb[a]` / `#rrggbb[aa]` or `transparent`,
/// as [r, g, b, alpha] with alpha in 0..=1.
fn ParseColor(value: &str) -> Option<[f64; 4]> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("transparent") {
        return Some([0.0, 0.0, 0.0, 0.0]);
    }
    if let Some(hex) = value.strip_prefix('#') {
        let digits = hex
            .chars()
            .map(|c| c.to_digit(16).map(f64::from))
            .collect::<Option<Vec<_>>>()?;
        let channel = |high: f64, low: f64| high * 16.0 + low;
        return match digits.len() {
            3 | 4 => Some([
                channel(digits[0], digits[0]),
                channel(digits[1], digits[1]),
                channel(digits[2], digits[2]),
                digits.get(3).map_or(1.0, |a| channel(*a, *a) / 255.0),
            ]),
            6 | 8 => Some([
                channel(digits[0], digits[1]),
                channel(digits[2], digits[3]),
                channel(digits[4], digits[5]),
                if digits.len() == 8 {
                    channel(digits[6], digits[7]) / 255.0
                } else {
                    1.0
                },
            ]),
            _ => None,
        };
    }
    let lower = value.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts = inner.split(',').map(str::trim).collect::<Vec<_>>();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let channel = |part: &str| -> Option<f64> {
        if let Some(percent) = part.strip_suffix('%') {
            Some(percent.trim().parse::<f64>().ok()? * 255.0 / 100.0)
        } else {
            part.parse::<f64>().ok()
        }
    };
    let alpha = match parts.get(3) {
        Some(part) => {
            if let Some(percent) = part.strip_suffix('%') {
                percent.trim().parse::<f64>().ok()? / 100.0
            } else {
                part.parse::<f64>().ok()?
            }
        }
        None => 1.0,
    };
    Some([
        channel(parts[0])?,
        channel(parts[1])?,
        channel(parts[2])?,
        alpha.clamp(0.0, 1.0),
    ])
}

/// CSSColorInterpolationType for legacy sRGB colours: the components
/// interpolate premultiplied by alpha (InterpolableColor::Interpolate on
/// premultiplied values, then unpremultiplied), serialized as the computed
/// value (`rgb()` when opaque, else `rgba()`).
fn InterpolateColor(from: [f64; 4], to: [f64; 4], progress: f64) -> String {
    let alpha = from[3] + (to[3] - from[3]) * progress;
    let channel = |index: usize| -> f64 {
        let premultiplied = from[index] * from[3] + (to[index] * to[3] - from[index] * from[3]) * progress;
        if alpha <= 0.0 {
            0.0
        } else {
            (premultiplied / alpha).round().clamp(0.0, 255.0)
        }
    };
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha >= 1.0 {
        format!("rgb({}, {}, {})", channel(0), channel(1), channel(2))
    } else {
        format!(
            "rgba({}, {}, {}, {})",
            channel(0),
            channel(1),
            channel(2),
            (alpha * 1000.0).round() / 1000.0
        )
    }
}

fn InterpolateCSSValue(property: &str, start: &str, end: &str, progress: f64) -> Option<String> {
    if start == end {
        return Some(start.to_owned());
    }
    // The numeric template splits a value at its <number> / <dimension> /
    // <percentage> tokens only. Digits inside an ident (`--color-pulse-100`,
    // `h1`), a hash (`#0a0`), a string or a url() belong to that token, as
    // CSSTokenizer::ConsumeIdentLikeToken / ConsumeHashToken /
    // ConsumeStringTokenUntil / ConsumeURLToken
    // (core/css/parser/css_tokenizer.cc) consume them: interpolating such a
    // digit run would write a different ident, colour or URL, or text that is
    // no longer a valid declaration.
    fn is_name_byte(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'\\') || byte >= 0x80
    }
    fn is_name_start_byte(byte: u8) -> bool {
        byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'\\') || byte >= 0x80
    }
    fn parts(value: &str) -> Option<(Vec<&str>, Vec<f64>)> {
        let bytes = value.as_bytes();
        let mut literals = Vec::new();
        let mut numbers = Vec::new();
        let mut literal_start = 0;
        let mut index = 0;
        while index < bytes.len() {
            let start = index;
            let byte = bytes[index];
            // <string-token>: copied verbatim.
            if matches!(byte, b'"' | b'\'') {
                index += 1;
                while index < bytes.len() && bytes[index] != byte {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index = (index + 1).min(bytes.len());
                continue;
            }
            // <hash-token>: `#` and its name code points.
            if byte == b'#' {
                index += 1;
                while index < bytes.len() && is_name_byte(bytes[index]) {
                    index += 1;
                }
                continue;
            }
            // <ident-token> / <function-token> (`-` starts one when the
            // next code point would start a name, css_tokenizer.cc
            // NextCharsAreIdentifier). A url( token is copied to its `)`.
            if is_name_start_byte(byte)
                || (byte == b'-'
                    && bytes
                        .get(index + 1)
                        .is_some_and(|&next| next == b'-' || is_name_start_byte(next)))
            {
                while index < bytes.len() && is_name_byte(bytes[index]) {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index = index.min(bytes.len());
                if value[start..index].eq_ignore_ascii_case("url")
                    && bytes.get(index) == Some(&b'(')
                {
                    while index < bytes.len() && bytes[index] != b')' {
                        index += 1;
                    }
                }
                continue;
            }
            if matches!(bytes[index], b'+' | b'-') {
                index += 1;
            }
            let number_start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            // A `.` belongs to the number only when a digit follows it
            // (css_tokenizer.cc TwoCharsAreValidEscape / ConsumeNumber).
            if index + 1 < bytes.len() && bytes[index] == b'.' && bytes[index + 1].is_ascii_digit() {
                index += 1;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
            }
            if index == number_start {
                index = start + 1;
                continue;
            }
            if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
                let exponent = index;
                index += 1;
                if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
                    index += 1;
                }
                let digits = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if digits == index {
                    index = exponent;
                }
            }
            literals.push(&value[literal_start..start]);
            numbers.push(value[start..index].parse().ok()?);
            literal_start = index;
        }
        literals.push(&value[literal_start..]);
        (!numbers.is_empty()).then_some((literals, numbers))
    }
    let (start_literals, start_numbers) = parts(start)?;
    let (end_literals, end_numbers) = parts(end)?;
    if start_literals != end_literals || start_numbers.len() != end_numbers.len() {
        return None;
    }
    // CSSInterpolationTypesMap::Get (core/animation/css_interpolation_types_map.cc)
    // gives the <integer> properties a CSSNumberInterpolationType with
    // is_integer, whose CreateCSSValue rounds the interpolated number: an
    // <integer> property never receives a fractional sample.
    let round_to_integer = matches!(
        property,
        "orphans" | "widows" | "z-index" | "column-count" | "order"
    );
    let mut output = String::new();
    for index in 0..start_numbers.len() {
        output.push_str(start_literals[index]);
        let mut value =
            start_numbers[index] + (end_numbers[index] - start_numbers[index]) * progress;
        if round_to_integer {
            value = value.round();
        }
        output.push_str(&value.to_string());
    }
    output.push_str(start_literals.last().copied().unwrap_or_default());
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_targeted_properties_until_commit() {
        let mut engine = AnimationEngine::new();
        for (node_id, property) in [(7, "opacity"), (9, "transform")] {
            let output = engine
                .ApplyMutation(AnimationMutation::Tick(AnimationTick {
                    monotonic_time: 1.0,
                    samples: vec![AnimationStyleSample {
                        node_id,
                        effect_id: node_id,
                        declarations: vec![CSSDeclaration {
                            property: property.into(),
                            value: "1".into(),
                            important: false,
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }))
                .unwrap();
            let PaintMutation::SetTargetedProperties { node_ids } = &output.paint[0] else {
                panic!("expected targeted paint mutation")
            };
            assert!(node_ids.contains(&node_id));
        }
        engine
            .ApplyMutation(AnimationMutation::CommitPaint)
            .unwrap();
        let output = engine
            .ApplyMutation(AnimationMutation::Tick(AnimationTick {
                monotonic_time: 2.0,
                samples: vec![AnimationStyleSample {
                    node_id: 11,
                    effect_id: 11,
                    declarations: vec![CSSDeclaration {
                        property: "width".into(),
                        value: "1px".into(),
                        important: false,
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(
            output.paint,
            vec![PaintMutation::SetTargetedProperties {
                node_ids: Vec::new()
            }]
        );
    }

    #[test]
    fn begin_frame_order_is_scoped_to_the_source() {
        let mut engine = AnimationEngine::new();
        let start = Instant::now();
        engine
            .ApplyMutation(AnimationMutation::BeginFrame {
                source_id: 3,
                begin_frame_sequence: 90,
                frame_time: start,
            })
            .unwrap();
        engine
            .ApplyMutation(AnimationMutation::BeginFrame {
                source_id: 4,
                begin_frame_sequence: 1,
                frame_time: start,
            })
            .unwrap();
        assert!(matches!(
            engine.ApplyMutation(AnimationMutation::BeginFrame {
                source_id: 4,
                begin_frame_sequence: 0,
                frame_time: start,
            }),
            Err(AnimationError::OutOfOrderFrame)
        ));
    }

    #[test]
    fn compositor_resolves_percentage_pivot_and_rebinds_on_resize() {
        use compositor_animations::{CompositorAnimationBinding, CompositorTargetProperty};
        use compositor_animation::compositor_mutation::PropertyAnimationMutation;
        use compositor_animation::gfx_keyframe_model::LimitDirection;
        use compositor_animation::keyframe_model::CompositorAnimationCurve;
        use scroll_animation::{TimeDelta, TimeTicks};

        let mut engine = AnimationEngine::new();
        let keyframe = |offset, angle| CSSKeyframe {
            offset,
            declarations: vec![CSSDeclaration {
                property: "transform".into(),
                value: format!("translate(50%,25%) rotate({angle}deg) translate(-50%,-25%)"),
                important: false,
            }],
        };
        let definition = CSSAnimationDefinition {
            key: CSSAnimationKey { node_id: 7, list_index: 0 },
            name: "spin".into(),
            timing: CSSAnimationTiming {
                delay: 0.0,
                duration: 1.0,
                iterations: f64::INFINITY,
                direction: CSSPlaybackDirection::Normal,
                fill: CSSFillMode::None,
                play_state: CSSPlayState::Running,
                easing: CSSTimingFunction::Linear,
            },
            keyframes: vec![keyframe(0.0, 0), keyframe(1.0, 360)],
        };
        engine.UpdateCSSAnimations(vec![definition], None, None);
        let mut binding = CompositorAnimationBinding {
            node_id: 7,
            property: CompositorTargetProperty::Transform,
            element_id: 17,
            reference_box: None,
        };
        let clock = |_| TimeTicks::default();
        assert!(engine.PlanCompositorAnimationStarts(&[binding], &clock).is_empty());
        for (width, height) in [(80.0, 40.0), (120.0, 40.0), (120.0, 60.0)] {
            binding.reference_box = Some(LayoutSize { width, height });
            let mut starts = engine.PlanCompositorAnimationStarts(&[binding], &clock);
            assert_eq!(starts.len(), 1);
            let start = starts.pop().unwrap();
            let PropertyAnimationMutation::Install {
                curve: CompositorAnimationCurve::Transform(curve), ..
            } = start.mutation else { panic!("expected a cc transform curve") };
            let x = width / 2.0;
            let y = height / 4.0;
            assert_eq!(
                curve.GetValue(TimeDelta::Microseconds(250_000), LimitDirection::RIGHT),
                vec![
                    TransformOperation::Translate { x, y, z: 0.0 },
                    TransformOperation::RotateZ { degrees: 90.0 },
                    TransformOperation::Translate { x: -x, y: -y, z: 0.0 },
                ]
            );
            engine.DidStartAnimationOnCompositor(start.key, start.property, start.installation);
            assert!(engine.PlanCompositorAnimationStarts(&[binding], &clock).is_empty());
        }
    }
}
