// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document-owned, concrete assembly of the translated selector, declaration,
//! cascade priority and computed style style builder. Document roots every final style.
#![allow(non_snake_case)]
use crate::{
    css_property_name::CSSPropertyName,
    css_selector::{CSSSelector, GetPseudoId, MatchType, PseudoType, PseudoTypeMap, RelationType},
    css_selector_list::CSSSelectorList,
    css_value::CSSValuePayload,
    media_queries::{
        container_query_evaluation::{
            ContainerState, ContainerStyleResolver, DocumentMediaValues,
            EvaluateContainerCondition, RequiredContainerType,
        },
        MediaValuesCachedData,
    },
    parser::{
        media_query_parser::ParseMediaQuerySet,
        css_parser_mode::CSSParserMode,
        css_selector_parser::{CSSSelectorParser, SelectorParserContext},
        property_parser::ParseProperty,
    },
    selector_document::{SelectorDocument, SelectorDocumentState},
    css_values::Value,
    rule_set_invalidation::{SelectorBucket, SelectorBucketForComplexSubject},
    properties::longhand_dispatch::LonghandApplicationError,
    resolver::{
        cascade_origin::CascadeOrigin,
        match_result::MatchResult,
        style_builder::{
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
use foundation::{AtomicString, DisplayAdjustmentContext, Persistent, TrustedIdentityHashMap};
use crate::container_query_evaluator::{NodeComputedStyleMap, NodeCustomPropertiesMap};
use style_values::css_registry::{CSSModule, CSS_REGISTRY};
use style_values::{CSSPropertyID, EDisplay, EOverflow, EOverflowWrap, EScrollbarWidth, EUserModify, EUserSelect};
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
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use crate::element_rule_collector::SearchTextRequest;
use style_recalc::dirty_path_visit_set::DirtyPathVisitSet;

#[cfg(test)]
mod selector_service_tests;

#[cfg(test)]
mod custom_property_ownership_tests;

pub use crate::document_style_error::DocumentStyleError;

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

// @container owns condition matching. A size container can also
// supply cqw/cqh without a single conditional rule in the document.
const TRACK_CONTAINERS: bool = CSS_REGISTRY.Contains(CSSModule::ContainerQueries)
    || CSS_REGISTRY.Contains(CSSModule::Containment);

#[derive(Default)]
struct ContainerDependencies {
    elements: HashSet<usize>,
    layout_nodes: HashSet<usize>,
    invalidated: HashSet<usize>,
}

// cpp: document.h:729,2856; document.cc:1103; style_engine.cc:251-286 StyleEngine,
// 673-734 UpdateActiveStyleSheets / 4195-4238 UpdateStyleAndLayoutTree;
// style_resolver.cc:1378-1505 ResolveStyle.
// The source's platform/page services are outside this document-only assembly.
// Unsupported declarations are retained as typed diagnostics and skipped.
// Structural errors keep all previously rooted document styles.
pub struct DocumentStyleEngine {
    detached: bool,
    pub(crate) cssom_document: Rc<crate::cssom_execution_context::DocumentCSSOMSource>,
    document: dom::Node,
    selectors: Rc<RefCell<SelectorDocumentState>>,
    invalidation: Rc<dyn IStyleInvalidationEngine>,
    interaction_invalidation: InteractionInvalidation,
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
    // Keyed by (CSSStyleSheet identity, revision): engine-internal integer keys,
    // hashed WTF-style (foundation::TrustedIdentityHashMap) rather than with
    // SipHash; the generated-pseudo collector looks these up per sheet.
    typed_sheets:
        TrustedIdentityHashMap<(u64, u64), Rc<crate::parsed_style_sheet::ParsedStyleSheet>>,
    // cpp: StyleEngine::FindStyleSheetContents/CreateSheet. Inline sheets in
    // different shadow roots share immutable parsed contents, not CSSOM owners.
    inline_sheet_contents:
        HashMap<u64, std::rc::Weak<crate::parsed_style_sheet::ParsedStyleSheet>>,
    // StyleSheetContents::EnsureRuleSet / ClearRuleSet
    // (style_sheet_contents.cc:878-944). The sharing index must not keep
    // rules alive after the last sheet and invalidation snapshot release them.
    shared_rule_sets: HashMap<
        (usize, bool),
        (
            std::rc::Weak<crate::parsed_style_sheet::ParsedStyleSheet>,
            std::rc::Weak<crate::rule_set::RuleSet>,
        ),
    >,
    typed_sheet_source_parses: usize,
    translated_rule_sets:
        TrustedIdentityHashMap<(u64, u64), Rc<crate::rule_set::RuleSet>>,
    translated_forced_media_rule_sets:
        TrustedIdentityHashMap<(u64, u64), Rc<crate::rule_set::RuleSet>>,
    matched_properties_cache:
        crate::resolver::style_resolver::SharedMatchedPropertiesCache,
    declarations: Rc<crate::resolver::style_resolver::StyleResolverDeclarationCache>,
    vtt_style_sheets: Rc<crate::vtt_style::VTTStyleSheetRules>,
    text_link_colors: TextLinkColors,
    // Immutable per-family font inputs are derived from this Style-owned
    // document-author registry, never from Layout or a Page-side CSS scan.
    font_feature_values: style_model::css_module_storage!(
        Fonts, crate::font_feature_values_registry::FontFeatureValuesRegistry
    ),
    translated_rule_set_environment: Option<MediaValuesCachedData>,
    // cpp: StyleEngine::UpdateActiveStyle (style_engine.cc:829-836) returns before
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
        Option<Rc<crate::resolver::style_resolver::ScopedRuleCollectionCache>>,
    retained_resolver_batch:
        Option<Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>>,
    retained_resolver_rule_sets: Option<RetainedResolverRuleSets>,
    // cpp: ScopedStyleResolver's retained RuleSetGroups, CascadeLayerMap and
    // implicit @scope triggers for the generated-pseudo and serialization
    // collectors (CollectRules), which match one element and pseudo request
    // at a time. Cleared with the collections above on every synchronization.
    rule_set_input_preparations:
        style_resolve::element_rule_collector::RuleSetInputPreparationCache,
    // cpp: ElementRuleCollector / MatchResult keep their working vectors as
    // reused members (with inline capacity) across the elements of a recalc.
    // CollectRules' per-origin RuleSet inputs (UA, user, author), emptied
    // between requests so they keep capacity but no RuleSet reference.
    collect_rules_origin_inputs: [Vec<style_resolve::element_rule_collector::RuleSetInput>; 3],
    empty_user_agent_rules: RetainedRuleSet,
    // Blink discovers viewport-unit users by walking the live element tree
    // when the viewport dirty flags are consumed. Keep the equivalent exact
    // result set alongside the resolved styles so the Rust boundary does not
    // rescan every connected element on each computed style resize sample.
    viewport_dependent_elements: HashSet<usize>,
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
    /// StyleResolver::initial_style_ (style_resolver.h:421; style_resolver.cc:2352-2361): rebuilt only when
    /// the media environment or the color-scheme settings it reads change.
    initial_style: Option<(
        MediaValuesCachedData,
        style_builder::ColorSchemeSettings,
        Persistent<ComputedStyle>,
    )>,
    matches: TrustedIdentityHashMap<usize, RetainedRuleSignature>,
    custom_properties: crate::container_query_evaluator::NodeCustomPropertiesMap,
    sheet_dependencies: Vec<SelectorDependencies>,
    // RuleFeatureSet-style metadata belongs to immutable parsed contents, not
    // its position or CSSOM attachment. Weak ownership follows the text cache.
    shared_selector_dependencies: HashMap<
        usize,
        (
            std::rc::Weak<crate::parsed_style_sheet::ParsedStyleSheet>,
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
    container_dependencies: [ContainerDependencies; TRACK_CONTAINERS as usize],
    property_registry: crate::property_registry::PropertyRegistry,
    color_scheme_settings: style_builder::ColorSchemeSettings,
    /// style_engine.h: the document's CSSFontSelector. Bind one FontCache
    /// per document lifetime, even when only metrics are installed.
    font_selector: crate::css_font_selector::CSSFontSelector,
    /// CSSAnimations' pending updates and the elements with running CSS
    /// animations (ElementAnimations), computed element by element in recalc.
    css_animations: style_model::css_module_storage!(Animations, css_animations::CSSAnimations),
    menu_list_native_theme_metrics:
        Option<layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics>,
    /// Document::GetColorProviderForPainting: the Page's ColorProvider the
    /// CSS system color keywords resolve against (LayoutTheme::SystemColor),
    /// from the frame's media facts.
    system_colors: style_resolve::layout_theme::SystemColorContext,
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

pub(crate) mod assembly;
mod commit;
mod css_animations;
mod cssom_source;
pub(crate) mod engine_lifecycle;
mod doors;
mod invalidate_style;
mod invalidation;
pub(crate) mod invalidation_traversal;
mod queries;
mod recalc;
mod resolve;
pub(crate) mod rule_set_changes;
mod sheets;
mod update_active_style;

use assembly::*;
use commit::*;
use invalidate_style::*;
use invalidation::*;
use invalidation_traversal::*;
use queries::*;
pub use queries::{StyleQueries, StyleQuery};
use recalc::*;
use resolve::*;
use rule_set_changes::*;
use sheets::*;
use update_active_style::*;
