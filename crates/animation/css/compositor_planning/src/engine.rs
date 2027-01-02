// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CompositorAnimations: running a CSS animation's effect on the compositor
//! (third_party/blink/renderer/core/animation/compositor_animations.cc and
//! Animation::StartAnimationOnCompositor / CancelAnimationOnCompositor in
//! core/animation/animation.cc).
//!
//! Blink keeps the compositor state on each Animation (`compositor_state_`)
//! and builds the cc KeyframeModels in GetAnimationOnCompositor.
//! Each document tracks installations and queues replacements or removals
//! for the next protected commit. Clocks are supplied by the embedding.
use crate::{CompositorAnimationCandidate, CompositorAnimationKey, CompositorPropertyCurve};
use animation_data::{
    CSSAnimationDefinition, CSSFillMode, CSSPlayState, CSSPlaybackDirection, CSSTimingFunction,
};
use compositor_animation::compositor_mutation::PropertyAnimationMutation;
use compositor_animation::keyframe_model::{CompositorAnimationCurve, Direction, FillMode};
use compositor_animation::keyframed_animation_curve::{
    KeyframedFloatAnimationCurve, KeyframedTransformAnimationCurve, TimingFunction,
};
use compositor_animation::target_property::Type as TargetProperty;
use compositor_animation::ElementId;
use foundation::LayoutSize;
use scroll_animation::{cubic_bezier::CubicBezier, TimeDelta, TimeTicks};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// The compositor target property of a CSS animation's KeyframeModel,
/// ordered like cc's TargetProperty::Type (cc/trees/target_property.h):
/// Blink keys these by CompositorTargetProperty, never by a property string
/// (compositor_animations.cc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CompositorTargetProperty {
    Transform,
    Opacity,
}

impl CompositorTargetProperty {
    /// cc's TargetProperty::Type value of the property.
    pub fn TargetProperty(self) -> i32 {
        match self {
            Self::Transform => TargetProperty::TRANSFORM as i32,
            Self::Opacity => TargetProperty::OPACITY as i32,
        }
    }

    /// The CSS property the engine's compositor-driven set names.
    pub fn CSSPropertyName(self) -> &'static str {
        match self {
            Self::Transform => "transform",
            Self::Opacity => "opacity",
        }
    }

    pub fn FromCurve(curve: &CompositorPropertyCurve) -> Self {
        match curve {
            CompositorPropertyCurve::Transform(_) => Self::Transform,
            CompositorPropertyCurve::Opacity(_) => Self::Opacity,
        }
    }
}

impl CompositorAnimationCandidate {
    pub fn DependentBoxSize(
        &self,
        property: CompositorTargetProperty,
        reference: Option<LayoutSize>,
    ) -> Option<LayoutSize> {
        if property == CompositorTargetProperty::Opacity {
            return Some(LayoutSize::default());
        }
        self.curves.iter().find_map(|curve| match curve {
            CompositorPropertyCurve::Transform(value) => value.DependentBoxSize(reference),
            CompositorPropertyCurve::Opacity(_) => None,
        })
    }
}

/// A composited property's element: Paint's CompositedAnimationPropertyBinding
/// (the animated node, its property and the property-tree element id
/// PaintArtifactCompositor assigned), as plain values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompositorAnimationBinding {
    pub node_id: u64,
    pub property: CompositorTargetProperty,
    pub element_id: u64,
    pub reference_box: Option<LayoutSize>,
    /// TransformPaintPropertyNode::State::is_for_svg_child. An SVG child
    /// has a transform reference box but does not get LayoutBox size updates.
    pub is_for_svg_child: bool,
    /// PaintArtifactCompositor::HasComposited for this artifact.
    pub composited: bool,
}

/// The installed cc KeyframeModel of one CSS animation property.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompositorAnimationInstallation {
    pub identity: u64,
    pub generation: u64,
    pub element_id: u64,
    pub box_size: LayoutSize,
}

/// A planned Animation::StartAnimationOnCompositor: apply `mutation` to the
/// main AnimationHost, then report it with
/// `AnimationEngine::DidStartAnimationOnCompositor`.
#[derive(Clone, Debug)]
pub struct CompositorAnimationStart {
    pub key: CompositorAnimationKey,
    pub property: CompositorTargetProperty,
    pub installation: CompositorAnimationInstallation,
    pub mutation: PropertyAnimationMutation,
}

const COMPOSITOR_TRANSFORM_ANIMATION_SALT: u64 = 0x5452_414e_5346_4f52;
const COMPOSITOR_OPACITY_ANIMATION_SALT: u64 = 0x4f50_4143_4954_5900;

