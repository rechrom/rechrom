// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source ledger: effective = nonblank source lines after lexical comment
// stripping, with braces counted, minus the precise exclusions below.
// css_parser_impl.h: physical 515; effective 300; mapped 300; pending 0.
// css_parser_impl.cc: physical 3651; effective 2771; mapped 2771; pending 0.
// Mapped .h:58-70,74-268,274-420,473-510.
// Mapped .cc:78-3649, excluding the debug-only lines listed below.
// Omitted .h:1-57,63-66,71-73,269-273,511-515: include/forward/class
// boilerplate, STACK_ALLOCATED, deleted copy operations, friend and wrappers.
// Omitted .cc:1-77,3650-3651: includes/using and namespace wrappers.
// Omitted .cc debug-only:102-104,116,622,787,865,1278,1352,1406,
// 1956,3008,3082,3154,3158,3189,3209,3290,3430.
// CSSParserImpl builds the real StyleRule/StyleRuleBase, StyleSheetContents,
// CSSPropertyValueSet and media/container query objects directly, as Blink's
// css_parser_impl.cc does. The external grammar calls it makes
// (CSSPropertyParser, AtRuleDescriptorParser, CSSSelectorParser,
// CSSVariableParser, CSSSupportsParser, StyleScope, rule constructors) are the
// concrete associated functions in parsed_style_sheet.rs.

#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use super::allowed_rules::{AllowedRules, QualifiedRuleType};
use super::css_at_rule_id::{AtRuleRuntimeFeatures, CSSAtRuleID, CssAtRuleID};
use super::css_nesting_type::CSSNestingType;
use super::css_parser_context::CSSParserContext;
use super::css_parser_context::{DocumentHandle, SecureContextMode};
use super::css_parser_mode::{CSSDeferPropertyParsing, CSSParserMode};
use super::css_parser_token::CSSParserTokenType::*;
use super::css_parser_token_stream::{
    BlockGuard, Boundary, CSSParserTokenStream, RestoringBlockGuard, TokenStreamTokenizer,
};
use super::css_tokenizer::CSSTokenizer;
use crate::cssom_execution_context::InlineElement;
use crate::css_property_value::CSSPropertyValue;
use crate::css_property_value_set::{
    CSSPropertyValueSetRuleHandle, ImmutableCSSPropertyValueSet, PropertySetRef,
    MutableCSSPropertyValueSet, SetResult,
};
use crate::css_selector::{CSSSelector, MatchType, PseudoType, QualifiedName};
use crate::css_selector_list::{CSSSelectorList, CSSSelectorListRef};
use crate::css_value::CSSValuePayload;
use crate::css_values::CSSVariableData;
use crate::parsed_style_sheet::{Backend, CSSLazyParsingState, QuerySet, SourceObserver};
use crate::style_rule::{RuleType, StyleRule, StyleRuleBase, StyleRuleBaseRef, StyleRuleRef};
use crate::style_rule_import::CSSUrlRequestModifiers;
use crate::style_rule_keyframe::KeyframeOffset;
use crate::style_sheet_contents::StyleSheetContents;
use foundation::{AtomicString, Member, String, StringView};
use style_values::{CSSPropertyID, CSSValueID};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

// The rule dependencies' syntax and variable-data classes.
pub type ParserSyntax = crate::css_syntax_definition::CSSSyntaxDefinition;
pub type ParserVariableData = CSSVariableData;

// cpp: css_parser_impl.cc:156-180
pub fn RuleTypeForParserMode(mode: CSSParserMode) -> crate::style_rule::RuleType {
    use crate::style_rule::RuleType;
    match mode {
        CSSParserMode::kCSSFontFaceRuleMode => RuleType::kFontFace,
        CSSParserMode::kCSSKeyframeRuleMode => RuleType::kKeyframe,
        CSSParserMode::kCSSPropertyRuleMode => RuleType::kProperty,
        CSSParserMode::kCSSFontPaletteValuesRuleMode => RuleType::kFontPaletteValues,
        CSSParserMode::kCSSPositionTryRuleMode => RuleType::kPositionTry,
        CSSParserMode::kCSSFunctionDescriptorsMode => RuleType::kFunction,
        CSSParserMode::kCSSCounterStyleRuleMode => RuleType::kCounterStyle,
        _ => RuleType::kStyle,
    }
}

// cpp: css_parser_impl.cc:182-198
pub fn ToStyleRuleFontFeatureType(
    rule_id: CSSAtRuleID,
) -> Option<crate::style_rule_font_feature_values::FontFeatureType> {
    use crate::style_rule_font_feature_values::FontFeatureType;
    match rule_id {
        CSSAtRuleID::kCSSAtRuleStylistic => Some(FontFeatureType::kStylistic),
        CSSAtRuleID::kCSSAtRuleStyleset => Some(FontFeatureType::kStyleset),
        CSSAtRuleID::kCSSAtRuleCharacterVariant => Some(FontFeatureType::kCharacterVariant),
        CSSAtRuleID::kCSSAtRuleSwash => Some(FontFeatureType::kSwash),
        CSSAtRuleID::kCSSAtRuleOrnaments => Some(FontFeatureType::kOrnaments),
        CSSAtRuleID::kCSSAtRuleAnnotation => Some(FontFeatureType::kAnnotation),
        _ => None,
    }
}

fn EqualIgnoringAsciiCase(view: &foundation::StringView, ascii: &[u8]) -> bool {
    fn lower(unit: u16) -> u16 {
        if (b'A' as u16..=b'Z' as u16).contains(&unit) {
            unit + (b'a' - b'A') as u16
        } else {
            unit
        }
    }
    view.length() as usize == ascii.len()
        && view
            .Span16()
            .iter()
            .zip(ascii)
            .all(|(left, right)| lower(*left) == lower(*right as u16))
}

// css_parsing_utils::ConsumeUrlRequestModifiers. The CSSURLRequestModifiers
// runtime feature is disabled, so the grammar consumes no modifiers.
fn CSSURLRequestModifiersEnabled() -> bool {
    false
}
fn ConsumeUrlRequestModifiers<T: TokenStreamTokenizer>(
    _: &mut CSSParserTokenStream<'_, T>,
    _: &CSSParserContext,
    _: &mut CSSUrlRequestModifiers,
) -> bool {
    false
}

// cpp: css_parser_impl.cc:78-123
// This may consume tokens when it fails, matching the source contract.
pub fn ConsumeStringOrURI<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
    context: &CSSParserContext,
    mut modifiers: Option<&mut CSSUrlRequestModifiers>,
) -> AtomicString {
    let token = stream.Peek();
    if token.GetType() == kStringToken || token.GetType() == kUrlToken {
        return AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
    }
    if token.GetType() != kFunctionToken || !EqualIgnoringAsciiCase(&token.Value(), b"url") {
        return AtomicString::default();
    }

    let mut result = AtomicString::default();
    {
        let mut guard = BlockGuard::new(stream);
        guard.ConsumeWhitespace();
        let uri = guard.ConsumeIncludingWhitespace();
        if uri.GetType() != kBadStringToken {
            let should_consume_modifiers = CSSURLRequestModifiersEnabled() && modifiers.is_some();
            let consumed_modifiers = should_consume_modifiers
                && ConsumeUrlRequestModifiers(
                    &mut guard,
                    context,
                    modifiers.as_deref_mut().unwrap(),
                );
            if (!should_consume_modifiers || consumed_modifiers) && guard.UncheckedAtEnd() {
                debug_assert_eq!(uri.GetType(), kStringToken);
                result = AtomicString::from_utf16(uri.Value().Span16());
            }
        }
    }
    stream.ConsumeWhitespace();
    result
}

// cpp: css_parser_impl.h:58-61
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseSheetResult {
    kSucceeded,
    kHasUnallowedImportRule,
}

// cpp: css_parser_impl.h:74-98
pub const kRegularRules: AllowedRules =
    AllowedRules::FromQualifiedRules(&[QualifiedRuleType::kStyle]).Union(
        AllowedRules::FromAtRules(&[
            CSSAtRuleID::kCSSAtRuleViewTransition,
            CSSAtRuleID::kCSSAtRuleFontFace,
            CSSAtRuleID::kCSSAtRuleFontPaletteValues,
            CSSAtRuleID::kCSSAtRuleKeyframes,
            CSSAtRuleID::kCSSAtRuleLayer,
            CSSAtRuleID::kCSSAtRuleMedia,
            CSSAtRuleID::kCSSAtRulePage,
            CSSAtRuleID::kCSSAtRulePositionTry,
            CSSAtRuleID::kCSSAtRuleProperty,
            CSSAtRuleID::kCSSAtRuleLocation,
            CSSAtRuleID::kCSSAtRuleNavigation,
            CSSAtRuleID::kCSSAtRuleContainer,
            CSSAtRuleID::kCSSAtRuleCounterStyle,
            CSSAtRuleID::kCSSAtRuleScope,
            CSSAtRuleID::kCSSAtRuleStartingStyle,
            CSSAtRuleID::kCSSAtRuleSupports,
            CSSAtRuleID::kCSSAtRuleWebkitKeyframes,
            CSSAtRuleID::kCSSAtRuleFontFeatureValues,
            CSSAtRuleID::kCSSAtRuleFunction,
            CSSAtRuleID::kCSSAtRuleMixin,
            CSSAtRuleID::kCSSAtRuleCustomMedia,
        ]),
    );
// cpp: css_parser_impl.h:102-107
pub const kTopLevelRules: AllowedRules = kRegularRules.Union(AllowedRules::FromAtRules(&[
    CSSAtRuleID::kCSSAtRuleCharset,
    CSSAtRuleID::kCSSAtRuleImport,
    CSSAtRuleID::kCSSAtRuleNamespace,
]));
// cpp: css_parser_impl.h:110
pub const kKeyframeRules: AllowedRules =
    AllowedRules::FromQualifiedRules(&[QualifiedRuleType::kKeyframe]);
// cpp: css_parser_impl.h:113-120
pub const kFontFeatureRules: AllowedRules = AllowedRules::FromAtRules(&[
    CSSAtRuleID::kCSSAtRuleAnnotation,
    CSSAtRuleID::kCSSAtRuleCharacterVariant,
    CSSAtRuleID::kCSSAtRuleOrnaments,
    CSSAtRuleID::kCSSAtRuleStylistic,
    CSSAtRuleID::kCSSAtRuleStyleset,
    CSSAtRuleID::kCSSAtRuleSwash,
]);
// cpp: css_parser_impl.h:123-140
pub const kPageMarginRules: AllowedRules = AllowedRules::FromAtRules(&[
    CSSAtRuleID::kCSSAtRuleTopLeftCorner,
    CSSAtRuleID::kCSSAtRuleTopLeft,
    CSSAtRuleID::kCSSAtRuleTopCenter,
    CSSAtRuleID::kCSSAtRuleTopRight,
    CSSAtRuleID::kCSSAtRuleTopRightCorner,
    CSSAtRuleID::kCSSAtRuleBottomLeftCorner,
    CSSAtRuleID::kCSSAtRuleBottomLeft,
    CSSAtRuleID::kCSSAtRuleBottomCenter,
    CSSAtRuleID::kCSSAtRuleBottomRight,
    CSSAtRuleID::kCSSAtRuleBottomRightCorner,
    CSSAtRuleID::kCSSAtRuleLeftTop,
    CSSAtRuleID::kCSSAtRuleLeftMiddle,
    CSSAtRuleID::kCSSAtRuleLeftBottom,
    CSSAtRuleID::kCSSAtRuleRightTop,
    CSSAtRuleID::kCSSAtRuleRightMiddle,
    CSSAtRuleID::kCSSAtRuleRightBottom,
]);
// cpp: css_parser_impl.h:147-152
pub const kConditionalRules: AllowedRules = AllowedRules::FromAtRules(&[
    CSSAtRuleID::kCSSAtRuleMedia,
    CSSAtRuleID::kCSSAtRuleSupports,
    CSSAtRuleID::kCSSAtRuleContainer,
    CSSAtRuleID::kCSSAtRuleNavigation,
]);
// cpp: css_parser_impl.h:159-166
pub const kNestedGroupRules: AllowedRules = kConditionalRules.Union(AllowedRules::FromAtRules(&[
    CSSAtRuleID::kCSSAtRuleLayer,
    CSSAtRuleID::kCSSAtRuleScope,
    CSSAtRuleID::kCSSAtRuleStartingStyle,
    CSSAtRuleID::kCSSAtRuleViewTransition,
    CSSAtRuleID::kCSSAtRuleApplyMixin,
]));

