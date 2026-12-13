// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSSAnimations::CalculateAnimationUpdate, element by element.
//!
//! cpp: third_party/blink/renderer/core/animation/css/css_animations.cc
//! CSSAnimations::CalculateAnimationUpdate, called for each element from
//! StyleResolver::ApplyAnimatedStyle during its style recalc, builds the
//! element's CSSAnimationUpdate from its computed CSSAnimationData and the
//! @keyframes rule StyleResolver::FindKeyframesRule selects
//! (ScopedStyleResolver::KeyframeStylesForAnimation). ElementAnimations keeps
//! the pending update until PostStyleUpdateScope::ApplyAnimations runs
//! CSSAnimations::MaybeApplyPendingUpdate after the style update.
//!
//! Here recalc marks an element when its committed style changes its
//! CSSAnimationData (or its style is cleared while it had animations); after
//! the update the marked elements' definitions are computed from their
//! committed style and the RuleSets' typed StyleRuleKeyframes, and kept as
//! the pending `animation::CSSAnimationUpdate` the Page applies to the
//! Document's AnimationEngine. Elements are never rediscovered by a
//! document walk: the sparse set of elements whose style names animations
//! (Blink's ElementAnimations owners) is the only other input, revisited
//! when the active @keyframes rules change (StyleEngine::KeyframesRulesAdded)
//! or an element leaves the document (Element::DetachLayoutTree ->
//! CSSAnimations::Cancel).
#![allow(non_snake_case)]
use super::*;
use animation::{
    CSSAnimationDefinition, CSSAnimationKey, CSSAnimationTiming, CSSAnimationUpdate, CSSKeyframe,
    ElementCSSAnimationUpdate,
};
use layout_style::style::css_timing_data::CSSAnimationData;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct CSSAnimations {
    /// Elements whose committed style names CSS animations (Blink's
    /// ElementAnimations::CssAnimations owners): node id -> arena index.
    animated: HashMap<u64, usize>,
    /// Elements whose CSSAnimationData changed in recalc since the last
    /// update was computed (ElementAnimations::SetPendingUpdate).
    marked: Vec<usize>,
    /// Identity of the active RuleSets that carry @keyframes rules, per tree
    /// scope, the last time definitions were computed. A change revisits
    /// every animated element (StyleEngine::KeyframesRulesAdded /
    /// ScopedStyleResolver::KeyframesRulesAdded).
    keyframes_rule_sets: Vec<(Option<usize>, usize)>,
    /// The pending per-element updates, by node id, until the Page takes them.
    pending: BTreeMap<u64, Vec<CSSAnimationDefinition>>,
}

impl CSSAnimations {
    /// Recalc committed a new style for `index` (element.cc
    /// Element::RecalcOwnStyle -> StyleResolver::ApplyAnimatedStyle): mark it
    /// when its animation list changed (CSSAnimationData::
    /// AnimationsMatchForStyleRecalc, as CSSAnimations::
    /// CalculateAnimationUpdate compares the old and new lists).
    pub(super) fn StyleChanged(
        &mut self,
        index: usize,
        old: Option<&ResolvedNodeStyle>,
        new: &ResolvedNodeStyle,
    ) {
        let animations = |style: &ResolvedNodeStyle| {
            unsafe { style.computed_style_owner.Get().as_ref() }
                .map_or(std::ptr::null_mut(), |style| style.Animations().Get())
        };
        let old = old.map_or(std::ptr::null_mut(), animations);
        let new = animations(new);
        if std::ptr::eq(old, new) {
            return;
        }
        let same = match unsafe { (old.as_ref(), new.as_ref()) } {
            (None, None) => true,
            (Some(old), Some(new)) => old.AnimationsMatchForStyleRecalc(new),
            _ => false,
        };
        if !same {
            self.marked.push(index);
        }
    }

    /// Recalc cleared the style of `index` (display:none or a display:none
    /// ancestor): an animated element cancels its animations
    /// (CSSAnimations::CalculateAnimationUpdate with no style).
    pub(super) fn StyleCleared(&mut self, index: usize, node_id: u64) {
        if self.animated.contains_key(&node_id) {
            self.marked.push(index);
        }
    }

