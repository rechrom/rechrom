// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document style lifecycle and assembly. One document owns the retained
//! state and lends it to its selected services for each update.
#![allow(non_snake_case)]
use container_query::{ContainerQueryEngine, ContainerQueryEvaluator, IContainerQueryEngine, NodeComputedStyleMap, NodeCustomPropertiesMap};
use crate::mutation::StyleMutation;
use crate::{
    css_property_name::CSSPropertyName,
    css_selector::{MatchType, PseudoType, RelationType},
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
        css_parser_mode::CSSParserMode,
        css_selector_parser::{CSSSelectorParser, SelectorParserContext},
        media_query_parser::ParseMediaQuerySet,
        property_parser::ParseProperty,
    },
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
    selector_document::{SelectorDocument, SelectorDocumentState},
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
use foundation::LifecycleInvalidation;
use foundation::{AtomicString, DisplayAdjustmentContext, Persistent, TrustedIdentityHashMap};
use layout_style::style::{
    computed_style::{ComputedStyle, ComputedStyleBuilder, ComputedStyleDifference},
    computed_style_constants::{PseudoId, PseudoIdFlags},
    content_data::{ImageContentData, TextContentData},
    display_adjustment::AdjustComputedDisplayForLayout,
    style_fetched_image::FetchedImage,
};
use style_values::css_registry::{CSSModule, CSS_REGISTRY};
use style_values::{CSSPropertyID, EDisplay};

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use crate::element_rule_collector::SearchTextRequest;
use matching::selector_checker::{IStyleRuleMatchingEngine, StyleRuleMatchingEngine};
use ::recalc::engine::{IStyleRecalcEngine, StyleRecalcEngine};
use ::resolver::{IStyleResolverEngine, StyleResolverEngine};
#[cfg(test)]
use sheet_update::{
    ActiveStyleSheetsContext, ActiveStyleSheetsEngine, IActiveStyleSheetsEngine,
    RuleSetSynchronizationEngine, StyleSheetError,
};
use sheet_update::{
    IStyleSheetEngine, RuleSetCache, ScopeList, SheetList, StyleSheetEngine, StyleSheetRequest,
};

#[cfg(test)]
mod selector_test;

#[cfg(test)]
mod custom_properties_test;

pub use crate::document_style_error::DocumentStyleError;

