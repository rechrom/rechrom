// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Resolver-side container feature evaluation (ContainerQueryEvaluator) over
//! the sheet layer's DocumentMediaValues and ContainerState
//! (style_sheets::media_queries::media_values_dynamic): style() and
//! anchored() features read the container's computed custom properties.
use style_sheets::media_queries::{
    color_space_gamut::ColorSpaceGamut,
    device_posture_provider::DevicePostureType,
    display_mode::DisplayMode,
    forced_colors::ForcedColors,
    navigation_controls::NavigationControls,
    preferred_color_scheme::PreferredColorScheme,
    preferred_contrast::PreferredContrast,
    scripting::Scripting,
    web_preferences::{HoverType, OutputDeviceUpdateAbilityType, PointerType},
    window_show_state::WindowShowState,
};
use super::media_query_container::*;
use style_sheets::media_queries::{
    container_state::*, media_values::MediaValues, MediaValuesCached, MediaValuesCachedData,
};
use style_model::css_primitive_value::UnitType;
use style_parser::{
    css_numeric_literal_value::{CSSNumericLiteralValue, IsLength},
    css_syntax_definition::SyntaxValueError,
    css_value::CSSValuePayload,
    production_css_value::{CSSUnparsedDeclarationValue, CSSVariableData, Value},
};
use style_sheets::parser::css_parser_token::CSSParserTokenType::*;
use crate::custom_properties::{
    ComputeRegisteredValue, CustomProperties, SubstitutionContext, VariableResolutionError,
};
use style_sheets::property_registry::PropertyRegistry;
use foundation::{
    AtomicString, CSSValueID, IsHorizontalWritingMode, String, WritingDirectionMode, WritingMode,
};
use layout_style::style::{
    computed_style::ComputedStyle,
    computed_style_constants::TryTactic,
    position_area::{PositionArea, PositionAreaRegion},
};
use std::{cell::Cell, rc::Rc};

// The document/container MediaValues and the container snapshot are sheet-layer
// values (media_values_dynamic.cc, css_container_values.cc).
pub use style_sheets::media_queries::media_values_dynamic::{
    ContainerFallback, ContainerState, DocumentMediaValues,
};

/// Registered properties are computed by their document registration owner.
/// These required methods retain syntax/initial/inheritance semantics outside
/// the evaluator and supply its real CSSValueFromComputedStyle read.
pub struct RegisteredContainerPropertyResult {
    pub value: Option<Rc<Value>>,
    pub conversion_flags: u32,
    pub has_random: bool,
    pub unsupported: Option<&'static str>,
}
pub trait RegisteredContainerPropertyResolver {
    fn IsRegistered(&self, name: &AtomicString) -> bool;
    fn ComputeValue(
        &self,
        node: usize,
        name: &AtomicString,
        specified: Option<&Value>,
        custom: &CustomProperties,
        context: SubstitutionContext<'_>,
        values: &DocumentMediaValues<'_>,
    ) -> RegisteredContainerPropertyResult;
    fn ComputedValue(
        &self,
        node: usize,
        name: &AtomicString,
        custom: &CustomProperties,
    ) -> Option<Rc<Value>>;
}


