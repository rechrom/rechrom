// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document-owned, concrete assembly of the translated selector, declaration,
//! cascade priority and computed style style builder. Document roots every final style.
#![allow(non_snake_case)]
use crate::{
    css_property_name::CSSPropertyName,
    css_property_value_set::CSSPropertyValueSetRuleHandle,
    css_selector::{CSSSelector, GetPseudoId, MatchType, PseudoType, RelationType},
    css_selector_list::CSSSelectorList,
    css_value::CSSValuePayload,
    media_queries::{
        media_query_backend::ParseMediaQuerySet,
        production_container_query::{
            ContainerState, ContainerStyleResolver, DocumentMediaValues,
            EvaluateContainerCondition, RegisteredContainerPropertyResolver, RequiredContainerType,
        },
        MediaValuesCachedData,
    },
    parser::{
        css_parser_mode::CSSParserMode,
        css_selector_parser::{CSSSelectorParser, SelectorParserContext},
        production_property_parser::ParseProperty,
    },
    persistent_selector::{
        PersistentSelectorError, PersistentSelectorMatchSession, PersistentSelectorService,
    },
    production_css_value::{ProductionCSSValueDispatch, Value},
    production_rule_matching::{
        ProductionSelectorBucket as SelectorBucket,
        ProductionSelectorBucketForComplexSubject as SelectorBucketForComplexSubject,
    },
    properties::longhand_dispatch::LonghandApplicationError,
    resolver::{
        cascade_origin::CascadeOrigin,
        match_result::MatchResult,
        production_style_builder::{
            self,
            custom_properties::{
                attributes::{
                    AttributeResolutionState, AttributeResolver, PersistentAttributeSource,
                },
                ComputedVariableValue, CustomProperties, EnvironmentVariableResolver,
                SubstitutionContext,
            },
        },
    },
};
use cssom::css_style_sheet::{CSSStyleSheet, CSSUserAgentStyleSheetRole};
use dom::{
    persistent_document::{
        CompatibilityMode, DOMNamespace, DOMNodeType, PseudoContent, PseudoElement,
        ResolvedNodeStyle, ResolvedStyleResources,
    },
    style_state::{StyleChange, StyleUpdateImpact, StyleUpdateStats},
    Document, UserInteractionState, DOM,
};
use foundation::{
    AtomicString, CSSPropertyID, DisplayAdjustmentContext, EDisplay, EOverflow, EOverflowWrap,
    EScrollbarWidth, EUserModify, EUserSelect, Persistent,
};
use layout_style::css::white_space::EWhiteSpace;
use layout_style::style::{
    computed_style::{ComputedStyle, ComputedStyleBuilder, ComputedStyleDifference},
    computed_style_constants::{PseudoId, PseudoIdFlags},
    content_data::{ImageContentData, TextContentData},
    display_adjustment::AdjustComputedDisplayForLayout,
    style_fetched_image::{FetchedImage, StyleFetchedImage},
    style_image::StyleImage,
};

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
    rc::Rc,
    sync::Arc,
};

use crate::element_rule_collector::SearchTextRequest;

#[cfg(test)]
mod selector_service_tests;

#[cfg(test)]
mod custom_property_ownership_tests;

#[derive(Debug)]
pub enum DocumentStyleError {
    FontPending,
    DetachedDocument,
    WrongDocument,
    Selector(PersistentSelectorError),
    Property {
        node: usize,
        property: CSSPropertyID,
        offset: u32,
        operation: &'static str,
        source_file: &'static str,
        source_line: u32,
    },
    Application {
        node: usize,
        error: LonghandApplicationError,
    },
    CascadeIndexOverflow,
    PropertyRegistration(crate::property_registry::PropertyRegistryError),
    Unsupported(&'static str),
}

impl fmt::Display for DocumentStyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "style update: {self:?}")
    }
}

impl std::error::Error for DocumentStyleError {}