// cpp: css_parser_impl.h:169-179
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeOffset {
    pub start: u32,
    pub end: u32,
}
impl RangeOffset {
    pub fn new(start: u32, end: u32) -> Self {
        debug_assert!(start <= end);
        Self { start, end }
    }
    pub const fn Ignore() -> Self {
        Self { start: 0, end: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportsResult {
    kSupported,
    kUnsupported,
    kParseFailure,
}

// cpp: css_parser_impl.cc:262-307. Stable insertion partition, followed by
// reverse-priority deduplication. usize::MAX reproduces unsigned wrap when
// all declarations are important; its value is never indexed in that case.
pub fn FilterProperties(
    values: &mut [CSSPropertyValue],
    unused_entries: &mut usize,
    seen_properties: &mut HashSet<CSSPropertyID>,
    seen_custom_properties: &mut HashSet<AtomicString>,
) {
    let mut last_nonimportant_idx = values.len().wrapping_sub(1);
    for i in (0..values.len()).rev() {
        if values[i].IsImportant() {
            if i != last_nonimportant_idx {
                values[i..=last_nonimportant_idx].rotate_left(1);
            }
            last_nonimportant_idx = last_nonimportant_idx.wrapping_sub(1);
        }
    }
    for i in (0..values.len()).rev() {
        let property = &values[i];
        let inserted = if property.PropertyID() == CSSPropertyID::kVariable {
            seen_custom_properties.insert(property.CustomPropertyName().clone())
        } else {
            seen_properties.insert(property.PropertyID())
        };
        if inserted {
            *unused_entries -= 1;
            values[*unused_entries] = values[i].clone();
        }
    }
}

// cpp: css_parser_impl.cc:309-368
pub fn CreateCSSPropertyValueSet(
    properties: &mut Vec<CSSPropertyValue>,
    mode: CSSParserMode,
    document: Option<&DocumentHandle>,
) -> PropertySetRef {
    CreateCSSPropertyValueSetIn(properties, mode, document, &Default::default())
}

fn CreateCSSPropertyValueSetIn(
    properties: &mut Vec<CSSPropertyValue>,
    mode: CSSParserMode,
    document: Option<&DocumentHandle>,
    owner: &memory_allocator::MemoryAllocator,
) -> PropertySetRef {
    if mode != CSSParserMode::kHTMLQuirksMode
        && (properties.len() < 2
            || (properties.len() == 2 && properties[0].PropertyID() != properties[1].PropertyID()))
    {
        let result = ImmutableCSSPropertyValueSet::CreateIn(properties, mode, false, owner);
        properties.truncate(0);
        return result;
    }
    let mut seen_properties = HashSet::new();
    let mut seen_custom_properties = HashSet::new();
    let mut unused_entries = properties.len();
    FilterProperties(
        properties,
        &mut unused_entries,
        &mut seen_properties,
        &mut seen_custom_properties,
    );
    let mut count_cursor_hand = false;
    if let Some(document) = document {
        if mode == CSSParserMode::kHTMLQuirksMode
            && seen_properties.contains(&CSSPropertyID::kCursor)
        {
            let mut contains_cursor_hand = false;
            let mut contains_cursor_pointer = false;
            // The source intentionally examines the entire working vector,
            // including unused entries, for this compatibility use counter.
            for property in properties.iter() {
                if let CSSValuePayload::kIdentifierClass(value) = property.Value().Payload() {
                    if CSSParserImpl::IdentifierWasQuirky(value) {
                        contains_cursor_hand = true;
                    } else if CSSParserImpl::IdentifierValueID(value) == CSSValueID::kPointer {
                        contains_cursor_pointer = true;
                    }
                }
            }
            if contains_cursor_hand && !contains_cursor_pointer {
                document.CountUse(CSSParserImpl::QuirksModeCursorHandFeature());
                count_cursor_hand = true;
            }
        }
    }
    let result = ImmutableCSSPropertyValueSet::CreateIn(
        &properties[unused_entries..],
        mode,
        count_cursor_hand,
        owner,
    );
    properties.truncate(0);
    result
}

// cpp: css_variable_parser.cc:31-43; css_parser_impl.cc:608-619
pub fn ParseCustomPropertyName(name_text: StringView) -> String {
    let mut stream: CSSParserTokenStream<CSSTokenizer> = CSSParserTokenStream::new(name_text, 0);
    let token = stream.Peek();
    if token.GetType() != kIdentToken {
        return String::default();
    }
    let value = token.Value();
    if value.length() < 3 || value.Span16()[0] != b'-' as u16 || value.Span16()[1] != b'-' as u16 {
        return String::default();
    }
    stream.ConsumeIncludingWhitespace();
    if !stream.AtEnd() {
        return String::default();
    }
    String::from_utf16(value.Span16())
}

// cpp: css_parser_impl.h:490-510
// Vec/Rust HashMap replace HeapVector/HeapHashMap storage while their element
// types come from the actual backend. Member retains the source non-owning GC
// edge for the query cache; shared rule results retain stable object identity.
pub struct CSSParserImpl<'a> {
    allocator: memory_allocator::MemoryAllocator,
    pub parsed_properties_: Vec<CSSPropertyValue>,
    pub context_: Option<&'a CSSParserContext>,
    pub style_sheet_: Option<&'a mut Rc<StyleSheetContents>>,
    pub observer_: Option<&'a mut SourceObserver>,
    lazy_state_: Option<Rc<CSSLazyParsingState>>,
    pub arena_: Vec<CSSSelector>,
    pub in_nested_style_rule_: bool,
    pub in_mixin_: bool,
    pub media_query_cache_: HashMap<String, Member<QuerySet>>,
}
impl<'a> CSSParserImpl<'a> {
    pub const kRegularRules: AllowedRules = kRegularRules;
    pub const kTopLevelRules: AllowedRules = kTopLevelRules;
    pub const kKeyframeRules: AllowedRules = kKeyframeRules;
    pub const kFontFeatureRules: AllowedRules = kFontFeatureRules;
    pub const kPageMarginRules: AllowedRules = kPageMarginRules;
    pub const kConditionalRules: AllowedRules = kConditionalRules;
    pub const kNestedGroupRules: AllowedRules = kNestedGroupRules;

    // cpp: css_parser_impl.h:67-70; css_parser_impl.cc:200-205
    pub fn new(
        context: Option<&'a CSSParserContext>,
        style_sheet: Option<&'a mut Rc<StyleSheetContents>>,
    ) -> Self {
        Self {
            allocator: style_sheet.as_ref().map(|s| s.allocator.clone()).unwrap_or_default(),
            parsed_properties_: Vec::new(),
            context_: context,
            style_sheet_: style_sheet,
            observer_: None,
            lazy_state_: None,
            arena_: Vec::new(),
            in_nested_style_rule_: false,
            in_mixin_: false,
            media_query_cache_: HashMap::new(),
        }
    }

    pub(crate) fn ShareRule(&self, rule: StyleRuleBase) -> StyleRuleBaseRef {
        Rc::new_in(rule, self.allocator.clone())
    }

    // cpp: css_parser_impl.h:252-253
    pub fn GetContext(&self) -> Option<&CSSParserContext> {
        self.context_
    }
    // An exclusive borrow preserves the source mutable pointer's capabilities.
    pub fn GetStyleSheet(&mut self) -> Option<&mut Rc<StyleSheetContents>> {
        self.style_sheet_.as_deref_mut()
    }
    // Read-only adapter for grammar helpers that need the sheet namespace map.
    pub fn StyleSheet(&self) -> Option<&Rc<StyleSheetContents>> {
        self.style_sheet_.as_deref()
    }
    // Observer remains borrowed from the parser; no duplicate observer state.
    pub fn Observer(&mut self) -> Option<&mut SourceObserver> {
        self.observer_.as_deref_mut()
    }
    // Rust adapter for the original consumers' writes to parsed_properties_.
    // External required backends receive the actual vector, so they can append
    // shorthand expansions without introducing a second property store.
    pub fn ParsedPropertiesForConsumer(&mut self) -> &mut Vec<CSSPropertyValue> {
        &mut self.parsed_properties_
    }

    // cpp: css_parser_impl.h:268; css_parser_impl.cc:3647-3649
    pub fn GetMode(&self) -> CSSParserMode {
        self.context_
            .expect("GetMode requires a non-null CSSParserContext")
            .Mode()
    }

    // cpp: css_parser_impl.cc:621-633
    pub fn ConsumeSupportsDeclaration<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> bool
    {
        debug_assert!(self.parsed_properties_.is_empty());
        let observer_copy = self.observer_.take();
        self.ConsumeDeclaration(stream, RuleType::kStyle, false);
        self.observer_ = observer_copy;
        let result = !self.parsed_properties_.is_empty()
            && self.parsed_properties_.iter().all(|property| {
                crate::properties::css_exposure::HasPropertyImplementation(property.PropertyID())
            });
        self.parsed_properties_.truncate(0); // Source resize(0) retains capacity.
        result
    }

    // cpp: css_parser_impl.h:274-280; css_parser_impl.cc:745-791
    pub fn ConsumeRuleList<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        allowed_rules: AllowedRules,
        allow_cdo_cdc_tokens: bool,
        nesting_type: CSSNestingType,
        parent_rule_for_nesting: Option<StyleRuleRef>,
        mut callback: impl FnMut(StyleRuleBaseRef, u32),
    ) -> bool {
        self.ConsumeRuleListWithParser(
            stream,
            allowed_rules,
            allow_cdo_cdc_tokens,
            nesting_type,
            parent_rule_for_nesting,
            &mut |_, rule, offset, _| {
                let kept = !rule.IsCharsetRule();
                callback(rule, offset);
                kept
            },
        )
    }

    fn ConsumeRuleListWithParser<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        mut allowed_rules: AllowedRules,
        allow_cdo_cdc_tokens: bool,
        nesting_type: CSSNestingType,
        parent_rule_for_nesting: Option<StyleRuleRef>,
        // Only accepted rules cross this boundary. Token parsing remains
        // statically dispatched for each tokenizer.
        callback: &mut dyn FnMut(&mut Self, StyleRuleBaseRef, u32, u32) -> bool,
    ) -> bool {
        let mut seen_rule = false;
        let mut seen_import_or_namespace_rule = false;
        let mut first_rule_valid = false;
        while !stream.AtEnd() {
            let offset = stream.Offset();
            let rule = match stream.UncheckedPeek().GetType() {
                kWhitespaceToken => {
                    stream.UncheckedConsume();
                    continue;
                }
                kAtKeywordToken => self.ConsumeAtRule(
                    stream,
                    allowed_rules,
                    nesting_type,
                    parent_rule_for_nesting.clone(),
                ),
                kCDOToken | kCDCToken if allow_cdo_cdc_tokens => {
                    stream.UncheckedConsume();
                    continue;
                }
                _ => Self::DispatchQualifiedRule(
                    self,
                    stream,
                    allowed_rules,
                    nesting_type,
                    parent_rule_for_nesting.clone(),
                ),
            };
            if !seen_rule {
                seen_rule = true;
                first_rule_valid = rule.is_some();
            }
            if let Some(rule) = rule {
                allowed_rules = ComputeNewAllowedRules(
                    allowed_rules,
                    Some(rule.as_ref()),
                    &mut seen_import_or_namespace_rule,
                );
                // Rechrom: the accepted rule's source extent, for CSSOM rule
                // mutation over the immutable sheet owner (SourceRuleExtent).
                // A rejected @import or @charset has no CSSOM index.
                let end = stream.Offset();
                let kept = callback(self, rule, offset, end);
                if kept && CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) {
                    if let Some(observer) = &mut self.observer_ {
                        observer.ObserveRuleExtent(offset, end);
                    }
                }
            }
            debug_assert!(stream.Offset() > offset);
        }
        first_rule_valid
    }

    // cpp: css_parser_impl.cc:795-813
    pub fn ConsumeEndOfPreludeForAtRuleWithoutBlock<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        id: CSSAtRuleID,
    ) -> bool {
        stream.ConsumeWhitespace();
        if stream.AtEnd() {
            return true;
        }
        if stream.UncheckedPeek().GetType() == kSemicolonToken {
            stream.UncheckedConsume();
            return true;
        }
        if let Some(observer) = &mut self.observer_ {
            observer.ObserveErroneousAtRule(stream.Offset(), id);
        }
        self.ConsumeErroneousAtRule(stream, id);
        false
    }
    // cpp: css_parser_impl.cc:822-842
    pub fn ConsumeEndOfPreludeForAtRuleWithBlock<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        id: CSSAtRuleID,
    ) -> bool {
        stream.ConsumeWhitespace();
        if stream.AtEnd() {
            if let Some(observer) = &mut self.observer_ {
                observer.ObserveErroneousAtRule(stream.Offset(), id);
            }
            return false;
        }
        if stream.UncheckedPeek().GetType() == kLeftBraceToken {
            return true;
        }
        self.ConsumeErroneousAtRule(stream, id);
        false
    }
    // cpp: css_parser_impl.cc:844-858
    pub fn ConsumeErroneousAtRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        id: CSSAtRuleID,
    ) {
        if let Some(observer) = &mut self.observer_ {
            observer.ObserveErroneousAtRule(stream.Offset(), id);
        }
        stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken, kSemicolonToken]);
        if !stream.AtEnd() {
            if stream.UncheckedPeek().GetType() == kLeftBraceToken {
                let _guard = BlockGuard::new(stream);
            } else {
                stream.UncheckedConsume();
            }
        }
    }

    // cpp: css_parser_impl.cc:860-872
    fn ConsumeAtRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        allowed_rules: AllowedRules,
        nesting_type: CSSNestingType,
        parent_rule_for_nesting: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        debug_assert_eq!(stream.Peek().GetType(), kAtKeywordToken);
        let name_token = stream.ConsumeIncludingWhitespace();
        let id = CssAtRuleID(&name_token.Value(), CSSParserImpl::AtRuleFeatures());
        Self::DispatchAtRuleContents(
            self,
            id,
            stream,
            allowed_rules,
            nesting_type,
            parent_rule_for_nesting,
        )
    }
}

impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.cc:635-653
    pub fn ParseDeclarationListForInspector(
        text: &String,
        context: Option<&CSSParserContext>,
        observer: &mut SourceObserver,
    )
    {
        let mut parser = CSSParserImpl::new(context, None);
        parser.observer_ = Some(observer);
        parser
            .observer_
            .as_deref_mut()
            .unwrap()
            .StartRuleHeader(RuleType::kStyle, 0);
        parser.observer_.as_deref_mut().unwrap().EndRuleHeader(1);
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        parser
            .observer_
            .as_deref_mut()
            .unwrap()
            .StartRuleBody(stream.Offset());
        parser.ConsumeBlockContents(
            &mut stream,
            RuleType::kStyle,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        parser
            .observer_
            .as_deref_mut()
            .unwrap()
            .EndRuleBody(stream.LookAheadOffset());
    }
    // cpp: css_parser_impl.cc:674-691
    pub fn ParseDeclarationListForLazyStyle(
        text: &String,
        offset: u32,
        context: &CSSParserContext,
        allocator: &memory_allocator::MemoryAllocator,
    ) -> PropertySetRef
    {
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), offset);
        stream.EnsureLookAhead();
        debug_assert_eq!(stream.Peek().GetType(), kLeftBraceToken);
        let mut guard = BlockGuard::new(&mut stream);
        let mut parser = CSSParserImpl::new(Some(context), None);
        parser.allocator = allocator.clone();
        parser.ConsumeBlockContents(
            &mut guard,
            RuleType::kStyle,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        parser.TakePropertySet(context.Mode())
    }
    // cpp: css_parser_impl.cc:3425-3551
    pub fn ConsumeDeclaration<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        rule: RuleType,
        has_visited_pseudo: bool,
    ) -> bool
    {
        use super::at_rule_descriptors::AtRuleDescriptorID;
        let start = stream.Offset();
        debug_assert_eq!(stream.Peek().GetType(), kIdentToken);
        let lhs = stream.ConsumeIncludingWhitespace().clone();
        if stream.Peek().GetType() != kColonToken {
            return false;
        }
        stream.UncheckedConsume();
        stream.EnsureLookAhead();
        let count = self.parsed_properties_.len();
        let descriptor = matches!(
            rule,
            RuleType::kFontFace
                | RuleType::kFontPaletteValues
                | RuleType::kProperty
                | RuleType::kLocation
                | RuleType::kCounterStyle
                | RuleType::kViewTransition
                | RuleType::kFunction
                | RuleType::kMixin
        );
        let context = self.context_.expect("declaration context");
        let descriptor_id = if descriptor {
            lhs.ParseAsAtRuleDescriptorID()
        } else {
            AtRuleDescriptorID::Invalid
        };
        let property_id = if descriptor {
            CSSPropertyID::kInvalid
        } else {
            CSSParserImpl::ParseAsUnresolvedCSSPropertyID(&lhs, context)
        };
        let valid_id = if descriptor {
            descriptor_id != AtRuleDescriptorID::Invalid
        } else {
            property_id != CSSPropertyID::kInvalid
        };
        const _: () = assert!(AtRuleDescriptorID::Invalid as u64 == 0);
        const _: () = assert!(CSSPropertyID::kInvalid as u64 == 0);
        let mut important = false;
        stream.ConsumeWhitespace();
        if valid_id {
            if descriptor {
                let variable = if descriptor_id == AtRuleDescriptorID::Variable {
                    AtomicString::from_utf16(lhs.Value().Span16())
                } else {
                    AtomicString::default()
                };
                CSSParserImpl::ParseDescriptorValue(
                    rule,
                    descriptor_id,
                    &variable,
                    stream,
                    context,
                    &mut self.parsed_properties_,
                );
            } else if property_id == CSSPropertyID::kVariable {
                if !matches!(
                    rule,
                    RuleType::kStyle | RuleType::kScope | RuleType::kKeyframe
                ) {
                    return false;
                }
                let variable = AtomicString::from_utf16(lhs.Value().Span16());
                if !self.ConsumeVariableValue(
                    stream,
                    &variable,
                    rule != RuleType::kKeyframe,
                    rule == RuleType::kKeyframe,
                ) {
                    return false;
                }
            } else if self.observer_.is_some() {
                let saved = stream.Save();
                self.ConsumeDeclarationValue(stream, property_id, true, rule);
                if self.parsed_properties_.len() != count {
                    important = self.parsed_properties_.last().unwrap().IsImportant();
                } else {
                    stream.Restore(saved);
                    CSSParserImpl::ConsumeVariableParserUnparsedDeclaration(
                        stream,
                        true,
                        false,
                        false,
                        true,
                        false,
                        &mut important,
                        context,
                    );
                }
            } else {
                if context.IsUseCounterRecordingEnabled()
                    && has_visited_pseudo
                    && property_id == CSSPropertyID::kColumnRuleColor
                {
                    context.CountWebFeature(CSSParserImpl::VisitedColumnRuleColorFeature());
                }
                self.ConsumeDeclarationValue(stream, property_id, true, rule);
            }
        }
        if self.observer_.is_some()
            && matches!(
                rule,
                RuleType::kStyle
                    | RuleType::kScope
                    | RuleType::kKeyframe
                    | RuleType::kProperty
                    | RuleType::kPositionTry
                    | RuleType::kFontFace
                    | RuleType::kFunction
                    | RuleType::kCounterStyle
                    | RuleType::kFontPaletteValues
            )
        {
            if !valid_id {
                CSSParserImpl::ConsumeVariableParserUnparsedDeclaration(
                    stream,
                    true,
                    false,
                    false,
                    true,
                    false,
                    &mut important,
                    context,
                );
            }
            stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken, kSemicolonToken]);
            self.observer_.as_deref_mut().unwrap().ObserveProperty(
                start,
                stream.LookAheadOffset(),
                important,
                self.parsed_properties_.len() != count,
            );
        }
        self.parsed_properties_.len() != count
    }
    // cpp: css_parser_impl.cc:3553-3583
    pub fn ConsumeVariableValue<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        name: &AtomicString,
        allow_important: bool,
        animation_tainted: bool,
    ) -> bool {
        stream.EnsureLookAhead();
        let context = self.context_.expect("variable context");
        let mut important = false;
        let value = if let Some(value) =
            CSSParserImpl::ConsumeCSSWideKeyword(stream, context, allow_important, &mut important)
        {
            value
        } else {
            let Some(data) = CSSParserImpl::ConsumeVariableParserUnparsedDeclaration(
                stream,
                allow_important,
                animation_tainted,
                false,
                false,
                false,
                &mut important,
                context,
            ) else {
                return false;
            };
            CSSParserImpl::NewCSSUnparsedDeclarationValue(data, context, &self.allocator)
        };
        self.parsed_properties_.push(CSSPropertyValue::new(
            &crate::css_property_name::CSSPropertyName::custom(name.clone()),
            value,
            important,
            false,
            0,
            false,
        ));
        context.CountProperty(CSSPropertyID::kVariable);
        true
    }
    // cpp: css_parser_impl.cc:3587-3597
    pub fn ConsumeDeclarationValue<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        property: CSSPropertyID,
        is_in_declaration_list: bool,
        rule: RuleType,
    ) {
        let allow_important =
            is_in_declaration_list && rule != RuleType::kKeyframe && rule != RuleType::kPositionTry;
        CSSParserImpl::CSSPropertyParserParseValue(
            property,
            allow_important,
            stream,
            self.context_,
            &mut self.parsed_properties_,
            rule,
            &self.allocator,
        );
    }
    // cpp: css_parser_impl.h:181-186; css_parser_impl.cc:207-227
    pub fn ParseValue(
        declaration: &mut MutableCSSPropertyValueSet,
        unresolved: CSSPropertyID,
        text: StringView,
        important: bool,
        context: Option<&CSSParserContext>,
    ) -> SetResult {
        let mut parser = CSSParserImpl::new(context, None);
        let mut stream: CSSParserTokenStream<CSSTokenizer> = CSSParserTokenStream::new(text, 0);
        parser.ConsumeDeclarationValue(
            &mut stream,
            unresolved,
            false,
            RuleTypeForParserMode(declaration.CssParserMode()),
        );
        if parser.parsed_properties_.is_empty() {
            return SetResult::kParseError;
        }
        if important {
            for property in &mut parser.parsed_properties_ {
                property.SetImportant();
            }
        }
        declaration.AddParsedProperties(&parser.parsed_properties_)
    }
    // cpp: css_parser_impl.h:193-196; css_parser_impl.cc:229-240
    pub fn ParseValueIntoVector(
        result: &mut Vec<CSSPropertyValue>,
        unresolved: CSSPropertyID,
        text: StringView,
        context: Option<&CSSParserContext>,
    ) -> usize {
        let mut parser = CSSParserImpl::new(context, None);
        let mut stream: CSSParserTokenStream<CSSTokenizer> = CSSParserTokenStream::new(text, 0);
        parser.ConsumeDeclarationValue(&mut stream, unresolved, false, RuleType::kStyle);
        let count = parser.parsed_properties_.len();
        result.extend(parser.parsed_properties_);
        count
    }
    // cpp: css_parser_impl.h:197-203; css_parser_impl.cc:242-260
    pub fn ParseVariableValue(
        declaration: &mut MutableCSSPropertyValueSet,
        name: &AtomicString,
        text: StringView,
        important: bool,
        context: Option<&CSSParserContext>,
        animation_tainted: bool,
    ) -> SetResult {
        let mut parser = CSSParserImpl::new(context, None);
        let mut stream: CSSParserTokenStream<CSSTokenizer> = CSSParserTokenStream::new(text, 0);
        if !parser.ConsumeVariableValue(&mut stream, name, false, animation_tainted) {
            return SetResult::kParseError;
        }
        if important {
            parser
                .parsed_properties_
                .last_mut()
                .expect("successful variable consumer appends a property")
                .SetImportant();
        }
        declaration.AddParsedProperties(&parser.parsed_properties_)
    }
    // cpp: css_parser_impl.h:207-211; css_parser_impl.cc:389-404
    pub fn ParseInlineStyleDeclaration(
        text: &String,
        mode: CSSParserMode,
        secure: SecureContextMode,
        document: Option<&DocumentHandle>,
    ) -> PropertySetRef
    {
        let context = CSSParserContext::FromMode(mode, secure, None);
        let mut parser = CSSParserImpl::new(Some(&context), None);
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        parser.ConsumeBlockContents(
            &mut stream,
            RuleType::kStyle,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        CreateCSSPropertyValueSet(&mut parser.parsed_properties_, mode, document)
    }
    // cpp: css_parser_impl.h:215-217; css_parser_impl.cc:406-430
    pub fn ParseDeclarationList(
        declaration: &mut MutableCSSPropertyValueSet,
        text: &String,
        context: Option<&CSSParserContext>,
    ) -> bool
    {
        let mut parser = CSSParserImpl::new(context, None);
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        parser.ConsumeBlockContents(
            &mut stream,
            RuleTypeForParserMode(declaration.CssParserMode()),
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        if parser.parsed_properties_.is_empty() {
            return false;
        }
        let mut unused_entries = parser.parsed_properties_.len();
        FilterProperties(
            &mut parser.parsed_properties_,
            &mut unused_entries,
            &mut HashSet::new(),
            &mut HashSet::new(),
        );
        declaration.AddParsedProperties(&parser.parsed_properties_[unused_entries..])
            != SetResult::kParseError
    }
    // cpp: css_parser_impl.h:220-224; css_parser_impl.cc:432-454
    pub fn ParseNestedDeclarationsRule(
        context: Option<&CSSParserContext>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
        text: StringView,
    ) -> Option<StyleRuleBaseRef>
    {
        let mut parser = CSSParserImpl::new(context, None);
        let mut stream: CSSParserTokenStream<CSSTokenizer> = CSSParserTokenStream::new(text, 0);
        let mut children = Vec::new();
        parser.ConsumeBlockContents(
            &mut stream,
            RuleType::kStyle,
            nesting,
            parent,
            Some(0),
            Some(&mut children),
            false,
        );
        if children.len() == 1 {
            children.pop()
        } else {
            None
        }
    }
}
impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.h:204-206; css_parser_impl.cc:370-387
    pub fn ParseInlineStyleDeclarationForElement(
        text: &String,
        element: &mut InlineElement,
    ) -> PropertySetRef {
        let document = element.GetDocument();
        let context = CSSParserContext::CopyWithDocument(
            &element.ElementSheetParserContext(),
            Some(&document),
        );
        let mode = if element.IsHTMLElement() && !element.InQuirksMode() {
            CSSParserMode::kHTMLStandardMode
        } else {
            CSSParserMode::kHTMLQuirksMode
        };
        context.SetMode(mode);
        let mut parser =
            CSSParserImpl::new(Some(&context), Some(element.ElementSheetContents()));
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        parser.ConsumeBlockContents(
            &mut stream,
            RuleType::kStyle,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        CreateCSSPropertyValueSetIn(
            &mut parser.parsed_properties_,
            mode,
            Some(&document),
            &parser.allocator,
        )
    }
}
impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.h:225-230; css_parser_impl.cc:456-484
    pub fn ParseRule(
        text: &String,
        context: Option<&CSSParserContext>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
        sheet: Option<&mut Rc<StyleSheetContents>>,
        allowed: AllowedRules,
    ) -> Option<StyleRuleBaseRef> {
        let mut parser = CSSParserImpl::new(context, sheet);
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        stream.ConsumeWhitespace();
        if stream.UncheckedAtEnd() {
            return None;
        }
        let rule = if stream.UncheckedPeek().GetType() == kAtKeywordToken {
            parser.ConsumeAtRule(&mut stream, allowed, nesting, parent)
        } else {
            CSSParserImpl::DispatchQualifiedRule(&mut parser, &mut stream, allowed, nesting, parent)
        }?;
        stream.ConsumeWhitespace();
        if !stream.UncheckedAtEnd() {
            return None;
        }
        Some(rule)
    }
    // cpp: css_parser_impl.h:244; css_parser_impl.cc:608-619
    pub fn ParseCustomPropertyName(name: StringView) -> String {
        ParseCustomPropertyName(name)
    }
}
impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.cc:655-672
    pub fn ParseStyleSheetForInspector(
        text: &String,
        context: Option<&CSSParserContext>,
        sheet: &mut Rc<StyleSheetContents>,
        observer: &mut SourceObserver,
    ) {
        let mut parser = CSSParserImpl::new(context, Some(sheet));
        parser.observer_ = Some(observer);
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        let valid = parser.ConsumeRuleListWithParser(
            &mut stream,
            kTopLevelRules,
            true,
            CSSNestingType::kNone,
            None,
            &mut |parser, rule, _, _| {
                if rule.IsCharsetRule() {
                    return false;
                }
                CSSParserImpl::ParserAppendRule(parser.style_sheet_.as_deref_mut().unwrap(), rule);
                true
            },
        );
        CSSParserImpl::SetHasSyntacticallyValidCSSHeader(parser.style_sheet_.as_deref_mut().unwrap(), valid);
    }
    // cpp: css_parser_impl.h:231-236; css_parser_impl.cc:486-544
    pub fn ParseStyleSheet(
        text: &String,
        context: &CSSParserContext,
        sheet: &mut Rc<StyleSheetContents>,
        defer: CSSDeferPropertyParsing,
        allow_import_rules: bool,
    ) -> ParseSheetResult {
        Self::ParseStyleSheetWithObserver(text, context, sheet, defer, allow_import_rules, None)
    }
    /// Same ParseSheet owner with an optional source observer. The observer
    /// records ranges while grammar runs; no second traversal or token parse.
    pub fn ParseStyleSheetWithObserver(
        text: &String,
        context: &CSSParserContext,
        sheet: &mut Rc<StyleSheetContents>,
        defer: CSSDeferPropertyParsing,
        allow_import_rules: bool,
        observer: Option<&mut SourceObserver>,
    ) -> ParseSheetResult {
        let mut _timer = None;
        if let Some(document) = context.GetDocument() {
            if let Some(view) = CSSParserImpl::DocumentView(&document) {
                if let Some(aggregator) = CSSParserImpl::ViewUkmAggregator(&view) {
                    _timer = Some(CSSParserImpl::GetScopedParseStyleSheetTimer(&aggregator));
                }
            }
        }
        CSSParserImpl::TraceBeginStyleSheet(context.BaseURL(), context.Mode());
        CSSParserImpl::TraceBeginStyleSheetParse();
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        // css_parser_impl.cc:508-512. The state is shared by every deferred
        // rule and owns no reference to the rules or their StyleSheetContents.
        let lazy = (defer == CSSDeferPropertyParsing::kYes).then(|| {
            Rc::new(CSSLazyParsingState::new(
                text.clone(),
                sheet.ParserContext().clone(),
                sheet.allocator.clone(),
                CSSParserImpl::ParseDeclarationListForLazyStyle,
            ))
        });
        let mut parser = CSSParserImpl::new(Some(context), Some(sheet));
        parser.lazy_state_ = lazy;
        parser.observer_ = observer;
        let mut result = ParseSheetResult::kSucceeded;
        let first_rule_valid = parser.ConsumeRuleListWithParser(
            &mut stream,
            kTopLevelRules,
            true,
            CSSNestingType::kNone,
            None,
            &mut |parser, rule, offset, end| {
                if rule.IsCharsetRule() {
                    return false;
                }
                if rule.IsImportRule() {
                    if !allow_import_rules || context.IsForMarkupSanitization() {
                        if let Some(observer) = &mut parser.observer_ {
                            observer.DiscardImport(offset, end);
                        }
                        result = ParseSheetResult::kHasUnallowedImportRule;
                        return false;
                    }
                    if let Some(document) =
                        CSSParserImpl::AnyOwnerDocument(parser.style_sheet_.as_deref().unwrap())
                    {
                        let mut position = CSSParserImpl::MinimumTextPosition();
                        CSSParserImpl::GetTextPosition(&document, offset, text, &mut position);
                        CSSParserImpl::SetImportPositionHint(&rule, position);
                    }
                }
                CSSParserImpl::ParserAppendRule(parser.style_sheet_.as_deref_mut().unwrap(), rule);
                true
            },
        );
        CSSParserImpl::SetHasSyntacticallyValidCSSHeader(
            parser.style_sheet_.as_deref_mut().unwrap(),
            first_rule_valid,
        );
        CSSParserImpl::TraceEndStyleSheetParse();
        CSSParserImpl::TraceEndStyleSheet(stream.TokenCount(), text.length());
        result
    }
}
impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.h:237-239; css_parser_impl.cc:547-593
    pub fn ParsePageSelector<T: TokenStreamTokenizer>(
        stream: &mut CSSParserTokenStream<'_, T>,
        _sheet: Option<&mut Rc<StyleSheetContents>>,
        context: &CSSParserContext,
    ) -> Option<CSSSelectorListRef> {
        stream.ConsumeWhitespace();
        let mut type_selector = AtomicString::default();
        if stream.Peek().GetType() == kIdentToken {
            type_selector = AtomicString::from_utf16(stream.Consume().Value().Span16());
        }
        let mut pseudo = AtomicString::default();
        if stream.Peek().GetType() == kColonToken {
            stream.Consume();
            if stream.Peek().GetType() != kIdentToken {
                return None;
            }
            pseudo = AtomicString::from_utf16(stream.Consume().Value().Span16());
        }
        stream.ConsumeWhitespace();
        let mut selectors = Vec::new();
        if !type_selector.IsNull() {
            selectors.push(CSSSelector::FromTag(
                QualifiedName::new(
                    AtomicString::default(),
                    type_selector,
                    AtomicString::from_str("*"),
                ),
                false,
            ));
        }
        if !pseudo.IsNull() {
            let mut selector = CSSSelector::default();
            selector.SetMatch(MatchType::kPagePseudoClass);
            selector.UpdatePseudoPage(
                pseudo.ToAsciiLower(),
                &CSSParserImpl::SelectorParserContext(context.GetDocument()),
            );
            if selector.GetPseudoType() == PseudoType::kPseudoUnknown {
                return None;
            }
            if !selectors.is_empty() {
                selectors[0].SetLastInComplexSelector(false);
            }
            selectors.push(selector);
        }
        if selectors.is_empty() {
            selectors.push(CSSSelector::default());
        }
        selectors[0].SetForPage();
        selectors.last_mut().unwrap().SetLastInComplexSelector(true);
        Some(CSSSelectorList::AdoptSelectorVector(selectors))
    }
}
impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.cc:3599-3645
    pub fn ConsumeKeyframeKeyList<T: TokenStreamTokenizer>(
        context: Option<&CSSParserContext>,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Vec<KeyframeOffset>> {
        use crate::style_rule_keyframe::TimelineNamedRange;
        let mut result = Vec::new();
        loop {
            stream.ConsumeWhitespace();
            let token = stream.Peek();
            if token.GetType() == kPercentageToken
                && token.NumericValue() >= 0.
                && token.NumericValue() <= 100.
            {
                result.push(KeyframeOffset::new(
                    TimelineNamedRange::kNone,
                    token.NumericValue() / 100.,
                ));
                stream.ConsumeIncludingWhitespace();
            } else if token.GetType() == kIdentToken {
                if EqualIgnoringAsciiCase(&token.Value(), b"from") {
                    result.push(KeyframeOffset::new(TimelineNamedRange::kNone, 0.));
                    stream.ConsumeIncludingWhitespace();
                } else if EqualIgnoringAsciiCase(&token.Value(), b"to") {
                    result.push(KeyframeOffset::new(TimelineNamedRange::kNone, 1.));
                    stream.ConsumeIncludingWhitespace();
                } else {
                    let list = CSSParserImpl::ConsumeTimelineRangeNameAndPercent(context, stream)?;
                    result.push(KeyframeOffset::new(
                        CSSParserImpl::TimelineRangeListName(&list),
                        CSSParserImpl::TimelineRangeListClampedPercent(&list) / 100.,
                    ));
                }
            } else {
                return None;
            }
            if stream.Peek().GetType() != kCommaToken {
                return Some(result);
            }
            stream.Consume();
        }
    }
    // cpp: css_parser_impl.h:241-243; css_parser_impl.cc:595-606
    pub fn ParseKeyframeKeyList(
        context: Option<&CSSParserContext>,
        text: &String,
    ) -> Option<Vec<KeyframeOffset>> {
        let mut stream: CSSParserTokenStream<CSSTokenizer> =
            CSSParserTokenStream::new(StringView::from(text), 0);
        let result = Self::ConsumeKeyframeKeyList(context, &mut stream);
        if stream.AtEnd() {
            result
        } else {
            None
        }
    }
}

