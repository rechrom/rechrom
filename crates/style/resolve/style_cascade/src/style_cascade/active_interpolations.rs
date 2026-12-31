// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/animation/interpolation.h
// ActiveInterpolationsMap (PropertyHandle -> ActiveInterpolations), the
// animation and transition stacks StyleCascade::AddInterpolations consumes.
#![allow(non_snake_case)]

use style_parser::css_value::ValueRef;
use super::apply::CascadeFallback;
use crate::css_property_name::CSSPropertyName;
use crate::css_property_value::CSSPropertyValue;
use style_model::css_parser_mode::CSSParserMode;
use style_parser::property_parser::ParseDeclarationList;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Style-private representation of Blink's ActiveInterpolationsMap.  The
/// document/animation boundary supplies already sampled replacement
/// declarations; this owner retains their production-parser CSSValues and
/// lets the translated StyleCascade establish animation/transition priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterpolationKind {
    Invalidatable,
    Transition,
}

pub struct ActiveInterpolations {
    pub(crate) property: CSSPropertyName,
    pub(crate) kind: InterpolationKind,
    // Low-to-high composite order. The current cross-package sample contract
    // can represent replacement samples only, so the last effect is the value
    // produced by InvalidatableInterpolation::ApplyStack.
    pub(crate) values: Vec<ValueRef>,
}

#[derive(Clone, Default)]
pub struct ActiveInterpolationsMap {
    pub(crate) entries: Vec<(CSSPropertyName, Rc<ActiveInterpolations>)>,
}

impl ActiveInterpolationsMap {
    pub fn FromEffectValues(
        effects: impl IntoIterator<Item = Vec<CSSPropertyValue>>,
        kind: InterpolationKind,
    ) -> Self {
        let mut stacks = Vec::<(CSSPropertyName, Vec<ValueRef>)>::new();
        for effect in effects {
            // A keyframe effect contributes at most one sampled replacement
            // per expanded longhand. Later declarations in the effect win.
            let mut effect_values =
                Vec::<(CSSPropertyName, ValueRef)>::new();
            for property in effect {
                let name = property.Name();
                if let Some((_, value)) = effect_values
                    .iter_mut()
                    .find(|(candidate, _)| candidate == &name)
                {
                    *value = property.ValueRef();
                } else {
                    effect_values.push((name, property.ValueRef()));
                }
            }
            for (name, value) in effect_values {
                if let Some((_, values)) =
                    stacks.iter_mut().find(|(candidate, _)| candidate == &name)
                {
                    values.push(value);
                } else {
                    stacks.push((name, vec![value]));
                }
            }
        }
        Self {
            entries: stacks
                .into_iter()
                .map(|(property, values)| {
                    let interpolations = Rc::new(ActiveInterpolations {
                        property: property.clone(),
                        kind,
                        values,
                    });
                    (property, interpolations)
                })
                .collect(),
        }
    }

    pub fn FromParsedProperties(
        properties: Vec<CSSPropertyValue>,
        kind: InterpolationKind,
    ) -> Self {
        Self::FromEffectValues([properties], kind)
    }

    pub fn IsEmpty(&self) -> bool {
        self.entries.is_empty()
    }

    /// CSSAnimations::UpdateAnimationFlagsForEffect queries whether each
    /// retained effect affects a known property. The production boundary owns
    /// sampled property stacks rather than AnimationEffect objects, so the
    /// equivalent query is over these canonical CSSPropertyName keys.
    pub fn Affects(&self, property: style_values::CSSPropertyID) -> bool {
        self.entries.iter().any(|(name, _)| name.Id() == property)
    }
}

/// Converts the existing document-owned animation samples to the typed owner
/// consumed by StyleCascade. No CSSOM projection is treated as a computed
/// value: every declaration is accepted again by the production parser.
pub fn ParseAnimationInterpolations(
    effects: &BTreeMap<u64, Vec<cssom::CSSDeclaration>>,
    mode: CSSParserMode,
) -> Result<ActiveInterpolationsMap, Vec<CascadeFallback>> {
    ParseSampledInterpolations(
        effects,
        mode,
        InterpolationKind::Invalidatable,
        "animation-sample-parse",
    )
}

/// Parses the document's already-sampled transition declarations into the
/// second source-defined cascade bucket. The producer owns timing and value
/// sampling; this adapter only restores parser-owned values and transition
/// priority.
pub fn ParseTransitionInterpolations(
    effects: &BTreeMap<u64, Vec<cssom::CSSDeclaration>>,
    mode: CSSParserMode,
) -> Result<ActiveInterpolationsMap, Vec<CascadeFallback>> {
    ParseSampledInterpolations(
        effects,
        mode,
        InterpolationKind::Transition,
        "transition-sample-parse",
    )
}

fn ParseSampledInterpolations(
    effects: &BTreeMap<u64, Vec<cssom::CSSDeclaration>>,
    mode: CSSParserMode,
    kind: InterpolationKind,
    parse_fallback: &'static str,
) -> Result<ActiveInterpolationsMap, Vec<CascadeFallback>> {
    let mut parsed_effects = Vec::with_capacity(effects.len());
    for declarations in effects.values() {
        let mut properties = Vec::new();
        for declaration in declarations {
            let mut source = declaration.property.clone();
            source.push(':');
            source.push_str(&declaration.value);
            if declaration.important {
                source.push_str(" !important");
            }
            source.push(';');
            let parsed = ParseDeclarationList(&foundation::String::from(source), mode);
            // A value the parser rejects contributes nothing, as Blink's
            // StringKeyframe::SetCSSPropertyValue (string_keyframe.cc) drops a
            // keyframe property whose value fails to parse
            // (MutableCSSPropertyValueSet::kParseError): the property then
            // keeps its underlying cascaded value. An animation value never
            // fails the element's style update.
            if parsed.errors.is_empty() && !parsed.properties.is_empty() {
                properties.extend(parsed.properties);
            } else if {
                static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                *ENV_SWITCH.get_or_init(|| {
                    std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()
                })
            } {
                eprintln!(
                    "{parse_fallback}: dropped sampled declaration {}: {:?}",
                    declaration.property, declaration.value
                );
            }
        }
        parsed_effects.push(properties);
    }
    Ok(ActiveInterpolationsMap::FromEffectValues(
        parsed_effects,
        kind,
    ))
}
