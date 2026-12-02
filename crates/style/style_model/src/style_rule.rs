/*
 * (C) 1999-2003 Lars Knoll (knoll@kde.org)
 * (C) 2002-2003 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2002, 2006, 2008, 2012, 2013 Apple Inc. All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 */

// cpp: third_party/blink/renderer/core/css/style_rule.h:50-179,196-1023
// cpp: third_party/blink/renderer/core/css/style_rule.cc:101-113,331-527,542-586,604-1270,1276-1298
// GC Trace/destructor/allocation layout is handled by Rust. Runtime segments
// are marked individually below. Missing source classes enter through required
// typed operations with no defaults; no selector, CSSValue or rule is invented.
// Clone/renesting dispatch, clone helpers, average size, and mixin binding
// hashing/equality are implemented here. External clone constructors and
// selector renesting remain explicit required dependencies until assembled.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use crate::css_at_rule_id::CSSAtRuleID;
use crate::css_markup::SerializeIdentifierTo;
use crate::css_nesting_type::CSSNestingType;
use crate::css_property_names::CSSPropertyID;
use crate::css_selector_list::StyleRuleSelectorList;
use foundation::{AtomicString, String};
use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

// The parser reads only these four classification queries when advancing
// the allowed-rule phase. The rule model owns the classification contract.
pub trait CSSRuleOrdering {
    fn IsCharsetRule(&self) -> bool;
    fn IsLayerStatementRule(&self) -> bool;
    fn IsImportRule(&self) -> bool;
    fn IsNamespaceRule(&self) -> bool;
}

// cpp: style_rule.h:58-92
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleType {
    kCharset = 0,
    kStyle = 1,
    kImport = 2,
    kMedia = 3,
    kFontFace = 4,
    kFontPaletteValues = 5,
    kFontFeatureValues = 6,
    kFontFeature = 7,
    kPage = 8,
    kPageMargin = 9,
    kProperty = 10,
    kNavigation = 11,
    kKeyframes = 12,
    kKeyframe = 13,
    kLayerBlock = 14,
    kLayerStatement = 15,
    kNestedDeclarations = 16,
    kFunctionDeclarations = 17,
    kNamespace = 18,
    kContainer = 19,
    kCounterStyle = 20,
    kScope = 21,
    kSupports = 22,
    kStartingStyle = 23,
    kViewTransition = 24,
    kFunction = 25,
    kMixin = 26,
    kResult = 27,
    kPrivate = 28,
    kApplyMixin = 29,
    kContents = 30,
    kPositionTry = 31,
    kCustomMedia = 32,
    kLocation = 33,
}
// cpp: style_rule.h:98
pub type LayerName = Vec<AtomicString>;

// Actual CSSPropertyValueSet operations read by the rule classes. The existing
// base-only module cannot satisfy this contract without the real property store.
pub trait StyleRulePropertySet: Sized {
    type CSSValue;
    fn IsMutable(&self) -> bool;
    fn MutableCopy(&self) -> Rc<Self>;
    fn HasFailedOrCanceledSubresources(&self) -> bool;
    fn GetPropertyCSSValue(&self, id: CSSPropertyID) -> Option<Rc<Self::CSSValue>>;
}

// Source dependencies missing from this file's source pair, with no defaults.
// Import/namespace/keyframe classes have their own mapped source files; their
// handles are mandatory actual bodies, not empty stand-in rule implementations.
pub trait StyleRuleDependencies: Sized {
    type SelectorList: StyleRuleSelectorList;
    type CSSPropertyValueSet: StyleRulePropertySet;
    type CSSLazyParsingState;
    type MixinParameterBindings;
    type StyleScope;
    type MediaQuerySet;
    type ContainerQuerySet;
    type ContainerQuery;
    type ConditionalExpNode;
    type NavigationQuery;
    type CSSSyntaxDefinition: Clone;
    type CSSVariableData;
    type CSSPrivateVariable;
    type ExecutionContext;
    type StyleRuleImport;
    type StyleRuleFontPaletteValues;
    type StyleRuleFontFeatureValues;
    type StyleRuleFontFeature;
    type StyleRuleKeyframes;
    type StyleRuleKeyframe;
    type StyleRuleNestedDeclarations;
    type StyleRuleFunctionDeclarations;
    type StyleRuleNamespace;
    type StyleRuleCounterStyle;
    type StyleRuleViewTransition;
    type StyleRulePositionTry;
    type StyleRuleLocation;

    // css_parser_impl ParseDeclarationListForLazyStyle with state sheet/context.
    fn ParseDeclarationListForLazyStyle(
        state: &Self::CSSLazyParsingState,
        offset: usize,
    ) -> Rc<Self::CSSPropertyValueSet>;
    fn ParseCustomPropertyName(text: &String) -> String;
    fn ConsumeSupportsCondition(context: &Self::ExecutionContext, text: &String) -> bool;
    fn ContainerQuerySetToString(set: &Self::ContainerQuerySet) -> String;
    fn ParseContainerQuerySet(
        context: &Self::ExecutionContext,
        text: &String,
    ) -> Option<Rc<Self::ContainerQuerySet>>;
    fn SingleContainerQuery(set: &Self::ContainerQuerySet) -> Option<&Self::ContainerQuery>;
    fn ParseContainerCondition(
        context: &Self::ExecutionContext,
        text: &String,
    ) -> Option<Rc<Self::ConditionalExpNode>>;
    fn SerializeContainerCondition(node: &Self::ConditionalExpNode) -> String;
    fn ContainerQuerySelectorName(query: &Self::ContainerQuery) -> AtomicString;
    fn NewContainerQuery(
        name: AtomicString,
        node: Rc<Self::ConditionalExpNode>,
    ) -> Rc<Self::ContainerQuery>;
    fn NewContainerQuerySet(queries: Vec<Rc<Self::ContainerQuery>>) -> Rc<Self::ContainerQuerySet>;
    fn ParseNavigationQuery(text: &String) -> Option<Rc<Self::NavigationQuery>>;
    fn CopyPrivateVariable(variable: &Self::CSSPrivateVariable) -> Rc<Self::CSSPrivateVariable>;
}

impl<B: crate::css_property_value_set::CSSPropertyValueSetBackend> StyleRulePropertySet
    for crate::css_property_value_set::CSSPropertyValueSetRuleHandle<B>
{
    type CSSValue = crate::css_value::CSSValue<B>;
    // Inherent CSSPropertyValueSetRuleHandle methods (resolved before traits).
    fn IsMutable(&self) -> bool {
        crate::css_property_value_set::CSSPropertyValueSetRuleHandle::<B>::IsMutable(self)
    }
    fn MutableCopy(&self) -> Rc<Self> {
        use crate::css_property_value_set::CSSPropertyValueSetRuleHandle as Handle;
        Handle::<B>::FromMutable(Handle::<B>::MutableCopy(self))
    }
    fn HasFailedOrCanceledSubresources(&self) -> bool {
        crate::css_property_value_set::CSSPropertyValueSetRuleHandle::<B>::HasFailedOrCanceledSubresources(self)
    }
    fn GetPropertyCSSValue(&self, id: CSSPropertyID) -> Option<Rc<Self::CSSValue>> {
        crate::css_property_value_set::CSSPropertyValueSetRuleHandle::<B>::GetPropertyCSSValue(self, id)
    }
}

