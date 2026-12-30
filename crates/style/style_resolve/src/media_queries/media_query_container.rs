// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Container branches of MediaQueryEvaluator (media_query_evaluator.cc:
//! 1570-1605,1745-1926): style and anchored features, evaluated against the
//! container's real computed values through its ContainerStyleResolver, and
//! size/state features evaluated by the media feature dispatch over the
//! container's DocumentMediaValues. No declaration tokenization or substitute
//! string comparison lives here.
use style_parser::css_value::ValueRef;
use style_sheets::media_queries::conditional_exp_node::{ConditionalExpNode, ConditionalExpNodeVisitor};
use style_sheets::media_queries::media_query_evaluator::{EvalStyleRange, MediaQueryEvaluator};
use style_sheets::media_queries::media_query_exp::{
    MediaQueryExp, MediaQueryExpBounds, MediaQueryExpComparison, MediaQueryExpValue,
};
use style_sheets::media_queries::media_values::MediaValues;
use super::container_query_evaluation::{ContainerFallback, ContainerStyleResolver};
use style_parser::css_numeric_literal_value::CSSNumericLiteralValue;
use style_parser::css_value::CSSValuePayload;
use style_model::kleene_value::{KleeneAnd, KleeneValue};
use style_parser::css_values::{CSSUnparsedDeclarationValue, CSSVariableData, Value};
use foundation::AtomicString;
use std::rc::Rc;
use style_match::media_query_result::MediaQueryResultFlags;

/// Source CSSToLengthConversionData::Flag bits, not media-query UnitFlags.
// cpp: css_to_length_conversion_data.h:293-342.
pub struct StyleQueryConversionFlags;
impl StyleQueryConversionFlags {
    pub const EM: u32 = 1 << 0;
    pub const ROOT_FONT: u32 = 1 << 1;
    pub const GLYPH: u32 = 1 << 2;
    pub const VIEWPORT: u32 = 1 << 3;
    pub const SMALL_LARGE_VIEWPORT: u32 = 1 << 4;
    pub const DYNAMIC_VIEWPORT: u32 = 1 << 5;
    pub const CONTAINER: u32 = 1 << 6;
    pub const LINE_HEIGHT: u32 = 1 << 14;
    pub const ROOT_LINE_HEIGHT: u32 = 1 << 15;
    pub const SIBLING: u32 = 1 << 19;
}
// cpp: media_query_evaluator.cc:1745-1779.
pub fn ConversionFlagsToUnitFlags(flags: u32) -> u32 {
    use StyleQueryConversionFlags as F;
    let mut units = 0;
    for (conversion, unit) in [
        (F::EM | F::GLYPH, MediaQueryExpValue::<()>::kFontRelative),
        (
            F::ROOT_FONT | F::ROOT_LINE_HEIGHT,
            MediaQueryExpValue::<()>::kRootRelative,
        ),
        (
            F::DYNAMIC_VIEWPORT,
            MediaQueryExpValue::<()>::kDynamicViewport,
        ),
        (
            F::VIEWPORT | F::SMALL_LARGE_VIEWPORT,
            MediaQueryExpValue::<()>::kStaticViewport,
        ),
        (F::CONTAINER, MediaQueryExpValue::<()>::kContainer),
        (F::SIBLING, MediaQueryExpValue::<()>::kTreeCounting),
        (
            F::LINE_HEIGHT,
            MediaQueryExpValue::<()>::kLineHeightRelative,
        ),
    ] {
        if flags & conversion != 0 {
            units |= unit;
        }
    }
    units
}

/// StyleResolver::ComputeValue result for a style query: the unparsed
/// custom-property data or the registered computed CSSValue.
pub enum StyleQueryComputedValue {
    Unparsed(Option<Rc<CSSVariableData>>),
    Registered(Option<ValueRef>),
}
pub struct StyleQueryComputedResult {
    pub value: StyleQueryComputedValue,
    pub conversion_flags: u32,
    pub has_random: bool,
}
fn ExpValue<V>(value: &MediaQueryExpValue<V>) -> &V {
    match value {
        MediaQueryExpValue::Value(value) => value,
        _ => unreachable!("style query requires its typed CSSValue"),
    }
}
fn Boolean(value: bool) -> KleeneValue {
    if value {
        KleeneValue::kTrue
    } else {
        KleeneValue::kFalse
    }
}

