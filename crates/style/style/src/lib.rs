#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Style lifecycle facade and DOM/CSSOM adapters.
//!
//! Performance traces preserve the package boundaries used by the pipeline:
//! `style_parser`, `style_rules` (the `style_sheets` crate), `style_invalidation`, `style_walk`,
//! `style_match`, `style_resolve`, `style_diff`, and `style_commit`
//! (`style_walk`, `style_diff` and `style_commit` are recorded around the
//! `style_recalc` crate; the names outlive their former crates). The
//! top-level `style` category measures lifecycle orchestration and may contain
//! those package spans. `style_model` is deliberately charged to its caller
//! because it owns shared values rather than an executable lifecycle stage.

pub use style_model::color_scheme_flags;
pub use style_model::css_anchor_query_enums;
pub use style_model::css_color_channel_keywords;
pub use style_model::css_color_channel_map;
pub use style_sheets::active_style_sheets;
pub use style_sheets::cascade_layer;
pub use style_sheets::cascade_layer_map;
pub use style_sheets::cascade_layered;
pub use style_model::css_markup;
pub mod css_numeric_literal_value;
pub use style_model::css_origin_clean;
pub use style_model::css_primitive_value;
pub use style_model::css_property_name;
pub use style_model::css_property_names;
pub use style_parser::property_parser::{ParseEasingFunction, ParsedEasingFunction, ParseFontForMatching};
pub use style_parser::css_property_value;
pub mod css_property_value_set;
pub use style_model::css_reflection_direction;
pub use style_model::css_resolution_units;
pub use style_model::css_resource_fetch_restriction;
pub use style_model::css_selector;
pub use style_model::css_selector_list;
pub mod css_syntax_component;
pub use style_parser::css_value;
pub use style_model::css_value_clamping_utils;
pub use style_model::css_value_keywords;
pub mod element_rule_collector;
pub mod fixed_size_cache;
pub mod font_feature_values_registry;
pub use style_model::hash_tools;
pub use style_sheets::if_condition;
pub use style_invalidation as invalidation;
pub use style_model::kleene_value;
pub mod media_queries;
pub use style_model::media_value_change;
pub mod parser;
pub use style_model::pending_sheet_type;
pub use style_match::part_names;
pub use style_parser::css_values;
pub mod attribute_source;
pub(crate) mod container_query_evaluator;
mod interaction_features;
mod line_features;
pub use style_sheets::parsed_style_sheet;
pub use style_sheets::style_sheet_projection;
mod text_box_features;
mod typography_features;
pub mod properties;
pub use style_model::property_bitsets;
pub mod resolver;
pub use style_sheets::responsive_image;
pub mod rule_set;
pub use style_match::scrollbar_style;
pub use style_match::selector_checker;
pub use style_match::selector_document;
pub use style_match::selector_filter;
pub use style_sheets::seeker;
pub mod selector_query;
pub use style_recalc::style_recalc_change;
pub mod style_rule;
pub use style_sheets::style_rule_font_feature_values;
pub mod style_rule_function_declarations;
pub use style_sheets::style_rule_import;
pub use style_sheets::style_rule_keyframe;
pub use style_sheets::style_rule_namespace;
pub mod style_rule_nested_declarations;
pub mod style_sheet_contents;
pub use style_model::valid_property_filter;
pub use style_model::vision_deficiency;
pub use style_model::white_space;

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
    ParseCSSDeclarationList, ParseCSSIn, ParseCSSWithBase, ParseCSSWithBaseIn, ParseUserAgentCSS, ParseUserAgentCSSWithRole,
    RemoveInlineCSSPropertyValue, SetCSSDeclaration, SetInlineCSSDeclaration, SetInlineCSSProperty,
    SetInlineCSSPropertyValue,
};
pub use vision_deficiency::{CreateVisionDeficiencyFilterUrl, VisionDeficiency};

