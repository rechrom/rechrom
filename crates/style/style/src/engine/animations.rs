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
    CSSTransitionPropertyUpdate, CSSTransitionTiming, ElementCSSAnimationUpdate,
    ElementCSSTransitionUpdate,
};
use layout_style::style::css_timing_data::{
    CSSAnimationData, CSSTimingData, CSSTransitionData, TransitionBehavior, TransitionProperty,
};
use std::collections::BTreeMap;
use style_model::css_registry::{CSSModule, CSS_REGISTRY};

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
    /// Elements a transition update started transitions on (Blink's
    /// ElementAnimations owners with CSSAnimations::transitions_): node id
    /// -> arena index. A superset of the elements with running transitions
    /// (a finished transition leaves the AnimationEngine only); revisited
    /// when the element's style is cleared or it leaves the document.
    transitioning: HashMap<u64, usize>,
    /// The pending per-element transition updates, by node id.
    pending_transitions: BTreeMap<u64, ElementCSSTransitionUpdate>,
}

impl CSSAnimations {
    // This owner produces updates from animation-* and transition-* only.
    // Script animations and their sampled styles have an independent path.
    pub(super) const ENABLED: bool = CSS_REGISTRY.Contains(CSSModule::Animations);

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
        custom_changed: bool,
    ) {
        let animations = |style: &ResolvedNodeStyle| {
            unsafe { style.computed_style_owner.Get().as_ref() }
                .map_or(std::ptr::null_mut(), |style| style.Animations().Get())
        };
        // css_interpolation_type.cc:74-104. The animation boundary carries
        // computed endpoints, so invalidate conversions when their variable
        // environment or the element's length conversion inputs change.
        let conversion_changed = !animations(new).is_null()
            && (custom_changed
                || old.is_some_and(|old| {
                    let old = unsafe { old.computed_style_owner.Get().as_ref() };
                    let new = unsafe { new.computed_style_owner.Get().as_ref() };
                    old.zip(new).is_some_and(|(old, new)| {
                        old.GetFontDescription().ComputedSize()
                            != new.GetFontDescription().ComputedSize()
                            || old.EffectiveZoom() != new.EffectiveZoom()
                    })
                }));
        if conversion_changed {
            self.marked.push(index);
            return;
        }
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
        // CSSAnimations::Cancel (css_animations.cc:3324-3344) also cancels
        // the element's transitions.
        if self.transitioning.remove(&node_id).is_some() {
            self.CancelTransitions(node_id);
        }
    }

    /// Every running transition of `node_id` is cancelled: an update that
    /// lists no property and changes none (css_animations.cc:3064-3073).
    fn CancelTransitions(&mut self, node_id: u64) {
        self.pending_transitions.insert(
            node_id,
            ElementCSSTransitionUpdate {
                node_id,
                properties: Vec::new(),
                listed_properties: Some(Vec::new()),
            },
        );
    }

    pub(super) fn TakePendingUpdate(&mut self) -> CSSAnimationUpdate {
        if !Self::ENABLED {
            return CSSAnimationUpdate::default();
        }
        CSSAnimationUpdate {
            elements: std::mem::take(&mut self.pending)
                .into_iter()
                .map(|(node_id, animations)| ElementCSSAnimationUpdate {
                    node_id,
                    animations,
                })
                .collect(),
            transitions: std::mem::take(&mut self.pending_transitions)
                .into_values()
                .collect(),
        }
    }

    /// StyleResolver::ApplyAnimatedStyle -> CSSAnimations::
    /// CalculateTransitionUpdate (css_animations.cc:2964-3077) for the
    /// element at `index` whose style recalc committed `new` over `old`:
    /// the before-change style is the old style's base computed style, the
    /// after-change style the new style's (StyleBuilder::
    /// GetBaseComputedStyle, before the transition interpolations apply).
    /// The running-transition half runs in the AnimationEngine
    /// (`animation::css_transitions`).
    ///
    /// `animation_style_recalc` (css_animations.cc:2984-2986): the element
    /// is restyled only because its own animation sample changed
    /// (ElementAnimations::IsAnimationStyleChange). Transitions are not
    /// triggered by changes caused by animations: no transition starts and
    /// no unlisted one is cancelled (css_animations.cc:3022, 3067-3069); an
    /// inactive one finishes at the element's next transition update.
    pub(super) fn TransitionStyleChanged(
        &mut self,
        document: &Document,
        index: usize,
        old: Option<&ResolvedNodeStyle>,
        new: &ResolvedNodeStyle,
        animation_style_recalc: bool,
    ) {
        if animation_style_recalc {
            return;
        }
        fn computed(resolved: &ResolvedNodeStyle) -> Option<&ComputedStyle> {
            unsafe { resolved.computed_style_owner.Get().as_ref() }
        }
        let Some(new_style) = computed(new) else {
            return;
        };
        let after = unsafe { &*new_style.GetBaseComputedStyleOrThis() };
        let transition_data = unsafe { after.Transitions().Get().as_ref() };
        let node_id = document.Node(index).Id();
        let has_transitions = self.transitioning.contains_key(&node_id);
        // No CSSTransitionData ("transition: all 0s") and no running
        // transition: nothing to start or cancel.
        if transition_data.is_none() && !has_transitions {
            return;
        }
        // css_animations.cc:3016-3020: only @starting-style may transition
        // before rendering began (Rechrom has no @starting-style). A
        // Document without a RenderBlockingResourceManager never records
        // the begin (Rechrom keeps rendering_has_begun_ on that owner); it
        // renders from its first lifecycle.
        let rendering_had_begun = document.RenderingHasBegun()
            || document.GetRenderBlockingResourceManager().is_none();
        let old_style = old.and_then(computed).filter(|_| rendering_had_begun);
        let Some(old_style) = old_style else {
            if has_transitions {
                self.transitioning.remove(&node_id);
                self.CancelTransitions(node_id);
            }
            return;
        };
        let before = unsafe { &*old_style.GetBaseComputedStyleOrThis() };
        // Equal before-change and after-change styles change no property
        // and keep the transition-property list.
        if before == after {
            return;
        }
        let update =
            CalculateTransitionUpdate(document, index, node_id, before, after, transition_data);
        if update.properties.is_empty() && (update.listed_properties.is_none() || !has_transitions) {
            return;
        }
        if !update.properties.is_empty() {
            self.transitioning.insert(node_id, index);
        }
        match self.pending_transitions.entry(node_id) {
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                // A second recalc of the element in the same style update.
                let pending = entry.get_mut();
                pending.properties.extend(update.properties);
                pending.listed_properties = update.listed_properties;
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(update);
            }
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
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) {
        let Some(animations) = self.css_animations.first_mut() else {
            return;
        };
        // Element::DetachLayoutTree -> CSSAnimations::Cancel for the
        // transitioning elements that left the document (or whose arena
        // slot now holds another node).
        if !animations.transitioning.is_empty() {
            let gone = animations
                .transitioning
                .iter()
                .filter(|&(&node_id, &index)| {
                    document.FindNodeById(node_id) != Some(index) || !ConnectedElement(document, index)
                })
                .map(|(&node_id, _)| node_id)
                .collect::<Vec<_>>();
            for node_id in gone {
                animations.transitioning.remove(&node_id);
                animations.CancelTransitions(node_id);
            }
        }
        if animations.animated.is_empty() && animations.marked.is_empty() {
            return;
        }
        let mut trace = browser_tracing::span("style", "StyleEngine.CalculateAnimationUpdate");
        // Element::DetachLayoutTree -> CSSAnimations::Cancel for animated
        // elements that are no longer connected (or whose arena slot now
        // holds another node).
        let gone = animations
            .animated
            .iter()
            .filter(|&(&node_id, &index)| {
                document.FindNodeById(node_id) != Some(index) || !ConnectedElement(document, index)
            })
            .map(|(&node_id, _)| node_id)
            .collect::<Vec<_>>();
        for node_id in &gone {
            animations.animated.remove(node_id);
            animations.pending.insert(*node_id, Vec::new());
        }
        let mut keyframes = KeyframesRules::Collect(self, document, media);
        let animations = self.css_animations.first_mut().unwrap();
        let signature = keyframes
            .rule_sets
            .iter()
            .map(|(scope, rules)| (*scope, Rc::as_ptr(rules) as usize))
            .collect::<Vec<_>>();
        let marked = std::mem::take(&mut animations.marked);
        let visit = if signature != animations.keyframes_rule_sets {
            // The active @keyframes rules changed: every animated element
            // recomputes against the new rules.
            animations.keyframes_rule_sets = signature;
            let mut visit = animations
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
            let animations = self.css_animations.first_mut().unwrap();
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
                animations.animated.insert(node_id, index).is_some()
            } else {
                animations.animated.remove(&node_id).is_some()
            };
            if !names_animations && !was_animated {
                continue;
            }
            let definitions = style.zip(data).map_or_else(Vec::new, |(style, data)| {
                let base = unsafe { &*style.GetBaseComputedStyleOrThis() };
                CalculateAnimationUpdate(
                    self,
                    document,
                    index,
                    node_id,
                    data,
                    &keyframes,
                    base,
                    environment_variables,
                )
            });
            self.css_animations
                .first_mut()
                .unwrap()
                .pending
                .insert(node_id, definitions);
        }
        trace.set("pending", self.css_animations[0].pending.len() as f64);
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
            let Some(rules) = engine.rule_set_cache.ActiveRules().RuleSetForSheet(sheet).cloned() else {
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
    engine: &DocumentStyleEngine,
    document: &Document,
    index: usize,
    node_id: u64,
    data: &CSSAnimationData,
    keyframes: &KeyframesRules,
    base: &ComputedStyle,
    environment_variables: Option<&dyn EnvironmentVariableResolver>,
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
        let frames = KeyframesForRule(rule, base, |property| {
            engine
                .ResolveSerializationValue(
                    document,
                    index,
                    &property.Name(),
                    property.ValueRef(),
                    environment_variables,
                )
                .ok()
                .flatten()
        });
        if frames.is_empty() {
            continue;
        }
        definitions.push(CSSAnimationDefinition {
            key: CSSAnimationKey {
                node_id,
                list_index: list_index as u32,
            },
            name,
            timeline: AnimationTimeline(document, data, list_index, node_id),
            timing: AnimationTiming(data, list_index),
            keyframes: frames,
        });
    }
    definitions
}