    pub(super) fn TakePendingUpdate(&mut self) -> CSSAnimationUpdate {
        CSSAnimationUpdate {
            elements: std::mem::take(&mut self.pending)
                .into_iter()
                .map(|(node_id, animations)| ElementCSSAnimationUpdate {
                    node_id,
                    animations,
                })
                .collect(),
        }
    }

    /// StyleEngine::DidDetach: every element's animations are cancelled with
    /// the Document (the AnimationEngine goes with its FrameDocument).
    pub(super) fn DidDetach(&mut self) {
        *self = Self::default();
    }
}

impl DocumentStyleEngine {
    /// The post-recalc half of CSSAnimations::CalculateAnimationUpdate for
    /// the elements recalc marked, plus the cancellations of animated
    /// elements that left the document; the results join the pending
    /// CSSAnimationUpdate. Runs once per style update, after the active
    /// style sheets were committed; costs nothing when no element names an
    /// animation.
    pub(super) fn UpdatePendingCSSAnimations(
        &mut self,
        document: &Document,
        media: &MediaValuesCachedData,
    ) {
        if self.css_animations.animated.is_empty() && self.css_animations.marked.is_empty() {
            return;
        }
        let mut trace = browser_tracing::span("style", "StyleEngine.CalculateAnimationUpdate");
        // Element::DetachLayoutTree -> CSSAnimations::Cancel for animated
        // elements that are no longer connected (or whose arena slot now
        // holds another node).
        let gone = self
            .css_animations
            .animated
            .iter()
            .filter(|&(&node_id, &index)| {
                document.FindNodeById(node_id) != Some(index) || !ConnectedElement(document, index)
            })
            .map(|(&node_id, _)| node_id)
            .collect::<Vec<_>>();
        for node_id in &gone {
            self.css_animations.animated.remove(node_id);
            self.css_animations.pending.insert(*node_id, Vec::new());
        }
        let mut keyframes = KeyframesRules::Collect(self, document, media);
        let signature = keyframes
            .rule_sets
            .iter()
            .map(|(scope, rules)| (*scope, Rc::as_ptr(rules) as usize))
            .collect::<Vec<_>>();
        let marked = std::mem::take(&mut self.css_animations.marked);
        let visit = if signature != self.css_animations.keyframes_rule_sets {
            // The active @keyframes rules changed: every animated element
            // recomputes against the new rules.
            self.css_animations.keyframes_rule_sets = signature;
            let mut visit = self
                .css_animations
                .animated
                .values()
                .copied()
                .collect::<Vec<_>>();
            visit.extend(marked);
            visit
        } else {
            marked
        };
        trace.set("gone", gone.len() as f64);
        trace.set("visited", visit.len() as f64);
        if visit.is_empty() {
            return;
        }
        // Index the rules by name only when an element is computed.
        keyframes.IndexByName();
        let mut seen = HashSet::with_capacity(visit.len());
        for index in visit {
            if !seen.insert(index) || index >= document.NodeCount() {
                continue;
            }
            let node_id = document.Node(index).Id();
            let style = ConnectedElement(document, index)
                .then(|| document.ResolvedStyleFor(index))
                .flatten()
                .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() });
            let data = style.and_then(|style| unsafe { style.Animations().Get().as_ref() });
            let names_animations = data.is_some_and(|data| {
                data.NameList().iter().any(|name| !name.Get().is_null())
            });
            let was_animated = if names_animations {
                self.css_animations.animated.insert(node_id, index).is_some()
            } else {
                self.css_animations.animated.remove(&node_id).is_some()
            };
            if !names_animations && !was_animated {
                continue;
            }
            let definitions = data.map_or_else(Vec::new, |data| {
                CalculateAnimationUpdate(document, index, node_id, data, &keyframes)
            });
            self.css_animations.pending.insert(node_id, definitions);
        }
        trace.set("pending", self.css_animations.pending.len() as f64);
    }
}