impl CSSParserImpl<'_> {
    // cpp: css_parser_impl.cc:3002-3107. Arena cleanup runs on every return.
    pub fn ConsumeStyleRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
        nested: bool,
        invalid_rule_error: &mut bool,
    ) -> Option<StyleRuleRef> {
        if !self.in_nested_style_rule_ {
            debug_assert!(self.arena_.is_empty());
        }
        let clear_arena = !self.in_nested_style_rule_;
        let result = (|| {
            if let Some(observer) = &mut self.observer_ {
                observer.StartRuleHeader(RuleType::kStyle, stream.LookAheadOffset());
            }
            let ambiguous = CSSParserImpl::StartsCustomPropertyDeclaration(stream);
            let mut has_visited_pseudo = false;
            let range = CSSParserImpl::ConsumeSelector(
                stream,
                self.context_,
                nesting,
                parent,
                nested,
                self.style_sheet_.as_deref_mut(),
                self.observer_.as_deref_mut(),
                &mut self.arena_,
                &mut has_visited_pseudo,
            );
            let selectors = self.arena_[range].to_vec();
            if selectors.is_empty() {
                stream.EnsureLookAhead();
                if nested {
                    stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken, kSemicolonToken]);
                } else {
                    stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken]);
                }
            }
            if let Some(observer) = &mut self.observer_ {
                observer.EndRuleHeader(stream.LookAheadOffset());
            }
            if stream.Peek().GetType() != kLeftBraceToken {
                return None;
            }
            if ambiguous {
                if nested {
                    return None;
                }
                let _guard = BlockGuard::new(stream);
                return None;
            }
            if selectors.is_empty() {
                let _guard = BlockGuard::new(stream);
                *invalid_rule_error = true;
                return None;
            }
            // css_parser_impl.cc:3080-3107. Inspector parses never set
            // lazy_state_. Author sheets keep only the block extent here for
            // CSSOM splices, without asking for individual declaration events.
            if let Some(lazy) = &self.lazy_state_ {
                let text = stream.RemainingText();
                let len = super::find_length_of_declaration_list::FindLengthOfDeclarationList(
                    &text.Span16()[1..],
                );
                if len != 0 {
                    let start = stream.LookAheadOffset();
                    stream.SkipToEndOfBlock(len + 2);
                    if let Some(observer) = &mut self.observer_ {
                        observer.StartRuleBody(start + 1);
                        observer.EndRuleBody(start + 1 + len);
                    }
                    return Some(StyleRule::IntoRef(StyleRule::CreateLazy(
                        CSSSelectorList::FromSelectorsIn(selectors, &self.allocator),
                        lazy.clone(),
                        start as usize,
                    )));
                }
            }
            let mut guard = BlockGuard::new(stream);
            Some(self.ConsumeStyleRuleContents(selectors, &mut guard, has_visited_pseudo))
        })();
        if clear_arena {
            self.arena_.truncate(0);
        }
        result
    }
    // cpp: css_parser_impl.cc:3109-3131. Allocate the actual parent before
    // parsing its children; the same Rc is passed into selector construction.
    pub fn ConsumeStyleRuleContents<T: TokenStreamTokenizer>(
        &mut self,
        selectors: Vec<CSSSelector>,
        stream: &mut CSSParserTokenStream<'_, T>,
        has_visited_pseudo: bool,
    ) -> StyleRuleRef {
        let rule = StyleRule::IntoRef(StyleRule::CreateWithoutProperties(
            CSSSelectorList::FromSelectorsIn(selectors, &self.allocator),
        ));
        let mut children = Vec::new();
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleBody(stream.Offset());
        }
        self.ConsumeBlockContents(
            stream,
            RuleType::kStyle,
            CSSNestingType::kNesting,
            Some(rule.clone()),
            None,
            Some(&mut children),
            has_visited_pseudo,
        );
        if let Some(observer) = &mut self.observer_ {
            observer.EndRuleBody(stream.LookAheadOffset());
        }
        for child in children {
            rule.AddChildRule(child);
        }
        let properties = self.TakePropertySet(self.GetMode());
        rule.SetProperties(CSSPropertyValueSetRuleHandle::FromImmutable(properties));
        rule
    }
    // cpp: css_parser_impl.cc:3146-3277
    pub fn ConsumeBlockContents<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        rule_type: RuleType,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
        mut declarations_start: Option<usize>,
        mut children: Option<&mut Vec<StyleRuleBaseRef>>,
        has_visited_pseudo: bool,
    ) {
        debug_assert!(self.parsed_properties_.is_empty());
        loop {
            debug_assert!(!stream.HasLookAhead() || stream.AtEnd());
            if self.observer_.is_some() && !stream.HasLookAhead() {
                loop {
                    let start = stream.Offset();
                    if !stream.ConsumeCommentOrNothing() {
                        break;
                    }
                    self.observer_
                        .as_deref_mut()
                        .unwrap()
                        .ObserveComment(start, stream.Offset());
                }
            }
            if stream.AtEnd() {
                break;
            }
            match stream.UncheckedPeek().GetType() {
                kWhitespaceToken | kSemicolonToken => {
                    stream.UncheckedConsume();
                    continue;
                }
                kAtKeywordToken => {
                    let child_start = stream.LookAheadOffset();
                    let token = stream.ConsumeIncludingWhitespace();
                    let id = CssAtRuleID(&token.Value(), CSSParserImpl::AtRuleFeatures());
                    let mut ignored = false;
                    let child = self.ConsumeNestedRule(
                        Some(id),
                        rule_type,
                        stream,
                        nesting,
                        parent.clone(),
                        &mut ignored,
                    );
                    debug_assert!(!ignored);
                    if let (Some(child), Some(children)) = (child, children.as_deref_mut()) {
                        self.EmitDeclarationsRuleIfNeeded(
                            rule_type,
                            nesting,
                            parent.as_deref(),
                            declarations_start,
                            children,
                        );
                        declarations_start = Some(self.parsed_properties_.len());
                        children.push(child);
                        // Rechrom: the child rule's source extent
                        // (SourceObserver::ObserveRuleExtent).
                        let child_end = stream.Offset();
                        if let Some(observer) = &mut self.observer_ {
                            observer.ObserveRuleExtent(child_start, child_end);
                        }
                    }
                    continue;
                }
                kIdentToken => {
                    let saved = stream.Save();
                    let consumed = {
                        let mut boundary = Boundary::new(stream, kSemicolonToken);
                        self.ConsumeDeclaration(&mut boundary, rule_type, has_visited_pseudo)
                    };
                    if consumed {
                        if !stream.AtEnd() {
                            debug_assert_eq!(stream.UncheckedPeek().GetType(), kSemicolonToken);
                            stream.UncheckedConsume();
                        }
                        continue;
                    } else if stream.Peek().GetType() == kSemicolonToken {
                        stream.UncheckedConsume();
                        continue;
                    }
                    stream.Restore(saved);
                }
                kFunctionToken => {
                    stream.SkipUntilPeekedTypeIs(&[kSemicolonToken]);
                    if !stream.UncheckedAtEnd() {
                        stream.UncheckedConsume();
                    }
                    continue;
                }
                _ => {}
            }
            if !matches!(
                nesting,
                CSSNestingType::kNone | CSSNestingType::kFunction | CSSNestingType::kMixin
            ) {
                stream.EnsureLookAhead();
                let child_start = stream.LookAheadOffset();
                let mut invalid = false;
                let child = self.ConsumeNestedRule(
                    None,
                    rule_type,
                    stream,
                    nesting,
                    parent.clone(),
                    &mut invalid,
                );
                if let Some(child) = child {
                    if let Some(children) = children.as_deref_mut() {
                        self.EmitDeclarationsRuleIfNeeded(
                            rule_type,
                            nesting,
                            parent.as_deref(),
                            declarations_start,
                            children,
                        );
                        declarations_start = Some(self.parsed_properties_.len());
                        children.push(child);
                        // Rechrom: the child rule's source extent
                        // (SourceObserver::ObserveRuleExtent).
                        let child_end = stream.Offset();
                        if let Some(observer) = &mut self.observer_ {
                            observer.ObserveRuleExtent(child_start, child_end);
                        }
                    }
                    continue;
                } else if invalid {
                    continue;
                }
                stream.EnsureLookAhead();
            }
            stream.SkipUntilPeekedTypeIs(&[kSemicolonToken]);
            if !stream.UncheckedAtEnd() {
                stream.UncheckedConsume();
            }
        }
        if let Some(children) = children {
            self.EmitDeclarationsRuleIfNeeded(
                rule_type,
                nesting,
                parent.as_deref(),
                declarations_start,
                children,
            );
        }
    }
    // cpp: css_parser_impl.cc:3285-3331
    pub fn ConsumeRuleListOrNestedDeclarationList<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
        children: &mut Vec<StyleRuleBaseRef>,
    ) {
        if matches!(
            nesting,
            CSSNestingType::kNesting | CSSNestingType::kFunction | CSSNestingType::kMixin
        ) {
            let rule = match nesting {
                CSSNestingType::kFunction => RuleType::kFunction,
                CSSNestingType::kMixin => RuleType::kMixin,
                _ => RuleType::kStyle,
            };
            self.ConsumeBlockContents(
                stream,
                rule,
                nesting,
                parent,
                Some(0),
                Some(children),
                false,
            );
        } else {
            self.ConsumeRuleList(stream, kRegularRules, false, nesting, parent, |rule, _| {
                children.push(rule)
            });
        }
    }
    // cpp: css_parser_impl.cc:3378-3409
    pub fn ConsumeNestedRule<T: TokenStreamTokenizer>(
        &mut self,
        id: Option<CSSAtRuleID>,
        parent_type: RuleType,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
        invalid: &mut bool,
    ) -> Option<StyleRuleBaseRef> {
        let outer = std::mem::take(&mut self.parsed_properties_);
        let old_nested = self.in_nested_style_rule_;
        self.in_nested_style_rule_ = old_nested || parent_type == RuleType::kStyle;
        let child = if let Some(id) = id {
            Self::DispatchAtRuleContents(
                self,
                id,
                stream,
                AllowedNestedRules(parent_type, self.in_nested_style_rule_, self.in_mixin_),
                nesting,
                parent,
            )
        } else {
            self.ConsumeStyleRule(stream, nesting, parent, true, invalid)
                .map(|rule| self.ShareRule(StyleRuleBase::Style(rule)))
        };
        self.parsed_properties_ = outer;
        self.in_nested_style_rule_ = old_nested;
        if child.is_some()
            && !matches!(
                parent_type,
                RuleType::kPage | RuleType::kScope | RuleType::kFunction
            )
        {
            self.context_
                .unwrap()
                .CountWebFeature(CSSParserImpl::CSSNestingFeature());
        }
        child
    }
    fn ObserveRuleHeaderAndBody(&mut self, rule_type: RuleType, start: u32, end: u32, body: u32) {
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleHeader(rule_type, start);
            observer.EndRuleHeader(end);
            observer.StartRuleBody(body);
        }
    }
    fn EndObservedRuleBody(&mut self, offset: u32) {
        if let Some(observer) = &mut self.observer_ {
            observer.EndRuleBody(offset);
        }
    }
    fn TakePropertySet(&mut self, mode: CSSParserMode) -> PropertySetRef {
        let document = self.context_.unwrap().GetDocument();
        CreateCSSPropertyValueSetIn(&mut self.parsed_properties_, mode, document.as_ref(), &self.allocator)
    }

    // cpp: css_parser_impl.cc:874-986
    pub fn ConsumeAtRuleContents<T: TokenStreamTokenizer>(
        &mut self,
        id: CSSAtRuleID,
        stream: &mut CSSParserTokenStream<'_, T>,
        allowed: AllowedRules,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        if !allowed.Has(id) {
            self.ConsumeErroneousAtRule(stream, id);
            return None;
        }
        let context = self.context_.expect("at-rule parsing requires a context");
        if id != CSSAtRuleID::kCSSAtRuleInvalid && context.IsUseCounterRecordingEnabled() {
            CSSParserImpl::CountAtRule(context, id);
        }
        stream.EnsureLookAhead();
        use CSSAtRuleID::*;
        match id {
            kCSSAtRuleMedia => return self.ConsumeMediaRule(stream, nesting, parent),
            kCSSAtRuleSupports => return self.ConsumeSupportsRule(stream, nesting, parent),
            kCSSAtRuleStartingStyle => {
                return self.ConsumeStartingStyleRule(stream, nesting, parent);
            }
            kCSSAtRuleFontFace => return self.ConsumeFontFaceRule(stream),
            kCSSAtRuleFontFeatureValues => return self.ConsumeFontFeatureValuesRule(stream),
            kCSSAtRuleWebkitKeyframes => return self.ConsumeKeyframesRule(true, stream),
            kCSSAtRuleKeyframes => return self.ConsumeKeyframesRule(false, stream),
            kCSSAtRulePage => return self.ConsumePageRule(stream),
            kCSSAtRuleCharset => return self.ConsumeCharsetRule(stream),
            kCSSAtRuleImport => {
                let mut modifiers = CSSParserImpl::NewUrlRequestModifiers();
                let uri = ConsumeStringOrURI(stream, context, Some(&mut modifiers));
                stream.EnsureLookAhead();
                return self.ConsumeImportRule(uri, stream, &modifiers);
            }
            kCSSAtRuleNamespace => return self.ConsumeNamespaceRule(stream),
            kCSSAtRuleStylistic
            | kCSSAtRuleStyleset
            | kCSSAtRuleCharacterVariant
            | kCSSAtRuleSwash
            | kCSSAtRuleOrnaments
            | kCSSAtRuleAnnotation => {
                return self.ConsumeFontFeatureRule(id, stream).map(|rule| {
                    self.ShareRule(StyleRuleBase::FontFeature(Rc::new(rule)))
                });
            }
            kCSSAtRuleTopLeftCorner
            | kCSSAtRuleTopLeft
            | kCSSAtRuleTopCenter
            | kCSSAtRuleTopRight
            | kCSSAtRuleTopRightCorner
            | kCSSAtRuleBottomLeftCorner
            | kCSSAtRuleBottomLeft
            | kCSSAtRuleBottomCenter
            | kCSSAtRuleBottomRight
            | kCSSAtRuleBottomRightCorner
            | kCSSAtRuleLeftTop
            | kCSSAtRuleLeftMiddle
            | kCSSAtRuleLeftBottom
            | kCSSAtRuleRightTop
            | kCSSAtRuleRightMiddle
            | kCSSAtRuleRightBottom => return self.ConsumePageMarginRule(id, stream),
            kCSSAtRuleInvalid | kCount => {
                self.ConsumeErroneousAtRule(stream, id);
                return None;
            }
            kCSSAtRuleViewTransition => return self.ConsumeViewTransitionRule(stream),
            kCSSAtRuleContainer => return self.ConsumeContainerRule(stream, nesting, parent),
            kCSSAtRuleFontPaletteValues => return self.ConsumeFontPaletteValuesRule(stream),
            kCSSAtRuleLayer => return self.ConsumeLayerRule(stream, nesting, parent),
            kCSSAtRuleProperty => return self.ConsumePropertyRule(stream),
            kCSSAtRuleLocation => return self.ConsumeLocationRule(stream),
            kCSSAtRuleNavigation => return self.ConsumeNavigationRule(stream, nesting, parent),
            kCSSAtRuleScope => return self.ConsumeScopeRule(stream, nesting, parent),
            kCSSAtRuleCounterStyle => return self.ConsumeCounterStyleRule(stream),
            kCSSAtRuleFunction => return self.ConsumeFunctionRule(stream),
            kCSSAtRuleMixin => return self.ConsumeMixinRule(stream),
            kCSSAtRuleApplyMixin => return self.ConsumeApplyMixinRule(stream),
            kCSSAtRuleContents => return self.ConsumeContentsRule(stream),
            kCSSAtRuleResult => return self.ConsumeResultRule(stream),
            kCSSAtRulePrivate => return self.ConsumePrivateRule(stream),
            kCSSAtRulePositionTry => return self.ConsumePositionTryRule(stream),
            kCSSAtRuleCustomMedia => return self.ConsumeCustomMediaRule(stream),
        }
    }

    // cpp: css_parser_impl.cc:988-1038
    pub fn ConsumeQualifiedRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        allowed: AllowedRules,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        use crate::style_rule::StyleRuleBase;
        if allowed.Has(QualifiedRuleType::kStyle) {
            let mut invalid_rule_error = false;
            return self
                .ConsumeStyleRule(stream, nesting, parent, false, &mut invalid_rule_error)
                .map(|rule| self.ShareRule(StyleRuleBase::Style(rule)));
        }
        if CSS_REGISTRY.Contains(CSSModule::Animations) && allowed.Has(QualifiedRuleType::kKeyframe) {
            stream.EnsureLookAhead();
            let start = stream.LookAheadOffset();
            let mut keys = Self::ConsumeKeyframeKeyList(self.context_, stream);
            stream.ConsumeWhitespace();
            let prelude = RangeOffset::new(start, stream.LookAheadOffset());
            if stream.Peek().GetType() != kLeftBraceToken {
                keys = None;
                stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken]);
            }
            if stream.AtEnd() {
                return None;
            }
            let mut guard = BlockGuard::new(stream);
            return self.ConsumeKeyframeStyleRule(keys, prelude, &mut guard);
        }
        stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken]);
        if stream.Peek().GetType() == kLeftBraceToken {
            let _guard = BlockGuard::new(stream);
        }
        None
    }

    // cpp: css_parser_impl.cc:1040-1070
    pub fn ConsumePageMarginRule<T: TokenStreamTokenizer>(
        &mut self,
        id: CSSAtRuleID,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, id) {
            return None;
        }
        let end = stream.LookAheadOffset();
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kPageMargin, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kPageMargin,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(self.GetMode());
        Some(self.ShareRule(StyleRuleBase::PageMargin(
            crate::style_rule::StyleRulePageMargin::new(
                id,
                CSSPropertyValueSetRuleHandle::FromImmutable(properties),
            ),
        )))
    }

    // cpp: css_parser_impl.cc:1072-1087. Preserve the source's AtEnd test
    // before consuming the string (do not silently reinterpret @charset).
    pub fn ConsumeCharsetRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if stream.Peek().GetType() != kStringToken || !stream.AtEnd() {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleCharset);
            return None;
        }
        stream.ConsumeIncludingWhitespace();
        if !self.ConsumeEndOfPreludeForAtRuleWithoutBlock(stream, CSSAtRuleID::kCSSAtRuleCharset) {
            return None;
        }
        Some(self.ShareRule(StyleRuleBase::Charset(
            crate::style_rule::StyleRuleCharset::new(),
        )))
    }

    // cpp: css_parser_impl.cc:1089-1206
    pub fn ConsumeImportRule<T: TokenStreamTokenizer>(
        &mut self,
        uri: AtomicString,
        stream: &mut CSSParserTokenStream<'_, T>,
        modifiers: &CSSUrlRequestModifiers,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        if uri.IsNull() {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleImport);
            return None;
        }
        let layer = ConsumeImportLayer(stream);
        let context = self.context_.unwrap();
        if !layer.is_empty() {
            context.CountWebFeature(CSSParserImpl::CascadeLayersFeature());
        }
        stream.ConsumeWhitespace();
        let mut supports = StringView::default();
        let mut supported = SupportsResult::kSupported;
        if CSSParserImpl::CSSSupportsForImportRulesEnabled()
            && stream.Peek().GetType() == kFunctionToken
            && stream.Peek().FunctionId() == Some(CSSValueID::kSupports)
        {
            {
                let mut guard = BlockGuard::new(stream);
                guard.ConsumeWhitespace();
                let supports_start = guard.Offset();
                let save = guard.Save();
                if guard.Peek().GetType() == kIdentToken
                    && self.ConsumeSupportsDeclaration(&mut guard)
                {
                    supported = SupportsResult::kSupported;
                } else {
                    guard.Restore(save);
                    supported = CSSParserImpl::ConsumeSupportsCondition(self, &mut guard);
                }
                supports = guard.StringRangeAt(supports_start, guard.Offset() - supports_start);
            }
            if supported == SupportsResult::kParseFailure {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleImport);
                return None;
            }
        }
        stream.ConsumeWhitespace();
        let mut scope = None;
        if CSSParserImpl::CSSScopeImportEnabled() && stream.Peek().FunctionId() == Some(CSSValueID::kScope) {
            let mut guard = RestoringBlockGuard::new(stream);
            guard.ConsumeWhitespace();
            scope = CSSParserImpl::ConsumeStyleScope(self, &mut guard);
            if !guard.Release() {
                scope = None;
            }
        }
        stream.ConsumeWhitespace();
        let media_start = stream.Offset();
        stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken, kSemicolonToken]);
        let end = stream.LookAheadOffset();
        let media_text = stream
            .StringRangeAt(media_start, end - media_start)
            .ToString();
        let media = CSSParserImpl::ParseMediaQuerySetString(media_text, context);
        if !self.ConsumeEndOfPreludeForAtRuleWithoutBlock(stream, CSSAtRuleID::kCSSAtRuleImport) {
            return None;
        }
        self.ObserveRuleHeaderAndBody(RuleType::kImport, start, end, end);
        self.EndObservedRuleBody(end);
        Some(self.ShareRule(StyleRuleBase::Import(
            CSSParserImpl::NewImportRule(
                uri,
                layer,
                scope,
                supported == SupportsResult::kSupported,
                supports.ToString(),
                media,
                context.IsOriginClean(),
                modifiers,
            ),
        )))
    }

    // cpp: css_parser_impl.cc:1208-1229
    pub fn ConsumeNamespaceRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let mut prefix = AtomicString::default();
        if stream.Peek().GetType() == kIdentToken {
            prefix = AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
        }
        let uri = ConsumeStringOrURI(stream, self.context_.unwrap(), None);
        if uri.IsNull() {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleNamespace);
            return None;
        }
        if !self.ConsumeEndOfPreludeForAtRuleWithoutBlock(stream, CSSAtRuleID::kCSSAtRuleNamespace)
        {
            return None;
        }
        Some(self.ShareRule(StyleRuleBase::Namespace(
            CSSParserImpl::NewNamespaceRule(prefix, uri),
        )))
    }

    // cpp: css_parser_impl.cc:1274-1322
    pub fn CreateDeclarationsRule(
        &mut self,
        nesting: CSSNestingType,
        selectors: Option<&[CSSSelector]>,
        start: usize,
    ) -> StyleRuleBaseRef {
        let mut declarations = self.parsed_properties_[start..].to_vec();
        let context = self.context_.unwrap();
        use crate::style_rule::{StyleRule, StyleRuleBase};
        let selectors = match nesting {
            CSSNestingType::kNone => unreachable!("nested declarations require a nesting type"),
            CSSNestingType::kNesting => CSSSelectorList::CopyFromSelectors(selectors),
            CSSNestingType::kScope => WhereScopeSelector(),
            CSSNestingType::kFunction | CSSNestingType::kMixin => {
                let document = context.GetDocument();
                return self.ShareRule(StyleRuleBase::FunctionDeclarations(
                    CSSParserImpl::NewFunctionDeclarationsRule(CreateCSSPropertyValueSetIn(
                        &mut declarations,
                        CSSParserMode::kCSSFunctionDescriptorsMode,
                        document.as_ref(),
                        &self.allocator,
                    )),
                ));
            }
        };
        let document = context.GetDocument();
        let properties = CreateCSSPropertyValueSetIn(
            &mut declarations,
            context.Mode(),
            document.as_ref(),
            &self.allocator,
        );
        let list = CSSSelectorList::FromSelectorsIn(selectors, &self.allocator);
        self.ShareRule(StyleRuleBase::NestedDeclarations(
            CSSParserImpl::NewNestedDeclarationsRule(
                nesting,
                StyleRule::Create(
                    list,
                    CSSPropertyValueSetRuleHandle::FromImmutable(properties),
                    None,
                ),
            ),
        ))
    }

    // cpp: css_parser_impl.cc:1324-1363
    pub fn EmitDeclarationsRuleIfNeeded(
        &mut self,
        rule_type: RuleType,
        nesting: CSSNestingType,
        parent: Option<&StyleRule>,
        start: Option<usize>,
        children: &mut Vec<StyleRuleBaseRef>,
    ) {
        if rule_type == RuleType::kPage {
            return;
        }
        let Some(start) = start else {
            return;
        };
        // css_parser_impl.cc:1338-1345 emits empty rules only for an
        // inspector-only parse (`emit_empty_rule = observer_`); the styles the
        // page sees come from the observer-less ParseStyleSheet, which never
        // creates them. Rechrom's SourceObserver rides along the one page
        // parse (ParseStyleSheetWithContext) to record source ranges, so the
        // page-visible rule list follows the observer-less branch: no empty
        // CSSNestedDeclarations in cssRules or in the RuleSet.
        let emit_empty_rule = false;
        if start >= self.parsed_properties_.len() && !emit_empty_rule {
            return;
        }
        let selectors = parent.map(|rule| rule.Selectors().CopySelectors());
        children.push(self.CreateDeclarationsRule(nesting, selectors.as_deref(), start));
        if let Some(observer) = &mut self.observer_ {
            observer.ObserveNestedDeclarations(children.len() - 1);
        }
        self.parsed_properties_.truncate(start);
    }

    // cpp: css_parser_impl.cc:1365-1439
    pub fn ConsumeMediaRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        let save = stream.Save();
        let start = stream.LookAheadOffset();
        stream.SkipUntilPeekedTypeIs(&[kLeftBraceToken, kSemicolonToken]);
        let end = stream.LookAheadOffset();
        let text = stream.StringRangeAt(start, end - start).ToString();
        let media = match self
            .media_query_cache_
            .get(&text)
            .and_then(|edge| CSSParserImpl::CachedMediaQuery(*edge))
        {
            Some(media) => media,
            None => {
                stream.Restore(save);
                let mut brace_boundary = Boundary::new(stream, kLeftBraceToken);
                let mut semicolon_boundary = Boundary::new(&mut brace_boundary, kSemicolonToken);
                CSSParserImpl::ParseMediaQuerySet(&mut semicolon_boundary, self.context_.unwrap())
            }
        };
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleMedia) {
            return None;
        }
        self.media_query_cache_
            .insert(text, CSSParserImpl::MediaQueryCacheEdge(&media));
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kMedia, start, end, guard.Offset());
        if let Some(sheet) = self.style_sheet_.as_deref() {
            CSSParserImpl::SetHasMediaQueries(sheet);
        }
        let mut rules = Vec::new();
        self.ConsumeRuleListOrNestedDeclarationList(&mut guard, nesting, parent, &mut rules);
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::Media(
            crate::style_rule::StyleRuleMedia::new(Some(media), rules),
        )))
    }

    // cpp: css_parser_impl.cc:1441-1485
    pub fn ConsumeSupportsRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let supported = CSSParserImpl::ConsumeSupportsCondition(self, stream);
        if supported == SupportsResult::kParseFailure {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleSupports);
            return None;
        }
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleSupports) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kSupports, start, end, guard.Offset());
        let text = SimplifyWhiteSpace(guard.StringRangeAt(start, end - start), &self.allocator);
        let mut rules = Vec::new();
        self.ConsumeRuleListOrNestedDeclarationList(&mut guard, nesting, parent, &mut rules);
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::Supports(
            crate::style_rule::StyleRuleSupports::new(
                text,
                supported == SupportsResult::kSupported,
                rules,
            ),
        )))
    }

    // cpp: css_parser_impl.cc:1487-1517
    pub fn ConsumeStartingStyleRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Animations) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleStartingStyle);
            return None;
        }
        let start = stream.LookAheadOffset();
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleStartingStyle)
        {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kStartingStyle, start, end, guard.Offset());
        let mut rules = Vec::new();
        self.ConsumeRuleListOrNestedDeclarationList(&mut guard, nesting, parent, &mut rules);
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::StartingStyle(
            crate::style_rule::StyleRuleStartingStyle::new(rules),
        )))
    }

    // cpp: css_parser_impl.cc:1519-1553
    pub fn ConsumeFontFaceRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Fonts) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFontFace);
            return None;
        }
        let start = stream.LookAheadOffset();
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleFontFace) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kFontFace, start, end, guard.Offset());
        if let Some(sheet) = self.style_sheet_.as_deref() {
            CSSParserImpl::SetHasFontFaceRule(sheet);
        }
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kFontFace,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(CSSParserMode::kCSSFontFaceRuleMode);
        Some(self.ShareRule(StyleRuleBase::FontFace(
            crate::style_rule::StyleRuleFontFace::new(
                CSSPropertyValueSetRuleHandle::FromImmutable(properties),
            ),
        )))
    }

    // cpp: css_parser_impl.cc:1555-1606
    pub fn ConsumeKeyframesRule<T: TokenStreamTokenizer>(
        &mut self,
        prefixed: bool,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Animations) {
            let id = if prefixed {
                CSSAtRuleID::kCSSAtRuleWebkitKeyframes
            } else {
                CSSAtRuleID::kCSSAtRuleKeyframes
            };
            self.ConsumeErroneousAtRule(stream, id);
            return None;
        }
        let start = stream.LookAheadOffset();
        let token = stream.Peek();
        let name = if token.GetType() == kIdentToken
            && IsValidIdentAnimationName(&token.Value(), CSSParserImpl::CSSRevertRuleEnabled())
        {
            token.Value().ToString()
        } else if token.GetType() == kStringToken && token.Value().length() != 0 {
            self.context_
                .unwrap()
                .CountWebFeature(CSSParserImpl::QuotedKeyframesFeature());
            token.Value().ToString()
        } else {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleKeyframes);
            return None;
        };
        stream.ConsumeIncludingWhitespace();
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleKeyframes) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kKeyframes, start, end, guard.Offset());
        let mut keys = Vec::new();
        self.ConsumeRuleList(
            &mut guard,
            kKeyframeRules,
            false,
            CSSNestingType::kNone,
            None,
            |rule, _| match rule.as_ref() {
                crate::style_rule::StyleRuleBase::Keyframe(key) => keys.push(Rc::clone(key)),
                _ => unreachable!("keyframe-only rule list produced a different rule class"),
            },
        );
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::Keyframes(
            CSSParserImpl::NewKeyframesRule(name, prefixed, keys),
        )))
    }

    // cpp: css_parser_impl.cc:1608-1696
    pub fn ConsumeFontFeatureRuleBlock<T: TokenStreamTokenizer>(
        &mut self,
        feature: crate::style_rule_font_feature_values::FontFeatureType,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<crate::style_rule_font_feature_values::StyleRuleFontFeature> {
        use crate::style_rule_font_feature_values::{FontFeatureType as F, StyleRuleFontFeature};
        let maximum = match feature {
            F::kCharacterVariant => 2,
            F::kStyleset => usize::MAX,
            _ => 1,
        };
        let mut rule = StyleRuleFontFeature::new(feature);
        while !stream.AtEnd() {
            let start = stream.Offset();
            if stream.Peek().GetType() != kIdentToken {
                return None;
            }
            let alias =
                AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
            if stream.Peek().GetType() != kColonToken {
                return None;
            }
            stream.UncheckedConsume();
            stream.ConsumeWhitespace();
            let mut values = Vec::new();
            stream.ConsumeWhitespace();
            loop {
                if values.len() == maximum {
                    return None;
                }
                values.push(CSSParserImpl::ConsumeNonNegativeIntegerOrNumberCalc(
                    stream,
                    self.context_.unwrap(),
                )?);
                if stream.Peek().GetType() == kSemicolonToken || stream.AtEnd() {
                    break;
                }
            }
            if !stream.AtEnd() {
                stream.ConsumeIncludingWhitespace();
            }
            if values.is_empty() {
                return None;
            }
            let mut numbers = Vec::with_capacity(values.len());
            for value in values {
                let number = CSSParserImpl::PrimitiveNumberValueIfKnown(&value)?;
                // ClampTo<int> followed by Vector<uint32_t>'s conversion.
                numbers.push(number.clamp(i32::MIN as f64, i32::MAX as f64) as i32 as u32);
            }
            if let Some(observer) = &mut self.observer_ {
                observer.ObserveProperty(start, stream.LookAheadOffset(), false, true);
            }
            if stream.Peek().GetType() == kSemicolonToken {
                stream.UncheckedConsume();
            }
            stream.ConsumeWhitespace();
            rule.UpdateAlias(alias, numbers);
        }
        Some(rule)
    }

    // cpp: css_parser_impl.cc:1698-1736
    pub fn ConsumeFontFeatureRule<T: TokenStreamTokenizer>(
        &mut self,
        id: CSSAtRuleID,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<crate::style_rule_font_feature_values::StyleRuleFontFeature> {
        if !CSS_REGISTRY.Contains(CSSModule::Fonts) {
            self.ConsumeErroneousAtRule(stream, id);
            return None;
        }
        let start = stream.LookAheadOffset();
        let feature = ToStyleRuleFontFeatureType(id)?;
        stream.ConsumeWhitespace();
        let end = stream.LookAheadOffset();
        if stream.Peek().GetType() != kLeftBraceToken {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleHeader(RuleType::kFontFeature, start);
            observer.ObserveFontFeatureType(feature);
            observer.EndRuleHeader(end);
            observer.StartRuleBody(guard.Offset());
        }
        guard.ConsumeWhitespace();
        let rule = self.ConsumeFontFeatureRuleBlock(feature, &mut guard);
        if let Some(observer) = &mut self.observer_ {
            observer.EndRuleBody(guard.Offset());
            if rule.is_none() {
                observer.ObserveErroneousAtRule(start, id);
            }
        }
        rule
    }

    // cpp: css_parser_impl.cc:1738-1842
    pub fn ConsumeFontFeatureValuesRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Fonts) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFontFeatureValues);
            return None;
        }
        use crate::style_rule_font_feature_values::{
            FontFeatureAliases, FontFeatureType as F, StyleRuleFontFeatureValues,
        };
        let start = stream.LookAheadOffset();
        let list = CSSParserImpl::ConsumeFontFamily(stream, self.context_.unwrap());
        let list = match list {
            Some(list) if !list.is_empty() => list,
            _ => {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFontFeatureValues);
                return None;
            }
        };
        let mut families = Vec::with_capacity(list.len());
        for value in list {
            if let CSSValuePayload::kFontFamilyClass(value) = value.Payload() {
                families.push(CSSParserImpl::FontFamilyValue(value));
            } else {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFontFeatureValues);
                return None;
            }
        }
        let end = stream.LookAheadOffset();
        if !self
            .ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleFontFeatureValues)
        {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kFontFeatureValues, start, end, guard.Offset());
        let mut aliases: [FontFeatureAliases; 6] =
            std::array::from_fn(|_| FontFeatureAliases::new());
        let mut features = Vec::new();
        let mut had_valid_rules = false;
        let first_valid = self.ConsumeRuleList(
            &mut guard,
            kFontFeatureRules,
            false,
            CSSNestingType::kNone,
            None,
            |rule, _| {
                had_valid_rules = true;
                match rule.as_ref() {
                    crate::style_rule::StyleRuleBase::FontFeature(feature) => {
                        features.push(Rc::clone(feature))
                    }
                    _ => unreachable!("font-feature-only list produced a different rule class"),
                }
            },
        );
        if first_valid || had_valid_rules {
            for rule in features {
                let index = match rule.GetFeatureType() {
                    F::kStylistic => 0,
                    F::kStyleset => 1,
                    F::kCharacterVariant => 2,
                    F::kSwash => 3,
                    F::kOrnaments => 4,
                    F::kAnnotation => 5,
                };
                rule.OverrideAliasesIn(&mut aliases[index]);
            }
        }
        let [stylistic, styleset, variant, swash, ornaments, annotation] = aliases;
        let rule = StyleRuleFontFeatureValues::new(
            families, stylistic, styleset, variant, swash, ornaments, annotation,
        );
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(
            StyleRuleBase::FontFeatureValues(Rc::new(rule)),
        ))
    }

    // cpp: css_parser_impl.cc:1845-1884
    pub fn ConsumePageRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let selectors = Self::ParsePageSelector(
            stream,
            self.style_sheet_.as_deref_mut(),
            self.context_.unwrap(),
        );
        let selectors = match selectors {
            Some(selectors) if selectors.IsValid() => selectors,
            _ => {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRulePage);
                return None;
            }
        };
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRulePage) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kPage, start, end, guard.Offset());
        let mut children = Vec::new();
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kPage,
            CSSNestingType::kNone,
            None,
            None,
            Some(&mut children),
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(self.GetMode());
        Some(self.ShareRule(StyleRuleBase::Page(
            crate::style_rule::StyleRulePage::new(
                selectors,
                CSSPropertyValueSetRuleHandle::FromImmutable(properties),
                children,
            ),
        )))
    }

    // cpp: css_parser_impl.cc:1886-1965
    pub fn ConsumePropertyRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::PropertyRules) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleProperty);
            return None;
        }
        let start = stream.LookAheadOffset();
        if !IsValidVariableNameToken(stream.Peek()) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleProperty);
            return None;
        }
        let name = stream.ConsumeIncludingWhitespace().Value().ToString();
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleProperty) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kProperty, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kProperty,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let rule = crate::style_rule::StyleRuleProperty::new(
            name,
            CSSPropertyValueSetRuleHandle::FromImmutable(
                self.TakePropertySet(CSSParserMode::kCSSPropertyRuleMode),
            ),
        );
        let syntax = CSSParserImpl::PropertyRegistrationConvertSyntax(rule.GetSyntax().as_deref());
        let inherits = CSSParserImpl::PropertyRegistrationConvertInherits(rule.Inherits().as_deref());
        let initial = syntax.as_ref().and_then(|syntax| {
            CSSParserImpl::PropertyRegistrationConvertInitial(
                rule.GetInitialValue().as_deref(),
                syntax,
                self.context_.unwrap(),
                rule.GetName(),
            )
        });
        let invalid = syntax.is_none() || inherits.is_none() || initial.is_none();
        if invalid {
            if let Some(observer) = &mut self.observer_ {
                let mut failed = Vec::new();
                if syntax.is_none() {
                    failed.push(CSSPropertyID::kSyntax);
                }
                if inherits.is_none() {
                    failed.push(CSSPropertyID::kInherits);
                }
                if initial.is_none() && syntax.is_some() {
                    failed.push(CSSPropertyID::kInitialValue);
                }
                observer.ObserveErroneousAtRuleWithProperties(
                    start,
                    CSSAtRuleID::kCSSAtRuleProperty,
                    &failed,
                );
            }
            return None;
        }
        Some(self.ShareRule(StyleRuleBase::Property(rule)))
    }

    // cpp: css_parser_impl.cc:2016-2050
    pub fn ConsumeNavigationRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let query = match CSSParserImpl::ParseNavigationQuery(stream) {
            Some(query) => query,
            None => {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleNavigation);
                return None;
            }
        };
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleNavigation) {
            return None;
        }
        let end = stream.LookAheadOffset();
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kNavigation, start, end, guard.Offset());
        let mut rules = Vec::new();
        self.ConsumeRuleListOrNestedDeclarationList(&mut guard, nesting, parent, &mut rules);
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::Navigation(
            crate::style_rule::StyleRuleNavigation::new(query, rules),
        )))
    }

    // cpp: css_parser_impl.cc:2137-2176
    pub fn ConsumeScopeRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let scope = CSSParserImpl::ConsumeStyleScopeForRule(self, stream, nesting, parent);
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleScope) {
            return None;
        }
        let mut scope = scope.unwrap_or_else(CSSParserImpl::CreateImplicitStyleScope);
        // Source records the body start before entering the BlockGuard here.
        self.ObserveRuleHeaderAndBody(RuleType::kScope, start, end, stream.Offset());
        let mut guard = BlockGuard::new(stream);
        let mut rules = Vec::new();
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kScope,
            CSSNestingType::kScope,
            CSSParserImpl::ScopeRuleForNesting(&mut scope),
            Some(0),
            Some(&mut rules),
            false,
        );
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::Scope(
            crate::style_rule::StyleRuleScope::new(scope, rules),
        )))
    }

    // cpp: css_parser_impl.cc:2210-2252
    pub fn ConsumeContainerRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleContainer);
            return None;
        }
        let start = stream.LookAheadOffset();
        let queries = match CSSParserImpl::ParseContainerQuerySet(stream, self.context_.unwrap()) {
            Some(queries) => queries,
            None => {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleContainer);
                return None;
            }
        };
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleContainer) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kContainer, start, end, guard.Offset());
        let mut rules = Vec::new();
        self.ConsumeRuleListOrNestedDeclarationList(&mut guard, nesting, parent, &mut rules);
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::Container(
            crate::style_rule::StyleRuleContainer::new(queries, rules),
        )))
    }

    // cpp: css_parser_impl.cc:2254-2348
    pub fn ConsumeLayerRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
        nesting: CSSNestingType,
        parent: Option<StyleRuleRef>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let mut names = Vec::new();
        while !stream.AtEnd()
            && stream.Peek().GetType() != kLeftBraceToken
            && stream.Peek().GetType() != kSemicolonToken
        {
            if !names.is_empty() {
                if stream.Peek().GetType() != kCommaToken {
                    self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleLayer);
                    return None;
                }
                stream.ConsumeIncludingWhitespace();
            }
            let name = ConsumeCascadeLayerName(stream);
            if name.is_empty() {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleLayer);
                return None;
            }
            names.push(name);
        }
        if stream.AtEnd() || stream.Peek().GetType() == kSemicolonToken {
            if names.is_empty() || nesting == CSSNestingType::kNesting {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleLayer);
                return None;
            }
            let end = stream.LookAheadOffset();
            if !self.ConsumeEndOfPreludeForAtRuleWithoutBlock(stream, CSSAtRuleID::kCSSAtRuleLayer)
            {
                return None;
            }
            self.ObserveRuleHeaderAndBody(RuleType::kLayerStatement, start, end, end);
            self.EndObservedRuleBody(end);
            return Some(self.ShareRule(StyleRuleBase::LayerStatement(
                crate::style_rule::StyleRuleLayerStatement::new(names),
            )));
        }
        let name = if names.is_empty() {
            vec![AtomicString::from_str("")]
        } else if names.len() > 1 {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleLayer);
            return None;
        } else {
            names.pop().unwrap()
        };
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleLayer) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kLayerBlock, start, end, guard.Offset());
        let mut rules = Vec::new();
        self.ConsumeRuleListOrNestedDeclarationList(&mut guard, nesting, parent, &mut rules);
        self.EndObservedRuleBody(guard.Offset());
        Some(self.ShareRule(StyleRuleBase::LayerBlock(
            crate::style_rule::StyleRuleLayerBlock::new(name, rules),
        )))
    }

    // cpp: css_parser_impl.cc:2401-2416
    fn ConsumeFunctionType<T: TokenStreamTokenizer>(
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<ParserSyntax> {
        if stream.Peek().FunctionId() == Some(CSSValueID::kType) {
            let parsed = {
                let mut guard = RestoringBlockGuard::new(stream);
                guard.ConsumeWhitespace();
                let syntax = CSSParserImpl::ConsumeSyntaxDefinition(&mut guard);
                if syntax.is_some() && guard.Release() {
                    syntax
                } else {
                    None
                }
            };
            if parsed.is_some() {
                stream.ConsumeWhitespace();
                return parsed;
            }
        }
        CSSParserImpl::ConsumeSyntaxComponent(stream)
    }

    // cpp: css_parser_impl.cc:2418-2484
    pub fn ConsumeFunctionRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Functions) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFunction);
            return None;
        }
        let start = stream.LookAheadOffset();
        if stream.Peek().GetType() != kFunctionToken {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFunction);
            return None;
        }
        let name = AtomicString::from_utf16(stream.Peek().Value().Span16());
        let parameters = {
            let mut guard = BlockGuard::new(stream);
            guard.ConsumeWhitespace();
            self.ConsumeFunctionParameters(&mut guard)
        };
        let parameters = match parameters {
            Some(parameters) => parameters,
            None => {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFunction);
                return None;
            }
        };
        stream.ConsumeWhitespace();
        let return_type = if stream.Peek().Id() == CSSValueID::kReturns {
            stream.ConsumeIncludingWhitespace();
            match Self::ConsumeFunctionType(stream) {
                Some(syntax) => syntax,
                None => {
                    self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFunction);
                    return None;
                }
            }
        } else {
            CSSParserImpl::CreateUniversalSyntax()
        };
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleFunction) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kFunction, start, end, guard.Offset());
        let mut rules = Vec::new();
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kFunction,
            CSSNestingType::kFunction,
            None,
            Some(0),
            Some(&mut rules),
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        Some(self.ShareRule(StyleRuleBase::Function(
            crate::style_rule::StyleRuleFunction::new(name, parameters, rules, return_type),
        )))
    }

    // cpp: css_parser_impl.cc:2486-2556. The closure reproduces the arena scope
    // guard, including every prelude failure after the nested-style early exit.
    pub fn ConsumeMixinRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Mixins) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleMixin);
            return None;
        }
        let start = stream.LookAheadOffset();
        if self.in_nested_style_rule_ {
            return None;
        }
        let result = (|| {
            if stream.Peek().GetType() != kIdentToken && stream.Peek().GetType() != kFunctionToken {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleMixin);
                return None;
            }
            if !StartsWithAscii(&stream.Peek().Value(), b"--") {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleMixin);
                return None;
            }
            let name = AtomicString::from_utf16(stream.Peek().Value().Span16());
            let parameters = if stream.Peek().GetType() == kIdentToken {
                stream.ConsumeIncludingWhitespace();
                Some(Vec::new())
            } else {
                let mut guard = BlockGuard::new(stream);
                guard.ConsumeWhitespace();
                self.ConsumeFunctionParameters(&mut guard)
            };
            let parameters = match parameters {
                Some(parameters) => parameters,
                None => {
                    self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleMixin);
                    return None;
                }
            };
            stream.ConsumeWhitespace();
            if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleMixin) {
                return None;
            }
            let end = stream.LookAheadOffset();
            self.ObserveRuleHeaderAndBody(RuleType::kMixin, start, end, stream.Offset());
            let mut guard = BlockGuard::new(stream);
            let mut rules = Vec::new();
            self.ConsumeBlockContents(
                &mut guard,
                RuleType::kMixin,
                CSSNestingType::kMixin,
                None,
                Some(0),
                Some(&mut rules),
                false,
            );
            self.EndObservedRuleBody(guard.LookAheadOffset());
            Some(self.ShareRule(StyleRuleBase::Mixin(
                crate::style_rule::StyleRuleMixin::new(name, parameters, rules),
            )))
        })();
        self.arena_.clear();
        result
    }

    // cpp: css_parser_impl.cc:2558-2594
    pub fn ConsumeResultRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Mixins) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleResult);
            return None;
        }
        let start = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleResult) {
            return None;
        }
        stream.EnsureLookAhead();
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleHeader(RuleType::kResult, start);
            observer.EndRuleHeader(stream.LookAheadOffset());
        }
        let old_in_mixin = std::mem::replace(&mut self.in_mixin_, true);
        let parent = self.ConsumeDeclarationListForMixins(stream);
        self.in_mixin_ = old_in_mixin;
        let rules = parent.TakeChildRules();
        Some(self.ShareRule(StyleRuleBase::Result(
            crate::style_rule::StyleRuleResult::new(rules),
        )))
    }

    // cpp: css_parser_impl.cc:2599-2653
    fn ConsumePrivateVariable<T: TokenStreamTokenizer>(
        &self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<
        Rc<crate::parsed_style_sheet::Unavailable>,
    > {
        let mut stream = Boundary::new(stream, kSemicolonToken);
        if !IsValidVariableNameToken(stream.Peek()) {
            return None;
        }
        let name = AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
        let syntax = Self::ConsumeFunctionType(&mut stream);
        let default = if stream.Peek().GetType() == kColonToken {
            stream.ConsumeIncludingWhitespace();
            Some(CSSParserImpl::ConsumeUnparsedDeclaration(
                &mut stream,
                self.context_.unwrap(),
                false,
            )?)
        } else {
            None
        };
        let syntax = syntax.unwrap_or_else(CSSParserImpl::CreateUniversalSyntax);
        if let Some(default) = &default {
            if !CSSParserImpl::VariableDataNeedsVariableResolution(default)
                && !CSSParserImpl::SyntaxIsUniversal(&syntax)
                && !CSSParserImpl::ParseSyntaxDefaultValue(&syntax, default, self.context_.unwrap())
            {
                return None;
            }
        }
        if !stream.AtEnd() {
            return None;
        }
        Some(CSSParserImpl::NewPrivateVariable(
            name,
            syntax,
            default,
            self.context_.unwrap(),
        ))
    }

    // cpp: css_parser_impl.cc:2655-2694
    pub fn ConsumePrivateRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRulePrivate) {
            return None;
        }
        stream.EnsureLookAhead();
        let end = stream.LookAheadOffset();
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kPrivate, start, end, guard.Offset());
        let mut variables = Vec::new();
        guard.ConsumeWhitespace();
        while !guard.AtEnd() {
            if let Some(variable) = self.ConsumePrivateVariable(&mut guard) {
                variables.push(variable);
            } else {
                guard.SkipUntilPeekedTypeIs(&[kSemicolonToken]);
            }
            if !guard.AtEnd() {
                guard.ConsumeIncludingWhitespace();
            }
        }
        self.EndObservedRuleBody(guard.LookAheadOffset());
        Some(self.ShareRule(StyleRuleBase::Private(
            crate::style_rule::StyleRulePrivate::new(variables),
        )))
    }

    // cpp: css_parser_impl.cc:2696-2731. This fake parent and its empty property
    // set are required by Chromium for selector cloning in @apply, @contents
    // and @result, rather than standing in for an unparsed real rule.
    pub fn ConsumeDeclarationListForMixins<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> StyleRuleRef {
        let mut guard = BlockGuard::new(stream);
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleBody(guard.Offset());
        }
        let mut dummy = CSSSelector::FromParent(None, true);
        dummy.SetLastInSelectorList(true);
        dummy.SetLastInComplexSelector(true);
        let selectors = CSSSelectorList::AdoptSelectorVector(vec![dummy]);
        let properties =
            ImmutableCSSPropertyValueSet::Create(&[], CSSParserMode::kHTMLStandardMode, false);
        let parent = StyleRule::IntoRef(StyleRule::Create(
            (*selectors).clone(),
            CSSPropertyValueSetRuleHandle::FromImmutable(properties),
            None,
        ));
        let mut rules = Vec::new();
        CSSParserImpl::ConsumeMixinRuleListOrNestedDeclarationList(
            self,
            &mut guard,
            CSSNestingType::kNesting,
            parent.clone(),
            &mut rules,
        );
        for rule in rules {
            parent.AddChildRule(rule);
        }
        self.EndObservedRuleBody(guard.Offset());
        parent
    }

    // cpp: css_parser_impl.cc:2733-2796
    pub fn ConsumeApplyMixinRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Mixins) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleApplyMixin);
            return None;
        }
        let start = stream.LookAheadOffset();
        if (stream.Peek().GetType() != kIdentToken && stream.Peek().GetType() != kFunctionToken)
            || !StartsWithAscii(&stream.Peek().Value(), b"--")
        {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleApplyMixin);
            return None;
        }
        let name = AtomicString::from_utf16(stream.Peek().Value().Span16());
        let mut arguments = Vec::new();
        if stream.Peek().GetType() == kIdentToken {
            stream.ConsumeIncludingWhitespace();
        } else if !CSSParserImpl::ConsumeMixinArguments(stream, self.context_.unwrap(), &mut arguments) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleApplyMixin);
            return None;
        }
        stream.EnsureLookAhead();
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleHeader(RuleType::kApplyMixin, start);
            observer.EndRuleHeader(stream.LookAheadOffset());
        }
        if stream.AtEnd() || stream.Peek().GetType() == kSemicolonToken {
            if !stream.AtEnd() {
                stream.UncheckedConsume();
            }
            if let Some(observer) = &mut self.observer_ {
                observer.StartRuleBody(stream.Offset());
                observer.EndRuleBody(stream.Offset());
            }
            return Some(self.ShareRule(StyleRuleBase::ApplyMixin(
                crate::style_rule::StyleRuleApplyMixin::WithoutContents(name, arguments),
            )));
        }
        if stream.Peek().GetType() != kLeftBraceToken {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleApplyMixin);
            return None;
        }
        let parent = self.ConsumeDeclarationListForMixins(stream);
        let rules = parent.TakeChildRules();
        Some(self.ShareRule(StyleRuleBase::ApplyMixin(
            crate::style_rule::StyleRuleApplyMixin::WithContents(name, arguments, rules),
        )))
    }

    // cpp: css_parser_impl.cc:2798-2833
    pub fn ConsumeContentsRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !CSS_REGISTRY.Contains(CSSModule::Mixins) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleContents);
            return None;
        }
        let start = stream.LookAheadOffset();
        stream.ConsumeWhitespace();
        if stream.AtEnd() || stream.Peek().GetType() == kSemicolonToken {
            self.ObserveRuleHeaderAndBody(
                RuleType::kContents,
                start,
                stream.Offset(),
                stream.Offset(),
            );
            self.EndObservedRuleBody(stream.Offset());
            if !stream.AtEnd() {
                stream.UncheckedConsume();
            }
            return Some(self.ShareRule(StyleRuleBase::Contents(
                crate::style_rule::StyleRuleContentsStatement::new(Vec::new()),
            )));
        }
        if stream.Peek().GetType() != kLeftBraceToken {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleContents);
            return None;
        }
        if let Some(observer) = &mut self.observer_ {
            observer.StartRuleHeader(RuleType::kContents, start);
            observer.EndRuleHeader(stream.LookAheadOffset());
        }
        let parent = self.ConsumeDeclarationListForMixins(stream);
        let rules = parent.TakeChildRules();
        Some(self.ShareRule(StyleRuleBase::Contents(
            crate::style_rule::StyleRuleContentsStatement::new(rules),
        )))
    }

    // cpp: css_parser_impl.cc:2839-2908
    pub fn ConsumeFunctionParameters<T: TokenStreamTokenizer>(
        &self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<Vec<crate::style_rule::StyleRuleFunctionParameter>> {
        let mut parameters = Vec::new();
        let mut first = true;
        loop {
            stream.ConsumeWhitespace();
            if first && stream.Peek().GetType() == kRightParenthesisToken {
                break;
            }
            if !IsValidVariableNameToken(stream.Peek()) {
                return None;
            }
            let name = stream.ConsumeIncludingWhitespace().Value().ToString();
            let syntax = Self::ConsumeFunctionType(stream);
            let default = if stream.Peek().GetType() == kColonToken {
                stream.ConsumeIncludingWhitespace();
                CSSParserImpl::ConsumeUnparsedDeclaration(stream, self.context_.unwrap(), true)
            } else {
                None
            };
            if let (Some(syntax), Some(default)) = (&syntax, &default) {
                if !CSSParserImpl::VariableDataNeedsVariableResolution(default)
                    && !CSSParserImpl::ParseSyntaxDefaultValue(syntax, default, self.context_.unwrap())
                {
                    return None;
                }
            }
            parameters.push(crate::style_rule::StyleRuleFunctionParameter {
                name,
                r#type: syntax.unwrap_or_else(CSSParserImpl::CreateUniversalSyntax),
                default_value: default,
            });
            if stream.Peek().GetType() == kRightParenthesisToken {
                break;
            }
            if stream.Peek().GetType() != kCommaToken {
                return None;
            }
            stream.ConsumeIncludingWhitespace();
            first = false;
        }
        Some(parameters)
    }

    // cpp: css_parser_impl.cc:2967-3000
    pub fn ConsumeCustomMediaRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        if !IsDashedIdent(stream.Peek()) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleCustomMedia);
            return None;
        }
        let name = AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
        if let Some(value) = GetCustomMediaBooleanValue(stream.Peek()) {
            stream.ConsumeIncludingWhitespace();
            if !self.ConsumeEndOfPreludeForAtRuleWithoutBlock(
                stream,
                CSSAtRuleID::kCSSAtRuleCustomMedia,
            ) {
                return None;
            }
            return Some(self.ShareRule(StyleRuleBase::CustomMedia(
                crate::style_rule::StyleRuleCustomMedia::FromBoolean(name, value),
            )));
        }
        let media = match CSSParserImpl::ParseCustomMediaDefinition(stream, self.context_.unwrap()) {
            Some(media) => media,
            None => {
                self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleCustomMedia);
                return None;
            }
        };
        if !self
            .ConsumeEndOfPreludeForAtRuleWithoutBlock(stream, CSSAtRuleID::kCSSAtRuleCustomMedia)
        {
            return None;
        }
        Some(self.ShareRule(StyleRuleBase::CustomMedia(
            crate::style_rule::StyleRuleCustomMedia::FromMediaQuery(name, media),
        )))
    }
    // cpp: css_parser_impl.cc:1967-2014
    pub fn ConsumeLocationRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        if !IsDashedIdent(stream.Peek()) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleLocation);
            return None;
        }
        let name = AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleLocation) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kLocation, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kLocation,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(self.GetMode());
        Some(self.ShareRule(StyleRuleBase::Location(
            CSSParserImpl::NewLocationRule(name, properties),
        )))
    }

    // cpp: css_parser_impl.cc:2052-2089
    pub fn ConsumeCounterStyleRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let name = CSSParserImpl::ConsumeCounterStyleNameInPrelude(stream, self.context_.unwrap());
        if name.IsNull() {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleCounterStyle);
            return None;
        }
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleCounterStyle)
        {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kCounterStyle, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kCounterStyle,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(CSSParserMode::kCSSCounterStyleRuleMode);
        Some(self.ShareRule(StyleRuleBase::CounterStyle(
            CSSParserImpl::NewCounterStyleRule(name, properties),
        )))
    }

    // cpp: css_parser_impl.cc:2091-2135
    pub fn ConsumeFontPaletteValuesRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        if !IsDashedIdent(stream.Peek()) {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRuleFontPaletteValues);
            return None;
        }
        let name = AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
        let end = stream.LookAheadOffset();
        if !self
            .ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleFontPaletteValues)
        {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kFontPaletteValues, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kFontPaletteValues,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(CSSParserMode::kCSSFontPaletteValuesRuleMode);
        Some(self.ShareRule(
            StyleRuleBase::FontPaletteValues(CSSParserImpl::NewFontPaletteValuesRule(
                name, properties,
            )),
        ))
    }

    // cpp: css_parser_impl.cc:2178-2208
    pub fn ConsumeViewTransitionRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        let end = stream.LookAheadOffset();
        if !self
            .ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRuleViewTransition)
        {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kViewTransition, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kViewTransition,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(self.GetMode());
        Some(self.ShareRule(StyleRuleBase::ViewTransition(
            CSSParserImpl::NewViewTransitionRule(properties),
        )))
    }

    // cpp: css_parser_impl.cc:2350-2395
    pub fn ConsumePositionTryRule<T: TokenStreamTokenizer>(
        &mut self,
        stream: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let start = stream.LookAheadOffset();
        if !(stream.Peek().GetType() == kIdentToken
            && (StartsWithAscii(&stream.Peek().Value(), b"--")
                || (self.GetMode() == CSSParserMode::kUASheetMode
                    && StartsWithAscii(&stream.Peek().Value(), b"-internal-"))))
        {
            self.ConsumeErroneousAtRule(stream, CSSAtRuleID::kCSSAtRulePositionTry);
            return None;
        }
        let name = AtomicString::from_utf16(stream.ConsumeIncludingWhitespace().Value().Span16());
        let end = stream.LookAheadOffset();
        if !self.ConsumeEndOfPreludeForAtRuleWithBlock(stream, CSSAtRuleID::kCSSAtRulePositionTry) {
            return None;
        }
        let mut guard = BlockGuard::new(stream);
        self.ObserveRuleHeaderAndBody(RuleType::kPositionTry, start, end, guard.Offset());
        self.ConsumeBlockContents(
            &mut guard,
            RuleType::kPositionTry,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(guard.LookAheadOffset());
        let properties = self.TakePropertySet(CSSParserMode::kCSSPositionTryRuleMode);
        Some(self.ShareRule(StyleRuleBase::PositionTry(
            CSSParserImpl::NewPositionTryRule(name, properties),
        )))
    }

    // cpp: css_parser_impl.cc:2910-2941
    pub fn ConsumeKeyframeStyleRule<T: TokenStreamTokenizer>(
        &mut self,
        keys: Option<Vec<KeyframeOffset>>,
        prelude: RangeOffset,
        block: &mut CSSParserTokenStream<'_, T>,
    ) -> Option<StyleRuleBaseRef> {
        let keys = keys?;
        self.ObserveRuleHeaderAndBody(
            RuleType::kKeyframe,
            prelude.start,
            prelude.end,
            block.Offset(),
        );
        self.ConsumeBlockContents(
            block,
            RuleType::kKeyframe,
            CSSNestingType::kNone,
            None,
            None,
            None,
            false,
        );
        self.EndObservedRuleBody(block.LookAheadOffset());
        let properties = self.TakePropertySet(CSSParserMode::kCSSKeyframeRuleMode);
        Some(self.ShareRule(StyleRuleBase::Keyframe(
            CSSParserImpl::NewKeyframeRule(keys, properties),
        )))
    }
}

