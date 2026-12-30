// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: parser/container_query_parser.h:26-81; .cc:24-314.
// Pending .cc:277-278 ContainerSelector feature-requirement assembly.
// Reuses ConditionalParser and MediaQueryParser::ConsumeFeature with the
// container FeatureSets (container_query_parser.cc:24-120); the custom
// property and fallback branches of MediaQueryExpValue::Consume
// (media_query_exp.cc:491-530) and the style-range grammar
// (media_query_parser.cc:223-255,341-395) are the style FeatureSet's.
#![allow(non_snake_case)]
use style_parser::css_value::ValueRef;
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use crate::{
    container_query::{ContainerQuery, ContainerQuerySet},
    css_numeric_literal_value::CSSNumericLiteralValue,
    css_value::CSSValuePayload,
    media_queries::{conditional_exp_node::ConditionalExpNode, media_query_exp::*},
    parser::{
        conditional_parser::{ConditionalParser, ParseMode},
        css_parser_context::CSSParserContext,
        css_parser_token::{BlockType, CSSParserTokenType::*},
        css_parser_token_stream::{
            BlockGuard, CSSParserTokenStream, RestoringBlockGuard, TokenStreamTokenizer,
        },
        css_tokenizer::CSSTokenizer,
        media_query_parser::{FeatureSet, MediaQueryFeatureFlags, MediaQueryParser},
        property_parser::ValidateVariableTokensWithArgumentGrammar,
    },
    css_values as values,
    parsed_style_sheet::{Backend, Feature},
};
use foundation::{AtomicString, String, StringView};
use style_values::{CSSValueID};
use std::rc::Rc;

pub type ContainerSet = ContainerQuerySet<values::Value, values::CSSUnparsedDeclarationValue>;
pub type ContainerCondition =
    ConditionalExpNode<values::Value, values::CSSUnparsedDeclarationValue>;

#[derive(Clone, Copy)]
enum ContainerFeatureSetType {
    Size,
    Style,
    State,
    Anchored,
}
/// container_query_parser.cc:24-120: SizeFeatureSet, StyleFeatureSet,
/// StateFeatureSet and AnchoredFeatureSet, with the parser context their
/// MediaQueryExpValue::Consume reads.
#[derive(Clone, Copy)]
struct ContainerFeatureSet<'a> {
    type_: ContainerFeatureSetType,
    context: &'a CSSParserContext,
}
impl ContainerFeatureSet<'_> {
    fn ConsumeUnparsed<T: TokenStreamTokenizer>(
        &self,
        s: &mut CSSParserTokenStream<'_, T>,
        allow_important: bool,
        comparison_ends: bool,
    ) -> Option<ValueRef> {
        let mut tokens = Vec::new();
        let mut annotation = None;
        CollectComponentTokens(s, comparison_ends, &mut tokens, Some(&mut annotation));
        if tokens.is_empty() {
            return None;
        }
        if let Some(index) = annotation {
            let suffix = tokens[index + 1..]
                .iter()
                .filter(|t| !matches!(t.token.GetType(), kWhitespaceToken | kCommentToken))
                .collect::<Vec<_>>();
            if !allow_important
                || suffix.len() != 1
                || suffix[0].token.GetType() != kIdentToken
                || !suffix[0]
                    .token
                    .Value()
                    .ToString()
                    .Utf8()
                    .eq_ignore_ascii_case("important")
            {
                return None;
            }
            tokens.truncate(index);
        }
        let first = tokens
            .iter()
            .position(|t| !matches!(t.token.GetType(), kWhitespaceToken | kCommentToken))
            .unwrap_or(tokens.len());
        let last = tokens
            .iter()
            .rposition(|t| !matches!(t.token.GetType(), kWhitespaceToken | kCommentToken))
            .map_or(first, |i| i + 1);
        let tokens = tokens[first..last].to_vec();
        if !ValidateVariableTokensWithArgumentGrammar(&tokens, false, true, false) {
            return None;
        }
        if allow_important && tokens.len() == 1 && tokens[0].token.GetType() == kIdentToken {
            if let Some(v) = values::wide(tokens[0].token.Id()) {
                return Some(v);
            }
        }
        Some(values::unparsed(
            values::CSSVariableData::FromTokens(tokens, false, false),
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        ))
    }
}
// CSSParserTokenStream owns block boundaries. Copy its tokens and exact lexemes;
// recursion enters BlockGuard instead of discovering blocks from source text.
pub fn CollectComponentTokens<T: TokenStreamTokenizer>(
    s: &mut CSSParserTokenStream<'_, T>,
    comparison_ends: bool,
    tokens: &mut Vec<values::VariableToken>,
    mut annotation: Option<&mut Option<usize>>,
) {
    while !s.AtEnd() {
        let start = s.Offset();
        let token = s.Peek().clone();
        if comparison_ends
            && token.GetType() == kDelimiterToken
            && matches!(token.Delimiter(), 61 | 60 | 62)
        {
            break;
        }
        if token.GetType() == kDelimiterToken && token.Delimiter() == 33 {
            if let Some(index) = annotation.as_deref_mut() {
                *index = Some(tokens.len());
            }
        }
        if token.GetBlockType() == BlockType::kBlockStart {
            let mut block = BlockGuard::new(s);
            tokens.push(values::VariableToken {
                token,
                text: block
                    .StringRangeAt(start, block.Offset() - start)
                    .ToString(),
            });
            CollectComponentTokens(&mut block, false, tokens, None);
            if block.Peek().GetBlockType() == BlockType::kBlockEnd {
                let end = block.Offset();
                let length = block.LookAheadOffset() + 1 - end;
                tokens.push(values::VariableToken {
                    token: block.Peek().clone(),
                    text: block.StringRangeAt(end, length).ToString(),
                });
            }
        } else {
            s.Consume();
            tokens.push(values::VariableToken {
                token,
                text: s.StringRangeAt(start, s.Offset() - start).ToString(),
            });
        }
    }
}

