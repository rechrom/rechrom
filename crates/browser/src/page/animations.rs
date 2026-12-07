//! CSS animation synchronization between Style and the animation engine.
use super::*;

/// CSS animation timing and synchronization.
impl PageState {
    pub(super) fn ParseCSSKeyframeOffsets(value: &str) -> Vec<f64> {
        value
            .split(',')
            .filter_map(|value| {
                let value = value.trim();
                if value.eq_ignore_ascii_case("from") {
                    return Some(0.0);
                }
                if value.eq_ignore_ascii_case("to") {
                    return Some(1.0);
                }
                value
                    .strip_suffix('%')
                    .and_then(|value| value.trim().parse::<f64>().ok())
                    .map(|value| value / 100.0)
                    .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
            })
            .collect()
    }

    pub(super) fn CSSAnimationTiming(
        data: &layout_style::style::css_timing_data::CSSAnimationData,
        index: usize,
    ) -> animation::CSSAnimationTiming {
        use animation::{CSSFillMode, CSSPlayState, CSSPlaybackDirection, CSSTimingFunction};
        use layout_style::style::{
            computed_style_constants::EAnimPlayState,
            css_timing_data::{
                EaseType, FillMode, PlaybackDirection, StepPosition, TimingFunction,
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
        let easing = match &*timing.timing_function {
            TimingFunction::Linear(_) => CSSTimingFunction::Linear,
            TimingFunction::CubicBezierPreset(preset) => {
                CSSTimingFunction::CubicBezier(match preset {
                    EaseType::EASE => [0.25, 0.1, 0.25, 1.0],
                    EaseType::EASE_IN => [0.42, 0.0, 1.0, 1.0],
                    EaseType::EASE_OUT => [0.0, 0.0, 0.58, 1.0],
                    EaseType::EASE_IN_OUT => [0.42, 0.0, 0.58, 1.0],
                })
            }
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
        animation::CSSAnimationTiming {
            delay: timing.start_delay.time_delay,
            duration: timing.iteration_duration.unwrap_or(0.0),
            iterations: timing.iteration_count,
            direction,
            fill,
            play_state: if *layout_style::style::css_timing_data::CSSTimingData::GetRepeated(
                data.PlayStateList(),
                index,
            ) == EAnimPlayState::kPaused
            {
                CSSPlayState::Paused
            } else {
                CSSPlayState::Running
            },
            easing,
        }
    }

    /// Synchronize CSSAnimationUpdate after style recalc, before layout.
    ///
    /// Chromium source: css_animations.cc CalculateAnimationUpdate consumes
    /// the element's computed CSSAnimationData and the winning @keyframes rule;
    /// CSSAnimations::MaybeApplyPendingUpdate then publishes sampled animation
    /// declarations at the animation cascade origin. Keep the same ownership
    /// split here: Style owns the computed lists/rules, Animation owns time and
    /// sampling, and Document owns the sampled cascade declarations.
    pub(super) fn SynchronizeCSSAnimations(&self) -> bool {
        use animation::{CSSAnimationDefinition, CSSAnimationKey, CSSKeyframe};
        let _trace = browser_tracing::span("lifecycle", "Page.SynchronizeCSSAnimations");

        let media_data = crate::page::lifecycle::style_step::MediaValuesForLayout(
            &self.constraints.borrow(),
            self.preferred_color_scheme.get(),
            self.forced_colors.get(),
        );
        let media = style::media_queries::MediaValuesCached::new(&media_data);
        let definitions =
            {
                let current_main = self.main.Current();
                let owner = current_main.document.borrow();
                let document = owner.GetDocument();
                let mut rules = HashMap::<&str, &cssom::CSSKeyframesRule>::new();
                for sheet in document.ActiveStyleSheetsAllScopes() {
                    if !sheet
                        .owner_media_conditions
                        .iter()
                        .all(|query| document_resources::responsive_image::ResponsiveMediaMatches(query, &media))
                    {
                        continue;
                    }
                    for rule in &sheet.keyframes {
                        if rule.media_conditions.iter().all(|query| {
                            document_resources::responsive_image::ResponsiveMediaMatches(query, &media)
                        }) {
                            // ActiveStyleSheetsAllScopes is in cascade/source order;
                            // the last winning name has the same replacement rule as
                            // StyleEngine::KeyframeStylesForAnimation for ordinary
                            // document-scoped author sheets.
                            rules.insert(rule.name.as_str(), rule);
                        }
                    }
                }

                let mut definitions = Vec::new();
                for node in 0..document.NodeCount() {
                    let Some(resolved) = document.ResolvedStyleFor(node) else {
                        continue;
                    };
                    let style = unsafe { &*resolved.computed_style_owner.Get() };
                    let animations = style.Animations().Get();
                    if animations.is_null() {
                        continue;
                    }
                    let animations = unsafe { &*animations };
                    for (list_index, name) in animations.NameList().iter().enumerate() {
                        let name = name.Get();
                        if name.is_null() {
                            continue;
                        }
                        let name = unsafe { &*name }.GetName().Utf8();
                        let Some(rule) = rules.get(name.as_str()) else {
                            continue;
                        };
                        let mut keyframes = BTreeMap::<u64, Vec<cssom::CSSDeclaration>>::new();
                        for keyframe in &rule.keyframes {
                            let declarations = if keyframe.declarations.is_empty() {
                                style::ParseCSSDeclarationList(&keyframe.declaration_text)
                            } else {
                                keyframe.declarations.clone()
                            };
                            for offset in Self::ParseCSSKeyframeOffsets(&keyframe.key_text) {
                                keyframes
                                    .entry(offset.to_bits())
                                    .or_default()
                                    .extend(declarations.iter().cloned());
                            }
                        }
                        let mut keyframes = keyframes
                            .into_iter()
                            .map(|(offset, declarations)| CSSKeyframe {
                                offset: f64::from_bits(offset),
                                declarations,
                            })
                            .collect::<Vec<_>>();
                        keyframes.sort_by(|left, right| left.offset.total_cmp(&right.offset));
                        if keyframes.is_empty() {
                            continue;
                        }
                        definitions.push(CSSAnimationDefinition {
                            key: CSSAnimationKey {
                                node_id: document.Node(node).Id(),
                                list_index: list_index as u32,
                            },
                            name,
                            timing: Self::CSSAnimationTiming(animations, list_index),
                            keyframes,
                        });
                    }
                }
                definitions
            };
        let output = self
            .main.Current().animation_engine
            .borrow_mut()
            .ApplyMutation(animation::AnimationMutation::SynchronizeCSSAnimations(
                definitions,
            ))
            .unwrap_or_else(|_| {
                dom::error::invalid_argument("CSS animation synchronization failed")
            });
        // CSSAnimations::MaybeApplyPendingUpdate removes or replaces the cc
        // KeyframeModel before the corresponding source effect resumes main-
        // thread sampling. Multiple effects targeting one property require
        // Blink's group-composition path; until that path is translated, keep
        // them on the document sequence instead of choosing one arbitrarily.
        let candidates = self.main.Current().animation_engine.borrow().CompositorCandidates();
        let mut eligible =
            BTreeMap::<(animation::CSSAnimationKey, CompositedPropertyKey), Option<(u64, u64)>>::new();
        for candidate in &candidates {
            for property in candidate.curves.iter().map(CompositedPropertyKey::FromCurve) {
                eligible
                    .entry((candidate.key, property))
                    .and_modify(|value| *value = None)
                    .or_insert(Some((candidate.effect_id, candidate.generation)));
            }
        }
        let mut replacements = Vec::new();
        {
            let current_main = self.main.Current();
            let mut removals = current_main.pending_property_animation_removals.borrow_mut();
            self.main.Current().compositor_driven_animations
                .borrow_mut()
                .retain(|(key, property), installed| {
                    let current = eligible
                        .get(&(*key, *property))
                        .and_then(|candidate| *candidate);
                    let Some((effect_id, generation)) = current else {
                        removals.insert(installed.identity);
                        return false;
                    };
                    if installed.identity != CompositorAnimationIdentity(effect_id, *property) {
                        removals.insert(installed.identity);
                        return false;
                    }
                    if installed.generation == generation {
                        return true;
                    }
                    let Some(candidate) = candidates.iter().find(|candidate| {
                        candidate.key == *key && candidate.generation == generation
                    }) else {
                        removals.insert(installed.identity);
                        return false;
                    };
                    let binding = paint::artifact::CompositedAnimationPropertyBinding {
                        node_id: key.node_id,
                        property: property.0,
                        element_id: foundation::CompositorElementId::new(installed.element_id),
                    };
                    let start_time = candidate.sample_time.map(|sample_time| {
                        self.compositor_executor.TimeTicks(sample_time)
                            - scroll_animation::TimeDelta::Microseconds(
                                (candidate.local_time * 1_000_000.0) as i64,
                            )
                    });
                    let Some((_, mutation)) =
                        CompositorPropertyAnimationMutation(candidate, &binding, start_time)
                    else {
                        removals.insert(installed.identity);
                        return false;
                    };
                    replacements.push(mutation);
                    installed.generation = generation;
                    true
                });
        }
        self.main.Current().pending_property_animation_replacements
            .borrow_mut()
            .extend(replacements);
        let changed = !output.document.is_empty();
        self.ApplyAnimationOutput(output);
        changed
    }

}