/// The active @keyframes rules by tree scope and name, in cascade order (a
/// later rule of the same name wins, as ScopedStyleResolver::
/// AddKeyframeStyle replaces an earlier one).
struct KeyframesRules {
    /// (tree scope, RuleSet) of every accepted sheet with @keyframes rules,
    /// in cascade order. RuleSets are rebuilt when their media results
    /// change, so their identity also covers @media-nested rules.
    rule_sets: Vec<(Option<usize>, Rc<crate::rule_set::RuleSet>)>,
    by_name: HashMap<
        (Option<usize>, std::string::String),
        Rc<crate::parsed_style_sheet::ConcreteKeyframes>,
    >,
}

impl KeyframesRules {
    fn Collect(
        engine: &mut DocumentStyleEngine,
        document: &Document,
        media: &MediaValuesCachedData,
    ) -> Self {
        let sheets = engine.active_sheets.clone();
        let scopes = engine.active_sheet_scopes.clone();
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(&values);
        let mut rule_sets = Vec::new();
        for (sheet_index, (sheet, origin)) in sheets.iter().enumerate() {
            let scope = match origin {
                CascadeOrigin::kAuthor => scopes.get(sheet_index).copied().flatten(),
                _ => None,
            };
            let Some(rules) = engine
                .translated_rule_sets
                .get(&(sheet.Identity(), sheet.Revision()))
                .cloned()
            else {
                continue;
            };
            if rules.KeyframesRules().is_empty() {
                continue;
            }
            // StyleSheetCollection drops a sheet whose owner media does not
            // match (<link media>, <style media>, @import media).
            if !sheet.owner_media_conditions.iter().all(|condition| {
                let query = engine
                    .media_query_cache
                    .entry(condition.clone())
                    .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                    .clone();
                evaluator.Eval(query.as_ref())
            }) {
                continue;
            }
            rule_sets.push((scope, rules));
        }
        Self {
            rule_sets,
            by_name: HashMap::new(),
        }
    }

    fn IndexByName(&mut self) {
        for (scope, rules) in &self.rule_sets {
            for rule in rules.KeyframesRules() {
                self.by_name
                    .insert((*scope, rule.value.name.Utf8()), rule.value.clone());
            }
        }
    }

    /// StyleResolver::FindKeyframesRule: the element's own tree scope first,
    /// then the document's, then the user-agent rules.
    fn Find(
        &self,
        document: &Document,
        index: usize,
        name: &str,
    ) -> Option<&Rc<crate::parsed_style_sheet::ConcreteKeyframes>> {
        let own = document.TreeScopeRoot(index);
        let root = document.Root();
        let mut scopes = vec![Some(own)];
        if own != root {
            scopes.push(Some(root));
        }
        scopes.push(None);
        scopes
            .into_iter()
            .find_map(|scope| self.by_name.get(&(scope, name.to_owned())))
    }
}

/// CSSAnimations::CalculateAnimationUpdate for one element: one definition
/// per animation-name with a matching @keyframes rule, keyed by the
/// element and its position in the animation list.
fn CalculateAnimationUpdate(
    document: &Document,
    index: usize,
    node_id: u64,
    data: &CSSAnimationData,
    keyframes: &KeyframesRules,
) -> Vec<CSSAnimationDefinition> {
    let mut definitions = Vec::new();
    for (list_index, name) in data.NameList().iter().enumerate() {
        let Some(name) = (unsafe { name.Get().as_ref() }) else {
            continue;
        };
        let name = name.GetName().Utf8();
        let Some(rule) = keyframes.Find(document, index, &name) else {
            continue;
        };
        let frames = KeyframesForRule(rule);
        if frames.is_empty() {
            continue;
        }
        definitions.push(CSSAnimationDefinition {
            key: CSSAnimationKey {
                node_id,
                list_index: list_index as u32,
            },
            name,
            timing: AnimationTiming(data, list_index),
            keyframes: frames,
        });
    }
    definitions
}