/// The stable cc KeyframeModel id of one CSS animation effect's property
/// (CompositorAnimations::GetAnimationOnCompositor assigns one
/// KeyframeModel per target property of the effect).
pub fn CompositorAnimationIdentity(effect_id: u64, property: CompositorTargetProperty) -> u64 {
    effect_id
        ^ match property {
            CompositorTargetProperty::Transform => COMPOSITOR_TRANSFORM_ANIMATION_SALT,
            CompositorTargetProperty::Opacity => COMPOSITOR_OPACITY_ANIMATION_SALT,
        }
}

/// CompositorAnimations' timing-function conversion
/// (CreateCompositorTimingFunctionFromTimingFunction).
pub fn CompositorTimingFunction(easing: &CSSTimingFunction) -> TimingFunction {
    match easing {
        CSSTimingFunction::Linear => TimingFunction::Linear,
        CSSTimingFunction::CubicBezier([x1, y1, x2, y2]) => {
            TimingFunction::CubicBezier(CubicBezier::new(*x1, *y1, *x2, *y2))
        }
        CSSTimingFunction::Steps {
            count,
            jump_at_start,
        } => TimingFunction::Steps {
            count: *count,
            jump_at_start: *jump_at_start,
        },
    }
}

fn Seconds(seconds: f64) -> TimeDelta {
    TimeDelta::Microseconds((seconds * 1_000_000.0) as i64)
}

/// CompositorAnimations::GetAnimationOnCompositor
/// (compositor_animations.cc): the cc KeyframeModel of one property of a CSS
/// animation effect, installed on `element_id`. `None` when the effect has no
/// compositor keyframes for the property.
pub fn StartAnimationMutation(
    candidate: &CompositorAnimationCandidate,
    property: CompositorTargetProperty,
    element_id: u64,
    box_size: LayoutSize,
    start_time: Option<TimeTicks>,
) -> Option<PropertyAnimationMutation> {
    let duration = candidate.timing.duration.max(0.0);
    let easing = || CompositorTimingFunction(&candidate.timing.easing);
    let curve = match property {
        CompositorTargetProperty::Transform => {
            let keyframes = candidate.curves.iter().find_map(|curve| match curve {
                CompositorPropertyCurve::Transform(keyframes) => Some(keyframes),
                CompositorPropertyCurve::Opacity(_) => None,
            })?;
            let mut curve = KeyframedTransformAnimationCurve::default();
            for (offset, value) in keyframes.Resolve(box_size) {
                curve.AddKeyframe(Seconds(duration * offset), value, easing());
            }
            CompositorAnimationCurve::Transform(curve)
        }
        CompositorTargetProperty::Opacity => {
            let keyframes = candidate.curves.iter().find_map(|curve| match curve {
                CompositorPropertyCurve::Opacity(keyframes) => Some(keyframes),
                CompositorPropertyCurve::Transform(_) => None,
            })?;
            let mut curve = KeyframedFloatAnimationCurve::default();
            for (offset, value) in keyframes {
                curve.AddKeyframe(Seconds(duration * offset), *value, easing());
            }
            CompositorAnimationCurve::Float(curve)
        }
    };
    let direction = match candidate.timing.direction {
        CSSPlaybackDirection::Normal => Direction::NORMAL,
        CSSPlaybackDirection::Reverse => Direction::REVERSE,
        CSSPlaybackDirection::Alternate => Direction::ALTERNATE_NORMAL,
        CSSPlaybackDirection::AlternateReverse => Direction::ALTERNATE_REVERSE,
    };
    let fill_mode = match candidate.timing.fill {
        CSSFillMode::None => FillMode::NONE,
        CSSFillMode::Forwards => FillMode::FORWARDS,
        CSSFillMode::Backwards => FillMode::BACKWARDS,
        CSSFillMode::Both => FillMode::BOTH,
    };
    Some(PropertyAnimationMutation::Install {
        identity: CompositorAnimationIdentity(candidate.key.effect_id, property),
        element: ElementId::new(element_id),
        curve,
        target_property: property.TargetProperty(),
        iterations: candidate.timing.iterations,
        iteration_start: 0.0,
        start_delay: Seconds(candidate.timing.delay),
        direction,
        playback_rate: 1.0,
        fill_mode,
        start_time,
        hold_time: (candidate.timing.play_state == CSSPlayState::Paused)
            .then(|| Seconds(candidate.local_time)),
    })
}