/// Operations exposed by a document style engine to its embedder.
// Kept: the embedder can supply a different engine for each Page.
pub trait IStyleEngine: 'static {
    fn for_document(&self, owner: &DOM) -> Self
    where
        Self: Sized;
    fn SerializationStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError>;
    fn ReplacementStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError>;
    fn Apply(&mut self, document: &mut DOM, mutation: StyleMutation<'_>) -> LifecycleInvalidation;
    fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError>;
    fn UpdateForElement(
        &mut self,
        document: &mut DOM,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError>;
    fn Query(&self) -> crate::queries::StyleQuery<'_>;
    /// Lend the document's active page rules for one paginated update.
    fn PrintPageStyles<'a>(
        &'a mut self,
        document: &'a dom::Document,
    ) -> Option<Box<dyn layout_style::style::page_style::IPageStyleResolver + 'a>>;
    fn StyleForFirstLine(
        &mut self,
        document: &dom::Document,
        request: crate::FirstLineStyleRequest<'_>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
    fn StyleForScrollbarPart(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
    fn StyleForScrollCorner(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
    fn TakeFontMetricsPending(&mut self) -> bool;
    fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate;
    #[cfg(feature = "inspector")]
    fn InspectorRulesForElement(
        &mut self,
        document: &Document,
        index: usize,
    ) -> Result<
        Vec<(
            String,
            Vec<cssom::CSSDeclaration>,
            Option<(u64, [u32; 4], String)>,
        )>,
        DocumentStyleError,
    >;
}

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

pub use sheet_update::UserAgentStyleSheetInput;

// @container owns condition matching. A size container can also
// supply cqw/cqh without a single conditional rule in the document.
const TRACK_CONTAINERS: bool = CSS_REGISTRY.Contains(CSSModule::ContainerQueries)
    || CSS_REGISTRY.Contains(CSSModule::Containment);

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
    style_sheets: Rc<dyn IStyleSheetEngine>,
    invalidation: Rc<dyn IStyleInvalidationEngine>,
    recalc: Rc<dyn IStyleRecalcEngine>,
    resolver: Rc<dyn IStyleResolverEngine>,
    container_query: Rc<dyn IContainerQueryEngine>,
    matching: Rc<dyn IStyleRuleMatchingEngine>,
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
    inline_sheet_contents: HashMap<u64, std::rc::Weak<crate::parsed_style_sheet::ParsedStyleSheet>>,
    rule_set_cache: RuleSetCache,
    typed_sheet_source_parses: usize,
    resolver_state: ::resolver::style_resolver::DocumentResolverState,
    vtt_style_sheets: Rc<crate::vtt_style::VTTStyleSheetRules>,
    text_link_colors: TextLinkColors,
    // Immutable per-family font inputs are derived from this Style-owned
    // document-author registry, never from Layout or a Page-side CSS scan.
    font_feature_values: style_model::css_module_storage!(
        Fonts,
        crate::font_feature_values_registry::FontFeatureValuesRegistry
    ),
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
    retained_resolver_batch: Option<Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>>,
    retained_resolver_rule_sets: Option<RetainedResolverRuleSets>,
    // cpp: ScopedStyleResolver's retained RuleSetGroups, CascadeLayerMap and
    // implicit @scope triggers for the generated-pseudo and serialization
    // collectors (CollectRules), which match one element and pseudo request
    // at a time. Cleared with the collections above on every synchronization.
    rule_set_input_preparations: matching::element_rule_collector::RuleSetInputPreparationCache,
    // cpp: ElementRuleCollector / MatchResult keep their working vectors as
    // reused members (with inline capacity) across the elements of a recalc.
    // CollectRules' per-origin RuleSet inputs (UA, user, author), emptied
    // between requests so they keep capacity but no RuleSet reference.
    collect_rules_origin_inputs: [Vec<matching::element_rule_collector::RuleSetInput>; 3],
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
    custom_properties: NodeCustomPropertiesMap,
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
    media_query_cache: HashMap<String, Rc<crate::parsed_style_sheet::QuerySet>>,
    container_states: HashMap<usize, ContainerState>,
    container_dependencies: [ContainerDependencies; TRACK_CONTAINERS as usize],
    property_registry: crate::property_registry::PropertyRegistry,
    color_scheme_settings: style_builder::ColorSchemeSettings,
    /// style_engine.h: the document's CSSFontSelector. Bind one FontCache
    /// per document lifetime, even when only metrics are installed.
    font_selector: crate::css_font_selector::CSSFontSelector,
    /// CSSAnimations' pending updates and the elements with running CSS
    /// animations (ElementAnimations), computed element by element in recalc.
    css_animations: style_model::css_module_storage!(Animations, animations::CSSAnimations),
    menu_list_native_theme_metrics:
        Option<layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics>,
    /// Document::GetColorProviderForPainting: the Page's ColorProvider the
    /// CSS system color keywords resolve against (LayoutTheme::SystemColor),
    /// from the frame's media facts.
    system_colors: ::resolver::layout_theme::SystemColorContext,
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

mod active_sheets;
mod animations;
mod timelines;
pub(crate) mod assembly;
mod commit;
pub(crate) mod controls;
mod cssom_source;
mod highlights;
mod invalidation;
mod pseudo;
mod queries;
mod recalc;
mod resolve;
mod rules;
mod scrollbar;
mod uncached;
mod page;
mod serialization;
mod sheets;
mod stats;
mod svg;
mod update;

use active_sheets::*;
use assembly::*;
use commit::*;
use highlights::HighlightInputs;
use invalidation::*;
use pseudo::PseudoStyleKind;
use queries::*;
pub use queries::{StyleQueries, StyleQuery};
use resolve::*;
use rules::*;
use sheets::*;
use stats::{DeferredSpan, RecalcStats};
#[cfg(test)]
use style_invalidation::tree::ConnectedElements;
use style_invalidation::tree::{ConnectedElement, FlatTreeStyleParentElement};
use invalidator::{
    ContainerDependencies, IStyleInvalidationEngine, InteractionInvalidation, InvalidationChanges,
    InvalidationRuleSets, RuleSetChanges, SelectorDependencies, StyleInvalidation,
    StyleInvalidationContext, StyleInvalidationEngine, StyleInvalidationRequest,
};
use matching::retained_rule_signature::{RetainedRuleSignature, RetainedVariableDependencies};
use matching::selector_bucket::{SelectorBucket, SelectorBucketForComplexSubject};

impl DocumentStyleEngine {
    /// Bind the selected algorithms to fresh document-local state.
    /// Use StyleComponents::default() for the complete built-in assembly.
    /// Leave measurement absent to omit the UA date/time editor's intrinsic size.
    pub fn new(owner: &DOM, components: StyleComponents) -> Self {
        let StyleComponents {
            fonts,
            style_sheets,
            invalidation,
            recalc,
            resolver,
            container_query,
            matching,
        } = components;
        let cssom_document =
            Rc::new(crate::cssom_execution_context::DocumentCSSOMSource::default());
        Self {
            document: owner.GetDocument().RootHandle(),
            detached: false,
            resolver_state: ::resolver::style_resolver::DocumentResolverState::new(
                cssom_document.clone(),
            ),
            cssom_document,
            selectors: Default::default(),
            style_sheets,
            invalidation,
            recalc,
            resolver,
            container_query,
            matching,
            interaction_invalidation: Default::default(),
            diagnostics: vec![],
            active_sheets: Default::default(),
            active_sheet_scopes: Default::default(),
            typed_sheets: Default::default(),
            inline_sheet_contents: HashMap::new(),
            rule_set_cache: Default::default(),
            typed_sheet_source_parses: 0,
            vtt_style_sheets: Default::default(),
            text_link_colors: Default::default(),
            font_feature_values: Default::default(),
            synchronized_style_sheets: None,
            ordinary_signature_sheets_complete: None,
            retained_rule_collections: None,
            retained_resolver_batch: None,
            retained_resolver_rule_sets: None,
            rule_set_input_preparations: Default::default(),
            collect_rules_origin_inputs: Default::default(),
            empty_user_agent_rules: Rc::new(crate::rule_set::RuleSet::new()),
            viewport_dependent_elements: HashSet::new(),
            svg_style_elements: HashSet::new(),
            translated_rule_shadow_stats: Default::default(),
            sheet_revision: None,
            environment: None,
            global_style_inputs: None,
            initial_style: None,
            matches: Default::default(),
            custom_properties: Default::default(),
            sheet_dependencies: vec![],
            shared_selector_dependencies: HashMap::new(),
            style_selectors: HashMap::new(),
            rule_candidate_index: None,
            media_query_cache: HashMap::new(),
            container_states: HashMap::new(),
            container_dependencies: Default::default(),
            property_registry: Default::default(),
            color_scheme_settings: Default::default(),
            font_selector: crate::css_font_selector::CSSFontSelector::new(fonts),
            css_animations: Default::default(),
            menu_list_native_theme_metrics: None,
            system_colors: Default::default(),
            media_values: Rc::new(MediaValuesCachedData::default()),
            user_agent_style_sheets: None,
        }
    }

    /// StyleEngine::ClearResolvers/DidDetach, style_engine.cc:1041-1081.
    /// Release this Document's retained resolver state in place. DOM's CSSOM
    /// sheets and script property registrations still belong to the detached
    /// Document; this operation never mutates those original owners.
    pub(crate) fn DidDetach(&mut self) {
        if self.detached {
            return;
        }
        // ClearResolvers -> StyleResolver::Dispose (style_resolver.cc:651-653).
        // Detached Documents can remain reachable from their Window/CSSOM.
        // `clear()` would keep every HashMap bucket and Vec allocation alive
        // for that retained Document, so replace resolver owners outright.
        self.resolver_state.Dispose();
        self.matches = Default::default();
        self.custom_properties = Default::default();
        self.font_feature_values = Default::default();
        self.active_sheets = Arc::new(Vec::new());
        self.active_sheet_scopes = Arc::new(Vec::new());
        self.typed_sheets = Default::default();
        self.inline_sheet_contents = Default::default();
        self.rule_set_cache = Default::default();
        self.collect_rules_origin_inputs = Default::default();
        self.vtt_style_sheets.Dispose();
        self.vtt_style_sheets = Default::default();
        // CSSGlobalRuleSet::Dispose and the scoped-resolver feature owners.
        self.sheet_dependencies = Default::default();
        self.global_style_inputs = None;
        self.initial_style = None;
        self.shared_selector_dependencies = Default::default();
        self.style_selectors = Default::default();
        self.rule_candidate_index = None;
        self.sheet_revision = None;
        self.selectors = Default::default();
        // No pending invalidation/recalc/rebuild root survives detach.
        self.interaction_invalidation = Default::default();
        self.viewport_dependent_elements = Default::default();
        self.svg_style_elements = Default::default();
        self.container_states = Default::default();
        self.container_dependencies = Default::default();
        self.text_link_colors = Default::default();
        // viewport_resolver_/media_query_evaluator_ and their cached results.
        self.environment = None;
        self.InvalidateSynchronizedStyleSheets();
        self.media_query_cache = Default::default();
        self.font_selector.Detach();
        // CSSAnimations::Cancel for every animated element of the Document.
        if let Some(animations) = self.css_animations.first_mut() {
            animations.DidDetach();
        }
        self.cssom_document.DidDetach();
        self.diagnostics = Default::default();
        self.detached = true;
        self.resolver.DidDetach(self.document);
        self.recalc.DidDetach(self.document);
        self.invalidation.DidDetach(self.document);
        self.style_sheets.DidDetach(self.document);
        self.matching.DidDetach(self.document);
        self.container_query.DidDetach(self.document);
    }

    pub(crate) fn EnsureAttached(&self) -> Result<(), DocumentStyleError> {
        if self.detached {
            Err(DocumentStyleError::DetachedDocument)
        } else {
            Ok(())
        }
    }
}

impl IStyleEngine for DocumentStyleEngine {
    fn for_document(&self, owner: &DOM) -> Self {
        Self::new(
            owner,
            StyleComponents {
                fonts: self.font_selector.Components().clone(),
                style_sheets: self.style_sheets.clone(),
                invalidation: self.invalidation.clone(),
                recalc: self.recalc.clone(),
                resolver: self.resolver.clone(),
                container_query: self.container_query.clone(),
                matching: self.matching.clone(),
            },
        )
    }
    fn SerializationStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        crate::editing_style::QuerySerializationEditingStyle(self, document, operation, None)
    }
    fn ReplacementStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError>
    {
        crate::editing_style::QueryReplacementEditingStyle(self, document, operation, None)
    }
    #[inline]
    fn Apply(&mut self, document: &mut DOM, mutation: StyleMutation<'_>) -> LifecycleInvalidation {
        DocumentStyleEngine::Apply(self, document, mutation)
    }
    #[inline]
    fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError> {
        DocumentStyleEngine::Update(self, document)
    }
    #[inline]
    fn UpdateForElement(
        &mut self,
        document: &mut DOM,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::UpdateForElement(self, document, element)
    }
    #[inline]
    fn Query(&self) -> crate::queries::StyleQuery<'_> {
        DocumentStyleEngine::Query(self)
    }
    fn PrintPageStyles<'a>(
        &'a mut self,
        document: &'a dom::Document,
    ) -> Option<Box<dyn layout_style::style::page_style::IPageStyleResolver + 'a>> {
        self.BindPrintPageStyles(document)
    }
    #[inline]
    fn StyleForFirstLine(
        &mut self,
        document: &dom::Document,
        request: crate::FirstLineStyleRequest<'_>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        self.ResolveFirstLineStyle(document, request)
    }
    #[inline]
    fn StyleForScrollbarPart(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        DocumentStyleEngine::StyleForScrollbarPart(self, document, source_node_id, part, scrollbar)
    }
    #[inline]
    fn StyleForScrollCorner(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        DocumentStyleEngine::StyleForScrollCorner(self, document, source_node_id)
    }
    #[inline]
    fn TakeFontMetricsPending(&mut self) -> bool {
        DocumentStyleEngine::TakeFontMetricsPending(self)
    }
    #[inline]
    fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate {
        DocumentStyleEngine::TakePendingAnimationUpdate(self)
    }
    #[cfg(feature = "inspector")]
    #[inline]
    fn InspectorRulesForElement(
        &mut self,
        document: &Document,
        index: usize,
    ) -> Result<
        Vec<(
            String,
            Vec<cssom::CSSDeclaration>,
            Option<(u64, [u32; 4], String)>,
        )>,
        DocumentStyleError,
    > {
        DocumentStyleEngine::InspectorRulesForElement(self, document, index)
    }
}