/// StyleResolver::CreateCSSKeyframeEffectModel's keyframe list: one
/// keyframe per offset of each StyleRuleKeyframe key (keyframes sharing an
/// offset merge in rule order), sorted by offset. Timeline-range keys
/// (`cover 10%`) still require named keyframe offset resolution.
fn KeyframesForRule(
    rule: &crate::parsed_style_sheet::ConcreteKeyframes,
    base: &ComputedStyle,
    resolve: impl Fn(
        &crate::css_property_value::CSSPropertyValue,
    ) -> Option<style_parser::css_value::ValueRef>,
) -> Vec<CSSKeyframe> {
    use crate::style_rule_keyframe::TimelineNamedRange;
    let mut by_offset = BTreeMap::<u64, Vec<cssom::CSSDeclaration>>::new();
    for keyframe in &rule.keys {
        let properties = keyframe.Properties();
        // cpp: css_interpolation_type.cc:245-280. Resolve var() on the
        // original longhand, including pending shorthand substitutions,
        // before handing the pair to the interpolation type. A relative
        // length must use the same element's conversion data as var().
        let declarations = properties
            .WithPropertySet(|set| {
                use crate::css_primitive_value::UnitType;
                use style_parser::css_value::CSSValuePayload;
                set.Properties().iter().map(|property| {
                    let value = property.Value();
                    let needs_conversion = !property.Name().IsCustomProperty() && (
                        value.IsUnparsedDeclaration() || value.IsPendingSubstitutionValue()
                        || value.IsMathFunctionValue()
                        || matches!(value.Payload(), CSSValuePayload::kNumericLiteralClass(n)
                            if n.IsLength() && n.GetType() != UnitType::kPixels)
                    );
                    let resolved = needs_conversion.then(|| resolve(property)).flatten();
                    if resolved.is_none() && value.IsPendingSubstitutionValue() {
                        // Its CSS text is empty. Preserve the original shorthand
                        // for the existing cascade if conversion is unavailable.
                        return None;
                    }
                    Some(cssom::CSSDeclaration {
                        property: property.Name().RegisteredName().Utf8(),
                        value: resolved.as_deref().unwrap_or(value).CssText().Utf8(),
                        important: property.IsImportant(),
                    })
                }).collect::<Option<Vec<_>>>()
            })
            .unwrap_or_else(|| {
                crate::style_sheet_projection::ProjectKeyframeDeclarations(&properties)
            });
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
    // KeyframeEffectModelBase::PropertySpecificKeyframeGroup::
    // AddSyntheticKeyframeIfRequired. Each property has its own endpoints.
    // Snapshot the unanimated value for both document and compositor sampling.
    let mut endpoints = BTreeMap::new();
    for (&offset, declarations) in &by_offset {
        for declaration in declarations.iter().filter(|d| !d.important) {
            let pair = endpoints.entry(declaration.property.as_str()).or_insert((false, false));
            pair.0 |= f64::from_bits(offset) == 0.0;
            pair.1 |= f64::from_bits(offset) == 1.0;
        }
    }
    let mut start = Vec::new();
    let mut end = Vec::new();
    for (name, (has_start, has_end)) in endpoints {
        if has_start && has_end {
            continue;
        }
        use crate::css_property_names::FindProperty;
        let Some(entry) = FindProperty(name.as_bytes()) else {
            continue;
        };
        let id = entry.UnresolvedId();
        let Some(value) = ComputedValueText(id, base) else {
            continue;
        };
        let neutral = cssom::CSSDeclaration { property: name.to_owned(), value, important: false };
        if !has_start {
            start.push(neutral.clone());
        }
        if !has_end {
            end.push(neutral);
        }
    }
    for (offset, declarations) in [(0.0_f64, start), (1.0_f64, end)] {
        if !declarations.is_empty() {
            by_offset.entry(offset.to_bits()).or_default().extend(declarations);
        }
    }
    let mut keyframes = by_offset
        .into_iter()
        .map(|(offset, declarations)| CSSKeyframe {
            offset: f64::from_bits(offset),
            declarations,
        })
        .collect::<Vec<_>>();
    // BTreeMap already orders finite [0, 1] offsets by their IEEE bits.
    // Only -0.0 sorts last by bits and first by total_cmp. Keep it distinct.
    if keyframes.last().is_some_and(|frame| frame.offset.is_sign_negative()) {
        keyframes.rotate_right(1);
    }
    keyframes
}

// cpp: css_animations.cc:933-978,1516-1538,1903-1917. The document timeline
// is selected only by auto. Until name lookup and view geometry are carried
// by the animation boundary, unresolved timelines cannot run on its clock.
fn AnimationTimeline(
    document: &Document,
    data: &CSSAnimationData,
    index: usize,
    node_id: u64,
) -> animation::CSSAnimationTimeline {
    use animation::{CSSAnimationTimeline, ScrollTimelineSource};
    use layout_style::style::css_timing_data::StyleTimeline;
    use style_values::{CSSValueID, TimelineScroller};
    match data.GetTimeline(index) {
        StyleTimeline::Keyword(CSSValueID::kAuto) => CSSAnimationTimeline::Document,
        StyleTimeline::Scroll { scroller, axis } => CSSAnimationTimeline::Scroll {
            source: ScrollTimelineSource {
                node_id: if *scroller == TimelineScroller::kRoot {
                    document.Node(document.Root()).Id()
                } else {
                    node_id
                },
                scroller: *scroller,
                axis: *axis,
            },
            range_start: CSSTimingData::GetRepeated(data.RangeStartList(), index)
                .as_ref()
                .map(|value| value.offset.clone()),
            range_end: CSSTimingData::GetRepeated(data.RangeEndList(), index)
                .as_ref()
                .map(|value| value.offset.clone()),
            auto_duration: CSSTimingData::GetRepeated(data.DurationList(), index).is_none(),
        },
        StyleTimeline::Keyword(_) | StyleTimeline::Name(_) => CSSAnimationTimeline::Null,
        StyleTimeline::View { .. } => CSSAnimationTimeline::Inactive,
    }
}

/// CSSAnimationData::ConvertToTiming (css_animation_data.cc) for the
/// animation at `index`, with the play state, as the AnimationEngine's
/// timing value.
fn AnimationTiming(data: &CSSAnimationData, index: usize) -> CSSAnimationTiming {
    use animation::{CSSFillMode, CSSPlayState, CSSPlaybackDirection};
    use layout_style::style::{
        computed_style_constants::EAnimPlayState,
        css_timing_data::{FillMode, PlaybackDirection},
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
    let easing = AnimationTimingFunction(&timing.timing_function);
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

/// A computed timing function as the AnimationEngine's easing.
// cpp: timing_function.cc CubicBezierTimingFunction::Preset.
fn AnimationTimingFunction(
    function: &layout_style::style::css_timing_data::TimingFunction,
) -> animation::CSSTimingFunction {
    use animation::CSSTimingFunction;
    use layout_style::style::css_timing_data::{EaseType, StepPosition, TimingFunction};
    match function {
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
    }
}

/// CSSTransitionData::ConvertToTiming (css_transition_data.cc:24-30) for
/// the transition-list entry at `index`.
fn TransitionTiming(data: &CSSTransitionData, index: usize) -> CSSTransitionTiming {
    let timing = data.ConvertToTiming(index);
    CSSTransitionTiming {
        delay: timing.start_delay.time_delay,
        duration: timing.iteration_duration.unwrap_or(0.0),
        easing: AnimationTimingFunction(&timing.timing_function),
    }
}

/// CSSAnimations::IsAnimationAffectingProperty (css_animations.cc:3718-3723):
/// the animation-* / transition-* properties are never transitioned.
fn IsAnimationAffectingProperty(property: CSSPropertyID) -> bool {
    crate::properties::css_property::CSSProperty::Get(property).IsAnimationProperty()
}

/// PropertiesForTransitionAll (css_animations.cc:1017-1071): the
/// web-exposed longhands `transition-property: all` covers, the
/// interpolable ones unless `with_discrete`. The computable property list is
/// the web-exposed longhand list (CSSComputedStyleDeclaration's).
fn PropertiesForTransitionAll(with_discrete: bool) -> &'static [CSSPropertyID] {
    use crate::properties::css_property::CSSProperty;
    use std::sync::OnceLock;
    static NORMAL: OnceLock<Vec<CSSPropertyID>> = OnceLock::new();
    static DISCRETE: OnceLock<Vec<CSSPropertyID>> = OnceLock::new();
    let compute = |with_discrete: bool| {
        crate::css_property_names::RegisteredComputableProperties
            .iter()
            .copied()
            .filter(|&id| {
                // transition: all never expands to these
                // (css_animations.cc:1023-1033).
                if matches!(
                    id,
                    CSSPropertyID::kWebkitPerspectiveOriginX
                        | CSSPropertyID::kWebkitPerspectiveOriginY
                        | CSSPropertyID::kWebkitTransformOriginX
                        | CSSPropertyID::kWebkitTransformOriginY
                        | CSSPropertyID::kWebkitTransformOriginZ
                        | CSSPropertyID::kAll
                ) {
                    return false;
                }
                let property = CSSProperty::Get(id);
                CSS_REGISTRY.HasBuiltin(id)
                    && property.IsProperty()
                    && (with_discrete || property.IsInterpolable())
                    && !property.IsShorthand()
                    && !IsAnimationAffectingProperty(id)
            })
            .collect::<Vec<_>>()
    };
    if with_discrete {
        DISCRETE.get_or_init(|| compute(true))
    } else {
        NORMAL.get_or_init(|| compute(false))
    }
}

/// The property's computed value text (CSSProperty::
/// CSSValueFromComputedStyle at CSSValuePhase::kComputedValue, the
/// keyframe value of AnimationUtils::KeyframeValueFromComputedStyle);
/// `None` for a property the computed-value dispatch does not carry.
fn ComputedValueText(property: CSSPropertyID, style: &ComputedStyle) -> Option<std::string::String> {
    use crate::css_computed_style_declaration::{CSSValueFromComputedStyle, ComputedStyleValueOptions};
    let options = ComputedStyleValueOptions {
        value_phase: style_model::properties::css_property::CSSValuePhase::kComputedValue,
        ..Default::default()
    };
    CSSValueFromComputedStyle(property, style, options)
        .ok()
        .map(|value| value.CssText().Utf8())
}

/// EnsureAfterChangeStyleIfNecessary's ancestor walk
/// (css_animations.cc:3260-3294): when an ancestor whose value the element
/// inherits (`value` all the way up) animates or transitions `property`
/// (its sampled declarations name it), the after-change value is that
/// ancestor's base (after-change) value, as EnsureAfterChangeStyle
/// re-resolves the chain with ResolveBaseStyle.
fn AncestorAfterChangeInheritedValue(
    document: &Document,
    index: usize,
    property: CSSPropertyID,
    name: &str,
    value: &str,
) -> Option<std::string::String> {
    let names_property = |samples: &BTreeMap<u64, Vec<cssom::CSSDeclaration>>| {
        samples
            .values()
            .flatten()
            .any(|declaration| declaration.property == name)
    };
    let mut ancestor = document.FlatTreeParent(index);
    while let Some(current) = ancestor {
        if document.Node(current).Type() != DOMNodeType::kElement {
            return None;
        }
        let style = document
            .ResolvedStyleFor(current)
            .and_then(|resolved| unsafe { resolved.computed_style_owner.Get().as_ref() })?;
        // The value was overridden below this ancestor: no ancestor
        // animation reaches the element.
        if ComputedValueText(property, style).as_deref() != Some(value) {
            return None;
        }
        let ancestor_id = document.Node(current).Id();
        if names_property(document.TransitionStyles(ancestor_id))
            || names_property(document.AnimationStyles(ancestor_id))
        {
            let base = unsafe { &*style.GetBaseComputedStyleOrThis() };
            return ComputedValueText(property, base);
        }
        ancestor = document.FlatTreeParent(current);
    }
    None
}

/// CSSAnimations::CalculateTransitionUpdate's comparison half
/// (css_animations.cc:3022-3073 with CalculateTransitionUpdateForProperty,
/// ...ForStandardProperty and ...ForPropertyHandle up to the running-
/// transition test) for one element: each listed longhand (a shorthand's
/// longhands, `all`'s PropertiesForTransitionAll, logical properties
/// resolved to physical against the after-change writing direction) whose
/// before-change and after-change computed values differ. A property a CSS
/// animation of the element animates is blocked
/// (CanCalculateTransitionUpdateForProperty). Custom properties
/// (kTransitionUnknownProperty) and display / content-visibility / overlay
/// (discrete, needing allow-discrete rendering of display:none) are not
/// transitioned here.
fn CalculateTransitionUpdate(
    document: &Document,
    index: usize,
    node_id: u64,
    before: &ComputedStyle,
    after: &ComputedStyle,
    transition_data: Option<&CSSTransitionData>,
) -> ElementCSSTransitionUpdate {
    use crate::css_property_names::{RegisteredPropertyName, ResolveCSSPropertyID};
    use style_model::properties::css_direction_aware_resolver::ResolvePhysical;
    let writing_direction = after.GetWritingDirection();
    let animated = document.AnimationStyles(node_id);
    let mut properties = Vec::new();
    let mut listed = Some(Vec::new());
    let mut consider = |longhand: CSSPropertyID,
                        timing: Option<&CSSTransitionTiming>,
                        allow_discrete: bool,
                        listed: &mut Option<Vec<std::string::String>>| {
        if !CSS_REGISTRY.HasBuiltin(longhand) || IsAnimationAffectingProperty(longhand) {
            return;
        }
        let physical = ResolvePhysical(longhand, writing_direction);
        let Some(name) = RegisteredPropertyName(physical) else { return };
        if let Some(listed) = listed {
            listed.push(name.to_owned());
        }
        if matches!(
            physical,
            CSSPropertyID::kDisplay | CSSPropertyID::kContentVisibility | CSSPropertyID::kOverlay
        ) {
            return;
        }
        if animated
            .values()
            .flatten()
            .any(|declaration| declaration.property == name)
        {
            return;
        }
        let (Some(before_value), Some(mut after_value)) =
            (ComputedValueText(physical, before), ComputedValueText(physical, after))
        else {
            return;
        };
        // CalculateAfterChangeStyle / EnsureAfterChangeStyleIfNecessary
        // (css_animations.cc:3248-3322): an inherited value an ancestor
        // animates or transitions is the ancestor's after-change (base)
        // value in the after-change style.
        if crate::properties::css_property::CSSProperty::Get(physical).IsInherited() {
            if let Some(base) =
                AncestorAfterChangeInheritedValue(document, index, physical, name, &after_value)
            {
                after_value = base;
            }
        }
        if before_value == after_value {
            return;
        }
        properties.push(CSSTransitionPropertyUpdate {
            property: name.to_owned(),
            before: before_value,
            after: after_value,
            timing: timing.cloned(),
            allow_discrete,
        });
    };
    match transition_data {
        Some(data) => {
            for (index, entry) in data.PropertyList().iter().enumerate() {
                let TransitionProperty::Known(id) = entry else {
                    // `none` lists nothing; custom properties are not
                    // transitioned here.
                    continue;
                };
                let allow_discrete = *CSSTimingData::GetRepeated(data.BehaviorList(), index)
                    == TransitionBehavior::kAllowDiscrete;
                let timing = TransitionTiming(data, index);
                let resolved = ResolveCSSPropertyID(*id);
                if resolved == CSSPropertyID::kAll {
                    // `all` cancels no unlisted transition.
                    listed = None;
                    for &longhand in PropertiesForTransitionAll(allow_discrete) {
                        consider(longhand, Some(&timing), allow_discrete, &mut None);
                    }
                    continue;
                }
                let longhands = style_model::property_metadata::ShorthandFor(resolved);
                let longhands = if longhands.is_empty() {
                    std::slice::from_ref(&resolved)
                } else {
                    longhands
                };
                for &longhand in longhands {
                    consider(longhand, Some(&timing), allow_discrete, &mut listed);
                }
            }
        }
        // !transition_data implies "transition: all 0s": running
        // transitions whose end value changed are cancelled, none starts
        // (css_animations.cc:3054-3061, 2607-2611).
        None => {
            listed = None;
            for &longhand in PropertiesForTransitionAll(false) {
                consider(longhand, None, false, &mut None);
            }
        }
    }
    ElementCSSTransitionUpdate {
        node_id,
        properties,
        listed_properties: listed,
    }
}
