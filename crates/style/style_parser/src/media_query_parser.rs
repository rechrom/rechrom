// Copyright 2014 The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Ledger uses C++ physical / effective / mapped / omitted / pending lines.
// Effective excludes comments, blanks, preprocessor/includes, namespaces and
// lines consisting only of braces/parentheses/semicolons.
// parser/media_query_parser.cc: 661 / 418 / 408 / 10 / 0 (complete).
// Mapped: 25-28,30-164,176-228,229-259,263-339,341-395,
// 397-438,441-445,447-659. The container-only style-range ranges are
// implemented by the container feature sets of ContainerQueryParser in the
// style facade (parser/container_query_parser.rs).
// Omitted: 165-174 (GC allocation of the fake parser context).
// Source ledger (third_party/blink/renderer/core/css/):
// - parser/media_query_parser.cc:30-228,263-339,397-438,447-659: media-query path.
// - media_query_exp.cc:479-488: plain-feature value wrapping.
// - parser/css_variable_parser.cc:39-43: variable-name test.
// MediaQueryExpValue::Consume (media_query_exp.cc:491-605) is reached through
// the FeatureSet, which names the CSSValue class its consumer produces.
#![allow(non_snake_case, non_camel_case_types)]
use super::conditional_parser::{ConditionalParser, ConsumeIfDelimiter, ConsumeIfIdent, ParseMode};
use super::css_parser_token::{CSSParserToken, CSSParserTokenType::*};
use super::css_parser_token_stream::{Boundary, CSSParserTokenStream, TokenStreamTokenizer};
use super::css_tokenizer::CSSTokenizer;
use crate::conditional_exp_node::ConditionalExpNode;
use crate::css_numeric_literal_value::CSSNumericLiteralValue;
use crate::media_query::{MediaQuery, RestrictorType};
use crate::media_query_exp::{
    ConsumeMediaQueryExpValue, MediaQueryExp, MediaQueryExpBounds, MediaQueryExpComparison,
    MediaQueryExpValue, MediaQueryOperator,
};
use crate::media_query_set::MediaQuerySet;
use foundation::{AtomicString, String, StringView};
use std::rc::Rc;

/// RuntimeEnabledFeatures read by the media/container query grammar and the
/// custom-media evaluator (runtime_enabled_features.json5 stable-status
/// defaults). Callers that run with another feature state pass their value.
#[derive(Clone, Copy)]
pub struct MediaQueryFeatureFlags {
    pub custom_media: bool,
    pub scrolled_container_queries: bool,
    pub prefers_reduced_data: bool,
    pub forced_colors: bool,
    pub navigation_controls: bool,
    pub origin_trials_sample_api: bool,
    pub viewport_segments: bool,
    pub device_posture: bool,
    pub inverted_colors: bool,
    pub additional_windowing_controls: bool,
}
impl Default for MediaQueryFeatureFlags {
    fn default() -> Self {
        Self {
            custom_media: false,
            scrolled_container_queries: false,
            prefers_reduced_data: false,
            forced_colors: true,
            navigation_controls: false,
            origin_trials_sample_api: false,
            viewport_segments: true,
            device_posture: true,
            inverted_colors: false,
            additional_windowing_controls: false,
        }
    }
}
impl MediaQueryFeatureFlags {
    pub fn CSSCustomMediaEnabled(&self) -> bool {
        self.custom_media
    }
    pub fn CSSScrolledContainerQueriesEnabled(&self) -> bool {
        self.scrolled_container_queries
    }
    pub fn PrefersReducedDataEnabled(&self) -> bool {
        self.prefers_reduced_data
    }
    pub fn ForcedColorsEnabled(&self) -> bool {
        self.forced_colors
    }
    pub fn MediaQueryNavigationControlsEnabled(&self) -> bool {
        self.navigation_controls
    }
    pub fn OriginTrialsSampleAPIEnabled(&self) -> bool {
        self.origin_trials_sample_api
    }
    pub fn ViewportSegmentsEnabled(&self) -> bool {
        self.viewport_segments
    }
    pub fn DevicePostureEnabled(&self) -> bool {
        self.device_posture
    }
    pub fn InvertedColorsEnabled(&self) -> bool {
        self.inverted_colors
    }
    pub fn DesktopPWAsAdditionalWindowingControlsEnabled(&self) -> bool {
        self.additional_windowing_controls
    }
}