// cpp: style_rule.h:56-180 (tag is represented by the enum's real payload)
pub enum StyleRuleBase<D: StyleRuleDependencies> {
    Charset(StyleRuleCharset),
    Style(Rc<StyleRule<D>>),
    Import(Rc<D::StyleRuleImport>),
    Media(StyleRuleMedia<D>),
    FontFace(StyleRuleFontFace<D>),
    FontPaletteValues(Rc<D::StyleRuleFontPaletteValues>),
    FontFeatureValues(Rc<D::StyleRuleFontFeatureValues>),
    FontFeature(Rc<D::StyleRuleFontFeature>),
    Page(StyleRulePage<D>),
    PageMargin(StyleRulePageMargin<D>),
    Property(StyleRuleProperty<D>),
    Navigation(StyleRuleNavigation<D>),
    Keyframes(Rc<D::StyleRuleKeyframes>),
    Keyframe(Rc<D::StyleRuleKeyframe>),
    LayerBlock(StyleRuleLayerBlock<D>),
    LayerStatement(StyleRuleLayerStatement),
    NestedDeclarations(Rc<D::StyleRuleNestedDeclarations>),
    FunctionDeclarations(Rc<D::StyleRuleFunctionDeclarations>),
    Namespace(Rc<D::StyleRuleNamespace>),
    Container(StyleRuleContainer<D>),
    CounterStyle(Rc<D::StyleRuleCounterStyle>),
    Scope(StyleRuleScope<D>),
    Supports(StyleRuleSupports<D>),
    StartingStyle(StyleRuleStartingStyle<D>),
    ViewTransition(Rc<D::StyleRuleViewTransition>),
    Function(StyleRuleFunction<D>),
    Mixin(StyleRuleMixin<D>),
    Result(StyleRuleResult<D>),
    Private(StyleRulePrivate<D>),
    ApplyMixin(StyleRuleApplyMixin<D>),
    Contents(StyleRuleContentsStatement<D>),
    PositionTry(Rc<D::StyleRulePositionTry>),
    CustomMedia(StyleRuleCustomMedia<D>),
    Location(Rc<D::StyleRuleLocation>),
}
impl<D: StyleRuleDependencies> StyleRuleBase<D> {
    // Both views retain the same allocation as selector parent references and
    // RuleSet's typed table; extracting a typed rule never creates a copy.
    pub fn AsStyle(&self) -> Option<&StyleRule<D>> {
        match self {
            Self::Style(rule) => Some(rule),
            _ => None,
        }
    }
    pub fn StyleRef(&self) -> Option<Rc<StyleRule<D>>> {
        match self {
            Self::Style(rule) => Some(Rc::clone(rule)),
            _ => None,
        }
    }
    // cpp: style_rule.h:101
    pub fn GetType(&self) -> RuleType {
        match self {
            Self::Charset(_) => RuleType::kCharset,
            Self::Style(_) => RuleType::kStyle,
            Self::Import(_) => RuleType::kImport,
            Self::Media(_) => RuleType::kMedia,
            Self::FontFace(_) => RuleType::kFontFace,
            Self::FontPaletteValues(_) => RuleType::kFontPaletteValues,
            Self::FontFeatureValues(_) => RuleType::kFontFeatureValues,
            Self::FontFeature(_) => RuleType::kFontFeature,
            Self::Page(_) => RuleType::kPage,
            Self::PageMargin(_) => RuleType::kPageMargin,
            Self::Property(_) => RuleType::kProperty,
            Self::Navigation(_) => RuleType::kNavigation,
            Self::Keyframes(_) => RuleType::kKeyframes,
            Self::Keyframe(_) => RuleType::kKeyframe,
            Self::LayerBlock(_) => RuleType::kLayerBlock,
            Self::LayerStatement(_) => RuleType::kLayerStatement,
            Self::NestedDeclarations(_) => RuleType::kNestedDeclarations,
            Self::FunctionDeclarations(_) => RuleType::kFunctionDeclarations,
            Self::Namespace(_) => RuleType::kNamespace,
            Self::Container(_) => RuleType::kContainer,
            Self::CounterStyle(_) => RuleType::kCounterStyle,
            Self::Scope(_) => RuleType::kScope,
            Self::Supports(_) => RuleType::kSupports,
            Self::StartingStyle(_) => RuleType::kStartingStyle,
            Self::ViewTransition(_) => RuleType::kViewTransition,
            Self::Function(_) => RuleType::kFunction,
            Self::Mixin(_) => RuleType::kMixin,
            Self::Result(_) => RuleType::kResult,
            Self::Private(_) => RuleType::kPrivate,
            Self::ApplyMixin(_) => RuleType::kApplyMixin,
            Self::Contents(_) => RuleType::kContents,
            Self::PositionTry(_) => RuleType::kPositionTry,
            Self::CustomMedia(_) => RuleType::kCustomMedia,
            Self::Location(_) => RuleType::kLocation,
        }
    }
    // cpp: style_rule.h:103-149
    pub fn IsCharsetRule(&self) -> bool {
        self.GetType() == RuleType::kCharset
    }
    // cpp: style_rule.h:103-149
    pub fn IsContainerRule(&self) -> bool {
        self.GetType() == RuleType::kContainer
    }
    // cpp: style_rule.h:103-149
    pub fn IsCounterStyleRule(&self) -> bool {
        self.GetType() == RuleType::kCounterStyle
    }
    // cpp: style_rule.h:103-149
    pub fn IsFontFaceRule(&self) -> bool {
        self.GetType() == RuleType::kFontFace
    }
    // cpp: style_rule.h:103-149
    pub fn IsFontPaletteValuesRule(&self) -> bool {
        self.GetType() == RuleType::kFontPaletteValues
    }
    // cpp: style_rule.h:103-149
    pub fn IsFontFeatureValuesRule(&self) -> bool {
        self.GetType() == RuleType::kFontFeatureValues
    }
    // cpp: style_rule.h:103-149
    pub fn IsFontFeatureRule(&self) -> bool {
        self.GetType() == RuleType::kFontFeature
    }
    // cpp: style_rule.h:103-149
    pub fn IsKeyframesRule(&self) -> bool {
        self.GetType() == RuleType::kKeyframes
    }
    // cpp: style_rule.h:103-149
    pub fn IsKeyframeRule(&self) -> bool {
        self.GetType() == RuleType::kKeyframe
    }
    // cpp: style_rule.h:103-149
    pub fn IsLayerBlockRule(&self) -> bool {
        self.GetType() == RuleType::kLayerBlock
    }
    // cpp: style_rule.h:103-149
    pub fn IsLayerStatementRule(&self) -> bool {
        self.GetType() == RuleType::kLayerStatement
    }
    // cpp: style_rule.h:103-149
    pub fn IsFunctionDeclarationsRule(&self) -> bool {
        self.GetType() == RuleType::kFunctionDeclarations
    }
    // cpp: style_rule.h:103-149
    pub fn IsNestedDeclarationsRule(&self) -> bool {
        self.GetType() == RuleType::kNestedDeclarations
    }
    // cpp: style_rule.h:103-149
    pub fn IsNamespaceRule(&self) -> bool {
        self.GetType() == RuleType::kNamespace
    }
    // cpp: style_rule.h:103-149
    pub fn IsMediaRule(&self) -> bool {
        self.GetType() == RuleType::kMedia
    }
    // cpp: style_rule.h:103-149
    pub fn IsPageRule(&self) -> bool {
        self.GetType() == RuleType::kPage
    }
    // cpp: style_rule.h:103-149
    pub fn IsPageRuleMargin(&self) -> bool {
        self.GetType() == RuleType::kPageMargin
    }
    // cpp: style_rule.h:103-149
    pub fn IsPropertyRule(&self) -> bool {
        self.GetType() == RuleType::kProperty
    }
    // cpp: style_rule.h:103-149
    pub fn IsLocationRule(&self) -> bool {
        self.GetType() == RuleType::kLocation
    }
    // cpp: style_rule.h:103-149
    pub fn IsNavigationRule(&self) -> bool {
        self.GetType() == RuleType::kNavigation
    }
    // cpp: style_rule.h:103-149
    pub fn IsStyleRule(&self) -> bool {
        self.GetType() == RuleType::kStyle
    }
    // cpp: style_rule.h:103-149
    pub fn IsScopeRule(&self) -> bool {
        self.GetType() == RuleType::kScope
    }
    // cpp: style_rule.h:103-149
    pub fn IsSupportsRule(&self) -> bool {
        self.GetType() == RuleType::kSupports
    }
    // cpp: style_rule.h:103-149
    pub fn IsImportRule(&self) -> bool {
        self.GetType() == RuleType::kImport
    }
    // cpp: style_rule.h:103-149
    pub fn IsStartingStyleRule(&self) -> bool {
        self.GetType() == RuleType::kStartingStyle
    }
    // cpp: style_rule.h:103-149
    pub fn IsViewTransitionRule(&self) -> bool {
        self.GetType() == RuleType::kViewTransition
    }
    // cpp: style_rule.h:103-149
    pub fn IsFunctionRule(&self) -> bool {
        self.GetType() == RuleType::kFunction
    }
    // cpp: style_rule.h:103-149
    pub fn IsMixinRule(&self) -> bool {
        self.GetType() == RuleType::kMixin
    }
    // cpp: style_rule.h:103-149
    pub fn IsResultRule(&self) -> bool {
        self.GetType() == RuleType::kResult
    }
    // cpp: style_rule.h:103-149
    pub fn IsPrivateRule(&self) -> bool {
        self.GetType() == RuleType::kPrivate
    }
    // cpp: style_rule.h:103-149
    pub fn IsApplyMixinRule(&self) -> bool {
        self.GetType() == RuleType::kApplyMixin
    }
    // cpp: style_rule.h:103-149
    pub fn IsContentsRule(&self) -> bool {
        self.GetType() == RuleType::kContents
    }
    // cpp: style_rule.h:103-149
    pub fn IsPositionTryRule(&self) -> bool {
        self.GetType() == RuleType::kPositionTry
    }
    // cpp: style_rule.h:103-149
    pub fn IsCustomMediaRule(&self) -> bool {
        self.GetType() == RuleType::kCustomMedia
    }
    // cpp: style_rule.h:139-142; deliberately differs from the condition cast.
    pub fn IsConditionRule(&self) -> bool {
        matches!(
            self.GetType(),
            RuleType::kContainer
                | RuleType::kMedia
                | RuleType::kSupports
                | RuleType::kStartingStyle
        )
    }
    // cpp: style_rule.h:908-918
    pub fn AsGroup(&self) -> Option<&StyleRuleGroup<D>> {
        match self {
            Self::Media(rule) => Some(&rule.condition_.group_),
            Self::Supports(rule) => Some(&rule.condition_.group_),
            Self::Container(rule) => Some(&rule.condition_.group_),
            Self::LayerBlock(rule) => Some(&rule.group_),
            Self::Scope(rule) => Some(&rule.group_),
            Self::StartingStyle(rule) => Some(&rule.group_),
            Self::Function(rule) => Some(&rule.group_),
            Self::Page(rule) => Some(&rule.group_),
            Self::Navigation(rule) => Some(&rule.condition_.group_),
            Self::Mixin(rule) => Some(&rule.group_),
            Self::Result(rule) => Some(&rule.group_),
            Self::ApplyMixin(rule) => Some(&rule.group_),
            Self::Contents(rule) => Some(&rule.group_),
            _ => None,
        }
    }
    // cpp: style_rule.h:1019-1023; Navigation qualifies, StartingStyle does not.
    pub fn AsCondition(&self) -> Option<&StyleRuleCondition<D>> {
        match self {
            Self::Media(rule) => Some(&rule.condition_),
            Self::Supports(rule) => Some(&rule.condition_),
            Self::Container(rule) => Some(&rule.condition_),
            Self::Navigation(rule) => Some(&rule.condition_),
            _ => None,
        }
    }
    // cpp: style_rule.cc:929-939
    pub fn LayerNameAsString(name_parts: &LayerName) -> String {
        LayerNameAsString(name_parts)
    }
}
// Connect the real rule type to CSSParserImpl rule-list ordering.
impl<D: StyleRuleDependencies> CSSRuleOrdering for StyleRuleBase<D> {
    fn IsCharsetRule(&self) -> bool {
        StyleRuleBase::IsCharsetRule(self)
    }
    fn IsLayerStatementRule(&self) -> bool {
        StyleRuleBase::IsLayerStatementRule(self)
    }
    fn IsImportRule(&self) -> bool {
        StyleRuleBase::IsImportRule(self)
    }
    fn IsNamespaceRule(&self) -> bool {
        StyleRuleBase::IsNamespaceRule(self)
    }
}