// cpp: media_query_evaluator.cc:1783-1926.
pub fn EvalStyleFeature(
    feature: &MediaQueryExp<Value, CSSUnparsedDeclarationValue>,
    mut result_flags: Option<&mut MediaQueryResultFlags>,
    resolver: &ContainerStyleResolver<'_>,
) -> KleeneValue {
    let bounds = feature.Bounds();
    if bounds.IsRange() {
        debug_assert!(feature.HasStyleRange());
        if !resolver.RangeQueriesEnabled() {
            return KleeneValue::kFalse;
        }
        let mut state = resolver.PrepareStyleRange();
        if resolver.ReferenceHasRandomFunctions(feature.ReferenceValue()) {
            return KleeneValue::kUnknown;
        }
        let Some(reference) = state.CoerceReference(feature.ReferenceValue()) else {
            return KleeneValue::kFalse;
        };
        let mut result = KleeneValue::kTrue;
        for (bound, reverse) in [(&bounds.left, true), (&bounds.right, false)] {
            if !bound.IsValid() {
                continue;
            }
            let specified = ExpValue(&bound.value);
            if resolver.ValueHasRandomFunctions(specified) {
                return KleeneValue::kUnknown;
            }
            let Some(resolved) = state.CoerceBound(specified) else {
                return KleeneValue::kFalse;
            };
            result = KleeneAnd(
                result,
                EvalStyleRange(&reference, &resolved, bound.op, reverse),
            );
        }
        if let Some(flags) = result_flags.as_deref_mut() {
            flags.unit_flags |= ConversionFlagsToUnitFlags(state.TakeLengthConversionFlags());
        }
        return result;
    }
    debug_assert_eq!(
        bounds.right.op,
        style_sheets::media_queries::media_query_exp::MediaQueryOperator::kNone
    );
    let property = feature.MediaFeature();
    let explicit = bounds.right.value.IsValid();
    let specified = explicit.then(|| ExpValue(&bounds.right.value));
    if specified.is_some_and(|value| resolver.ValueHasRandomFunctions(value)) {
        return KleeneValue::kUnknown;
    }
    if specified.is_some_and(|value| resolver.IsCascadeDependentKeyword(value)) {
        return KleeneValue::kFalse;
    }
    let computed_query = resolver.ComputeValue(property, specified);
    if computed_query.has_random {
        return KleeneValue::kUnknown;
    }
    match computed_query.value {
        StyleQueryComputedValue::Unparsed(query) => {
            let computed = resolver.ComputedVariableData(property);
            if computed
                .as_deref()
                .is_some_and(|data| resolver.VariableHasRandomFunctions(data))
            {
                return KleeneValue::kUnknown;
            }
            Boolean(match (&computed, &query) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b) || resolver.EqualsIgnoringAttrTainting(a, b),
                _ => false,
            })
        }
        StyleQueryComputedValue::Registered(query) => {
            if let Some(flags) = result_flags {
                flags.unit_flags |= ConversionFlagsToUnitFlags(computed_query.conversion_flags);
            }
            Boolean((query == resolver.ComputedPropertyValue(property)) == explicit)
        }
    }
}

// cpp: media_query_evaluator.cc:1570-1605.
pub fn EvalFallbackFeature(
    value: &MediaQueryExpValue<Value>,
    resolver: &ContainerStyleResolver<'_>,
) -> bool {
    let fallback = resolver.AnchoredFallback();
    if !value.IsValid() {
        return !resolver.IsNone(&fallback);
    }
    if value.IsId() {
        assert_eq!(value.Id(), style_values::CSSValueID::kNone);
        return resolver.IsNone(&fallback);
    }
    if resolver.IsNone(&fallback) {
        return false;
    }
    let query = resolver.ConvertSinglePositionTryFallback(ExpValue(value), true);
    let physical = |value: ContainerFallback| {
        if resolver.PositionAreaIsNone(&value) {
            value
        } else {
            resolver.ToPhysicalPositionArea(&value)
        }
    };
    resolver.Matches(&physical(fallback), &physical(query))
}

fn IsVariableName(name: &AtomicString) -> bool {
    name.length() >= 3 && name.at(0) == 45 && name.at(1) == 45
}

// Size/state features of a container condition carry typed production
// CSSValues; the media feature dispatch reads their numeric literal form,
// resolving math against the container's MediaValues.
fn NumericValue(value: &Value, values: &dyn MediaValues) -> Option<CSSNumericLiteralValue> {
    match value.Payload() {
        CSSValuePayload::kNumericLiteralClass(value) => Some(value.clone()),
        CSSValuePayload::kMathFunctionClass(value) => {
            let unit = value.expression.CanonicalUnit()?;
            let number = value
                .ComputeValue(
                    &mut |number, unit| Ok(values.ComputeLength(number, unit)),
                    None,
                )
                .ok()?;
            Some(CSSNumericLiteralValue::Create(number, unit))
        }
        _ => None,
    }
}
fn NumericExpValue(
    value: &MediaQueryExpValue<Value>,
    values: &dyn MediaValues,
) -> Option<MediaQueryExpValue<CSSNumericLiteralValue>> {
    Some(match value {
        MediaQueryExpValue::Invalid => MediaQueryExpValue::Invalid,
        MediaQueryExpValue::Id(id) => MediaQueryExpValue::Id(*id),
        MediaQueryExpValue::Value(value) => {
            MediaQueryExpValue::Value(Rc::new_in(NumericValue(value, values)?, Default::default()))
        }
        MediaQueryExpValue::Ratio(pair) => MediaQueryExpValue::Ratio(Rc::new((
            Rc::new_in(NumericValue(&pair.0, values)?, Default::default()),
            Rc::new_in(NumericValue(&pair.1, values)?, Default::default()),
        ))),
    })
}
fn NumericBounds(
    bounds: &MediaQueryExpBounds<Value>,
    values: &dyn MediaValues,
) -> Option<MediaQueryExpBounds<CSSNumericLiteralValue>> {
    Some(MediaQueryExpBounds::new(
        &MediaQueryExpComparison::new(&NumericExpValue(&bounds.left.value, values)?, bounds.left.op),
        &MediaQueryExpComparison::new(
            &NumericExpValue(&bounds.right.value, values)?,
            bounds.right.op,
        ),
    ))
}

