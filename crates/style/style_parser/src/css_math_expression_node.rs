//! CSS math token grammar over the single compiled model owned by layout_style.
#![allow(non_snake_case)]
use crate::{
    css_numeric_literal_value::CSSNumericLiteralValue,
    css_parser_token::CSSParserTokenType::*,
    css_parser_token_stream::{BlockGuard, CSSParserTokenStream, TokenStreamTokenizer},
    css_primitive_value::UnitType,
};
use style_values::CSSValueID;
pub use layout_style::css::css_math_expression_node::*;

// cpp: CSSMathExpressionNodeParser::IsSupportedMathFunction,
// css_math_expression_node.cc:4402-4443. The default runtime enables
// progress(), but not random(), media-progress() or container-progress().
// Reject disabled functions as invalid CSS even inside a nested expression.
pub(crate) fn IsSupportedMathFunction(id: Option<CSSValueID>) -> bool {
    use CSSValueID::*;
    IsBasicMathFunction(id)
        || matches!(
            id,
            Some(kAnchor | kAnchorSize | kCalcSize | kSiblingCount | kSiblingIndex | kProgress)
        )
}

// cpp: css_math_expression_node.cc:4708-4781,4839-4902,5069-5270.
pub fn ConsumeMathFunction<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
) -> Result<CSSMathExpressionNode, MathError> {
    ConsumeMathFunctionWithChannels(stream, &[])
}

// css_math_expression_node.cc:4395-4400,5023-5036. Recognize identifiers
// only in the calling color function's channel map, including nested calc().
pub(super) fn ConsumeMathFunctionWithChannels<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
    channels: &[CSSValueID],
) -> Result<CSSMathExpressionNode, MathError> {
    let node = Function(stream, 0, channels)?;
    stream.ConsumeWhitespace();
    Ok(node)
}
fn Function<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
    depth: usize,
    channels: &[CSSValueID],
) -> Result<CSSMathExpressionNode, MathError> {
    use CSSMathOperator::*;
    if depth > 100 {
        return Err(MathError::DepthLimit);
    }
    let id = stream.Peek().FunctionId();
    if !IsBasicMathFunction(id) {
        return Err(if IsSupportedMathFunction(id) {
            MathError::UnsupportedFunction
        } else {
            MathError::Invalid
        });
    }
    let mut operands = Vec::new();
    let mut guard = BlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let round_operator = if id == Some(CSSValueID::kRound) {
        let operator = match guard.Peek().Id() {
            CSSValueID::kNearest => Some(RoundNearest),
            CSSValueID::kUp => Some(RoundUp),
            CSSValueID::kDown => Some(RoundDown),
            CSSValueID::kToZero => Some(RoundToZero),
            _ => None,
        };
        if operator.is_some() {
            guard.ConsumeIncludingWhitespace();
            if guard.Peek().GetType() != kCommaToken {
                return Err(MathError::Invalid);
            }
            guard.ConsumeIncludingWhitespace();
        }
        operator.unwrap_or(RoundNearest)
    } else {
        RoundNearest
    };
    while !guard.AtEnd() {
        if !operands.is_empty() {
            if guard.Peek().GetType() != kCommaToken {
                return Err(MathError::Invalid);
            }
            guard.ConsumeIncludingWhitespace();
        }
        // clamp's none represents an unbounded endpoint, with the category of
        // the center operand. Replace it after validating the argument count.
        if id == Some(CSSValueID::kClamp) && guard.Peek().Id() == CSSValueID::kNone {
            guard.ConsumeIncludingWhitespace();
            operands.push(None);
        } else {
            operands.push(Some(Sum(&mut guard, depth + 1, channels)?.0));
        }
    }
    BuildMathFunction(id.unwrap(), round_operator, operands)
}

