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
// are marked individually below. The rule classes hold the concrete property
// store, query sets and scope; Blink classes not translated yet are
// uninhabited. Mixin binding hashing/equality are implemented here; the
// @apply/@contents/@result clone lives with its caller in rule_set.rs.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use style_parser::css_property_value_set::RulePropertySetRef;
use style_parser::css_value::ValueRef;
use crate::css_at_rule_id::CSSAtRuleID;
use crate::css_markup::SerializeIdentifierTo;
use crate::css_property_names::CSSPropertyID;
use crate::css_selector::CSSSelector;
use crate::css_selector_list::{CSSSelectorList, CSSSelectorListRef};
use foundation::{AtomicString, String};
use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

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

// The concrete classes the rule family holds (formerly the associated types of
// a StyleRuleDependencies parameter whose one production instantiation named
// exactly these). Blink classes Rechrom does not translate yet are
// `Unavailable` (uninhabited): CSSParserImpl never constructs such a rule.
use crate::container_query::ContainerQuery as ContainerQueryClass;
use crate::css_property_value_set::CSSPropertyValueSetRuleHandle;
use crate::css_values::{self as values, CSSVariableData};
use crate::parsed_style_sheet::{ConcreteKeyframes, ContainerSet, QuerySet, Unavailable};
use crate::rule_set::{RuleSetConditionalLocals, RuleSetMixinBinding, RuleSetMixinLocals};
use crate::style_rule_font_feature_values::{StyleRuleFontFeature, StyleRuleFontFeatureValues};
use crate::style_rule_import::StyleRuleImport;
use crate::style_rule_keyframe::StyleRuleKeyframe;
use crate::style_rule_namespace::StyleRuleNamespace;
use crate::style_rule_nested_declarations::StyleRuleNestedDeclarations;
use crate::style_scope::StyleScope;
use std::collections::HashMap;
type CSSPropertyValueSet = CSSPropertyValueSetRuleHandle;
type CSSValue = values::Value;
use crate::parsed_style_sheet::CSSLazyParsingState;
type MediaQuerySet = QuerySet;
type ContainerQuerySet = ContainerSet;
pub type ContainerQuery = ContainerQueryClass<values::Value, values::CSSUnparsedDeclarationValue>;
type NavigationQuery = Unavailable;
type CSSSyntaxDefinition = crate::css_syntax_definition::CSSSyntaxDefinition;
type CSSPrivateVariable = Unavailable;
type ExecutionContext = Unavailable;
type StyleRuleFontPaletteValues = Unavailable;
type StyleRuleKeyframes = ConcreteKeyframes;
type StyleRuleFunctionDeclarations =
    crate::style_rule_function_declarations::StyleRuleFunctionDeclarations;
use crate::style_rule_counter_style::StyleRuleCounterStyle;
type StyleRuleViewTransition = Unavailable;
type StyleRulePositionTry = Unavailable;
type StyleRuleLocation = Unavailable;

// cpp: css_property_value_set.cc:874-876 MutableCopy, as the rule classes call it: the
// rule keeps a handle to the new mutable store.
fn MutableCopy(properties: &CSSPropertyValueSet) -> RulePropertySetRef {
    CSSPropertyValueSetRuleHandle::FromMutable(properties.MutableCopy())
}