// cpp: style_rule.cc:929-939
pub fn LayerNameAsString(name_parts: &LayerName) -> String {
    let mut result = Vec::new();
    for part in name_parts {
        if !result.is_empty() {
            result.push(b'.' as u16);
        }
        // AtomicString -> String retains the original UTF-16 content.
        let units: Vec<u16> = (0..part.length()).map(|i| part.at(i)).collect();
        SerializeIdentifierTo(&String::from_utf16(&units), &mut result, false);
    }
    String::from_utf16(&result)
}

// cpp: style_rule.h:837-858
pub fn ReplaceStyleRuleInVector<R>(
    old_rule: &Rc<R>,
    new_rule: Rc<R>,
    position_hint: usize,
    child_rules: &mut [Rc<R>],
) -> usize {
    if position_hint < child_rules.len() && Rc::ptr_eq(&child_rules[position_hint], old_rule) {
        child_rules[position_hint] = new_rule;
        return position_hint;
    }
    for (i, rule) in child_rules.iter_mut().enumerate() {
        if Rc::ptr_eq(rule, old_rule) {
            *rule = new_rule;
            return i;
        }
    }
    usize::MAX
}

// cpp: style_rule.h:348-359
pub struct StyleRule<D: StyleRuleDependencies> {
    selectors_: D::SelectorList,
    properties_: RefCell<Option<Rc<D::CSSPropertyValueSet>>>,
    lazy_state_: RefCell<Option<Rc<D::CSSLazyParsingState>>>,
    child_rules_: RefCell<Option<Vec<Rc<StyleRuleBase<D>>>>>,
    mixin_parameter_bindings_: Option<Rc<D::MixinParameterBindings>>,
    lazy_offset_: usize,
}

impl<D> crate::css_selector::CSSSelectorParentRule for StyleRule<D>
where
    D: StyleRuleDependencies<SelectorList = crate::css_selector_list::CSSSelectorList>,
{
    fn Selectors(&self) -> &crate::css_selector_list::CSSSelectorList {
        self.Selectors()
    }
}

