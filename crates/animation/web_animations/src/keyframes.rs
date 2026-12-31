//! KeyframeEffect and KeyframeEffectModelBase. The retained effect owns
//! its neutral values. Sampling borrows them from the same effect.
use crate::timing::{LimitDirection, ScriptTiming, ScriptTimingFunction};
use cssom::CSSDeclaration;

/// EffectModel::CompositeOperation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptComposite {
    Replace,
    Add,
    Accumulate,
}

/// One StringKeyframe (string_keyframe.h) after EffectInput::Convert.
#[derive(Clone, Debug)]
pub struct ScriptKeyframe {
    pub offset: Option<f64>,
    pub easing: ScriptTimingFunction,
    pub composite: Option<ScriptComposite>,
    /// The (CSS property name, value) pairs as set
    /// (StringKeyframe::SetCSSPropertyValue), for getKeyframes().
    pub properties: Vec<(String, String)>,
    /// The parsed longhand declarations the pairs expand to.
    pub declarations: Vec<CSSDeclaration>,
}

/// KeyframeEffect (keyframe_effect.h) state the engine owns.
pub(crate) struct ScriptEffect {
    pub(crate) target: Option<u64>,
    pub(crate) keyframes: Vec<ScriptKeyframe>,
    /// The underlying (neutral keyframe) values of properties that lack a
    /// 0% or 100% keyframe, read when the keyframes were set.
    pub(crate) neutral: Vec<CSSDeclaration>,
    pub(crate) timing: ScriptTiming,
    pub(crate) composite: ScriptComposite,
    pub(crate) animation: Option<u64>,
}

/// KeyframeEffectModelBase::GetComputedOffsets (keyframe_effect_model.cc):
/// missing offsets are spaced evenly between their resolved neighbours, the
/// first defaults to 0 and the last (or a sole keyframe) to 1.
pub fn ComputedOffsets(keyframes: &[ScriptKeyframe]) -> Vec<f64> {
    let count = keyframes.len();
    let mut result: Vec<Option<f64>> = keyframes.iter().map(|keyframe| keyframe.offset).collect();
    if count == 0 {
        return Vec::new();
    }
    if count > 1 && result[0].is_none() {
        result[0] = Some(0.0);
    }
    if result[count - 1].is_none() {
        result[count - 1] = Some(1.0);
    }
    let mut last_index = 0;
    for index in 1..count {
        if let Some(offset) = result[index] {
            let start = result[last_index].unwrap_or(0.0);
            let span = (index - last_index) as f64;
            for between in last_index + 1..index {
                result[between] =
                    Some(start + (offset - start) * (between - last_index) as f64 / span);
            }
            last_index = index;
        }
    }
    result
        .into_iter()
        .map(|offset| offset.unwrap_or(0.0))
        .collect()
}

/// The interpolation of one property between two keyframe values: the
/// engine's numeric template interpolation, or the discrete animation
/// type (the 50% flip) for values it cannot interpolate and for
/// unregistered custom properties.
fn InterpolateValue(property: &str, start: &str, end: &str, fraction: f64) -> String {
    if !property.starts_with("--") {
        if let Some(value) =
            animation_data::interpolation::InterpolateCSSValue(property, start, end, fraction)
        {
            return value;
        }
    }
    if fraction < 0.5 { start } else { end }.to_owned()
}

impl ScriptEffect {
    /// KeyframeEffectModelBase::Sample at transformed progress `fraction`:
    /// per property the keyframe interval whose [apply_from, apply_to)
    /// range holds the fraction (the first interval extends to -inf and the
    /// last to +inf, keyframe_effect_model.cc
    /// EnsureInterpolationEffectPopulated), eased by its start keyframe's
    /// easing.
    pub(crate) fn Sample(&self, fraction: f64) -> Vec<CSSDeclaration> {
        let offsets = ComputedOffsets(&self.keyframes);
        let mut properties = Vec::<String>::new();
        for keyframe in &self.keyframes {
            for declaration in &keyframe.declarations {
                if !declaration.important && !properties.contains(&declaration.property) {
                    properties.push(declaration.property.clone());
                }
            }
        }
        let mut result = Vec::new();
        for property in properties {
            let mut frames: Vec<(f64, &str, &ScriptTimingFunction)> = Vec::new();
            for (keyframe, offset) in self.keyframes.iter().zip(&offsets) {
                if let Some(declaration) =
                    keyframe.declarations.iter().rev().find(|declaration| {
                        declaration.property == property && !declaration.important
                    })
                {
                    frames.push((*offset, declaration.value.as_str(), &keyframe.easing));
                }
            }
            let linear = ScriptTimingFunction::default();
            let neutral = self
                .neutral
                .iter()
                .find(|declaration| declaration.property == property)
                .map(|declaration| declaration.value.as_str());
            if frames.first().is_some_and(|frame| frame.0 != 0.0) {
                let Some(value) = neutral else { continue };
                frames.insert(0, (0.0, value, &linear));
            }
            if frames.last().is_some_and(|frame| frame.0 != 1.0) {
                let Some(value) = neutral else { continue };
                frames.push((1.0, value, &linear));
            }
            if frames.len() < 2 {
                continue;
            }
            let last = frames.len() - 2;
            let mut chosen = None;
            for index in 0..=last {
                let start = frames[index].0;
                let end = frames[index + 1].0;
                let apply_from = if index == 0 { f64::NEG_INFINITY } else { start };
                let apply_to = if index == last { f64::INFINITY } else { end };
                if apply_from == apply_to {
                    continue;
                }
                if fraction >= apply_from && fraction < apply_to {
                    chosen = Some(index);
                    break;
                }
            }
            let Some(index) = chosen else { continue };
            let (start_offset, start_value, easing) = frames[index];
            let (end_offset, end_value, _) = frames[index + 1];
            let local = if end_offset == start_offset {
                if fraction < start_offset {
                    0.0
                } else {
                    1.0
                }
            } else {
                (fraction - start_offset) / (end_offset - start_offset)
            };
            let eased = easing.Evaluate(local, LimitDirection::Right);
            result.push(CSSDeclaration {
                value: InterpolateValue(&property, start_value, end_value, eased),
                property,
                important: false,
            });
        }
        result
    }
}

/// The properties of `keyframes` that lack a 0% or 100% keyframe: they
/// need the underlying value as their neutral keyframe
/// (KeyframeEffectModelBase's neutral keyframes).
pub fn PropertiesNeedingNeutral(keyframes: &[ScriptKeyframe]) -> Vec<String> {
    {
        let offsets = ComputedOffsets(keyframes);
        let mut result = Vec::<String>::new();
        let mut seen = Vec::<String>::new();
        for keyframe in keyframes {
            for declaration in &keyframe.declarations {
                if !seen.contains(&declaration.property) {
                    seen.push(declaration.property.clone());
                }
            }
        }
        for property in seen {
            let present = keyframes
                .iter()
                .zip(&offsets)
                .filter(|(keyframe, _)| {
                    keyframe
                        .declarations
                        .iter()
                        .any(|declaration| declaration.property == property)
                })
                .map(|(_, offset)| *offset)
                .collect::<Vec<_>>();
            if present.first() != Some(&0.0) || present.last() != Some(&1.0) {
                result.push(property);
            }
        }
        result
    }
}