// The container branches take the evaluator as their first argument: the
// MediaQueryEvaluator class is the sheet layer's (style_sheets), and these
// branches read the container's computed custom properties (resolver side).
// cpp: media_query_evaluator.cc:199-230 over a container condition.
// The evaluator must be built from the container's DocumentMediaValues
// (`resolver.values`), as Blink's ContainerQueryEvaluator builds its
// MediaQueryEvaluator from CSSContainerValues.
pub fn EvalContainerNode(
    evaluator: &MediaQueryEvaluator<'_>,
    node: &ConditionalExpNode<Value, CSSUnparsedDeclarationValue>,
    flags: Option<&mut MediaQueryResultFlags>,
    resolver: &ContainerStyleResolver<'_>,
) -> KleeneValue {
    struct Handler<'e, 'a, 'r> {
        evaluator: &'e MediaQueryEvaluator<'a>,
        flags: Option<&'e mut MediaQueryResultFlags>,
        resolver: &'e ContainerStyleResolver<'r>,
    }
    impl ConditionalExpNodeVisitor<Value, CSSUnparsedDeclarationValue> for Handler<'_, '_, '_> {
        fn EvaluateMediaQueryFeatureExpNode(
            &mut self,
            feature: &MediaQueryExp<Value, CSSUnparsedDeclarationValue>,
        ) -> KleeneValue {
            EvalContainerFeature(self.evaluator, feature, self.flags.as_deref_mut(), self.resolver)
        }
    }
    node.Evaluate(&mut Handler {
        evaluator,
        flags,
        resolver,
    })
}
// cpp: media_query_evaluator.cc:1626-1715 (Eval(const MediaQueryExp&)):
// style features, then anchored fallback, then the media feature map.
fn EvalContainerFeature(
    evaluator: &MediaQueryEvaluator<'_>,
    feature: &MediaQueryExp<Value, CSSUnparsedDeclarationValue>,
    flags: Option<&mut MediaQueryResultFlags>,
    resolver: &ContainerStyleResolver<'_>,
) -> KleeneValue {
    let values = evaluator.GetMediaValues();
    assert!(values.HasValues(), "container query requires MediaValues");
    if feature.HasStyleRange()
        || feature.HasMediaFeature() && IsVariableName(feature.MediaFeature())
    {
        return EvalStyleFeature(feature, flags, resolver);
    }
    if feature.HasMediaFeature() && feature.MediaFeature() == "fallback" {
        if !values.HasAnchoredState() {
            return KleeneValue::kUnknown;
        }
        return Boolean(EvalFallbackFeature(
            &feature.Bounds().right.value,
            resolver,
        ));
    }
    if !feature.HasMediaFeature() {
        resolver
            .unsupported
            .set(Some("container-query-non-media-feature"));
        return KleeneValue::kUnknown;
    }
    let Some(bounds) = NumericBounds(feature.Bounds(), values) else {
        resolver
            .unsupported
            .set(Some("container-query-value-conversion"));
        return KleeneValue::kUnknown;
    };
    let numeric = MediaQueryExp::CreateWithBounds(feature.MediaFeature(), &bounds);
    evaluator.EvalFeature(&numeric, flags, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conversion_flags_map_only_source_dependencies() {
        use StyleQueryConversionFlags as F;
        for (flag, expected) in [
            (F::EM, MediaQueryExpValue::<()>::kFontRelative),
            (F::GLYPH, MediaQueryExpValue::<()>::kFontRelative),
            (F::ROOT_LINE_HEIGHT, MediaQueryExpValue::<()>::kRootRelative),
            (F::SIBLING, MediaQueryExpValue::<()>::kTreeCounting),
            (
                F::LINE_HEIGHT,
                MediaQueryExpValue::<()>::kLineHeightRelative,
            ),
            (1 << 7, 0),
            (1 << 20, 0),
        ] {
            assert_eq!(ConversionFlagsToUnitFlags(flag), expected);
        }
    }
}