pub struct ContainerStyleResolver<'a> {
    pub node: usize,
    pub values: &'a DocumentMediaValues<'a>,
    pub custom: &'a CustomProperties,
    pub parent_custom: Option<&'a CustomProperties>,
    pub substitution: SubstitutionContext<'a>,
    pub registered: Option<&'a dyn RegisteredContainerPropertyResolver>,
    pub unsupported: &'a Cell<Option<&'static str>>,
}
pub struct ContainerNumericContext<'a> {
    values: &'a DocumentMediaValues<'a>,
    custom: &'a CustomProperties,
    substitution: SubstitutionContext<'a>,
    flags: u32,
    unsupported: &'a Cell<Option<&'static str>>,
}
impl ContainerNumericContext<'_> {
    // cpp: style_cascade.cc:2634-2731. Resolved tokenizer output is consumed
    // directly through the same typed math parser used by property consumers.
    fn Coerce(&mut self, data: &CSSVariableData) -> Option<CSSNumericLiteralValue> {
        let significant = data
            .tokens
            .iter()
            .filter(|t| !matches!(t.token.GetType(), kWhitespaceToken | kCommentToken))
            .collect::<Vec<_>>();
        let resolved = if significant.len() == 1
            && significant[0].token.GetType() == kIdentToken
            && significant[0]
                .token
                .Value()
                .ToString()
                .Utf8()
                .starts_with("--")
        {
            self.custom
                .Get(&significant[0].token.Value().ToString().Utf8())?
                .as_ref()
                .clone()
        } else {
            match self.custom.SubstituteWithContext(data,self.substitution) {
            Ok(data)=>data,Err(crate::custom_properties::VariableResolutionError::Unsupported(op))=>{
                self.unsupported.set(Some(op));return None},Err(_)=>return None,
        }
        };
        let mut stream =
            style_sheets::parser::css_parser_token_stream::CSSParserTokenStream::FromTokenizer(
                style_sheets::parser::production_property_parser::VariableTokenReplay::new(&resolved),
            );
        stream.ConsumeWhitespace();
        if stream.Peek().GetType() == kFunctionToken {
            let expression = match style_parser::css_math_expression_node::ConsumeMathFunction(&mut stream)
            {
                Ok(expression) => expression,
                Err(style_parser::css_math_expression_node::MathError::UnsupportedFunction) => {
                    self.unsupported
                        .set(Some("CSSMathExpressionNode extended math functions"));
                    return None;
                }
                Err(style_parser::css_math_expression_node::MathError::UnsupportedTypedArithmetic) => {
                    self.unsupported
                        .set(Some("CSSMathType typed exponent arithmetic"));
                    return None;
                }
                Err(_) => return None,
            };
            if !stream.AtEnd() {
                return None;
            }
            // CSSSyntaxDefinition::CreateNumericSyntax excludes frequency.
            if expression.Category()
                == style_parser::css_math_expression_node::CalculationResultCategory::Frequency
            {
                return None;
            }
            let unit = expression.CanonicalUnit()?;
            let number = expression
                .ComputeValue(
                    &mut |v, u| {
                        self.CanonicalNumeric(v, u)
                            .map(|n| n.DoubleValue())
                            .ok_or(style_parser::css_math_expression_node::MathError::MissingLengthContext)
                    },
                    None,
                )
                .ok()?;
            // StyleCascade resolves math through CSSPrimitiveValue, including
            // its NaN censoring; range coercion itself admits all finite signs.
            let number = if number.is_nan() { 0.0 } else { number };
            return Some(CSSNumericLiteralValue::Create(number, unit));
        }
        let token = stream.Peek().clone();
        let unit = match token.GetType() {
            kNumberToken => UnitType::kNumber,
            kPercentageToken => UnitType::kPercentage,
            kDimensionToken => token.GetUnitType(),
            _ => return None,
        };
        stream.ConsumeIncludingWhitespace();
        if !stream.AtEnd() {
            return None;
        }
        self.CanonicalNumeric(token.NumericValue(), unit)
    }
    fn CanonicalNumeric(&mut self, number: f64, unit: UnitType) -> Option<CSSNumericLiteralValue> {
        use StyleQueryConversionFlags as F;
        use UnitType::*;
        let flags = match unit {
            kEms | kQuirkyEms => F::EM,
            kExs | kChs | kIcs | kCaps => F::GLYPH,
            kRems | kRexs | kRchs | kRics | kRcaps => F::ROOT_FONT,
            kLhs => F::LINE_HEIGHT,
            kRlhs => F::ROOT_LINE_HEIGHT,
            kViewportWidth | kViewportHeight | kViewportInlineSize | kViewportBlockSize
            | kViewportMin | kViewportMax => F::VIEWPORT,
            kSmallViewportWidth
            | kSmallViewportHeight
            | kSmallViewportInlineSize
            | kSmallViewportBlockSize
            | kSmallViewportMin
            | kSmallViewportMax
            | kLargeViewportWidth
            | kLargeViewportHeight
            | kLargeViewportInlineSize
            | kLargeViewportBlockSize
            | kLargeViewportMin
            | kLargeViewportMax => F::SMALL_LARGE_VIEWPORT,
            kDynamicViewportWidth
            | kDynamicViewportHeight
            | kDynamicViewportInlineSize
            | kDynamicViewportBlockSize
            | kDynamicViewportMin
            | kDynamicViewportMax => F::DYNAMIC_VIEWPORT,
            kContainerWidth | kContainerHeight | kContainerInlineSize | kContainerBlockSize
            | kContainerMin | kContainerMax => F::CONTAINER,
            _ => 0,
        };
        self.flags |= flags;
        let (number, unit) = if IsLength(unit) {
            (self.values.ComputeLength(number, unit), kPixels)
        } else {
            match unit {
                kNumber | kInteger => (number, kNumber),
                kPercentage => (number, kPercentage),
                kDegrees => (number, kDegrees),
                kRadians => (number * 180.0 / std::f64::consts::PI, kDegrees),
                kGradians => (number * 0.9, kDegrees),
                kTurns => (number * 360.0, kDegrees),
                kMilliseconds => (number / 1000.0, kSeconds),
                kSeconds => (number, kSeconds),
                kDotsPerInch => (number / 96.0, kDotsPerPixel),
                kDotsPerCentimeter => (number * 2.54 / 96.0, kDotsPerPixel),
                kDotsPerPixel | kX => (number, kDotsPerPixel),
                _ => return None,
            }
        };
        Some(CSSNumericLiteralValue::Create(number, unit))
    }
}
impl ContainerNumericContext<'_> {
    pub fn CoerceReference(
        &mut self,
        value: &CSSUnparsedDeclarationValue,
    ) -> Option<CSSNumericLiteralValue> {
        self.Coerce(&value.data)
    }
    pub fn CoerceBound(&mut self, value: &Value) -> Option<CSSNumericLiteralValue> {
        // cpp: media_query_evaluator.cc:1817-1820,1835-1838.
        match value.Payload() {
            CSSValuePayload::kUnparsedDeclarationClass(value) => self.Coerce(&value.data),
            CSSValuePayload::kNumericLiteralClass(value) => {
                self.CanonicalNumeric(value.DoubleValue(), value.GetType())
            }
            CSSValuePayload::kMathFunctionClass(value) => {
                let unit = value.expression.CanonicalUnit()?;
                let number = value
                    .ComputeValue(
                        &mut |v, u| {
                            self.CanonicalNumeric(v, u).map(|n| n.DoubleValue()).ok_or(
                                style_parser::css_math_expression_node::MathError::MissingLengthContext,
                            )
                        },
                        None,
                    )
                    .ok()?;
                Some(CSSNumericLiteralValue::Create(number, unit))
            }
            _ => None,
        }
    }
    pub fn TakeLengthConversionFlags(&mut self) -> u32 {
        std::mem::take(&mut self.flags)
    }
}
impl<'a> ContainerStyleResolver<'a> {
    pub fn RangeQueriesEnabled(&self) -> bool {
        true
    }
    pub fn PrepareStyleRange(&self) -> ContainerNumericContext<'a> {
        ContainerNumericContext {
            values: self.values,
            custom: self.custom,
            substitution: self.substitution,
            flags: 0,
            unsupported: self.unsupported,
        }
    }
    pub fn ReferenceHasRandomFunctions(&self, value: &CSSUnparsedDeclarationValue) -> bool {
        value.data.features & CSSVariableData::HAS_RANDOM_FUNCTIONS != 0
    }
    pub fn ValueHasRandomFunctions(&self, value: &Value) -> bool {
        value.HasRandomFunctions()
    }
    pub fn IsCascadeDependentKeyword(&self, value: &Value) -> bool {
        value.IsCascadeDependentKeyword()
    }
    // cpp: StyleResolver::ComputeValue and media_query_evaluator.cc:1887-1921.
    pub fn ComputeValue(
        &self,
        name: &AtomicString,
        specified: Option<&Value>,
    ) -> StyleQueryComputedResult {
        if let Some(registry) = self.registered.filter(|r| r.IsRegistered(name)) {
            let result = registry.ComputeValue(
                self.node,
                name,
                specified,
                self.custom,
                self.substitution,
                self.values,
            );
            if let Some(operation) = result.unsupported {
                self.unsupported.set(Some(operation));
            }
            return StyleQueryComputedResult {
                value: StyleQueryComputedValue::Registered(result.value),
                conversion_flags: result.conversion_flags,
                has_random: result.has_random,
            };
        }
        let data=specified.and_then(|value|match value.Payload(){
            CSSValuePayload::kUnparsedDeclarationClass(value)=>match self.custom.SubstituteWithContext(&value.data,self.substitution){
                Ok(data)=>Some(Rc::new(data)),Err(crate::custom_properties::VariableResolutionError::Unsupported(op))=>{
                    self.unsupported.set(Some(op));None},Err(_)=>None},
            CSSValuePayload::kInitialClass(_)=>None,
            _=>{self.unsupported.set(Some("StyleResolver custom property specified value class"));None},
        });
        let has_random = data
            .as_ref()
            .is_some_and(|d| self.VariableHasRandomFunctions(d));
        StyleQueryComputedResult {
            value: if data.is_some() {
                StyleQueryComputedValue::Unparsed(data)
            } else {
                StyleQueryComputedValue::Registered(None)
            },
            conversion_flags: 0,
            has_random,
        }
    }
    pub fn ComputedVariableData(&self, name: &AtomicString) -> Option<Rc<CSSVariableData>> {
        self.custom.Get(&name.Utf8()).cloned()
    }
    pub fn VariableHasRandomFunctions(&self, data: &CSSVariableData) -> bool {
        data.features & CSSVariableData::HAS_RANDOM_FUNCTIONS != 0
    }
    pub fn EqualsIgnoringAttrTainting(&self, a: &CSSVariableData, b: &CSSVariableData) -> bool {
        a.original_text == b.original_text
    }
    pub fn ComputedPropertyValue(&self, name: &AtomicString) -> Option<Rc<Value>> {
        if let Some(registry) = self.registered.filter(|r| r.IsRegistered(name)) {
            return registry.ComputedValue(self.node, name, self.custom);
        }
        self.custom.Get(&name.Utf8()).map(|data| {
            style_parser::production_css_value::unparsed(
                data.as_ref().clone(),
                style_sheets::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
            )
        })
    }
}
impl ContainerStyleResolver<'_> {
    pub fn AnchoredFallback(&self) -> ContainerFallback {
        self.values
            .ContainerStateSnapshot()
            .expect("anchored state checked by condition visitor")
            .anchored_fallback
            .clone()
    }
    pub fn IsNone(&self, v: &ContainerFallback) -> bool {
        v.name.is_none() && v.tactics[0] == TryTactic::kNone && v.area.IsNone()
    }
    pub fn PositionAreaIsNone(&self, v: &ContainerFallback) -> bool {
        v.area.IsNone()
    }
    pub fn ToPhysicalPositionArea(&self, v: &ContainerFallback) -> ContainerFallback {
        ContainerFallback {
            name: None,
            tactics: [TryTactic::kNone; 3],
            area: v.area.ToPhysical(
                &self.values.ContainerStateSnapshot().unwrap().abs_container_direction,
                &self.values.ContainerStyle().unwrap().GetWritingDirection(),
            ),
        }
    }
    pub fn ConvertSinglePositionTryFallback(&self, value: &Value, allow_any: bool) -> ContainerFallback {
        use crate::style_builder_converter::{
            ExtractPositionAreaSpan, IsRepeatedPositionAreaValue,
        };
        let identifier = |v: &Value| match v.Payload() {
            CSSValuePayload::kIdentifierClass(v) => Some(v.0),
            _ => None,
        };
        let area = if let Some(id) = identifier(value) {
            if id == CSSValueID::kNone {
                PositionArea::default()
            } else {
                let (a, b) = ExtractPositionAreaSpan(id);
                let (c, d) = if IsRepeatedPositionAreaValue(id) {
                    (a, b)
                } else {
                    let r = if allow_any {
                        PositionAreaRegion::kAny
                    } else {
                        PositionAreaRegion::kAll
                    };
                    (r, r)
                };
                PositionArea::new(a, b, c, d)
            }
        } else if let CSSValuePayload::kValuePairClass(pair) = value.Payload() {
            let (a, b) =
                ExtractPositionAreaSpan(identifier(&pair.first).expect("parsed position-area"));
            let (c, d) =
                ExtractPositionAreaSpan(identifier(&pair.second).expect("parsed position-area"));
            PositionArea::new(a, b, c, d)
        } else {
            let mut result = ContainerFallback::None();
            let mut index = 0;
            let CSSValuePayload::kValueListClass(list) = value.Payload() else {
                self.unsupported
                    .set(Some("position-try fallback value class"));
                return result;
            };
            for value in &list.values {
                match value.Payload() {
                    CSSValuePayload::kCustomIdentClass(name) => {
                        result.name = Some(name.name.clone())
                    }
                    CSSValuePayload::kIdentifierClass(id) => {
                        if index >= 3 {
                            self.unsupported.set(Some("position-try tactic count"));
                            return result;
                        }
                        result.tactics[index] = match id.0 {
                            CSSValueID::kFlipBlock => TryTactic::kFlipBlock,
                            CSSValueID::kFlipInline => TryTactic::kFlipInline,
                            CSSValueID::kFlipStart => TryTactic::kFlipStart,
                            _ => {
                                self.unsupported.set(Some("position-try tactic"));
                                return result;
                            }
                        };
                        index += 1
                    }
                    _ => {
                        self.unsupported
                            .set(Some("position-try fallback list value"));
                        return result;
                    }
                }
            }
            return result;
        };
        ContainerFallback {
            name: None,
            tactics: [TryTactic::kNone; 3],
            area,
        }
    }
    // cpp: position_try_fallbacks.cc:15-27. Tree scopes are ignored for queries.
    pub fn Matches(&self, a: &ContainerFallback, b: &ContainerFallback) -> bool {
        a.name == b.name && a.tactics == b.tactics && a.area.Matches(&b.area)
    }
}

