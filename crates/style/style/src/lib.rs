#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Style lifecycle facade and DOM/CSSOM adapters.
//!
//! Performance trace categories keep their original names across package moves:
//! `style_parser`, `style_rules` (the `style_sheets` crate), `style_invalidation`, `style_walk`,
//! `style_match`, `style_resolve`, `style_diff`, and `style_commit`
//! (`style_walk`, `style_diff` and `style_commit` are recorded around the
//! `recalc` crate). The
//! top-level `style` category measures lifecycle orchestration and may contain
//! those package spans. `style_model` is deliberately charged to its caller
//! because it owns shared values rather than an executable lifecycle stage.

pub use ::recalc::style_recalc_change;
pub use matching::{
    element_rule_collector, part_names, scrollbar_style, selector_checker, selector_document,
    selector_filter, selector_query,
};
pub use style_model::{
    color_scheme_flags, css_anchor_query_enums, css_color_channel_keywords, css_color_channel_map,
    css_markup, css_origin_clean, css_primitive_value, css_property_name, css_property_names,
    css_reflection_direction, css_resolution_units, css_resource_fetch_restriction, css_selector,
    css_selector_list, css_syntax_component, css_value_clamping_utils, css_value_keywords,
    hash_tools, kleene_value, media_value_change, pending_sheet_type, property_bitsets,
    valid_property_filter, vision_deficiency, white_space,
};
pub use style_parser::{
    container_query, css_basic_shape_values, css_dynamic_range_limit_mix_value,
    css_math_expression_node, css_math_function_value, css_numeric_literal_value,
    css_property_value, css_property_value_set, css_ray_value, css_superellipse_value,
    css_syntax_definition, css_syntax_string_parser, css_value, css_values,
};
pub use style_sheets::{
    active_style_sheets, cascade_layer, cascade_layer_map, cascade_layered, container_projection,
    fixed_size_cache, font_feature_values_registry, if_condition, parsed_style_sheet,
    property_registration, responsive_image, rule_effect_projection, rule_set, seeker, style_rule,
    style_rule_font_feature_values, style_rule_function_declarations, style_rule_import,
    style_rule_keyframe, style_rule_namespace, style_rule_nested_declarations, style_scope,
    style_sheet_contents, style_sheet_projection,
};

pub use style_invalidation as invalidation;
pub use style_parser::property_parser::{
    ParseEasingFunction, ParseFontForMatching, ParsedEasingFunction,
};
pub mod attribute_source;
pub mod media_queries;
pub mod parser;
pub mod properties;
pub mod resolver;

pub use color_scheme_flags::{ColorSchemeFlag, ColorSchemeFlags};
pub use css_origin_clean::OriginClean;
pub use css_resource_fetch_restriction::ResourceFetchRestriction;
pub use media_queries::preferred_color_scheme::PreferredColorScheme;
pub use media_value_change::MediaValueChange;
pub use pending_sheet_type::PendingSheetType;
pub use style_sheet_projection::{
    CSSDeclarationMutation, CSSInlineDeclarationMutation, CSSStyleSheetImportRequest,
    CSSStyleSheetImportRequests, CSSStyleSheetRuleMutationError, DeleteCSSStyleSheetRule,
    GetInlineCSSDeclaration, InlineCSSPropertyIsIdentifier, InsertCSSStyleSheetRule, ParseCSS,
    ParseCSSDeclarationList, ParseCSSIn, ParseCSSWithBase, ParseCSSWithBaseIn, ParseUserAgentCSS,
    ParseUserAgentCSSWithRole, RemoveInlineCSSPropertyValue, SetCSSDeclaration,
    SetInlineCSSDeclaration, SetInlineCSSProperty, SetInlineCSSPropertyValue,
};
pub use vision_deficiency::{CreateVisionDeficiencyFilterUrl, VisionDeficiency};