impl<D: StyleRuleDependencies> StyleRule<D> {
    // cpp: style_rule.h:207-261; style_rule.cc:482-517
    pub fn Create(
        selectors: D::SelectorList,
        properties: Rc<D::CSSPropertyValueSet>,
        mixin_parameter_bindings: Option<Rc<D::MixinParameterBindings>>,
    ) -> Self {
        Self {
            selectors_: selectors,
            properties_: RefCell::new(Some(properties)),
            lazy_state_: RefCell::new(None),
            child_rules_: RefCell::new(None),
            mixin_parameter_bindings_: mixin_parameter_bindings,
            lazy_offset_: 0,
        }
    }
    pub fn CreateLazy(
        selectors: D::SelectorList,
        lazy_state: Rc<D::CSSLazyParsingState>,
        lazy_offset: usize,
    ) -> Self {
        Self {
            selectors_: selectors,
            properties_: RefCell::new(None),
            lazy_state_: RefCell::new(Some(lazy_state)),
            child_rules_: RefCell::new(None),
            mixin_parameter_bindings_: None,
            lazy_offset_: lazy_offset,
        }
    }
    // Source intentionally allows incomplete construction until SetProperties.
    pub fn CreateWithoutProperties(selectors: D::SelectorList) -> Self {
        Self {
            selectors_: selectors,
            properties_: RefCell::new(None),
            lazy_state_: RefCell::new(None),
            child_rules_: RefCell::new(None),
            mixin_parameter_bindings_: None,
            lazy_offset_: 0,
        }
    }
    // cpp: style_rule.cc:509-517: source does NOT transfer mixin bindings.
    pub fn CreateWithSelectors(selectors: D::SelectorList, other: Self) -> Self {
        Self {
            selectors_: selectors,
            properties_: other.properties_,
            lazy_state_: other.lazy_state_,
            child_rules_: other.child_rules_,
            mixin_parameter_bindings_: None,
            lazy_offset_: other.lazy_offset_,
        }
    }
    // cpp: style_rule.h:265-268
    pub fn SetProperties(&self, properties: Rc<D::CSSPropertyValueSet>) {
        debug_assert!(self.properties_.borrow().is_none());
        *self.properties_.borrow_mut() = Some(properties);
    }
    // Borrow the actual selector storage for the CSSSelectorParentRule adapter.
    pub fn Selectors(&self) -> &D::SelectorList {
        &self.selectors_
    }
    // cpp: style_rule.h:271-291
    pub fn FirstSelector(&self) -> &<D::SelectorList as StyleRuleSelectorList>::CSSSelector {
        self.selectors_.FirstSelector()
    }
    pub fn SelectorAt(
        &self,
        index: usize,
    ) -> &<D::SelectorList as StyleRuleSelectorList>::CSSSelector {
        self.selectors_.SelectorAt(index)
    }
    pub fn MutableSelectorAt(
        &mut self,
        index: usize,
    ) -> &mut <D::SelectorList as StyleRuleSelectorList>::CSSSelector {
        self.selectors_.MutableSelectorAt(index)
    }
    pub fn SelectorIndex(
        &self,
        selector: &<D::SelectorList as StyleRuleSelectorList>::CSSSelector,
    ) -> usize {
        self.selectors_.SelectorIndex(selector)
    }
    pub fn IndexOfNextSelectorAfter(&self, index: usize) -> usize {
        let current = self.SelectorAt(index);
        match self.selectors_.NextSelector(current) {
            None => usize::MAX,
            Some(next) => self.SelectorIndex(next),
        }
    }
    pub fn SelectorsText(&self) -> String {
        self.selectors_.SelectorsText()
    }
    // cpp: style_rule.cc:520-527
    pub fn Properties(&self) -> Rc<D::CSSPropertyValueSet> {
        if self.properties_.borrow().is_none() {
            let properties = {
                let state = self.lazy_state_.borrow();
                D::ParseDeclarationListForLazyStyle(
                    state
                        .as_ref()
                        .expect("incomplete StyleRule: no lazy state or properties"),
                    self.lazy_offset_,
                )
            };
            *self.properties_.borrow_mut() = Some(properties);
            self.lazy_state_.borrow_mut().take();
        }
        Rc::clone(self.properties_.borrow().as_ref().unwrap())
    }
    // cpp: style_rule.cc:542-548
    pub fn MutableProperties(&self) -> Rc<D::CSSPropertyValueSet> {
        let properties = self.Properties();
        if !properties.IsMutable() {
            *self.properties_.borrow_mut() = Some(properties.MutableCopy());
        }
        let properties = Rc::clone(self.properties_.borrow().as_ref().unwrap());
        debug_assert!(properties.IsMutable());
        properties
    }
    // cpp: style_rule.cc:577-586
    pub fn PropertiesHaveFailedOrCanceledSubresources(&self) -> bool {
        self.properties_
            .borrow()
            .as_ref()
            .is_some_and(|p| p.HasFailedOrCanceledSubresources())
    }
    pub fn HasParsedProperties(&self) -> bool {
        debug_assert!(self.lazy_state_.borrow().is_some() || self.properties_.borrow().is_some());
        debug_assert!(self.lazy_state_.borrow().is_none() || self.properties_.borrow().is_none());
        self.lazy_state_.borrow().is_none()
    }
    // cpp: style_rule.h:303-332
    pub fn ChildRules(&self) -> Option<Ref<'_, Vec<Rc<StyleRuleBase<D>>>>> {
        Ref::filter_map(self.child_rules_.borrow(), |children| children.as_ref()).ok()
    }
    pub fn ChildRulesMut(&mut self) -> Option<RefMut<'_, Vec<Rc<StyleRuleBase<D>>>>> {
        RefMut::filter_map(self.child_rules_.borrow_mut(), |children| children.as_mut()).ok()
    }
    pub fn GetMixinParameterBindings(&self) -> Option<&Rc<D::MixinParameterBindings>> {
        self.mixin_parameter_bindings_.as_ref()
    }
    pub fn EnsureChildRules(&mut self) {
        if self.child_rules_.get_mut().is_none() {
            *self.child_rules_.get_mut() = Some(Vec::new());
        }
    }
    pub fn AddChildRule(&self, child: Rc<StyleRuleBase<D>>) {
        self.child_rules_
            .borrow_mut()
            .get_or_insert_with(Vec::new)
            .push(child);
    }
    /// Rust ownership equivalent of moving `*ChildRules()` out of Chromium's
    /// Oilpan-owned fake parent after parsing @result/@apply/@contents. Taking
    /// the vector breaks the otherwise cyclic `Rc` edge while selectors keep
    /// the same parent allocation alive.
    pub fn TakeChildRules(&self) -> Vec<Rc<StyleRuleBase<D>>> {
        self.child_rules_.borrow_mut().take().unwrap_or_default()
    }
    // cpp: style_rule.cc:550-558
    pub fn ReplaceChildRuleIfExists(
        &mut self,
        old_rule: &Rc<StyleRuleBase<D>>,
        new_rule: Rc<StyleRuleBase<D>>,
        position_hint: usize,
    ) -> usize {
        match self.child_rules_.get_mut().as_mut() {
            Some(children) => ReplaceStyleRuleInVector(old_rule, new_rule, position_hint, children),
            None => usize::MAX,
        }
    }
}

// cpp: style_rule.h:398-422; style_rule.cc:895-921
pub struct StyleRuleGroup<D: StyleRuleDependencies> {
    type_: RuleType,
    child_rules_: Vec<Rc<StyleRuleBase<D>>>,
}
impl<D: StyleRuleDependencies> StyleRuleGroup<D> {
    fn new(type_: RuleType, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            type_,
            child_rules_: rules,
        }
    }
    pub fn GetType(&self) -> RuleType {
        self.type_
    }
    pub fn ChildRules(&self) -> &Vec<Rc<StyleRuleBase<D>>> {
        &self.child_rules_
    }
    pub fn ChildRulesMut(&mut self) -> &mut Vec<Rc<StyleRuleBase<D>>> {
        &mut self.child_rules_
    }
    pub fn ReplaceChildRuleIfExists(
        &mut self,
        old_rule: &Rc<StyleRuleBase<D>>,
        new_rule: Rc<StyleRuleBase<D>>,
        position_hint: usize,
    ) -> usize {
        ReplaceStyleRuleInVector(old_rule, new_rule, position_hint, &mut self.child_rules_)
    }
}
// cpp: style_rule.h:509-523; style_rule.cc:1020-1027
pub struct StyleRuleCondition<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    condition_text_: String,
}
impl<D: StyleRuleDependencies> StyleRuleCondition<D> {
    fn new(type_: RuleType, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(type_, rules),
            condition_text_: String::default(),
        }
    }
    fn with_text(
        type_: RuleType,
        condition_text: String,
        rules: Vec<Rc<StyleRuleBase<D>>>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(type_, rules),
            condition_text_: condition_text,
        }
    }
    pub fn ConditionText(&self) -> String {
        self.condition_text_.clone()
    }
    pub fn Group(&self) -> &StyleRuleGroup<D> {
        &self.group_
    }
    pub fn GroupMut(&mut self) -> &mut StyleRuleGroup<D> {
        &mut self.group_
    }
}