/// Per-update evidence from the retained translated
/// stylesheet/RuleSet/SelectorChecker path. Ordinary standards-mode author
/// rules and UA-mode user-agent rules use its candidate and match results in
/// the real cascade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranslatedRuleShadowStats {
    pub incremental_style_updates: usize,
    pub rule_sets_built: usize,
    /// Matched author or user-agent rules whose retained typed declaration
    /// vector fed the real cascade. These rules never pass through declaration
    /// text parsing.
    pub typed_declarations_used: usize,
    /// Declarations rejected before entering the typed property store.
    pub untransferred_declarations: usize,
    pub elements_probed: usize,
    pub rule_sets_consulted: usize,
    /// Calls into translated ElementRuleCollector::CollectMatchingRules.
    pub translated_collector_calls: usize,
    /// Property sets emitted by translated SortAndTransferMatchedRules.
    pub translated_property_sets_transferred: usize,
    /// Transferred property sets retained in the MatchResult consumed by the
    /// production cascade, without a CSSOM projected-index reconstruction.
    pub translated_property_sets_consumed: usize,
    /// Real Update/Cascade candidates containing at least one retained typed
    /// property set. Empty results are not counted.
    pub translated_style_cascade_attempts: usize,
    /// Attempts whose translated StyleCascade produced the final computed style style.
    pub translated_style_cascade_applied: usize,
    /// Typed cascade attempts that failed atomically. Failed builders are never
    /// published and no second cascade implementation is invoked.
    pub translated_style_cascade_failures: usize,
    /// Document-element attempts. These are tracked separately because their
    /// initial parent and scheme-sensitive initial color are root-only inputs.
    pub translated_style_cascade_root_attempts: usize,
    /// Root attempts whose translated cascade produced the published style.
    pub translated_style_cascade_root_applied: usize,
    /// Root attempts that failed atomically.
    pub translated_style_cascade_root_failures: usize,
    /// Translated StyleCascade attempts for pseudo-element computed style styles.
    pub translated_style_cascade_pseudo_attempts: usize,
    /// Pseudo-element attempts whose translated cascade produced the published
    /// computed style ComputedStyle.
    pub translated_style_cascade_pseudo_applied: usize,
    /// Pseudo-element attempts that failed atomically.
    pub translated_style_cascade_pseudo_failures: usize,
    /// Candidates whose declarations depend on the document property registry.
    /// Registry-dependent cascades are accepted only when the typed backend owns
    /// the registry's syntax and initial-value callbacks.
    pub translated_style_cascade_registered_attempts: usize,
    pub translated_style_cascade_registered_applied: usize,
    pub translated_style_cascade_registered_failures: usize,
    /// Element cascades carrying document-owned sampled animation values.
    pub translated_style_cascade_animation_attempts: usize,
    pub translated_style_cascade_animation_applied: usize,
    pub translated_style_cascade_animation_failures: usize,
    /// Element resolutions that entered the translated
    /// StyleResolver::ApplyBaseStyleNoCache owner after the document had
    /// assembled its complete collaborator bundle.
    pub translated_style_resolver_attempts: usize,
    /// Attempts whose returned ComputedStyle became Update's published style.
    pub translated_style_resolver_applied: usize,
    /// Resolver attempts rejected after a typed owner reported a gap.
    pub translated_style_resolver_failures: usize,
    pub candidates_considered: usize,
    pub selector_matches: usize,
    pub skipped_owner_media: usize,
}

/// UA input preserves immutable stylesheet ownership across the host boundary.
/// Borrowed CSSOM values still compare by value; shared sheets are retained
/// directly, like CSSDefaultStyleSheets' owners in Blink. An edit through
/// Rc::make_mut creates a different owner while the engine retains the old one.
#[derive(Clone, Copy)]
pub enum UserAgentStyleSheetInput<'a> {
    Borrowed(&'a [CSSStyleSheet]),
    Shared(&'a [Rc<CSSStyleSheet>]),
}

impl<'a> From<&'a [CSSStyleSheet]> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a [CSSStyleSheet]) -> Self {
        Self::Borrowed(sheets)
    }
}