// Rechrom glue: wraps a parsed numeric literal as the CSSValue the container
// feature set evaluates (Blink keeps the CSSPrimitiveValue itself).
fn CSSValueFromNumericLiteral(value: &CSSNumericLiteralValue) -> ValueRef {
    if let Some(math) = value.MathValue() {
        values::math(math.expression.clone(), math.range)
    } else {
        values::numeric(value.DoubleValue(), value.GetType())
    }
}
impl FeatureSet for ContainerFeatureSet<'_> {
    type Value = values::Value;
    type UnparsedValue = values::CSSUnparsedDeclarationValue;
    fn IsAllowed(&self, name: &AtomicString, runtime: &MediaQueryFeatureFlags) -> bool {
        match self.type_ {
            ContainerFeatureSetType::Size => matches!(
                name.Utf8().as_str(),
                "width"
                    | "min-width"
                    | "max-width"
                    | "height"
                    | "min-height"
                    | "max-height"
                    | "inline-size"
                    | "min-inline-size"
                    | "max-inline-size"
                    | "block-size"
                    | "min-block-size"
                    | "max-block-size"
                    | "aspect-ratio"
                    | "min-aspect-ratio"
                    | "max-aspect-ratio"
                    | "orientation"
            ),
            ContainerFeatureSetType::Style => {
                name.length() >= 3 && name.at(0) == 45 && name.at(1) == 45
            }
            ContainerFeatureSetType::State => {
                matches!(name.Utf8().as_str(), "stuck" | "snapped" | "scrollable")
                    || name == "scrolled" && runtime.CSSScrolledContainerQueriesEnabled()
            }
            ContainerFeatureSetType::Anchored => name == "fallback",
        }
    }
    fn IsAllowedWithoutValue(&self, name: &AtomicString, _: &MediaQueryFeatureFlags) -> bool {
        match self.type_ {
            ContainerFeatureSetType::Size => matches!(
                name.Utf8().as_str(),
                "width" | "height" | "inline-size" | "block-size" | "aspect-ratio" | "orientation"
            ),
            _ => true,
        }
    }
    fn IsAllowedWithValue(&self, _: &AtomicString, _: &MediaQueryFeatureFlags) -> bool {
        true
    }
    fn IsRangeTypeFeature(&self, name: &AtomicString) -> bool {
        matches!(self.type_, ContainerFeatureSetType::Size)
            && matches!(
                name.Utf8().as_str(),
                "width" | "height" | "inline-size" | "block-size" | "aspect-ratio" | "orientation"
            )
    }
    fn IsCaseSensitive(&self) -> bool {
        matches!(self.type_, ContainerFeatureSetType::Style)
    }
    fn SupportsElementDependent(&self) -> bool {
        true
    }
    fn SupportsStyleRange(&self) -> bool {
        matches!(self.type_, ContainerFeatureSetType::Style)
    }
    // cpp: parser/media_query_parser.cc:223-255,341-395.
    fn ConsumeStyleRange<T: TokenStreamTokenizer>(
        &self,
        s: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        let start = s.Save();
        let result = (|| {
            let v1 = self.ConsumeUnparsed(s, false, true)?;
            if s.AtEnd() {
                return None;
            }
            let op1 = MediaQueryParser::ConsumeComparison(s);
            if op1 == MediaQueryOperator::kNone {
                return None;
            }
            let v2 = self.ConsumeUnparsed(s, false, true)?;
            let reference = match v2.Payload() {
                CSSValuePayload::kUnparsedDeclarationClass(v) => Rc::new(v.clone()),
                _ => return None,
            };
            let left = MediaQueryExpComparison::new(&MediaQueryExpValue::FromValue(v1), op1);
            let right = if s.AtEnd() {
                MediaQueryExpComparison::default()
            } else {
                let op2 = MediaQueryParser::ConsumeComparison(s);
                if op2 == MediaQueryOperator::kNone || ((op2 as i32) - (op1 as i32)).abs() > 1 {
                    return None;
                }
                let v3 = self.ConsumeUnparsed(s, false, true)?;
                if !s.AtEnd() {
                    return None;
                }
                MediaQueryExpComparison::new(&MediaQueryExpValue::FromValue(v3), op2)
            };
            Some(Rc::new(ConditionalExpNode::Feature(
                MediaQueryExp::CreateStyleRange(
                    reference,
                    &MediaQueryExpBounds::new(&left, &right),
                    true,
                )?,
            )))
        })();
        if result.is_none() {
            s.Restore(start);
        }
        result
    }
    // cpp: media_query_exp.cc:491-605 (MediaQueryExpValue::Consume).
    fn ConsumeValue<T: TokenStreamTokenizer>(
        &self,
        feature: &AtomicString,
        s: &mut CSSParserTokenStream<'_, T>,
        runtime: &MediaQueryFeatureFlags,
    ) -> Option<MediaQueryExpValue<values::Value>> {
        if feature.length() >= 3 && feature.at(0) == 45 && feature.at(1) == 45 {
            return self
                .ConsumeUnparsed(s, true, false)
                .map(MediaQueryExpValue::FromValue);
        }
        if feature == "fallback" {
            return crate::parser::property_parser::ConsumeAnchoredFallbackQueryValue(
                s,
                self.context.Mode(),
            )
            .map(MediaQueryExpValue::FromValue);
        }
        let value = ConsumeMediaQueryExpValue(feature, s, runtime)?;
        Some(match value {
            MediaQueryExpValue::Invalid => MediaQueryExpValue::Invalid,
            MediaQueryExpValue::Id(id) => MediaQueryExpValue::Id(id),
            MediaQueryExpValue::Value(v) => MediaQueryExpValue::Value(CSSValueFromNumericLiteral(&v)),
            MediaQueryExpValue::Ratio(v) => MediaQueryExpValue::FromRatio(
                CSSValueFromNumericLiteral(&v.0),
                CSSValueFromNumericLiteral(&v.1),
            ),
        })
    }
    fn UseCountRangeSyntax(&self) {
        self.context.CountWebFeature(Feature::ContainerRangeSyntax);
    }
}

