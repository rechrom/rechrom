//! Compute candidate curves, retaining relative lengths until Paint binds the element.
use animation_data::{CSSAnimationDefinition, CSSAnimationKey, CSSAnimationTiming};
use compositor_animation::keyframed_animation_curve::{
    CanInterpolateTransformOperations, TransformOperation, TransformOperations,
};
use foundation::{FloatValueForLength, LayoutSize, Length};
use std::collections::BTreeSet;
use std::time::Instant;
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
    pub(crate) fn DependentBoxSize(&self, reference: Option<LayoutSize>) -> Option<LayoutSize> {
        Some(LayoutSize {
            width: if self.depends_on_width {
                reference?.width
            } else {
                0.0
            },
            height: if self.depends_on_height {
                reference?.height
            } else {
                0.0
            },
        })
    }

    // ToGfxTransformOperations (animation_translation_util.cc:41-72).
    pub fn Resolve(&self, size: LayoutSize) -> Vec<(f64, TransformOperations)> {
        self.keyframes
            .iter()
            .map(|(offset, operations)| {
                let values = operations
                    .iter()
                    .map(|operation| match operation {
                        KeyframeTransformOperation::Translate { x, y, z } => {
                            TransformOperation::Translate {
                                x: FloatValueForLength(x, size.width as f32) as f64,
                                y: FloatValueForLength(y, size.height as f32) as f64,
                                z: *z,
                            }
                        }
                        KeyframeTransformOperation::Fixed(value) => value.clone(),
                    })
                    .collect();
                (*offset, values)
            })
            .collect()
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
                    y: arguments
                        .get(1)
                        .map_or(Some(x), |value| ParseNumber(value))?,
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

pub(crate) fn CompositorCurves(
    definition: &CSSAnimationDefinition,
) -> Option<Vec<CompositorPropertyCurve>> {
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
                let Some(value) = frame
                    .declarations
                    .iter()
                    .rev()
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