// cpp: style_rule.h:314-316,356 (MixinParameterBindings, mixin_parameter_bindings.h:26-118). Bound mixin arguments that a
// matched @apply rule carries into the cascade; MatchResult hashes and
// compares them by identity (match_result.h:287-291).
pub struct MixinParameterBindings {
    bindings: HashMap<String, RuleSetMixinBinding>,
    locals: RuleSetMixinLocals,
    conditional_locals: RuleSetConditionalLocals,
    parent: Option<Rc<Self>>,
}
impl MixinParameterBindings {
    pub fn new(
        bindings: HashMap<String, RuleSetMixinBinding>,
        locals: RuleSetMixinLocals,
        conditional_locals: RuleSetConditionalLocals,
        parent: Option<Rc<Self>>,
    ) -> Self {
        Self {
            bindings,
            locals,
            conditional_locals,
            parent,
        }
    }
    pub fn Bindings(&self) -> &HashMap<String, RuleSetMixinBinding> {
        &self.bindings
    }
    pub fn BaseLocals(&self) -> &RuleSetMixinLocals {
        &self.locals
    }
    pub fn ConditionalLocals(&self) -> &RuleSetConditionalLocals {
        &self.conditional_locals
    }
    pub fn Parent(&self) -> Option<Rc<Self>> {
        self.parent.clone()
    }
    // Blink compares and hashes the GC pointer (match_result.h:287-291).
    pub fn Equals(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
    pub fn GetHash(&self) -> u32 {
        let address = self as *const Self as usize;
        (address as u32) ^ ((address as u64 >> 32) as u32)
    }
}

/// Shared across the parsed sheet, ruleset and CSSOM. Each rule keeps its
/// original allocating sheet even when referenced through an imported sheet.
pub type StyleRuleBaseRef = Rc<StyleRuleBase, memory_allocator::MemoryAllocator>;

// cpp: style_rule.h:56-180 (tag is represented by the enum's real payload)
pub enum StyleRuleBase {
    Charset(StyleRuleCharset),
    Style(StyleRuleRef),
    Import(Rc<StyleRuleImport>),
    Media(StyleRuleMedia),
    FontFace(StyleRuleFontFace),
    FontPaletteValues(Rc<StyleRuleFontPaletteValues>),
    FontFeatureValues(Rc<StyleRuleFontFeatureValues>),
    FontFeature(Rc<StyleRuleFontFeature>),
    Page(StyleRulePage),
    PageMargin(StyleRulePageMargin),
    Property(StyleRuleProperty),
    Navigation(StyleRuleNavigation),
    Keyframes(Rc<StyleRuleKeyframes>),
    Keyframe(Rc<StyleRuleKeyframe>),
    LayerBlock(StyleRuleLayerBlock),
    LayerStatement(StyleRuleLayerStatement),
    NestedDeclarations(Rc<StyleRuleNestedDeclarations>),
    FunctionDeclarations(Rc<StyleRuleFunctionDeclarations>),
    Namespace(Rc<StyleRuleNamespace>),
    Container(StyleRuleContainer),
    CounterStyle(Rc<StyleRuleCounterStyle>),
    Scope(StyleRuleScope),
    Supports(StyleRuleSupports),
    StartingStyle(StyleRuleStartingStyle),
    ViewTransition(Rc<StyleRuleViewTransition>),
    Function(StyleRuleFunction),
    Mixin(StyleRuleMixin),
    Result(StyleRuleResult),
    Private(StyleRulePrivate),
    ApplyMixin(StyleRuleApplyMixin),
    Contents(StyleRuleContentsStatement),
    PositionTry(Rc<StyleRulePositionTry>),
    CustomMedia(StyleRuleCustomMedia),
    Location(Rc<StyleRuleLocation>),
}
impl StyleRuleBase {
    // Both views retain the same allocation as selector parent references and
    // RuleSet's typed table; extracting a typed rule never creates a copy.
    pub fn AsStyle(&self) -> Option<&StyleRule> {
        match self {
            Self::Style(rule) => Some(rule),
            _ => None,
        }
    }
    pub fn StyleRef(&self) -> Option<StyleRuleRef> {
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
    pub fn AsGroup(&self) -> Option<&StyleRuleGroup> {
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
    pub fn AsCondition(&self) -> Option<&StyleRuleCondition> {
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
pub fn ReplaceStyleRuleInVector<R, A: std::alloc::Allocator>(
    old_rule: &Rc<R, A>,
    new_rule: Rc<R, A>,
    position_hint: usize,
    child_rules: &mut [Rc<R, A>],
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

/// Shared rules use the same lifetime and owner as their parsed selectors.
pub type StyleRuleRef = Rc<StyleRule, memory_allocator::MemoryAllocator>;

// cpp: style_rule.h:348-359
pub struct StyleRule {
    // Shared with the `&` selectors of nested rules, which store this Rc as
    // their parent (CSSSelector::ParentRule, css_selector.h:975 parent_rule_).
    selectors_: CSSSelectorListRef,
    properties_: RefCell<Option<RulePropertySetRef>>,
    lazy_state_: RefCell<Option<Rc<CSSLazyParsingState>>>,
    child_rules_: RefCell<Option<Vec<StyleRuleBaseRef>>>,
    mixin_parameter_bindings_: style_model::css_module_storage!(Mixins, Option<Rc<MixinParameterBindings>>),
    lazy_offset_: usize,
}

impl StyleRule {
    pub fn IntoRef(self) -> StyleRuleRef {
        let allocator = self.selectors_.allocator().clone();
        Rc::new_in(self, allocator)
    }

    // cpp: style_rule.h:207-261; style_rule.cc:482-517
    pub fn Create(
        selectors: CSSSelectorList,
        properties: RulePropertySetRef,
        mut mixin_parameter_bindings: Option<Rc<MixinParameterBindings>>,
    ) -> Self {
        Self {
            selectors_: selectors.IntoRef(),
            properties_: RefCell::new(Some(properties)),
            lazy_state_: RefCell::new(None),
            child_rules_: RefCell::new(None),
            mixin_parameter_bindings_: std::array::from_fn(|_| mixin_parameter_bindings.take()),
            lazy_offset_: 0,
        }
    }
    pub fn CreateLazy(
        selectors: CSSSelectorList,
        lazy_state: Rc<CSSLazyParsingState>,
        lazy_offset: usize,
    ) -> Self {
        Self {
            selectors_: selectors.IntoRef(),
            properties_: RefCell::new(None),
            lazy_state_: RefCell::new(Some(lazy_state)),
            child_rules_: RefCell::new(None),
            mixin_parameter_bindings_: Default::default(),
            lazy_offset_: lazy_offset,
        }
    }
    // Source intentionally allows incomplete construction until SetProperties.
    pub fn CreateWithoutProperties(selectors: CSSSelectorList) -> Self {
        Self {
            selectors_: selectors.IntoRef(),
            properties_: RefCell::new(None),
            lazy_state_: RefCell::new(None),
            child_rules_: RefCell::new(None),
            mixin_parameter_bindings_: Default::default(),
            lazy_offset_: 0,
        }
    }
    // cpp: style_rule.cc:509-517: source does NOT transfer mixin bindings.
    pub fn CreateWithSelectors(selectors: CSSSelectorList, other: Self) -> Self {
        Self {
            selectors_: selectors.IntoRef(),
            properties_: other.properties_,
            lazy_state_: other.lazy_state_,
            child_rules_: other.child_rules_,
            mixin_parameter_bindings_: Default::default(),
            lazy_offset_: other.lazy_offset_,
        }
    }
    // cpp: style_rule.h:265-268
    pub fn SetProperties(&self, properties: RulePropertySetRef) {
        debug_assert!(self.properties_.borrow().is_none());
        *self.properties_.borrow_mut() = Some(properties);
    }
    pub fn Selectors(&self) -> &CSSSelectorList {
        &self.selectors_
    }
    /// The selector list a nested rule's `&` selector stores as its parent.
    pub fn SelectorsHandle(&self) -> &CSSSelectorListRef {
        &self.selectors_
    }
    // cpp: style_rule.h:271-291
    pub fn FirstSelector(&self) -> &CSSSelector {
        self.selectors_.FirstSelector()
    }
    pub fn SelectorAt(
        &self,
        index: usize,
    ) -> &CSSSelector {
        self.selectors_.SelectorAt(index)
    }
    pub fn MutableSelectorAt(
        &mut self,
        index: usize,
    ) -> &mut CSSSelector {
        Rc::get_mut(&mut self.selectors_)
            .expect("selectors are not yet shared with nested rules")
            .MutableSelectorAt(index)
    }
    pub fn SelectorIndex(
        &self,
        selector: &CSSSelector,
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
    pub fn Properties(&self) -> RulePropertySetRef {
        if let Some(properties) = self.properties_.borrow().as_ref() {
            return properties.clone();
        }
        let state = self.lazy_state_.borrow().as_ref().cloned()
            .expect("incomplete StyleRule: no lazy state or properties");
        let properties = state.ParseProperties(self.lazy_offset_ as u32);
        *self.properties_.borrow_mut() = Some(properties.clone());
        self.lazy_state_.borrow_mut().take();
        properties
    }
    // cpp: style_rule.cc:542-548
    pub fn MutableProperties(&self) -> RulePropertySetRef {
        let properties = self.Properties();
        if !properties.IsMutable() {
            *self.properties_.borrow_mut() = Some(MutableCopy(&properties));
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
    pub fn ChildRules(&self) -> Option<Ref<'_, Vec<StyleRuleBaseRef>>> {
        Ref::filter_map(self.child_rules_.borrow(), |children| children.as_ref()).ok()
    }
    pub fn ChildRulesMut(&mut self) -> Option<RefMut<'_, Vec<StyleRuleBaseRef>>> {
        RefMut::filter_map(self.child_rules_.borrow_mut(), |children| children.as_mut()).ok()
    }
    pub fn GetMixinParameterBindings(&self) -> Option<&Rc<MixinParameterBindings>> {
        self.mixin_parameter_bindings_.first()?.as_ref()
    }
    pub fn EnsureChildRules(&mut self) {
        if self.child_rules_.get_mut().is_none() {
            *self.child_rules_.get_mut() = Some(Vec::new());
        }
    }
    pub fn AddChildRule(&self, child: StyleRuleBaseRef) {
        self.child_rules_
            .borrow_mut()
            .get_or_insert_with(Vec::new)
            .push(child);
    }
    /// Rust ownership equivalent of moving `*ChildRules()` out of Chromium's
    /// Oilpan-owned fake parent after parsing @result/@apply/@contents. Taking
    /// the vector breaks the otherwise cyclic `Rc` edge while selectors keep
    /// the same parent allocation alive.
    pub fn TakeChildRules(&self) -> Vec<StyleRuleBaseRef> {
        self.child_rules_.borrow_mut().take().unwrap_or_default()
    }
    // cpp: style_rule.cc:550-558
    pub fn ReplaceChildRuleIfExists(
        &mut self,
        old_rule: &StyleRuleBaseRef,
        new_rule: StyleRuleBaseRef,
        position_hint: usize,
    ) -> usize {
        match self.child_rules_.get_mut().as_mut() {
            Some(children) => ReplaceStyleRuleInVector(old_rule, new_rule, position_hint, children),
            None => usize::MAX,
        }
    }
}

// cpp: style_rule.h:398-422; style_rule.cc:895-921
pub struct StyleRuleGroup {
    type_: RuleType,
    child_rules_: Vec<StyleRuleBaseRef>,
}
impl StyleRuleGroup {
    fn new(type_: RuleType, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            type_,
            child_rules_: rules,
        }
    }
    pub fn GetType(&self) -> RuleType {
        self.type_
    }
    pub fn ChildRules(&self) -> &Vec<StyleRuleBaseRef> {
        &self.child_rules_
    }
    pub fn ChildRulesMut(&mut self) -> &mut Vec<StyleRuleBaseRef> {
        &mut self.child_rules_
    }
    pub fn ReplaceChildRuleIfExists(
        &mut self,
        old_rule: &StyleRuleBaseRef,
        new_rule: StyleRuleBaseRef,
        position_hint: usize,
    ) -> usize {
        ReplaceStyleRuleInVector(old_rule, new_rule, position_hint, &mut self.child_rules_)
    }
}
// cpp: style_rule.h:509-523; style_rule.cc:1020-1027
pub struct StyleRuleCondition {
    group_: StyleRuleGroup,
    condition_text_: String,
}
impl StyleRuleCondition {
    fn new(type_: RuleType, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            group_: StyleRuleGroup::new(type_, rules),
            condition_text_: String::default(),
        }
    }
    fn with_text(
        type_: RuleType,
        condition_text: String,
        rules: Vec<StyleRuleBaseRef>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(type_, rules),
            condition_text_: condition_text,
        }
    }
    pub fn ConditionText(&self) -> String {
        self.condition_text_.clone()
    }
    pub fn Group(&self) -> &StyleRuleGroup {
        &self.group_
    }
    pub fn GroupMut(&mut self) -> &mut StyleRuleGroup {
        &mut self.group_
    }
}

// cpp: style_rule.h:362-397,468-508; style_rule.cc:823-881,978-1013
// The base pointer changes to a MutableCopy only when the real store is immutable.
fn EnsureMutable(properties: &mut RulePropertySetRef) -> RulePropertySetRef {
    if !properties.IsMutable() {
        *properties = MutableCopy(properties);
    }
    debug_assert!(properties.IsMutable());
    Rc::clone(properties)
}

// cpp: style_rule.h:362-374; style_rule.cc:867-879
pub struct StyleRuleFontFace {
    properties_: RulePropertySetRef,
}
impl StyleRuleFontFace {
    pub fn new(properties: RulePropertySetRef) -> Self {
        Self {
            properties_: properties,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(MutableCopy(&other.properties_))
    }
    pub fn Properties(&self) -> &CSSPropertyValueSet {
        &self.properties_
    }
    pub(crate) fn SharedProperties(&self) -> RulePropertySetRef {
        self.properties_.clone()
    }
    pub fn MutableProperties(&mut self) -> RulePropertySetRef {
        EnsureMutable(&mut self.properties_)
    }
}
// cpp: style_rule.h:376-393; style_rule.cc:823-860
pub struct StyleRuleProperty {
    name_: String,
    properties_: RulePropertySetRef,
}
impl StyleRuleProperty {
    pub fn new(name: String, properties: RulePropertySetRef) -> Self {
        Self {
            name_: name,
            properties_: properties,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(other.name_.clone(), MutableCopy(&other.properties_))
    }
    pub fn Properties(&self) -> &CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> RulePropertySetRef {
        EnsureMutable(&mut self.properties_)
    }
    pub fn GetName(&self) -> &String {
        &self.name_
    }
    pub fn GetSyntax(
        &self,
    ) -> Option<ValueRef> {
        self.properties_.GetPropertyCSSValue(CSSPropertyID::kSyntax)
    }
    pub fn Inherits(
        &self,
    ) -> Option<ValueRef> {
        self.properties_
            .GetPropertyCSSValue(CSSPropertyID::kInherits)
    }
    pub fn GetInitialValue(
        &self,
    ) -> Option<ValueRef> {
        self.properties_
            .GetPropertyCSSValue(CSSPropertyID::kInitialValue)
    }
    pub fn SetNameText(
        &mut self,
        _execution_context: Option<&ExecutionContext>,
        name_text: &String,
    ) -> bool {
        debug_assert!(!name_text.IsNull());
        let name = crate::parser::css_parser_impl::ParseCustomPropertyName(foundation::StringView::from(name_text));
        if name.IsNull() {
            return false;
        }
        self.name_ = name;
        true
    }
}
// cpp: style_rule.h:423-435; style_rule.cc:886-888
pub struct StyleRuleScope {
    group_: StyleRuleGroup,
    style_scope_: Rc<StyleScope>,
}
impl StyleRuleScope {
    pub fn new(style_scope: Rc<StyleScope>, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kScope, rules),
            style_scope_: style_scope,
        }
    }
    pub fn GetStyleScope(&self) -> &StyleScope {
        &self.style_scope_
    }
    pub fn StyleScopeHandle(&self) -> Rc<StyleScope> {
        self.style_scope_.clone()
    }
}
// cpp: style_rule.h:437-453; style_rule.cc:941-949,955-957
pub struct StyleRuleLayerBlock {
    group_: StyleRuleGroup,
    name_: LayerName,
}
impl StyleRuleLayerBlock {
    pub fn new(name: LayerName, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kLayerBlock, rules),
            name_: name,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<StyleRuleBaseRef>) -> Self {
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
pub struct StyleRulePage {
    group_: StyleRuleGroup,
    properties_: RulePropertySetRef,
    selector_list_: CSSSelectorListRef,
}
impl StyleRulePage {
    pub fn new(
        selector_list: CSSSelectorListRef,
        properties: RulePropertySetRef,
        child_rules: Vec<StyleRuleBaseRef>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kPage, child_rules),
            properties_: properties,
            selector_list_: selector_list,
        }
    }
    pub fn Selector(&self) -> &CSSSelector {
        self.selector_list_.FirstSelector()
    }
    pub fn SelectorList(&self) -> &CSSSelectorList {
        &self.selector_list_
    }
    /// The page cascade retains the original declaration handle.
    pub fn SharedProperties(&self) -> RulePropertySetRef {
        self.properties_.clone()
    }
    pub fn Properties(&self) -> &CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> RulePropertySetRef {
        EnsureMutable(&mut self.properties_)
    }
    pub fn WrapperAdoptSelectorList(&mut self, selectors: CSSSelectorListRef) {
        self.selector_list_ = selectors;
    }
}
// cpp: style_rule.h:491-507; style_rule.cc:998-1013
pub struct StyleRulePageMargin {
    id_: CSSAtRuleID,
    properties_: RulePropertySetRef,
}
impl StyleRulePageMargin {
    pub fn new(id: CSSAtRuleID, properties: RulePropertySetRef) -> Self {
        Self {
            id_: id,
            properties_: properties,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(other.id_, MutableCopy(&other.properties_))
    }
    pub fn ID(&self) -> CSSAtRuleID {
        self.id_
    }
    pub fn SharedProperties(&self) -> RulePropertySetRef {
        self.properties_.clone()
    }
    pub fn Properties(&self) -> &CSSPropertyValueSet {
        &self.properties_
    }
    pub fn MutableProperties(&mut self) -> RulePropertySetRef {
        EnsureMutable(&mut self.properties_)
    }
}
// cpp: style_rule.h:526-543; style_rule.cc:1029-1035
pub struct StyleRuleMedia {
    condition_: StyleRuleCondition,
    media_queries_: Option<Rc<MediaQuerySet>>,
}
impl StyleRuleMedia {
    pub fn new(media: Option<Rc<MediaQuerySet>>, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            condition_: StyleRuleCondition::new(RuleType::kMedia, rules),
            media_queries_: media,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self::new(other.media_queries_.clone(), rules)
    }
    pub fn MediaQueries(&self) -> Option<&MediaQuerySet> {
        self.media_queries_.as_deref()
    }
    pub fn SetMediaQueries(&mut self, media_queries: Option<Rc<MediaQuerySet>>) {
        self.media_queries_ = media_queries;
    }
}
// cpp: style_rule.h:545-563; style_rule.cc:1042-1069
pub struct StyleRuleSupports {
    condition_: StyleRuleCondition,
    condition_is_supported_: bool,
}
impl StyleRuleSupports {
    pub fn new(
        condition_text: String,
        condition_is_supported: bool,
        rules: Vec<StyleRuleBaseRef>,
    ) -> Self {
        Self {
            condition_: StyleRuleCondition::with_text(RuleType::kSupports, condition_text, rules),
            condition_is_supported_: condition_is_supported,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<StyleRuleBaseRef>) -> Self {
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
pub struct StyleRuleContainer {
    condition_: StyleRuleCondition,
    container_query_set_: Rc<ContainerQuerySet>,
}
impl StyleRuleContainer {
    pub fn new(
        container_query_set: Rc<ContainerQuerySet>,
        rules: Vec<StyleRuleBaseRef>,
    ) -> Self {
        Self {
            condition_: StyleRuleCondition::with_text(
                RuleType::kContainer,
                container_query_set.ToString(),
                rules,
            ),
            container_query_set_: container_query_set,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self::new(Rc::clone(&other.container_query_set_), rules)
    }
    pub fn GetContainerQuerySet(&self) -> &ContainerQuerySet {
        &self.container_query_set_
    }
}
// cpp: style_rule.h:590-609; style_rule.cc:1130-1140,1147-1160
pub struct StyleRuleNavigation {
    condition_: StyleRuleCondition,
    navigation_query_: Rc<NavigationQuery>,
}
impl StyleRuleNavigation {
    pub fn new(query: Rc<NavigationQuery>, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            condition_: StyleRuleCondition::new(RuleType::kNavigation, rules),
            navigation_query_: query,
        }
    }
    pub fn CopyWithRules(other: &Self, rules: Vec<StyleRuleBaseRef>) -> Self {
        Self::new(Rc::clone(&other.navigation_query_), rules)
    }
    pub fn GetNavigationQuery(&self) -> &NavigationQuery {
        &self.navigation_query_
    }
}
// cpp: style_rule.h:610-623; style_rule.cc:1162-1164
pub struct StyleRuleStartingStyle {
    group_: StyleRuleGroup,
}
impl StyleRuleStartingStyle {
    pub fn new(rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kStartingStyle, rules),
        }
    }
    pub fn CopyWithRules(_other: &Self, rules: Vec<StyleRuleBaseRef>) -> Self {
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
pub struct StyleRuleFunctionParameter {
    pub name: String,
    pub r#type: CSSSyntaxDefinition,
    pub default_value: Option<Rc<CSSVariableData>>,
}
impl Clone for StyleRuleFunctionParameter {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            r#type: self.r#type.clone(),
            default_value: self.default_value.clone(),
        }
    }
}
// cpp: style_rule.h:635-690; style_rule.cc:1170-1178
pub struct StyleRuleFunction {
    group_: StyleRuleGroup,
    name_: AtomicString,
    parameters_: Vec<StyleRuleFunctionParameter>,
    return_type_: CSSSyntaxDefinition,
}
impl StyleRuleFunction {
    pub fn new(
        name: AtomicString,
        parameters: Vec<StyleRuleFunctionParameter>,
        child_rules: Vec<StyleRuleBaseRef>,
        return_type: CSSSyntaxDefinition,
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
    pub fn GetParameters(&self) -> &Vec<StyleRuleFunctionParameter> {
        &self.parameters_
    }
    pub fn GetReturnType(&self) -> &CSSSyntaxDefinition {
        &self.return_type_
    }
}
// cpp: style_rule.h:692-714; style_rule.cc:1185-1197
pub struct StyleRuleMixin {
    group_: StyleRuleGroup,
    name_: AtomicString,
    parameters_: Vec<StyleRuleFunctionParameter>,
}
impl StyleRuleMixin {
    pub fn new(
        name: AtomicString,
        parameters: Vec<StyleRuleFunctionParameter>,
        child_rules: Vec<StyleRuleBaseRef>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kMixin, child_rules),
            name_: name,
            parameters_: parameters,
        }
    }
    pub fn CopyWithRules(other: &Self, child_rules: Vec<StyleRuleBaseRef>) -> Self {
        Self::new(other.name_.clone(), other.parameters_.clone(), child_rules)
    }
    pub fn GetName(&self) -> &AtomicString {
        &self.name_
    }
    pub fn GetParameters(&self) -> &Vec<StyleRuleFunctionParameter> {
        &self.parameters_
    }
}
// cpp: style_rule.h:715-724; style_rule.cc:1204-1210
pub struct StyleRuleResult {
    group_: StyleRuleGroup,
}
impl StyleRuleResult {
    pub fn new(child_rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kResult, child_rules),
        }
    }
    pub fn CopyWithRules(_other: &Self, child_rules: Vec<StyleRuleBaseRef>) -> Self {
        Self::new(child_rules)
    }
}
// cpp: style_rule.h:725-742; style_rule.cc:1215-1228
pub struct StyleRulePrivate {
    private_variables_: Vec<Rc<CSSPrivateVariable>>,
}
impl StyleRulePrivate {
    pub fn new(private_variables: Vec<Rc<CSSPrivateVariable>>) -> Self {
        Self {
            private_variables_: private_variables,
        }
    }
    pub fn Copy(other: &Self) -> Self {
        Self::new(
            other
                .private_variables_
                .iter()
                .map(|variable| -> Rc<CSSPrivateVariable> { match **variable {} })
                .collect(),
        )
    }
    pub fn GetPrivateVariables(&self) -> &Vec<Rc<CSSPrivateVariable>> {
        &self.private_variables_
    }
}
// cpp: style_rule.h:744-782; style_rule.cc:1235-1241
pub struct StyleRuleApplyMixin {
    group_: StyleRuleGroup,
    name_: AtomicString,
    arguments_: Vec<Option<Rc<CSSVariableData>>>,
    has_contents_block_: bool,
}
impl StyleRuleApplyMixin {
    pub fn WithContents(
        name: AtomicString,
        arguments: Vec<Option<Rc<CSSVariableData>>>,
        child_rules: Vec<StyleRuleBaseRef>,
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
        arguments: Vec<Option<Rc<CSSVariableData>>>,
    ) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kApplyMixin, Vec::new()),
            name_: name,
            arguments_: arguments,
            has_contents_block_: false,
        }
    }
    pub fn CopyWithRules(other: &Self, child_rules: Vec<StyleRuleBaseRef>) -> Self {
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
    pub fn GetArguments(&self) -> &Vec<Option<Rc<CSSVariableData>>> {
        &self.arguments_
    }
    pub fn HasContentsBlock(&self) -> bool {
        self.has_contents_block_
    }
}
// cpp: style_rule.h:793-803; style_rule.cc:1248-1251
pub struct StyleRuleContentsStatement {
    group_: StyleRuleGroup,
}
impl StyleRuleContentsStatement {
    pub fn new(child_rules: Vec<StyleRuleBaseRef>) -> Self {
        Self {
            group_: StyleRuleGroup::new(RuleType::kContents, child_rules),
        }
    }
    pub fn CopyWithRules(_other: &Self, child_rules: Vec<StyleRuleBaseRef>) -> Self {
        Self::new(child_rules)
    }
}
// cpp: style_rule.h:806-833; style_rule.cc:1258-1269
pub struct StyleRuleCustomMedia {
    name_: AtomicString,
    media_query_value_: Option<Rc<MediaQuerySet>>,
    boolean_value_: bool,
}
impl StyleRuleCustomMedia {
    pub fn FromMediaQuery(name: AtomicString, media_query_set: Rc<MediaQuerySet>) -> Self {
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
    pub fn GetMediaQueryValue(&self) -> &MediaQuerySet {
        assert!(self.IsMediaQueryValue());
        self.media_query_value_.as_deref().unwrap()
    }
    pub fn GetBooleanValue(&self) -> bool {
        assert!(self.IsBooleanValue());
        self.boolean_value_
    }
    pub fn SetMediaQueries(&mut self, media_queries: Rc<MediaQuerySet>) {
        self.media_query_value_ = Some(media_queries);
    }
}

impl std::ops::Deref for StyleRuleScope {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleScope {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleLayerBlock {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleLayerBlock {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRulePage {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRulePage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleStartingStyle {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleStartingStyle {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleFunction {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleFunction {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleMixin {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleMixin {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleResult {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleResult {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleApplyMixin {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleApplyMixin {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleContentsStatement {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleContentsStatement {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.group_
    }
}
impl std::ops::Deref for StyleRuleMedia {
    type Target = StyleRuleCondition;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl std::ops::DerefMut for StyleRuleMedia {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl std::ops::Deref for StyleRuleSupports {
    type Target = StyleRuleCondition;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl std::ops::DerefMut for StyleRuleSupports {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl std::ops::Deref for StyleRuleContainer {
    type Target = StyleRuleCondition;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl std::ops::DerefMut for StyleRuleContainer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl std::ops::Deref for StyleRuleNavigation {
    type Target = StyleRuleCondition;
    fn deref(&self) -> &Self::Target {
        &self.condition_
    }
}
impl std::ops::DerefMut for StyleRuleNavigation {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.condition_
    }
}
impl std::ops::Deref for StyleRuleCondition {
    type Target = StyleRuleGroup;
    fn deref(&self) -> &Self::Target {
        &self.group_
    }
}
impl std::ops::DerefMut for StyleRuleCondition {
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

    #[test]
    fn inherited_classification_and_mixin_contents_remain_distinct() {
        let starting = StyleRuleBase::StartingStyle(StyleRuleStartingStyle::new(Vec::new()));
        assert!(starting.IsConditionRule());
        assert!(starting.AsCondition().is_none());
        assert!(starting.AsGroup().is_some());
        let media = StyleRuleBase::Media(StyleRuleMedia::new(None, Vec::new()));
        assert!(media.IsConditionRule());
        assert!(media.AsCondition().is_some());
        let empty = StyleRuleApplyMixin::WithContents(
            AtomicString::from_str("--m"),
            Vec::new(),
            Vec::new(),
        );
        let missing =
            StyleRuleApplyMixin::WithoutContents(AtomicString::from_str("--m"), Vec::new());
        assert!(empty.HasContentsBlock());
        assert!(!missing.HasContentsBlock());
        assert!(StyleRuleApplyMixin::CopyWithRules(&empty, Vec::new()).HasContentsBlock());
        assert!(!StyleRuleApplyMixin::CopyWithRules(&missing, Vec::new()).HasContentsBlock());
        let custom = StyleRuleCustomMedia::FromBoolean(AtomicString::from_str("--x"), true);
        assert!(custom.IsBooleanValue() && custom.GetBooleanValue());
        assert!(!custom.IsMediaQueryValue());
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