/// cpp: parser/container_query_parser.h:26-81 (ContainerQueryParser). Owns
/// its MediaQueryParser (`media_query_parser_`) as in Blink.
pub struct ContainerQueryParser<'a> {
    context: &'a CSSParserContext,
    media_query_parser_: MediaQueryParser,
}
impl<'a> ContainerQueryParser<'a> {
    pub fn new(context: &'a CSSParserContext) -> Self {
        Self {
            context,
            media_query_parser_: MediaQueryParser::new(MediaQueryFeatureFlags {
                scrolled_container_queries: true,
                ..Default::default()
            }),
        }
    }
    // RuntimeEnabledFeatures::CSSContainerNameOnlyEnabled and
    // CSSCommaSeparatedContainerQueriesEnabled are stable.
    fn ContainerNameOnlyEnabled(&self) -> bool {
        true
    }
    fn CommaSeparatedContainerQueriesEnabled(&self) -> bool {
        true
    }
    fn CreateFeatureSet(&self, type_: ContainerFeatureSetType) -> ContainerFeatureSet<'a> {
        ContainerFeatureSet {
            type_,
            context: self.context,
        }
    }
    pub fn ParseCondition<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        stream.ConsumeWhitespace();
        self.ConsumeCondition(stream, ParseMode::kNormal)
    }
    pub fn ParseConditionString(&mut self, text: &String) -> Option<Rc<ContainerCondition>> {
        let mut stream = CSSParserTokenStream::<CSSTokenizer>::new(StringView::from(text), 0);
        let result = self.ParseCondition(&mut stream);
        stream.AtEnd().then_some(result).flatten()
    }
    fn ConsumeFeature<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        type_: ContainerFeatureSetType,
    ) -> Option<Rc<ContainerCondition>> {
        let set = self.CreateFeatureSet(type_);
        self.media_query_parser_.ConsumeFeature(stream, &set)
    }
    fn ConsumeFeatureQuery<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        type_: ContainerFeatureSetType,
    ) -> Option<Rc<ContainerCondition>> {
        stream.EnsureLookAhead();
        let savepoint = stream.Save();
        if let Some(feature) = self.ConsumeFeature(stream, type_) {
            return Some(feature);
        }
        stream.Restore(savepoint);
        ExpressionParser {
            parent: self,
            type_,
        }
        .ConsumeCondition(stream, ParseMode::kNormal)
    }
    /// `CSSIfParser`'s `style()` branch uses the same style feature grammar as
    /// container queries; exposing this narrow entry avoids a second parser.
    pub fn ConsumeStyleFeatureQuery<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        self.ConsumeFeatureQuery(stream, ContainerFeatureSetType::Style)
    }
    fn ConsumeContainerQuery<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerQuery<values::Value, values::CSSUnparsedDeclarationValue>>> {
        let mut name = AtomicString::default();
        if stream.Peek().GetType() == kIdentToken {
            let id = stream.Peek().Id();
            let value = stream.Peek().Value().ToString().Utf8().to_ascii_lowercase();
            if !matches!(
                id,
                CSSValueID::kNone
                    | CSSValueID::kInitial
                    | CSSValueID::kInherit
                    | CSSValueID::kUnset
                    | CSSValueID::kRevert
                    | CSSValueID::kRevertLayer
                    | CSSValueID::kDefault
            ) && !matches!(value.as_str(), "not" | "and" | "or")
            {
                name =
                    AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
            }
        }
        let query = self.ParseCondition(stream);
        if query.is_some() || !name.IsNull() && self.ContainerNameOnlyEnabled() {
            Some(Rc::new(ContainerQuery::new(name, query)))
        } else {
            None
        }
    }
    pub fn ParseContainerQuerySet<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerSet>> {
        // CSS if(style(...)) still consumes style features independently.
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            return None;
        }
        stream.ConsumeWhitespace();
        let mut queries = Vec::new();
        loop {
            queries.push(self.ConsumeContainerQuery(stream)?);
            stream.ConsumeWhitespace();
            if stream.AtEnd()
                || !self.CommaSeparatedContainerQueriesEnabled()
                || stream.Peek().GetType() != kCommaToken
            {
                break;
            }
            stream.ConsumeIncludingWhitespace();
        }
        Some(Rc::new(ContainerQuerySet::new(queries)))
    }
    pub fn ParseContainerQuerySetString(&mut self, text: &String) -> Option<Rc<ContainerSet>> {
        let mut stream = CSSParserTokenStream::<CSSTokenizer>::new(StringView::from(text), 0);
        let result = self.ParseContainerQuerySet(&mut stream);
        stream.AtEnd().then_some(result).flatten()
    }
}
impl ConditionalParser for ContainerQueryParser<'_> {
    type Value = values::Value;
    type UnparsedValue = values::CSSUnparsedDeclarationValue;
    fn ConsumeLeaf<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        let savepoint = stream.Save();
        stream.ConsumeWhitespace();
        let result = self.ConsumeFeature(stream, ContainerFeatureSetType::Size);
        if result.is_some() && stream.AtEnd() {
            stream.ConsumeWhitespace();
            result
        } else {
            stream.Restore(savepoint);
            None
        }
    }
    fn ConsumeFunction<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        let (type_, name) = match stream.Peek().FunctionId() {
            Some(CSSValueID::kStyle) => (ContainerFeatureSetType::Style, "style"),
            Some(CSSValueID::kScrollState) => (ContainerFeatureSetType::State, "scroll-state"),
            Some(CSSValueID::kAnchored) => (ContainerFeatureSetType::Anchored, "anchored"),
            _ => return None,
        };
        let mut guard = RestoringBlockGuard::new(stream);
        guard.ConsumeWhitespace();
        let query = self.ConsumeFeatureQuery(&mut guard, type_)?;
        if !guard.Release() {
            return None;
        }
        if matches!(type_, ContainerFeatureSetType::Style) {
            self.context.CountWebFeature(Feature::ContainerStyleQuery);
        }
        ConditionalExpNode::Function(Some(query), &AtomicString::from_str(name))
    }
}
struct ExpressionParser<'p, 'a> {
    parent: &'p mut ContainerQueryParser<'a>,
    type_: ContainerFeatureSetType,
}
impl ConditionalParser for ExpressionParser<'_, '_> {
    type Value = values::Value;
    type UnparsedValue = values::CSSUnparsedDeclarationValue;
    fn ConsumeLeaf<T: TokenStreamTokenizer>(
        &mut self,
        s: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        self.parent.ConsumeFeature(s, self.type_)
    }
    fn ConsumeFunction<T: TokenStreamTokenizer>(
        &mut self,
        _: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ContainerCondition>> {
        None
    }
}
