/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc.
 * All rights reserved.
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
 *
 */

// cpp: third_party/blink/renderer/core/css/resolver/style_resolver.h
// cpp: third_party/blink/renderer/core/css/resolver/style_resolver.cc
// Chromium commit 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//
// StyleResolver over the live DOM (dom::Document and its node indices), the
// document's active RuleSets, the concrete ElementRuleCollector and the
// concrete StyleCascade. Blink's StyleResolver is owned by StyleEngine for the
// document lifetime; StyleEngine keeps its document-lifetime members (the
// MatchedPropertiesCache, the CSSDefaultStyleSheets RuleSetGroup cache, the
// shared UA declarations and the ScopedStyleResolver rule preparation) and
// binds them, with the borrowed document and per-update collaborators, into
// the StyleResolver that resolves one element.
//
// Rule matching (cc:571-1332) is in style_resolver/match_rules.rs; the
// Element presentation-attribute styles MatchPresentationalHints transfers
// are in style_resolver/presentation_attribute_style.rs. Debug-only,
// statistics and use-counter branches of the source are omitted.
#![allow(non_snake_case)]

mod match_rules;
mod presentation_attribute_style;
#[cfg(test)]
mod tests;

use style_parser::css_property_value_set::RulePropertySetRef;
use style_parser::css_value::ValueRef;
pub use match_rules::{
    ActiveStyleSheetRuleSet, CSSDefaultStyleSheets, MatchedRuleIdentity, ScopedRuleCollectionCache,
};
use presentation_attribute_style::MathMLProperty;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use dom::persistent_document::{CompatibilityMode, DOMNamespace, DOMNodeType, DOMShadowRootMode};
use dom::{Document, UserInteractionState};
use text_break::layout_locale::LayoutLocale;
use foundation::{AtomicString, DisplayAdjustmentContext, HashFloat, HashInt, Persistent, TextDirection};
use style_values::{CSSBitset, CSSPropertyID, CSSValueID, EDisplay, EInsideLink, EInteractivity, EOrder, EOverflow, EPosition, EUserModify};
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_base::IsAtShadowBoundary;
use layout_style::style::computed_style_constants::{IsHighlightPseudoElement, PseudoId};
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;
use layout_style::style::display_adjustment::AdjustComputedDisplayForLayout;
use layout_style::style::gap_data_list::GapDataList;
use layout_style::style::style_base_data::StyleBaseData;
use style_match::cascade_origin::CascadeOrigin;
use style_match::match_flags::MatchFlag;
use style_match::match_result::{MatchResult, MatchedPropertiesData};
use style_match::scrollbar_style::{ScrollbarStylePart, ScrollbarStyleState};
use style_match::selector_document::{SelectorDocument, SelectorDocumentState};
use style_model::css_parser_mode::CSSParserMode;
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use style_model::css_property_name::CSSPropertyName;
use style_model::properties::css_property::CSSProperty;
use style_parser::css_property_value::CSSPropertyValue;
use style_parser::css_property_value_set::{
    CSSPropertyValueSetRuleHandle, MutableCSSPropertyValueSet,
};
use style_parser::css_values;
use style_sheets::cssom_execution_context::DocumentCSSOMSource;
use style_sheets::parsed_style_sheet::ScopedFunctionRuleMap;
use style_sheets::property_registry::PropertyRegistry;
use style_sheets::rule_set::RuleSet;

use crate::cascade_filter::CascadeFilter;
use crate::custom_properties::{CustomProperties, SubstitutionContext};
use crate::element_rule_collector::{
    ElementResolveContext, ElementRuleCollector, RuleSetGroup, SearchTextRequest,
    StyleRecalcContext, StyleRequest,
};
use crate::layout_theme::SystemColorContext;
use crate::matched_properties_cache::{
    AdditionalHash, EntryRef as MatchedPropertiesCacheEntry, Key as MatchedPropertiesCacheKey,
    MatchedPropertiesCache,
};
use crate::media_queries::forced_colors::ForcedColors;
use crate::media_queries::{MediaValuesCachedData, PreferredColorScheme};
use crate::container_query_evaluator::ContainerQueryEvaluator;
use crate::style_builder::{
    self, ColorSchemeSettings, ElementStyleResources, FontMetricsResolver,
};
use crate::style_adjuster::{ElementType, ElementTypeForCache};
use crate::style_builder_converter::StyleBuilderConverter;
use crate::style_cascade::{ActiveInterpolationsMap, CascadeFallback, StyleCascadeInputs};
use crate::vtt_style::VTTStyleSheetRules;

// cpp: style_resolver.h:187-194
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CSSRuleFilter {
    kUACSSRules = 1 << 1,
    kUserCSSRules = 1 << 2,
    kAuthorCSSRules = 1 << 3,
    kUAAndUserCSSRules = Self::kUACSSRules as u32 | Self::kUserCSSRules as u32,
    kAllButUACSSRules = Self::kUserCSSRules as u32 | Self::kAuthorCSSRules as u32,
    kAllCSSRules = Self::kUAAndUserCSSRules as u32 | Self::kAuthorCSSRules as u32,
}

// cpp: style_resolver.h:397-408
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum UASheetCacheKeyIndex {
    kHTMLUASheet,
    kSVGUASheet,
    kMathMLUASheet,
    kFullscreenUASheet,
    kQuirksUASheet,
    kViewSourceUASheet,
    kForcedColorsUASheet,
    kJSONUASheet,
    kViewTransitionUASheet,
    kPseudoElementUASheet,
}

// Persistent owns the GC root of every style handle passed through here.
fn StyleRef(style: &Persistent<ComputedStyle>) -> &ComputedStyle {
    unsafe { &*style.Get() }
}

fn InitialStyleSingleton() -> &'static ComputedStyle {
    unsafe { &*ComputedStyle::GetInitialStyleSingleton() }
}

fn InitialStyleSingletonHandle() -> Persistent<ComputedStyle> {
    Persistent::from_ptr(ComputedStyle::GetInitialStyleSingleton() as *mut ComputedStyle)
}

// Unions a cascade pass's custom-property name set into the resolver's,
// moving the set when the resolver has none yet (the common single pass).
fn MergeNameSet(into: &mut CustomPropertyNameSet, from: HashSet<std::string::String>) {
    if into.is_empty() {
        *into = Rc::new(from);
    } else if !from.is_empty() {
        Rc::make_mut(into).extend(from);
    }
}

// Unions a shared name set into the resolver's, sharing the `Rc` when the
// resolver has none yet.
fn MergeSharedNameSet(into: &mut CustomPropertyNameSet, from: &CustomPropertyNameSet) {
    if into.is_empty() {
        *into = from.clone();
    } else if !from.is_empty() && !Rc::ptr_eq(into, from) {
        Rc::make_mut(into).extend(from.iter().cloned());
    }
}

/// A custom-property name set the resolver publishes (referenced or locally
/// declared names). Shared by `Rc` between the MatchedPropertiesCache entry,
/// the resolver and the element's retained dependencies: Blink keeps these
/// facts in the shared ComputedStyle / CSSVariableData a cache hit hands out
/// by reference (matched_properties_cache.cc:98-234) and never copies a string
/// set per element.
pub type CustomPropertyNameSet = Rc<HashSet<std::string::String>>;

fn TakeBuilderStyle(mut builder: ComputedStyleBuilder) -> Persistent<ComputedStyle> {
    Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle)
}

/// The custom-property state a MatchedPropertiesCache entry retains beside
/// its ComputedStyle. Chromium stores variables inside ComputedStyle; Rechrom
/// keeps them in the document-owned side table, so the cache entry carries
/// the inherited input and the cascade's output.
#[derive(Clone, Default)]
pub struct CachedCustomProperties {
    parent: CustomProperties,
    output: Rc<CustomProperties>,
    referenced: CustomPropertyNameSet,
    local: CustomPropertyNameSet,
}

/// cpp: style_resolver.h:415 matched_properties_cache_. StyleEngine retains
/// the document's cache; each StyleResolver borrows the same owner.
pub type SharedMatchedPropertiesCache =
    Rc<RefCell<MatchedPropertiesCache<ElementTypeForCache, CachedCustomProperties>>>;

/// The process-lifetime UA declaration blocks of style_resolver.cc:571-615
/// (function-local statics in Blink) and the element-owned inline
/// declarations: inline values live with DOM ElementData, resolved through
/// the document's CSSOM execution context.
pub struct StyleResolverDeclarationCache {
    cssom_document: Rc<DocumentCSSOMSource>,
    owner: memory_allocator::MemoryAllocator,
    left_to_right: style_model::css_module_storage!(WritingModes, OnceCell<RulePropertySetRef>),
    right_to_left: style_model::css_module_storage!(WritingModes, OnceCell<RulePropertySetRef>),
    forced_colors: style_model::css_module_storage!(Colors, OnceCell<RulePropertySetRef>),
    // cpp: presentation_attribute_style.cc PresentationAttributeCache and
    // ElementData::PresentationAttributeStyle (see
    // StyleResolver::PresentationAttributeStyle).
    presentation_attributes: [RefCell<presentation_attribute_style::PresentationAttributeCache>;
        CSS_REGISTRY.HasProperties() as usize],
    // cpp: HTMLTableElement shared_cell_style_ (cellpadding), by padding.
    table_cell_padding: style_model::css_module_storage!(
        BoxModel,
        RefCell<std::collections::HashMap<
            u32, RulePropertySetRef, std::hash::RandomState, memory_allocator::MemoryAllocator,
        >>
    ),
}

impl Default for StyleResolverDeclarationCache {
    fn default() -> Self {
        Self::new(Default::default())
    }
}

impl StyleResolverDeclarationCache {
    pub fn new(cssom_document: Rc<DocumentCSSOMSource>) -> Self {
        Self::new_in(cssom_document, Default::default())
    }

    pub fn new_in(
        cssom_document: Rc<DocumentCSSOMSource>,
        owner: memory_allocator::MemoryAllocator,
    ) -> Self {
        Self {
            cssom_document,
            left_to_right: Default::default(),
            right_to_left: Default::default(),
            forced_colors: Default::default(),
            presentation_attributes: std::array::from_fn(|_| {
                RefCell::new(presentation_attribute_style::PresentationAttributeCache::new_in(owner.clone()))
            }),
            table_cell_padding: std::array::from_fn(|_| {
                RefCell::new(std::collections::HashMap::with_hasher_in(Default::default(), owner.clone()))
            }),
            owner,
        }
    }

    // cpp: Element::InlineStyle / CSSParserImpl::
    // ParseInlineStyleDeclarationForElement.
    fn Resolve(
        &self,
        document: &Document,
        index: usize,
        mode: CSSParserMode,
    ) -> RulePropertySetRef {
        let inline = document.Node(index).InlineStyle();
        // Element::InlineStyle() returns the retained parsed set; the
        // ElementSheet parser context is only needed for its first parse.
        if let Some(parsed) =
            style_sheets::style_sheet_projection::RetainedInlineStyle(&inline, mode)
        {
            return parsed.Declarations();
        }
        self.cssom_document
            .ContextForCurrentElement(document, index)
            .as_ref()
            .map_or_else(
                || style_sheets::style_sheet_projection::ResolveInlineStyle(&inline, mode),
                |context| {
                    style_sheets::style_sheet_projection::ResolveInlineStyleWithContext(
                        &inline, context,
                    )
                },
            )
            .Declarations()
    }
}

/// A resolver operation that has no Rechrom owner yet, or a cascade
/// fallback. Callers never consume a partially resolved style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleResolutionFailure {
    Unsupported(&'static str),
    Cascade(CascadeFallback),
}

/// The previous outputs StyleResolver::ApplyBaseStyle's incremental inline
/// style branch (style_resolver.cc:1958-2095) republishes.
pub struct IncrementalStyle<'a> {
    pub custom_properties: Rc<CustomProperties>,
    pub matched_signatures: &'a [(MatchedRuleIdentity, u32, u32)],
    pub referenced_custom_properties: Option<&'a CustomPropertyNameSet>,
    pub local_custom_properties: Option<&'a CustomPropertyNameSet>,
}

/// The document- and update-owned objects one element's resolution reads:
/// StyleRequest and StyleRecalcContext facts, the optional UA sheets, the
/// StyleCascade collaborators (substitution, images, registries, fonts,
/// interpolations) and the document-lifetime StyleResolver members StyleEngine
/// retains. Rechrom glue: Blink passes these as StyleRequest,
/// StyleRecalcContext and StyleResolver/Document members; one value carries
/// them across the crate boundary from StyleEngine.
pub struct StyleResolverInputs<'a> {
    /// Supplemental quirks-mode HTML UA sheet, selected by
    /// StyleResolver::ForEachUARulesForElement.
    pub html_quirks_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    pub forced_colors_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    pub pseudo_element_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    pub fullscreen_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    pub root_style: Option<Persistent<ComputedStyle>>,
    pub root_font_size: f32,
    pub color_scheme_settings: ColorSchemeSettings,
    /// Borrowed system-color owner used only while resolving this style.
    pub system_colors: SystemColorContext,
    /// Document::TextLinkColors custom text color. StyleResolver publishes
    /// the body's resolved current color here; UA quirks colors consume it.
    pub text_link_text_color: Option<foundation::Color>,
    /// HTMLBodyElement writes these legacy attributes into the document's
    /// TextLinkColors owner. The UA link keywords read the same live values.
    pub link_color: Option<foundation::Color>,
    pub visited_link_color: Option<foundation::Color>,
    pub active_link_color: Option<foundation::Color>,
    pub is_document_element: bool,
    pub is_ensuring_style: bool,
    pub incremental_style: Option<IncrementalStyle<'a>>,
    pub pseudo_id: PseudoId,
    pub originating_pseudo_id: PseudoId,
    pub pseudo_argument: Option<AtomicString>,
    pub scrollbar: Option<Rc<ScrollbarStyleState>>,
    pub scrollbar_part: ScrollbarStylePart,
    pub search_text: SearchTextRequest,
    pub originating_style: Option<Persistent<ComputedStyle>>,
    pub subject_node: Option<usize>,
    /// The live ElementAnimations owner. For an ordinary element this is the
    /// cascade subject. A generated pseudo request matches rules against its
    /// originating element while animation state belongs to the retained
    /// PseudoElement node (StyleResolverState's distinct originating and
    /// animating elements).
    pub animation_subject_node: Option<usize>,
    pub container_runtime: Option<&'a ContainerQueryEvaluator<'a>>,
    pub custom_properties: Option<&'a CustomProperties>,
    pub parent_custom_properties: Option<&'a CustomProperties>,
    pub substitution_context: SubstitutionContext<'a>,
    pub image_resolver: Option<&'a ElementStyleResources<'a>>,
    pub property_registry: Option<&'a PropertyRegistry>,
    pub function_registry: Option<&'a ScopedFunctionRuleMap>,
    /// Document font service used by CSSLengthResolver for ch/ex/cap/ic and
    /// their root-relative forms (StyleResolverState's conversion data).
    pub font_metrics: Option<&'a dyn FontMetricsResolver>,
    pub animations: Option<&'a ActiveInterpolationsMap>,
    pub transitions: Option<&'a ActiveInterpolationsMap>,
    pub matched_properties_cache: Option<SharedMatchedPropertiesCache>,
    pub rule_collections: Option<Rc<ScopedRuleCollectionCache>>,
    pub resolver_batch: Option<Rc<CSSDefaultStyleSheets>>,
    pub declarations: Option<Rc<StyleResolverDeclarationCache>>,
    pub vtt_style_sheets: Option<Rc<VTTStyleSheetRules>>,
    /// Document-owned selector handles and compiled-query cache.
    pub selectors: Option<Rc<RefCell<SelectorDocumentState>>>,
    /// One live selector backend shared by every origin and pseudo pass for
    /// this element, as Blink's StyleResolver keeps one checker environment
    /// for the complete element resolution.
    pub selector_backend: Option<Rc<SelectorDocument<'a>>>,
    /// Document-owned live interaction state consumed by selector matching.
    pub interaction: UserInteractionState,
}

impl StyleResolverInputs<'_> {
    pub fn ordinary(root_font_size: f32) -> Self {
        Self {
            html_quirks_user_agent_rules: None,
            forced_colors_user_agent_rules: None,
            pseudo_element_user_agent_rules: None,
            fullscreen_user_agent_rules: None,
            root_style: None,
            root_font_size,
            color_scheme_settings: ColorSchemeSettings::default(),
            system_colors: SystemColorContext::default(),
            text_link_text_color: None,
            link_color: None,
            visited_link_color: None,
            active_link_color: None,
            is_document_element: false,
            is_ensuring_style: false,
            incremental_style: None,
            pseudo_id: PseudoId::kPseudoIdNone,
            originating_pseudo_id: PseudoId::kPseudoIdNone,
            pseudo_argument: None,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            search_text: SearchTextRequest::kNone,
            originating_style: None,
            subject_node: None,
            animation_subject_node: None,
            container_runtime: None,
            custom_properties: None,
            parent_custom_properties: None,
            substitution_context: SubstitutionContext::default(),
            image_resolver: None,
            property_registry: None,
            function_registry: None,
            font_metrics: None,
            animations: None,
            transitions: None,
            matched_properties_cache: None,
            rule_collections: None,
            resolver_batch: None,
            declarations: None,
            vtt_style_sheets: None,
            selectors: None,
            selector_backend: None,
            interaction: UserInteractionState::default(),
        }
    }
}