/// The compositor start time of a candidate: its last sampled frame time on
/// the compositor clock, minus its local time
/// (Animation::StartAnimationOnCompositor's start_time).
fn CompositorStartTime(
    candidate: &CompositorAnimationCandidate,
    time_ticks: &dyn Fn(Instant) -> TimeTicks,
) -> Option<TimeTicks> {
    candidate
        .sample_time
        .map(|sample_time| time_ticks(sample_time) - Seconds(candidate.local_time))
}

/// Per-Document compositor state of the CSS animations
/// (Animation::compositor_state_ for each animation).
#[derive(Default)]
pub struct CompositorAnimationPlanningEngine {
    installed: BTreeMap<
        (CompositorAnimationKey, CompositorTargetProperty),
        CompositorAnimationInstallation,
    >,
    /// Animation::CancelAnimationOnCompositor, to run on the main
    /// AnimationHost in this lifecycle.
    pending_removals: BTreeSet<u64>,
    /// Animation::animation_has_no_effect_ (animation.cc:860-865).
    no_effect: BTreeSet<(CompositorAnimationKey, CompositorTargetProperty)>,
    /// Restarts of installed animations whose timing changed (Blink updates
    /// the KeyframeModel through Animation::UpdateCompositorAnimation...).
    pending_replacements: Vec<PropertyAnimationMutation>,
}