// Kept: Blink MediaQueryParser::FeatureSet (parser/media_query_parser.h:44-72) is
// virtual with 5 subclasses: MediaQueryFeatureSet here and the
// ContainerQueryParser size/style/state/anchored feature sets. Each set also
// names the CSSValue class its MediaQueryExpValue::Consume
// (media_query_exp.cc:491-605) produces: numeric literals for media queries,
// typed production CSSValues for container queries.
pub trait FeatureSet {
    type Value;
    type UnparsedValue;
    fn IsAllowed(&self, name: &AtomicString, runtime: &MediaQueryFeatureFlags) -> bool;
    fn IsAllowedWithoutValue(&self, name: &AtomicString, runtime: &MediaQueryFeatureFlags)
        -> bool;
    fn IsAllowedWithValue(&self, name: &AtomicString, runtime: &MediaQueryFeatureFlags) -> bool;
    fn IsRangeTypeFeature(&self, name: &AtomicString) -> bool;
    fn IsCaseSensitive(&self) -> bool;
    fn SupportsElementDependent(&self) -> bool;
    fn SupportsStyleRange(&self) -> bool;
    // cpp: parser/media_query_parser.cc:229-259,341-395 (style ranges).
    fn ConsumeStyleRange<T: TokenStreamTokenizer>(
        &self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ConditionalExpNode<Self::Value, Self::UnparsedValue>>>;
    // cpp: media_query_exp.cc:491-605 (MediaQueryExpValue::Consume).
    fn ConsumeValue<T: TokenStreamTokenizer>(
        &self,
        feature: &AtomicString,
        stream: &mut CSSParserTokenStream<'_, T>,
        runtime: &MediaQueryFeatureFlags,
    ) -> Option<MediaQueryExpValue<Self::Value>>;
    // cpp: parser/media_query_parser.cc:441-445 (UseCountRangeSyntax).
    fn UseCountRangeSyntax(&self);
}
/// cpp: parser/media_query_parser.cc:30-135 (MediaQueryFeatureSet).
pub struct MediaQueryFeatureSet;
impl FeatureSet for MediaQueryFeatureSet {
    type Value = CSSNumericLiteralValue;
    type UnparsedValue = CSSNumericLiteralValue;
    fn IsAllowed(&self, n: &AtomicString, r: &MediaQueryFeatureFlags) -> bool {
        IsAllowed(n, r)
    }
    fn IsAllowedWithoutValue(&self, n: &AtomicString, r: &MediaQueryFeatureFlags) -> bool {
        IsAllowedWithoutValue(n, r)
    }
    fn IsAllowedWithValue(&self, n: &AtomicString, r: &MediaQueryFeatureFlags) -> bool {
        IsAllowedWithValue(n, r)
    }
    fn IsRangeTypeFeature(&self, n: &AtomicString) -> bool {
        IsRangeTypeFeature(n)
    }
    fn IsCaseSensitive(&self) -> bool {
        false
    }
    fn SupportsElementDependent(&self) -> bool {
        false
    }
    fn SupportsStyleRange(&self) -> bool {
        false
    }
    fn ConsumeStyleRange<T: TokenStreamTokenizer>(
        &self,
        _: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ConditionalExpNode<CSSNumericLiteralValue>>> {
        unreachable!("media features have no style ranges")
    }
    fn ConsumeValue<T: TokenStreamTokenizer>(
        &self,
        feature: &AtomicString,
        stream: &mut CSSParserTokenStream<'_, T>,
        runtime: &MediaQueryFeatureFlags,
    ) -> Option<MediaQueryExpValue<CSSNumericLiteralValue>> {
        ConsumeMediaQueryExpValue(feature, stream, runtime)
    }
    fn UseCountRangeSyntax(&self) { /* Source telemetry remains pending. */
    }
}

// cpp: parser/css_variable_parser.cc:39-43
fn IsValidVariableName(name: &AtomicString) -> bool {
    name.length() >= 3 && name.at(0) == 45 && name.at(1) == 45
}
// cpp: parser/media_query_parser.cc:30-48
fn IsAllowed(feature: &AtomicString, runtime: &MediaQueryFeatureFlags) -> bool {
    !(matches!(
        feature.Utf8().as_str(),
        "inline-size"
            | "min-inline-size"
            | "max-inline-size"
            | "block-size"
            | "min-block-size"
            | "max-block-size"
            | "stuck"
            | "snapped"
            | "scrollable"
    ) || (feature == "scrolled" && runtime.CSSScrolledContainerQueriesEnabled())
        || (IsValidVariableName(feature) && !runtime.CSSCustomMediaEnabled()))
}
// cpp: parser/media_query_parser.cc:50-111
fn IsAllowedWithoutValue(feature: &AtomicString, runtime: &MediaQueryFeatureFlags) -> bool {
    matches!(
        feature.Utf8().as_str(),
        "monochrome"
            | "color"
            | "color-index"
            | "grid"
            | "height"
            | "width"
            | "device-height"
            | "device-width"
            | "orientation"
            | "aspect-ratio"
            | "device-aspect-ratio"
            | "hover"
            | "any-hover"
            | "-webkit-transform-3d"
            | "pointer"
            | "any-pointer"
            | "-webkit-device-pixel-ratio"
            | "resolution"
            | "display-mode"
            | "scan"
            | "color-gamut"
            | "prefers-color-scheme"
            | "prefers-contrast"
            | "prefers-reduced-motion"
            | "overflow-inline"
            | "overflow-block"
            | "update"
            | "prefers-reduced-transparency"
            | "scripting"
    ) || (feature == "prefers-reduced-data" && runtime.PrefersReducedDataEnabled())
        || (feature == "forced-colors" && runtime.ForcedColorsEnabled())
        || (feature == "navigation-controls" && runtime.MediaQueryNavigationControlsEnabled())
        || (feature == "origin-trial-test" && runtime.OriginTrialsSampleAPIEnabled())
        || (matches!(
            feature.Utf8().as_str(),
            "horizontal-viewport-segments" | "vertical-viewport-segments"
        ) && runtime.ViewportSegmentsEnabled())
        || (feature == "device-posture" && runtime.DevicePostureEnabled())
        || (feature == "inverted-colors" && runtime.InvertedColorsEnabled())
        || IsValidVariableName(feature)
        || (runtime.DesktopPWAsAdditionalWindowingControlsEnabled()
            && matches!(feature.Utf8().as_str(), "display-state" | "resizable"))
}
// cpp: parser/media_query_parser.cc:113-117
fn IsAllowedWithValue(feature: &AtomicString, runtime: &MediaQueryFeatureFlags) -> bool {
    !runtime.CSSCustomMediaEnabled() || !IsValidVariableName(feature)
}
// cpp: parser/media_query_parser.cc:119-135
fn IsRangeTypeFeature(feature: &AtomicString) -> bool {
    matches!(
        feature.Utf8().as_str(),
        "height"
            | "width"
            | "device-height"
            | "device-width"
            | "aspect-ratio"
            | "device-aspect-ratio"
            | "resolution"
            | "color"
            | "color-index"
            | "monochrome"
            | "-webkit-device-pixel-ratio"
            | "horizontal-viewport-segments"
            | "vertical-viewport-segments"
    )
}
// cpp: parser/media_query_parser.cc:178-185
fn IsRestrictorOrLogicalOperator(token: &CSSParserToken) -> bool {
    ["not", "and", "or", "only", "layer"]
        .iter()
        .any(|word| token.Value().ToString().Utf8().eq_ignore_ascii_case(word))
}
// cpp: parser/media_query_parser.cc:187-195
fn ConsumeUntilCommaInclusive<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
) -> bool {
    stream.SkipUntilPeekedTypeIs(&[kCommaToken]);
    if stream.Peek().GetType() != kCommaToken {
        return false;
    }
    stream.ConsumeIncludingWhitespace();
    true
}
// cpp: parser/media_query_parser.cc:197-219
fn IsComparisonDelimiter(c: u16) -> bool {
    matches!(c, 60 | 62 | 61)
}
fn SkipUntilComparisonOrColon<T: TokenStreamTokenizer>(stream: &mut CSSParserTokenStream<'_, T>) {
    while !stream.AtEnd() {
        stream.SkipUntilPeekedTypeIs(&[kDelimiterToken, kColonToken]);
        if stream.AtEnd() {
            return;
        }
        if stream.Peek().GetType() == kDelimiterToken {
            if IsComparisonDelimiter(stream.Peek().Delimiter()) {
                return;
            }
            stream.Consume();
        } else {
            debug_assert_eq!(stream.Peek().GetType(), kColonToken);
            return;
        }
    }
}


/// cpp: parser/media_query_parser.h:22-162 and .cc (MediaQueryParser). The runtime
/// feature state is the parser's own; container queries reuse its feature
/// grammar through `ConsumeFeature` with their own FeatureSet.
pub struct MediaQueryParser {
    runtime: MediaQueryFeatureFlags,
}
impl MediaQueryParser {
    pub fn new(runtime: MediaQueryFeatureFlags) -> Self {
        Self { runtime }
    }
    pub fn RuntimeFeatures(&self) -> &MediaQueryFeatureFlags {
        &self.runtime
    }
    // cpp: parser/media_query_parser.cc:137-163
    pub fn ParseMediaQuerySet(&mut self, text: StringView) -> MediaQuerySet<CSSNumericLiteralValue> {
        let mut stream = CSSParserTokenStream::<CSSTokenizer>::new(text, 0);
        self.ParseMediaQuerySetFromStream(&mut stream)
    }
    pub fn ParseMediaQuerySetFromStream<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> MediaQuerySet<CSSNumericLiteralValue> {
        self.ParseImpl(stream, false)
    }
    pub fn ParseMediaCondition<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> MediaQuerySet<CSSNumericLiteralValue> {
        self.ParseImpl(stream, true)
    }
    pub fn ParseCustomMediaDefinition<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> MediaQuerySet<CSSNumericLiteralValue> {
        let mut boundary = Boundary::new(stream, kSemicolonToken);
        self.ParseMediaQuerySetFromStream(&mut boundary)
    }
    // cpp: parser/media_query_parser.cc:263-282
    fn ConsumeRestrictor<T: TokenStreamTokenizer>(
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> RestrictorType {
        if ConsumeIfIdent(stream, "not") {
            RestrictorType::kNot
        } else if ConsumeIfIdent(stream, "only") {
            RestrictorType::kOnly
        } else {
            RestrictorType::kNone
        }
    }
    fn ConsumeType<T: TokenStreamTokenizer>(
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<AtomicString> {
        if stream.Peek().GetType() != kIdentToken || IsRestrictorOrLogicalOperator(stream.Peek()) {
            return None;
        }
        let value = stream.ConsumeIncludingWhitespace().Value().ToString();
        Some(AtomFromString(&value))
    }
    // cpp: parser/media_query_parser.cc:284-312
    pub fn ConsumeComparison<T: TokenStreamTokenizer>(
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> MediaQueryOperator {
        use MediaQueryOperator::*;
        if stream.Peek().GetType() != kDelimiterToken
            || !IsComparisonDelimiter(stream.Peek().Delimiter())
        {
            return kNone;
        }
        match stream.Peek().Delimiter() {
            61 => {
                stream.ConsumeIncludingWhitespace();
                kEq
            }
            c @ (60 | 62) => {
                stream.Consume();
                if ConsumeIfDelimiter(stream, 61) {
                    if c == 60 {
                        kLe
                    } else {
                        kGe
                    }
                } else {
                    stream.ConsumeWhitespace();
                    if c == 60 {
                        kLt
                    } else {
                        kGt
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    // cpp: parser/media_query_parser.cc:314-339; .h:95-100 (media features are case insensitive).
    fn ConsumeAllowedName<T: TokenStreamTokenizer, F: FeatureSet>(
        &self,
        stream: &mut CSSParserTokenStream<'_, T>,
        set: &F,
    ) -> Option<AtomicString> {
        if stream.Peek().GetType() != kIdentToken {
            return None;
        }
        let mut name = AtomFromString(&stream.Peek().Value().ToString());
        if !set.IsCaseSensitive() {
            name = name.ToAsciiLower();
        }
        if !set.IsAllowed(&name, &self.runtime) {
            return None;
        }
        stream.ConsumeIncludingWhitespace();
        Some(name)
    }
    fn ConsumeRangeContextFeatureName<T: TokenStreamTokenizer, F: FeatureSet>(
        &self,
        stream: &mut CSSParserTokenStream<'_, T>,
        set: &F,
    ) -> Option<AtomicString> {
        self.ConsumeAllowedName(stream, set)
            .filter(|n| set.IsRangeTypeFeature(n))
    }
    // cpp: parser/media_query_parser.cc:397-438,447-564 (ConsumeFeature).
    pub fn ConsumeFeature<T: TokenStreamTokenizer, F: FeatureSet>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        set: &F,
    ) -> Option<Rc<ConditionalExpNode<F::Value, F::UnparsedValue>>> {
        use MediaQueryOperator::*;
        let start = stream.Save();
        if let Some(name) = self.ConsumeAllowedName(stream, set) {
            if stream.AtEnd() && set.IsAllowedWithoutValue(&name, &self.runtime) {
                let exp = if self.runtime.CSSCustomMediaEnabled()
                    && IsValidVariableName(&name)
                    && !set.IsAllowedWithValue(&name, &self.runtime)
                {
                    MediaQueryExp::CreateCustomMedia(&name)
                } else {
                    MediaQueryExp::CreateWithBounds(&name, &MediaQueryExpBounds::default())
                };
                return Some(Rc::new(ConditionalExpNode::Feature(exp)));
            }
            if stream.Peek().GetType() == kColonToken
                && set.IsAllowedWithValue(&name, &self.runtime)
            {
                stream.ConsumeIncludingWhitespace();
                // media_query_exp.cc:479-488: empty values are delegated too.
                if let Some(value) = set.ConsumeValue(&name, stream, &self.runtime) {
                    if stream.AtEnd() {
                        return Some(Self::Feature(
                            &name,
                            MediaQueryExpComparison::default(),
                            MediaQueryExpComparison::FromValue(&value),
                        ));
                    }
                }
            }
        }
        stream.Restore(start);
        if set.SupportsStyleRange() {
            return set.ConsumeStyleRange(stream);
        }
        if let Some(name) = self.ConsumeRangeContextFeatureName(stream, set) {
            if !stream.AtEnd() {
                let op = Self::ConsumeComparison(stream);
                if op != kNone {
                    if let Some(value) = set.ConsumeValue(&name, stream, &self.runtime) {
                        if stream.AtEnd() {
                            set.UseCountRangeSyntax();
                            return Some(Self::Feature(
                                &name,
                                MediaQueryExpComparison::default(),
                                MediaQueryExpComparison::new(&value, op),
                            ));
                        }
                    }
                }
            }
        }
        stream.Restore(start);
        SkipUntilComparisonOrColon(stream);
        if stream.AtEnd() {
            return None;
        }
        let offset_after_value1 = stream.LookAheadOffset();
        let op1 = Self::ConsumeComparison(stream);
        if op1 == kNone {
            return None;
        }
        let name = self.ConsumeRangeContextFeatureName(stream, set)?;
        stream.ConsumeWhitespace();
        let after_feature_name = stream.Save();
        stream.Restore(start);
        let value1 = set.ConsumeValue(&name, stream, &self.runtime)?;
        if stream.LookAheadOffset() != offset_after_value1 {
            return None;
        }
        stream.Restore(after_feature_name);
        if stream.AtEnd() {
            set.UseCountRangeSyntax();
            return Some(Self::Feature(
                &name,
                MediaQueryExpComparison::new(&value1, op1),
                MediaQueryExpComparison::default(),
            ));
        }
        let op2 = Self::ConsumeComparison(stream);
        if !((matches!(op1, kLt | kLe) && matches!(op2, kLt | kLe))
            || (matches!(op1, kGt | kGe) && matches!(op2, kGt | kGe)))
        {
            return None;
        }
        let value2 = set.ConsumeValue(&name, stream, &self.runtime)?;
        set.UseCountRangeSyntax();
        Some(Self::Feature(
            &name,
            MediaQueryExpComparison::new(&value1, op1),
            MediaQueryExpComparison::new(&value2, op2),
        ))
    }
    fn Feature<V, U>(
        name: &AtomicString,
        left: MediaQueryExpComparison<V>,
        right: MediaQueryExpComparison<V>,
    ) -> Rc<ConditionalExpNode<V, U>> {
        Rc::new(ConditionalExpNode::Feature(
            MediaQueryExp::CreateWithBounds(name, &MediaQueryExpBounds::new(&left, &right)),
        ))
    }
    // cpp: parser/media_query_parser.cc:600-628
    fn ConsumeQuery<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<MediaQuery<CSSNumericLiteralValue>> {
        let savepoint = stream.Save();
        let restrictor = Self::ConsumeRestrictor(stream);
        if let Some(media_type) = Self::ConsumeType(stream) {
            let text = StringFromAtom(&media_type);
            if !ConsumeIfIdent(stream, "and") {
                return Some(MediaQuery::new(restrictor, text, None));
            }
            let node = self.ConsumeCondition(stream, ParseMode::kWithoutOr)?;
            return Some(MediaQuery::new(restrictor, text, Some(node)));
        }
        stream.Restore(savepoint);
        self.ConsumeCondition(stream, ParseMode::kNormal)
            .map(|node| MediaQuery::new(RestrictorType::kNone, String::from("all"), Some(node)))
    }
    // cpp: parser/media_query_parser.cc:584-598,630-655
    fn ParseImpl<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        condition_only: bool,
    ) -> MediaQuerySet<CSSNumericLiteralValue> {
        stream.ConsumeWhitespace();
        if stream.AtEnd() {
            return MediaQuerySet::Create();
        }
        if condition_only {
            let query = self
                .ConsumeCondition(stream, ParseMode::kNormal)
                .map(|node| MediaQuery::new(RestrictorType::kNone, String::from("all"), Some(node)))
                .unwrap_or_else(MediaQuery::CreateNotAll);
            return MediaQuerySet::FromQueries(vec![Rc::new(query)]);
        }
        let mut queries = Vec::new();
        loop {
            let query = self.ConsumeQuery(stream);
            let ok = query.is_some() && (stream.AtEnd() || stream.Peek().GetType() == kCommaToken);
            queries.push(Rc::new(if ok {
                query.unwrap()
            } else {
                MediaQuery::CreateNotAll()
            }));
            if stream.AtEnd() || !ConsumeUntilCommaInclusive(stream) {
                break;
            }
        }
        MediaQuerySet::FromQueries(queries)
    }
}
impl ConditionalParser for MediaQueryParser {
    type Value = CSSNumericLiteralValue;
    type UnparsedValue = CSSNumericLiteralValue;
    // cpp: parser/media_query_parser.cc:566-582
    fn ConsumeLeaf<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ConditionalExpNode<CSSNumericLiteralValue>>> {
        stream.ConsumeWhitespace();
        let feature = self.ConsumeFeature(stream, &MediaQueryFeatureSet);
        if feature.is_some() {
            stream.ConsumeWhitespace();
        }
        feature
    }
    fn ConsumeFunction<T: TokenStreamTokenizer>(
        &mut self,
        _stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Rc<ConditionalExpNode<CSSNumericLiteralValue>>> {
        None
    }
}

/// cpp: MediaQuerySet::Create(text, execution_context), media_list.cc:60-74,
/// with the stable runtime-feature state.
pub fn ParseMediaQuerySet(text: &str) -> MediaQuerySet<CSSNumericLiteralValue> {
    MediaQueryParser::new(MediaQueryFeatureFlags::default())
        .ParseMediaQuerySet(StringView::from(text))
}

/// HTMLSourceElement::CreateMediaQueryList, html_source_element.cc:70-82.
/// An empty media attribute has no list; nonempty media compiles exactly once.
pub type HTMLSourceMediaQuerySet = MediaQuerySet<CSSNumericLiteralValue>;
pub fn CompileHTMLSourceMediaQuery(text: &str) -> Option<Rc<HTMLSourceMediaQuerySet>> {
    (!text.is_empty()).then(|| Rc::new(ParseMediaQuerySet(text)))
}

fn AtomFromString(text: &String) -> AtomicString {
    if text.IsNull() {
        AtomicString::default()
    } else if let Some(bytes) = text.Span8() {
        AtomicString::from_latin1(bytes)
    } else {
        AtomicString::from_utf16(text.Span16().unwrap())
    }
}
fn StringFromAtom(atom: &AtomicString) -> String {
    if atom.IsNull() {
        String::default()
    } else if atom.Is8Bit() {
        String::from_latin1(atom.Span8())
    } else {
        String::from_utf16(atom.Span16())
    }
}