// CSSVariableParser::IsValidVariableName and css_parsing_utils::IsDashedIdent
// intentionally differ on the two-character identifier "--".
fn StartsWithAscii(value: &StringView, prefix: &[u8]) -> bool {
    value.Span16().len() >= prefix.len()
        && value
            .Span16()
            .iter()
            .zip(prefix)
            .all(|(left, right)| *left == *right as u16)
}

// cpp: css_parser_impl.cc:3335-3373
fn AllowedNestedRules(
    parent: RuleType,
    in_nested_style_rule: bool,
    in_mixin: bool,
) -> AllowedRules {
    match parent {
        RuleType::kScope if !in_nested_style_rule => kRegularRules,
        RuleType::kScope | RuleType::kStyle => {
            let mut allowed = kNestedGroupRules
                .Union(AllowedRules::FromAtRules(&[CSSAtRuleID::kCSSAtRulePrivate]));
            if in_mixin {
                allowed = allowed.Union(AllowedRules::FromAtRules(&[
                    CSSAtRuleID::kCSSAtRuleContents,
                ]));
                allowed.Remove(CSSAtRuleID::kCSSAtRuleLayer);
            }
            allowed
        }
        RuleType::kMixin => kConditionalRules.Union(AllowedRules::FromAtRules(&[
            CSSAtRuleID::kCSSAtRulePrivate,
            CSSAtRuleID::kCSSAtRuleResult,
        ])),
        RuleType::kPage => kPageMarginRules,
        RuleType::kFunction => kConditionalRules,
        _ => AllowedRules::default(),
    }
}
fn IsDashedIdent(token: &super::css_parser_token::CSSParserToken) -> bool {
    token.GetType() == kIdentToken && StartsWithAscii(&token.Value(), b"--")
}
fn IsValidVariableNameToken(token: &super::css_parser_token::CSSParserToken) -> bool {
    IsDashedIdent(token) && token.Value().length() >= 3
}
// cpp: css_parser_impl.cc:2944-2963. Case-sensitive extension booleans.
fn GetCustomMediaBooleanValue(token: &super::css_parser_token::CSSParserToken) -> Option<bool> {
    if token.GetType() != kIdentToken {
        return None;
    }
    let value = token.Value();
    if value.Span16() == [b't' as u16, b'r' as u16, b'u' as u16, b'e' as u16] {
        Some(true)
    } else if value.Span16()
        == [
            b'f' as u16,
            b'a' as u16,
            b'l' as u16,
            b's' as u16,
            b'e' as u16,
        ]
    {
        Some(false)
    } else {
        None
    }
}