/// The live document, the element and the active RuleSets one resolution
/// matches against.
pub struct RuleMatchingInputs<'a> {
    pub document: &'a Document,
    pub element_index: usize,
    pub media: &'a MediaValuesCachedData,
    pub html_user_agent_rules: ActiveStyleSheetRuleSet,
    pub svg_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    pub mathml_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    pub author_rule_sets: Rc<Vec<ActiveStyleSheetRuleSet>>,
}

pub struct BaseStyleInputs<'a> {
    pub matching: RuleMatchingInputs<'a>,
    pub parent: Option<Persistent<ComputedStyle>>,
    pub collaborators: StyleResolverInputs<'a>,
}

#[cfg(test)]
pub(crate) struct ResolveBaseStyleInputs<'a> {
    pub matching: RuleMatchingInputs<'a>,
    pub parent: Persistent<ComputedStyle>,
    pub layout_parent: Persistent<ComputedStyle>,
    pub collaborators: StyleResolverInputs<'a>,
}

/// Result of one StyleResolver::ResolveStyle. Custom properties are returned
/// beside the style because StyleEngine owns their inheritance side table.
///
/// The production StyleEngine receives `S = ComputedStyleBuilder`: the
/// resolver state's own final builder, before TakeStyle, so the engine's
/// remaining element-local adjustments run on the one builder and the style
/// is taken once (Blink StyleResolver::ResolveStyle owns one
/// StyleResolverState builder and calls TakeStyle once).
pub struct BaseStyleOutput<S = Rc<Persistent<ComputedStyle>>> {
    pub style: S,
    pub custom_properties: Rc<CustomProperties>,
    pub matched_signatures: Vec<(MatchedRuleIdentity, u32, u32)>,
    pub referenced_custom_properties: CustomPropertyNameSet,
    pub local_custom_properties: CustomPropertyNameSet,
    pub variable_dependencies_complete: bool,
    pub metrics: BaseStyleMetrics,
}

/// The StyleEngine and Document facts one resolution reports
/// (StyleEngine::SetUsesRootRelativeUnits and siblings,
/// Document::AddViewportUnitFlags, TextLinkColors, positional-rule marks) and
/// its matching counters.
#[derive(Clone, Default)]
pub struct BaseStyleMetrics {
    /// StyleResolverState::HadNoMatchedProperties of a pseudo-element
    /// request (style_resolver_state.h): no rule matched the pseudo.
    pub had_no_matched_properties: bool,
    pub incremental_style_updates: usize,
    pub collector_calls: usize,
    pub candidates_considered: usize,
    pub selector_matches: usize,
    pub transferred_property_sets: usize,
    pub matched_property_sets: usize,
    pub registry_dependent: bool,
    pub has_animations: bool,
    pub cascade_applied: bool,
    pub matched_property_cache_hits: usize,
    pub matched_property_cache_adds: usize,
    pub uses_root_relative_units: bool,
    pub uses_glyph_relative_units: bool,
    pub uses_line_height_units: bool,
    pub viewport_unit_flags: u32,
    pub uses_tree_counting_functions: bool,
    pub forward_positional_parents: HashSet<usize>,
    pub backward_positional_parents: HashSet<usize>,
    pub text_link_text_color: Option<foundation::Color>,
}

impl BaseStyleOutput {
    #[cfg(test)]
    pub(crate) fn Get(&self) -> *mut ComputedStyle {
        self.style.Get()
    }
}

impl AsRef<Persistent<ComputedStyle>> for BaseStyleOutput {
    fn as_ref(&self) -> &Persistent<ComputedStyle> {
        self.style.as_ref()
    }
}

/// The StyleResolver-side members of Blink's StyleResolverState
/// (style_resolver_state.h:51-408) for one element: its builder and parents and the
/// flags StyleResolver reads. The cascade's own StyleResolverState
/// (style_resolver_state.rs) is built by StyleCascade::Apply.
struct StyleResolverState {
    element: usize,
    pseudo: bool,
    pseudo_id: PseudoId,
    builder: ComputedStyleBuilder,
    parent: Option<Rc<Persistent<ComputedStyle>>>,
    layout_parent: Option<Rc<Persistent<ComputedStyle>>>,
    originating_style: Option<Rc<Persistent<ComputedStyle>>>,
    output: Option<Rc<Persistent<ComputedStyle>>>,
    had_no_matched_properties: bool,
    // cpp: style_resolver_state.h:225-237
    conditionally_affects_animations: bool,
    // cpp: style_resolver_state.h:268-269
    has_tree_scoped_reference: bool,
    rejected_legacy_overlapping: bool,
    length_conversion_flags: u32,
    incremental_properties: Vec<(CSSPropertyName, ValueRef)>,
}

/// StyleCascade's resolver-facing members for one element: match_result_,
/// the interpolations AddInterpolations adds, and the facts Apply publishes
/// (ReleaseImportantSet, InlineStyleLost). Apply runs the concrete
/// StyleCascade (style_cascade.rs) over them.
#[derive(Default)]
struct ElementCascade {
    result: Rc<RefCell<MatchResult>>,
    important_set: Option<Rc<CSSBitset>>,
    animations: Option<ActiveInterpolationsMap>,
    transitions: Option<ActiveInterpolationsMap>,
    inline_style_lost: bool,
}

/// The facts of Blink's ElementAnimations the document's sampled-animation
/// owner represents.
struct ElementAnimations {
    has_animations: bool,
    has_transitions: bool,
}

// cpp: style_resolver.h:348,353-366. The unused source is_hit field is
// source-only. Blink's CacheSuccess holds the stack Key over the cascade's
// MatchResult; this one keeps the key's hash and the resolver rebuilds the
// key over the same element MatchResult when it adds the entry
// (MatchedPropertiesCacheKey::WithHash), so the MatchResult is not copied.
struct CacheSuccess {
    key_hash: u32,
    cached_matched_properties:
        Option<MatchedPropertiesCacheEntry<ElementTypeForCache, CachedCustomProperties>>,
}

impl CacheSuccess {
    fn IsHit(&self) -> bool {
        self.cached_matched_properties.is_some()
    }
    fn IsStyleAdjusted(&self) -> bool {
        self.cached_matched_properties
            .as_ref()
            .expect("cache hit requires an entry")
            .element_type
            .CacheEntryIsStyleAdjusted()
    }
}

// CSSToLengthConversionData::Flag bits (css_to_length_conversion_data.h:296-342)
// StyleCascade reports through StyleResolverState.
const kLengthFlagEm: u32 = 1 << 0;
const kLengthFlagRootFontRelative: u32 = 1 << 1;
const kLengthFlagGlyphRelative: u32 = 1 << 2;
const kLengthFlagViewport: u32 = 1 << 3;
const kLengthFlagSmallLargeViewport: u32 = 1 << 4;
const kLengthFlagDynamicViewport: u32 = 1 << 5;
const kLengthFlagContainerRelative: u32 = 1 << 6;
const kLengthFlagTreeScopedReference: u32 = 1 << 7;
const kLengthFlagLogicalDirectionRelative: u32 = 1 << 8;
const kLengthFlagAnchorRelative: u32 = 1 << 9;
const kLengthFlagLhRelative: u32 = 1 << 14;
const kLengthFlagRlhRelative: u32 = 1 << 15;
const kLengthFlagSiblingRelative: u32 = 1 << 19;
const kLengthFlagElementDependentRandom: u32 = 1 << 20;

// ---- Initial style (style_resolver.cc:1078-1099,2352-2427) ----
// The Document / LocalFrame / StyleEngine facts these read (frame zoom,
// printing, forced colors, page color schemes, content language) are the
// document's media values and color-scheme settings.

// cpp: Document::Printing.
fn Printing(media: &MediaValuesCachedData) -> bool {
    // Compare the retained string in place (no UTF-8 copy per call).
    media.media_type.as_str().eq_ignore_ascii_case("print")
}

// cpp: style_resolver.cc:2372-2378; h:106
fn InitialZoomFor(media: &MediaValuesCachedData) -> f32 {
    if !Printing(media) {
        media.layout_zoom_factor
    } else {
        1.0
    }
}

// cpp: style_resolver.cc:1078-1099; h:417
fn SetZoomedInitialLineWidths(zoom: f32, builder: &mut ComputedStyleBuilder) {
    let clamp = |value: f32| StyleBuilderConverter::ClampLineWidth(value as f64);
    builder.SetBorderTopWidthOwned(clamp(
        ComputedStyleInitialValues::InitialBorderTopWidth() as f32 * zoom,
    ));
    builder.SetBorderRightWidthOwned(clamp(
        ComputedStyleInitialValues::InitialBorderRightWidth() as f32 * zoom,
    ));
    builder.SetBorderBottomWidthOwned(clamp(
        ComputedStyleInitialValues::InitialBorderBottomWidth() as f32 * zoom,
    ));
    builder.SetBorderLeftWidthOwned(clamp(
        ComputedStyleInitialValues::InitialBorderLeftWidth() as f32 * zoom,
    ));
    builder.SetOutlineWidthOwned(clamp(
        ComputedStyleInitialValues::InitialOutlineWidth() as f32 * zoom,
    ));
    builder.SetColumnRuleWidthInternal(&GapDataList::from_value(&clamp(
        ComputedStyleInitialValues::InitialColumnRuleWidth().GetLegacyValue() as f32 * zoom,
    )));
    builder.SetRowRuleWidth(&GapDataList::from_value(&clamp(
        ComputedStyleInitialValues::InitialRowRuleWidth().GetLegacyValue() as f32 * zoom,
    )));
}

// cpp: style_resolver.cc:2380-2384; h:418
fn CreateInitialStyle(media: &MediaValuesCachedData) -> Persistent<ComputedStyle> {
    let mut builder = ComputedStyleBuilder::from_style(InitialStyleSingleton());
    SetZoomedInitialLineWidths(InitialZoomFor(media), &mut builder);
    TakeBuilderStyle(builder)
}

// cpp: FontBuilder::CreateInitialFont. `font_zoom` scales the computed size:
// the document's initial style uses the frame's layout zoom; the element
// resolver's parentless root style keeps the unzoomed medium size the
// previous resolver host used.
fn CreateInitialFont(media: &MediaValuesCachedData, font_zoom: f32, builder: &mut ComputedStyleBuilder) {
    let mut description = builder.GetFontDescription().clone();
    description.SetKeywordSize(4);
    style_builder::SetInitialStandardFontFamily(&mut description);
    description.SetSpecifiedSize(media.em_size);
    let size = media.em_size * font_zoom;
    description.SetComputedSize(size);
    description.SetAdjustedSize(size);
    style_builder::StageFontDescription(builder, &description);
}

// cpp: style_resolver.cc:2386-2423; h:103. Rechrom documents are never
// visually ordered or in design mode, StyleEngine has no StyleInitialData and
// PreferDefaultScrollbarStyles is disabled.
fn InitialStyleBuilderFor(
    media: &MediaValuesCachedData,
    color_scheme: ColorSchemeSettings,
    initial_style: &ComputedStyle,
    locale: &Option<Arc<LayoutLocale>>,
    font_zoom: f32,
) -> ComputedStyleBuilder {
    let mut builder = ComputedStyleBuilder::from_style(initial_style);
    builder.SetRtlOrdering(EOrder::kLogical);
    builder.SetZoom(InitialZoomFor(media));
    builder.SetEffectiveZoom(InitialZoomFor(media));
    builder.SetInForcedColorsMode(media.forced_colors == ForcedColors::kActive);
    builder.SetTapHighlightColorOwned(ComputedStyleInitialValues::InitialTapHighlightColor());
    let preferred = match media.preferred_color_scheme {
        PreferredColorScheme::kDark => {
            layout_style::style::color_scheme::mojom::blink::PreferredColorScheme::kDark
        }
        PreferredColorScheme::kLight => {
            layout_style::style::color_scheme::mojom::blink::PreferredColorScheme::kLight
        }
    };
    builder.SetUsedColorScheme(
        color_scheme.page_color_schemes,
        preferred,
        color_scheme.force_dark,
    );
    let mut document_font_description = builder.GetFontDescription().clone();
    document_font_description.SetLocale(locale.clone());
    style_builder::StageFontDescription(&mut builder, &document_font_description);
    builder.SetUserModify(EUserModify::kReadOnly);
    CreateInitialFont(media, font_zoom, &mut builder);
    builder
}

fn DocumentLocale() -> Option<Arc<LayoutLocale>> {
    // Document::ContentLanguage is null: no Content-Language owner.
    LayoutLocale::GetShared(&AtomicString::default())
}

/// cpp: StyleResolver::InitialStyleForElement (style_resolver.cc:2425-2427)
/// for the document's initial style.
pub fn InitialStyleForDocument(
    media: &MediaValuesCachedData,
    color_scheme: ColorSchemeSettings,
) -> Persistent<ComputedStyle> {
    let initial = CreateInitialStyle(media);
    TakeBuilderStyle(InitialStyleBuilderFor(
        media,
        color_scheme,
        StyleRef(&initial),
        &DocumentLocale(),
        media.layout_zoom_factor,
    ))
}

/// cpp: StyleResolver::StyleForViewport (style_resolver.cc:1315-1332). No
/// vision-deficiency filter owner exists, so ApplyVisionDeficiencyStyle adds
/// nothing.
pub fn ViewportStyleForDocument(
    media: &MediaValuesCachedData,
    color_scheme: ColorSchemeSettings,
) -> Persistent<ComputedStyle> {
    let initial = CreateInitialStyle(media);
    let mut builder = InitialStyleBuilderFor(
        media,
        color_scheme,
        StyleRef(&initial),
        &DocumentLocale(),
        media.layout_zoom_factor,
    );
    builder.SetZIndex(0);
    builder.SetForcesStackingContext(true);
    builder.SetDisplay(EDisplay::kBlock);
    builder.SetPosition(EPosition::kAbsolute);
    builder.SetOverflowX(EOverflow::kAuto);
    builder.SetOverflowY(EOverflow::kAuto);
    TakeBuilderStyle(builder)
}

/// cpp: StyleResolver::ShouldStopBodyPropagation (style_resolver.cc:3429-3449)
/// over ComputedStyle::ShouldApplyAnyContainment(element, display_style,
/// effective_containment) (computed_style.h), which the source DCHECKs equal
/// to the LayoutObject's answer for <html> and <body>. `generates_box` is
/// `body_or_html.GetLayoutObject()` (the element's box decision this style
/// update made; LayoutObjectIsNeeded). ShouldUseContentDataForElement is not
/// modelled for the root or body (content on them replaces no box).
fn ShouldStopBodyPropagation(style: &ComputedStyle, generates_box: bool) -> bool {
    use layout_style::style::computed_style_constants::Containment;
    if !generates_box {
        return true;
    }
    let containment = style.EffectiveContainment();
    if containment & Containment::kContainsStyle.value() as u32 != 0 {
        return true;
    }
    let display = style.Display();
    if display == EDisplay::kInline {
        return false;
    }
    let table_type = style.IsDisplayTableType();
    if containment & Containment::kContainsSize.value() as u32 != 0
        && (!table_type || display == EDisplay::kTableCaption)
    {
        return true;
    }
    containment
        & (Containment::kContainsLayout.value() | Containment::kContainsPaint.value()) as u32
        != 0
        && (!table_type
            || matches!(
                display,
                EDisplay::kTable
                    | EDisplay::kInlineTable
                    | EDisplay::kTableCell
                    | EDisplay::kTableCaption
            ))
}