/// Blink core/animation/compositor_animations.cc:643-657.
// Kept: CompositorAnimations planning service, impl in compositor_planning.
pub trait ICompositorAnimationPlanningEngine {
    fn for_document(&self) -> Box<dyn ICompositorAnimationPlanningEngine>;
    fn Curves(&self, definition: &CSSAnimationDefinition) -> Option<Vec<CompositorPropertyCurve>>;
    fn PlanCompositorAnimationStarts(
        &mut self,
        candidates: &[CompositorAnimationCandidate],
        bindings: &[CompositorAnimationBinding],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) -> Vec<CompositorAnimationStart>;
    fn DidStartAnimationOnCompositor(
        &mut self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
        installation: CompositorAnimationInstallation,
    );
    fn TransitionCurve(
        &self,
        property: &str,
        from: &str,
        to: &str,
    ) -> Option<CompositorPropertyCurve>;
    fn CancelEffect(&mut self, key: CompositorAnimationKey);
    fn IsInstalled(&self, key: CompositorAnimationKey, property: CompositorTargetProperty) -> bool;
    fn CanSkipMainThread(
        &self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
    ) -> bool;
    fn HasCompositorState(&self) -> bool;
    fn UpdateCompositorAnimations(
        &mut self,
        candidates: &[CompositorAnimationCandidate],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    );
    fn HasCompositorAnimation(&self, node: u64, property: CompositorTargetProperty) -> bool;
    fn CancelAllCompositorAnimations(&mut self) -> Vec<u64>;
    fn TakeCompositorAnimationRemovals(&mut self) -> Vec<PropertyAnimationMutation>;
    fn TakeCompositorAnimationReplacements(&mut self) -> Vec<PropertyAnimationMutation>;
}
impl ICompositorAnimationPlanningEngine for CompositorAnimationPlanningEngine {
    fn for_document(&self) -> Box<dyn ICompositorAnimationPlanningEngine> {
        Box::new(Self::default())
    }
    fn Curves(&self, definition: &CSSAnimationDefinition) -> Option<Vec<CompositorPropertyCurve>> {
        crate::curves::CompositorCurves(definition)
    }
    fn TransitionCurve(
        &self,
        property: &str,
        from: &str,
        to: &str,
    ) -> Option<CompositorPropertyCurve> {
        crate::curves::TransitionCurve(property, from, to)
    }
    // Animation::Update, core/animation/animation.cc:3269-3306. A finished
    // backwards-filled transition loses its model even without a style update.
    fn CancelEffect(&mut self, key: CompositorAnimationKey) {
        self.no_effect.retain(|(current, _)| *current != key);
        self.installed.retain(|(current, _), installed| {
            if *current == key {
                self.pending_removals.insert(installed.identity);
                return false;
            }
            true
        });
    }
    fn IsInstalled(&self, key: CompositorAnimationKey, property: CompositorTargetProperty) -> bool {
        self.installed.contains_key(&(key, property))
    }
    fn CanSkipMainThread(
        &self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
    ) -> bool {
        self.IsInstalled(key, property) || self.no_effect.contains(&(key, property))
    }
    fn HasCompositorState(&self) -> bool {
        !self.installed.is_empty() || !self.no_effect.is_empty()
    }
    /// CompositorAnimations::CheckCanStartAnimationOnCompositor and
    /// Animation::StartAnimationOnCompositor's planning, for the composited
    /// property bindings Paint produced: each binding with exactly one
    /// matching CSS animation property that is not installed yet gets a cc
    /// KeyframeModel. Blink's effect stack owns composition when several
    /// animations target one property; until that owner is translated such a
    /// property stays on the document sequence.
    fn PlanCompositorAnimationStarts(
        &mut self,
        candidates: &[CompositorAnimationCandidate],
        bindings: &[CompositorAnimationBinding],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) -> Vec<CompositorAnimationStart> {
        let mut trace =
            browser_tracing::span("animation", "Animation.PlanCompositorAnimationStarts");
        trace.set("bindings", bindings.len() as f64);
        trace.set("candidates", candidates.len() as f64);
        let mut planned = BTreeSet::new();
        let mut starts = Vec::new();
        let mut missing_candidate = 0usize;
        let mut ambiguous_candidate = 0usize;
        let mut duplicate_binding = 0usize;
        let mut already_installed = 0usize;
        let mut unsupported_mutation = 0usize;
        for binding in bindings {
            let property = binding.property;
            let mut matching = candidates.iter().filter(|candidate| {
                candidate.key.node_id == binding.node_id
                    && candidate
                        .curves
                        .iter()
                        .any(|curve| CompositorTargetProperty::FromCurve(curve) == property)
            });
            let Some(candidate) = matching.next() else {
                missing_candidate += 1;
                continue;
            };
            if matching.next().is_some() {
                ambiguous_candidate += 1;
                continue;
            }
            if !planned.insert((candidate.key, property)) {
                duplicate_binding += 1;
                continue;
            }
            let Some(box_size) = candidate.DependentBoxSize(property, binding.reference_box) else {
                unsupported_mutation += 1;
                continue;
            };
            // CompositorPropertyAnimationsHaveNoEffect (compositor_animations.cc:
            // 503-562). A Paint property may be optimized out of this artifact.
            // Only otherwise supported, unambiguous curves can skip main ticks
            // (animation.cc:860-865,3362-3385). Recheck on the next paint.
            let key = (candidate.key, property);
            if !binding.composited {
                self.no_effect.insert(key);
                if let Some(installed) = self.installed.remove(&key) {
                    self.pending_removals.insert(installed.identity);
                }
                continue;
            }
            self.no_effect.remove(&key);
            let identity = CompositorAnimationIdentity(candidate.key.effect_id, property);
            if self
                .installed
                .get(&(candidate.key, property))
                .is_some_and(|current| {
                    current.identity == identity
                        && current.generation == candidate.generation
                        && current.element_id == binding.element_id
                        // paint_property_tree_builder.cc:1260-1305,1412-1430,
                        // 1530-1536. Only the LayoutBox path calls
                        // UpdateBoxSizeAndCheckActiveAnimationAxisAlignment.
                        // For SVG children resolve percentages at curve start
                        // (compositor_animations.cc:1015-1021), not on a
                        // descendant's bounding-box change.
                        && (binding.is_for_svg_child || current.box_size == box_size)
                })
            {
                already_installed += 1;
                continue;
            }
            let start_time = CompositorStartTime(candidate, time_ticks);
            let Some(mutation) = StartAnimationMutation(
                candidate,
                property,
                binding.element_id,
                box_size,
                start_time,
            ) else {
                unsupported_mutation += 1;
                continue;
            };
            starts.push(CompositorAnimationStart {
                key: candidate.key,
                property,
                installation: CompositorAnimationInstallation {
                    identity,
                    generation: candidate.generation,
                    element_id: binding.element_id,
                    box_size,
                },
                mutation,
            });
        }
        trace.set("planned", starts.len() as f64);
        trace.set("already_installed", already_installed as f64);
        trace.set("no_effect", self.no_effect.len() as f64);
        for (name, count) in [
            ("missing_candidate", missing_candidate),
            ("ambiguous_candidate", ambiguous_candidate),
            ("duplicate_binding", duplicate_binding),
            ("unsupported_mutation", unsupported_mutation),
        ] {
            if count != 0 {
                trace.set(name, count as f64);
            }
        }
        starts
    }

    /// The main AnimationHost accepted a planned start. Record the installed
    /// model so later commits can reuse, replace or cancel it.
    fn DidStartAnimationOnCompositor(
        &mut self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
        installation: CompositorAnimationInstallation,
    ) {
        self.installed.insert((key, property), installation);
    }