pub use layout_style::style::computed_style::FirstLineStyleRequest;
pub mod engine;
// Preserve the document module path for callers of the concrete implementation.
pub use engine as document_style_engine;
/// Instances and scoped inputs for assembling the built-in StyleEngine.
pub mod embedder {
    pub use foundation::{unicode::IUnicodeProvider, url_provider::IURLProvider};
    pub use trace_event::{ITracingProvider, ISpanWriter, Recording, EventData};
    pub use crate::engine::{IStyleEnvironment, StyleEnvironment, StyleEnvironmentDirty, IStyleDocumentObserver};
    pub use layout_style::style::page_style::{IPageStyleResolver, PageMarginSlot, PageMarginsStyle};
    pub use style_model::kleene_value::KleeneValue as ContainerConditionValue;
    pub use ::resolver::style_cascade::engine::{
        IInterpolationApplicationEngine, InterpolationApplicationEngine, InterpolationContext, InterpolationKind,
        IVariableSubstitutionEngine, VariableSource, VariableSubstitution, VariableSubstitutionContext,
        VariableSubstitutionEngine,
    };
    pub use matching::{
        EasySelectorContext, EasySelectorEngine, IEasySelectorEngine,
        ISelectorCheckingEngine, SelectorCheckContext, SelectorCheckingEngine,
    };
    pub use container_query::{
        ContainerEvaluationContext, ContainerEvaluationEngine, ContainerQueryEngine, ContainerQueryResult,
        ContainerCandidate, ContainerSearch, ContainerSelectionContext, ContainerSelectionEngine, IContainerEvaluationEngine,
        IContainerQueryEngine, IContainerSelectionEngine,
    };
    pub use crate::document_style_engine::assembly::StyleComponents;
    pub use font_contracts::{IFontMetricsEngine, ITextMeasurementEngine, StyleFontResult};
    pub use style_contracts::style_document::*;
    pub use ::recalc::{
        IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal, StyleRecalcContext,
        StyleRecalcEngine,
    };
    pub use ::resolver::cascade_priority::CascadePriority;
    pub use ::resolver::style_adjuster::appearance::{
        ControlAppearanceContext, ControlAppearanceEngine, IControlAppearanceEngine,
    };
    pub use ::resolver::style_adjuster::{
        IStyleAdjusterEngine, StyleAdjusterEngine, StyleAdjustmentContext, UncacheableStyleContext,
    };
    pub use ::resolver::style_cascade::{
        engine::{
            CascadeEffects, CascadeTarget, IStyleCascadeEngine, InlineStyleContext,
            StyleCascadeContext, StyleCascadeEngine,
        },
        CascadeFallback,
    };
    pub use ::resolver::{
        style_resolver::{ComputedStyleHandle, PageStyleRequest, StyleResolutionFailure, ViewportStyleRequest},
        IStyleResolverEngine, SampledStyle, InterpolationResult, SVGLengthRequest, SVGLengthResult,
        StyleResolution, StyleResolutionResult, StyleResolveRequest,
        StyleResolverEngine, StyleValueRequest,
    };
    pub use invalidator::{
        IInvalidationTraversalEngine, IRuleSetInvalidationEngine, IStyleInvalidationEngine,
        InvalidationTraversalContext, InvalidationTraversalEngine, RuleSetInvalidationContext,
        RuleSetInvalidationEngine, StyleInvalidationContext, StyleInvalidationEngine, SelectorDependencies,
    };
    pub use matching::cascade_origin::CascadeOrigin;
    pub use matching::{
        IStyleRuleMatchingEngine, RuleMatchPurpose, RuleMatchingContext, StyleRuleMatchingEngine,
    };
    pub use sheet_update::{
        ActiveStyleSheetCandidate, ActiveStyleSheetsContext, ActiveStyleSheetsEngine,
        IActiveStyleSheetsEngine, IRuleSetSynchronizationEngine, IStyleSheetEngine,
        IUserAgentStyleSheetEngine, UserAgentStyleSheetEngine,
        IStyleSheetSourceEngine, StyleSheetSourceEngine, StyleElementSource,
        InlineSheetCache, SheetSourceMode, ParsedStyleSheet,
        PreparedStyleSheets, RuleSetSynchronizationContext, RuleSetSynchronizationEngine,
        RuleSetUpdateResult, SheetMediaQuerySet, StyleSheetEngine, StyleSheetError, StyleSheetRequest,
    };
    pub use style_parser::css_value::ValueRef as CSSValueRef;
}
pub use document_style_engine::{DocumentStyleEngine as StyleEngine, DocumentStyleError};
/// The style half of a lifecycle update: what `IStyleEngine::RecalcStyle` reports to
/// Layout and Paint (reattach / relayout / repaint). The value is the DOM's
/// `style_state::StyleUpdateImpact`, which Document mutations also accumulate.
pub use style_contracts::style_state::StyleUpdateImpact as StyleUpdateResult;
/// Style changes published to the frame.
pub mod mutation;
/// `StyleEngine::Query`'s borrowed read view.
pub mod queries;
#[doc(hidden)]
pub mod testing;
pub use sheet_update::InitializeUserAgentStyleSheets;
#[cfg(test)]
mod document_style_engine_test;
#[cfg(test)]
mod document_style_retained_pipeline_test;
#[cfg(test)]
mod svg_presentation_pipeline_test;

pub mod property_registry;

pub use style_computed_declaration::css_computed_style_declaration;
pub mod editing_style;

/// The Document's CSSFontSelector, owned by its StyleEngine.
mod css_font_selector;
mod document_style_error;
pub mod serialization_style_query;

pub mod form_control_color;

pub mod vtt_style;

pub use cssom_execution_context::{DocumentCSSOMContext, DocumentCSSOMSource};
pub use style_parser::execution_context::{CSSReferrerPolicy, DOMWrapperWorld};
pub use style_sheets::cssom_execution_context;
/// The CSSOM rule tree over a sheet's StyleSheetContents (CSSRule and its
/// subclasses, MediaList, rule mutation): a CSSOM topic for `webapi_css`.
pub use style_sheets::cssom_rules;

pub use style_sheet_projection::{
    CSSOMPropertyID, CSSSupportsCondition, CSSSupportsPropertyValue,
    SetInlineCSSDeclarationWithContext, SetInlineCSSPropertyWithContext,
};

pub use style_sheet_projection::{
    GetInlineCSSDeclarationWithContext, GetInlineCSSPropertyPriority, GetInlineCSSText,
    SetInlineCSSText,
};