/// cpp: StyleResolver::PropagateStyleToViewport (style_resolver.cc:3451-3705),
/// which StyleEngine::UpdateStyleAndLayoutTree runs after the recalc
/// (style_engine.cc:4237) and which LayoutView::SetStyle receives. The
/// viewport style is StyleForViewport (`viewport_style`) with the document
/// element's and the first body's propagated values: writing mode and
/// direction, the canvas background (clip border-box, scroll attachment as
/// local), overflow (visible as auto, clip as hidden) and overflow-anchor,
/// overscroll-behavior, color, touch-action, scroll-behavior, color-scheme,
/// scrollbar gutter/width/color, forced-color-adjust and the scroll-snap
/// container values. Use counters and the ChromeClient overscroll
/// notification of the source are omitted; Rechrom's SetViewportStyle
/// compares the result, so the `changed` bookkeeping folds into that.
pub fn PropagateStyleToViewport(
    document: &Document,
    media: &MediaValuesCachedData,
    viewport_style: &ComputedStyle,
) -> Persistent<ComputedStyle> {
    use layout_style::css::style_color::StyleColor;
    use layout_style::style::computed_style_constants::{EFillAttachment, EFillBox};
    use layout_style_paint::visited_dependent_color::{ColorLonghand, VisitedDependentColor};
    use style_values::EOverflowAnchor;

    // `document_element && document_element->GetLayoutObject() ?
    // document_element->GetComputedStyle() : nullptr`.
    let document_element = document.DocumentElement();
    let document_element_resolved = document_element.and_then(|element| {
        document
            .ResolvedStyleFor(element)
            .filter(|resolved| resolved.generates_box)
    });
    let document_element_style = document_element_resolved
        .and_then(|resolved| unsafe { resolved.computed_style_owner.Get().as_ref() });
    let body_style = document.FirstBodyElement().and_then(|body| {
        let body_resolved = document.ResolvedStyleFor(body)?;
        let body_style = unsafe { body_resolved.computed_style_owner.Get().as_ref() }?;
        let root_resolved = document.ResolvedStyleFor(document_element?)?;
        let root_style = unsafe { root_resolved.computed_style_owner.Get().as_ref() }?;
        (!ShouldStopBodyPropagation(root_style, root_resolved.generates_box)
            && !ShouldStopBodyPropagation(body_style, body_resolved.generates_box))
        .then_some(body_style)
    });

    let mut builder = ComputedStyleBuilder::from_style(viewport_style);

    // Writing mode and direction.
    let direction_style = body_style.or(document_element_style);
    // Without a source the StyleForViewport initial values (horizontal-tb,
    // ltr) stay.
    builder.SetWritingMode(direction_style.map_or(viewport_style.GetWritingMode(), |style| {
        style.GetWritingMode()
    }));
    builder.SetDirection(direction_style.map_or(TextDirection::kLtr, |style| style.Direction()));

    // Background.
    let mut background_style = document_element_style;
    if let (Some(body), Some(root)) = (body_style, document_element_style) {
        // <html> with no background steals its first <body>'s
        // (LayoutBoxModelObject::BackgroundTransfersToView).
        if !root.HasBackground() {
            background_style = Some(body);
        }
    }
    if let Some(background_style) = background_style {
        // CSS image animation does not propagate from the body.
        if let Some(root) = document_element_style {
            if root.ImageAnimation() != foundation::ImageAnimationEnum::kNormal {
                builder.SetImageAnimation(root.ImageAnimation());
            }
        }
        let background_color = VisitedDependentColor(
            background_style,
            ColorLonghand::kBackgroundColor,
            None,
        );
        let mut background_layers = background_style.BackgroundLayers().clone();
        let mut layer: *mut layout_style::style::fill_layer::FillLayer = &mut background_layers;
        while let Some(current) = unsafe { layer.as_mut() } {
            // The root background always paints the whole canvas.
            current.SetClip(EFillBox::kBorder);
            // The root element does not scroll; positioning against it is
            // positioning against the viewport's scrolled box.
            if current.Attachment() == EFillAttachment::kScroll {
                current.SetAttachment(EFillAttachment::kLocal);
            }
            layer = current.NextMut();
        }
        builder.SetBackgroundColor(&StyleColor::from_color(background_color));
        *builder.AccessBackgroundLayers() = background_layers;
        builder.SetImageRendering(background_style.ImageRendering());
    }
    // In forced colors mode the internal forced background color propagates
    // from the root element (csswg-drafts#6307).
    if media.forced_colors == ForcedColors::kActive {
        let color = document_element_style.map_or(foundation::Color::kTransparent, |style| {
            style
                .InternalForcedBackgroundColor()
                .Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), None)
        });
        builder.SetInternalForcedBackgroundColor(&StyleColor::from_color(color));
    }

    // Overflow.
    let mut overflow_style = document_element_style;
    if let (Some(body), Some(root)) = (body_style, document_element_style) {
        if root.IsOverflowVisibleAlongBothAxes() {
            overflow_style = Some(body);
        }
    }
    // PropagateOverscrollBehaviorFromRoot is stable at the pinned revision.
    let overscroll_behavior_style = document_element_style;
    // Without a source the initial kAuto of StyleForViewport stays.
    builder.SetOverscrollBehaviorX(overscroll_behavior_style.map_or(
        viewport_style.OverscrollBehaviorX(),
        |style| style.OverscrollBehaviorX(),
    ));
    builder.SetOverscrollBehaviorY(overscroll_behavior_style.map_or(
        viewport_style.OverscrollBehaviorY(),
        |style| style.OverscrollBehaviorY(),
    ));
    let mut overflow_x = EOverflow::kAuto;
    let mut overflow_y = EOverflow::kAuto;
    // StyleForViewport's initial overflow-anchor is auto.
    let mut overflow_anchor = viewport_style.OverflowAnchor();
    if let Some(style) = overflow_style {
        // Visible overflow on the viewport is treated as auto, clip as hidden.
        let viewport_overflow = |overflow: EOverflow| match overflow {
            EOverflow::kVisible => EOverflow::kAuto,
            EOverflow::kClip => EOverflow::kHidden,
            other => other,
        };
        overflow_x = viewport_overflow(style.OverflowX());
        overflow_y = viewport_overflow(style.OverflowY());
        overflow_anchor = match style.OverflowAnchor() {
            EOverflowAnchor::kVisible => EOverflowAnchor::kAuto,
            other => other,
        };
    }
    builder.SetOverflowX(overflow_x);
    builder.SetOverflowY(overflow_y);
    builder.SetOverflowAnchor(overflow_anchor);

    // Color.
    if let Some(style) = document_element_style {
        builder.SetColor(&StyleColor::from_color(VisitedDependentColor(
            style,
            ColorLonghand::kColor,
            None,
        )));
    }

    // Misc.
    if let Some(style) = document_element_style {
        builder.SetEffectiveTouchAction(style.EffectiveTouchAction());
        builder.SetScrollBehavior(style.GetScrollBehavior());
        builder.SetDarkColorScheme(style.DarkColorScheme());
        builder.SetColorSchemeForced(style.ColorSchemeForced());
        builder.SetScrollbarGutter(style.ScrollbarGutter());
        builder.SetScrollbarWidth(style.ScrollbarWidth());
        builder.SetScrollbarColor(foundation::Member::from_ptr(style.ScrollbarColor()));
        builder.SetForcedColorAdjust(style.ForcedColorAdjust());
        builder.SetColorSchemeFlagsIsNormal(style.ColorSchemeFlagsIsNormal());
        // PropagateScrollSnapStyleToViewport (style_resolver.cc:3406-3425).
        builder.SetScrollSnapType(style.GetScrollSnapType());
        builder.SetScrollPaddingTop(style.ScrollPaddingTop());
        builder.SetScrollPaddingRight(style.ScrollPaddingRight());
        builder.SetScrollPaddingBottom(style.ScrollPaddingBottom());
        builder.SetScrollPaddingLeft(style.ScrollPaddingLeft());
    }

    builder.UpdateFontOrientation();
    TakeBuilderStyle(builder)
}

// cpp: ComputedStyle::IsDisplayInlineType.
fn IsDisplayInlineType(display: EDisplay) -> bool {
    matches!(
        display,
        EDisplay::kInline | EDisplay::kInlineBlock | EDisplay::kInlineFlex | EDisplay::kInlineGrid
    )
}

// cpp: style_resolver.h:66-72,415-437. No Clone/Copy: Chromium deletes
// copying and assignment. Every member is used through `&self`; the members
// StyleResolver mutates use interior mutability.
pub struct StyleResolver<'d> {
    // cpp: style_resolver.h:415
    matched_properties_cache_: SharedMatchedPropertiesCache,
    // cpp: style_resolver.h:421
    initial_style_: OnceCell<Persistent<ComputedStyle>>,
    // cpp: style_resolver.h:425-427
    media_controls_cache_key_: RefCell<Option<Rc<RuleSet>>>,
    media_controls_cached_rule_set_group_: RefCell<RuleSetGroup>,
    // cpp: style_resolver.h:436-437
    print_media_type_: Cell<bool>,
    was_viewport_resized_: Cell<bool>,
    // cpp: style_resolver.h:429 document_, and the Document / LocalFrame /
    // StyleEngine facts StyleResolver reads through it.
    document: &'d Document,
    media: &'d MediaValuesCachedData,
    locale: Option<Arc<LayoutLocale>>,
    // StyleEngine's active author RuleSets (ScopedStyleResolver per TreeScope)
    // and selector environment.
    author_rule_sets: Rc<Vec<ActiveStyleSheetRuleSet>>,
    selectors: Rc<RefCell<SelectorDocumentState>>,
    selector_backend: Rc<SelectorDocument<'d>>,
    // CSSDefaultStyleSheets.
    html_user_agent_rules: ActiveStyleSheetRuleSet,
    svg_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    mathml_user_agent_rules: Option<ActiveStyleSheetRuleSet>,
    default_style_sheets: Rc<CSSDefaultStyleSheets>,
    declarations: Rc<StyleResolverDeclarationCache>,
    vtt_style_sheets: Rc<VTTStyleSheetRules>,
    collaborators: StyleResolverInputs<'d>,
    // The facts this resolution publishes to StyleEngine.
    cascade_custom_output: RefCell<Option<Rc<CustomProperties>>>,
    referenced_custom_properties: RefCell<CustomPropertyNameSet>,
    local_custom_properties: RefCell<CustomPropertyNameSet>,
    variable_dependencies_complete: Cell<bool>,
    base_style_metrics: RefCell<BaseStyleMetrics>,
    matched_signatures: RefCell<Vec<(MatchedRuleIdentity, u32, u32)>>,
    failures: RefCell<Vec<StyleResolutionFailure>>,
    // ComputedStyleBuilder stores StyleBaseData as a raw Oilpan Member. Keep
    // the GC root alive until TakeStyle transfers that Member into the final
    // rooted ComputedStyle.
    base_data_roots: RefCell<Vec<Persistent<StyleBaseData>>>,
}

impl<'d> StyleResolver<'d> {
    // cpp: style_resolver.cc:645-647; h:68-70
    fn new(inputs: RuleMatchingInputs<'d>, collaborators: StyleResolverInputs<'d>) -> Self {
        let RuleMatchingInputs {
            document,
            element_index: _,
            media,
            html_user_agent_rules,
            svg_user_agent_rules,
            mathml_user_agent_rules,
            author_rule_sets,
        } = inputs;
        let matched_properties_cache = collaborators.matched_properties_cache.clone().unwrap_or_else(|| {
            Rc::new(RefCell::new(MatchedPropertiesCache::new_in(
                document.MatchedPropertiesAllocator().clone(),
            )))
        });
        let selectors = collaborators.selectors.clone().unwrap_or_default();
        if let Some(scrollbar) = collaborators.scrollbar.as_ref() {
            selectors.borrow_mut().page_is_active = scrollbar.page_active;
        }
        let selector_backend = collaborators.selector_backend.clone().unwrap_or_else(|| {
            let mut selectors = selectors.borrow_mut();
            selectors.interaction = collaborators.interaction;
            selectors.BindDocument(document)
        });
        let default_style_sheets = collaborators.resolver_batch.clone().unwrap_or_default();
        let declarations = collaborators.declarations.clone().unwrap_or_else(|| {
            Rc::new(StyleResolverDeclarationCache::new_in(
                Default::default(), document.MatchedPropertiesAllocator().clone(),
            ))
        });
        let vtt_style_sheets = collaborators.vtt_style_sheets.clone().unwrap_or_default();
        let resolver = Self {
            matched_properties_cache_: matched_properties_cache,
            initial_style_: OnceCell::new(),
            media_controls_cache_key_: RefCell::new(None),
            media_controls_cached_rule_set_group_: RefCell::new(RuleSetGroup::new(0)),
            print_media_type_: Cell::new(false),
            was_viewport_resized_: Cell::new(false),
            document,
            media,
            locale: DocumentLocale(),
            author_rule_sets,
            selectors,
            selector_backend,
            html_user_agent_rules,
            svg_user_agent_rules,
            mathml_user_agent_rules,
            default_style_sheets,
            declarations,
            vtt_style_sheets,
            collaborators,
            cascade_custom_output: RefCell::new(None),
            referenced_custom_properties: RefCell::new(CustomPropertyNameSet::default()),
            local_custom_properties: RefCell::new(CustomPropertyNameSet::default()),
            variable_dependencies_complete: Cell::new(false),
            base_style_metrics: RefCell::new(BaseStyleMetrics::default()),
            matched_signatures: RefCell::new(Vec::new()),
            failures: RefCell::new(Vec::new()),
            base_data_roots: RefCell::new(Vec::new()),
        };
        resolver.UpdateMediaType();
        resolver
    }

    /// Records an operation whose owner Rechrom does not retain yet; the
    /// resolution is then rejected as a whole.
    fn unsupported(&self, operation: &'static str) {
        let value = StyleResolutionFailure::Unsupported(operation);
        let mut failures = self.failures.borrow_mut();
        if !failures.contains(&value) {
            failures.push(value);
        }
    }

    fn take_failures(&self) -> Vec<StyleResolutionFailure> {
        std::mem::take(&mut *self.failures.borrow_mut())
    }

    // cpp: style_resolver.cc:2352-2357; h:90
    pub fn InitialStyle(&self) -> &Persistent<ComputedStyle> {
        // The document-lifetime initial style is retained by the resolver
        // batch (CSSDefaultStyleSheets::InitialStyle), not rebuilt for each
        // element's resolver.
        self.initial_style_
            .get_or_init(|| self.default_style_sheets.InitialStyle(self.media))
    }

    // cpp: style_resolver.cc:2359-2361; h:91
    pub fn InvalidateInitialStyle(&mut self) {
        self.initial_style_.take();
    }

    // cpp: style_resolver.cc:2363-2365; h:94
    pub fn CreateComputedStyleBuilder(&self) -> ComputedStyleBuilder {
        ComputedStyleBuilder::from_style(StyleRef(self.InitialStyle()))
    }

    // cpp: style_resolver.cc:2367-2370; h:97-98
    pub fn CreateComputedStyleBuilderInheritingFrom(
        &self,
        parent_style: &ComputedStyle,
    ) -> ComputedStyleBuilder {
        ComputedStyleBuilder::from_initial_and_parent(
            StyleRef(self.InitialStyle()),
            parent_style,
            IsAtShadowBoundary::kNotAtShadowBoundary,
        )
    }

    // cpp: style_resolver.cc:2372-2378; h:106
    pub fn InitialZoom(&self) -> f32 {
        InitialZoomFor(self.media)
    }

    // cpp: style_resolver.cc:2386-2423; h:103
    pub fn InitialStyleBuilderForElement(&self) -> ComputedStyleBuilder {
        InitialStyleBuilderFor(
            self.media,
            self.collaborators.color_scheme_settings,
            StyleRef(self.InitialStyle()),
            &self.locale,
            1.0,
        )
    }

    // cpp: style_resolver.cc:2425-2427; h:104
    pub fn InitialStyleForElement(&self) -> Persistent<ComputedStyle> {
        TakeBuilderStyle(self.InitialStyleBuilderForElement())
    }

    // cpp: style_resolver.cc:2753-2755; h:216
    pub fn InvalidateMatchedPropertiesCache(&self) {
        self.matched_properties_cache_.borrow_mut().Clear();
    }

    // cpp: style_resolver.cc:2757-2759; h:217
    pub fn InvalidateMatchedPropertiesCacheForViewportUnits(&self) {
        self.matched_properties_cache_
            .borrow_mut()
            .ClearViewportDependent();
    }

    // cpp: style_resolver.cc:2761-2765; h:219. StyleEngine::UpdateActiveStyle
    // runs in the engine's own lifecycle before resolution.
    pub fn SetResizedForViewportUnits(&self) {
        self.was_viewport_resized_.set(true);
        self.matched_properties_cache_
            .borrow_mut()
            .ClearViewportDependent();
    }

    // cpp: style_resolver.cc:2767-2769; h:220
    pub fn ClearResizedForViewportUnits(&self) {
        self.was_viewport_resized_.set(false);
    }

    // cpp: style_resolver.h:221
    pub fn WasViewportResized(&self) -> bool {
        self.was_viewport_resized_.get()
    }

    // cpp: style_resolver.cc:3315-3324; h:224
    pub fn UpdateMediaType(&self) {
        let was_print = self.print_media_type_.get();
        self.print_media_type_.set(Printing(self.media));
        if was_print != self.print_media_type_.get() {
            self.matched_properties_cache_
                .borrow_mut()
                .ClearViewportDependent();
        }
    }

    // cpp: style_resolver.cc:3336-3338; h:393
    fn IsForcedColorsModeEnabled(&self) -> bool {
        self.media.forced_colors == ForcedColors::kActive
    }

