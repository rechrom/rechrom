// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
#![allow(non_snake_case)]
use super::css_math_expression_node::{
    CSSMathExpressionNode, CSSMathLengthResolver, CalculationResultCategory, MathError,
};
use foundation::{String};
use foundation::{CalculationValue, Length, LengthValueRange};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueRange {
    All,
    NonNegative,
    Integer,
    NonNegativeInteger,
    PositiveInteger,
}
#[derive(Clone, Debug, PartialEq)]
pub struct CSSMathFunctionValue {
    pub expression: CSSMathExpressionNode,
    pub range: ValueRange,
}
impl CSSMathFunctionValue {
    // cpp: css_math_function_value.cc:39-47,86-139,162-184.
    pub fn Create(expression: CSSMathExpressionNode, range: ValueRange) -> Self {
        Self { expression, range }
    }
    pub fn Category(&self) -> CalculationResultCategory {
        self.expression.Category()
    }
    // css_math_function_value.cc:137-143: preserve the original compiled
    // expression's optional known value and the primitive clamp ordering.
    pub fn GetValueIfKnown(&self) -> Option<f64> {
        self.expression.GetValueIfKnown().map(|value| {
            self.ClampToPermittedRange(
                super::css_value_clamping_utils::CSSValueClampingUtils::ClampDouble(value),
            )
        })
    }
    pub fn ClampToPermittedRange(&self, value: f64) -> f64 {
        let value = if value.is_nan() { 0.0 } else { value };
        match self.range {
            ValueRange::All => value,
            ValueRange::NonNegative => value.max(0.0),
            ValueRange::Integer => (value + 0.5).floor(),
            ValueRange::NonNegativeInteger => (value.max(0.0) + 0.5).floor(),
            ValueRange::PositiveInteger => (value.max(1.0) + 0.5).floor(),
        }
    }
    pub fn ComputeValue(
        &self,
        resolver: &mut impl CSSMathLengthResolver,
        percentage_basis: Option<f64>,
    ) -> Result<f64, MathError> {
        Ok(self.ClampToPermittedRange(self.expression.ComputeValue(resolver, percentage_basis)?))
    }
    // cpp: css_math_function_value.cc:123-139,ConvertToLength; computed style
    // CalculationValue applies NaN censoring and range at used-value time.
    pub fn ConvertToLength(
        &self,
        resolver: &mut impl CSSMathLengthResolver,
    ) -> Result<Length, MathError> {
        use CalculationResultCategory::*;
        Ok(match self.Category() {
            // CSSPrimitiveValue::ConvertToLength (css_primitive_value.cc:
            // 548-551): a resolvable length is ComputeLength<Length>, whose
            // Length::Fixed holds ClampToCSSLengthRange of the pixels (the
            // LayoutUnit range, css_primitive_value.cc:60-65,328-332), so a
            // calc(infinity * 1px) border radius stays constrainable.
            Length => foundation::Length::Fixed(super::css_primitive_value::ClampToCSSLengthRange(
                self.ComputeValue(resolver, None)?,
            )),
            Percent => foundation::Length::Percent(
                super::css_value_clamping_utils::CSSValueClampingUtils::ClampLength(
                    self.ComputeValue(resolver, None)?,
                ),
            ),
            Number | LengthFunction => {
                foundation::Length::from_calculation_value(CalculationValue::CreateSimplified(
                    self.expression.ToCalculationExpression(resolver)?,
                    if self.range == ValueRange::NonNegative {
                        LengthValueRange::kNonNegative
                    } else {
                        LengthValueRange::kAll
                    },
                ))
            }
            _ => return Err(MathError::Invalid),
        })
    }
}
impl CSSMathFunctionValue {
    pub fn CssText(&self) -> String {
        let text = self.expression.CssText();
        String::from(
            if text.starts_with("min(") || text.starts_with("max(") || text.starts_with("clamp(") {
                text
            } else if text.starts_with('(') {
                format!("calc{text}")
            } else {
                format!("calc({text})")
            }
            .as_str(),
        )
    }
}