use style_sheets::media_queries::media_query_exp::{
    MediaQueryExp, MediaQueryExpBounds, MediaQueryExpComparison, MediaQueryExpValue,
    MediaQueryOperator,
};
use style_model::kleene_value::{KleeneAnd, KleeneNot, KleeneOr, KleeneValue};
use style_sheets::production_container_projection::{
    RestoreContainerOperand, RestoreContainerVariableData,
};
use cssom::{
    CSSContainerCondition as Condition, CSSContainerFeature as Feature,
    CSSContainerFunction as Function, CSSContainerOperand as Operand,
    CSSContainerOperator as Operator,
};
fn Op(op: Operator) -> MediaQueryOperator {
    match op {
        Operator::None => MediaQueryOperator::kNone,
        Operator::Equal => MediaQueryOperator::kEq,
        Operator::Less => MediaQueryOperator::kLt,
        Operator::LessEqual => MediaQueryOperator::kLe,
        Operator::Greater => MediaQueryOperator::kGt,
        Operator::GreaterEqual => MediaQueryOperator::kGe,
    }
}
fn ValueOperand(value: &Operand) -> Option<MediaQueryExpValue<Value>> {
    Some(match value {
        Operand::Invalid => MediaQueryExpValue::Invalid,
        Operand::Identifier(id) => MediaQueryExpValue::Id(*id),
        Operand::Ratio(a, b) => MediaQueryExpValue::Ratio(Rc::new((
            RestoreContainerOperand(a)?,
            RestoreContainerOperand(b)?,
        ))),
        _ => MediaQueryExpValue::Value(RestoreContainerOperand(value)?),
    })
}
fn NumericOperand(value: &Operand) -> Option<MediaQueryExpValue<CSSNumericLiteralValue>> {
    Some(match ValueOperand(value)? {
        MediaQueryExpValue::Invalid => MediaQueryExpValue::Invalid,
        MediaQueryExpValue::Id(id) => MediaQueryExpValue::Id(id),
        MediaQueryExpValue::Value(v) => match v.Payload() {
            CSSValuePayload::kNumericLiteralClass(v) => {
                MediaQueryExpValue::Value(Rc::new(v.clone()))
            }
            _ => return None,
        },
        MediaQueryExpValue::Ratio(pair) => {
            let CSSValuePayload::kNumericLiteralClass(a) = pair.0.Payload() else {
                return None;
            };
            let CSSValuePayload::kNumericLiteralClass(b) = pair.1.Payload() else {
                return None;
            };
            MediaQueryExpValue::Ratio(Rc::new((Rc::new(a.clone()), Rc::new(b.clone()))))
        }
    })
}
/// Returns the selector's union of required container axes, using each candidate
/// ancestor's own writing mode. Style queries select ordinary element ancestors.
pub fn RequiredContainerType(condition: &Condition, style: &ComputedStyle) -> u32 {
    let horizontal = IsHorizontalWritingMode(style.GetWritingDirection().GetWritingMode());
    match condition {
        Condition::Feature(f) => match f
            .name
            .Utf8()
            .trim_start_matches("min-")
            .trim_start_matches("max-")
        {
            "width" => {
                if horizontal {
                    1
                } else {
                    2
                }
            }
            "height" => {
                if horizontal {
                    2
                } else {
                    1
                }
            }
            "inline-size" => 1,
            "block-size" => 2,
            "aspect-ratio" | "orientation" => 3,
            "stuck" | "snapped" | "scrollable" | "scrolled" => 4,
            "fallback" => 8,
            _ => 0,
        },
        Condition::Function(Function::ScrollState, c) => RequiredContainerType(c, style) | 4,
        Condition::Function(Function::Anchored, c) => RequiredContainerType(c, style) | 8,
        Condition::Function(_, c) | Condition::Not(c) | Condition::Nested(c) => {
            RequiredContainerType(c, style)
        }
        Condition::And(a, b) | Condition::Or(a, b) => {
            RequiredContainerType(a, style) | RequiredContainerType(b, style)
        }
        _ => 0,
    }
}
pub fn EvaluateContainerCondition(
    condition: &Condition,
    resolver: &ContainerStyleResolver<'_>,
) -> KleeneValue {
    match condition {
        Condition::Unknown(_) => KleeneValue::kUnknown,
        Condition::Unsupported(_) => {
            resolver
                .unsupported
                .set(Some("container condition projection value dependency"));
            KleeneValue::kUnknown
        }
        Condition::Not(c) => KleeneNot(EvaluateContainerCondition(c, resolver)),
        Condition::Nested(c) | Condition::Function(_, c) => EvaluateContainerCondition(c, resolver),
        Condition::And(a, b) => {
            let a = EvaluateContainerCondition(a, resolver);
            if a == KleeneValue::kFalse {
                a
            } else {
                KleeneAnd(a, EvaluateContainerCondition(b, resolver))
            }
        }
        Condition::Or(a, b) => {
            let a = EvaluateContainerCondition(a, resolver);
            if a == KleeneValue::kTrue {
                a
            } else {
                KleeneOr(a, EvaluateContainerCondition(b, resolver))
            }
        }
        Condition::Feature(f) => EvaluateContainerFeature(f, resolver),
    }
}
fn EvaluateContainerFeature(
    feature: &Feature,
    resolver: &ContainerStyleResolver<'_>,
) -> KleeneValue {
    let result = if feature.reference.is_some()
        || feature.name.Utf8().starts_with("--")
        || feature.name == "fallback"
    {
        if feature.name == "fallback"
            && !resolver
                .values
                .ContainerStateSnapshot()
                .is_some_and(|s| s.anchored_state_available)
        {
            return KleeneValue::kUnknown;
        }
        let Some(left) = ValueOperand(&feature.left.value) else {
            resolver
                .unsupported
                .set(Some("container style operand projection"));
            return KleeneValue::kUnknown;
        };
        let Some(right) = ValueOperand(&feature.right.value) else {
            resolver
                .unsupported
                .set(Some("container style operand projection"));
            return KleeneValue::kUnknown;
        };
        // Style operands are CSSValues even for CSS-wide keywords. Ordinary
        // size/state identifiers and anchored(none) retain the ID alternative.
        let style_operand = |value: MediaQueryExpValue<Value>, operand: &Operand| {
            if feature.name != "fallback" && matches!(value, MediaQueryExpValue::Id(_)) {
                MediaQueryExpValue::Value(
                    RestoreContainerOperand(operand).expect("typed style CSSValue"),
                )
            } else {
                value
            }
        };
        let left = style_operand(left, &feature.left.value);
        let right = style_operand(right, &feature.right.value);
        let bounds = MediaQueryExpBounds::new(
            &MediaQueryExpComparison::new(&left, Op(feature.left.operator)),
            &MediaQueryExpComparison::new(&right, Op(feature.right.operator)),
        );
        if feature.name == "fallback" {
            if EvalFallbackFeature(&right, resolver) {
                KleeneValue::kTrue
            } else {
                KleeneValue::kFalse
            }
        } else {
            let exp = if let Some(reference) = &feature.reference {
                MediaQueryExp::CreateStyleRange(
                    Rc::new(CSSUnparsedDeclarationValue {
                        data: Rc::new(RestoreContainerVariableData(reference)),
                        mode: style_sheets::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
                        base_url: style_parser::production_css_value::ProductionURL::Null,
                        resource_fetch_restriction:
                            style_model::css_resource_fetch_restriction::ResourceFetchRestriction::kNone,
                    }),
                    &bounds,
                    resolver.RangeQueriesEnabled(),
                )
                .expect("stable style range enabled")
            } else {
                MediaQueryExp::CreateWithBounds(&feature.name, &bounds)
            };
            EvalStyleFeature(&exp, None, resolver)
        }
    } else {
        if resolver.values.ContainerStateSnapshot().is_none()
            || (matches!(
                feature.name.Utf8().as_str(),
                "stuck" | "scrollable" | "scrolled"
            ) && !resolver
                .values
                .ContainerStateSnapshot()
                .is_some_and(|s| s.scroll_state_available))
        {
            return KleeneValue::kUnknown;
        }
        let Some(left) = NumericOperand(&feature.left.value) else {
            resolver
                .unsupported
                .set(Some("container size numeric operand"));
            return KleeneValue::kUnknown;
        };
        let Some(right) = NumericOperand(&feature.right.value) else {
            resolver
                .unsupported
                .set(Some("container size numeric operand"));
            return KleeneValue::kUnknown;
        };
        let bounds = MediaQueryExpBounds::new(
            &MediaQueryExpComparison::new(&left, Op(feature.left.operator)),
            &MediaQueryExpComparison::new(&right, Op(feature.right.operator)),
        );
        style_sheets::media_queries::media_query_evaluator::MediaQueryEvaluator::new(resolver.values).EvalNode(
            &style_sheets::media_queries::conditional_exp_node::ConditionalExpNode::Feature(
                MediaQueryExp::CreateWithBounds(&feature.name, &bounds),
            ),
            None,
            None,
        )
    };
    if resolver.unsupported.get().is_some() {
        KleeneValue::kUnknown
    } else {
        result
    }
}
// cpp: property_registry.h:16-114; style_builder_converter.cc:3548-3600 (registered values computed for style() container queries).
impl RegisteredContainerPropertyResolver for PropertyRegistry {
    fn IsRegistered(&self, name: &AtomicString) -> bool {
        self.Registration(&name.Utf8()).is_some()
    }
    fn ComputeValue(
        &self,
        _node: usize,
        name: &AtomicString,
        specified: Option<&Value>,
        custom: &CustomProperties,
        context: SubstitutionContext<'_>,
        media: &DocumentMediaValues<'_>,
    ) -> RegisteredContainerPropertyResult {
        let registration = self.Registration(&name.Utf8()).expect("registered query");
        let has_random = Cell::new(false);
        let unsupported = Cell::new(None);
        let value = match specified {
            None => registration.initial.clone(),
            Some(v) if v.IsInitialValue() => registration.initial.clone(),
            Some(v) => match v.Payload() {
                CSSValuePayload::kUnparsedDeclarationClass(v) => {
                    has_random.set(v.data.features & CSSVariableData::HAS_RANDOM_FUNCTIONS != 0);
                    match custom.SubstituteWithContext(&v.data, context) {
                        Ok(data) => match registration.syntax.ParseTokens(&data) {
                            Ok(value) => Some(value),
                            Err(SyntaxValueError::Invalid) => None,
                            Err(SyntaxValueError::Unsupported(_)) => {
                                unsupported.set(Some(
                                    "CSSSyntaxDefinition registered query value consumer",
                                ));
                                None
                            }
                        },
                        Err(VariableResolutionError::Unsupported(operation)) => {
                            unsupported.set(Some(operation));
                            None
                        }
                        Err(_) => None,
                    }
                }
                _ => None,
            },
        };
        let flags = Cell::new(0);
        let value = value.and_then(|v| {
            ComputeRegisteredValue(&v, &|n, u| {
                flags.set(flags.get() | LengthConversionFlags(u));
                Ok(media.ComputeLength(n, u))
            })
            .map_err(|error| {
                if let VariableResolutionError::Unsupported(operation) = error {
                    unsupported.set(Some(operation));
                }
            })
            .ok()
        });
        RegisteredContainerPropertyResult {
            value,
            conversion_flags: flags.get(),
            has_random: has_random.get(),
            unsupported: unsupported.get(),
        }
    }