    // ---- Element facts ----

    // cpp: Element::GetComputedStyle.
    fn ElementComputedStyle(&self, element: usize) -> Option<Persistent<ComputedStyle>> {
        self.document
            .ResolvedStyleFor(element)
            .map(|resolved| resolved.computed_style_owner.clone())
    }

    // cpp: Element::IsLink (HTMLAnchorElement, HTMLAreaElement, HTMLLinkElement).
    // The tag-name test compares in place, as Blink's HasTagName compares
    // QualifiedNames, instead of lowercasing a copy per call.
    fn IsLink(&self, element: usize) -> bool {
        let node = self.document.Node(element);
        let name = node.Name();
        (name.eq_ignore_ascii_case("a")
            || name.eq_ignore_ascii_case("area")
            || name.eq_ignore_ascii_case("link"))
            && node.FindAttribute("href").is_some()
    }

    fn IsBodyElement(&self, element: usize) -> bool {
        self.document
            .Node(element)
            .Name()
            .eq_ignore_ascii_case("body")
    }

    // cpp: IsA<HTMLAnchorElementBase>.
    fn IsAnchorOrAreaElement(&self, element: usize) -> bool {
        let node = self.document.Node(element);
        let name = node.Name();
        name.eq_ignore_ascii_case("a") || name.eq_ignore_ascii_case("area")
    }

    // cpp: Element::IsAtShadowBoundary (style_resolver.cc:1553-1557
    // ComputedStyleBuilder at-shadow-boundary inheritance).
    fn IsAtShadowBoundary(&self, element: usize) -> bool {
        self.document
            .ContainingShadowRoot(element)
            .is_some_and(|root| self.document.Node(element).Parent() == Some(root))
    }

    // cpp: style_adjuster.cc:376-386 IsAtMediaUAShadowBoundary: the element's
    // parent is a ShadowRoot whose host is an HTMLMediaElement.
    fn IsAtMediaUAShadowBoundary(&self, element: usize) -> bool {
        self.IsAtShadowBoundary(element)
            && self
                .document
                .ContainingShadowRoot(element)
                .and_then(|root| self.document.ShadowHost(root))
                .is_some_and(|host| {
                    let host = self.document.Node(host);
                    host.IsHTMLElement("video") || host.IsHTMLElement("audio")
                })
    }

    // cpp: Element::HasCustomStyleCallbacks. SVGElement, HTMLFormControlElement,
    // HTMLFrameOwnerElement, HTMLPlugInElement and the specialized HTML
    // constructors set this bit; UA implementation elements and image failure
    // also have callbacks.
    fn HasCustomStyleCallbacks(&self, element: usize) -> bool {
        let node = self.document.Node(element);
        self.document.HasCustomStyleCallbacks(element)
            || self.document.HasDateTimeEditCustomStyle(element)
            || node.Namespace() == DOMNamespace::kSVG
            || self.document.ShadowPseudoId(element).is_some()
            || node.Namespace() == DOMNamespace::kHTML
                && matches!(
                    node.Name(),
                    "button"
                        | "fieldset"
                        | "input"
                        | "output"
                        | "select"
                        | "textarea"
                        | "meter"
                        | "progress"
                        | "canvas"
                        | "frameset"
                        | "frame"
                        | "iframe"
                        | "object"
                        | "embed"
                        | "audio"
                        | "video"
                        | "img"
                        | "permission"
                        | "geolocation"
                        | "usermedia"
                )
    }

    // cpp: StyleResolver::GetCascadeFilter (StyleResolverState::IsForHighlight).
    fn GetCascadeFilter(&self) -> CascadeFilter {
        let filter = CascadeFilter::new();
        if IsHighlightPseudoElement(self.collaborators.pseudo_id) {
            filter.Add(CSSProperty::kValidForHighlight)
        } else {
            filter
        }
    }