// cpp: css_parser_impl.cc:1103-1118 (the layer branch in ConsumeImportRule).
fn ConsumeImportLayer<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
) -> Vec<AtomicString> {
    if stream.Peek().GetType() == kIdentToken && stream.Peek().Id() == CSSValueID::kLayer {
        stream.ConsumeIncludingWhitespace();
        return vec![AtomicString::from_str("")];
    }
    if stream.Peek().GetType() == kFunctionToken
        && stream.Peek().FunctionId() == Some(CSSValueID::kLayer)
    {
        let mut guard = RestoringBlockGuard::new(stream);
        guard.ConsumeWhitespace();
        let name = ConsumeCascadeLayerName(&mut guard);
        if !name.is_empty() && guard.AtEnd() {
            guard.Release();
            return name;
        }
    }
    Vec::new()
}

// cpp: css_parser_impl.cc:1238-1257. CSSSelector(AtomicString("scope"),
// false) has no runtime-dependent classification; construct its known pseudo.
fn WhereScopeSelector() -> Vec<CSSSelector> {
    let mut inner = CSSSelector::default();
    inner.SetMatch(MatchType::kPseudoClass);
    inner.SetPseudoType(PseudoType::kPseudoScope);
    inner.SetValue(AtomicString::from_str("scope"), false);
    inner.SetLastInComplexSelector(true);
    inner.SetLastInSelectorList(true);
    let list = CSSSelectorList::AdoptSelectorVector(vec![inner]);
    let mut selector = CSSSelector::default();
    selector.SetWhere(list);
    selector.SetScopeContaining(true);
    selector.SetLastInComplexSelector(true);
    selector.SetLastInSelectorList(true);
    vec![selector]
}