    fn ComputedValue(
        &self,
        _node: usize,
        name: &AtomicString,
        custom: &CustomProperties,
    ) -> Option<Rc<Value>> {
        custom.registered_values.get(&name.Utf8()).cloned()
    }
}

// cpp: css_to_length_conversion_data.h:293-342; media_query_evaluator.cc:1745-1779.
fn LengthConversionFlags(unit: UnitType) -> u32 {
    use crate::media_queries::media_query_container::StyleQueryConversionFlags as F;
    use UnitType::*;
    match unit {
        kEms | kQuirkyEms => F::EM,
        kExs | kChs | kIcs | kCaps => F::GLYPH,
        kRems | kRexs | kRchs | kRics | kRcaps => F::ROOT_FONT,
        kLhs => F::LINE_HEIGHT,
        kRlhs => F::ROOT_LINE_HEIGHT,
        kViewportWidth | kViewportHeight | kViewportInlineSize | kViewportBlockSize
        | kViewportMin | kViewportMax => F::VIEWPORT,
        kSmallViewportWidth
        | kSmallViewportHeight
        | kSmallViewportInlineSize
        | kSmallViewportBlockSize
        | kSmallViewportMin
        | kSmallViewportMax
        | kLargeViewportWidth
        | kLargeViewportHeight
        | kLargeViewportInlineSize
        | kLargeViewportBlockSize
        | kLargeViewportMin
        | kLargeViewportMax => F::SMALL_LARGE_VIEWPORT,
        kDynamicViewportWidth
        | kDynamicViewportHeight
        | kDynamicViewportInlineSize
        | kDynamicViewportBlockSize
        | kDynamicViewportMin
        | kDynamicViewportMax => F::DYNAMIC_VIEWPORT,
        kContainerWidth | kContainerHeight | kContainerInlineSize | kContainerBlockSize
        | kContainerMin | kContainerMax => F::CONTAINER,
        _ => 0,
    }
}