// Both tokenized CSS and replayed variable values use the same arity checks
// and typed expression construction once their arguments have been parsed.
fn BuildMathFunction(
    id: CSSValueID,
    round_operator: CSSMathOperator,
    mut operands: Vec<Option<CSSMathExpressionNode>>,
) -> Result<CSSMathExpressionNode, MathError> {
    use CSSMathOperator::*;
    let count = operands.len();
    let operator = match id {
        CSSValueID::kCalc | CSSValueID::kWebkitCalc if count == 1 => {
            return operands.pop().flatten().ok_or(MathError::Invalid);
        }
        CSSValueID::kClamp if count == 3 => {
            // none bounds are removed rather than fabricated numeric values.
            let center = operands[1].take().ok_or(MathError::Invalid)?;
            return match (operands[0].take(), operands[2].take()) {
                (None, None) => Ok(center),
                (None, Some(h)) => CSSMathExpressionNode::Operation(Min, vec![center, h]),
                (Some(l), None) => CSSMathExpressionNode::Operation(Max, vec![l, center]),
                (Some(l), Some(h)) => CSSMathExpressionNode::Operation(Clamp, vec![l, center, h]),
            };
        }
        CSSValueID::kMin => Min,
        CSSValueID::kMax => Max,
        CSSValueID::kRound => {
            if count == 1
                && operands[0]
                    .as_ref()
                    .is_some_and(|n| n.Category() == CalculationResultCategory::Number)
            {
                operands.push(Some(CSSMathExpressionNode::Numeric(
                    CSSNumericLiteralValue::Create(1.0, UnitType::kNumber),
                )));
            }
            if operands.len() != 2 {
                return Err(MathError::Invalid);
            }
            round_operator
        }
        CSSValueID::kMod if count == 2 => Mod,
        CSSValueID::kRem if count == 2 => Rem,
        CSSValueID::kPow if count == 2 => Pow,
        CSSValueID::kAtan2 if count == 2 => Atan2,
        CSSValueID::kHypot if count > 0 => Hypot,
        CSSValueID::kLog if (1..=2).contains(&count) => Log,
        CSSValueID::kAbs if count == 1 => Abs,
        CSSValueID::kSign if count == 1 => Sign,
        CSSValueID::kExp if count == 1 => Exp,
        CSSValueID::kSqrt if count == 1 => Sqrt,
        CSSValueID::kSin if count == 1 => Sin,
        CSSValueID::kCos if count == 1 => Cos,
        CSSValueID::kTan if count == 1 => Tan,
        CSSValueID::kAsin if count == 1 => Asin,
        CSSValueID::kAcos if count == 1 => Acos,
        CSSValueID::kAtan if count == 1 => Atan,
        _ => return Err(MathError::Invalid),
    };
    let operands = operands
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or(MathError::Invalid)?;
    CSSMathExpressionNode::Operation(operator, operands)
}
fn Term<T: TokenStreamTokenizer>(
    s: &mut CSSParserTokenStream<'_, T>,
    depth: usize,
    channels: &[CSSValueID],
) -> Result<(CSSMathExpressionNode, bool), MathError> {
    if depth > 100 {
        return Err(MathError::DepthLimit);
    }
    let node = if s.Peek().GetType() == kLeftParenthesisToken {
        let mut g = BlockGuard::new(s);
        g.ConsumeWhitespace();
        let n = Sum(&mut g, depth + 1, channels)?.0;
        if !g.AtEnd() {
            return Err(MathError::Invalid);
        }
        drop(g);
        n
    } else if s.Peek().GetType() == kFunctionToken {
        // Keep whitespace information outside the block before consuming it.
        return FunctionTerm(s, depth, channels);
    } else if s.Peek().GetType() == kIdentToken && channels.contains(&s.Peek().Id()) {
        let keyword = s.Consume().Id();
        CSSMathExpressionNode::ColorChannelKeyword(
            style_model::css_color_channel_keywords::CSSValueIDToColorChannelKeyword(keyword),
        )
    } else {
        let t = s.Peek().clone();
        let (v, u) = match t.GetType() {
            kNumberToken => (t.NumericValue(), UnitType::kNumber),
            kPercentageToken => (t.NumericValue(), UnitType::kPercentage),
            kDimensionToken => (t.NumericValue(), t.GetUnitType()),
            kIdentToken => (
                match t.Id() {
                    CSSValueID::kInfinity => f64::INFINITY,
                    CSSValueID::kNegativeInfinity => f64::NEG_INFINITY,
                    CSSValueID::kNan => f64::NAN,
                    CSSValueID::kPi => std::f64::consts::PI,
                    CSSValueID::kE => std::f64::consts::E,
                    _ => return Err(MathError::Invalid),
                },
                UnitType::kNumber,
            ),
            _ => return Err(MathError::Invalid),
        };
        UnitCategory(u).ok_or(MathError::Invalid)?;
        s.Consume();
        CSSMathExpressionNode::Numeric(CSSNumericLiteralValue::Create(v, u))
    };
    let ws = s.Peek().GetType() == kWhitespaceToken;
    s.ConsumeWhitespace();
    Ok((node, ws))
}
// Function uses BlockGuard but deliberately leaves following whitespace intact
// for the additive grammar's required whitespace on both sides of +/-.
fn FunctionTerm<T: TokenStreamTokenizer>(
    s: &mut CSSParserTokenStream<'_, T>,
    depth: usize,
    channels: &[CSSValueID],
) -> Result<(CSSMathExpressionNode, bool), MathError> {
    let node = Function(s, depth, channels)?;
    let ws = s.Peek().GetType() == kWhitespaceToken;
    s.ConsumeWhitespace();
    Ok((node, ws))
}
fn Product<T: TokenStreamTokenizer>(
    s: &mut CSSParserTokenStream<'_, T>,
    depth: usize,
    channels: &[CSSValueID],
) -> Result<(CSSMathExpressionNode, bool), MathError> {
    let (mut node, mut ws) = Term(s, depth, channels)?;
    let mut count = depth;
    loop {
        let op = if s.Peek().GetType() == kDelimiterToken {
            match s.Peek().Delimiter() {
                42 => CSSMathOperator::Multiply,
                47 => CSSMathOperator::Divide,
                _ => break,
            }
        } else {
            break;
        };
        count += 1;
        if count > 100 {
            return Err(MathError::DepthLimit);
        }
        s.ConsumeIncludingWhitespace();
        let (rhs, w) = Term(s, depth, channels)?;
        ws = w;
        node = CSSMathExpressionNode::Operation(op, vec![node, rhs])?;
    }
    Ok((node, ws))
}
fn Sum<T: TokenStreamTokenizer>(
    s: &mut CSSParserTokenStream<'_, T>,
    depth: usize,
    channels: &[CSSValueID],
) -> Result<(CSSMathExpressionNode, bool), MathError> {
    let (mut node, mut ws) = Product(s, depth, channels)?;
    let mut count = depth;
    loop {
        let op = if s.Peek().GetType() == kDelimiterToken {
            match s.Peek().Delimiter() {
                43 => CSSMathOperator::Add,
                45 => CSSMathOperator::Subtract,
                _ => break,
            }
        } else {
            break;
        };
        if !ws {
            return Err(MathError::Invalid);
        }
        count += 1;
        if count > 100 {
            return Err(MathError::DepthLimit);
        }
        s.Consume();
        if s.Peek().GetType() != kWhitespaceToken {
            return Err(MathError::Invalid);
        }
        s.ConsumeWhitespace();
        let (rhs, w) = Product(s, depth, channels)?;
        ws = w;
        node = CSSMathExpressionNode::Operation(op, vec![node, rhs])?;
    }
    Ok((node, ws))
}

// Chromium CSSMathExpressionOperation evaluates double values. The foundation
// helpers implement the float instantiations for the computed style calculation tree;
// retain double precision here until the actual platform lowering boundary.
// cpp: platform/geometry/math_functions.h:24-283; ui/gfx/geometry/sin_cos_degrees.h:25-110.