    // cpp: PropertySetProperties over an inline declaration block. The
    // resolver freezes every parsed inline declaration before it reaches the
    // incremental path; a mutable block is an unsupported external owner.
    fn PropertySetProperties<'p>(
        &self,
        set: &'p RulePropertySetRef,
    ) -> &'p [CSSPropertyValue] {
        match set.as_ref() {
            CSSPropertyValueSetRuleHandle::Immutable(set) => set.Properties(),
            CSSPropertyValueSetRuleHandle::Mutable(_) => {
                self.unsupported("base:mutable-property-set-properties");
                &[]
            }
        }
    }

    // ---- StyleRequest / StyleRecalcContext / StyleResolverState ----

    // cpp: StyleRequest for this resolution (style_request.h:38-103).
    fn NewStyleRequest(&self) -> StyleRequest {
        let collaborators = &self.collaborators;
        if collaborators.pseudo_id == PseudoId::kPseudoIdNone {
            StyleRequest::Element()
        } else if collaborators.originating_pseudo_id != PseudoId::kPseudoIdNone {
            StyleRequest::NestedPseudo(collaborators.originating_pseudo_id, collaborators.pseudo_id)
        } else {
            let mut request =
                StyleRequest::Pseudo(collaborators.pseudo_id, collaborators.pseudo_argument.clone());
            request.search_text = collaborators.search_text;
            request.scrollbar = collaborators.scrollbar.clone();
            request.scrollbar_part = collaborators.scrollbar_part;
            request
        }
    }

    // cpp: StyleRecalcContext for this resolution (style_recalc_context.cc:15-71).
    fn NewStyleRecalcContext(&self) -> StyleRecalcContext {
        let mut context = self.collaborators.subject_node.map_or_else(
            StyleRecalcContext::default,
            |node| {
                let size_container = self.collaborators.container_runtime.and_then(|runtime| {
                    runtime.NearestSizeContainerForStyleRequest(node, self.collaborators.pseudo_id)
                });
                StyleRecalcContext::ForStyleRequest(
                    self.document,
                    node,
                    self.collaborators.pseudo_id,
                    size_container,
                )
            },
        );
        context.can_use_incremental_style = self.collaborators.incremental_style.is_some();
        context
    }

    // cpp: StyleResolverState::StyleResolverState (style_resolver_state.cc:98-139).
    fn NewStyleResolverState(&self, element: usize, request: &StyleRequest) -> StyleResolverState {
        StyleResolverState {
            element,
            pseudo: request.id != PseudoId::kPseudoIdNone,
            pseudo_id: request.id,
            builder: ComputedStyleBuilder::from_style(InitialStyleSingleton()),
            parent: request.parent_override.clone().map(Rc::new),
            layout_parent: request
                .layout_parent_override
                .clone()
                .or_else(|| request.parent_override.clone())
                .map(Rc::new),
            originating_style: None,
            output: None,
            had_no_matched_properties: false,
            conditionally_affects_animations: false,
            has_tree_scoped_reference: false,
            rejected_legacy_overlapping: false,
            length_conversion_flags: 0,
            incremental_properties: Vec::new(),
        }
    }

    // cpp: StyleResolverState::TakeStyle.
    fn TakeStyle(&self, state: &mut StyleResolverState) -> Rc<Persistent<ComputedStyle>> {
        if state.output.is_none() {
            state.output = Some(Rc::new(Persistent::from_ptr(
                state.builder.TakeStyle() as *mut ComputedStyle
            )));
        }
        state.output.as_ref().unwrap().clone()
    }

    // cpp: StyleResolverState::CanTriggerAnimations. The document samples
    // CSS animations and transitions itself; a resolution never starts them.
    fn CanTriggerAnimations(&self, _state: &StyleResolverState) -> bool {
        false
    }

    // cpp: StyleResolverState::ElementLinkState / InsideLink. The retained
    // document does not expose Blink's VisitedLinkState owner: a real link
    // has the unvisited state; descendants inherit it from their parent.
    fn StateInsideLink(&self, state: &StyleResolverState) -> EInsideLink {
        let inherited = state
            .parent
            .as_ref()
            .map_or(EInsideLink::kNotInsideLink, |parent| StyleRef(parent).InsideLink());
        if !state.pseudo && self.IsLink(state.element) {
            EInsideLink::kInsideUnvisitedLink
        } else {
            inherited
        }
    }

    // cpp: StyleResolverState::GetAnimatingElement. The retained
    // ElementAnimations owner exists while the document has a sampled effect
    // or interpolations for the animation subject.
    fn StateAnimatingElement(&self, state: &StyleResolverState) -> Option<usize> {
        let animation_subject = if state.pseudo {
            self.collaborators.animation_subject_node?
        } else {
            state.element
        };
        let (transform, opacity) = self
            .document
            .AnimationPropertyFlags(self.document.Node(animation_subject).Id());
        if transform || opacity {
            browser_tracing::instant(
                "style",
                "Style.RetainedAnimationOwner",
                &[
                    ("node_id", self.document.Node(animation_subject).Id() as f64),
                    ("transform", transform as u8 as f64),
                    ("opacity", opacity as u8 as f64),
                ],
            );
        }
        (transform
            || opacity
            || self.collaborators.animations.is_some_and(|map| !map.IsEmpty())
            || self.collaborators.transitions.is_some_and(|map| !map.IsEmpty()))
        .then_some(animation_subject)
    }

    // cpp: Element::GetElementAnimations, over the document's sampled
    // animation effects and this resolution's interpolations.
    fn ElementAnimations(&self, element: usize) -> Option<ElementAnimations> {
        let (effect_transform, effect_opacity) = self
            .document
            .AnimationPropertyFlags(self.document.Node(element).Id());
        let animations = ElementAnimations {
            has_animations: effect_transform
                || effect_opacity
                || self.collaborators.animations.is_some_and(|map| !map.IsEmpty()),
            has_transitions: self.collaborators.transitions.is_some_and(|map| !map.IsEmpty()),
        };
        (self
            .collaborators
            .animation_subject_node
            .or(self.collaborators.subject_node)
            == Some(element)
            && (animations.has_animations || animations.has_transitions))
            .then_some(animations)
    }

    // cpp: StyleResolverState::SetComputedStyleFlagsFromAuthorFlags
    // (style_resolver_state.cc:546-567), preceded by the incremental inline
    // style application the ApplyBaseStyle branch recorded.
    fn SetComputedStyleFlagsFromAuthorFlags(&self, state: &mut StyleResolverState, flags: u64) {
        if !state.incremental_properties.is_empty() {
            let _trace = browser_tracing::span(
                "style_resolve",
                "StyleResolver.ApplyInlineStyleIncrementally",
            );
            let properties = std::mem::take(&mut state.incremental_properties);
            // cpp: StyleResolver::ApplyBaseStyle (style_resolver.cc:1958-2095)
            // clones the element's current ComputedStyle, variables included,
            // and applies only the inline declarations on top of it. The
            // previous custom-property owner is that cloned variable state; it
            // is republished below by sharing the previous owner. The inline
            // declarations never read it (CanApplyInlineStyleIncrementally
            // rejects var()/env() values).
            let inputs_trace =
                browser_tracing::span("style_resolve", "StyleResolver.InlineCascadeInputs");
            let inputs = StyleCascadeInputs {
                document: Some(self.document),
                media: self.media.clone(),
                base: InitialStyleSingletonHandle(),
                parent: state.parent.as_deref().cloned(),
                root_style: self.collaborators.root_style.clone(),
                match_result: MatchResult::default(),
                root_font_size: self.collaborators.root_font_size,
                color_scheme_settings: self.collaborators.color_scheme_settings,
                system_colors: self.collaborators.system_colors,
                text_link_text_color: self.collaborators.text_link_text_color,
                link_color: self.collaborators.link_color,
                visited_link_color: self.collaborators.visited_link_color,
                active_link_color: self.collaborators.active_link_color,
                is_document_element: false,
                pseudo_id: self.collaborators.pseudo_id,
                // The incremental request is never for a pseudo element.
                originating_style: None,
                subject_node: self.collaborators.subject_node,
                container_runtime: self.collaborators.container_runtime,
                custom_properties: None,
                parent_custom_properties: self.collaborators.parent_custom_properties,
                substitution_context: self.collaborators.substitution_context,
                image_resolver: self.collaborators.image_resolver,
                property_registry: self.collaborators.property_registry,
                function_registry: self.collaborators.function_registry,
                animations: None,
                transitions: None,
                font_metrics: self.collaborators.font_metrics,
            };
            drop(inputs_trace);
            let result =
                crate::style_cascade::ApplyInlineProperties(inputs, &mut state.builder, &properties);
            match result {
                Ok(length_flags) => {
                    let _publish_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleResolver.InlinePublishRetainedOutputs",
                    );
                    state.length_conversion_flags |= length_flags;
                    let old = self
                        .collaborators
                        .incremental_style
                        .as_ref()
                        .expect("incremental style owns previous outputs");
                    *self.cascade_custom_output.borrow_mut() = Some(old.custom_properties.clone());
                    self.matched_signatures
                        .borrow_mut()
                        .extend_from_slice(old.matched_signatures);
                    if let (Some(referenced), Some(local)) =
                        (old.referenced_custom_properties, old.local_custom_properties)
                    {
                        MergeSharedNameSet(
                            &mut self.referenced_custom_properties.borrow_mut(),
                            referenced,
                        );
                        MergeSharedNameSet(&mut self.local_custom_properties.borrow_mut(), local);
                        self.variable_dependencies_complete.set(true);
                    }
                    self.base_style_metrics
                        .borrow_mut()
                        .incremental_style_updates += 1;
                }
                Err(errors) => self.failures.borrow_mut().extend(
                    errors
                        .into_iter()
                        .map(StyleResolutionFailure::Cascade),
                ),
            }
        }
        // cpp: style_resolver_state.cc:546-567.
        if flags & CSSProperty::kBackground != 0 {
            state.builder.SetHasAuthorBackground();
        }
        if flags & CSSProperty::kBorder != 0 {
            state.builder.SetHasAuthorBorder();
        }
        if flags & CSSProperty::kBorderRadius != 0 {
            state.builder.SetHasAuthorBorderRadius();
        }
        let inside_link = self.StateInsideLink(state);
        if (inside_link != EInsideLink::kInsideVisitedLink
            && flags & CSSProperty::kHighlightColors != 0)
            || (inside_link == EInsideLink::kInsideVisitedLink
                && flags & CSSProperty::kVisitedHighlightColors != 0)
        {
            state.builder.SetHasAuthorHighlightColors();
        }
    }

    // cpp: ComputedStyleBuilder::SetBaseData, rooting the StyleBaseData.
    fn SetBaseData(&self, builder: &mut ComputedStyleBuilder, data: Option<Persistent<StyleBaseData>>) {
        let pointer = data
            .as_ref()
            .map_or(std::ptr::null_mut(), |data| data.Get());
        if let Some(data) = data {
            self.base_data_roots.borrow_mut().push(data);
        }
        builder.SetBaseData(pointer)
    }

    // ---- StyleResolver base style (style_resolver.cc:149-289,429-567,
    // 1334-2095,2572-3001,3181-3367) ----

    // cpp: style_resolver.cc:149-152
    fn IsForPseudoElement(&self, element: usize, request: &StyleRequest) -> bool {
        self.IsPseudoElement(element) || request.id != PseudoId::kPseudoIdNone
    }

    // cpp: style_resolver.cc:176-245. Rechrom has no CSSAnimations::
    // AnimationData owner: the document samples animations itself, so the
    // CSSAnimationUpdate is always empty with no previous active
    // interpolations. There is neither an old style to store
    // (ShouldStoreOldStyle) nor a pending update to set
    // (ShouldSetPendingUpdate).
    fn SetAnimationUpdateIfNeeded(
        &self,
        _context: &StyleRecalcContext,
        _state: &StyleResolverState,
        _element: usize,
    ) {
    }

    // cpp: style_resolver.cc:247-252
    fn GetElementAnimations(&self, state: &StyleResolverState) -> Option<ElementAnimations> {
        self.StateAnimatingElement(state)
            .and_then(|element| self.ElementAnimations(element))
    }

    // cpp: style_resolver.cc:261-266
    fn HasAnimationsOrTransitions(&self, state: &StyleResolverState) -> bool {
        (CSS_REGISTRY.Contains(CSSModule::Animations)
            && (!state.builder.Animations().Get().is_null()
                || !state.builder.Transitions().Get().is_null()))
            || self
                .StateAnimatingElement(state)
                .is_some_and(|element| self.ElementAnimations(element).is_some())
    }

    // cpp: style_resolver.cc:268-282. CSSAnimations::HasTimelines: the
    // sampled-animation owner retains no CSS timelines.
    fn HasTimelines(&self, state: &StyleResolverState) -> bool {
        if !CSS_REGISTRY.Contains(CSSModule::Animations) {
            return false;
        }
        let builder = &state.builder;
        !builder.ScrollTimelineName().is_empty()
            || !builder.ViewTimelineName().is_empty()
            || !builder.TimelineScope().IsNone()
    }

    // cpp: style_resolver.cc:284-289. ElementAnimations::
    // IsAnimationStyleChange is never set: the document applies sampled
    // animation values in the base cascade instead of an animation-only
    // recalc.
    fn IsAnimationStyleChange(&self, _element: usize) -> bool {
        false
    }

    // cpp: style_resolver.cc:429-507; use-counter-only branches omitted.
    fn ApplyLengthConversionFlags(&self, state: &mut StyleResolverState) {
        let flags = std::mem::take(&mut state.length_conversion_flags);
        if flags == 0 {
            return;
        }
        let builder = &mut state.builder;
        if flags & kLengthFlagEm != 0 {
            builder.SetHasEmUnits();
        }
        if flags & kLengthFlagRootFontRelative != 0 {
            builder.SetHasRootRelativeUnits();
        }
        if flags & kLengthFlagGlyphRelative != 0 {
            builder.SetHasGlyphRelativeUnits();
        }
        if flags & (kLengthFlagViewport | kLengthFlagSmallLargeViewport) != 0 {
            builder.SetHasStaticViewportUnits();
        }
        if flags & kLengthFlagDynamicViewport != 0 {
            builder.SetHasDynamicViewportUnits();
        }
        if flags & kLengthFlagContainerRelative != 0 {
            builder.SetDependsOnSizeContainerQueries(true);
            builder.SetHasContainerRelativeValue();
        }
        if flags & kLengthFlagTreeScopedReference != 0 {
            state.has_tree_scoped_reference = true;
        }
        let builder = &mut state.builder;
        if flags & kLengthFlagAnchorRelative != 0 {
            builder.SetHasAnchorFunctions();
        }
        if flags & kLengthFlagLogicalDirectionRelative != 0 {
            builder.SetHasLogicalDirectionRelativeUnits();
        }
        if flags & kLengthFlagLhRelative != 0 {
            builder.SetHasLineHeightRelativeUnits();
        }
        if flags & kLengthFlagRlhRelative != 0 {
            builder.SetHasLineHeightRelativeUnits();
            builder.SetHasRootRelativeUnits();
        }
        if flags & kLengthFlagSiblingRelative != 0 {
            builder.SetHasSiblingFunctions();
        }
        if flags & kLengthFlagElementDependentRandom != 0 {
            builder.SetHasElementDependentRandomFunctions();
        }
    }

    // cpp: style_resolver.cc:509-567. Element identity is the dom node index:
    // Document::ActiveModalDialog (document.cc:8763-8777) and
    // Fullscreen::FullscreenElementFrom (the top of the fullscreen stack) are
    // the dom Document's own state.
    fn ApplyInertness(&self, state: &mut StyleResolverState) {
        let mut html_inert = None;
        let mut css_inert = None;
        if state.builder.Interactivity() == EInteractivity::kInert
            && !state.builder.InteractivityIsInherited()
        {
            css_inert = Some(true);
        }
        // cpp: style_resolver.cc:528-548
        let element = state.element;
        let modal_element = self
            .document
            .ActiveModalDialog()
            .or_else(|| self.document.FullscreenElement());
        if let Some(modal_element) = modal_element {
            if modal_element == element {
                // Modal elements escape inertness unless the element itself is
                // inerted by an inert attribute or interactivity style.
                if html_inert.is_none() {
                    html_inert = Some(false);
                }
                if css_inert.is_none() {
                    css_inert = Some(false);
                }
            } else if self.document.DocumentElement() == Some(element) {
                // The rest of the document is inerted by modal dialogs and
                // fullscreen'ed elements.
                html_inert = Some(true);
            }
        }
        let base_data = state.builder.BaseData();
        if !base_data.is_null() {
            let base = unsafe { &*base_data }.GetBaseComputedStyle();
            assert!(!base.is_null(), "animation base data requires a style");
            if unsafe { &*base }.Display() == EDisplay::kNone {
                html_inert = Some(true);
            }
        }
        let builder = &mut state.builder;
        if let Some(value) = html_inert {
            builder.SetIsHTMLInert(value);
            builder.SetIsHTMLInertIsInherited(false);
        }
        if let Some(value) = css_inert {
            builder.SetIsCSSInert(value);
            builder.SetIsCSSInertIsInherited(false);
        }
    }

    // cpp: style_resolver.cc:1334-1341
    fn GetBaseData(&self, state: &StyleResolverState) -> Option<Persistent<StyleBaseData>> {
        let element = self.StateAnimatingElement(state)?;
        let old_style = self.ElementComputedStyle(element)?;
        let data = StyleRef(&old_style).BaseData();
        (!data.is_null()).then(|| Persistent::from_ptr(data))
    }

    // cpp: style_resolver.cc:1343-1349
    fn CachedAnimationBaseComputedStyle(
        &self,
        state: &StyleResolverState,
    ) -> Option<Persistent<ComputedStyle>> {
        let data = self.GetBaseData(state)?;
        let style = unsafe { &*data.Get() }.GetBaseComputedStyle().cast_mut();
        (!style.is_null()).then(|| Persistent::from_ptr(style))
    }

    // cpp: style_resolver.cc:1378-1505 ResolveStyle up to its final
    // `state.TakeStyle()`; h:74-76. The builder stays in `state`: the
    // engine applies its remaining element-local adjustments to the same
    // builder and takes the style once.
    fn ResolveStyle(
        &self,
        element: usize,
        context: &StyleRecalcContext,
        request: &StyleRequest,
        state: &mut StyleResolverState,
        cascade: &mut ElementCascade,
    ) {
        browser_tracing::timeline::style_resolved();
        let _trace = browser_tracing::span("style_resolve", "StyleResolver.ResolveStyle");
        self.ApplyBaseStyle(element, context, request, state, cascade);
        self.FinishResolveStyleBuilder(element, context, request, state, cascade);
    }

    // cpp: StyleResolver::ResolveStyle (style_resolver.cc:1378-1505), everything after
    // ApplyBaseStyle up to its final `state.TakeStyle()`.
    fn FinishResolveStyleBuilder(
        &self,
        element: usize,
        context: &StyleRecalcContext,
        request: &StyleRequest,
        state: &mut StyleResolverState,
        cascade: &mut ElementCascade,
    ) {
        let _trace =
            browser_tracing::span("style_resolve", "StyleResolver.FinishResolveStyleBuilder");
        if self.collaborators.is_ensuring_style {
            state.builder.SetIsEnsuredInDisplayNone();
        }
        if self.IsForPseudoElement(element, request) && state.had_no_matched_properties {
            return;
        }
        if self.ApplyAnimatedStyle(state, cascade, context) {
            self.AdjustComputedStyle(
                state,
                if self.IsForPseudoElement(element, request) {
                    None
                } else {
                    Some(element)
                },
            );
            self.RunUncacheableAdjustment(state, element, self.IsForPseudoElement(element, request));
        }
        self.ApplyAnchorData(state);
        self.ApplyInertness(state);
        if !self.IsForPseudoElement(element, request) {
            if self.IsBodyElement(element) {
                // cpp: Document::GetTextLinkColors().SetTextColor.
                self.base_style_metrics.borrow_mut().text_link_text_color =
                    Some(state.builder.GetCurrentColor());
            }
            if CSS_REGISTRY.HasProperties()
                && self.document.Node(element).Namespace() == DOMNamespace::kMathML
            {
                self.ApplyMathMLCustomStyleProperties(element, state);
            }
        }
        if let Some(animating) = self.StateAnimatingElement(state) {
            self.SetAnimationUpdateIfNeeded(context, state, animating);
        }
        let mut metrics = self.base_style_metrics.borrow_mut();
        // cpp: Document::AddViewportUnitFlags.
        metrics.viewport_unit_flags |= state.builder.ViewportUnitFlags();
        // cpp: StyleEngine::SetUsesRootRelativeUnits and siblings.
        if state.builder.HasRootRelativeUnits() {
            metrics.uses_root_relative_units = true;
        }
        if state.builder.HasGlyphRelativeUnits() {
            metrics.uses_glyph_relative_units = true;
        }
        if state.builder.HasLineHeightRelativeUnits() {
            metrics.uses_line_height_units = true;
        }
        if state.builder.HasSiblingFunctions() {
            let tree_counting_element = self.UltimateOriginatingElementOrSelf(state.element);
            if let Some(parent) = self.document.Node(tree_counting_element).Parent() {
                // cpp: ContainerNode::SetChildrenAffectedBy{Forward,Backward}
                // PositionalRules and StyleEngine::SetUsesTreeCountingFunctions.
                metrics.forward_positional_parents.insert(parent);
                metrics.backward_positional_parents.insert(parent);
                metrics.uses_tree_counting_functions = true;
            }
        }
    }

    // cpp: style_resolver.cc:1507-1521; h:83-87
    #[cfg(test)]
    fn ResolveBaseStyle(
        &self,
        element: usize,
        parent: Option<&Persistent<ComputedStyle>>,
        layout_parent: Option<&Persistent<ComputedStyle>>,
        context: &StyleRecalcContext,
    ) -> Rc<Persistent<ComputedStyle>> {
        let mut request = self.NewStyleRequest();
        request.parent_override = parent.cloned();
        request.layout_parent_override = layout_parent.cloned();
        let mut state = self.NewStyleResolverState(element, &request);
        let mut cascade = ElementCascade::default();
        self.ApplyBaseStyleNoCache(element, context, &request, &mut state, &mut cascade);
        self.TakeStyle(&mut state)
    }

    // cpp: style_resolver.cc:1523-1530
    fn FindStyleType(&self, element: usize, request: &StyleRequest) -> PseudoId {
        if self.IsPseudoElement(element) {
            self.ElementPseudoIdForStyling(element)
        } else {
            request.id
        }
    }

    // cpp: style_resolver.cc:1532-1564; h:310-315
    fn InitStyle(
        &self,
        element: usize,
        request: &StyleRequest,
        source: &Persistent<ComputedStyle>,
        parent: Option<&Persistent<ComputedStyle>>,
        originating: Option<&Persistent<ComputedStyle>>,
        state: &mut StyleResolverState,
    ) {
        let parent = parent.expect("initial style setup requires a parent");
        if IsHighlightPseudoElement(state.pseudo_id) {
            state.builder = ComputedStyleBuilder::from_style(StyleRef(parent));
            state.builder.CopyHighlightPropertiesFrom(StyleRef(
                originating.expect("highlight style requires an originating element style"),
            ));
        } else {
            let at_shadow_boundary =
                !self.IsForPseudoElement(element, request) && self.IsAtShadowBoundary(element);
            state.builder = ComputedStyleBuilder::from_initial_and_parent(
                StyleRef(source),
                StyleRef(parent),
                if at_shadow_boundary {
                    IsAtShadowBoundary::kAtShadowBoundary
                } else {
                    IsAtShadowBoundary::kNotAtShadowBoundary
                },
            );
        }
        state.builder.SetStyleType(self.FindStyleType(element, request));
        if request.id == PseudoId::kPseudoIdNone && self.IsLink(element) {
            state.builder.SetIsLink();
        }
    }

    // cpp: style_resolver.cc:1566-1595; h:346
    fn ApplyMathMLCustomStyleProperties(&self, element: usize, state: &mut StyleResolverState) {
        use MathMLProperty::*;
        let properties: &[MathMLProperty] = match self.document.Node(element).Name() {
            "mspace" => &[Baseline],
            "mpadded" => &[Baseline, PaddedDepth, PaddedLSpace, PaddedVOffset],
            "mfrac" => &[FractionBarThickness],
            "mo" => &[LSpace, RSpace, MinSize, MaxSize],
            _ => &[],
        };
        for property in properties {
            self.AddMathPropertyIfNeeded(element, state, *property);
        }
    }

    // cpp: style_resolver.cc:1597-1704. CSSMathFunctionValue::
    // HasAnchorFunctions never holds: the pinned production parser has no
    // anchor()/anchor-size() math node.
    fn CanApplyInlineStyleIncrementally(
        &self,
        element: usize,
        state: &StyleResolverState,
        request: &StyleRequest,
    ) -> bool {
        // cpp: Element::IsInlineIndependentStyleChange (StyleRecalcChange).
        if !(self.collaborators.incremental_style.is_some()
            && self.collaborators.subject_node == Some(element))
        {
            return false;
        }
        let Some(old_style) = self.ElementComputedStyle(element) else {
            return false;
        };
        if self.IsForPseudoElement(element, request) {
            return false;
        }
        let old = StyleRef(&old_style);
        if old.InsideLink() != EInsideLink::kNotInsideLink {
            return false;
        }
        if old.InlineStyleLostCascade() {
            return false;
        }
        if self.HasCustomStyleCallbacks(element) {
            return false;
        }
        if state.parent.is_none() {
            return false;
        }
        if self.GetElementAnimations(state).is_some() || !old.BaseData().is_null() {
            return false;
        }
        if old.HasAnchorEvaluator() {
            return false;
        }
        if let Some(inline_style) = self.InlineStyle(element) {
            for property in self.PropertySetProperties(&inline_style) {
                if !CSSProperty::Get(property.PropertyID()).IsIdempotent() {
                    return false;
                }
                let value = property.ValueHandle();
                if value.IsUnparsedDeclaration()
                    || value.IsPendingSubstitutionValue()
                    || value.IsCascadeDependentKeyword()
                {
                    return false;
                }
            }
        }
        true
    }

    // Repeated StyleAdjuster argument selection in cc:1421-1425,1868-1871,
    // 2045-2049.
    fn RunUncacheableAdjustment(&self, state: &mut StyleResolverState, element: usize, is_pseudo: bool) {
        let pseudo_or_element = if is_pseudo {
            // StyleResolverState::GetPseudoElement.
            self.IsPseudoElement(state.element).then_some(state.element)
        } else {
            Some(element)
        };
        // cpp: style_adjuster.cc:1423-1458 AdjustStyleForAppearance. Pseudos
        // without a concrete element have no theme owner and the source sets
        // effective appearance to none. Ordinary form controls use their
        // retained DOM type owner.
        if state.builder.Appearance() == AppearanceValue::kNone || pseudo_or_element.is_none() {
            state.builder.SetEffectiveAppearance(AppearanceValue::kNone);
            return;
        }
        if crate::layout_theme::AdjustStyle(
            self.document,
            element,
            &mut state.builder,
            self.media.inner_spin_button_width_dip,
        )
        .is_err()
        {
            self.unsupported("appearance-platform-owner");
        }
    }

    // cpp: StyleAdjuster::AdjustComputedStyle (style_adjuster.cc:1135-1387). The
    // shared display adjustment, the z-index stacking context, the image
    // layer finalization and the forced-colors adjustment.
    fn AdjustComputedStyle(&self, state: &mut StyleResolverState, element_if_not_pseudo: Option<usize>) {
        let Some(parent) = state.layout_parent.clone() else {
            self.unsupported("base:missing-layout-parent-for-adjustment");
            return;
        };
        // style_adjuster.cc:1143-1148: an HTML element that is displayed (or
        // needs a layout object) gets its element-type adjustment first.
        // Element::LayoutObjectIsNeeded is false for display:none.
        if let Some(element) = element_if_not_pseudo {
            if state.builder.Display() != EDisplay::kNone
                && self.document.Node(element).IsElement("textarea", DOMNamespace::kHTML)
            {
                crate::style_adjuster::AdjustStyleForHTMLElement(
                    &mut state.builder,
                    ElementType::kHTMLTextAreaElement,
                );
            }
        }
        // style_adjuster.cc:1213-1216: a ::scroll-marker's layout parent is
        // its ::scroll-marker-group, not its originating element; its display
        // is adjusted against the group at attachment
        // (ScrollMarkerPseudoElement::AdjustedLayoutStyle).
        if state.builder.StyleType() != PseudoId::kPseudoIdScrollMarker {
            AdjustComputedDisplayForLayout(
                &mut state.builder,
                StyleRef(&parent),
                &DisplayAdjustmentContext {
                    is_root: self.collaborators.is_document_element,
                    ..Default::default()
                },
            );
        }
        // style_adjuster.cc:1218-1230: a scroll marker group always needs
        // layout containment, since it modifies its layout box structure
        // during layout; an in-flow one also needs size containment.
        if state.builder.StyleType() == PseudoId::kPseudoIdScrollMarkerGroup {
            use layout_style::style::computed_style_constants::Containment;
            let mut containment =
                state.builder.Contain() | Containment::kContainsLayout.value() as u32;
            if !state.builder.HasOutOfFlowPosition() {
                containment |= Containment::kContainsSize.value() as u32;
            }
            state.builder.SetContain(containment);
        }
        // style_adjuster.cc:1252,1261-1282: animated recascades start from an
        // adjusted base. Recompute forcing reasons instead of retaining a
        // former explicit z-index when the sampled value becomes auto.
        state.builder.SetForcesStackingContext(false);
        crate::style_adjuster::AdjustStyleForZIndex(&mut state.builder, StyleRef(&parent));
        if self.collaborators.is_document_element
            || matches!(
                state.builder.StyleType(),
                PseudoId::kPseudoIdBackdrop | PseudoId::kPseudoIdViewTransition
            )
            || element_if_not_pseudo.is_some_and(|element| {
                self.document.IsInTopLayer(element)
                    || self
                        .document
                        .Node(element)
                        .IsElement("foreignObject", DOMNamespace::kSVG)
            })
        {
            state.builder.SetForcesStackingContext(true);
        }
        // style_adjuster.cc AdjustComputedStyle: resolve conflicting
        // overflow-x / overflow-y values right after the stacking context.
        if state.builder.OverflowX() != style_values::EOverflow::kVisible
            || state.builder.OverflowY() != style_values::EOverflow::kVisible
        {
            crate::style_adjuster::AdjustOverflow(&mut state.builder);
        }
        // style_adjuster.cc:1291-1298: text decorations propagate to every
        // in-flow descendant through BaseTextDecorationData, which takes the
        // layout parent's applied decorations unless
        // StopPropagateTextDecorations (style_adjuster.cc:394-400) holds;
        // highlight pseudos propagate decorations with inheritance only.
        // InlinePaintContext and AppliedTextDecorations read this chain.
        let stop_propagation = state.builder.IsAtomicInlineDisplayType()
            || element_if_not_pseudo.is_some_and(|element| self.IsAtMediaUAShadowBoundary(element))
            || state.builder.IsFloating()
            || state.builder.HasOutOfFlowPosition()
            || element_if_not_pseudo.is_some_and(|element| {
                self.document.Node(element).IsElement("svg", DOMNamespace::kSVG)
                    && crate::svg_presentation_attributes::IsOutermostSVG(self.document, element)
            })
            || state.builder.Display() == EDisplay::kRubyText;
        if stop_propagation || IsHighlightPseudoElement(state.pseudo_id) {
            state.builder.SetBaseTextDecorationData(foundation::Member::default());
        } else {
            state.builder.SetBaseTextDecorationData(foundation::Member::from_ptr(
                StyleRef(&parent).AppliedTextDecorationData(),
            ));
        }
        // style_adjuster.cc:1314-1321: finalize each image layer's shorter
        // longhand lists before forced colors and style publication.
        state.builder.AdjustBackgroundLayers();
        state.builder.AdjustMaskLayers();
        crate::style_adjuster::AdjustEffectiveTouchAction(
            &mut state.builder,
            StyleRef(state.parent.as_deref().unwrap_or(&parent)),
            self.document,
            element_if_not_pseudo,
        );
        if crate::style_adjuster::AdjustForForcedColorsMode(
            &mut state.builder,
            self.media,
            self.collaborators.system_colors,
        )
        .is_err()
        {
            self.unsupported("forced-colors-system-color-owner");
        }
    }

    // cpp: StyleEngine::EnsureUAStyleForPseudoElement. The caller supplies
    // the typed UA RuleSets for these pseudo elements.
    fn EnsureUAStyleForPseudoElement(&self, pseudo_id: PseudoId) {
        if !matches!(
            pseudo_id,
            PseudoId::kPseudoIdBefore
                | PseudoId::kPseudoIdAfter
                // html.css dialog::backdrop / [popover]::backdrop (top layer).
                | PseudoId::kPseudoIdBackdrop
                | PseudoId::kPseudoIdOverscrollAreaParent
                | PseudoId::kPseudoIdFirstLetter
                | PseudoId::kPseudoIdPlaceholder
                | PseudoId::kPseudoIdMarker
                | PseudoId::kPseudoIdScrollMarkerGroup
                | PseudoId::kPseudoIdScrollMarker
                | PseudoId::kPseudoIdSelection
                | PseudoId::kPseudoIdSearchText
                | PseudoId::kPseudoIdTargetText
                | PseudoId::kPseudoIdHighlight
                | PseudoId::kPseudoIdSpellingError
                | PseudoId::kPseudoIdGrammarError
                | PseudoId::kPseudoIdScrollbar
                | PseudoId::kPseudoIdScrollbarButton
                | PseudoId::kPseudoIdScrollbarCorner
                | PseudoId::kPseudoIdScrollbarThumb
                | PseudoId::kPseudoIdScrollbarTrack
                | PseudoId::kPseudoIdScrollbarTrackPiece
                | PseudoId::kPseudoIdResizer
        ) {
            self.unsupported("base:EnsureUAStyleForPseudoElement");
        }
    }

    // cpp: StyleCascade::MutableMatchResult().AddMatchedProperties.
    fn AddCascadeMatchedProperties(
        &self,
        cascade: &mut ElementCascade,
        properties: &RulePropertySetRef,
        origin: CascadeOrigin,
    ) {
        let mut data = MatchedPropertiesData::default();
        data.origin = origin;
        cascade
            .result
            .borrow_mut()
            .AddMatchedProperties(properties.clone(), None, data);
    }

    // cpp: style_resolver.cc:1736-1944; h:322-326. Runtime features
    // OverlayProperty and InheritUserModifyWithoutContenteditable are
    // disabled at the pinned revision, and every request includes all rule
    // origins (no kUAOnly request).
    fn ApplyBaseStyleNoCache(
        &self,
        element: usize,
        context: &StyleRecalcContext,
        request: &StyleRequest,
        state: &mut StyleResolverState,
        cascade: &mut ElementCascade,
    ) {
        // StyleEngine::EnsureUAStyleForElement: the typed UA RuleSets were
        // supplied by the caller.
        if request.id == PseudoId::kPseudoIdNone {
            if const { CSS_REGISTRY.HasCanonical(CSSPropertyID::kColor) }
                && self.IsForcedColorsModeEnabled()
            {
                if let Some(declarations) = self.ForcedColorsUserAgentDeclarations() {
                    self.AddCascadeMatchedProperties(cascade, &declarations, CascadeOrigin::kUserAgent);
                }
            }
            // cpp: style_resolver.cc:1767-1776. The root UA declaration
            // synthesizes color directly, bypassing property name lookup.
            if const { CSS_REGISTRY.HasCanonical(CSSPropertyID::kColor) }
                && self.document.DocumentElement() == Some(element)
            {
                self.AddCascadeMatchedProperties(
                    cascade,
                    &crate::style_cascade::apply::DocumentElementUserAgentDeclarations(),
                    CascadeOrigin::kUserAgent,
                );
            }
        }
        // cpp: style_resolver.cc:1785-1795: the ElementRuleCollector over the
        // cascade's MatchResult, with the pseudo-element request.
        if self.collaborators.incremental_style.is_some() && !state.pseudo {
            self.selectors
                .borrow()
                .ResetSubjectMatchFlags(state.element);
        }
        let inside_link = self.StateInsideLink(state);
        let mut collector_request = StyleRequest::Element();
        if self.IsPseudoElement(element) {
            self.EnsureUAStyleForPseudoElement(self.ElementPseudoIdForStyling(element));
        } else if request.id != PseudoId::kPseudoIdNone {
            collector_request = request.clone();
            self.EnsureUAStyleForPseudoElement(request.id);
        }
        if state.parent.is_none() {
            // cpp: style_resolver.cc:1796-1802.
            let initial = Rc::new(self.InitialStyleForElement());
            state.parent = Some(initial.clone());
            state.layout_parent = Some(initial);
        }
        if let Some((matching_element, matching_request)) =
            self.RuleMatchingElement(state.element, &collector_request)
        {
            let element_context = ElementResolveContext::ForElement(matching_element);
            let selector_filter = self.selector_backend.SelectorFilterForElement(matching_element);
            let mut cascade_result = cascade.result.borrow_mut();
            let mut collector = ElementRuleCollector::new(
                &self.selector_backend,
                self.collaborators.container_runtime,
                &element_context,
                context,
                &*selector_filter,
                &mut *cascade_result,
                inside_link,
            );
            collector.SetPseudoElementStyleRequest(&matching_request);
            self.MatchAllRules(state, &mut collector);
        }
        // cpp: style_resolver.cc:1824. `match_result` is the cascade's own
        // MatchResult, read in place (never copied): the cascade passes below
        // borrow it in turn and hand it back.
        if self.IsForPseudoElement(element, request)
            && cascade.result.borrow().GetMatchedProperties().is_empty()
        {
            state.had_no_matched_properties = true;
        }
        let (cache_success, element_type_for_cache) = {
            let match_result = cascade.result.borrow();
            self.ApplyMatchedCache(state, request, &match_result)
        };
        let element_if_not_pseudo = if self.IsForPseudoElement(element, request) {
            None
        } else {
            Some(element)
        };
        if cache_success.IsHit() {
            if !cache_success.IsStyleAdjusted() {
                self.AdjustComputedStyle(state, element_if_not_pseudo);
            }
        } else {
            self.ApplyPropertiesFromCascade(state, cascade);
            let display = state.builder.Display();
            state
                .builder
                .SetIsOriginalDisplayInlineType(IsDisplayInlineType(display));
            if element_type_for_cache.CacheEntryIsStyleAdjusted() {
                self.AdjustComputedStyle(state, element_if_not_pseudo);
                self.MaybeAddToMatchedPropertiesCache(
                    state,
                    &cascade.result.borrow(),
                    cache_success.key_hash,
                    &element_type_for_cache,
                );
            } else {
                self.MaybeAddToMatchedPropertiesCache(
                    state,
                    &cascade.result.borrow(),
                    cache_success.key_hash,
                    &ElementTypeForCache {
                        element_type: ElementType::kIsNotElement,
                    },
                );
                self.AdjustComputedStyle(state, element_if_not_pseudo);
            }
        }
        let is_for_pseudo_element = state.pseudo;
        self.RunUncacheableAdjustment(state, element, is_for_pseudo_element);
        let match_result = cascade.result.borrow();
        let builder = &mut state.builder;
        builder.SetHasNonUniversalHighlightPseudoStyles(
            match_result.HasNonUniversalHighlightPseudoStyles(),
        );
        builder.SetHasNonUaHighlightPseudoStyles(match_result.HasNonUaHighlightPseudoStyles());
        if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            builder.SetHighlightsDependOnSizeContainerQueries(
                match_result.HighlightsDependOnSizeContainerQueries(),
            );
        }
        if match_result.HasFlag(MatchFlag::kAffectedByDrag) {
            builder.SetAffectedByDrag();
        }
        if match_result.HasFlag(MatchFlag::kAffectedByFocusWithin) {
            builder.SetAffectedByFocusWithin();
        }
        if match_result.HasFlag(MatchFlag::kAffectedByHover) {
            builder.SetAffectedByHover();
        }
        if match_result.HasFlag(MatchFlag::kAffectedByActive) {
            builder.SetAffectedByActive();
        }
        if match_result.HasFlag(MatchFlag::kAffectedByStartingStyle) {
            builder.SetIsStartingStyle();
        }
        if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            if match_result.DependsOnSizeContainerQueries() {
                builder.SetDependsOnSizeContainerQueries(true);
            }
            if match_result.DependsOnStyleContainerQueries() {
                builder.SetDependsOnStyleContainerQueries(true);
            }
            if match_result.DependsOnScrollStateContainerQueries() {
                builder.SetDependsOnScrollStateContainerQueries(true);
            }
            if match_result.DependsOnAnchoredContainerQueries() {
                builder.SetDependsOnAnchoredContainerQueries(true);
            }
            if match_result.FirstLineDependsOnSizeContainerQueries() {
                builder.SetFirstLineDependsOnSizeContainerQueries(true);
            }
        }
        if match_result.DependsOnStaticViewportUnits() {
            builder.SetHasStaticViewportUnits();
        }
        if match_result.DependsOnDynamicViewportUnits() {
            builder.SetHasDynamicViewportUnits();
        }
        if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) && match_result.DependsOnRootUnitContainerQueries() {
            builder.SetHasRootRelativeUnits();
        }
        if match_result.ConditionallyAffectsAnimations() {
            state.conditionally_affects_animations = true;
        }
        let names = match_result.CustomHighlightNames();
        if !names.is_empty() {
            let mut retained_names = foundation::HashSet::new();
            for name in names {
                retained_names.insert(name.clone());
            }
            state.builder.SetCustomHighlightNames(&retained_names);
        }
        state
            .builder
            .SetPseudoElementStyles(match_result.PseudoElementStyles().Bits());
        let inside_link = self.StateInsideLink(state);
        state.builder.SetInsideLink(inside_link);
        self.ApplyCallbackSelectors(state);
        if self.IsLink(element) && self.IsAnchorOrAreaElement(element) {
            self.ApplyDocumentRulesSelectors(state, Some(element));
        }
        self.ApplyAnchorData(state);
    }

    // cpp: style_resolver.cc:1958-2095; h:317-321. Recompute-and-diff debug
    // verification and statistics are omitted.
    fn ApplyBaseStyle(
        &self,
        element: usize,
        context: &StyleRecalcContext,
        request: &StyleRequest,
        state: &mut StyleResolverState,
        cascade: &mut ElementCascade,
    ) {
        if self.CanTriggerAnimations(state) && self.CanReuseBaseComputedStyle(state) {
            let base = self
                .CachedAnimationBaseComputedStyle(state)
                .expect("reuse eligibility requires cached animation base style");
            state.builder = ComputedStyleBuilder::from_style(StyleRef(&base));
            let base_data = self.GetBaseData(state);
            self.SetBaseData(&mut state.builder, base_data);
            state.builder.SetStyleType(if self.IsPseudoElement(element) {
                self.ElementPseudoIdForStyling(element)
            } else {
                request.id
            });
            if state.parent.is_none() {
                let initial = Rc::new(self.InitialStyleForElement());
                state.parent = Some(initial.clone());
                state.layout_parent = Some(initial);
            }
            return;
        }
        let apply_incrementally = context.can_use_incremental_style && {
            let _trace = browser_tracing::span(
                "style_resolve",
                "StyleResolver.CanApplyInlineStyleIncrementally",
            );
            self.CanApplyInlineStyleIncrementally(element, state, request)
        };
        if apply_incrementally {
            let clone_trace =
                browser_tracing::span("style_resolve", "StyleResolver.IncrementalCloneStyle");
            let old_style = self
                .ElementComputedStyle(element)
                .expect("incremental eligibility requires a computed style");
            state.builder = ComputedStyleBuilder::from_style(StyleRef(&old_style));
            state.builder.SetSkipsContents(false);
            drop(clone_trace);
            let mut collect_trace =
                browser_tracing::span("style_resolve", "StyleResolver.IncrementalInlineProperties");
            let mut author_flags = 0u64;
            let mut inline_properties = 0usize;
            if let Some(inline_style) = self.InlineStyle(element) {
                for property in self.PropertySetProperties(&inline_style) {
                    // StyleBuilder::ApplyProperty after
                    // CSSValue::EnsureScopedValue; applied in
                    // SetComputedStyleFlagsFromAuthorFlags below.
                    state
                        .incremental_properties
                        .push((property.Name(), property.ValueHandle().clone()));
                    author_flags |= CSSProperty::Get(property.PropertyID()).GetFlags();
                    inline_properties += 1;
                }
            }
            collect_trace.set("properties", inline_properties as f64);
            drop(collect_trace);
            self.SetComputedStyleFlagsFromAuthorFlags(state, author_flags);
            let _adjust_trace =
                browser_tracing::span("style_resolve", "StyleResolver.IncrementalAdjustStyle");
            self.ApplyLengthConversionFlags(state);
            self.AdjustComputedStyle(
                state,
                if self.IsForPseudoElement(element, request) {
                    None
                } else {
                    Some(element)
                },
            );
            self.RunUncacheableAdjustment(state, element, self.IsForPseudoElement(element, request));
            self.ApplyAnchorData(state);
            return;
        }
        self.ApplyBaseStyleNoCache(element, context, request, state, cascade);
    }

    // cpp: CSSAnimations::CalculateAnimationUpdate. Document::AnimationStyles
    // is already the sampled animation update produced by the document owner;
    // CSSAnimations::UpdateAnimationFlagsForEffect still publishes the
    // current-animation flags CompositingReasonFinder consumes.
    fn CalculateAnimationUpdate(&self, state: &mut StyleResolverState, animating: usize) {
        use style_values::CSSPropertyID as Id;
        let maps = [
            self.collaborators.animations,
            self.collaborators.transitions,
        ];
        let affects = |property| maps.iter().flatten().any(|map| map.Affects(property));
        let (effect_transform, effect_opacity) = self
            .document
            .AnimationPropertyFlags(self.document.Node(animating).Id());
        let opacity = effect_opacity || affects(Id::kOpacity);
        let transform = effect_transform || affects(Id::kTransform);
        let rotate = affects(Id::kRotate);
        let scale = affects(Id::kScale);
        let translate = affects(Id::kTranslate);
        let filter = affects(Id::kFilter);
        let backdrop_filter = affects(Id::kBackdropFilter);
        let clip_path = affects(Id::kClipPath);
        state.builder.SetHasCurrentOpacityAnimation(opacity);
        state.builder.SetHasCurrentTransformAnimation(transform);
        state.builder.SetHasCurrentRotateAnimation(rotate);
        state.builder.SetHasCurrentScaleAnimation(scale);
        state.builder.SetHasCurrentTranslateAnimation(translate);
        state.builder.SetHasCurrentFilterAnimation(filter);
        state
            .builder
            .SetHasCurrentBackdropFilterAnimation(backdrop_filter);
        state.builder.SetHasCurrentClipPathAnimation(clip_path);
        if browser_tracing::enabled()
            && (effect_transform || effect_opacity || maps.iter().any(|map| map.is_some()))
        {
            browser_tracing::instant(
                "style",
                "Style.AnimationFlags",
                &[
                    ("node_id", self.document.Node(animating).Id() as f64),
                    ("opacity", opacity as u8 as f64),
                    ("transform", transform as u8 as f64),
                    ("rotate", rotate as u8 as f64),
                    ("scale", scale as u8 as f64),
                    ("translate", translate as u8 as f64),
                    ("filter", filter as u8 as f64),
                    ("clip_path", clip_path as u8 as f64),
                ],
            );
        }
        state
            .builder
            .SetHasCurrentBackgroundColorAnimation(affects(Id::kBackgroundColor));
    }

    // cpp: style_resolver.cc:2572-2675; h:379-381; debug/statistics omitted.
    // CSSAnimations::CalculateTransitionUpdate: Document::TransitionStyles
    // is the already-sampled transition bucket. CSSAnimations::
    // CalculateTimelineUpdate has no timeline owner. The compositor
    // animation update, keyframe snapshot and animation flags have no
    // compositor-effect owner for sampled declarations.
    fn ApplyAnimatedStyle(
        &self,
        state: &mut StyleResolverState,
        cascade: &mut ElementCascade,
        _context: &StyleRecalcContext,
    ) -> bool {
        let Some(animating) = self.StateAnimatingElement(state) else {
            return false;
        };
        if self.HasTimelines(state) {
            self.unsupported("base:CalculateTimelineUpdate");
        }
        if !self.HasAnimationsOrTransitions(state) {
            return false;
        }
        if !self.IsAnimationStyleChange(animating) || state.builder.BaseData().is_null() {
            // cpp: StyleBaseData::Create(state.StyleBuilder().CloneStyle(),
            // cascade.GetImportantSet()).
            let base_style =
                Persistent::from_ptr(state.builder.CloneStyle() as *mut ComputedStyle);
            let base = Persistent::from_ptr(StyleBaseData::Create(
                base_style.Get(),
                cascade
                    .important_set
                    .take()
                    .map(|set| Box::new(set.as_ref().clone())),
            ));
            self.SetBaseData(&mut state.builder, Some(base));
        }
        self.CalculateAnimationUpdate(state, animating);
        let apply = self.collaborators.animations.is_some_and(|map| !map.IsEmpty())
            || self.collaborators.transitions.is_some_and(|map| !map.IsEmpty());
        if apply {
            cascade.animations = Some(self.collaborators.animations.cloned().unwrap_or_default());
            cascade.transitions = Some(self.collaborators.transitions.cloned().unwrap_or_default());
            let mut filter = self.GetCascadeFilter();
            let style_type = state.builder.StyleType();
            if style_type == PseudoId::kPseudoIdMarker {
                filter = filter.Add(CSSProperty::kValidForMarker);
            }
            if IsHighlightPseudoElement(style_type) {
                filter = filter.Add(CSSProperty::kValidForHighlight);
            }
            filter = filter.Add(CSSProperty::kNotAnimation);
            self.CascadeApply(state, cascade, filter);
            self.ApplyLengthConversionFlags(state);
        }
        apply
    }

    // cpp: style_resolver.cc:2677-2692; h:382.
    // StyleResolverState::GetAnchorEvaluator is null during style
    // resolution: anchor positioning evaluates in layout.
    fn ApplyAnchorData(&self, _state: &mut StyleResolverState) {}

    // cpp: StyleCascade::Apply over this element's MatchResult and
    // interpolations, mutating the resolver state's builder in place.
    fn CascadeApply(
        &self,
        state: &mut StyleResolverState,
        cascade: &mut ElementCascade,
        filter: CascadeFilter,
    ) {
        let mut trace = browser_tracing::span("style_resolve", "StyleResolver.ApplyCascade");
        trace.set(
            "has_animations",
            cascade
                .animations
                .as_ref()
                .is_some_and(|animations| !animations.IsEmpty()) as u8 as f64,
        );
        let retained_base_data = (!state.builder.BaseData().is_null())
            .then(|| Persistent::from_ptr(state.builder.BaseData()));
        let base = Persistent::from_ptr(state.builder.CloneStyle().cast_mut());
        let mut parent = state.parent.as_deref().cloned();
        // cpp: style_resolver.cc:1796-1802. The root element has no DOM
        // parent, but cascade inheritance and relative-value resolution use
        // the InitialStyleForElement result as its parent.
        if self.collaborators.is_document_element && parent.is_none() {
            parent = Some(InitialStyleForDocument(
                self.media,
                self.collaborators.color_scheme_settings,
            ));
        }
        let current_custom = self.cascade_custom_output.borrow().clone();
        // cpp: style_resolver.cc:1398,1785,1824. Blink's StyleCascade owns the
        // MatchResult the collector filled; lend this element's MatchResult
        // to the cascade pass and take it back afterwards instead of copying
        // it per pass.
        let match_result = std::mem::replace(
            &mut *cascade.result.borrow_mut(),
            MatchResult::Unallocated(),
        );
        let (outcome, match_result) = crate::style_cascade::ApplyLentMatchResultWithFilter(
            StyleCascadeInputs {
                document: Some(self.document),
                media: self.media.clone(),
                base,
                parent,
                root_style: self.collaborators.root_style.clone(),
                match_result,
                root_font_size: self.collaborators.root_font_size,
                color_scheme_settings: self.collaborators.color_scheme_settings,
                system_colors: self.collaborators.system_colors,
                text_link_text_color: self.collaborators.text_link_text_color,
                link_color: self.collaborators.link_color,
                visited_link_color: self.collaborators.visited_link_color,
                active_link_color: self.collaborators.active_link_color,
                is_document_element: self.collaborators.is_document_element,
                pseudo_id: self.collaborators.pseudo_id,
                originating_style: self.collaborators.originating_style.clone(),
                subject_node: self.collaborators.subject_node,
                container_runtime: self.collaborators.container_runtime,
                custom_properties: current_custom
                    .as_deref()
                    .or(self.collaborators.custom_properties),
                parent_custom_properties: self.collaborators.parent_custom_properties,
                substitution_context: self.collaborators.substitution_context,
                image_resolver: self.collaborators.image_resolver,
                property_registry: self.collaborators.property_registry,
                function_registry: self.collaborators.function_registry,
                animations: cascade.animations.as_ref(),
                transitions: cascade.transitions.as_ref(),
                font_metrics: self.collaborators.font_metrics,
            },
            filter,
        );
        *cascade.result.borrow_mut() = match_result;
        match outcome {
            Ok(output) => {
                trace.set("output_opacity", StyleRef(&output.style).Opacity() as f64);
                state.builder = ComputedStyleBuilder::from_style(StyleRef(&output.style));
                if let Some(base_data) = retained_base_data {
                    // The inner cascade rebuilds its state from the current
                    // style snapshot. Chromium's outer StyleCascade mutates the
                    // existing builder, whose StyleBaseData must survive the
                    // interpolation pass unchanged.
                    state.builder.SetBaseData(base_data.Get());
                }
                // The first cascade pass publishes its dependency sets by
                // move; a later pass (legacy-overlapping, animations) unions.
                MergeNameSet(
                    &mut self.referenced_custom_properties.borrow_mut(),
                    output.referenced_custom_properties,
                );
                MergeNameSet(
                    &mut self.local_custom_properties.borrow_mut(),
                    output.local_custom_properties,
                );
                self.variable_dependencies_complete.set(true);
                *self.cascade_custom_output.borrow_mut() = Some(output.custom_properties);
                cascade.important_set = output.important_set.map(Rc::new);
                cascade.inline_style_lost = output.inline_style_lost;
                state.rejected_legacy_overlapping = output.rejected_legacy_overlapping;
                state.length_conversion_flags |= output.length_conversion_flags;
                let mut metrics = self.base_style_metrics.borrow_mut();
                metrics.matched_property_sets = output.matched_property_sets;
                metrics.registry_dependent = output.registry_dependent;
                metrics.has_animations = output.has_animations;
                metrics.cascade_applied = true;
                // ApplyBaseStyle still mutates the builder after the cascade
                // (pseudo bits, link state and resolver flags); TakeStyle
                // publishes the final builder.
                state.output = None;
            }
            Err(cascade_failures) => {
                let mut failures = self.failures.borrow_mut();
                for failure in cascade_failures {
                    let failure = StyleResolutionFailure::Cascade(failure);
                    if !failures.contains(&failure) {
                        failures.push(failure);
                    }
                }
            }
        }
    }

    // cpp: MatchedPropertiesCache::Find (matched_properties_cache.cc:98-234)
    // for StyleResolver::ApplyMatchedCache. Animation samples are applied by
    // the base cascade: such a result is a final animated style, not
    // Chromium's reusable animation base, and never enters or hits the cache.
    fn FindMatchedProperties(
        &self,
        key: &MatchedPropertiesCacheKey<'_>,
        element_type: &ElementTypeForCache,
        style_type: PseudoId,
        state: &StyleResolverState,
    ) -> Option<MatchedPropertiesCacheEntry<ElementTypeForCache, CachedCustomProperties>> {
        if self.collaborators.animations.is_some()
            || self.collaborators.transitions.is_some()
            || IsHighlightPseudoElement(state.pseudo_id)
        {
            return None;
        }
        let empty = CustomProperties::default();
        let parent_custom = self.collaborators.parent_custom_properties.unwrap_or(&empty);
        if !parent_custom.diagnostics.is_empty() {
            return None;
        }
        let parent = state.parent.as_deref()?;
        let layout_parent = state.layout_parent.as_deref()?;
        let entry = self
            .matched_properties_cache_
            .borrow_mut()
            .FindForNonHighlightWithStylesAndData(
                key,
                element_type,
                style_type,
                parent,
                layout_parent,
                self.IsAtShadowBoundary(state.element),
                ElementTypeForCache::CacheEntryIsStyleAdjusted,
                |data| data.parent.CacheEquivalent(parent_custom),
                // kIsNotElement entries are stored before style adjustment,
                // so source never consults StyleAdjuster::IsCacheCompatible.
                |_, _, _, _| true,
            );
        if let Some(entry) = &entry {
            self.base_style_metrics
                .borrow_mut()
                .matched_property_cache_hits += 1;
            *self.cascade_custom_output.borrow_mut() = Some(entry.additional_data.output.clone());
            *self.referenced_custom_properties.borrow_mut() =
                entry.additional_data.referenced.clone();
            *self.local_custom_properties.borrow_mut() = entry.additional_data.local.clone();
            self.variable_dependencies_complete.set(true);
        }
        entry
    }

    // cpp: MatchedPropertiesCache::IsCacheable (matched_properties_cache.cc:369-409)
    // with StyleResolverState::HasTreeScopedReference (style_resolver_state.h:269). The resource boundary
    // installs an SVG clip-path reference directly; exclude that result too so
    // the cache cannot transplant it into a different scope.
    fn MatchedPropertiesIsCacheable(&self, state: &StyleResolverState) -> bool {
        if self.collaborators.animations.is_some() || self.collaborators.transitions.is_some() {
            return false;
        }
        let has_svg_reference = state.builder.MutableClipPath().is_some_and(|operation| {
            unsafe { operation.as_ref() }.is_some_and(|operation| {
                operation.GetType()
                    == layout_style::style::clip_path_operation::OperationType::kReference
            })
        });
        if !MatchedPropertiesCache::<ElementTypeForCache>::IsStyleCacheable(&state.builder)
            || state.has_tree_scoped_reference
            || has_svg_reference
        {
            return false;
        }
        let Some(parent) = state.parent.as_deref() else {
            return false;
        };
        if self.IsAtShadowBoundary(state.element)
            && state.builder.UserModify() != StyleRef(parent).UserModify()
        {
            return false;
        }
        if !self.GetCascadeFilter().IsEmpty() {
            return false;
        }
        let custom_is_cacheable = self
            .cascade_custom_output
            .borrow()
            .as_ref()
            .is_some_and(|custom| custom.diagnostics.is_empty());
        custom_is_cacheable
            && self
                .collaborators
                .substitution_context
                .attributes
                .is_none_or(|attributes| !attributes.HasAttrFunction())
            && self
                .collaborators
                .substitution_context
                .environment
                .is_none_or(|environment| !environment.HasEnvironmentVariableReference())
    }

    // cpp: style_resolver.cc:2771-2896; h:368-371. The element-type cache key
    // is kIsNotElement: this resolver stores the pre-adjusted style and reruns
    // the display adjustment on a hit. CSSVariableData lives in the
    // custom-property side table, whose cache hash joins the key.
    fn ApplyMatchedCache(
        &self,
        state: &mut StyleResolverState,
        request: &StyleRequest,
        result: &MatchResult,
    ) -> (CacheSuccess, ElementTypeForCache) {
        let element = state.element;
        let parent = state
            .parent
            .clone()
            .expect("MPC lookup requires parent style");
        let layout_parent = state
            .layout_parent
            .clone()
            .expect("MPC lookup requires layout parent style");
        let originating = state.originating_style.clone();
        let is_for_highlight = IsHighlightPseudoElement(state.pseudo_id);
        assert!(
            !is_for_highlight || originating.is_some(),
            "highlight requires originating style"
        );
        let mut inherited_hash = self
            .collaborators
            .parent_custom_properties
            .map_or(0, CustomProperties::CacheHash);
        inherited_hash ^= StyleRef(&parent).HashInheritedBitFields();
        inherited_hash ^= HashFloat(StyleRef(&parent).GetFontDescription().ComputedSize());
        inherited_hash ^= HashInt(StyleRef(&layout_parent).Display() as u32);
        let key = MatchedPropertiesCacheKey::new(
            result,
            AdditionalHash {
                hash: inherited_hash,
            },
        );
        let mut can_use_cache = result.IsCacheable();
        if !self.GetCascadeFilter().IsEmpty() {
            can_use_cache = false;
        }
        let element_type = ElementTypeForCache {
            element_type: ElementType::kIsNotElement,
        };
        let style_type = self.FindStyleType(element, request);
        let entry = if can_use_cache {
            self.FindMatchedProperties(&key, &element_type, style_type, state)
        } else {
            None
        };
        if let Some(entry) = &entry {
            let style_to_clone = entry.computed_style.clone();
            self.InitStyle(
                element,
                request,
                &style_to_clone,
                Some(&style_to_clone),
                Some(&style_to_clone),
                state,
            );
            if StyleRef(&style_to_clone).CanAffectAnimations() {
                state.builder.SetCanAffectAnimations();
            }
            state
                .builder
                .SetIsOriginalDisplayInlineType(StyleRef(&style_to_clone).IsOriginalDisplayInlineType());
            if state.builder.HasExplicitInheritance() {
                StyleRef(&parent).SetChildHasExplicitInheritance();
            }
            // StyleResolverState::UpdateFont: StyleCascade::Apply performs the
            // font update.
        } else {
            self.InitStyle(
                element,
                request,
                self.InitialStyle(),
                Some(&parent),
                originating.as_deref(),
                state,
            );
            if !is_for_highlight && StyleRef(&parent).EffectiveZoom() != self.InitialZoom() {
                SetZoomedInitialLineWidths(StyleRef(&parent).EffectiveZoom(), &mut state.builder);
            }
            self.ExpandInheritedVisitedProperties(state);
            if !self.IsForPseudoElement(element, request)
                && self.document.AssignedSlot(element).is_some()
            {
                if let Some(parent_element) = self.document.Node(element).Parent() {
                    if let Some(host_style) = self.ElementComputedStyle(parent_element) {
                        state
                            .builder
                            .SetUserModify(StyleRef(&host_style).UserModify());
                    }
                }
            }
        }
        (
            CacheSuccess {
                key_hash: key.GetHash(),
                cached_matched_properties: entry,
            },
            element_type,
        )
    }

    // cpp: style_resolver.cc:2898-2912; h:372-375.
    // StyleResolverState::LoadPendingResources: the resolved declarations
    // carry no pending resources.
    fn MaybeAddToMatchedPropertiesCache(
        &self,
        state: &mut StyleResolverState,
        match_result: &MatchResult,
        key_hash: u32,
        element_type: &ElementTypeForCache,
    ) {
        let key = MatchedPropertiesCacheKey::WithHash(match_result, key_hash);
        if !(key.IsCacheable() && self.MatchedPropertiesIsCacheable(state)) {
            return;
        }
        let (Some(parent), Some(layout_parent)) = (state.parent.clone(), state.layout_parent.clone())
        else {
            return;
        };
        let originating = if IsHighlightPseudoElement(state.pseudo_id) {
            state.originating_style.clone()
        } else {
            None
        };
        self.matched_properties_cache_.borrow_mut().AddWithData(
            &key,
            *element_type,
            Persistent::from_ptr(state.builder.CloneStyle() as *mut ComputedStyle),
            parent.as_ref().clone(),
            layout_parent.as_ref().clone(),
            originating.map(|style| style.as_ref().clone()),
            CachedCustomProperties {
                parent: self
                    .collaborators
                    .parent_custom_properties
                    .cloned()
                    .unwrap_or_default(),
                output: self
                    .cascade_custom_output
                    .borrow()
                    .as_ref()
                    .expect("cacheable cascade has custom output")
                    .clone(),
                referenced: self.referenced_custom_properties.borrow().clone(),
                local: self.local_custom_properties.borrow().clone(),
            },
        );
        self.base_style_metrics
            .borrow_mut()
            .matched_property_cache_adds += 1;
    }

    // cpp: style_resolver.cc:2914-3001; h:226. Base reuse requires
    // ElementAnimations::IsAnimationStyleChange, which the sampled-animation
    // owner never sets (IsAnimationStyleChange), so the remaining checks
    // (animated custom properties, revert, font/line-height/zoom-dependent
    // and default-priority standard properties, position-try fallbacks,
    // anchor functions, animated display:none) are not reached.
    fn CanReuseBaseComputedStyle(&self, state: &StyleResolverState) -> bool {
        if self.GetElementAnimations(state).is_none() {
            return false;
        }
        let Some(animating) = self.StateAnimatingElement(state) else {
            return false;
        };
        self.IsAnimationStyleChange(animating) && self.GetBaseData(state).is_some()
    }

    // cpp: style_resolver.cc:3181-3226; h:377; byte/use-count metrics omitted.
    fn ApplyPropertiesFromCascade(&self, state: &mut StyleResolverState, cascade: &mut ElementCascade) {
        let filter = self.GetCascadeFilter();
        self.CascadeApply(state, cascade, filter.Add(CSSProperty::kNotLegacyOverlapping));
        if state.rejected_legacy_overlapping {
            self.CascadeApply(state, cascade, filter.Add(CSSProperty::kOverlapping));
        }
        state
            .builder
            .SetInlineStyleLostCascade(cascade.inline_style_lost);
        self.ApplyLengthConversionFlags(state);
    }

    // cpp: style_resolver.cc:3228-3238; h:384. StyleEngine::
    // WatchedSelectorsRuleSet is null: no CSS watched selectors are
    // registered, so no callback selector matches.
    fn ApplyCallbackSelectors(&self, _state: &mut StyleResolverState) {}

    // cpp: style_resolver.cc:3240-3251; h:385. StyleEngine::
    // DocumentRulesSelectorsRuleSet is null: no document-rules selector
    // registrations.
    fn ApplyDocumentRulesSelectors(&self, _state: &mut StyleResolverState, _scope: Option<usize>) {}

    // cpp: style_resolver.cc:3348-3367; h:395. At the boundary where an
    // element first enters a visited link, initialize each inherited visited
    // slot from the already-computed unvisited value.
    fn ExpandInheritedVisitedProperties(&self, state: &mut StyleResolverState) {
        if state
            .parent
            .as_ref()
            .is_some_and(|parent| StyleRef(parent).InsideLink() == EInsideLink::kNotInsideLink)
            && self.StateInsideLink(state) == EInsideLink::kInsideVisitedLink
        {
            let builder = &mut state.builder;
            let value = builder.Color().clone();
            builder.SetInternalVisitedColorOwned(value);
            let value = builder.CaretColor().clone();
            builder.SetInternalVisitedCaretColorOwned(value);
            let value = builder.FillPaint().clone();
            builder.SetInternalVisitedFillPaintOwned(value);
            let value = builder.StrokePaint().clone();
            builder.SetInternalVisitedStrokePaintOwned(value);
            let value = builder.TextEmphasisColor().clone();
            builder.SetInternalVisitedTextEmphasisColorOwned(value);
            let value = builder.TextFillColor().clone();
            builder.SetInternalVisitedTextFillColorOwned(value);
            let value = builder.TextStrokeColor().clone();
            builder.SetInternalVisitedTextStrokeColorOwned(value);
        }
    }

    // ---- StyleEngine entry points ----

    /// StyleEngine's StyleResolver::ResolveStyle call for one element: the
    /// resolved StyleResolverState builder before TakeStyle, with the facts
    /// the resolution publishes. Unsupported document features reject the
    /// whole resolution, so callers never consume a partial style.
    pub fn ResolveStyleBuilderForElement(
        inputs: BaseStyleInputs<'d>,
    ) -> Result<BaseStyleOutput<ComputedStyleBuilder>, Vec<StyleResolutionFailure>> {
        let BaseStyleInputs {
            matching: inputs,
            parent,
            mut collaborators,
        } = inputs;
        let document = inputs.document;
        let element = inputs.element_index;
        if element >= document.NodeCount() || document.Node(element).Type() != DOMNodeType::kElement
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "non-element-style-target",
            )]);
        }
        let mut trace = browser_tracing::span("style_resolve", "StyleResolver.ResolveElement");
        trace.set("node_id", document.Node(element).Id() as f64);
        trace.set("pseudo", collaborators.pseudo_id.value() as f64);
        trace.set(
            "parent_custom_properties",
            collaborators
                .parent_custom_properties
                .map_or(0, |p| p.values.len()) as f64,
        );
        let node = document.Node(element);
        if parent.is_none()
            && !collaborators.is_document_element
            && !IsHighlightPseudoElement(collaborators.pseudo_id)
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:missing-parent-owner",
            )]);
        }
        // DOM animation samples must first be parsed into the same typed
        // interpolation owner StyleCascadeInputs uses. Refuse an incomplete
        // bundle rather than resolving a non-animated base and publishing it
        // as the final result.
        if collaborators.pseudo_id == PseudoId::kPseudoIdNone
            && ((!document.AnimationStyles(node.Id()).is_empty()
                && collaborators.animations.is_none())
                || (!document.TransitionStyles(node.Id()).is_empty()
                    && collaborators.transitions.is_none()))
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:missing-interpolation-owner",
            )]);
        }
        // cpp: StyleResolver::ApplyBaseStyleNoCache supports a StyleRequest
        // for an originating element. Before/after use the virtual-pseudo
        // path, while first-letter uses the source dynamic-pseudo result
        // because CSSLogicalCombinationPseudo is disabled at the pinned
        // Chromium commit. Placeholder is matched against its retained
        // UA-shadow element while the outer request retains the
        // originating-element owner.
        if collaborators.pseudo_id != PseudoId::kPseudoIdNone
            && !matches!(
                collaborators.pseudo_id,
                PseudoId::kPseudoIdBefore
                    | PseudoId::kPseudoIdAfter
                    // ::backdrop is a PseudoElement of its top-layer originating
                    // element (element.cc UpdateBackdropPseudoElement), resolved
                    // like ::before/::after.
                    | PseudoId::kPseudoIdBackdrop
                    | PseudoId::kPseudoIdFirstLetter
                    | PseudoId::kPseudoIdPlaceholder
                    | PseudoId::kPseudoIdMarker
                    // ScrollMarkerGroupPseudoElement (styled as
                    // kPseudoIdScrollMarkerGroup, pseudo_element.cc:76-87)
                    // and ScrollMarkerPseudoElement, resolved through
                    // PseudoElement::CustomStyleForLayoutObject like
                    // ::before/::after.
                    | PseudoId::kPseudoIdScrollMarkerGroup
                    | PseudoId::kPseudoIdScrollMarker
                    | PseudoId::kPseudoIdSelection
                    | PseudoId::kPseudoIdSearchText
                    | PseudoId::kPseudoIdTargetText
                    | PseudoId::kPseudoIdHighlight
                    | PseudoId::kPseudoIdSpellingError
                    | PseudoId::kPseudoIdGrammarError
                    | PseudoId::kPseudoIdScrollbar
                    | PseudoId::kPseudoIdScrollbarButton
                    | PseudoId::kPseudoIdScrollbarCorner
                    | PseudoId::kPseudoIdScrollbarThumb
                    | PseudoId::kPseudoIdScrollbarTrack
                    | PseudoId::kPseudoIdScrollbarTrackPiece
                    | PseudoId::kPseudoIdResizer
            )
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:unsupported-pseudo-request",
            )]);
        }
        if IsHighlightPseudoElement(collaborators.pseudo_id)
            && collaborators.originating_style.is_none()
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:missing-highlight-originating-style",
            )]);
        }
        // The resolution is element-specific, so the cascade subject is not
        // an additional document lookup. Callers may still override it for
        // the originating element of a pseudo request.
        collaborators.subject_node.get_or_insert(element);
        let setup_trace =
            browser_tracing::span("style_resolve", "StyleResolver.ResolveElementSetup");
        let resolver = StyleResolver::new(inputs, collaborators);
        let request = resolver.NewStyleRequest();
        drop(setup_trace);
        let context = {
            // The nearest-size-container ancestor walk (style_recalc_context.cc:15-64).
            let _trace =
                browser_tracing::span("style_resolve", "StyleResolver.NewStyleRecalcContext");
            resolver.NewStyleRecalcContext()
        };
        let state_trace = browser_tracing::span("style_resolve", "StyleResolver.NewResolverState");
        let mut state = resolver.NewStyleResolverState(element, &request);
        state.parent = parent.map(Rc::new);
        state.layout_parent = state.parent.clone();
        state.originating_style = resolver.collaborators.originating_style.clone().map(Rc::new);
        let mut cascade = ElementCascade::default();
        drop(state_trace);
        resolver.ResolveStyle(element, &context, &request, &mut state, &mut cascade);
        drop(cascade);
        let _finish_trace =
            browser_tracing::span("style_resolve", "StyleResolver.ResolveElementFinish");
        // cpp: style_resolver.cc:1408-1412 and StyleResolverState::TakeStyle
        // (style_resolver_state.cc:179-196): a kForRenderer pseudo request
        // that matched no properties yields no style; the builder is still
        // returned, so the caller reads HadNoMatchedProperties from the
        // metrics.
        let had_no_matched_properties = state.had_no_matched_properties;
        let style: ComputedStyleBuilder = state.builder;
        {
            let metrics = resolver.base_style_metrics.borrow();
            trace.set(
                "incremental_style_updates",
                metrics.incremental_style_updates as f64,
            );
            trace.set("cache_hits", metrics.matched_property_cache_hits as f64);
            trace.set("cache_adds", metrics.matched_property_cache_adds as f64);
            trace.set("collector_calls", metrics.collector_calls as f64);
            trace.set(
                "candidates_considered",
                metrics.candidates_considered as f64,
            );
        }
        let failures = resolver.take_failures();
        trace.set("failures", failures.len() as f64);
        if !failures.is_empty() {
            return Err(failures);
        }
        let custom_properties = resolver
            .cascade_custom_output
            .borrow_mut()
            .take()
            .ok_or_else(|| {
                vec![StyleResolutionFailure::Unsupported(
                    "base:missing-custom-properties-output",
                )]
            })?;
        let matched_signatures = std::mem::take(&mut *resolver.matched_signatures.borrow_mut());
        let mut metrics = resolver.base_style_metrics.borrow().clone();
        metrics.had_no_matched_properties = had_no_matched_properties;
        let variable_dependencies_complete = resolver.variable_dependencies_complete.get();
        let referenced_custom_properties =
            std::mem::take(&mut *resolver.referenced_custom_properties.borrow_mut());
        let local_custom_properties =
            std::mem::take(&mut *resolver.local_custom_properties.borrow_mut());
        if let Some(fonts) = resolver.collaborators.font_metrics {
            fonts.WillUseFont(style.GetFontDescription());
        }
        Ok(BaseStyleOutput {
            style,
            custom_properties,
            matched_signatures,
            referenced_custom_properties,
            local_custom_properties,
            variable_dependencies_complete,
            metrics,
        })
    }

    /// Runs StyleResolver::MatchAllRules for one element and returns its
    /// MatchResult.
    #[cfg(test)]
    pub(crate) fn MatchAllRulesForElement(
        inputs: RuleMatchingInputs<'d>,
    ) -> Result<MatchResult, Vec<StyleResolutionFailure>> {
        let document = inputs.document;
        let element = inputs.element_index;
        if element >= document.NodeCount() || document.Node(element).Type() != DOMNodeType::kElement
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "non-element-match-target",
            )]);
        }
        let root_font_size = inputs.media.em_size;
        let resolver =
            StyleResolver::new(inputs, StyleResolverInputs::ordinary(root_font_size));
        let state = resolver.NewStyleResolverState(element, &StyleRequest::Element());
        let recalc = StyleRecalcContext::ForElement(
            document,
            element,
            resolver
                .collaborators
                .container_runtime
                .and_then(|runtime| runtime.NearestSizeContainer(element)),
        );
        let inside_link = if resolver.IsLink(element) {
            EInsideLink::kInsideUnvisitedLink
        } else {
            EInsideLink::kNotInsideLink
        };
        let mut result = MatchResult::default();
        {
            let element_context = ElementResolveContext::ForElement(element);
            let selector_filter = resolver.selector_backend.SelectorFilterForElement(element);
            let mut collector = ElementRuleCollector::new(
                &resolver.selector_backend,
                resolver.collaborators.container_runtime,
                &element_context,
                &recalc,
                &*selector_filter,
                &mut result,
                inside_link,
            );
            resolver.MatchAllRules(&state, &mut collector);
        }
        let failures = resolver.take_failures();
        if failures.is_empty() {
            Ok(result)
        } else {
            Err(failures)
        }
    }

    /// Test entry returning the taken style.
    #[cfg(test)]
    pub(crate) fn ResolveStyleForElement(
        inputs: BaseStyleInputs<'d>,
    ) -> Result<BaseStyleOutput, Vec<StyleResolutionFailure>> {
        Self::ResolveStyleBuilderForElement(inputs).map(|output| {
            let BaseStyleOutput {
                style: mut builder,
                custom_properties,
                matched_signatures,
                referenced_custom_properties,
                local_custom_properties,
                variable_dependencies_complete,
                metrics,
            } = output;
            BaseStyleOutput {
                style: Rc::new(Persistent::from_ptr(
                    builder.TakeStyle() as *mut ComputedStyle
                )),
                custom_properties,
                matched_signatures,
                referenced_custom_properties,
                local_custom_properties,
                variable_dependencies_complete,
                metrics,
            }
        })
    }

    /// StyleResolver::ResolveBaseStyle with explicit inheritance and layout
    /// parents: the unanimated value later retained by StyleBaseData.
    #[cfg(test)]
    pub(crate) fn ResolveBaseStyleForElement(
        inputs: ResolveBaseStyleInputs<'d>,
    ) -> Result<BaseStyleOutput, Vec<StyleResolutionFailure>> {
        let ResolveBaseStyleInputs {
            matching: inputs,
            parent,
            layout_parent,
            mut collaborators,
        } = inputs;
        let document = inputs.document;
        let element = inputs.element_index;
        if element >= document.NodeCount() || document.Node(element).Type() != DOMNodeType::kElement
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "non-element-style-target",
            )]);
        }
        if document.Node(element).Namespace() != DOMNamespace::kHTML {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:non-html-element",
            )]);
        }
        collaborators.subject_node.get_or_insert(element);
        let resolver = StyleResolver::new(inputs, collaborators);
        let context = resolver.NewStyleRecalcContext();
        let style =
            resolver.ResolveBaseStyle(element, Some(&parent), Some(&layout_parent), &context);
        let failures = resolver.take_failures();
        if !failures.is_empty() {
            return Err(failures);
        }
        let custom_properties = resolver
            .cascade_custom_output
            .borrow_mut()
            .take()
            .ok_or_else(|| {
                vec![StyleResolutionFailure::Unsupported(
                    "base:missing-custom-properties-output",
                )]
            })?;
        let matched_signatures = std::mem::take(&mut *resolver.matched_signatures.borrow_mut());
        let metrics = resolver.base_style_metrics.borrow().clone();
        let variable_dependencies_complete = resolver.variable_dependencies_complete.get();
        let referenced_custom_properties =
            std::mem::take(&mut *resolver.referenced_custom_properties.borrow_mut());
        let local_custom_properties =
            std::mem::take(&mut *resolver.local_custom_properties.borrow_mut());
        Ok(BaseStyleOutput {
            style,
            custom_properties,
            matched_signatures,
            referenced_custom_properties,
            local_custom_properties,
            variable_dependencies_complete,
            metrics,
        })
    }
}