impl<'a, const N: usize> From<&'a [CSSStyleSheet; N]> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a [CSSStyleSheet; N]) -> Self {
        Self::Borrowed(sheets)
    }
}

impl<'a> From<&'a Vec<CSSStyleSheet>> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a Vec<CSSStyleSheet>) -> Self {
        Self::Borrowed(sheets)
    }
}

impl<'a> From<&'a [Rc<CSSStyleSheet>]> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a [Rc<CSSStyleSheet>]) -> Self {
        Self::Shared(sheets)
    }
}

impl<'a> From<&'a Vec<Rc<CSSStyleSheet>>> for UserAgentStyleSheetInput<'a> {
    fn from(sheets: &'a Vec<Rc<CSSStyleSheet>>) -> Self {
        Self::Shared(sheets)
    }
}

impl<'a> UserAgentStyleSheetInput<'a> {
    fn len(self) -> usize {
        match self {
            Self::Borrowed(sheets) => sheets.len(),
            Self::Shared(sheets) => sheets.len(),
        }
    }
    fn sheet(self, index: usize) -> &'a CSSStyleSheet {
        match self {
            Self::Borrowed(sheets) => &sheets[index],
            Self::Shared(sheets) => &sheets[index],
        }
    }
    fn shared(self, index: usize) -> Option<&'a Rc<CSSStyleSheet>> {
        match self {
            Self::Borrowed(_) => None,
            Self::Shared(sheets) => Some(&sheets[index]),
        }
    }
}

