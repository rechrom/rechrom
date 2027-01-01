// Copyright 2020 The Chromium Authors. All rights reserved.
// BSD-style license; see the LICENSE file.
// cpp: third_party/blink/renderer/core/css/resolver/style_cascade.h
// cpp: third_party/blink/renderer/core/css/resolver/style_cascade.cc
// Source ledger, Chromium commit 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Complete StyleCascade production logic, including token/variable/function
// substitution, attr/env/if, numeric coercion and safe-area processing.
// Source ledger (physical/effective/mapped/omitted/pending):
//   style_cascade.h:   868 /  406 /  340 /  66 / 0
//   style_cascade.cc: 3155 / 2405 / 2247 / 158 / 0
//   total:           4023 / 2811 / 2587 / 224 / 0
// Effective means nonblank source lines after removing comments, retaining
// declarations, delimiters and preprocessing. mapped + omitted + pending =
// effective. Batch 1 mapped 711; batch 2 adds 1300; batch 3 adds 576
// (h 49 + cc 527), and classifies the final 24 boilerplate/diagnostic lines
// as omitted. No production source remains pending.
// Mapped source is every effective line in h:71-864 and cc:85-3143 except
// the explicit omissions below. Required external class API adapters and the
// separate CascadeInterpolations dependency do not inflate this ledger.
// Omitted header: 5-6,8,10-31,33,35-49,51,53-54,56,72,74-76,78,80-81,
// 201-202,245,301,303,340,503,505,799,818-820,866,868.
// Omitted implementation: 5,7-8,10-79,81,83,89,111,114,156,172,186,282,
// 285,292,362,382-383,400,406,412,513,684,902,926,939,945,948,965,
// 981-982,990,996-997,1010,1019,1021,1171-1172,1185,1189,1343-1344,
// 1367,1369,1424-1425,1433-1434,1462-1463,1466,1542,1658,1757,1849,
// 1998,2105,2367-2368,2374-2375,2380,2430,2497,2555,2755-2756,2793,
// 2862,2864,2868,2870-2872,2906,3095-3097,3141,3145-3147,3149-3153,3155.
// Omissions are preprocessing/includes, namespace/forward/allocator/access/
// deleted-copy/alias boilerplate, test friendship, diagnostics and metrics.
// Header 245 ApplyAppearance and 799 ApplyReferencesSafeAreaInsetBottom are
// unused declarations without definitions in this source pair and have no
// production body to map; they are explicitly omitted, not fake methods.
// Free map lookup helpers cc:209-227 are integrated into the Rust HashMap
// get/cloned paths, retaining missing-vs-explicit-null variable shadowing.
// The container query helper cc:232-268 and the local if() handler run over
// the concrete container-query evaluator and IfCondition nodes. The
// operations StyleCascade performs on the classes around it (CSSVariableData,
// the parser, registries, @function rules, StyleBuilder) are methods of the
// StyleResolverState that owns this element's resolution
// (style_resolver_state/cascade_operations.rs).
#![allow(non_snake_case)]

pub mod active_interpolations;
pub mod apply;
pub mod cascade_resolver;
pub use crate::engine;
use crate::engine::{StyleCascadeEngine, InterpolationContext, VariableSource, VariableSubstitution, VariableSubstitutionContext};

use style_parser::css_value::ValueRef;
pub use active_interpolations::{
    ActiveInterpolations, ActiveInterpolationsMap, InterpolationKind,
    ParseAnimationInterpolations, ParseTransitionInterpolations,
};
pub use apply::{
    ApplyInlineProperties, ApplyLentMatchResultWithFilter, ApplyMatchResult,
    ApplyMatchResultWithFilter, CascadeFallback,
    DocumentScope, StyleCascadeInputs, StyleCascadeOutput,
};
pub use cascade_resolver::CascadeResolver;

use style_sheets::style_rule::StyleRuleBaseRef;
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use super::cascade_filter::CascadeFilter;
use super::cascade_map::CascadeMap;
use super::cascade_origin::CascadeOrigin;
use super::cascade_priority::CascadePriority;
use super::match_result::{
    MatchResult, MatchedProperties, MatchedPropertySet, MixinParameterBindings, TreeScope,
};
use super::style_resolver_state::{ResolverValue, StyleResolverState};
use crate::css_syntax_definition::CSSSyntaxDefinition;
use crate::css_values::{CSSUnparsedDeclarationValue, CSSVariableData};
use style_sheets::if_condition::IfCondition;
use style_sheets::media_queries::conditional_exp_node::ConditionalExpNodeVisitor;
use style_sheets::media_queries::media_query_exp::MediaQueryExp;
use style_sheets::parser::container_query_parser::ContainerSet;
use style_sheets::parsed_style_sheet::{StyleRuleFunctionRef, QuerySet};
use crate::css_primitive_value::UnitType;
use crate::css_property_name::CSSPropertyName;
use crate::kleene_value::{KleeneAnd, KleeneNot, KleeneOr, KleeneValue};
use crate::media_queries::media_query_exp::{
    MediaQueryExpBounds, MediaQueryExpValue, MediaQueryOperator,
};
use crate::parser::css_parser_context::CSSParserContext;
use crate::parser::css_parser_local_context::CSSParserLocalContext;
use crate::parser::css_parser_token::{
    BlockType, CSSParserToken, CSSParserTokenType, NeedsInsertedComment,
};
use crate::parser::css_parser_token_stream::{BlockGuard, CSSParserTokenStream};
use crate::parser::css_tokenizer::CSSTokenizer;
use crate::properties::css_property::{CSSProperty, Flags};
use foundation::Length;
use foundation::{AtomicString, WritingDirectionMode, WritingMode};
use style_values::{CSSBitset, CSSPropertyID, ConvertToCSSPropertyID, EOverflow, EPosition, EScrollbarWidth};
use foundation::{String, StringView};
use style_values::{CSSValueID};
use layout_style::style::appearance::AppearanceValue;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use CSSParserTokenType::*;

// Both @function calls and @apply expansion introduce local variables.
// Ordinary var() lookup and fallback do not need a local scope.
const HAS_LOCAL_SCOPES: bool =
    CSS_REGISTRY.Contains(CSSModule::Functions) || CSS_REGISTRY.Contains(CSSModule::Mixins);
type ParserContext = CSSParserContext;
type TokenStream<'a> = CSSParserTokenStream<'a, CSSTokenizer>;
pub(crate) type Variable = Rc<CSSVariableData>;
pub(crate) type VariableMap = HashMap<AtomicString, Option<Variable>>;
type Frame = Rc<RefCell<FunctionContext>>;
// cpp: MediaQueryFeatureExpNode over the production CSSValue classes.
pub(crate) type MediaQueryFeatureExpNode = MediaQueryExp<ResolverValue, CSSUnparsedDeclarationValue>;