// Required source helper css_parsing_utils.cc:4572-4576, expanded here so
// keyframes prelude validation uses the source's exact ASCII comparisons.
fn IsValidIdentAnimationName(name: &StringView, revert_rule_enabled: bool) -> bool {
    ![
        b"".as_slice(),
        b"none",
        b"default",
        b"initial",
        b"inherit",
        b"unset",
        b"revert",
        b"revert-layer",
    ]
    .iter()
    .any(|keyword| EqualIgnoringAsciiCase(name, keyword))
        && !(revert_rule_enabled && EqualIgnoringAsciiCase(name, b"revert-rule"))
}

// WTF::String::SimplifyWhiteSpace uses unicode::IsSpaceOrNewline.
// Work directly on UTF-16 so surrogates and the source predicate are preserved.
fn SimplifyWhiteSpace(text: StringView, owner: &memory_allocator::MemoryAllocator) -> String {
    let mut units = Vec::new();
    let mut pending_space = false;
    for &unit in text.Span16() {
        if foundation::unicode::IsSpaceOrNewline(unit) {
            pending_space = !units.is_empty();
        } else {
            if pending_space {
                units.push(0x20);
                pending_space = false;
            }
            units.push(unit);
        }
    }
    String::from_utf16_in(&units, owner)
}