// cpp: document.h:729,2856; document.cc:1103; style_engine.cc:StyleEngine,
// UpdateActiveStyleSheets/UpdateStyleAndLayoutTree; style_resolver.cc:ResolveStyle.
// The source's platform/page services are outside this document-only assembly.
// Unsupported declarations are retained as typed diagnostics and skipped.
// Structural errors keep all previously rooted document styles.
pub struct DocumentStyleEngine {
    detached: bool,
    detach_scope: Rc<crate::style_detach_scope::StyleDetachState>,
    pub(crate) cssom_document: Rc<crate::cssom_execution_context::DocumentCSSOMSource>,
    document: dom::Node,
    text_track_owners: HashMap<usize, Rc<dyn crate::vtt_style::TextTrackStyleOwner>>,
    selectors: Rc<RefCell<PersistentSelectorService>>,
    interaction_changed_nodes: HashSet<u64>,
    interaction_changed_subtrees: HashSet<u64>,
    interaction_changed_pseudos: BTreeSet<PseudoType>,
    interaction_invalidation_roots: std::collections::BTreeMap<PseudoType, HashSet<usize>>,
    diagnostics: Vec<DocumentStyleError>,
    active_sheets: Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
    /// TreeScope owner aligned with `active_sheets`; UA entries have no
    /// author scope. Retaining the previous sequence lets stylesheet removal
    /// invalidate the old ShadowRoot even after CSSOM drops the owner.
    active_sheet_scopes: Arc<Vec<Option<usize>>>,
    // Chromium keeps StyleSheetContents alive from parse through RuleSet
    // construction. CSSOM carries a type-erased transfer owner so this engine
    // can retain the translated typed sheet without exposing it across the
    // package boundary or reparsing its source projection.
    typed_sheets: HashMap<(u64, u64), Rc<crate::production_style_sheet::ProductionStyleSheet>>,
    // cpp: StyleEngine::FindStyleSheetContents/CreateSheet. Inline sheets in
    // different shadow roots share immutable parsed contents, not CSSOM owners.
    inline_sheet_contents:
        HashMap<u64, std::rc::Weak<crate::production_style_sheet::ProductionStyleSheet>>,
    shared_rule_sets: HashMap<
        (usize, bool),
        (
            std::rc::Weak<crate::production_style_sheet::ProductionStyleSheet>,
            Rc<crate::rule_set::RuleSet<crate::production_style_sheet::Backend>>,
        ),
    >,
    typed_sheet_source_parses: usize,
    translated_rule_sets:
        HashMap<(u64, u64), Rc<crate::rule_set::RuleSet<crate::production_style_sheet::Backend>>>,
    translated_forced_media_rule_sets:
        HashMap<(u64, u64), Rc<crate::rule_set::RuleSet<crate::production_style_sheet::Backend>>>,
    matched_properties_cache:
        crate::resolver::production_style_resolver::ProductionMatchedPropertiesCache,
    declarations: Rc<crate::resolver::production_style_resolver::ProductionDeclarationCache>,
    vtt_style_sheets: Rc<crate::vtt_style::VTTStyleSheetRules>,
    resolver_dependencies: ResolverDependencyState,
    // Immutable per-family font inputs are derived from this Style-owned
    // document-author registry, never from Layout or a Page-side CSS scan.
    font_feature_values: crate::font_feature_values_registry::FontFeatureValuesRegistry,
    translated_rule_set_environment: Option<MediaValuesCachedData>,
    // cpp: StyleEngine::UpdateActiveStyle (style_engine.cc) returns before
    // UpdateActiveStyleSheets when no TreeScope collection is dirty, and
    // StyleSheetContents::EnsureRuleSet keeps each RuleSet until its media
    // results change. The active-sheet owners, compatibility mode and media
    // environment the typed sheets and RuleSets were last synchronized for;
    // any synchronization clears it.
    synchronized_style_sheets: Option<(
        Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
        Arc<Vec<Option<usize>>>,
        CompatibilityMode,
    )>,
    // Whether every synchronized author RuleSet is a flat ordinary sheet whose
    // matched-rule signatures are complete. Derived only from the retained
    // typed sheets and RuleSets above, so it lives exactly as long as they do.
    ordinary_signature_sheets_complete: Option<bool>,
    // cpp: StyleResolver::ua_rule_set_groups_ and ScopedStyleResolver's
    // retained CascadeLayerMap. Both survive style updates until the active
    // RuleSets they were built from change; any synchronization clears them.
    retained_rule_collections:
        Option<Rc<crate::resolver::production_style_resolver::ProductionRuleCollectionCache>>,
    retained_resolver_batch:
        Option<Rc<crate::resolver::production_style_resolver::ProductionResolverBatch>>,
    retained_resolver_rule_sets: Option<RetainedResolverRuleSets>,
    empty_user_agent_rules: RetainedRuleSet,
    // Blink discovers viewport-unit users by walking the live element tree
    // when the viewport dirty flags are consumed. Keep the equivalent exact
    // result set alongside the resolved styles so the Rust boundary does not
    // rescan every connected element on each computed style resize sample.
    viewport_dependent_elements: HashSet<usize>,
    container_dependent_elements: HashSet<usize>,
    // SVGResources retains the live clients of paint servers. Keep the same
    // sparse resident set so an ordinary style update does not rediscover SVG
    // clients by scanning every resolved HTML style in the document.
    svg_style_elements: HashSet<usize>,
    translated_rule_shadow_stats: TranslatedRuleShadowStats,
    sheet_revision: Option<u64>,
    environment: Option<(MediaValuesCachedData, CompatibilityMode)>,
    /// The active-sheet global rules collected by the last update and the
    /// inputs they were collected under (StyleEngine::UpdateActiveStyle).
    global_style_inputs: Option<GlobalStyleInputs>,
    /// StyleResolver::initial_style_ (style_resolver.cc): rebuilt only when
    /// the media environment or the color-scheme settings it reads change.
    initial_style: Option<(
        MediaValuesCachedData,
        production_style_builder::ColorSchemeSettings,
        Persistent<ComputedStyle>,
    )>,
    matches: HashMap<usize, RetainedRuleSignature>,
    cascade_values: HashMap<usize, HashMap<CSSPropertyID, Rc<Value>>>,
    custom_properties: HashMap<usize, Rc<CustomProperties>>,
    sheet_dependencies: Vec<SelectorDependencies>,
    // RuleFeatureSet-style metadata belongs to immutable parsed contents, not
    // its position or CSSOM attachment. Weak ownership follows the text cache.
    shared_selector_dependencies: HashMap<
        usize,
        (
            std::rc::Weak<crate::production_style_sheet::ProductionStyleSheet>,
            SelectorDependencies,
        ),
    >,
    // Source text owns a small set of compatibility/nesting variants.  Keep
    // it as the outer key so hot candidate lookups can borrow `&str` without
    // allocating a fresh String for every rule/element pair.
    style_selectors: HashMap<String, HashMap<(bool, bool), Vec<StyleSelector>>>,
    rule_candidate_index: Option<RuleCandidateIndex>,
    // cpp: StyleRuleMedia retains a parsed MediaQuerySet and RuleSet stores
    // the evaluated result. The CSSOM projection currently carries exact
    // source strings, so retain the equivalent parsed owner here rather than
    // reparsing every condition for every candidate element.
    media_query_cache: HashMap<
        String,
        Rc<
            crate::media_queries::media_query_set::MediaQuerySet<
                crate::css_numeric_literal_value::CSSNumericLiteralValue,
            >,
        >,
    >,
    container_states: HashMap<usize, ContainerState>,
    snapped_query_dependencies: std::cell::RefCell<HashSet<usize>>,
    snapped_query_bound_dependencies: HashSet<usize>,
    snapped_query_snapshots: HashMap<foundation::CompositorElementId, SnappedQueryScrollSnapshot>,
    layout_container_nodes: HashSet<usize>,
    invalidated_container_nodes: HashSet<usize>,
    property_registry: crate::property_registry::PropertyRegistry,
    registered_container_properties: Option<Rc<dyn RegisteredContainerPropertyResolver>>,
    color_scheme_settings: production_style_builder::ColorSchemeSettings,
    font_metrics: Option<Rc<dyn production_style_builder::FontMetricsResolver>>,
    menu_list_theme: layout_style::style::menu_list_inner_style::MenuListPopupTheme,
    menu_list_native_theme_metrics:
        Option<layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics>,
    /// The media environment last applied through
    /// `StyleMutation::MediaChanged` (StyleEngine's MediaValues owner); each
    /// Update compares it against the RuleSets' media results.
    media_values: Rc<MediaValuesCachedData>,
    /// CSSDefaultStyleSheets, created on first Update.
    user_agent_style_sheets: Option<Rc<crate::user_agent_style_sheets::UserAgentStyleSheets>>,
}

/// Read-only capacities of the production custom-property owner. Map bucket
/// figures exclude control bytes/allocator rounding. Token payloads and maps
/// are deduplicated by their actual retained Rc backing, never by node count.
#[derive(Clone, Debug, Default)]
pub struct CustomPropertyMemoryDiagnostics {
    pub node_entries: usize,
    pub custom_records: usize,
    pub value_maps: usize,
    pub value_entries: usize,
    pub value_key_capacity: usize,
    pub value_bucket_payload_capacity_estimate: usize,
    pub registered_maps: usize,
    pub registered_entries: usize,
    pub registered_key_capacity: usize,
    pub variable_data_owners: usize,
    pub token_inline_capacity: usize,
}

mod serialization_style_query_impl;

mod commit;
mod doors;
mod invalidation;
mod queries;
mod recalc;
mod resolve;
mod sheets;
mod snapped_query;

use commit::*;
use invalidation::*;
use queries::*;
pub use queries::StyleQuery;
use recalc::*;
use resolve::*;
use sheets::*;
use snapped_query::*;