// cpp dependency: resolver/cascade_interpolations.h:22-62. These borrowed map
// references retain the source's requirement that incoming maps outlive cascade.
struct CascadeInterpolationEntry<'a, M> {
    map: &'a M,
    origin: CascadeOrigin,
}
struct CascadeInterpolations<'a, M> {
    entries: Vec<CascadeInterpolationEntry<'a, M>>,
}
impl<'a, M> CascadeInterpolations<'a, M> {
    fn new() -> Self {
        Self {
            entries: Vec::with_capacity(4),
        }
    }
    fn Add(&mut self, map: &'a M, origin: CascadeOrigin) {
        assert!(
            self.entries.len() < 4,
            "CascadeInterpolations source limit is four maps"
        );
        self.entries.push(CascadeInterpolationEntry { map, origin });
    }
    fn Reset(&mut self) {
        self.entries.clear();
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionRuleKind {
    Declarations,
    Supports,
    Media,
    Container,
    Navigation,
    Other,
}
// cpp: style_cascade.h:300-373; cc:1033-1175.
pub struct TokenSequence {
    last_token: CSSParserToken,
    last_non_whitespace_token: CSSParserToken,
    original_text: String,
    animation_tainted: bool,
    features: u32,
    attr_taint_ranges: Vec<(u32, u32)>,
}
impl TokenSequence {
    pub fn new() -> Self {
        Self {
            last_token: CSSParserToken::new(kEOFToken, BlockType::kNotBlock),
            last_non_whitespace_token: CSSParserToken::new(kEOFToken, BlockType::kNotBlock),
            original_text: String::new(),
            animation_tainted: false,
            features: 0,
            attr_taint_ranges: Vec::new(),
        }
    }
    fn FromData(b: &StyleResolverState<'_>, data: &CSSVariableData) -> Self {
        let mut out = Self::new();
        out.animation_tainted = b.VariableAnimationTainted(data);
        out.features = b.VariableFeatures(data) & !(1 << 4);
        out
    }
    pub fn IsAnimationTainted(&self) -> bool {
        self.animation_tainted
    }
    pub fn OriginalText(&self) -> String {
        self.original_text.clone()
    }
    pub fn GetAttrTaintedRanges(&self) -> &[(u32, u32)] {
        &self.attr_taint_ranges
    }
    fn NonWhitespace(token: &CSSParserToken) -> bool {
        !matches!(token.GetType(), kWhitespaceToken | kCommentToken)
    }
    fn AppendText(
        &mut self,
        b: &StyleResolverState<'_>,
        text: StringView,
        tainted: bool,
        limit: usize,
    ) -> bool {
        if self.original_text.length() as usize + text.length() as usize > limit {
            return false;
        }
        let start = self.original_text.length();
        let mut tokenizer = CSSTokenizer::new(text.clone(), 0);
        let first = tokenizer.TokenizeSingleWithComments();
        if !first.IsEOF() {
            self.features |= b.ExtractVariableFeatures(&first);
            if NeedsInsertedComment(&self.last_token, &first) {
                self.original_text.push_str("/**/");
            }
            self.last_token = first.CopyWithoutValue();
            if Self::NonWhitespace(&first) {
                self.last_non_whitespace_token = first;
            }
            loop {
                let token = tokenizer.TokenizeSingleWithComments();
                if token.IsEOF() {
                    break;
                }
                self.features |= b.ExtractVariableFeatures(&token);
                self.last_token = token.CopyWithoutValue();
                if Self::NonWhitespace(&token) {
                    self.last_non_whitespace_token = token;
                }
            }
        }
        self.original_text.push_string(&text.ToString());
        if tainted {
            self.attr_taint_ranges
                .push((start, self.original_text.length()));
        }
        true
    }
    fn AppendValue(
        &mut self,
        b: &StyleResolverState<'_>,
        value: &ResolverValue,
        tainted: bool,
        limit: usize,
    ) -> bool {
        self.AppendText(b, StringView::from(&value.CssText()), tainted, limit)
    }
    fn AppendData(
        &mut self,
        b: &StyleResolverState<'_>,
        data: &CSSVariableData,
        tainted: bool,
        limit: usize,
    ) -> bool {
        if !self.AppendText(b, StringView::from(&b.VariableText(data)), tainted, limit) {
            return false;
        }
        self.animation_tainted |= b.VariableAnimationTainted(data);
        true
    }
    fn AppendToken(
        &mut self,
        b: &StyleResolverState<'_>,
        token: &CSSParserToken,
        tainted: bool,
        text: StringView,
    ) {
        self.features |= b.ExtractVariableFeatures(token);
        let start = self.original_text.length();
        if NeedsInsertedComment(&self.last_token, token) {
            self.original_text.push_str("/**/");
        }
        self.last_token = token.CopyWithoutValue();
        if Self::NonWhitespace(token) {
            self.last_non_whitespace_token = token.clone();
        }
        self.original_text.push_string(&text.ToString());
        if tainted {
            self.attr_taint_ranges
                .push((start, self.original_text.length()));
        }
    }
    fn AppendSequence(
        &mut self,
        b: &StyleResolverState<'_>,
        sequence: &TokenSequence,
        tainted: bool,
        limit: usize,
    ) -> bool {
        if !self.AppendText(
            b,
            StringView::from(&sequence.original_text),
            tainted || !sequence.attr_taint_ranges.is_empty(),
            limit,
        ) {
            return false;
        }
        self.animation_tainted |= sequence.animation_tainted;
        true
    }
    fn AppendFallback(
        &mut self,
        b: &StyleResolverState<'_>,
        sequence: &TokenSequence,
        tainted: bool,
        limit: usize,
    ) -> bool {
        if self.original_text.length() as usize + sequence.original_text.length() as usize > limit {
            return false;
        }
        let start = self.original_text.length();
        let text = StringView::from(&sequence.original_text);
        if text.IsEmpty() {
            return true;
        }
        let text = b.StripTrailingWhitespaceAndComments(text);
        let mut tokenizer = CSSTokenizer::new(text.clone(), 0);
        let first = tokenizer.TokenizeSingleWithComments();
        if NeedsInsertedComment(&self.last_token, &first) {
            self.original_text.push_str("/**/");
        }
        self.original_text.push_string(&text.ToString());
        self.last_token = sequence.last_non_whitespace_token.clone();
        self.last_non_whitespace_token = sequence.last_non_whitespace_token.clone();
        self.animation_tainted |= sequence.animation_tainted;
        self.features |= sequence.features;
        if tainted {
            self.attr_taint_ranges
                .push((start, self.original_text.length()));
        }
        true
    }
    fn BuildVariableData(&self, b: &StyleResolverState<'_>) -> Variable {
        b.NewVariableData(
            self.original_text.clone(),
            self.animation_tainted,
            !self.attr_taint_ranges.is_empty(),
            self.features,
        )
    }
}
// cpp: style_cascade.h:502-541. Owned handles preserve the source call-stack
// lifetime while allowing reentrant resolution of locals in the same frame.
struct FunctionContext {
    function: Option<Rc<StyleRuleFunctionRef>>,
    tree_scope: Option<Rc<dyn TreeScope>>,
    arguments: VariableMap,
    locals: VariableMap,
    unresolved_locals: VariableMap,
    local_types: HashMap<AtomicString, Rc<CSSSyntaxDefinition>>,
    parent: Option<Frame>,
    invocation_count: usize,
}
// cpp: style_cascade.h:822-825,854,856-857,861,863-864
pub struct StyleCascade<'a, 's> {
    engines: &'a StyleCascadeEngine,
    state_: &'a StyleResolverState<'s>,
    match_result_: MatchResult,
    interpolations_: CascadeInterpolations<'a, ActiveInterpolationsMap>,
    map_: CascadeMap,
    has_applied_: bool,
    needs_collect_from_match_result_: bool,
    needs_collect_from_interpolations_: bool,
    depends_on_cascade_affecting_property_: bool,
    effective_zoom_changed_: bool,
}
impl<'a, 's> StyleCascade<'a, 's> {
    // cpp: style_cascade.h:79
    pub fn new(engines: &'a StyleCascadeEngine, state: &'a StyleResolverState<'s>) -> Self {
        Self::new_with(engines, state, MatchResult::default())
    }
    // cpp: style_cascade.h:79 followed by MutableMatchResult
    // (style_cascade.cc:284-288). Blink's collector fills the cascade's own
    // MatchResult in place; Rechrom's resolver collects into its element
    // owner and lends that one MatchResult here instead of allocating a
    // fresh one and copying into it.
    pub fn WithMatchResult(engines: &'a StyleCascadeEngine, state: &'a StyleResolverState<'s>, match_result: MatchResult) -> Self {
        let mut cascade = Self::new_with(engines, state, match_result);
        cascade.needs_collect_from_match_result_ = true;
        cascade
    }
    fn new_with(engines: &'a StyleCascadeEngine, state: &'a StyleResolverState<'s>, match_result: MatchResult) -> Self {
        Self {
            engines,
            state_: state,
            match_result_: match_result,
            interpolations_: CascadeInterpolations::new(),
            map_: CascadeMap::new(),
            has_applied_: false,
            needs_collect_from_match_result_: false,
            needs_collect_from_interpolations_: false,
            depends_on_cascade_affecting_property_: false,
            effective_zoom_changed_: false,
        }
    }
    /// Returns the lent MatchResult to its owner (with the dependency flags
    /// the cascade's container queries added, as Blink's
    /// `cascade.GetMatchResult()` shows them, style_resolver.cc:1824).
    pub fn TakeMatchResult(&mut self) -> MatchResult {
        std::mem::replace(&mut self.match_result_, MatchResult::Unallocated())
    }
    pub fn GetMatchResult(&self) -> &MatchResult {
        &self.match_result_
    }
    // cpp: style_cascade.cc:284-288
    pub fn MutableMatchResult(&mut self) -> &mut MatchResult {
        self.needs_collect_from_match_result_ = true;
        &mut self.match_result_
    }
    // cpp: style_cascade.cc:290-295
    pub fn AddInterpolations(
        &mut self,
        map: &'a ActiveInterpolationsMap,
        origin: CascadeOrigin,
    ) {
        self.needs_collect_from_interpolations_ = true;
        self.interpolations_.Add(map, origin);
    }
    // cpp: style_cascade.cc:297-334
    pub fn Apply(&mut self, filter: CascadeFilter) {
        if browser_tracing::enabled() {
            DECLARATION_PROFILE.with(|profile| profile.set(DeclarationProfile::default()));
        }
        let _trace = browser_tracing::span("style_resolve", "StyleCascade.Apply");
        self.CollectDeclarationsIfNeeded();
        self.state_.InvalidateLengthConversionData();
        if self.has_applied_ {
            self.map_.ClearAppliedFlags();
        }
        self.has_applied_ = true;
        let b = self.state_;
        let mut resolver = CascadeResolver::new(filter);
        {
            let _phase = browser_tracing::span("style_resolve", "StyleCascade.ApplyHighPriority");
            self.ApplyCascadeAffecting(&mut resolver);
            self.ApplyViewportUnitAffecting(&mut resolver);
            self.ApplyHighPriority(&mut resolver);
        }
        {
            let _phase = browser_tracing::span("style_resolve", "StyleCascade.UpdateFont");
            self.state_.UpdateFont();
        }
        if self.map_.NativeBitset().Has(CSSPropertyID::kLineHeight) {
            self.LookupAndApplyById(CSSPropertyID::kLineHeight, &mut resolver);
        }
        self.state_.UpdateLineHeight();
        {
            let _phase = browser_tracing::span("style_resolve", "StyleCascade.ApplyMatchResult");
            self.ApplyWideOverlapping(&mut resolver);
            self.ApplyMatchResult(&mut resolver);
        }
        self.ApplyInterpolations(&mut resolver);
        self.state_
            .SetComputedStyleFlagsFromAuthorFlags(resolver.AuthorFlags());
        if resolver.Flags() & CSSProperty::kAnimation != 0 {
            self.state_.StyleBuilderMut().SetCanAffectAnimations();
        }
        if resolver.RejectedFlags() & CSSProperty::kLegacyOverlapping != 0 {
            self.state_.SetRejectedLegacyOverlapping();
        }
        self.ApplyUnresolvedEnv(&mut resolver);
    }
    // cpp: style_cascade.cc:336-339
    pub fn ReleaseImportantSet(&mut self) -> Option<CSSBitset> {
        self.CollectDeclarationsIfNeeded();
        self.map_.ReleaseImportantSet()
    }
    // cpp: style_cascade.h:122
    pub fn InlineStyleLost(&self) -> bool {
        self.map_.InlineStyleLost()
    }
    // cpp: style_cascade.cc:341-347
    pub fn Reset(&mut self) {
        self.map_.Reset();
        self.match_result_.Reset();
        self.interpolations_.Reset();
        self.has_applied_ = false;
        self.depends_on_cascade_affecting_property_ = false;
    }
    // cpp: style_cascade.cc:349-378; h:148-153
    pub fn Resolve(
        &mut self,
        name: &CSSPropertyName,
        value: ValueRef,
        tree_scope: Option<Rc<dyn TreeScope>>,
        mixin: Option<Rc<MixinParameterBindings>>,
        origin: CascadeOrigin,
        resolver: &mut CascadeResolver,
    ) -> Option<ValueRef> {
        if !name.IsCustomProperty() && !CSS_REGISTRY.HasCanonical(name.Id()) {
            return None;
        }
        let property = self.PropertyMetadata(name);
        let property = self.ResolveSurrogate(property);
        let mut origin = origin;
        let resolved = self.ResolveValue(
            &property,
            name,
            value,
            tree_scope,
            mixin,
            CascadePriority::FromOrigin(origin),
            &mut origin,
            resolver,
        );
        if resolved.IsCyclicVariableValue() {
            return None;
        }
        if resolved.IsInvalidVariableValue() {
            return Some(self.state_.NewUnsetValue());
        }
        Some(resolved)
    }
    // cpp: style_cascade.cc:380-417
    pub fn GetCascadedValues(&self) -> HashMap<CSSPropertyName, ValueRef> {
        let mut result = HashMap::new();
        for id in self.map_.NativeBitset().begin() {
            let name = CSSPropertyName::new(id);
            let priority = self.map_.At(&name);
            if Self::IsInterpolation(priority) || !priority.HasOrigin() {
                continue;
            }
            result.insert(name, self.ValueAt(priority));
        }
        for name in self.map_.GetCustomMap().keys() {
            let name = CSSPropertyName::custom(name.clone());
            let priority = self.map_.At(&name);
            if Self::IsInterpolation(priority) {
                continue;
            }
            result.insert(name, self.ValueAt(priority));
        }
        result
    }
    // cpp: style_cascade.cc:419-440. Static state-local resolver overload.
    pub fn ResolveForState(
        engines: &'a StyleCascadeEngine,
        state: &'a StyleResolverState<'s>,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        mixin: Option<Rc<MixinParameterBindings>>,
    ) -> Option<ValueRef> {
        let mut cascade = Self::new(engines, state);
        let mut resolver = CascadeResolver::new(CascadeFilter::new());
        cascade.Resolve(
            name,
            value,
            scope,
            mixin,
            CascadeOrigin::kNone,
            &mut resolver,
        )
    }
    // cpp: style_cascade.cc:461-470
    fn CollectDeclarationsIfNeeded(&mut self) {
        if self.needs_collect_from_match_result_ {
            self.CollectFromMatchResult();
            self.needs_collect_from_match_result_ = false;
        }
        if self.needs_collect_from_interpolations_ {
            self.CollectFromInterpolations();
            self.needs_collect_from_interpolations_ = false;
        }
    }
    // cpp: style_cascade.cc:472-494
    fn CollectFromMatchResult(&mut self) {
        self.AddExplicitDefaults();
        for index in 0..self.match_result_.GetMatchedProperties().len() {
            let state = self.state_;
            let builder = self.state_.StyleBuilder();
            let direction =
                WritingDirectionMode::new(builder.GetWritingMode(), builder.Direction());
            let mut depends_on_cascade_affecting_property = false;
            let map = &mut self.map_;
            state.ExpandCascade(
                &self.match_result_.GetMatchedProperties()[index],
                index,
                &mut |priority, name| {
                    if name.IsCustomProperty() {
                        map.AddCustom(name.RegisteredName().clone(), priority);
                    } else {
                        let mut property = *CSSProperty::Get(name.Id());
                        if property.IsSurrogate() {
                            depends_on_cascade_affecting_property = true;
                            property = state.SurrogateFor(&property, direction);
                        }
                        map.Add(property.PropertyID(), priority);
                    }
                },
            );
            self.depends_on_cascade_affecting_property_ |= depends_on_cascade_affecting_property;
        }
    }
    // cpp: style_cascade.cc:496-531
    fn CollectFromInterpolations(&mut self) {
        for index in 0..self.interpolations_.entries.len() {
            let entry = &self.interpolations_.entries[index];
            let origin = entry.origin;
            let entries = self.state_.InterpolationEntries(entry.map);
            for (name, _) in entries {
                if !name.IsCustomProperty() && !CSS_REGISTRY.HasCanonical(name.Id()) {
                    continue;
                }
                let priority = CascadePriority::FromParts(
                    origin,
                    false,
                    0,
                    false,
                    false,
                    false,
                    0,
                    name.Id() as u16,
                    index as u16,
                );
                if name.IsCustomProperty() {
                    self.map_.AddCustom(name.RegisteredName().clone(), priority);
                } else {
                    let property = self.ResolveSurrogate(*CSSProperty::Get(name.Id()));
                    self.map_.Add(property.PropertyID(), priority);
                    if let Some(visited) = property.GetVisitedProperty() {
                        self.map_.Add(visited.PropertyID(), priority);
                    }
                }
            }
        }
    }
    // cpp: style_cascade.cc:541-603
    fn AddExplicitDefaults(&mut self) {
        if !self.effective_zoom_changed_ {
            return;
        }
        for id in [
            CSSPropertyID::kBorderTopWidth,
            CSSPropertyID::kBorderRightWidth,
            CSSPropertyID::kBorderBottomWidth,
            CSSPropertyID::kBorderLeftWidth,
            CSSPropertyID::kOutlineWidth,
            CSSPropertyID::kColumnRuleWidth,
            CSSPropertyID::kRowRuleWidth,
        ] {
            if CSS_REGISTRY.HasCanonical(id) {
                self.map_.Add(id, CascadePriority::FromOrigin(CascadeOrigin::kNone));
            }
        }
        if self
            .state_
            .StandardizedBrowserZoomEnabled()
        {
            for id in [
                CSSPropertyID::kLetterSpacing,
                CSSPropertyID::kLineHeight,
                CSSPropertyID::kStrokeDasharray,
                CSSPropertyID::kStrokeDashoffset,
                CSSPropertyID::kTextIndent,
                CSSPropertyID::kTextShadow,
                CSSPropertyID::kTextUnderlineOffset,
                CSSPropertyID::kWebkitTextStrokeWidth,
                CSSPropertyID::kWebkitBorderHorizontalSpacing,
                CSSPropertyID::kWebkitBorderVerticalSpacing,
                CSSPropertyID::kWordSpacing,
            ] {
                if CSS_REGISTRY.HasCanonical(id) {
                    self.map_.Add(id, CascadePriority::FromOrigin(CascadeOrigin::kNone));
                }
            }
        }
    }
    // cpp: style_cascade.cc:605-612
    fn ResetAndCollectAgain(&mut self) {
        self.map_.Reset();
        self.depends_on_cascade_affecting_property_ = false;
        self.needs_collect_from_match_result_ = true;
        self.needs_collect_from_interpolations_ = true;
        self.CollectDeclarationsIfNeeded();
    }
    // cpp: style_cascade.cc:614-655
    fn ApplyCascadeAffecting(&mut self, resolver: &mut CascadeResolver) {
        let direction = self.state_.StyleBuilder().Direction();
        let writing_mode = self.state_.StyleBuilder().GetWritingMode();
        let zoom = self.state_.StyleBuilder().EffectiveZoom();
        for id in [
            CSSPropertyID::kDirection,
            CSSPropertyID::kWritingMode,
            CSSPropertyID::kZoom,
        ] {
            if self.map_.NativeBitset().Has(id) {
                self.LookupAndApplyById(id, resolver);
            }
        }
        let mut recollect = false;
        if self.depends_on_cascade_affecting_property_
            && (direction != self.state_.StyleBuilder().Direction()
                || writing_mode != self.state_.StyleBuilder().GetWritingMode())
        {
            recollect = true;
        }
        if zoom != self.state_.StyleBuilder().EffectiveZoom() {
            self.effective_zoom_changed_ = true;
            recollect = true;
        }
        if recollect {
            self.ResetAndCollectAgain();
        }
    }
    // cpp: style_cascade.cc:659-696
    fn ApplyViewportUnitAffecting(&mut self, resolver: &mut CascadeResolver) {
        use layout_style::style::computed_style_constants::PseudoId;
        if !self.IsRootElement()
            || self.state_.IsForPseudoElement()
            || self
                .match_result_
                .PseudoElementStyles()
                .Has(PseudoId::kPseudoIdScrollbar)
        {
            return;
        }
        for id in [
            CSSPropertyID::kOverflowX,
            CSSPropertyID::kOverflowY,
            CSSPropertyID::kScrollbarGutter,
            CSSPropertyID::kScrollbarWidth,
        ] {
            if self.map_.NativeBitset().Has(id) {
                self.LookupAndApplyById(id, resolver);
            }
        }
        let to_subtract = {
            let builder = self.state_.StyleBuilder();
            self.state_.ComputeScrollbarWidthsForViewportUnits(
                builder.OverflowX(),
                builder.OverflowY(),
                self.state_.BuilderScrollbarGutter(&builder),
                builder.ScrollbarWidth(),
                builder.GetWritingMode(),
            )
        };
        if self.state_.SmallerViewportUnitsEnabled() {
            self.state_
                .SubtractScrollbarsFromViewportUnits(&to_subtract);
        }
        self.state_
            .StyleBuilderMut()
            .SetUnconditionalScrollbarSize(&to_subtract);
    }
    // cpp: style_cascade.cc:698-706
    fn ApplyHighPriority(&mut self, resolver: &mut CascadeResolver) {
        let mut bits = self.map_.HighPriorityBits();
        while bits != 0 {
            let index = bits.trailing_zeros();
            bits &= bits - 1;
            self.LookupAndApplyById(ConvertToCSSPropertyID(index as i32), resolver);
        }
    }
    // cpp: style_cascade.cc:708-804
    fn ApplyWideOverlapping(&mut self, resolver: &mut CascadeResolver) {
        let border_image = self.state_.BorderImageLonghands().to_vec();
        self.ApplyWide(CSSPropertyID::kWebkitBorderImage, &border_image, resolver);
        self.ApplyWide(
            CSSPropertyID::kPerspectiveOrigin,
            &[
                CSSPropertyID::kWebkitPerspectiveOriginX,
                CSSPropertyID::kWebkitPerspectiveOriginY,
            ],
            resolver,
        );
        self.ApplyWide(
            CSSPropertyID::kTransformOrigin,
            &[
                CSSPropertyID::kWebkitTransformOriginX,
                CSSPropertyID::kWebkitTransformOriginY,
                CSSPropertyID::kWebkitTransformOriginZ,
            ],
            resolver,
        );
        self.ApplyWide(
            CSSPropertyID::kVerticalAlign,
            &[CSSPropertyID::kBaselineSource],
            resolver,
        );
        self.ApplyWide(
            CSSPropertyID::kWebkitBoxDecorationBreak,
            &[CSSPropertyID::kBoxDecorationBreak],
            resolver,
        );
        if self.state_.CSSLineClampEnabled() && !self.state_.CSSLineClampAsShorthandEnabled() {
            self.ApplyWide(
                CSSPropertyID::kLineClamp,
                &[CSSPropertyID::kAlternativeWebkitLineClampLonghand],
                resolver,
            );
        }
    }
    fn ApplyWide(
        &mut self,
        wide: CSSPropertyID,
        narrow: &[CSSPropertyID],
        resolver: &mut CascadeResolver,
    ) {
        if !CSS_REGISTRY.HasCanonical(wide) {
            return;
        }
        let property = CSSProperty::Get(wide);
        if !resolver.Filter().Accepts(property) {
            return;
        }
        let name = property.GetCSSPropertyName();
        if self.map_.Find(&name).is_none() {
            return;
        }
        self.LookupAndApplyProperty(&name, property, resolver);
        let priority = self.map_.At(&name);
        for id in narrow {
            if let Some(p) = self.map_.FindMut(&CSSPropertyName::new(*id)) {
                if *p < priority {
                    *p = CascadePriority::WithAlreadyApplied(*p, true);
                }
            }
        }
    }
    // cpp: style_cascade.cc:810-852
    fn ApplyMatchResult(&mut self, resolver: &mut CascadeResolver) {
        let mut trace = browser_tracing::span("style_resolve", "StyleCascade.ApplyDeclarations");
        let native_started = browser_tracing::enabled().then(std::time::Instant::now);
        let properties: Vec<_> = self.map_.NativeBitset().BeginAfterHighPriority().collect();
        let mut native_applied = 0usize;
        for id in properties {
            let name = CSSPropertyName::new(id);
            let priority = self.map_.At(&name);
            if priority.IsAlreadyApplied() || Self::IsInterpolation(priority) {
                continue;
            }
            let property = CSSProperty::Get(id);
            if resolver.Rejects(property) {
                continue;
            }
            native_applied += 1;
            self.LookupAndApplyDeclaration(&name, property, resolver);
        }
        let custom_started = browser_tracing::enabled().then(std::time::Instant::now);
        let custom: Vec<_> = self.map_.GetCustomMap().keys().cloned().collect();
        trace.set("native", native_applied as f64);
        trace.set("custom", custom.len() as f64);
        if let (Some(native), Some(custom_t)) = (native_started, custom_started) {
            trace.set("native_ms", custom_t.duration_since(native).as_secs_f64() * 1e3);
        }
        if browser_tracing::enabled() {
            let p =
                DECLARATION_PROFILE.with(|profile| profile.replace(DeclarationProfile::default()));
            trace.set("resolve_ms", p.resolve_ns as f64 / 1e6);
            trace.set("apply_ms", p.apply_ns as f64 / 1e6);
            trace.set("slowest_ms", p.max_ns as f64 / 1e6);
            trace.set("slowest_property_id", p.max_id);
        }
        for name in custom {
            let name = CSSPropertyName::custom(name);
            let priority = self.map_.At(&name);
            if priority.IsAlreadyApplied() || Self::IsInterpolation(priority) {
                continue;
            }
            let property = self.PropertyMetadata(&name);
            if resolver.Rejects(&property) {
                continue;
            }
            self.LookupAndApplyDeclaration(&name, &property, resolver);
        }
    }
    // cpp: style_cascade.cc:854-860
    fn ApplyInterpolations(&mut self, resolver: &mut CascadeResolver) {
        for index in 0..self.interpolations_.entries.len() {
            let entry = &self.interpolations_.entries[index];
            let map = entry.map;
            let origin = entry.origin;
            self.ApplyInterpolationMap(map, origin, index, resolver);
        }
    }
    // cpp: style_cascade.cc:862-895
    fn ApplyInterpolationMap(
        &mut self,
        map: &ActiveInterpolationsMap,
        origin: CascadeOrigin,
        index: usize,
        resolver: &mut CascadeResolver,
    ) {
        for (name, interpolations) in self.state_.InterpolationEntries(map) {
            if !name.IsCustomProperty() && !CSS_REGISTRY.HasCanonical(name.Id()) {
                continue;
            }
            let priority = CascadePriority::WithAlreadyApplied(
                CascadePriority::FromParts(
                    origin,
                    false,
                    0,
                    false,
                    false,
                    false,
                    0,
                    name.Id() as u16,
                    index as u16,
                ),
                true,
            );
            let raw_property = self.PropertyMetadata(&name);
            if resolver.Rejects(&raw_property) {
                continue;
            }
            let property = self.ResolveSurrogate(raw_property);
            let name = if name.IsCustomProperty() {
                name
            } else {
                property.GetCSSPropertyName()
            };
            let Some(p) = self.map_.FindMut(&name) else {
                continue;
            };
            if *p >= priority {
                continue;
            }
            *p = priority;
            self.ApplyInterpolation(&name, &property, priority, &interpolations, resolver);
        }
    }
    // cpp: style_cascade.cc:897-934
    fn ApplyInterpolation(
        &mut self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        priority: CascadePriority,
        interpolations: &ActiveInterpolations,
        resolver: &mut CascadeResolver,
    ) {
        let state = self.state_;
        let request = InterpolationContext {
            property: &interpolations.property,
            kind: interpolations.kind,
            values: &interpolations.values,
        };
        let origin = match interpolations.kind {
            InterpolationKind::Invalidatable => CascadeOrigin::kAnimation,
            InterpolationKind::Transition => CascadeOrigin::kTransition,
        };
        match self.engines.interpolation.Apply(&request) {
            Ok(value) => state.ApplySampledInterpolation(interpolations, value, origin, state, self, resolver),
            Err(operation) => state.unsupported(operation),
        }
        if let Some(visited) = property.GetVisitedProperty() {
            let visited_name = visited.GetCSSPropertyName();
            if let Some(p) = self.map_.FindMut(&visited_name) {
                if priority < *p {
                    *p = CascadePriority::WithAlreadyApplied(*p, false);
                    self.LookupAndApplyProperty(&visited_name, visited, resolver);
                }
            }
        }
        let _ = name; // Custom names are retained for interpolation environment callbacks.
    }
    // cpp: style_cascade.cc:936-941
    pub fn LookupAndApply(&mut self, name: &CSSPropertyName, resolver: &mut CascadeResolver) {
        let property = self.PropertyMetadata(name);
        self.LookupAndApplyProperty(name, &property, resolver);
    }
    fn LookupAndApplyById(&mut self, id: CSSPropertyID, resolver: &mut CascadeResolver) {
        self.LookupAndApplyProperty(&CSSPropertyName::new(id), CSSProperty::Get(id), resolver);
    }
    // cpp: style_cascade.cc:943-960
    fn LookupAndApplyProperty(
        &mut self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        resolver: &mut CascadeResolver,
    ) {
        if self.map_.Find(name).is_none() {
            return;
        }
        if resolver.Rejects(property) {
            return;
        }
        self.LookupAndApplyValue(name, property, resolver);
    }
    // cpp: style_cascade.cc:962-972
    fn LookupAndApplyValue(
        &mut self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        resolver: &mut CascadeResolver,
    ) {
        let priority = self.map_.At(name);
        if (priority.GetOrigin() as u8) < CascadeOrigin::kAnimation as u8 {
            self.LookupAndApplyDeclaration(name, property, resolver);
        } else if (priority.GetOrigin() as u8) >= CascadeOrigin::kAnimation as u8 {
            self.LookupAndApplyInterpolation(name, property, resolver);
        }
    }
    // cpp: style_cascade.cc:974-1000. Resolve before applying the scoped value.
    fn LookupAndApplyDeclaration(
        &mut self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        resolver: &mut CascadeResolver,
    ) {
        let p = self
            .map_
            .FindMut(name)
            .expect("lookup declaration has priority");
        if p.IsAlreadyApplied() {
            return;
        }
        *p = CascadePriority::WithAlreadyApplied(*p, true);
        let priority = *p;
        let mut origin = priority.GetOrigin();
        let value = if origin == CascadeOrigin::kNone {
            self.state_.NewUnsetValue()
        } else {
            self.ValueAt(priority)
        };
        let scope = self.GetTreeScope(priority);
        let mixin = self.GetMixinParameterBindings(priority);
        let started = browser_tracing::enabled().then(std::time::Instant::now);
        let value = self.ResolveValue(
            property,
            name,
            value,
            scope.clone(),
            mixin,
            priority,
            &mut origin,
            resolver,
        );
        let value = self.state_.EnsureScopedValue(
            property.PropertyID(), value, scope.and_then(|tree| tree.RootNode()),
        );
        let resolved = started.map(|_| std::time::Instant::now());
        self.state_
            .ApplyPhysicalProperty(name, property, self.state_, &value);
        if let (Some(started), Some(resolved)) = (started, resolved) {
            let applied = std::time::Instant::now();
            DECLARATION_PROFILE.with(|profile| {
                let mut p = profile.get();
                let resolve = resolved.duration_since(started).as_nanos() as u64;
                let apply = applied.duration_since(resolved).as_nanos() as u64;
                p.resolve_ns += resolve;
                p.apply_ns += apply;
                if resolve + apply > p.max_ns {
                    p.max_ns = resolve + apply;
                    p.max_id = name.Id() as u16 as f64;
                }
                profile.set(p);
            });
        }
    }
    // cpp: style_cascade.cc:1002-1027. The complete function precedes
    // the requested 1029 cutoff; the IsRootElement helper follows it.
    fn LookupAndApplyInterpolation(
        &mut self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        resolver: &mut CascadeResolver,
    ) {
        let p = self
            .map_
            .FindMut(name)
            .expect("lookup interpolation has priority");
        if p.IsAlreadyApplied() {
            return;
        }
        *p = CascadePriority::WithAlreadyApplied(*p, true);
        let priority = *p;
        if property.IsVisited() {
            return;
        }
        let map = self.interpolations_.entries[priority.GetDeclarationIndex()].map;
        let handle = self.ToPropertyHandle(name, priority);
        let interpolations = self
            .state_
            .FindInterpolation(map, &handle)
            .expect("source CHECK: interpolation handle must exist");
        self.ApplyInterpolation(name, property, priority, &interpolations, resolver);
    }
    // cpp: style_cascade.cc:145-166; matched-property data access uses the
    // actual erased CSSPropertyValueSet class API, not another property model.
    fn ValueAt(&self, priority: CascadePriority) -> ValueRef {
        self.state_.PropertyValueAt(
            self.match_result_.GetMatchedProperties()[priority.GetRuleIndex()]
                .properties
                .as_ref(),
            priority.GetDeclarationIndex(),
        )
    }
    fn PropertyMetadata(&self, name: &CSSPropertyName) -> CSSProperty {
        if name.IsCustomProperty() {
            self.state_
                .CustomPropertyMetadata(name.RegisteredName())
        } else {
            *CSSProperty::Get(name.Id())
        }
    }
    // cpp: style_cascade.cc:168-176
    fn ToPropertyHandle(
        &self,
        name: &CSSPropertyName,
        priority: CascadePriority,
    ) -> CSSPropertyName {
        let id = ConvertToCSSPropertyID(priority.GetRuleIndex() as i32);
        if id == CSSPropertyID::kVariable {
            self.state_.CustomPropertyHandle(name.RegisteredName())
        } else {
            self.state_.CSSPropertyHandle(CSSProperty::Get(id))
        }
    }
    // cpp: style_cascade.cc:195-207
    fn IsInterpolation(priority: CascadePriority) -> bool {
        matches!(
            priority.GetOrigin(),
            CascadeOrigin::kAnimation | CascadeOrigin::kTransition
        )
    }
    // cpp: style_cascade.cc:1029-1031
    fn IsRootElement(&self) -> bool {
        let element = self.state_.GetElement();
        self.state_
            .DocumentElement()
            .is_some_and(|root| Rc::ptr_eq(&root, &element))
    }
    // cpp: style_cascade.cc:3106-3128
    fn GetTreeScope(&self, priority: CascadePriority) -> Option<Rc<dyn TreeScope>> {
        match priority.GetOrigin() {
            CascadeOrigin::kAuthor => {
                let properties =
                    &self.match_result_.GetMatchedProperties()[priority.GetRuleIndex()];
                Some(
                    self.match_result_
                        .ScopeFromTreeOrderHandle(properties.data_.tree_order),
                )
            }
            CascadeOrigin::kAuthorPresentationalHint => {
                Some(self.state_.DocumentTreeScope())
            }
            _ => None,
        }
    }
    fn GetMixinParameterBindings(
        &self,
        priority: CascadePriority,
    ) -> Option<Rc<MixinParameterBindings>> {
        if priority.GetOrigin() == CascadeOrigin::kAuthor {
            self.match_result_.GetMatchedProperties()[priority.GetRuleIndex()]
                .MixinBindings()
                .cloned()
        } else {
            None
        }
    }
    // cpp: style_cascade.cc:3130-3143
    fn ResolveSurrogate(&mut self, property: CSSProperty) -> CSSProperty {
        if !property.IsSurrogate() {
            return property;
        }
        self.depends_on_cascade_affecting_property_ = true;
        let builder = self.state_.StyleBuilder();
        self.state_.SurrogateFor(
            &property,
            WritingDirectionMode::new(builder.GetWritingMode(), builder.Direction()),
        )
    }
    // cpp: style_cascade.cc:3101-3104
    fn TreatAsRevertLayer(&self, priority: CascadePriority) -> bool {
        priority.IsTryStyle()
            && !matches!(
                self.state_.StyleBuilder().GetPosition(),
                EPosition::kAbsolute | EPosition::kFixed
            )
    }
    // cpp: style_cascade.cc:3046-3099. Safe-area token resolution and simple-sum check; use counter omitted.
    fn ApplyUnresolvedEnv(&mut self, _resolver: &mut CascadeResolver) {
        if !self.state_.StyleBuilder().HasEnvSafeAreaInsetBottom()
            || !self.map_.NativeBitset().Has(CSSPropertyID::kBottom)
        {
            return;
        }
        let priority = self.map_.At(&CSSPropertyName::new(CSSPropertyID::kBottom));
        if (priority.GetOrigin() as u8) >= CascadeOrigin::kAnimation as u8 {
            return;
        }
        let value = self.ValueAt(priority);
        if !value.IsUnparsedDeclaration() {
            return;
        }
        if !self.state_.UnparsedContainsSafeAreaInsetBottom(&value) {
            return;
        }
        let node = self
            .state_
            .PropertyCycleNode(&CSSPropertyName::new(CSSPropertyID::kBottom));
        self.WithResolverLock(_resolver, node, |this, resolver| {
            let mut sequence = TokenSequence::new();
            let properties = &this.match_result_.GetMatchedProperties()[priority.GetRuleIndex()];
            let scope = this
                .match_result_
                .ScopeFromTreeOrderHandle(properties.data_.tree_order);
            let text = this
                .state_
                .VariableText(&this.state_.UnparsedData(&value));
            let context = this
                .state_
                .UnparsedParserContext(&value)
                .expect("source safe-area unparsed value has parser context");
            let mut stream = TokenStream::new(StringView::from(&text), 0);
            if !this.ResolveTokensInto(
                &mut stream,
                Some(scope),
                resolver,
                &context,
                None,
                kEOFToken,
                &mut sequence,
            ) {
                return;
            }
            if this.state_.IsSimpleSum(sequence.OriginalText()) {
                this.state_
                    .StyleBuilderMut()
                    .SetIsBottomRelativeToSafeAreaInset(true);
            }
        })
    }
}
impl<'a, 's> StyleCascade<'a, 's> {
    fn WithResolverLock<T>(
        &mut self,
        resolver: &mut CascadeResolver,
        node: CSSPropertyName,
        f: impl FnOnce(&mut Self, &mut CascadeResolver) -> T,
    ) -> T {
        let b = self.state_;
        let lock = resolver.Lock(node);
        let result = f(self, resolver);
        resolver.Unlock(lock);
        result
    }
    // cpp: style_cascade.cc:1177-1211.
    fn ResolveValue(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        mixin: Option<Rc<MixinParameterBindings>>,
        priority: CascadePriority,
        origin: &mut CascadeOrigin,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let result = self
            .ResolveSubstitutionsValue(property, name, value, scope.clone(), mixin, resolver)
            .expect("Chromium Resolve requires non-null substitution result");
        if result.IsRevertValue() {
            return self.ResolveRevert(property, name, priority, origin, resolver);
        }
        if result.IsRevertLayerValue() || self.TreatAsRevertLayer(priority) {
            return self.ResolveRevertLayer(property, name, priority, origin, resolver);
        }
        if result.IsRevertRuleValue() {
            let p = self.map_.FindRevertRule(name, priority).copied();
            return self.ResolveRevertTo(p, property, name, priority, origin, resolver);
        }
        if result.IsFlipRevertValue() {
            let id = self.state_.FlipRevertPropertyID(&result);
            let to = self.ResolveSurrogate(*CSSProperty::Get(id));
            let to_name = to.GetCSSPropertyName();
            let unflipped = self.ResolveRevertLayer(&to, &to_name, priority, origin, resolver);
            let flipped =
                self.state_
                    .FlipRevertedValue(to.PropertyID(), unflipped, &result, self.state_);
            return self.ResolveValue(
                property, name, flipped, scope, None, priority, origin, resolver,
            );
        }
        resolver.CollectFlags(property, *origin);
        if result.IsMathFunctionValue() {
            return self.ResolveMathFunction(property, result, scope);
        }
        result
    }
    // cpp: style_cascade.cc:179-193,1513-1599.
    fn ResolveRevert(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        priority: CascadePriority,
        origin: &mut CascadeOrigin,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let target = match *origin {
            CascadeOrigin::kUserAgent => CascadeOrigin::kNone,
            CascadeOrigin::kUser => CascadeOrigin::kUserAgent,
            CascadeOrigin::kAuthorPresentationalHint
            | CascadeOrigin::kAuthor
            | CascadeOrigin::kAnimation => CascadeOrigin::kUser,
            CascadeOrigin::kNone | CascadeOrigin::kTransition => {
                unreachable!("source NOTREACHED: revert origin")
            }
        };
        if target == CascadeOrigin::kNone {
            return self.state_.NewUnsetValue();
        }
        let p = self.map_.FindForOrigin(name, target).copied();
        self.ResolveRevertTo(p, property, name, priority, origin, resolver)
    }
    fn ResolveRevertLayer(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        priority: CascadePriority,
        origin: &mut CascadeOrigin,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let p = self
            .map_
            .FindRevertLayer(name, priority.ForLayerComparison())
            .copied();
        self.ResolveRevertTo(p, property, name, priority, origin, resolver)
    }
    fn ResolveRevertTo(
        &mut self,
        p: Option<CascadePriority>,
        property: &CSSProperty,
        name: &CSSPropertyName,
        priority: CascadePriority,
        origin: &mut CascadeOrigin,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let Some(p) = p.filter(|p| p.HasOrigin() && *p < priority) else {
            *origin = CascadeOrigin::kNone;
            return self.state_.NewUnsetValue();
        };
        *origin = p.GetOrigin();
        let value = self.ValueAt(p);
        self.ResolveValue(
            property,
            name,
            value,
            self.GetTreeScope(p),
            self.GetMixinParameterBindings(p),
            p,
            origin,
            resolver,
        )
    }
    // cpp: style_cascade.cc:1625-1650.
    fn ResolveMathFunction(
        &self,
        property: &CSSProperty,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
    ) -> ValueRef {
        let b = self.state_;
        if !b.MathValueHasAnchorFunctions(&value) {
            return value;
        }
        let anchor_scope = b.EnterAnchorScope(property.PropertyID(), self.state_);
        let scoped = b.EnsureScopedValue(
            property.PropertyID(), value, scope.and_then(|tree| tree.RootNode()),
        );
        let invalid = b.MathHasInvalidAnchorFunctions(&scoped, self.state_);
        b.LeaveAnchorScope(anchor_scope);
        if invalid {
            b.NewUnsetValue()
        } else {
            scoped
        }
    }
    // cpp: style_cascade.cc:1322-1359.
    fn ResolveSubstitutionsValue(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        mut mixin: Option<Rc<MixinParameterBindings>>,
        resolver: &mut CascadeResolver,
    ) -> Option<ValueRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Mixins) || mixin.is_none() {
            return self.ResolveSubstitutionsInScope(property, name, value, scope, None, resolver);
        }
        if value.IsUnparsedDeclaration() {
            if !self.state_.VariableNeedsResolution(&self.state_.UnparsedData(&value)) {
                return self.ResolveSubstitutionsInScope(property, name, value, scope, None, resolver);
            }
        } else if !value.IsPendingSubstitutionValue() {
            return Some(value);
        }
        let mut chain = Vec::new();
        while let Some(binding) = mixin {
            mixin = self.state_.MixinParent(binding.as_ref());
            chain.push(binding);
        }
        chain.reverse();
        self.MakeFunctionContextFromMixinAndResolveSubstitutions(
            property, name, value, scope, &chain, 0, None, resolver,
        )
    }
    // The terminal substitution step is shared with declarations that have
    // no mixin bindings (style_cascade.cc:1213-1320).
    fn ResolveSubstitutionsInScope(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        frame: Option<Frame>,
        resolver: &mut CascadeResolver,
    ) -> Option<ValueRef> {
        if value.IsUnparsedDeclaration() {
            return if name.IsCustomProperty() {
                Some(self.ResolveCustomProperty(property, name, value, scope, frame, resolver))
            } else {
                Some(self.ResolveVariableReference(property, name, value, scope, frame, resolver))
            };
        }
        if value.IsPendingSubstitutionValue() {
            return Some(self.ResolvePendingSubstitution(property, name, value, scope, frame, resolver));
        }
        Some(value)
    }