// cpp: style_rule.h:362-397,468-508; style_rule.cc:823-881,978-1013
// The base pointer changes to a MutableCopy only when the real store is immutable.
fn EnsureMutable<P: StyleRulePropertySet>(properties: &mut Rc<P>) -> Rc<P> {
    if !properties.IsMutable() {
        *properties = properties.MutableCopy();
    }
    debug_assert!(properties.IsMutable());
    Rc::clone(properties)
}

// cpp: style_rule.h:362-374; style_rule.cc:867-879
pub struct StyleRuleFontFace<D: StyleRuleDependencies> {
    properties_: Rc<D::CSSPropertyValueSet>,
}
impl<D: StyleRuleDependencies> StyleRuleFontFace<D> {
    pub fn new(properties: Rc<D::CSSPropertyValueSet>) -> Self {
        Self {
            properties_: properties,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(other.properties_.MutableCopy())
    }
    pub fn Properties(&self) -> &D::CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> Rc<D::CSSPropertyValueSet> {
        EnsureMutable(&mut self.properties_)
    }
}
// cpp: style_rule.h:376-393; style_rule.cc:823-860
pub struct StyleRuleProperty<D: StyleRuleDependencies> {
    name_: String,
    properties_: Rc<D::CSSPropertyValueSet>,
}
impl<D: StyleRuleDependencies> StyleRuleProperty<D> {
    pub fn new(name: String, properties: Rc<D::CSSPropertyValueSet>) -> Self {
        Self {
            name_: name,
            properties_: properties,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(other.name_.clone(), other.properties_.MutableCopy())
    }
    pub fn Properties(&self) -> &D::CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> Rc<D::CSSPropertyValueSet> {
        EnsureMutable(&mut self.properties_)
    }
    pub fn GetName(&self) -> &String {
        &self.name_
    }
    pub fn GetSyntax(
        &self,
    ) -> Option<Rc<<D::CSSPropertyValueSet as StyleRulePropertySet>::CSSValue>> {
        self.properties_.GetPropertyCSSValue(CSSPropertyID::kSyntax)
    }
    pub fn Inherits(
        &self,
    ) -> Option<Rc<<D::CSSPropertyValueSet as StyleRulePropertySet>::CSSValue>> {
        self.properties_
            .GetPropertyCSSValue(CSSPropertyID::kInherits)
    }
    pub fn GetInitialValue(
        &self,
    ) -> Option<Rc<<D::CSSPropertyValueSet as StyleRulePropertySet>::CSSValue>> {
        self.properties_
            .GetPropertyCSSValue(CSSPropertyID::kInitialValue)
    }
    pub fn SetNameText(
        &mut self,
        _execution_context: Option<&D::ExecutionContext>,
        name_text: &String,
    ) -> bool {
        debug_assert!(!name_text.IsNull());
        let name = D::ParseCustomPropertyName(name_text);
        if name.IsNull() {
            return false;
        }
        self.name_ = name;
        true
    }
}
// cpp: style_rule.h:423-435; style_rule.cc:886-888
pub struct StyleRuleScope<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    style_scope_: Rc<D::StyleScope>,
}
impl<D: StyleRuleDependencies> StyleRuleScope<D> {
    pub fn new(style_scope: Rc<D::StyleScope>, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kScope, rules),
            style_scope_: style_scope,
        }
    }
    pub fn GetStyleScope(&self) -> &D::StyleScope {
        &self.style_scope_
    }
    pub fn StyleScopeHandle(&self) -> Rc<D::StyleScope> {
        self.style_scope_.clone()
    }
}
// cpp: style_rule.h:437-453; style_rule.cc:941-949,955-957
pub struct StyleRuleLayerBlock<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    name_: LayerName,
}
impl<D: StyleRuleDependencies> StyleRuleLayerBlock<D> {
    pub fn new(name: LayerName, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kLayerBlock, rules),
            name_: name,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(other.name_.clone(), rules)
    }
    pub fn GetName(&self) -> &LayerName {
        &self.name_
    }
    pub fn GetNameAsString(&self) -> String {
        LayerNameAsString(&self.name_)
    }
}
// cpp: style_rule.h:454-467; style_rule.cc:959-963,970-976
#[derive(Clone)]
pub struct StyleRuleLayerStatement {
    names_: Vec<LayerName>,
}
impl StyleRuleLayerStatement {
    pub fn new(names: Vec<LayerName>) -> Self {
        Self { names_: names }
    }
    pub fn GetNames(&self) -> &Vec<LayerName> {
        &self.names_
    }
    pub fn GetNamesAsStrings(&self) -> Vec<String> {
        self.names_.iter().map(LayerNameAsString).collect()
    }
}
// cpp: style_rule.h:468-489; style_rule.cc:978-990
pub struct StyleRulePage<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    properties_: Rc<D::CSSPropertyValueSet>,
    selector_list_: Rc<D::SelectorList>,
}
impl<D: StyleRuleDependencies> StyleRulePage<D> {
    pub fn new(
        selector_list: Rc<D::SelectorList>,
        properties: Rc<D::CSSPropertyValueSet>,
        child_rules: Vec<Rc<StyleRuleBase<D>>>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kPage, child_rules),
            properties_: properties,
            selector_list_: selector_list,
        }
    }
    pub fn Selector(&self) -> &<D::SelectorList as StyleRuleSelectorList>::CSSSelector {
        self.selector_list_.FirstSelector()
    }
    pub fn SelectorList(&self) -> &D::SelectorList {
        &self.selector_list_
    }
    pub fn Properties(&self) -> &D::CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> Rc<D::CSSPropertyValueSet> {
        EnsureMutable(&mut self.properties_)
    }
    pub fn WrapperAdoptSelectorList(&mut self, selectors: Rc<D::SelectorList>) {
        self.selector_list_ = selectors;
    }
}
// cpp: style_rule.h:491-507; style_rule.cc:998-1013
pub struct StyleRulePageMargin<D: StyleRuleDependencies> {
    id_: CSSAtRuleID,
    properties_: Rc<D::CSSPropertyValueSet>,
}
impl<D: StyleRuleDependencies> StyleRulePageMargin<D> {
    pub fn new(id: CSSAtRuleID, properties: Rc<D::CSSPropertyValueSet>) -> Self {
        Self {
            id_: id,
            properties_: properties,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(other.id_, other.properties_.MutableCopy())
    }
    pub fn ID(&self) -> CSSAtRuleID {
        self.id_
    }
    pub fn Properties(&self) -> &D::CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> Rc<D::CSSPropertyValueSet> {
        EnsureMutable(&mut self.properties_)
    }
}
// cpp: style_rule.h:526-543; style_rule.cc:1029-1035
pub struct StyleRuleMedia<D: StyleRuleDependencies> {
    condition_: StyleRuleCondition<D>,
    media_queries_: Option<Rc<D::MediaQuerySet>>,
}
impl<D: StyleRuleDependencies> StyleRuleMedia<D> {
    pub fn new(media: Option<Rc<D::MediaQuerySet>>, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            condition_: StyleRuleCondition::new(RuleType::kMedia, rules),
            media_queries_: media,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(other.media_queries_.clone(), rules)
    }
    pub fn MediaQueries(&self) -> Option<&D::MediaQuerySet> {
        self.media_queries_.as_deref()
    }
    pub fn SetMediaQueries(&mut self, media_queries: Option<Rc<D::MediaQuerySet>>) {
        self.media_queries_ = media_queries;
    }
}
// cpp: style_rule.h:545-563; style_rule.cc:1042-1069
pub struct StyleRuleSupports<D: StyleRuleDependencies> {
    condition_: StyleRuleCondition<D>,
    condition_is_supported_: bool,
}
impl<D: StyleRuleDependencies> StyleRuleSupports<D> {
    pub fn new(
        condition_text: String,
        condition_is_supported: bool,
        rules: Vec<Rc<StyleRuleBase<D>>>,
    ) -> Self {
        Self {
            condition_: StyleRuleCondition::with_text(RuleType::kSupports, condition_text, rules),
            condition_is_supported_: condition_is_supported,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(
            other.condition_.condition_text_.clone(),
            other.condition_is_supported_,
            rules,
        )
    }
    pub fn ConditionIsSupported(&self) -> bool {
        self.condition_is_supported_
    }
}
// cpp: style_rule.h:565-588; style_rule.cc:1071-1123
pub struct StyleRuleContainer<D: StyleRuleDependencies> {
    condition_: StyleRuleCondition<D>,
    container_query_set_: Rc<D::ContainerQuerySet>,
}
impl<D: StyleRuleDependencies> StyleRuleContainer<D> {
    pub fn new(
        container_query_set: Rc<D::ContainerQuerySet>,
        rules: Vec<Rc<StyleRuleBase<D>>>,
    ) -> Self {
        Self {
            condition_: StyleRuleCondition::with_text(
                RuleType::kContainer,
                D::ContainerQuerySetToString(&container_query_set),
                rules,
            ),
            container_query_set_: container_query_set,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(Rc::clone(&other.container_query_set_), rules)
    }
    pub fn GetContainerQuerySet(&self) -> &D::ContainerQuerySet {
        &self.container_query_set_
    }
}
// cpp: style_rule.h:590-609; style_rule.cc:1130-1140,1147-1160
pub struct StyleRuleNavigation<D: StyleRuleDependencies> {
    condition_: StyleRuleCondition<D>,
    navigation_query_: Rc<D::NavigationQuery>,
}
impl<D: StyleRuleDependencies> StyleRuleNavigation<D> {
    pub fn new(query: Rc<D::NavigationQuery>, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            condition_: StyleRuleCondition::new(RuleType::kNavigation, rules),
            navigation_query_: query,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(Rc::clone(&other.navigation_query_), rules)
    }
    pub fn GetNavigationQuery(&self) -> &D::NavigationQuery {
        &self.navigation_query_
    }
}
// cpp: style_rule.h:610-623; style_rule.cc:1162-1164
pub struct StyleRuleStartingStyle<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
}
impl<D: StyleRuleDependencies> StyleRuleStartingStyle<D> {
    pub fn new(rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kStartingStyle, rules),
        }
    }
    pub fn CopyWithRules(_other: &Self, rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(rules)
    }
}
// cpp: style_rule.h:624-634
pub struct StyleRuleCharset;
impl StyleRuleCharset {
    pub fn new() -> Self {
        Self
    }
}