/// StyleResolver::CreateCSSKeyframeEffectModel's keyframe list: one
/// keyframe per offset of each StyleRuleKeyframe key (keyframes sharing an
/// offset merge in rule order), sorted by offset. Timeline-range keys
/// (`cover 10%`) belong to scroll-driven animations, which have no
/// timeline owner yet.
fn KeyframesForRule(rule: &crate::parsed_style_sheet::ConcreteKeyframes) -> Vec<CSSKeyframe> {
    use crate::style_rule_keyframe::TimelineNamedRange;
    let mut by_offset = BTreeMap::<u64, Vec<cssom::CSSDeclaration>>::new();
    for keyframe in &rule.keys {
        let properties = keyframe.Properties();
        let declarations =
            crate::style_sheet_projection::ProjectKeyframeDeclarations(&properties);
        for key in keyframe.Keys() {
            if key.name != TimelineNamedRange::kNone
                || !key.percent.is_finite()
                || !(0.0..=1.0).contains(&key.percent)
            {
                continue;
            }
            by_offset
                .entry(key.percent.to_bits())
                .or_default()
                .extend(declarations.iter().cloned());
        }
    }
    let mut keyframes = by_offset
        .into_iter()
        .map(|(offset, declarations)| CSSKeyframe {
            offset: f64::from_bits(offset),
            declarations,
        })
        .collect::<Vec<_>>();
    keyframes.sort_by(|left, right| left.offset.total_cmp(&right.offset));
    keyframes
}

/// CSSAnimationData::ConvertToTiming (css_animation_data.cc) for the
/// animation at `index`, with the play state, as the AnimationEngine's
/// timing value.
fn AnimationTiming(data: &CSSAnimationData, index: usize) -> CSSAnimationTiming {
    use animation::{CSSFillMode, CSSPlayState, CSSPlaybackDirection, CSSTimingFunction};
    use layout_style::style::{
        computed_style_constants::EAnimPlayState,
        css_timing_data::{
            CSSTimingData, EaseType, FillMode, PlaybackDirection, StepPosition, TimingFunction,
        },
    };
    let timing = data.ConvertToTiming(index);
    let direction = match timing.direction {
        PlaybackDirection::NORMAL => CSSPlaybackDirection::Normal,
        PlaybackDirection::REVERSE => CSSPlaybackDirection::Reverse,
        PlaybackDirection::ALTERNATE_NORMAL => CSSPlaybackDirection::Alternate,
        PlaybackDirection::ALTERNATE_REVERSE => CSSPlaybackDirection::AlternateReverse,
    };
    let fill = match timing.fill_mode {
        FillMode::FORWARDS => CSSFillMode::Forwards,
        FillMode::BACKWARDS => CSSFillMode::Backwards,
        FillMode::BOTH => CSSFillMode::Both,
        FillMode::AUTO | FillMode::NONE => CSSFillMode::None,
    };
    // cpp: timing_function.cc CubicBezierTimingFunction::Preset.
    let easing = match &*timing.timing_function {
        TimingFunction::Linear(_) => CSSTimingFunction::Linear,
        TimingFunction::CubicBezierPreset(preset) => CSSTimingFunction::CubicBezier(match preset {
            EaseType::EASE => [0.25, 0.1, 0.25, 1.0],
            EaseType::EASE_IN => [0.42, 0.0, 1.0, 1.0],
            EaseType::EASE_OUT => [0.0, 0.0, 0.58, 1.0],
            EaseType::EASE_IN_OUT => [0.42, 0.0, 0.58, 1.0],
        }),
        TimingFunction::CubicBezier(values) => CSSTimingFunction::CubicBezier(*values),
        TimingFunction::Steps {
            number_of_steps,
            step_position,
        } => CSSTimingFunction::Steps {
            count: (*number_of_steps).max(1) as u32,
            jump_at_start: matches!(
                step_position,
                StepPosition::START | StepPosition::JUMP_START | StepPosition::JUMP_BOTH
            ),
        },
    };
    let paused =
        *CSSTimingData::GetRepeated(data.PlayStateList(), index) == EAnimPlayState::kPaused;
    CSSAnimationTiming {
        delay: timing.start_delay.time_delay,
        duration: timing.iteration_duration.unwrap_or(0.0),
        iterations: timing.iteration_count,
        direction,
        fill,
        play_state: if paused {
            CSSPlayState::Paused
        } else {
            CSSPlayState::Running
        },
        easing,
    }
}