    // cpp: style_cascade.cc:1213-1320.
    fn MakeFunctionContextFromMixinAndResolveSubstitutions(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        chain: &[Rc<MixinParameterBindings>],
        index: usize,
        frame: Option<Frame>,
        resolver: &mut CascadeResolver,
    ) -> Option<ValueRef> {
        if index == chain.len() {
            return self.ResolveSubstitutionsInScope(property, name, value, scope, frame, resolver);
        }
        let unparsed = if value.IsUnparsedDeclaration() {
            value.clone()
        } else {
            self.state_.PendingShorthand(&value).1
        };
        let context = self.GetParserContext(&unparsed);
        let b = self.state_;
        let bindings = &chain[index];
        let mut arguments = HashMap::new();
        let mut defaults = HashMap::new();
        let mut types = HashMap::new();
        for (name, argument, default, syntax) in b.MixinParameters(bindings.as_ref()) {
            types.insert(name.clone(), syntax.clone());
            self.ResolveFunctionParameter(
                &name,
                argument,
                default,
                &syntax,
                scope.clone(),
                resolver,
                &context,
                frame.clone(),
                &mut arguments,
                &mut defaults,
            );
        }
        if !self.ResolveUnresolvedFunctionDefaults(
            &defaults,
            &types,
            None,
            None,
            frame.clone(),
            resolver,
            &context,
            &mut arguments,
        ) {
            return None;
        }
        let mut locals = b.MixinBaseLocals(bindings.as_ref());
        if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            for (name, candidates) in b.MixinConditionalLocals(bindings.as_ref()) {
                self.state_.StyleBuilderMut().SetHasContainerRelativeValue();
                for (queries, data) in candidates.into_iter().rev() {
                    if self.EvaluateContainerQueries(&queries, scope.as_deref()) {
                        locals.insert(name.clone(), Some(data));
                        break;
                    }
                }
            }
        }
        let ctx = Rc::new(RefCell::new(FunctionContext {
            function: None,
            tree_scope: None,
            arguments,
            locals: HashMap::new(),
            unresolved_locals: locals,
            local_types: types,
            parent: frame,
            invocation_count: 0,
        }));
        self.ApplyLocalVariables(resolver, &context, ctx.clone());
        self.MakeFunctionContextFromMixinAndResolveSubstitutions(
            property,
            name,
            value,
            scope,
            chain,
            index + 1,
            Some(ctx),
            resolver,
        )
    }
    // cpp: style_cascade.cc:1361-1416.
    fn ResolveCustomProperty(
        &mut self,
        _property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        frame: Option<Frame>,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let node = self.state_.PropertyCycleNode(name);
        self.WithResolverLock(resolver, node, |this, resolver| {
            let b = this.state_;
            let original = b.UnparsedData(&value);
            let mut data = Some(original.clone());
            if b.VariableNeedsResolution(&original) {
                data = this.ResolveVariableData(
                    original.clone(),
                    scope,
                    &this.GetParserContext(&value),
                    frame,
                    resolver,
                );
            }
            let registered =
                b.PropertyRegistrationSyntax(&name.RegisteredName());
            if let (Some(syntax), Some(data)) = (&registered, &data) {
                let features = b.VariableFeatures(data);
                if !b.SyntaxIsUniversal(syntax)
                    && ((features & ((1 << 0) | (1 << 2)) != 0)
                        || (features & (1 << 1) != 0 && this.IsRootElement()))
                {
                    resolver.DetectCycle(&b.PropertyCycleNode(&CSSPropertyName::new(CSSPropertyID::kFontSize)),
                    );
                }
                if features & (1 << 2) != 0 {
                    resolver.DetectCycle(&b.PropertyCycleNode(&CSSPropertyName::new(CSSPropertyID::kLineHeight)),
                    );
                }
            }
            if resolver.InCycle() {
                return b.NewCyclicVariableValue();
            }
            let Some(data) = data else {
                return b.NewInvalidVariableValue();
            };
            if Rc::ptr_eq(&data, &original) {
                return value;
            }
            if let Some(keyword) = this.ParseAsCSSWideKeyword(&data, &this.GetParserContext(&value))
            {
                return keyword;
            }
            b.NewUnparsedValue(data, b.UnparsedParserContext(&value))
        })
    }
    // cpp: style_cascade.cc:1418-1456.
    fn ResolveVariableReference(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        frame: Option<Frame>,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let node = self.state_.PropertyCycleNode(name);
        self.WithResolverLock(resolver, node, |this, resolver| {
            let b = this.state_;
            let data = b.UnparsedData(&value);
            let context = this.GetParserContext(&value);
            this.state_.StyleBuilderMut().SetHasVariableReference();
            let mut sequence = TokenSequence::new();
            let text = b.VariableText(&data);
            let mut stream = TokenStream::new(StringView::from(&text), 0);
            if this.ResolveTokensInto(
                &mut stream,
                scope,
                resolver,
                &context,
                frame,
                kEOFToken,
                &mut sequence,
            ) {
                let text = sequence.OriginalText();
                let mut stream = TokenStream::WithAttrTaintRanges(
                    StringView::from(&text),
                    Some(sequence.GetAttrTaintedRanges()),
                );
                if let Some(parsed) =
                    b.ParseSingleValue(property.PropertyID(), &mut stream, &context)
                {
                    return parsed;
                }
            }
            b.NewUnsetValue()
        })
    }
    // cpp: style_cascade.cc:1458-1510.
    fn ResolvePendingSubstitution(
        &mut self,
        property: &CSSProperty,
        name: &CSSPropertyName,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        frame: Option<Frame>,
        resolver: &mut CascadeResolver,
    ) -> ValueRef {
        let node = self.state_.PropertyCycleNode(name);
        self.WithResolverLock(resolver, node, |this, resolver| {
            let b = this.state_;
            this.state_.StyleBuilderMut().SetHasVariableReference();
            let cached = resolver.ShorthandCacheValue()
                .is_some_and(|cached| Rc::ptr_eq(&cached, &value));
            if !cached {
                let (id, shorthand) = b.PendingShorthand(&value);
                let data = b.UnparsedData(&shorthand);
                let mut sequence = TokenSequence::new();
                let text = b.VariableText(&data);
                let mut stream = TokenStream::new(StringView::from(&text), 0);
                let parser_context = {
                    let _phase =
                        browser_tracing::span("style_resolve", "StyleCascade.PendingParserContext");
                    this.GetParserContext(&shorthand)
                };
                let resolved = {
                    let _phase =
                        browser_tracing::span("style_resolve", "StyleCascade.PendingResolveTokens");
                    this.ResolveTokensInto(
                        &mut stream,
                        scope,
                        resolver,
                        &parser_context,
                        frame,
                        kEOFToken,
                        &mut sequence,
                    )
                };
                if !resolved {
                    return b.NewUnsetValue();
                }
                let text = sequence.OriginalText();
                let mut stream = TokenStream::WithAttrTaintRanges(
                    StringView::from(&text),
                    Some(sequence.GetAttrTaintedRanges()),
                );
                let parsed = {
                    let _phase =
                        browser_tracing::span("style_resolve", "StyleCascade.PendingParseShorthand");
                    let context = b.UnparsedParserContext(&shorthand);
                    b.ParseShorthand(id, &mut stream, context.as_deref())
                };
                let Some(properties) = parsed else {
                    return b.NewUnsetValue();
                };
                resolver.SetShorthandCache(value, properties);
            }
            let unvisited = if property.IsVisited() {
                property.GetUnvisitedProperty().expect("visited property")
            } else {
                property
            };
            for (id, value) in resolver.ShorthandCacheProperties() {
                let longhand = this.ResolveSurrogate(*CSSProperty::Get(id));
                if unvisited.HasEqualCSSPropertyName(&longhand) {
                    return value;
                }
            }
            b.NewUnsetValue()
        })
    }
    // cpp: style_cascade.cc:1652-1670.
    fn ResolveVariableData(
        &mut self,
        data: Variable,
        scope: Option<Rc<dyn TreeScope>>,
        context: &ParserContext,
        frame: Option<Frame>,
        resolver: &mut CascadeResolver,
    ) -> Option<Variable> {
        let mut sequence = TokenSequence::FromData(self.state_, &data);
        let text = self.state_.VariableText(&data);
        let mut stream = TokenStream::new(StringView::from(&text), 0);
        if !self.ResolveTokensInto(
            &mut stream,
            scope,
            resolver,
            context,
            frame,
            kEOFToken,
            &mut sequence,
        ) {
            return None;
        }
        Some(sequence.BuildVariableData(self.state_))
    }
    // cpp: style_cascade.cc:1672-1742. Complete token dispatch and nesting.
    fn ResolveTokensInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        stop: CSSParserTokenType,
        out: &mut TokenSequence,
    ) -> bool {
        let mut success = true;
        let mut nesting = 0;
        loop {
            let token = stream.Peek().clone();
            if token.IsEOF() || (token.GetType() == stop && nesting == 0) {
                break;
            }
            match token.FunctionId() {
                Some(CSSValueID::kVar) => {
                    let mut guard = BlockGuard::new(stream);
                    success &= self.ResolveVarInto(
                        &mut guard,
                        scope.clone(),
                        resolver,
                        context,
                        frame.clone(),
                        out,
                    );
                }
                Some(CSSValueID::kInherit) => {
                    let mut guard = BlockGuard::new(stream);
                    success &= self.ResolveInheritInto(
                        &mut guard,
                        scope.clone(),
                        resolver,
                        context,
                        frame.clone(),
                        out,
                    );
                }
                Some(CSSValueID::kEnv) => {
                    let mut guard = BlockGuard::new(stream);
                    success &=
                        self.ResolveEnvInto(&mut guard, scope.clone(), resolver, context, out);
                }
                Some(CSSValueID::kAttr) => {
                    let mut guard = BlockGuard::new(stream);
                    self.state_.StyleBuilderMut().SetHasAttrFunction();
                    success &= self.ResolveAttrInto(
                        &mut guard,
                        scope.clone(),
                        resolver,
                        context,
                        frame.clone(),
                        out,
                    );
                }
                Some(CSSValueID::kInternalAutoBase) => {
                    let mut guard = BlockGuard::new(stream);
                    success &=
                        self.ResolveAutoBaseInto(&mut guard, scope.clone(), resolver, context, out);
                }
                Some(CSSValueID::kIf) => {
                    let mut guard = BlockGuard::new(stream);
                    success &= self.ResolveIfInto(
                        &mut guard,
                        scope.clone(),
                        resolver,
                        context,
                        frame.clone(),
                        out,
                    );
                }
                _ if CSS_REGISTRY.Contains(CSSModule::Functions)
                    && token.GetType() == kFunctionToken
                    && self.state_.IsValidVariableName(token.Value())
                    && self.state_.CSSFunctionsEnabled() =>
                {
                    let mut guard = BlockGuard::new(stream);
                    success &= self.ResolveFunctionInto(
                        token.Value(),
                        scope.clone(),
                        &mut guard,
                        resolver,
                        context,
                        frame.clone(),
                        out,
                    );
                }
                _ => {
                    if token.GetBlockType() == BlockType::kBlockStart {
                        nesting += 1;
                    } else if token.GetBlockType() == BlockType::kBlockEnd {
                        if nesting == 0 {
                            break;
                        }
                        nesting -= 1;
                    }
                    let start = stream.Offset();
                    stream.ConsumeRaw();
                    let end = stream.Offset();
                    out.AppendToken(
                        self.state_,
                        &token,
                        stream.IsAttrTainted(start, end),
                        stream.StringRangeAt(start, end - start),
                    );
                }
            }
        }
        success
    }
    // cpp: style_cascade.cc:1732-1826.
    fn ResolveVarInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        out: &mut TokenSequence,
    ) -> bool {
        let name = self.ConsumeAndComputeVariableName(stream, context);
        let mut current = if HAS_LOCAL_SCOPES { frame.clone() } else { None };
        while let Some(local) = current {
            self.LookupAndApplyLocalVariable(&name, resolver, context, local.clone());
            let data = local.borrow().locals.get(&name).cloned();
            if let Some(data) = data {
                return self
                    .AppendDataWithFallback(&name, VariableSource::Local, data, stream, scope, resolver, context, frame, out);
            }
            let argument = local.borrow().arguments.get(&name).cloned();
            if let Some(data) = argument {
                return self
                    .AppendDataWithFallback(&name, VariableSource::Argument, data, stream, scope, resolver, context, frame, out);
            }
            current = local.borrow().parent.clone();
        }
        let b = self.state_;
        b.MarkVariableReferenced(&name);
        let property = b.CustomPropertyMetadata(&name);
        if b.PropertyRegistrationSyntax(&name)
            .is_some()
        {
            b.MarkPropertyRegistryReferenced(&name);
        }
        let property_name = CSSPropertyName::custom(name.clone());
        if !resolver.DetectCycle(&b.PropertyCycleNode(&property_name)) {
            self.LookupAndApply(&property_name, resolver);
        }
        let data = b.BuilderVariableData(self.state_, &name, property.IsInherited());
        self.AppendDataWithFallback(&name, VariableSource::CustomProperty, data, stream, scope, resolver, context, frame, out)
    }
    // cpp: style_cascade.cc:1828-1868.
    fn ResolveInheritInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        out: &mut TokenSequence,
    ) -> bool {
        if let Some(frame) = frame.filter(|_| HAS_LOCAL_SCOPES) {
            let parent = frame.borrow().parent.clone();
            return self.ResolveVarInto(stream, scope, resolver, context, parent, out);
        }
        let name = self.ConsumeAndComputeVariableName(stream, context);
        let property = self
            .state_
            .CustomPropertyMetadata(&name);
        if !property.IsInherited() {
            self.state_.StyleBuilderMut().SetHasExplicitInheritance();
            self.state_
                .ParentSetChildHasExplicitInheritance(self.state_);
        }
        let data = self.GetInheritedVariableData(&name);
        self.AppendDataWithFallback(&name, VariableSource::Inherited, data, stream, scope, resolver, context, None, out)
    }
    // cpp: style_cascade.cc:1870-2014.
    fn ResolveFunctionInto(
        &mut self,
        name: StringView,
        scope: Option<Rc<dyn TreeScope>>,
        stream: &mut TokenStream<'_>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        parent: Option<Frame>,
        out: &mut TokenSequence,
    ) -> bool {
        self.state_.StyleBuilderMut().SetAffectedByCSSFunction();
        self.state_.SetHasTreeScopedReference();
        let b = self.state_;
        let Some((function, function_scope)) = b.FindFunctionAcrossScopes(
            &AtomicString::from_utf16(name.Span16()),
            scope.as_deref(),
        ) else {
            return false;
        };
        let node = b.FunctionCycleNode(&function);
        if resolver.DetectCycle(&node) {
            return false;
        }
        self.WithResolverLock(resolver, node, |this, resolver| {
            let parameters = b.FunctionParameters(&function);
            let supplied = b.ConsumeFunctionArguments(stream, parameters.len());
            if !stream.AtEnd() {
                return false;
            }
            let mut arguments = HashMap::new();
            let mut defaults = HashMap::new();
            let mut types = HashMap::new();
            for (index, (name, syntax, default)) in parameters.into_iter().enumerate() {
                types.insert(name.clone(), syntax.clone());
                if let Some(text) = supplied.get(index) {
                    let data = b.NewVariableData(text.clone(), false, false, 1 << 4);
                    this.ResolveFunctionParameter(
                        &name,
                        Some(data),
                        default,
                        &syntax,
                        scope.clone(),
                        resolver,
                        context,
                        parent.clone(),
                        &mut arguments,
                        &mut defaults,
                    );
                } else if let Some(default) = default {
                    defaults.insert(name, Some(default));
                } else {
                    return false;
                }
            }
            let invocation = resolver.NextFunctionInvocationCount();
            if !this.ResolveUnresolvedFunctionDefaults(
                &defaults,
                &types,
                Some(function.clone()),
                Some(function_scope.clone()),
                parent.clone(),
                resolver,
                context,
                &mut arguments,
            ) {
                return false;
            }
            let mut result = None;
            let mut locals = HashMap::new();
            this.FlattenFunctionBody(
                &b.FunctionAsGroup(&function),
                &function_scope,
                &mut result,
                &mut locals,
            );
            let Some(result) = result else {
                return false;
            };
            let frame = Rc::new(RefCell::new(FunctionContext {
                function: Some(function.clone()),
                tree_scope: Some(function_scope.clone()),
                arguments,
                locals: HashMap::new(),
                unresolved_locals: locals,
                local_types: types,
                parent,
                invocation_count: invocation,
            }));
            this.ApplyLocalVariables(resolver, context, frame.clone());
            if resolver.InCycle() {
                return false;
            }
            let mut local = this.GetCSSParserLocalContext(
                Some(&frame),
                Some(&CSSPropertyName::new(CSSPropertyID::kResult)),
            );
            let data = this.ResolveTypedExpression(
                result,
                Some(function_scope),
                Some(b.FunctionReturnType(&function)),
                resolver,
                context,
                Some(frame),
                &mut local,
            );
            let Some(data) = data else {
                return false;
            };
            out.AppendData(b, &data, b.VariableAttrTainted(&data), 2097152)
        })
    }
    // cpp: style_cascade.cc:2026-2047.
    fn ResolveFunctionParameter(
        &mut self,
        name: &AtomicString,
        mut argument: Option<Variable>,
        default: Option<Variable>,
        syntax: &Rc<CSSSyntaxDefinition>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        arguments: &mut VariableMap,
        defaults: &mut VariableMap,
    ) {
        if let Some(data) = argument {
            let mut local = self.GetCSSParserLocalContext(
                frame.as_ref(),
                Some(&CSSPropertyName::custom(name.clone())),
            );
            argument = self.ResolveTypedExpression(
                data,
                scope,
                Some(syntax.clone()),
                resolver,
                context,
                frame,
                &mut local,
            );
        }
        if let Some(data) = argument {
            arguments.insert(name.clone(), Some(data));
        } else if let Some(default) = default {
            defaults.insert(name.clone(), Some(default));
        } else {
            arguments.insert(name.clone(), None);
        }
    }
    // cpp: style_cascade.cc:2058-2095.
    fn ResolveUnresolvedFunctionDefaults(
        &mut self,
        defaults: &VariableMap,
        types: &HashMap<AtomicString, Rc<CSSSyntaxDefinition>>,
        function: Option<Rc<StyleRuleFunctionRef>>,
        scope: Option<Rc<dyn TreeScope>>,
        parent: Option<Frame>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        arguments: &mut VariableMap,
    ) -> bool {
        if !defaults.is_empty() {
            let frame = Rc::new(RefCell::new(FunctionContext {
                function,
                tree_scope: scope,
                arguments: arguments.clone(),
                locals: HashMap::new(),
                unresolved_locals: defaults.clone(),
                local_types: types.clone(),
                parent,
                invocation_count: resolver.FunctionInvocationCount(),
            }));
            self.ApplyLocalVariables(resolver, context, frame.clone());
            if resolver.InCycle() {
                return false;
            }
            for (name, data) in &frame.borrow().locals {
                arguments
                    .entry(name.clone())
                    .or_insert_with(|| data.clone());
            }
        }
        true
    }
    // cpp: style_cascade.cc:2097-2123.
    fn AppendDataWithFallback(
        &mut self,
        name: &AtomicString,
        source: VariableSource,
        data: Option<Variable>,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        out: &mut TokenSequence,
    ) -> bool {
        let request = VariableSubstitutionContext {
            name,
            source,
            data,
            current_property: resolver.CurrentProperty(),
            in_cycle: source == VariableSource::CustomProperty && resolver.InCycle(),
        };
        match self.engines.substitution.Substitute(request) {
            VariableSubstitution::Value(data) => {
                return out.AppendData(self.state_, &data, self.state_.VariableAttrTainted(&data), 2097152);
            }
            VariableSubstitution::Invalid => return false,
            VariableSubstitution::Fallback => {}
        }
        // Keep recursion on the original stream, frame, scope and resolver lock.
        if stream.Peek().GetType() == kCommaToken {
            stream.ConsumeRaw();
            stream.ConsumeWhitespace();
            let mut fallback = TokenSequence::new();
            if self.ResolveTokensInto(
                stream,
                scope,
                resolver,
                context,
                frame,
                kEOFToken,
                &mut fallback,
            ) {
                return out.AppendFallback(
                    self.state_,
                    &fallback,
                    !fallback.attr_taint_ranges.is_empty(),
                    2097152,
                );
            }
        }
        false
    }
    // cpp: style_cascade.cc:2125-2144.
    fn GetCSSParserLocalContext(
        &self,
        frame: Option<&Frame>,
        name: Option<&CSSPropertyName>,
    ) -> CSSParserLocalContext {
        let Some(name) = name else {
            return CSSParserLocalContext::CreateWithoutPropertyForAtRules();
        };
        if let Some(frame) = frame.filter(|_| CSS_REGISTRY.Contains(CSSModule::Functions)) {
            let frame = frame.borrow();
            if let Some(function) = &frame.function {
                return CSSParserLocalContext::WithCustomFunction(
                    name.clone(),
                    CSSPropertyID::kInvalid,
                    self.state_.FunctionName(function),
                    frame.invocation_count,
                );
            }
        }
        CSSParserLocalContext::new(name.clone(), CSSPropertyID::kInvalid)
    }
    // cpp: style_cascade.cc:2154-2190.
    fn ResolveTypedExpression(
        &mut self,
        mut data: Variable,
        scope: Option<Rc<dyn TreeScope>>,
        syntax: Option<Rc<CSSSyntaxDefinition>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        local: &mut CSSParserLocalContext,
    ) -> Option<Variable> {
        let b = self.state_;
        if b.VariableNeedsResolution(&data) {
            let Some(resolved) = self.ResolveVariableData(data, scope, context, frame, resolver)
            else {
                return None;
            };
            data = resolved;
        }
        let Some(syntax) = syntax.filter(|syntax| !b.SyntaxIsUniversal(syntax)) else {
            return Some(data);
        };
        local.SetRandomValueCount(resolver.RandomValueCount());
        let Some(value) = b.SyntaxParse(&syntax, b.VariableText(&data), context, local, false)
        else {
            return None;
        };
        resolver.SetRandomValueCount(local.RandomValueCount());
        let value = b.ConvertRegisteredPropertyValue(self.state_, value, context);
        Some(b.ConvertRegisteredPropertyVariableData(
            &value,
            b.VariableAnimationTainted(&data),
            b.VariableAttrTainted(&data),
        ))
    }
    // cpp: style_cascade.cc:2192-2207.
    fn FindVariableType(
        &self,
        name: &AtomicString,
        mut frame: Option<Frame>,
    ) -> Option<Rc<CSSSyntaxDefinition>> {
        while let Some(current) = frame.filter(|_| HAS_LOCAL_SCOPES) {
            if let Some(syntax) = current.borrow().local_types.get(name) {
                return Some(syntax.clone());
            }
            frame = current.borrow().parent.clone();
        }
        self.state_
            .PropertyRegistrationSyntax(name)
    }
    // Direct function resolution dependencies: cc:2209-2349.
    fn ApplyLocalVariables(
        &mut self,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Frame,
    ) {
        let names: Vec<_> = frame.borrow().unresolved_locals.keys().cloned().collect();
        for name in names {
            self.LookupAndApplyLocalVariable(&name, resolver, context, frame.clone());
        }
    }
    fn LookupAndApplyLocalVariable(
        &mut self,
        name: &AtomicString,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Frame,
    ) {
        if frame.borrow().locals.contains_key(name) {
            return;
        }
        let data = frame.borrow().unresolved_locals.get(name).cloned();
        let Some(Some(data)) = data else {
            return;
        };
        let syntax = frame.borrow().local_types.get(name).cloned();
        let function = frame.borrow().function.clone();
        let scope = frame.borrow().tree_scope.clone();
        let b = self.state_;
        let node = b.LocalCycleNode(name, function.as_deref());
        let resolved = if resolver.DetectCycle(&node) {
            None
        } else {
            self.WithResolverLock(resolver, node, |this, resolver| {
                let mut local = this.GetCSSParserLocalContext(
                    Some(&frame),
                    Some(&CSSPropertyName::custom(name.clone())),
                );
                let resolved = this.ResolveTypedExpression(
                    data,
                    scope,
                    syntax,
                    resolver,
                    context,
                    Some(frame.clone()),
                    &mut local,
                );
                let Some(data) = resolved else {
                    return None;
                };
                if let Some(keyword) = this.ParseAsCSSWideKeyword(&data, context) {
                    return this.GetKeywordVariableData(
                        name,
                        &keyword,
                        resolver,
                        context,
                        Some(frame.clone()),
                    );
                }
                Some(data)
            })
        };
        frame
            .borrow_mut()
            .locals
            .entry(name.clone())
            .or_insert(resolved);
    }
    fn FlattenFunctionBody(
        &mut self,
        group: &Vec<StyleRuleBaseRef>,
        scope: &Rc<dyn TreeScope>,
        result: &mut Option<Variable>,
        locals: &mut VariableMap,
    ) {
        let b = self.state_;
        for child in b.RuleChildren(group) {
            let recurse = match b.FunctionRuleKind(&child) {
                FunctionRuleKind::Declarations => {
                    for (name, data) in b.FunctionRuleDeclarations(&child) {
                        if name.IsCustomProperty() {
                            locals.insert(name.RegisteredName().clone(), Some(data));
                        } else if name.Id() == CSSPropertyID::kResult {
                            *result = Some(data);
                        }
                    }
                    false
                }
                FunctionRuleKind::Supports => b.SupportsConditionIsSupported(&child),
                FunctionRuleKind::Media => {
                    self.state_.StyleBuilderMut().SetAffectedByFunctionalMedia();
                    b.EvaluateFunctionalMediaRule(&child)
                }
                FunctionRuleKind::Container if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
                    self.state_.StyleBuilderMut().SetHasContainerRelativeValue();
                    self.EvaluateContainerQueries(
                        &b.ContainerRuleQueries(&child),
                        Some(scope.as_ref()),
                    )
                }
                FunctionRuleKind::Navigation => {
                    self.state_
                        .StyleBuilderMut()
                        .SetAffectedByFunctionalNavigation();
                    b.EvaluateNavigationRule(&child)
                }
                FunctionRuleKind::Container | FunctionRuleKind::Other => false,
            };
            if recurse {
                self.FlattenFunctionBody(&b.FunctionRuleGroup(&child), scope, result, locals);
            }
        }
    }
    // cc:100-120. Ident parsing/computation belongs to external parsing/value
    // utilities; valid-name fallback and stream control remain in this class.
    fn ConsumeAndComputeVariableName(
        &self,
        stream: &mut TokenStream<'_>,
        context: &ParserContext,
    ) -> AtomicString {
        stream.ConsumeWhitespace();
        if stream.Peek().GetType() == kIdentToken {
            return AtomicString::from_utf16(
                stream.ConsumeIncludingWhitespaceRaw().Value().Span16(),
            );
        }
        let value = self.state_.ConsumeIdentFunction(stream, context);
        let ident = self.state_.ComputeIdent(&value, self.state_);
        if self
            .state_
            .IsValidVariableName(StringView::from(&String::from_utf16(
                ident.utf16_units().expect("computed ident is text"),
            )))
        {
            ident
        } else {
            AtomicString::from_str("unknown")
        }
    }
    // cc:130-136;2998-3007.
    fn ParseAsCSSWideKeyword(
        &self,
        data: &CSSVariableData,
        context: &ParserContext,
    ) -> Option<ValueRef> {
        let text = self.state_.VariableText(data);
        let mut stream = TokenStream::new(StringView::from(&text), 0);
        stream.ConsumeWhitespace();
        let value = self.state_.ConsumeCSSWideKeyword(&mut stream, context);
        if stream.AtEnd() {
            value
        } else {
            None
        }
    }
    fn GetParserContext(&self, value: &ResolverValue) -> Rc<ParserContext> {
        self.state_
            .UnparsedParserContext(value)
            .unwrap_or_else(|| self.state_.StrictParserContext())
    }
    // cc:2564-2617;2977-2982. Variable storage/registry reads belong to the
    // actual style and registry objects; initial/inherit/unset selection is Rust.
    fn GetInheritedVariableData(&self, name: &AtomicString) -> Option<Variable> {
        if self.state_.ParentStyle().is_none() {
            self.GetInitialVariableData(name)
        } else {
            self.state_.ParentVariableData(self.state_, name)
        }
    }
    fn GetKeywordVariableData(
        &mut self,
        name: &AtomicString,
        keyword: &ResolverValue,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
    ) -> Option<Variable> {
        if let Some(frame) = frame {
            if keyword.IsInitialValue() {
                return frame.borrow().arguments.get(name).cloned().flatten();
            }
            if keyword.IsInheritedValue() {
                let parent = frame.borrow().parent.clone();
                let text = String::from_utf16(name.utf16_units().expect("variable name is text"));
                let mut stream = TokenStream::new(StringView::from(&text), 0);
                let mut out = TokenSequence::new();
                if self.ResolveVarInto(&mut stream, None, resolver, context, parent, &mut out) {
                    return Some(out.BuildVariableData(self.state_));
                }
            }
            return None;
        }
        let property = self
            .state_
            .CustomPropertyMetadata(name);
        if keyword.IsInitialValue() {
            return self.GetInitialVariableData(name);
        }
        if keyword.IsInheritedValue() {
            return self.GetInheritedVariableData(name);
        }
        if keyword.IsUnsetValue() {
            return if self.state_.IsInheritedForUnset(&property) {
                self.GetInheritedVariableData(name)
            } else {
                self.GetInitialVariableData(name)
            };
        }
        None
    }
    // cpp: style_cascade.cc:442-459. This overload performs only substitution,
    // preserving the source nullable result and static state-local resolver.
    pub(crate) fn ResolveSubstitutionsForState(
        engines: &'a StyleCascadeEngine,
        state: &'a StyleResolverState<'s>,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        _mixin: Option<Rc<MixinParameterBindings>>,
    ) -> Option<ValueRef> {
        let mut cascade = Self::new(engines, state);
        let mut resolver = CascadeResolver::new(CascadeFilter::new());
        let context = cascade.GetParserContext(&value);
        let text = state.VariableText(&state.UnparsedData(&value));
        let mut stream = TokenStream::new(StringView::from(&text), 0);
        let mut sequence = TokenSequence::new();
        if !cascade.ResolveTokensInto(
            &mut stream,
            scope,
            &mut resolver,
            &context,
            None,
            kEOFToken,
            &mut sequence,
        ) {
            return None;
        }
        Some(state.NewUnparsedValue(sequence.BuildVariableData(state), Some(context)))
    }
    // cpp: style_cascade.cc:2564-2571.
    fn GetInitialVariableData(&self, name: &AtomicString) -> Option<Variable> {
        let Some(initial) = self.state_.BuilderInitialData(self.state_) else {
            return None;
        };
        self.state_.InitialDataVariableData(&initial, name)
    }
}
// cpp: style_cascade.cc:2867-2919. The source local Handler is the
// ConditionalExpNodeVisitor that evaluates one parsed if() condition; the
// if_condition.cc (IfTest*::Evaluate, 14-16/27-29/40-42) node walk (Kleene short-circuit) runs here, on the handler.
struct IfHandler<'c, 'r, 'a, 's> {
    cascade: &'c mut StyleCascade<'a, 's>,
    resolver: &'r mut CascadeResolver,
    context: &'r ParserContext,
    frame: Option<Frame>,
    scope: Option<Rc<dyn TreeScope>>,
    attr_tainted: &'r mut bool,
}
impl IfHandler<'_, '_, '_, '_> {
    // cpp: if_condition.cc:14-16, 27-29, 40-42. Compound nodes keep Kleene short-circuit order.
    fn Evaluate(&mut self, condition: &IfCondition) -> KleeneValue {
        match condition {
            IfCondition::Supports(value) => {
                if *value {
                    KleeneValue::kTrue
                } else {
                    KleeneValue::kFalse
                }
            }
            IfCondition::Media(query) => self.EvaluateMediaQuerySet(query),
            IfCondition::Style(query) => query.Evaluate(&mut *self),
            IfCondition::Else => KleeneValue::kTrue,
            IfCondition::Unknown(_) => KleeneValue::kUnknown,
            IfCondition::Not(operand) => KleeneNot(self.Evaluate(operand)),
            IfCondition::Nested(operand) => self.Evaluate(operand),
            IfCondition::And(left, right) => {
                let result = self.Evaluate(left);
                if result == KleeneValue::kFalse {
                    result
                } else {
                    KleeneAnd(result, self.Evaluate(right))
                }
            }
            IfCondition::Or(left, right) => {
                let result = self.Evaluate(left);
                if result == KleeneValue::kTrue {
                    result
                } else {
                    KleeneOr(result, self.Evaluate(right))
                }
            }
        }
    }
    fn EvaluateMediaQuerySet(&mut self, query: &QuerySet) -> KleeneValue {
        self.cascade
            .state_
            .StyleBuilderMut()
            .SetAffectedByFunctionalMedia();
        if self.cascade.state_.EvaluateFunctionalMediaQuery(query) {
            KleeneValue::kTrue
        } else {
            KleeneValue::kFalse
        }
    }
}
// Kept: Blink ConditionalExpNodeVisitor is virtual with several visitors
// (media queries, container queries, this if() handler).
impl ConditionalExpNodeVisitor<ResolverValue, CSSUnparsedDeclarationValue>
    for IfHandler<'_, '_, '_, '_>
{
    fn EvaluateMediaQueryFeatureExpNode(&mut self, node: &MediaQueryFeatureExpNode) -> KleeneValue {
        self.cascade.EvalIfStyleFeature(
            node,
            self.scope.clone(),
            self.resolver,
            self.context,
            self.frame.clone(),
            self.attr_tainted,
        )
    }
}
impl<'a, 's> StyleCascade<'a, 's> {
    // cpp: style_cascade.cc:85-98.
    fn ConsumeVariableName(stream: &mut TokenStream<'_>) -> AtomicString {
        stream.ConsumeWhitespace();
        let token = stream.ConsumeIncludingWhitespaceRaw();
        AtomicString::from_utf16(token.Value().Span16())
    }
    fn ConsumeIfVariableName(stream: &mut TokenStream<'_>) -> AtomicString {
        stream.ConsumeWhitespace();
        if stream.Peek().GetType() != kIdentToken {
            return AtomicString::default();
        }
        AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16())
    }
    // cpp: style_cascade.cc:232-268. The selector is an external class;
    // skipping, dependency updates, container choice and change selection are Rust.
    fn EvaluateContainerQueries(
        &mut self,
        queries: &ContainerSet,
        scope: Option<&dyn TreeScope>,
    ) -> bool {
        let b = self.state_;
        let element = self.state_.GetElement();
        let nearest = self.state_.NearestSizeContainer();
        for query in b.ContainerQueries(queries) {
            let selector = b.QuerySelector(&query);
            if !b.SelectorSelectsAnyContainer(&selector) {
                continue;
            }
            b.QuerySetDependencyFlags(&query, &mut self.match_result_);
            let start = b.QueryDetermineStartingElement(
                &element,
                self.state_.GetPseudoId(),
                &selector,
                nearest.as_deref(),
            );
            let Some(container) = b.QueryFindContainer(start.as_deref(), &selector, scope) else {
                continue;
            };
            let change = if start
                .as_ref()
                .is_some_and(|start| Rc::ptr_eq(start, &container))
            {
                b.NearestContainerChange()
            } else {
                b.DescendantContainersChange()
            };
            if b.QueryEvalAndAdd(&container, &query, change, &mut self.match_result_) {
                return true;
            }
        }
        false
    }
    // cpp: style_cascade.cc:270-280.
    fn IsVariableNameOnly(&self, text: StringView) -> bool {
        if !self.state_.IsValidVariableName(text.clone()) {
            return false;
        }
        let mut stream = TokenStream::new(text, 0);
        if stream.Peek().GetType() != kIdentToken {
            return false;
        }
        stream.ConsumeIncludingWhitespace();
        stream.AtEnd()
    }
    // cpp: style_cascade.cc:2351-2390.
    fn ResolveEnvInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        out: &mut TokenSequence,
    ) -> bool {
        self.state_.StyleBuilderMut().SetHasEnv();
        let name = Self::ConsumeVariableName(stream);
        if name == AtomicString::from_str("safe-area-inset-bottom") {
            self.state_.StyleBuilderMut().SetHasEnvSafeAreaInsetBottom();
            self.state_
                .SetNeedsToUpdateComplexSafeAreaConstraints();
        }
        let mut indices = Vec::new();
        if !stream.AtEnd() && stream.Peek().GetType() != kCommaToken {
            loop {
                let token = stream.ConsumeIncludingWhitespaceRaw();
                indices.push(token.NumericValue() as u32);
                if stream.Peek().GetType() != kNumberToken {
                    break;
                }
            }
        }
        let data = self.GetEnvironmentVariable(&name, indices);
        self.AppendDataWithFallback(&name, VariableSource::Environment, data, stream, scope, resolver, context, None, out)
    }
    // cpp: style_cascade.cc:2392-2521.
    fn ResolveAttrInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        out: &mut TokenSequence,
    ) -> bool {
        let b = self.state_;
        let mut missing_type = false;
        let (name, attr_type) = if b.CSSArgumentGrammarEnabled() {
            let mut first = TokenSequence::new();
            if !self.ResolveTokensInto(
                stream,
                scope.clone(),
                resolver,
                context,
                frame.clone(),
                kCommaToken,
                &mut first,
            ) {
                return false;
            }
            let text = first.OriginalText();
            let mut first_stream = TokenStream::new(StringView::from(&text), 0);
            let name = Self::ConsumeIfVariableName(&mut first_stream);
            let attr_type = b.ConsumeAttrType(&mut first_stream).unwrap_or_else(|| {
                missing_type = true;
                b.DefaultAttrType()
            });
            if name.IsNull() || !first_stream.AtEnd() {
                return false;
            }
            (name, attr_type)
        } else {
            let name = Self::ConsumeVariableName(stream);
            let attr_type = b.ConsumeAttrType(stream).unwrap_or_else(|| {
                missing_type = true;
                b.DefaultAttrType()
            });
            (name, attr_type)
        };
        let node = b.AttributeCycleNode(&name);
        if resolver.DetectCycle(&node) {
            return false;
        }
        self.WithResolverLock(resolver, node, |this, resolver| {
            let element = this.state_.GetUltimateOriginatingElementOrSelf();
            let name = b.ElementLowercaseIfNecessary(&element, name);
            let attribute = b.ElementGetAttributeNS(&element, &AtomicString::default(), &name);
            let mut substituted = attribute.clone();
            if !attribute.IsNull() && b.AttrTypeIsSyntax(&attr_type) {
                let mut sequence = TokenSequence::new();
                let mut attribute_stream = TokenStream::new(StringView::from(&attribute), 0);
                if b.ParseVariableDeclarationValue(attribute.clone(), false, context)
                    .is_none()
                {
                    substituted = String::new();
                } else if !this.ResolveTokensInto(
                    &mut attribute_stream,
                    scope.clone(),
                    resolver,
                    context,
                    frame.clone(),
                    kEOFToken,
                    &mut sequence,
                ) {
                    substituted = String::new();
                } else {
                    substituted = sequence.OriginalText();
                }
            }
            if resolver.InCycle() {
                substituted = String::new();
            }
            let mut local = CSSParserLocalContext::CreateWithoutPropertyForSyntaxParsing();
            let mut function = local.EnterFunction(CSSValueID::kAttr);
            let substitution = if substituted.IsNull() {
                None
            } else {
                b.ParseAttrType(&attr_type, substituted, context, function.Context())
            };
            if let Some(value) = substitution {
                return out.AppendValue(b, &value, true, 2097152);
            }
            let mut fallback = TokenSequence::new();
            if stream.Peek().GetType() == kCommaToken {
                stream.ConsumeRaw();
                stream.ConsumeWhitespace();
                if !this.ResolveTokensInto(
                    stream,
                    scope,
                    resolver,
                    context,
                    frame,
                    kEOFToken,
                    &mut fallback,
                ) {
                    return false;
                }
            } else if missing_type {
                if !fallback.AppendText(b, StringView::from("''"), true, 2097152) {
                    return false;
                }
            } else {
                return false;
            }
            out.AppendFallback(b, &fallback, true, 2097152)
        })
    }
    // cpp: style_cascade.cc:2523-2562.
    fn ResolveAutoBaseInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        out: &mut TokenSequence,
    ) -> bool {
        let name = CSSPropertyName::new(CSSPropertyID::kAppearance);
        let b = self.state_;
        if resolver.DetectCycle(&b.PropertyCycleNode(&name)) {
            return false;
        }
        self.LookupAndApply(&name, resolver);
        let element = self.state_.GetElement();
        let builder = self.state_.StyleBuilder();
        let mut base = false;
        if b.ElementSupportsBaseAppearance(&element, builder.Appearance()) {
            base = true;
        } else if builder.InBaseAppearance() {
            base = !(b.ElementSupportsBaseAppearance(&element, AppearanceValue::kBase)
                || b.ElementSupportsBaseAppearance(&element, AppearanceValue::kBaseSelect));
        }
        drop(builder);
        if base {
            stream.SkipUntilPeekedTypeIs(&[kCommaToken]);
            stream.ConsumeIncludingWhitespace();
        }
        self.ResolveTokensInto(stream, scope, resolver, context, None, kCommaToken, out)
    }
    // cpp: style_cascade.cc:2984-2996.
    fn GetEnvironmentVariable(
        &self,
        name: &AtomicString,
        indices: Vec<u32>,
    ) -> Option<Variable> {
        let b = self.state_;
        let root = b.ElementTreeScopeRootShadowRoot(&self.state_.GetElement());
        let ua = root
            .as_ref()
            .is_some_and(|root| b.ShadowRootIsUserAgent(root));
        b.ResolveEnvironmentVariable(name, indices, !ua)
    }
    // cpp: style_cascade.cc:2955-2975. Shared by keyword and conditional paths.
    fn ResolveLikeVar(
        &mut self,
        name: &AtomicString,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
    ) -> Option<Variable> {
        let text = String::from_utf16(name.utf16_units().expect("variable name text"));
        let mut stream = TokenStream::new(StringView::from(&text), 0);
        let mut sequence = TokenSequence::new();
        if self.ResolveVarInto(&mut stream, None, resolver, context, frame, &mut sequence) {
            Some(sequence.BuildVariableData(self.state_))
        } else {
            None
        }
    }
    // cpp: style_cascade.cc:2619-2731.
    pub fn CoerceIntoNumericValueForState(
        engines: &'a StyleCascadeEngine,
        state: &'a StyleResolverState<'s>,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        context: &ParserContext,
    ) -> Option<ValueRef> {
        let mut cascade = Self::new(engines, state);
        let mut resolver = CascadeResolver::new(CascadeFilter::new());
        let mut tainted = false;
        let mut local = CSSParserLocalContext::CreateWithoutPropertyForAtRules();
        cascade.CoerceIntoNumericValueInternal(
            value,
            scope,
            &mut resolver,
            context,
            None,
            &mut local,
            &mut tainted,
        )
    }
    fn CoerceIntoNumericValueInternal(
        &mut self,
        value: ValueRef,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        local: &mut CSSParserLocalContext,
        tainted: &mut bool,
    ) -> Option<ValueRef> {
        let b = self.state_;
        let text = b.VariableText(&b.UnparsedData(&value));
        let text = StringView::from(&text);
        let data = if self.IsVariableNameOnly(text.clone()) {
            self.ResolveLikeVar(
                &AtomicString::from_utf16(text.Span16()),
                resolver,
                context,
                frame,
            )
        } else {
            let mut stream = TokenStream::new(text, 0);
            let mut sequence = TokenSequence::new();
            if self.ResolveTokensInto(
                &mut stream,
                scope,
                resolver,
                context,
                frame,
                kEOFToken,
                &mut sequence,
            ) {
                Some(sequence.BuildVariableData(b))
            } else {
                None
            }
        };
        let Some(data) = data else {
            return None;
        };
        *tainted |= b.VariableAttrTainted(&data);
        local.SetRandomValueCount(resolver.RandomValueCount());
        let Some(parsed) = b.NumericSyntaxParse(
            b.VariableText(&data),
            context,
            local,
            b.VariableAnimationTainted(&data),
            b.VariableAttrTainted(&data),
        ) else {
            return None;
        };
        resolver.SetRandomValueCount(local.RandomValueCount());
        if resolver.CurrentPropertyName().is_none() && parsed.HasRandomFunctions() {
            return None;
        }
        if !parsed.IsPrimitiveValue() {
            return None;
        }
        if !b.PrimitiveIsCalculated(&parsed)
            && (b.PrimitiveIsPx(&parsed) || b.PrimitiveIsPercentage(&parsed))
        {
            return Some(parsed);
        }
        if b.PrimitiveIsLength(&parsed)
            || b.PrimitiveIsPercentage(&parsed)
            || !b.PrimitiveIsResolvableBeforeLayout(&parsed)
        {
            return Some(b.PrimitiveCreateFromLength(
                b.PrimitiveConvertToUnzoomedLength(&parsed, self.state_),
                1.0,
            ));
        }
        if b.PrimitiveIsNumber(&parsed) {
            return Some(b.NewNumericLiteralValue(
                b.PrimitiveComputeNumber(&parsed, self.state_),
                UnitType::kNumber,
            ));
        }
        if b.PrimitiveIsAngle(&parsed) {
            return Some(b.NewNumericLiteralValue(
                b.PrimitiveComputeDegrees(&parsed, self.state_),
                UnitType::kDegrees,
            ));
        }
        if b.PrimitiveIsTime(&parsed) {
            return Some(b.NewNumericLiteralValue(
                b.PrimitiveComputeSeconds(&parsed, self.state_),
                UnitType::kSeconds,
            ));
        }
        if b.PrimitiveIsResolution(&parsed) {
            return Some(b.NewNumericLiteralValue(
                b.PrimitiveComputeDotsPerPixel(&parsed, self.state_),
                UnitType::kDotsPerPixel,
            ));
        }
        None
    }
    // cpp: style_cascade.cc:2733-2852.
    fn EvalIfStyleFeature(
        &mut self,
        feature: &MediaQueryFeatureExpNode,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        tainted: &mut bool,
    ) -> KleeneValue {
        let b = self.state_;
        let name = resolver.CurrentPropertyName();
        let mut local = self.GetCSSParserLocalContext(frame.as_ref(), name.as_ref());
        let mut function = local.EnterFunction(CSSValueID::kIf);
        let bounds = b.FeatureBounds(feature);
        if bounds.IsRange() {
            let mut result = KleeneValue::kTrue;
            let Some(reference) = self.CoerceIntoNumericValueInternal(
                b.FeatureReferenceValue(feature),
                scope.clone(),
                resolver,
                context,
                frame.clone(),
                function.Context(),
                tainted,
            ) else {
                return KleeneValue::kFalse;
            };
            for (comparison, left) in [(&bounds.left, true), (&bounds.right, false)] {
                if !comparison.IsValid() {
                    continue;
                }
                let value = Self::QueryCSSValue(&comparison.value);
                let Some(bound) = self.CoerceIntoNumericValueInternal(
                    value,
                    scope.clone(),
                    resolver,
                    context,
                    frame.clone(),
                    function.Context(),
                    tainted,
                ) else {
                    return KleeneValue::kFalse;
                };
                result = KleeneAnd(
                    result,
                    b.EvalStyleRange(&reference, &bound, comparison.op, left),
                );
            }
            return result;
        }
        let name = b.FeatureName(feature);
        let computed = self.ResolveLikeVar(&name, resolver, context, frame.clone());
        if resolver.InCycle() {
            return KleeneValue::kFalse;
        }
        if computed
            .as_ref()
            .is_some_and(|data| b.VariableAttrTainted(data))
        {
            *tainted = true;
        }
        if !bounds.right.value.IsValid() {
            return if computed.is_some() {
                KleeneValue::kTrue
            } else {
                KleeneValue::kFalse
            };
        }
        let query = Self::QueryCSSValue(&bounds.right.value);
        let query_data = if query.IsCSSWideKeyword() {
            if query.IsRevertValue() || query.IsRevertLayerValue() {
                return KleeneValue::kFalse;
            }
            let data = self.GetKeywordVariableData(&name, &query, resolver, context, frame);
            if computed.is_none() && data.is_none() {
                return KleeneValue::kTrue;
            }
            data
        } else {
            let syntax = self.FindVariableType(&name, frame.clone());
            self.ResolveTypedExpression(
                b.UnparsedData(&query),
                scope,
                syntax,
                resolver,
                context,
                frame,
                function.Context(),
            )
        };
        let (Some(computed), Some(query_data)) = (computed, query_data) else {
            return KleeneValue::kFalse;
        };
        if b.VariableAttrTainted(&query_data) {
            *tainted = true;
        }
        if b.VariableEqualsIgnoringAttrTainting(&computed, &query_data) {
            KleeneValue::kTrue
        } else {
            KleeneValue::kFalse
        }
    }
    fn QueryCSSValue(value: &MediaQueryExpValue<ResolverValue>) -> ValueRef {
        match value {
            MediaQueryExpValue::Value(value) => value.clone(),
            _ => unreachable!("source GetCSSValue requires CSSValue"),
        }
    }
    // cpp: style_cascade.cc:2854-2919. Own Handler methods are above; the
    // external ConditionalExpNode only calls them and applies its AST operators.
    fn EvalIfCondition(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        tainted: &mut bool,
    ) -> bool {
        let b = self.state_;
        let root = b.ConsumeIfCondition(context, stream);
        stream.ConsumeWhitespace();
        stream.ConsumeIncludingWhitespace();
        let mut handler = IfHandler {
            cascade: self,
            resolver,
            context,
            frame,
            scope,
            attr_tainted: tainted,
        };
        handler.Evaluate(&root) == KleeneValue::kTrue
    }
    // cpp: style_cascade.cc:2921-2953.
    fn ResolveIfInto(
        &mut self,
        stream: &mut TokenStream<'_>,
        scope: Option<Rc<dyn TreeScope>>,
        resolver: &mut CascadeResolver,
        context: &ParserContext,
        frame: Option<Frame>,
        out: &mut TokenSequence,
    ) -> bool {
        stream.ConsumeWhitespace();
        let mut tainted = false;
        let mut eval = self.EvalIfCondition(
            stream,
            scope.clone(),
            resolver,
            context,
            frame.clone(),
            &mut tainted,
        );
        while !eval {
            stream.SkipUntilPeekedTypeIs(&[kSemicolonToken]);
            if stream.AtEnd() {
                return false;
            }
            stream.ConsumeIncludingWhitespace();
            if stream.AtEnd() {
                return false;
            }
            eval = self.EvalIfCondition(
                stream,
                scope.clone(),
                resolver,
                context,
                frame.clone(),
                &mut tainted,
            );
        }
        let mut result = TokenSequence::new();
        if !self.ResolveTokensInto(
            stream,
            scope,
            resolver,
            context,
            frame,
            kSemicolonToken,
            &mut result,
        ) {
            return false;
        }
        out.AppendSequence(self.state_, &result, tainted, usize::MAX)
    }
}

/// Per-cascade declaration timing (trace only): ResolveValue vs
/// ApplyPhysicalProperty and the slowest single declaration.
#[derive(Clone, Copy, Default)]
struct DeclarationProfile {
    resolve_ns: u64,
    apply_ns: u64,
    max_ns: u64,
    max_id: f64,
}

thread_local! {
    static DECLARATION_PROFILE: std::cell::Cell<DeclarationProfile> =
        const { std::cell::Cell::new(DeclarationProfile { resolve_ns: 0, apply_ns: 0, max_ns: 0, max_id: 0.0 }) };
}