    /// After a CSS animation update (CSSAnimations::MaybeApplyPendingUpdate),
    /// every installed property whose animation was
    /// cancelled, replaced or became ambiguous is queued for removal, and an
    /// installed animation whose timing changed is queued for replacement
    /// under the same identity and element.
    fn UpdateCompositorAnimations(
        &mut self,
        candidates: &[CompositorAnimationCandidate],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) {
        // Check the entire target property stack, just as for new starts.
        // A transition and an animation may target the same element.
        let mut eligible = BTreeMap::new();
        for candidate in candidates {
            for property in candidate
                .curves
                .iter()
                .map(CompositorTargetProperty::FromCurve)
            {
                eligible
                    .entry((candidate.key.node_id, property))
                    .and_modify(|value| *value = None)
                    .or_insert(Some(candidate));
            }
        }
        self.no_effect.retain(|(key, property)| {
            matches!(eligible.get(&(key.node_id, *property)), Some(Some(candidate)) if candidate.key == *key)
        });
        let removals = &mut self.pending_removals;
        let replacements = &mut self.pending_replacements;
        self.installed.retain(|(key, property), installed| {
            let Some(candidate) = eligible
                .get(&(key.node_id, *property))
                .and_then(|candidate| *candidate)
                .filter(|candidate| candidate.key == *key)
            else {
                removals.insert(installed.identity);
                return false;
            };
            if installed.generation == candidate.generation {
                return true;
            }
            let start_time = CompositorStartTime(candidate, time_ticks);
            let Some(mutation) = StartAnimationMutation(
                candidate,
                *property,
                installed.element_id,
                installed.box_size,
                start_time,
            ) else {
                removals.insert(installed.identity);
                return false;
            };
            replacements.push(mutation);
            installed.generation = candidate.generation;
            true
        });
    }

    /// Animation::CancelAnimationOnCompositor for every CSS animation
    /// property running on the compositor, as the Document's animations go
    /// away with it (a main-frame navigation replaces the Document while
    /// the Page's AnimationHost survives): the cc KeyframeModel identities
    /// the main AnimationHost must remove, the queued cancels included.
    fn HasCompositorAnimation(&self, node: u64, property: CompositorTargetProperty) -> bool {
        self.installed
            .keys()
            .any(|(key, target)| key.node_id == node && *target == property)
    }
    fn CancelAllCompositorAnimations(&mut self) -> Vec<u64> {
        let mut identities = std::mem::take(&mut self.pending_removals);
        identities.extend(
            std::mem::take(&mut self.installed)
                .into_values()
                .map(|installed| installed.identity),
        );
        self.no_effect.clear();
        self.pending_replacements.clear();
        identities.into_iter().collect()
    }

    /// The queued Animation::CancelAnimationOnCompositor calls, taken.
    fn TakeCompositorAnimationRemovals(&mut self) -> Vec<PropertyAnimationMutation> {
        std::mem::take(&mut self.pending_removals)
            .into_iter()
            .map(|identity| PropertyAnimationMutation::Remove { identity })
            .collect()
    }

    /// The queued restarts of installed animations, taken.
    fn TakeCompositorAnimationReplacements(&mut self) -> Vec<PropertyAnimationMutation> {
        std::mem::take(&mut self.pending_replacements)
    }
}

/// LinkHighlightImpl::StartCompositorAnimation (link_highlight_impl.cc:151-187).
/// The initial plateau is part of the curve, so a quick tap also paints
/// at full opacity even if press and release arrive in a single frame.
pub fn LinkHighlightFade(
    identity: u64,
    element_id: u64,
    hold: std::time::Duration,
    fade: std::time::Duration,
    start_time: TimeTicks,
) -> PropertyAnimationMutation {
    let ease = || TimingFunction::CubicBezier(CubicBezier::new(0.25, 0.1, 0.25, 1.0));
    let mut curve = KeyframedFloatAnimationCurve::default();
    curve.AddKeyframe(Seconds(0.0), 1.0, ease());
    if !hold.is_zero() {
        curve.AddKeyframe(Seconds(hold.as_secs_f64()), 1.0, ease());
    }
    curve.AddKeyframe(Seconds((hold + fade).as_secs_f64()), 0.0, ease());
    PropertyAnimationMutation::Install {
        identity,
        element: ElementId::new(element_id),
        curve: CompositorAnimationCurve::Float(curve),
        target_property: TargetProperty::OPACITY as i32,
        iterations: 1.0,
        iteration_start: 0.0,
        start_delay: Seconds(0.0),
        direction: Direction::NORMAL,
        playback_rate: 1.0,
        fill_mode: FillMode::BOTH,
        start_time: Some(start_time),
        hold_time: None,
    }
}