// cpp: css_parser_impl.cc:693-742
pub fn ComputeNewAllowedRules(
    old_allowed_rules: AllowedRules,
    rule: Option<&StyleRuleBase>,
    seen_import_or_namespace_rule: &mut bool,
) -> AllowedRules {
    let Some(rule) = rule else {
        return old_allowed_rules;
    };
    let mut new_allowed_rules = old_allowed_rules;
    if rule.IsCharsetRule() || (rule.IsLayerStatementRule() && !*seen_import_or_namespace_rule) {
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleCharset);
    } else if rule.IsImportRule() {
        *seen_import_or_namespace_rule = true;
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleCharset);
    } else if rule.IsNamespaceRule() {
        *seen_import_or_namespace_rule = true;
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleCharset);
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleImport);
    } else {
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleCharset);
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleImport);
        new_allowed_rules.Remove(CSSAtRuleID::kCSSAtRuleNamespace);
    }
    new_allowed_rules
}

// cpp: css_parser_impl.cc:127-154
// The exact underlying alias is core/css/style_rule.h:98:
// StyleRuleBase::LayerName = Vector<AtomicString, 1>.
pub fn ConsumeCascadeLayerName<T: TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
) -> Vec<AtomicString> {
    let savepoint = stream.Save();
    let mut name = Vec::new();
    while !stream.AtEnd() && stream.Peek().GetType() == kIdentToken {
        let name_part = stream.Consume();
        name.push(AtomicString::from_utf16(name_part.Value().Span16()));
        if stream.Peek().GetType() != kDelimiterToken || stream.Peek().Delimiter() != b'.' as u16 {
            break;
        }
        let inner_savepoint = stream.Save();
        stream.Consume();
        if stream.Peek().GetType() != kIdentToken {
            stream.Restore(inner_savepoint);
            break;
        }
    }
    if name.is_empty() {
        stream.Restore(savepoint);
    } else {
        stream.ConsumeWhitespace();
    }
    name
}