pub mod document_style_engine;
/// Instances and scoped inputs for assembling the built-in StyleEngine.
pub mod embedder {
    pub use style_parser::css_value::ValueRef as CSSValueRef;
    pub use style_match::selector_checker::{
        IStyleRuleMatchingEngine, RuleMatchPurpose, RuleMatchingContext, StyleRuleMatchingEngine,
    };
    pub use style_match::cascade_origin::CascadeOrigin;
    pub use style_resolve::cascade_priority::CascadePriority;
    pub use style_resolve::style_adjuster::appearance::{
        ControlAppearanceContext, ControlAppearanceEngine, IControlAppearanceEngine,
    };
    pub use style_resolve::style_adjuster::engine::{
        IStyleAdjusterEngine, StyleAdjusterEngine, StyleAdjustmentContext, UncacheableStyleContext,
    };
    pub use style_resolve::style_cascade::{
        engine::{
            CascadeEffects, CascadeTarget, IStyleCascadeEngine, InlineStyleContext,
            StyleCascadeContext, StyleCascadeEngine,
        },
        CascadeFallback,
    };
    pub use style_resolve::style_resolver::{
        engine::{
            IStyleResolverEngine, StyleResolution, StyleResolutionResult, StyleResolveRequest,
            StyleResolverEngine, StyleValueRequest,
        },
        ComputedStyleHandle, StyleResolutionFailure, ViewportStyleRequest,
    };
    pub use style_recalc::engine::{
        IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal, StyleRecalcContext,
        StyleRecalcEngine,
    };
    pub use style_sheet_engine::{
        ActiveStyleSheetCandidate, ActiveStyleSheetsContext, ActiveStyleSheetsEngine,
        IActiveStyleSheetsEngine, IRuleSetSynchronizationEngine, IStyleSheetEngine,
        PreparedStyleSheets, RuleSetSynchronizationContext, RuleSetSynchronizationEngine,
        RuleSetUpdateResult, StyleSheetEngine, StyleSheetError, StyleSheetRequest,
    };
    pub use crate::document_style_engine::assembly::StyleComponents;
    pub use style_invalidation_engine::{
        IStyleInvalidationEngine, StyleInvalidationContext, StyleInvalidationEngine,
        IInvalidationTraversalEngine, InvalidationTraversalContext, InvalidationTraversalEngine,
        IRuleSetInvalidationEngine, RuleSetInvalidationContext, RuleSetInvalidationEngine,
    };
}
pub use document_style_engine::{DocumentStyleEngine as StyleEngine, DocumentStyleError};
/// The style half of a lifecycle update: what `StyleEngine::Update` reports to
/// Layout and Paint (reattach / relayout / repaint). The value is the DOM's
/// `style_state::StyleUpdateImpact`, which Document mutations also accumulate.
pub use dom::style_state::StyleUpdateImpact as StyleUpdateResult;
/// `StyleEngine::Apply`'s input.
pub mod mutation;
/// `StyleEngine::Query`'s borrowed read view.
pub mod queries;
#[doc(hidden)]
pub mod testing;
use style_sheets::user_agent_style_sheets;
pub use style_sheets::user_agent_style_sheets::InitializeUserAgentStyleSheets;
#[cfg(test)]
mod document_style_engine_test;
#[cfg(test)]
mod document_style_retained_pipeline_test;
#[cfg(test)]
mod svg_presentation_pipeline_test;

pub mod container_query;

pub use style_sheets::container_projection;

pub mod css_syntax_definition;
pub mod css_syntax_string_parser;
pub use style_sheets::property_registration;
pub mod property_registry;
pub use style_sheets::style_scope;

pub use style_sheets::rule_effect_projection;

pub mod css_math_expression_node;
pub mod css_math_function_value;

mod corner_features;
pub use style_parser::css_superellipse_value;
pub use style_parser::css_dynamic_range_limit_mix_value;
pub use style_parser::css_basic_shape_values;
pub use style_parser::css_ray_value;
mod render_delay_features;

pub use style_computed_declaration::css_computed_style_declaration;
pub mod editing_style;

mod document_style_error;
/// The Document's CSSFontSelector, owned by its StyleEngine.
mod css_font_selector;
pub mod serialization_style_query;

pub mod form_control_color;

pub mod vtt_style;

pub use style_sheets::cssom_execution_context;
/// The CSSOM rule tree over a sheet's StyleSheetContents (CSSRule and its
/// subclasses, MediaList, rule mutation): a CSSOM topic for `webapi_css`.
pub use style_sheets::cssom_rules;
pub use cssom_execution_context::{DocumentCSSOMContext, DocumentCSSOMSource};
pub use style_parser::execution_context::{
    CSSReferrerPolicy, DOMWrapperWorld,
};

pub use style_sheet_projection::{
    CSSOMPropertyID, CSSSupportsCondition, CSSSupportsPropertyValue,
    SetInlineCSSDeclarationWithContext, SetInlineCSSPropertyWithContext,
};

pub use style_sheet_projection::{
    GetInlineCSSDeclarationWithContext, GetInlineCSSPropertyPriority, GetInlineCSSText,
    SetInlineCSSText,
};