// cpp: style_rule.h:637-647
pub struct StyleRuleFunctionParameter<D: StyleRuleDependencies> {
    pub name: String,
    pub r#type: D::CSSSyntaxDefinition,
    pub default_value: Option<Rc<D::CSSVariableData>>,
}
impl<D: StyleRuleDependencies> Clone for StyleRuleFunctionParameter<D> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            r#type: self.r#type.clone(),
            default_value: self.default_value.clone(),
        }
    }
}
// cpp: style_rule.h:635-690; style_rule.cc:1170-1178
pub struct StyleRuleFunction<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    name_: AtomicString,
    parameters_: Vec<StyleRuleFunctionParameter<D>>,
    return_type_: D::CSSSyntaxDefinition,
}
impl<D: StyleRuleDependencies> StyleRuleFunction<D> {
    pub fn new(
        name: AtomicString,
        parameters: Vec<StyleRuleFunctionParameter<D>>,
        child_rules: Vec<Rc<StyleRuleBase<D>>>,
        return_type: D::CSSSyntaxDefinition,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kFunction, child_rules),
            name_: name,
            parameters_: parameters,
            return_type_: return_type,
        }
    }
    pub fn Name(&self) -> &AtomicString {
        &self.name_
    }
    pub fn GetParameters(&self) -> &Vec<StyleRuleFunctionParameter<D>> {
        &self.parameters_
    }
    pub fn GetReturnType(&self) -> &D::CSSSyntaxDefinition {
        &self.return_type_
    }
}
// cpp: style_rule.h:692-714; style_rule.cc:1185-1197
pub struct StyleRuleMixin<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    name_: AtomicString,
    parameters_: Vec<StyleRuleFunctionParameter<D>>,
}
impl<D: StyleRuleDependencies> StyleRuleMixin<D> {
    pub fn new(
        name: AtomicString,
        parameters: Vec<StyleRuleFunctionParameter<D>>,
        child_rules: Vec<Rc<StyleRuleBase<D>>>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kMixin, child_rules),
            name_: name,
            parameters_: parameters,
        }
    }
    pub fn CopyWithRules(other: &Self, child_rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(other.name_.clone(), other.parameters_.clone(), child_rules)
    }
    pub fn GetName(&self) -> &AtomicString {
        &self.name_
    }
    pub fn GetParameters(&self) -> &Vec<StyleRuleFunctionParameter<D>> {
        &self.parameters_
    }
}
// cpp: style_rule.h:715-724; style_rule.cc:1204-1210
pub struct StyleRuleResult<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
}
impl<D: StyleRuleDependencies> StyleRuleResult<D> {
    pub fn new(child_rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kResult, child_rules),
        }
    }
    pub fn CopyWithRules(_other: &Self, child_rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(child_rules)
    }
}
// cpp: style_rule.h:725-742; style_rule.cc:1215-1228
pub struct StyleRulePrivate<D: StyleRuleDependencies> {
    private_variables_: Vec<Rc<D::CSSPrivateVariable>>,
}
impl<D: StyleRuleDependencies> StyleRulePrivate<D> {
    pub fn new(private_variables: Vec<Rc<D::CSSPrivateVariable>>) -> Self {
        Self {
            private_variables_: private_variables,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(
            other
                .private_variables_
                .iter()
                .map(|variable| D::CopyPrivateVariable(variable))
                .collect(),
        )
    }
    pub fn GetPrivateVariables(&self) -> &Vec<Rc<D::CSSPrivateVariable>> {
        &self.private_variables_
    }
}
// cpp: style_rule.h:744-782; style_rule.cc:1235-1241
pub struct StyleRuleApplyMixin<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
    name_: AtomicString,
    arguments_: Vec<Option<Rc<D::CSSVariableData>>>,
    has_contents_block_: bool,
}
impl<D: StyleRuleDependencies> StyleRuleApplyMixin<D> {
    pub fn WithContents(
        name: AtomicString,
        arguments: Vec<Option<Rc<D::CSSVariableData>>>,
        child_rules: Vec<Rc<StyleRuleBase<D>>>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kApplyMixin, child_rules),
            name_: name,
            arguments_: arguments,
            has_contents_block_: true,
        }
    }
    pub fn WithoutContents(
        name: AtomicString,
        arguments: Vec<Option<Rc<D::CSSVariableData>>>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kApplyMixin, Vec::new()),
            name_: name,
            arguments_: arguments,
            has_contents_block_: false,
        }
    }
    pub fn CopyWithRules(other: &Self, child_rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kApplyMixin, child_rules),
            name_: other.name_.clone(),
            arguments_: other.arguments_.clone(),
            has_contents_block_: other.has_contents_block_,
        }
    }
    pub fn GetName(&self) -> &AtomicString {
        &self.name_
    }
    pub fn GetArguments(&self) -> &Vec<Option<Rc<D::CSSVariableData>>> {
        &self.arguments_
    }
    pub fn HasContentsBlock(&self) -> bool {
        self.has_contents_block_
    }
}
// cpp: style_rule.h:793-803; style_rule.cc:1248-1251
pub struct StyleRuleContentsStatement<D: StyleRuleDependencies> {
    group_: StyleRuleGroup<D>,
}
impl<D: StyleRuleDependencies> StyleRuleContentsStatement<D> {
    pub fn new(child_rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kContents, child_rules),
        }
    }
    pub fn CopyWithRules(_other: &Self, child_rules: Vec<Rc<StyleRuleBase<D>>>) -> Self {
        Self::new(child_rules)
    }
}
// cpp: style_rule.h:806-833; style_rule.cc:1258-1269
pub struct StyleRuleCustomMedia<D: StyleRuleDependencies> {
    name_: AtomicString,
    media_query_value_: Option<Rc<D::MediaQuerySet>>,
    boolean_value_: bool,
}
impl<D: StyleRuleDependencies> StyleRuleCustomMedia<D> {
    pub fn FromMediaQuery(name: AtomicString, media_query_set: Rc<D::MediaQuerySet>) -> Self {
        Self {
            name_: name,
            media_query_value_: Some(media_query_set),
            boolean_value_: false,
        }
    }
    pub fn FromBoolean(name: AtomicString, value: bool) -> Self {
        Self {
            name_: name,
            media_query_value_: None,
            boolean_value_: value,
        }
    }
    pub fn GetName(&self) -> String {
        AtomicStringAsString(&self.name_)
    }
    pub fn IsMediaQueryValue(&self) -> bool {
        self.media_query_value_.is_some()
    }
    pub fn IsBooleanValue(&self) -> bool {
        !self.IsMediaQueryValue()
    }
    pub fn GetMediaQueryValue(&self) -> &D::MediaQuerySet {
        assert!(self.IsMediaQueryValue());
        self.media_query_value_.as_deref().unwrap()
    }
    pub fn GetBooleanValue(&self) -> bool {
        assert!(self.IsBooleanValue());
        self.boolean_value_
    }
    pub fn SetMediaQueries(&mut self, media_queries: Rc<D::MediaQuerySet>) {
        self.media_query_value_ = Some(media_queries);
    }
}

impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleScope<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleScope<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleLayerBlock<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleLayerBlock<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRulePage<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRulePage<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleStartingStyle<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleStartingStyle<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleFunction<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleFunction<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleMixin<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleMixin<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleResult<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleResult<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleApplyMixin<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleApplyMixin<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleContentsStatement<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleContentsStatement<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleMedia<D> {
    type Target = StyleRuleCondition<D>;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleMedia<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleSupports<D> {
    type Target = StyleRuleCondition<D>;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleSupports<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleContainer<D> {
    type Target = StyleRuleCondition<D>;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleContainer<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleNavigation<D> {
    type Target = StyleRuleCondition<D>;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleNavigation<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl<D: StyleRuleDependencies> std::ops::Deref for StyleRuleCondition<D> {
    type Target = StyleRuleGroup<D>;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl<D: StyleRuleDependencies> std::ops::DerefMut for StyleRuleCondition<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}

fn AtomicStringAsString(value: &AtomicString) -> String {
    if value.IsNull() {
        return String::default();
    }
    String::from_utf16(&(0..value.length()).map(|i| value.at(i)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    // Fixtures exercise rule ownership/control only; they do not parse CSS or
    // replace production CSSSelector/CSSValue implementations. Unused parser
    // and data dependencies are uninhabited and cannot be constructed.
    #[derive(Clone)]
    enum UnusedDependency {}
    struct SelectorFixture([u32; 3], Option<std::rc::Weak<StyleRule<Dependencies>>>);
    impl StyleRuleSelectorList for SelectorFixture {
        type CSSSelector = u32;
        fn FirstSelector(&self) -> &u32 {
            &self.0[0]
        }
        fn SelectorAt(&self, index: usize) -> &u32 {
            &self.0[index]
        }
        fn MutableSelectorAt(&mut self, index: usize) -> &mut u32 {
            &mut self.0[index]
        }
        fn SelectorIndex(&self, selector: &u32) -> usize {
            self.0
                .iter()
                .position(|slot| std::ptr::eq(slot, selector))
                .unwrap()
        }
        fn NextSelector(&self, selector: &u32) -> Option<&u32> {
            self.0.get(self.SelectorIndex(selector) + 1)
        }
        fn SelectorsText(&self) -> String {
            panic!("unmapped fixture serialization must not run")
        }
    }
    struct PropertyFixture {
        mutable: bool,
        failed: bool,
        copy_count: Rc<Cell<u32>>,
    }
    impl StyleRulePropertySet for PropertyFixture {
        type CSSValue = UnusedDependency;
        fn IsMutable(&self) -> bool {
            self.mutable
        }
        fn MutableCopy(&self) -> Rc<Self> {
            self.copy_count.set(self.copy_count.get() + 1);
            Rc::new(Self {
                mutable: true,
                failed: self.failed,
                copy_count: Rc::clone(&self.copy_count),
            })
        }
        fn HasFailedOrCanceledSubresources(&self) -> bool {
            self.failed
        }
        fn GetPropertyCSSValue(&self, _id: CSSPropertyID) -> Option<Rc<Self::CSSValue>> {
            panic!("fixture CSSValue lookup must not run")
        }
    }
    struct LazyFixture {
        calls: Rc<Cell<u32>>,
        properties: Rc<PropertyFixture>,
    }
    struct BindingFixture(u8);
    struct PrivateFixture(u8);
    struct MediaFixture(u8);
    struct NestedFixture {
        nesting: CSSNestingType,
        inner: Rc<StyleRule<Dependencies>>,
    }
    struct ScopeFixture {
        rule: Option<Rc<StyleRule<Dependencies>>>,
    }
    struct Dependencies;
    impl StyleRuleDependencies for Dependencies {
        type SelectorList = SelectorFixture;
        type CSSPropertyValueSet = PropertyFixture;
        type CSSLazyParsingState = LazyFixture;
        type MixinParameterBindings = BindingFixture;
        type StyleScope = ScopeFixture;
        type MediaQuerySet = MediaFixture;
        type ContainerQuerySet = UnusedDependency;
        type ContainerQuery = UnusedDependency;
        type ConditionalExpNode = UnusedDependency;
        type NavigationQuery = UnusedDependency;
        type CSSSyntaxDefinition = u8;
        type CSSVariableData = UnusedDependency;
        type CSSPrivateVariable = PrivateFixture;
        type ExecutionContext = UnusedDependency;
        type StyleRuleImport = UnusedDependency;
        type StyleRuleFontPaletteValues = UnusedDependency;
        type StyleRuleFontFeatureValues = UnusedDependency;
        type StyleRuleFontFeature = UnusedDependency;
        type StyleRuleKeyframes = UnusedDependency;
        type StyleRuleKeyframe = UnusedDependency;
        type StyleRuleNestedDeclarations = NestedFixture;
        type StyleRuleFunctionDeclarations = UnusedDependency;
        type StyleRuleNamespace = UnusedDependency;
        type StyleRuleCounterStyle = UnusedDependency;
        type StyleRuleViewTransition = UnusedDependency;
        type StyleRulePositionTry = UnusedDependency;
        type StyleRuleLocation = UnusedDependency;
        fn ParseDeclarationListForLazyStyle(
            state: &LazyFixture,
            offset: usize,
        ) -> Rc<PropertyFixture> {
            assert_eq!(offset, 9);
            state.calls.set(state.calls.get() + 1);
            Rc::clone(&state.properties)
        }
        fn ParseCustomPropertyName(_text: &String) -> String {
            panic!("unused name parser")
        }
        fn ConsumeSupportsCondition(_context: &UnusedDependency, _text: &String) -> bool {
            panic!("unused supports parser")
        }
        fn ContainerQuerySetToString(_set: &UnusedDependency) -> String {
            panic!("unused query set")
        }
        fn ParseContainerQuerySet(
            _context: &UnusedDependency,
            _text: &String,
        ) -> Option<Rc<UnusedDependency>> {
            panic!("unused query parser")
        }
        fn SingleContainerQuery(_set: &UnusedDependency) -> Option<&UnusedDependency> {
            panic!("unused single query")
        }
        fn ParseContainerCondition(
            _context: &UnusedDependency,
            _text: &String,
        ) -> Option<Rc<UnusedDependency>> {
            panic!("unused condition parser")
        }
        fn SerializeContainerCondition(_node: &UnusedDependency) -> String {
            panic!("unused condition serializer")
        }
        fn ContainerQuerySelectorName(_query: &UnusedDependency) -> AtomicString {
            panic!("unused query selector")
        }
        fn NewContainerQuery(
            _name: AtomicString,
            _node: Rc<UnusedDependency>,
        ) -> Rc<UnusedDependency> {
            panic!("unused query constructor")
        }
        fn NewContainerQuerySet(_queries: Vec<Rc<UnusedDependency>>) -> Rc<UnusedDependency> {
            panic!("unused query set constructor")
        }
        fn ParseNavigationQuery(_text: &String) -> Option<Rc<UnusedDependency>> {
            panic!("unused navigation parser")
        }
        fn CopyPrivateVariable(variable: &PrivateFixture) -> Rc<PrivateFixture> {
            Rc::new(PrivateFixture(variable.0))
        }
    }
    fn property(mutable: bool, failed: bool) -> Rc<PropertyFixture> {
        Rc::new(PropertyFixture {
            mutable,
            failed,
            copy_count: Rc::new(Cell::new(0)),
        })
    }
    fn layer(name: &str) -> Rc<StyleRuleBase<Dependencies>> {
        Rc::new(StyleRuleBase::LayerStatement(StyleRuleLayerStatement::new(
            vec![vec![AtomicString::from_str(name)]],
        )))
    }
    #[test]
    fn lazy_parse_and_mutable_copy_preserve_original_property_identity() {
        let properties = property(false, true);
        let calls = Rc::new(Cell::new(0));
        let lazy = Rc::new(LazyFixture {
            calls: Rc::clone(&calls),
            properties: Rc::clone(&properties),
        });
        let weak_lazy = Rc::downgrade(&lazy);
        let mut rule =
            StyleRule::<Dependencies>::CreateLazy(SelectorFixture([4, 5, 6], None), lazy, 9);
        assert!(!rule.HasParsedProperties());
        assert!(!rule.PropertiesHaveFailedOrCanceledSubresources());
        assert_eq!(calls.get(), 0);
        assert!(Rc::ptr_eq(&rule.Properties(), &properties));
        assert!(weak_lazy.upgrade().is_none());
        assert!(rule.HasParsedProperties());
        assert!(rule.PropertiesHaveFailedOrCanceledSubresources());
        assert!(Rc::ptr_eq(&rule.Properties(), &properties));
        assert_eq!(calls.get(), 1);
        let mutable = rule.MutableProperties();
        assert!(!Rc::ptr_eq(&mutable, &properties));
        assert!(mutable.IsMutable());
        assert_eq!(properties.copy_count.get(), 1);
        assert!(Rc::ptr_eq(&mutable, &rule.MutableProperties()));
        assert_eq!(properties.copy_count.get(), 1);
        assert_eq!(rule.IndexOfNextSelectorAfter(0), 1);
        assert_eq!(rule.IndexOfNextSelectorAfter(2), usize::MAX);
        *rule.MutableSelectorAt(1) = 90;
        assert_eq!(*rule.SelectorAt(1), 90);
    }
    #[test]
    fn moved_style_drops_bindings_but_retains_lazy_state_and_children() {
        let properties = property(true, false);
        let binding = Rc::new(BindingFixture(8));
        let original = StyleRule::<Dependencies>::Create(
            SelectorFixture([1, 2, 3], None),
            Rc::clone(&properties),
            Some(binding),
        );
        assert_eq!(original.GetMixinParameterBindings().unwrap().0, 8);
        let child = layer("base");
        original.AddChildRule(Rc::clone(&child));
        let moved = StyleRule::CreateWithSelectors(SelectorFixture([8, 9, 10], None), original);
        assert!(moved.GetMixinParameterBindings().is_none());
        assert!(Rc::ptr_eq(&moved.Properties(), &properties));
        assert!(Rc::ptr_eq(&moved.ChildRules().unwrap()[0], &child));
        assert_eq!(*moved.FirstSelector(), 8);
    }
    #[test]
    fn inherited_classification_and_mixin_contents_remain_distinct() {
        let starting =
            StyleRuleBase::<Dependencies>::StartingStyle(StyleRuleStartingStyle::new(Vec::new()));
        assert!(starting.IsConditionRule());
        assert!(starting.AsCondition().is_none());
        assert!(starting.AsGroup().is_some());
        let media = StyleRuleBase::<Dependencies>::Media(StyleRuleMedia::new(None, Vec::new()));
        assert!(media.IsConditionRule());
        assert!(media.AsCondition().is_some());
        let empty = StyleRuleApplyMixin::<Dependencies>::WithContents(
            AtomicString::from_str("--m"),
            Vec::new(),
            Vec::new(),
        );
        let missing = StyleRuleApplyMixin::<Dependencies>::WithoutContents(
            AtomicString::from_str("--m"),
            Vec::new(),
        );
        assert!(empty.HasContentsBlock());
        assert!(!missing.HasContentsBlock());
        assert!(StyleRuleApplyMixin::CopyWithRules(&empty, Vec::new()).HasContentsBlock());
        assert!(!StyleRuleApplyMixin::CopyWithRules(&missing, Vec::new()).HasContentsBlock());
        let originals = StyleRulePrivate::<Dependencies>::new(vec![Rc::new(PrivateFixture(19))]);
        let copies = StyleRulePrivate::Copy(&originals);
        assert_eq!(copies.GetPrivateVariables()[0].0, 19);
        assert!(!Rc::ptr_eq(
            &originals.GetPrivateVariables()[0],
            &copies.GetPrivateVariables()[0]
        ));
        let mut custom =
            StyleRuleCustomMedia::<Dependencies>::FromBoolean(AtomicString::from_str("--x"), true);
        assert!(custom.IsBooleanValue() && custom.GetBooleanValue());
        custom.SetMediaQueries(Rc::new(MediaFixture(23)));
        assert!(custom.IsMediaQueryValue());
        assert_eq!(custom.GetMediaQueryValue().0, 23);
        assert!(std::panic::catch_unwind(
            std::panic::AssertUnwindSafe(|| custom.GetBooleanValue())
        )
        .is_err());
        assert_eq!(RuleType::kLocation as u8, 33);
    }
    #[test]
    fn layer_names_use_identifier_serialization_including_empty_part_separator_rule() {
        let names = vec![
            vec![AtomicString::from_str("1st"), AtomicString::from_str("a.b")],
            Vec::new(),
            vec![AtomicString::from_str(""), AtomicString::from_str("tail")],
        ];
        let statement = StyleRuleLayerStatement::new(names);
        let values: Vec<_> = statement
            .GetNamesAsStrings()
            .iter()
            .map(|s| s.Utf8())
            .collect();
        assert_eq!(values, ["\\31 st.a\\.b", "", "tail"]);
    }
}
