// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The operations StyleCascade performs on the classes around it, in the
//! resolver state that owns this element's resolution: CSSVariableData and
//! the CSS parser (substitution), CustomProperty and the @property registry,
//! @function / @mixin rules, attr() / env(), ContainerQueryEvaluator,
//! CSSPrimitiveValue / CSSMathFunctionValue conversion, the animation stacks
//! and StyleBuilder::ApplyProperty (custom properties, system colors and
//! fonts, longhand application). Blink reaches these classes through
//! `state_.GetDocument()` / `state_.StyleBuilder()`; here the state holds the
//! document-side owners directly.
// cpp: third_party/blink/renderer/core/css/resolver/style_cascade.cc (callers)
// cpp: third_party/blink/renderer/core/css/resolver/style_builder.cc
#![allow(non_snake_case, dead_code, unused_variables)]

use super::{ComputedStyleHandle, ElementResolveContext, ResolverValue, StyleResolverState};
use crate::cascade_expansion;
use crate::cascade_origin::CascadeOrigin;
use crate::cascade_priority::CascadePriority;
use crate::css_math_expression_node::{CSSMathLengthResolver, CalculationResultCategory, MathError};
use crate::css_math_function_value::ValueRange;
use crate::css_primitive_value::{ConversionToCanonicalUnitsScaleFactor, UnitType};
use crate::css_property_name::CSSPropertyName;
use crate::css_property_value::CSSPropertyValue;
use crate::css_syntax_definition::{CSSSyntaxDefinition, SyntaxValueError};
use crate::css_value::CSSValuePayload;
use crate::css_value_clamping_utils::CSSValueClampingUtils;
use crate::custom_properties::{
    AttributeType, ConsumeAttributeType, CustomProperties, ParseAttributeValue,
    VariableResolutionError,
};
use crate::kleene_value::KleeneValue;
use crate::longhand_dispatch::ResolvePhysical;
use crate::match_result::{
    MatchResult, MatchedProperties, MatchedPropertySet, MixinParameterBindings, TreeScope,
};
use crate::container_query_evaluator::{
    ApplyContainerUnitDependencies, ContainerQuery, ContainerQueryChange,
    ContainerSelector,
};
use crate::css_values::{self, CSSVariableData};
use crate::style_builder;
use crate::properties::css_property::{CSSProperty, Flags};
use crate::style_cascade::active_interpolations::{
    ActiveInterpolations, ActiveInterpolationsMap, InterpolationKind,
};
use crate::style_cascade::apply::{CascadeFallback, DocumentScope};
use crate::style_cascade::cascade_resolver::CascadeResolver;
use crate::style_cascade::{
    FunctionRuleKind, MediaQueryFeatureExpNode, StyleCascade, Variable, VariableMap,
};
use dom::persistent_document::{DOMInputType, DOMNamespace};
use foundation::{AtomicString, String, StringView, WritingDirectionMode, WritingMode};
use style_values::{CSSPropertyID, CSSValueID, EOverflow, EScrollbarWidth};
use foundation::{Length, LengthValueRange};
use layout_style::css::style_color::StyleColor;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_constants::{PseudoId, ScrollbarGutter};
use std::collections::HashSet;
use std::rc::Rc;
use style_model::css_parser_mode::CSSParserMode;
use style_parser::css_parser_context::{CSSParserContext, StrictCSSParserContext};
use style_parser::css_parser_local_context::CSSParserLocalContext;
use style_parser::css_parser_token::CSSParserToken;
use style_parser::css_parser_token_stream::CSSParserTokenStream;
use style_parser::css_property_value_set::CSSPropertyValueSetRuleHandle;
use style_parser::css_tokenizer::CSSTokenizer;
use style_parser::property_parser::{
    ParseCustomProperty, ParseDeclarationList, VariableTokenReplay,
};
use style_sheets::if_condition::IfCondition;
use style_sheets::media_queries::media_query_exp::{MediaQueryExpBounds, MediaQueryOperator};
use style_sheets::media_queries::{MediaValuesCached, MediaValuesCachedData};
use style_sheets::parser::container_query_parser::ContainerSet;
use style_sheets::parser::css_if_parser::CSSIfParser;
use style_sheets::parsed_style_sheet::{StyleRuleFunctionRef, QuerySet};
use style_sheets::style_rule::StyleRuleBase;

type ParserContext = CSSParserContext;
type TokenStream<'a> = CSSParserTokenStream<'a, CSSTokenizer>;

// cpp: html_parser_idioms.cc:174-224. Select's retained `size_` owner uses
// ParseHTMLNonNegativeInteger; only the exact value one changes UsesMenuList
// for a multiple select, but keep the source parser's sign/overflow behavior.
fn ParseHTMLNonNegativeInteger(value: &str) -> Option<u32> {
    let bytes = value.as_bytes();
    let mut offset = 0;
    while bytes
        .get(offset)
        .is_some_and(|byte| matches!(byte, b'\t' | b'\n' | 0x0c | b'\r' | b' '))
    {
        offset += 1;
    }
    let negative = match bytes.get(offset) {
        Some(b'+') => {
            offset += 1;
            false
        }
        Some(b'-') => {
            offset += 1;
            true
        }
        _ => false,
    };
    let mut parsed = 0u32;
    let mut saw_digit = false;
    while let Some(byte @ b'0'..=b'9') = bytes.get(offset) {
        saw_digit = true;
        parsed = parsed
            .checked_mul(10)?
            .checked_add(u32::from(*byte - b'0'))?;
        offset += 1;
    }
    if !saw_digit || (negative && parsed != 0) {
        return None;
    }
    Some(parsed)
}

fn HasNullNamespaceHTMLAttribute(node: &dom::persistent_document::DOMNode, name: &str) -> bool {
    node.AttributesWithoutUpdate()
        .iter()
        .any(|attribute| attribute.namespace_uri.is_empty() && attribute.local_name == name)
}

// cpp: html_select_element.cc:219-234 UpdateUsesMenuList.
fn SelectUsesMenuList(node: &dom::persistent_document::DOMNode) -> bool {
    let multiple = HasNullNamespaceHTMLAttribute(node, "multiple");
    let size = node
        .AttributesWithoutUpdate()
        .iter()
        .find(|attribute| attribute.namespace_uri.is_empty() && attribute.local_name == "size")
        .and_then(|attribute| ParseHTMLNonNegativeInteger(&attribute.value))
        .unwrap_or(0);
    if multiple {
        HasNullNamespaceHTMLAttribute(node, "size") && size == 1
    } else {
        size <= 1
    }
}

// cpp: element.cc:14142-14163 and the HTML element/type overrides of
// SupportsBaseAppearanceInternal at the pinned Chromium revision.
pub fn SupportsBaseAppearance(
    document: &dom::Document,
    element: usize,
    appearance: AppearanceValue,
) -> bool {
    if !matches!(
        appearance,
        AppearanceValue::kBase | AppearanceValue::kBaseSelect
    ) {
        return false;
    }
    let node = document.Node(element);
    if node.Namespace() != DOMNamespace::kHTML {
        return false;
    }

    if let Some((select, dom::persistent_document::DOMSelectUAPartKind::Picker)) =
        document.SelectUAPart(element)
    {
        return document.SelectSupportsBaseAppearance(select, appearance);
    }
    if node.IsHTMLElement("select") {
        return document.SelectSupportsBaseAppearance(element, appearance);
    }
    if node.IsHTMLElement("datalist") {
        return document.DataListSupportsBaseAppearance(element, appearance);
    }

    if appearance != AppearanceValue::kBase || !document.SelectSourceFeatures().appearance_base {
        return false;
    }
    if node.IsHTMLElement("button")
        || node.IsHTMLElement("textarea")
        || node.IsHTMLElement("progress")
    {
        return true;
    }
    document.InputType(element).is_some_and(|input_type| {
        input_type.IsTextFieldInputType()
            || matches!(
                input_type,
                DOMInputType::kButton
                    | DOMInputType::kReset
                    | DOMInputType::kSubmit
                    | DOMInputType::kCheckbox
                    | DOMInputType::kRadio
                    | DOMInputType::kColor
            )
    })
}

// cpp: css_pending_system_font_value.cc:25-32;
// layout_theme_font_provider_default.cc:34-56; each ConvertFont* pending
// branch in style_builder_converter.cc. The family and size come from the
// platform's LayoutThemeFontProvider below.
fn ResolveSystemFontLonghand(
    property: CSSPropertyID,
    system_font: CSSValueID,
    document: &dom::Document,
    settings: &font_engine::system::SystemFontSettings,
) -> Result<Rc<css_values::Value>, ()> {
    {
        use CSSPropertyID::*;
        let value = match property {
            kFontFamily => css_values::list(
                vec![Rc::new(css_values::Value::new(
                    CSSValuePayload::kFontFamilyClass(css_values::CSSFontFamilyValue(
                        foundation::String::from(SystemFontFamily(system_font, settings).as_str()),
                    )),
                ))],
                css_values::ListSeparator::Comma,
            ),
            // Keep a negative result: FontBuilder::SetSize rejects it and
            // therefore preserves the inherited size, as Chromium does.
            kFontSize => css_values::numeric(
                SystemFontSize(system_font, document, settings) as f64,
                UnitType::kPixels,
            ),
            kFontOpticalSizing | kFontKerning => {
                css_values::identifier(CSSValueID::kAuto)
            }
            kFontSizeAdjust => css_values::identifier(CSSValueID::kNone),
            kFontStyle
            | kFontVariantLigatures
            | kFontVariantCaps
            | kFontVariantNumeric
            | kFontVariantEastAsian
            | kFontVariantAlternates
            | kFontVariantPosition
            | kFontVariantEmoji
            | kFontWeight
            | kFontStretch
            | kLineHeight
            | kFontFeatureSettings
            | kFontVariationSettings
            | kFontLanguageOverride => css_values::identifier(CSSValueID::kNormal),
            _ => return Err(()),
        };
        Ok(value)
    }
}

// cpp: layout_theme_font_provider_win.cc:36-40 and _default.cc:52-53. One point is
// 1/72 of an inch.
fn PointsToPixels(points: f32) -> f32 {
    const kPixelsPerInch: f32 = 96.0;
    const kPointsPerInch: f32 = 72.0;
    points / kPointsPerInch * kPixelsPerInch
}

// cpp: layout_theme_font_provider.cc:47-63 and font_size_functions.cc:221-240.
// Medium has scale factor one: zero means the provider's 16px fallback and all
// other out-of-table values are clamped by minimum logical size 1.
fn DefaultGUIFont() -> std::string::String {
    "Arial".to_owned()
}
fn DefaultFontSize(document: &dom::Document) -> f32 {
    let configured_size = document.DefaultFontSize();
    if configured_size == 0.0 {
        16.0
    } else {
        configured_size.max(1.0)
    }
}

// cpp: layout_theme_font_provider_win.cc:43-56. FontCache's system font
// settings are sent by the embedding from the NONCLIENTMETRICS system fonts
// (FontMutation::SystemSettingsChanged) and read back through the font engine.
#[cfg(target_os = "windows")]
fn SystemFontFamily(
    system_font: CSSValueID,
    font_cache: &font_engine::system::SystemFontSettings,
) -> std::string::String {
    match system_font {
        CSSValueID::kSmallCaption => font_cache.SmallCaptionFontFamily().to_owned(),
        CSSValueID::kMenu => font_cache.MenuFontFamily().to_owned(),
        CSSValueID::kStatusBar => font_cache.StatusFontFamily().to_owned(),
        _ => DefaultGUIFont(),
    }
}

// cpp: layout_theme_font_provider_win.cc:59-75
#[cfg(target_os = "windows")]
fn SystemFontSize(
    system_font: CSSValueID,
    document: &dom::Document,
    font_cache: &font_engine::system::SystemFontSettings,
) -> f32 {
    match system_font {
        CSSValueID::kSmallCaption => font_cache.SmallCaptionFontHeight() as f32,
        CSSValueID::kMenu => font_cache.MenuFontHeight() as f32,
        CSSValueID::kStatusBar => font_cache.StatusFontHeight() as f32,
        // Why 2 points smaller? Because that's what Gecko does.
        CSSValueID::kWebkitMiniControl
        | CSSValueID::kWebkitSmallControl
        | CSSValueID::kWebkitControl => DefaultFontSize(document) - PointsToPixels(2.0),
        _ => DefaultFontSize(document),
    }
}

// cpp: layout_theme_font_provider_default.cc:34-56. The default provider does
// not read FontCache's system font settings.
#[cfg(not(target_os = "windows"))]
fn SystemFontFamily(
    _system_font: CSSValueID,
    _font_cache: &font_engine::system::SystemFontSettings,
) -> std::string::String {
    DefaultGUIFont()
}

// cpp: layout_theme_font_provider_default.cc:34-56
#[cfg(not(target_os = "windows"))]
fn SystemFontSize(
    system_font: CSSValueID,
    document: &dom::Document,
    _font_cache: &font_engine::system::SystemFontSettings,
) -> f32 {
    match system_font {
        CSSValueID::kWebkitMiniControl
        | CSSValueID::kWebkitSmallControl
        | CSSValueID::kWebkitControl => DefaultFontSize(document) - PointsToPixels(2.0),
        _ => DefaultFontSize(document),
    }
}

// cpp: css_parsing_utils.cc:10483-10516. This intentionally accepts only a
// calc() block (or a top-level sequence) made from dimension literals and
// binary '+'/'-'. It is the safe-area fast-path predicate, not a CSS math
// evaluator.
fn IsSimpleLengthSumStream<T: style_sheets::parser::css_parser_token_stream::TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
) -> bool {
    use style_sheets::parser::css_parser_token::CSSParserTokenType::*;
    while !stream.AtEnd() {
        match stream.Peek().GetType() {
            kDelimiterToken if matches!(stream.Peek().Delimiter(), 43 | 45) => {
                stream.ConsumeIncludingWhitespace();
            }
            kDimensionToken => {
                stream.ConsumeIncludingWhitespace();
            }
            _ => break,
        }
    }
    stream.AtEnd()
}

fn IsSimpleLengthSum(text: &String) -> bool {
    use style_sheets::parser::{css_parser_token::BlockType, css_parser_token_stream::BlockGuard};
    let mut stream = TokenStream::new(StringView::from(text), 0);
    if stream.Peek().GetBlockType() == BlockType::kBlockStart {
        if stream.Peek().FunctionId() != Some(CSSValueID::kCalc) {
            return false;
        }
        let mut guard = BlockGuard::new(&mut stream);
        guard.ConsumeWhitespace();
        IsSimpleLengthSumStream(&mut guard)
    } else {
        IsSimpleLengthSumStream(&mut stream)
    }
}

// cpp: css_parsing_utils.cc:10443-10481. Walk each nested block while keeping
// the source spelling check for the environment variable name case-sensitive.
fn ContainsSafeAreaInsetBottom<T: style_sheets::parser::css_parser_token_stream::TokenStreamTokenizer>(
    stream: &mut CSSParserTokenStream<'_, T>,
) -> bool {
    use style_sheets::parser::{
        css_parser_token::{BlockType, CSSParserTokenType::kIdentToken},
        css_parser_token_stream::{BlockGuard, RestoringBlockGuard},
    };
    while !stream.AtEnd() {
        if stream.Peek().GetBlockType() == BlockType::kBlockStart {
            if stream.Peek().FunctionId() == Some(CSSValueID::kEnv) {
                let found = {
                    let mut guard = RestoringBlockGuard::new(stream);
                    guard.ConsumeWhitespace();
                    guard.Peek().GetType() == kIdentToken
                        && guard.Peek().Value().ToString() == String::from("safe-area-inset-bottom")
                };
                if found {
                    return true;
                }
            }
            let mut guard = BlockGuard::new(stream);
            if ContainsSafeAreaInsetBottom(&mut guard) {
                return true;
            }
            continue;
        }
        stream.Consume();
    }
    false
}

impl<'a> StyleResolverState<'a> {
    // CSSToLengthConversionData::ViewportSize(LayoutView) observes the root
    // style's retained unconditional scrollbar size for descendant style
    // resolution. The root cascade itself starts from the raw viewport and
    // performs the source-defined subtraction in ApplyViewportUnitAffecting.
    pub(crate) fn LengthConversionMedia(&self) -> MediaValuesCachedData {
        let mut media = self.media.clone();
        if !self.is_document_element.get() {
            if let Some(root) = self.document_element_style.get() {
                let scrollbars = Self::style(root).UnconditionalScrollbarSize();
                let width = f64::from(scrollbars.width());
                let height = f64::from(scrollbars.height());
                media.viewport_width -= width;
                media.viewport_height -= height;
                media.large_viewport_width -= width;
                media.large_viewport_height -= height;
                media.small_viewport_width -= width;
                media.small_viewport_height -= height;
                media.dynamic_viewport_width -= width;
                media.dynamic_viewport_height -= height;
            }
        }
        media
    }
    pub(crate) fn style(handle: &ComputedStyleHandle) -> &ComputedStyle {
        unsafe { &*handle.Get() }
    }
    pub(crate) fn unsupported(&self, operation: &'static str) {
        let fallback = CascadeFallback::UnsupportedFeature(operation);
        let mut fallbacks = self.fallback.borrow_mut();
        if !fallbacks.contains(&fallback) {
            fallbacks.push(fallback);
        }
    }
    pub(crate) fn unset(&self) -> Rc<ResolverValue> {
        css_values::wide(CSSValueID::kUnset)
            .expect("unset is a concrete production CSSValue")
    }
    pub fn take_fallbacks(&self) -> Vec<CascadeFallback> {
        std::mem::take(&mut *self.fallback.borrow_mut())
    }

    pub fn take_custom_properties(&self) -> Rc<CustomProperties> {
        Rc::new(std::mem::take(&mut *self.custom_properties.borrow_mut()))
    }

    pub fn take_referenced_custom_properties(&self) -> HashSet<std::string::String> {
        std::mem::take(&mut *self.referenced_custom_properties.borrow_mut())
    }

    pub fn take_local_custom_properties(&self) -> HashSet<std::string::String> {
        std::mem::take(&mut *self.local_custom_properties.borrow_mut())
    }

    pub(crate) fn DefaultCustomProperties(
        &self,
        parent: Option<&CustomProperties>,
        font_size: f32,
    ) -> CustomProperties {
        if let Some(inherited) =
            CustomProperties::InheritedWithoutRegistrations(parent, self.property_registry)
        {
            return inherited;
        }
        let length = |number, unit| {
            style_builder::Pixels(
                CSSPropertyID::kVariable,
                number,
                unit,
                font_size,
                self.root_font_size,
                &self.media,
            )
            .map_err(|_| {
                VariableResolutionError::Unsupported("registered property length conversion")
            })
        };
        CustomProperties::ComputeWithRegistry(
            parent,
            std::iter::empty::<&css_values::PropertyValue>(),
            self.substitution_context,
            self.property_registry,
            &length,
        )
    }

    pub(crate) fn CopyCustomPropertyFrom(&self, name: &str, source: Option<&CustomProperties>) {
        let mut custom = self.custom_properties.borrow_mut();
        match source.and_then(|source| source.values.get(name)).cloned() {
            Some(value) => {
                custom.SetData(name.to_owned(), value);
            }
            None => {
                custom.RemoveData(name);
            }
        }
        match source
            .and_then(|source| source.registered_values.get(name))
            .cloned()
        {
            Some(value) => {
                custom.SetRegistered(name.to_owned(), value);
            }
            None => {
                custom.RemoveRegistered(name);
            }
        }
    }

    // cpp: StyleBuilder::ApplyPhysicalProperty(CustomProperty). Chromium
    // writes custom-property data into ComputedStyleBuilder. This port keeps
    // the same data in a side table, but the write still occurs at the exact
    // translated StyleCascade callback so recursive var() lookup observes it.
    pub(crate) fn ApplyCustomProperty(
        &self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        state: &StyleResolverState<'_>,
        value: &ResolverValue,
    ) {
        let name = name.ToAtomicString().Utf8();
        state.StyleBuilderMut().SetHasVariableDeclaration();
        let font_size = state.StyleBuilder().GetFontDescription().ComputedSize();
        if value.IsInitialValue() {
            self.local_custom_properties
                .borrow_mut()
                .insert(name.clone());
            let initial = self.DefaultCustomProperties(None, font_size);
            self.CopyCustomPropertyFrom(&name, Some(&initial));
            return;
        }
        if value.IsInheritedValue() || value.IsUnsetValue() && property.IsInherited() {
            self.CopyCustomPropertyFrom(&name, self.parent_custom_properties);
            return;
        }
        if value.IsUnsetValue() {
            self.local_custom_properties
                .borrow_mut()
                .insert(name.clone());
            let initial = self.DefaultCustomProperties(None, font_size);
            self.CopyCustomPropertyFrom(&name, Some(&initial));
            return;
        }
        if value.IsCyclicVariableValue() || value.IsInvalidVariableValue() {
            if self
                .property_registry
                .and_then(|registry| registry.Registration(&name))
                .is_none()
            {
                self.local_custom_properties
                    .borrow_mut()
                    .insert(name.clone());
                self.custom_properties.borrow_mut().SetData(
                    name,
                    if value.IsCyclicVariableValue() {
                        crate::custom_properties::ComputedVariableValue::Cyclic
                    } else {
                        crate::custom_properties::ComputedVariableValue::Invalid
                    },
                );
            }
            return;
        }
        let CSSValuePayload::kUnparsedDeclarationClass(unparsed) = value.Payload() else {
            self.unsupported("custom-property-application-value");
            return;
        };
        let data = unparsed.data.clone();
        self.local_custom_properties
            .borrow_mut()
            .insert(name.clone());
        let Some(registration) = self
            .property_registry
            .and_then(|registry| registry.Registration(&name))
        else {
            // The data and registered maps are independent; clearing the
            // registered value first lets the data map take the owned name.
            let mut custom = self.custom_properties.borrow_mut();
            custom.RemoveRegistered(&name);
            custom.SetData(name, crate::custom_properties::ComputedVariableValue::Data(data));
            return;
        };
        let typed = match registration.Syntax().ParseTokens(&data) {
            Ok(value) => value,
            Err(crate::css_syntax_definition::SyntaxValueError::Invalid) => return,
            Err(crate::css_syntax_definition::SyntaxValueError::Unsupported(_)) => {
                self.unsupported("registered-property-syntax-consumer");
                return;
            }
        };
        let length = |number, unit| {
            style_builder::Pixels(
                CSSPropertyID::kVariable,
                number,
                unit,
                font_size,
                self.root_font_size,
                &self.media,
            )
            .map_err(|_| {
                VariableResolutionError::Unsupported("registered property length conversion")
            })
        };
        let typed = match crate::custom_properties::ComputeRegisteredValue(&typed, &length) {
            Ok(value) => value,
            Err(VariableResolutionError::Invalid | VariableResolutionError::Cyclic) => return,
            Err(VariableResolutionError::TooLarge) => return,
            Err(VariableResolutionError::Unsupported(operation)) => {
                self.unsupported(operation);
                return;
            }
        };
        let data = crate::custom_properties::RegisteredVariableData(&typed, &data);
        let mut custom = self.custom_properties.borrow_mut();
        custom.SetRegistered(name.clone(), typed);
        custom.SetData(
            name,
            crate::custom_properties::ComputedVariableValue::Data(data),
        );
    }

    // cpp: style_cascade.cc:897-934. Chromium's interpolation object carries
    // its PropertyHandle into CSSInterpolationEnvironment. The production
    // adapter retains the same handle beside the parser-owned sampled value,
    // resolves substitutions through this StyleCascade, then writes the
    // physical property through the canonical computed style style builder.
    pub(crate) fn ApplySampledInterpolation(
        &self,
        interpolations: &ActiveInterpolations,
        mut value: Rc<css_values::Value>,
        origin: CascadeOrigin,
        state: &StyleResolverState<'_>,
        cascade: &mut StyleCascade<'_, '_>,
        resolver: &mut CascadeResolver,
    ) {
        let name = &interpolations.property;
        if name.IsCustomProperty() {
            // cpp: css_default_interpolation_type.cc:58-76 and
            // custom_property.cc:107-207.  A sampled custom property is
            // animation-tainted before it is resolved and installed in the
            // current ComputedStyleBuilder.  This port keeps that builder data
            // in the per-cascade CustomProperties side table, so clone only
            // the sampled token owner and publish it through the same
            // ApplyCustomProperty callback used by ordinary declarations.
            //
            // This callback is intentionally re-entrant.  While resolving a
            // longhand containing var(--x), ResolveVarInto calls
            // LookupAndApply(--x); if animation/transition priority wins,
            // StyleCascade reaches this callback before it asks
            // BuilderVariableData for --x.  The dependent longhand therefore
            // observes the sampled value during this same Apply operation.
            if let CSSValuePayload::kUnparsedDeclarationClass(unparsed) = value.Payload() {
                let mut data = (*unparsed.data).clone();
                data.is_animation_tainted = true;
                value = css_values::unparsed_with_context(
                    data,
                    unparsed.mode,
                    unparsed.base_url.clone(),
                    unparsed.resource_fetch_restriction,
                );
            }
        }
        let Some(value) = cascade.Resolve(name, value, None, None, origin, resolver) else {
            self.unsupported("cyclic-interpolation-value");
            return;
        };
        if name.IsCustomProperty() {
            let property = self.CustomPropertyMetadata(name.ToAtomicString());
            self.ApplyCustomProperty(name, &property, state, &value);
            return;
        }
        let logical = *CSSProperty::Get(name.Id());
        let property = if logical.IsSurrogate() {
            self.SurrogateFor(&logical, state.StyleBuilder().GetWritingDirection())
        } else {
            logical
        };
        let physical_name = property.GetCSSPropertyName();
        self.ApplyPhysicalProperty(&physical_name, &property, state, &value);
    }

    pub(crate) fn numeric_variable_data(text: &String) -> Option<Rc<CSSVariableData>> {
        let property = ParseCustomProperty(
            "--rechrom-numeric-coercion",
            text,
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .ok()?;
        let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload() else {
            return None;
        };
        Some(value.data.clone())
    }

    pub(crate) fn math_length_resolver<'s>(
        &'s self,
        state: &StyleResolverState<'_>,
        media: &'s MediaValuesCachedData,
    ) -> impl CSSMathLengthResolver + 's {
        let font = state.StyleBuilder().GetFontDescription().ComputedSize();
        // cpp: style_cascade.cc:2701-2702 uses Unzoomed(). The source length
        // is therefore reconstructed at zoom 1 before it is converted back to
        // a CSS primitive value.
        style_builder::MathLengthResolver(
            CSSPropertyID::kInvalid,
            font,
            self.root_font_size,
            1.0,
            media,
            Some(style_builder::CurrentComputedLineHeight(
                &state.StyleBuilder(),
            )),
            self.document_element_style.get().map(|style| {
                let style = Self::style(style);
                style.ComputedLineHeight() / style.EffectiveZoom()
            }),
        )
    }

    pub(crate) fn primitive_math_value<'v>(
        value: &'v ResolverValue,
    ) -> Option<&'v crate::css_math_function_value::CSSMathFunctionValue> {
        match value.Payload() {
            CSSValuePayload::kMathFunctionClass(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn primitive_literal<'v>(
        value: &'v ResolverValue,
    ) -> Option<&'v crate::css_numeric_literal_value::CSSNumericLiteralValue> {
        match value.Payload() {
            CSSValuePayload::kNumericLiteralClass(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn viewport_length_flags(value: &ResolverValue) -> u32 {
        let uses_any = |units: &[UnitType]| {
            Self::primitive_literal(value).is_some_and(|value| units.contains(&value.GetType()))
                || Self::primitive_math_value(value)
                    .is_some_and(|value| units.iter().any(|&unit| value.expression.UsesUnit(unit)))
        };
        let mut flags = 0;
        if uses_any(&[
            UnitType::kViewportWidth,
            UnitType::kViewportHeight,
            UnitType::kViewportInlineSize,
            UnitType::kViewportBlockSize,
            UnitType::kViewportMin,
            UnitType::kViewportMax,
        ]) {
            flags |= 1 << 3;
        }
        if uses_any(&[
            UnitType::kSmallViewportWidth,
            UnitType::kSmallViewportHeight,
            UnitType::kSmallViewportInlineSize,
            UnitType::kSmallViewportBlockSize,
            UnitType::kSmallViewportMin,
            UnitType::kSmallViewportMax,
            UnitType::kLargeViewportWidth,
            UnitType::kLargeViewportHeight,
            UnitType::kLargeViewportInlineSize,
            UnitType::kLargeViewportBlockSize,
            UnitType::kLargeViewportMin,
            UnitType::kLargeViewportMax,
        ]) {
            flags |= 1 << 4;
        }
        if uses_any(&[
            UnitType::kDynamicViewportWidth,
            UnitType::kDynamicViewportHeight,
            UnitType::kDynamicViewportInlineSize,
            UnitType::kDynamicViewportBlockSize,
            UnitType::kDynamicViewportMin,
            UnitType::kDynamicViewportMax,
        ]) {
            flags |= 1 << 5;
        }
        if uses_any(&[
            UnitType::kContainerWidth,
            UnitType::kContainerHeight,
            UnitType::kContainerInlineSize,
            UnitType::kContainerBlockSize,
            UnitType::kContainerMin,
            UnitType::kContainerMax,
        ]) {
            flags |= 1 << 6;
        }
        if uses_any(&[
            UnitType::kViewportInlineSize,
            UnitType::kViewportBlockSize,
            UnitType::kSmallViewportInlineSize,
            UnitType::kSmallViewportBlockSize,
            UnitType::kLargeViewportInlineSize,
            UnitType::kLargeViewportBlockSize,
            UnitType::kDynamicViewportInlineSize,
            UnitType::kDynamicViewportBlockSize,
            UnitType::kContainerInlineSize,
            UnitType::kContainerBlockSize,
        ]) {
            flags |= 1 << 8;
        }
        flags
    }

    pub(crate) fn compute_primitive(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
        operation: &'static str,
    ) -> f64 {
        let result = if let Some(value) = Self::primitive_literal(value) {
            Some(value.DoubleValue() * ConversionToCanonicalUnitsScaleFactor(value.GetType()))
        } else if let Some(value) = Self::primitive_math_value(value) {
            let media = state.CssToLengthConversionData().media.clone();
            let mut resolver = self.math_length_resolver(state, &media);
            value.ComputeValue(&mut resolver, None).ok()
        } else {
            None
        };
        result
            .map(CSSValueClampingUtils::ClampDouble)
            .unwrap_or_else(|| {
                self.unsupported(operation);
                0.0
            })
    }

    pub(crate) fn compute_ident_component(value: &ResolverValue) -> Option<std::string::String> {
        match value.Payload() {
            CSSValuePayload::kCustomIdentClass(value) => {
                if value.property == CSSPropertyID::kInvalid {
                    Some(value.name.Utf8())
                } else {
                    Some(crate::css_property_names::GetPropertyName(value.property).to_owned())
                }
            }
            CSSValuePayload::kStringClass(value) => Some(value.0.Utf8()),
            CSSValuePayload::kNumericLiteralClass(value) => {
                Some(format!("{}", value.DoubleValue()))
            }
            CSSValuePayload::kFunctionClass(value) if value.function_id == CSSValueID::kIdent => {
                let mut result = std::string::String::new();
                for item in &value.arguments.values {
                    result.push_str(&Self::compute_ident_component(item)?);
                }
                Some(result)
            }
            _ => None,
        }
    }
}
impl<'a> StyleResolverState<'a> {
    pub(crate) fn VariableText(&self, data: &CSSVariableData) -> String {
        data.Serialize()
    }
    pub(crate) fn VariableFeatures(&self, data: &CSSVariableData) -> u32 {
        data.features as u32
    }
    pub(crate) fn VariableNeedsResolution(&self, data: &CSSVariableData) -> bool {
        data.NeedsVariableResolution()
    }
    pub(crate) fn VariableAnimationTainted(&self, data: &CSSVariableData) -> bool {
        data.is_animation_tainted
    }
    pub(crate) fn VariableAttrTainted(&self, data: &CSSVariableData) -> bool {
        data.is_attr_tainted
    }
    pub(crate) fn ExtractVariableFeatures(&self, token: &CSSParserToken) -> u32 {
        CSSVariableData::ExtractFeatures(token) as u32
    }
    pub(crate) fn NewVariableData(
        &self,
        text: String,
        animation_tainted: bool,
        attr_tainted: bool,
        features: u32,
    ) -> Variable {
        if let Ok(property) = ParseCustomProperty(
            "--rechrom-cascade-value",
            &text,
            false,
            CSSParserMode::kHTMLStandardMode,
        ) {
            if let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload() {
                let mut data = (*value.data).clone();
                data.features = features as u8;
                data.is_animation_tainted = animation_tainted;
                data.is_attr_tainted = attr_tainted;
                return Rc::new(data);
            }
        }
        self.unsupported("variable-data-tokenization");
        Rc::new(CSSVariableData {
            tokens: Vec::new(),
            original_text: text,
            features: features as u8,
            is_animation_tainted: animation_tainted,
            is_attr_tainted: attr_tainted,
        })
    }
    pub(crate) fn StripTrailingWhitespaceAndComments(&self, text: StringView) -> StringView {
        text
    }
    pub(crate) fn UnparsedData(&self, value: &ResolverValue) -> Variable {
        match value.Payload() {
            CSSValuePayload::kUnparsedDeclarationClass(v) => v.data.clone(),
            _ => {
                self.unsupported("unparsed-data-type");
                Rc::new(CSSVariableData {
                    tokens: Vec::new(),
                    original_text: String::default(),
                    features: 0,
                    is_animation_tainted: false,
                    is_attr_tainted: false,
                })
            }
        }
    }
    pub(crate) fn UnparsedParserContext(
        &self,
        value: &ResolverValue,
    ) -> Option<Rc<ParserContext>> {
        match value.Payload() {
            CSSValuePayload::kUnparsedDeclarationClass(v) => Some(Rc::new(CSSParserContext::new(
                v.base_url.clone(),
                true,
                None,
                v.mode,
                style_parser::execution_context::Referrer::Empty(),
                false,
                style_parser::css_parser_context::SecureContextMode::kInsecureContext,
                None,
                None,
                v.resource_fetch_restriction,
            ))),
            _ => None,
        }
    }
    pub(crate) fn StrictParserContext(&self) -> Rc<ParserContext> {
        StrictCSSParserContext(
            style_parser::css_parser_context::SecureContextMode::kInsecureContext,
        )
    }
    pub(crate) fn PendingShorthand(
        &self,
        value: &ResolverValue,
    ) -> (CSSPropertyID, Rc<ResolverValue>) {
        match value.Payload() {
            CSSValuePayload::kPendingSubstitutionValueClass(v) => (v.shorthand, v.value.clone()),
            _ => {
                self.unsupported("pending-shorthand-type");
                (CSSPropertyID::kAll, self.unset())
            }
        }
    }
    pub(crate) fn NewUnparsedValue(
        &self,
        data: Variable,
        context: Option<Rc<ParserContext>>,
    ) -> Rc<ResolverValue> {
        let mode = context
            .as_ref()
            .map(|context| context.Mode())
            .unwrap_or(CSSParserMode::kHTMLStandardMode);
        Rc::new(ResolverValue::new(
            CSSValuePayload::kUnparsedDeclarationClass(
                css_values::CSSUnparsedDeclarationValue {
                    data,
                    mode,
                    base_url: context
                        .as_ref()
                        .map(|context| context.BaseURL().clone())
                        .unwrap_or(css_values::KURL::Null),
                    resource_fetch_restriction: context.as_ref().map_or(
                        style_model::css_resource_fetch_restriction::ResourceFetchRestriction::kNone,
                        |c| c.ResourceFetchRestriction(),
                    ),
                },
            ),
        ))
    }
    pub(crate) fn NewCyclicVariableValue(&self) -> Rc<ResolverValue> {
        self.unset()
    }
    pub(crate) fn NewInvalidVariableValue(&self) -> Rc<ResolverValue> {
        self.unset()
    }
    pub(crate) fn ConsumeCSSWideKeyword(
        &self,
        stream: &mut TokenStream<'_>,
        context: &ParserContext,
    ) -> Option<Rc<ResolverValue>> {
        // cpp: css_parsing_utils::ConsumeCSSWideKeyword reads the ident token
        // in place; compare the remaining text's code units directly instead
        // of copying it to a String, trimming and lowercasing a second copy
        // for every substituted value.
        let text = stream.RemainingText();
        let units = text.Span16();
        let is_space =
            |unit: &u16| char::from_u32(u32::from(*unit)).is_some_and(char::is_whitespace);
        let start = units.iter().position(|unit| !is_space(unit)).unwrap_or(units.len());
        let end = units
            .iter()
            .rposition(|unit| !is_space(unit))
            .map_or(start, |index| index + 1);
        let trimmed = &units[start..end];
        let is = |keyword: &str| {
            trimmed.len() == keyword.len()
                && trimmed
                    .iter()
                    .zip(keyword.bytes())
                    .all(|(unit, byte)| *unit < 0x80 && (*unit as u8).to_ascii_lowercase() == byte)
        };
        let keyword = if is("inherit") {
            CSSValueID::kInherit
        } else if is("initial") {
            CSSValueID::kInitial
        } else if is("unset") {
            CSSValueID::kUnset
        } else if is("revert") {
            CSSValueID::kRevert
        } else if is("revert-layer") {
            CSSValueID::kRevertLayer
        } else if is("revert-rule") {
            CSSValueID::kRevertRule
        } else {
            return None;
        };
        css_values::wide(keyword)
    }
    pub(crate) fn ParseSingleValue(
        &self,
        id: CSSPropertyID,
        stream: &mut TokenStream<'_>,
        context: &ParserContext,
    ) -> Option<Rc<ResolverValue>> {
        style_sheets::parser::property_parser::ParsePropertyWithContext(
            id,
            &stream.RemainingText().ToString(),
            false,
            context,
        )
        .ok()?
        .into_iter()
        .find(|property| property.PropertyID() == id)
        .map(|property| property.ValueRef())
    }
    pub(crate) fn ParseShorthand(
        &self,
        id: CSSPropertyID,
        stream: &mut TokenStream<'_>,
        context: Option<&ParserContext>,
    ) -> Option<Vec<(CSSPropertyID, Rc<ResolverValue>)>> {
        let strict;
        let context = if let Some(context) = context {
            context
        } else {
            strict = StrictCSSParserContext(
                style_parser::css_parser_context::SecureContextMode::kInsecureContext,
            );
            strict.as_ref()
        };
        style_sheets::parser::property_parser::ParsePropertyWithContext(
            id,
            &stream.RemainingText().ToString(),
            false,
            context,
        )
        .ok()
        .map(|properties| {
            properties
                .into_iter()
                .map(|property| (property.PropertyID(), property.ValueRef()))
                .collect()
        })
    }
    pub(crate) fn PropertyCycleNode(&self, name: &CSSPropertyName) -> CSSPropertyName {
        name.clone()
    }
    pub(crate) fn FunctionCycleNode(&self, function: &StyleRuleFunctionRef) -> CSSPropertyName {
        CSSPropertyName::new(CSSPropertyID::kAll)
    }
    pub(crate) fn LocalCycleNode(
        &self,
        name: &AtomicString,
        function: Option<&StyleRuleFunctionRef>,
    ) -> CSSPropertyName {
        CSSPropertyName::custom(name.clone())
    }
    // cpp: PropertyRegistry::Registration(const AtomicString&)
    // (property_registry.cc). A document without @property / registerProperty
    // answers without touching the name; otherwise the lookup reads the
    // atom's text in place (WithUtf8Name).
    pub(crate) fn PropertyRegistrationSyntax(
        &self,
        name: &AtomicString,
    ) -> Option<Rc<CSSSyntaxDefinition>> {
        let registry = self.property_registry.filter(|registry| !registry.IsEmpty())?;
        WithUtf8Name(name, |name| {
            registry
                .Registration(name)
                .map(|registration| Rc::new(registration.Syntax().clone()))
        })
    }
    pub(crate) fn SyntaxIsUniversal(&self, syntax: &CSSSyntaxDefinition) -> bool {
        syntax.IsUniversal()
    }
    pub(crate) fn SyntaxParse(
        &self,
        syntax: &CSSSyntaxDefinition,
        text: String,
        context: &ParserContext,
        local: &mut CSSParserLocalContext,
        animation_tainted: bool,
    ) -> Option<Rc<ResolverValue>> {
        let source = String::from(format!("--registered:{}", text.Utf8()).as_str());
        let parsed = ParseDeclarationList(&source, context.Mode());
        let data = parsed.properties.into_iter().find_map(|property| {
            let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload()
            else {
                return None;
            };
            Some(value.data.clone())
        })?;
        syntax.ParseTokens(&data).ok()
    }
    pub(crate) fn ConvertRegisteredPropertyValue(
        &self,
        state: &StyleResolverState<'_>,
        value: Rc<ResolverValue>,
        context: &ParserContext,
    ) -> Rc<ResolverValue> {
        value
    }
    pub(crate) fn ConvertRegisteredPropertyVariableData(
        &self,
        value: &ResolverValue,
        animation_tainted: bool,
        attr_tainted: bool,
    ) -> Variable {
        let original = match value.Payload() {
            CSSValuePayload::kUnparsedDeclarationClass(v) => v.data.clone(),
            _ => {
                let source =
                    String::from(format!("--registered:{}", value.CssText().Utf8()).as_str());
                ParseDeclarationList(&source, CSSParserMode::kHTMLStandardMode)
                    .properties
                    .into_iter()
                    .find_map(|property| {
                        let CSSValuePayload::kUnparsedDeclarationClass(value) =
                            property.Value().Payload()
                        else {
                            return None;
                        };
                        Some(value.data.clone())
                    })
                    .unwrap_or_else(|| {
                        Rc::new(CSSVariableData {
                            tokens: Vec::new(),
                            original_text: value.CssText(),
                            features: 0,
                            is_animation_tainted: animation_tainted,
                            is_attr_tainted: attr_tainted,
                        })
                    })
            }
        };
        crate::custom_properties::RegisteredVariableData(value, &original)
    }
    pub(crate) fn BuilderVariableData(
        &self,
        state: &StyleResolverState<'_>,
        name: &AtomicString,
        inherited: bool,
    ) -> Option<Variable> {
        WithUtf8Name(name, |name| self.custom_properties.borrow().Get(name).cloned())
    }
    pub(crate) fn BuilderInitialData(
        &self,
        state: &StyleResolverState<'_>,
    ) -> Option<Rc<()>> {
        self.property_registry.map(|_| Rc::new(()))
    }
    pub(crate) fn InitialDataVariableData(
        &self,
        initial: &(),
        name: &AtomicString,
    ) -> Option<Variable> {
        let registry = self.property_registry.filter(|registry| !registry.IsEmpty())?;
        WithUtf8Name(name, |name| {
            registry
                .Registration(name)
                .and_then(|registration| {
                    registration
                        .Initial()
                        .zip(registration.initial_data.as_ref())
                })
                .map(|(value, data)| crate::custom_properties::RegisteredVariableData(value, data))
        })
    }
    pub(crate) fn ParentSetChildHasExplicitInheritance(&self, state: &StyleResolverState<'_>) {
        ()
    }
    pub(crate) fn ParentVariableData(
        &self,
        state: &StyleResolverState<'_>,
        name: &AtomicString,
    ) -> Option<Variable> {
        let custom = self.parent_custom_properties?;
        WithUtf8Name(name, |name| custom.Get(name).cloned())
    }
    pub(crate) fn MarkVariableReferenced(&self, name: &AtomicString) {
        // Only a first reference stores an owned name.
        let mut referenced = self.referenced_custom_properties.borrow_mut();
        if !WithUtf8Name(name, |name| referenced.contains(name)) {
            referenced.insert(name.Utf8());
        }
    }
    pub(crate) fn MarkPropertyRegistryReferenced(&self, name: &AtomicString) {
        if let Some(registry) = self.property_registry.filter(|registry| !registry.IsEmpty()) {
            WithUtf8Name(name, |name| registry.MarkReferenced(name));
        }
    }
    // cpp: style_cascade.cc:270-280 (IsVariableNameOnly's CSSVariableParser::
    // IsValidVariableName): a "--" prefix, read from the view in place.
    pub(crate) fn IsValidVariableName(&self, name: StringView) -> bool {
        name.Span16().starts_with(&[b'-' as u16, b'-' as u16])
    }
    pub(crate) fn ConsumeIdentFunction(
        &self,
        stream: &mut TokenStream<'_>,
        context: &ParserContext,
    ) -> Rc<ResolverValue> {
        use style_sheets::parser::{
            css_parser_token::{CSSParserTokenType::*, NumericValueType},
            css_parser_token_stream::RestoringBlockGuard,
        };
        if stream.Peek().FunctionId() != Some(CSSValueID::kIdent) {
            return self.unset();
        }
        let mut guard = RestoringBlockGuard::new(stream);
        guard.ConsumeWhitespace();
        let mut values = Vec::new();
        while !guard.AtEnd() {
            let token = guard.Peek().clone();
            let value = if token.GetType() == kIdentToken
                && css_values::wide(token.Id()).is_none()
                && token.Id() != CSSValueID::kDefault
            {
                guard.ConsumeIncludingWhitespace();
                Some(css_values::custom_ident(
                    &token.Value().ToString(),
                    CSSPropertyID::kInvalid,
                ))
            } else if token.GetType() == kStringToken {
                guard.ConsumeIncludingWhitespace();
                Some(css_values::string(token.Value().ToString()))
            } else if token.GetType() == kNumberToken
                && token.GetNumericValueType() == NumericValueType::kIntegerValueType
            {
                guard.ConsumeIncludingWhitespace();
                Some(css_values::numeric(
                    token.NumericValue(),
                    UnitType::kInteger,
                ))
            } else if token.FunctionId() == Some(CSSValueID::kIdent) {
                let nested = self.ConsumeIdentFunction(&mut guard, context);
                matches!(
                    nested.Payload(),
                    CSSValuePayload::kFunctionClass(value)
                        if value.function_id == CSSValueID::kIdent
                )
                .then_some(nested)
            } else {
                None
            };
            let Some(value) = value else {
                return self.unset();
            };
            values.push(value);
        }
        if values.is_empty() || !guard.Release() {
            return self.unset();
        }
        drop(guard);
        stream.ConsumeWhitespace();
        Rc::new(ResolverValue::new(CSSValuePayload::kFunctionClass(
            css_values::CSSFunctionValue {
                function_id: CSSValueID::kIdent,
                arguments: css_values::CSSValueList::new(
                    values,
                    css_values::ListSeparator::Space,
                ),
            },
        )))
    }
    pub(crate) fn ComputeIdent(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> AtomicString {
        Self::compute_ident_component(value)
            .map(|value| AtomicString::from_str(&value))
            .unwrap_or_default()
    }
    pub(crate) fn CSSFunctionsEnabled(&self) -> bool {
        self.function_registry.is_some()
    }
    pub(crate) fn FlipRevertPropertyID(&self, value: &ResolverValue) -> CSSPropertyID {
        CSSPropertyID::kAll
    }
    pub(crate) fn FlipRevertedValue(
        &self,
        from: CSSPropertyID,
        value: Rc<ResolverValue>,
        flip: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> Rc<ResolverValue> {
        value
    }
    pub(crate) fn EnterAnchorScope(
        &self,
        property: CSSPropertyID,
        state: &StyleResolverState<'_>,
    ) -> () {
        ()
    }
    pub(crate) fn MathHasInvalidAnchorFunctions(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> bool {
        false
    }
    pub(crate) fn LeaveAnchorScope(&self, scope: ()) {
        ()
    }
    pub(crate) fn MixinParent(
        &self,
        bindings: &MixinParameterBindings,
    ) -> Option<Rc<MixinParameterBindings>> {
        bindings.Parent()
    }
    pub(crate) fn MixinParameters(
        &self,
        bindings: &MixinParameterBindings,
    ) -> Vec<(
        AtomicString,
        Option<Variable>,
        Option<Variable>,
        Rc<CSSSyntaxDefinition>,
    )> {
        bindings
            .Bindings()
            .iter()
            .map(|(name, binding)| {
                (
                    AtomicString::from_utf16(name.Span16().unwrap_or_default()),
                    binding.argument.clone(),
                    binding.default_value.clone(),
                    Rc::new(binding.syntax.clone()),
                )
            })
            .collect()
    }
    pub(crate) fn MixinBaseLocals(&self, bindings: &MixinParameterBindings) -> VariableMap {
        bindings
            .BaseLocals()
            .iter()
            .map(|(name, value)| {
                (
                    AtomicString::from_utf16(name.Span16().unwrap_or_default()),
                    Some(value.clone()),
                )
            })
            .collect()
    }
    pub(crate) fn MixinConditionalLocals(
        &self,
        bindings: &MixinParameterBindings,
    ) -> Vec<(
        AtomicString,
        Vec<(Rc<ContainerSet>, Variable)>,
    )> {
        bindings
            .ConditionalLocals()
            .iter()
            .map(|(name, candidates)| {
                (
                    AtomicString::from_utf16(name.Span16().unwrap_or_default()),
                    candidates
                        .iter()
                        .map(|candidate| {
                            (candidate.container_queries.clone(), candidate.data.clone())
                        })
                        .collect(),
                )
            })
            .collect()
    }
    pub(crate) fn FindFunctionAcrossScopes(
        &self,
        name: &AtomicString,
        scope: Option<&dyn TreeScope>,
    ) -> Option<(Rc<StyleRuleFunctionRef>, Rc<dyn TreeScope>)> {
        let Some(registry) = self.function_registry else {
            self.unsupported("css-function-owner");
            return None;
        };
        registry.FunctionForName(name).map(|function| {
            (
                Rc::new(function),
                Rc::new(DocumentScope) as Rc<dyn TreeScope>,
            )
        })
    }
    pub(crate) fn FunctionName(&self, function: &StyleRuleFunctionRef) -> AtomicString {
        function.Name().clone()
    }
    pub(crate) fn FunctionParameters(
        &self,
        function: &StyleRuleFunctionRef,
    ) -> Vec<(AtomicString, Rc<CSSSyntaxDefinition>, Option<Variable>)> {
        function
            .GetParameters()
            .iter()
            .map(|parameter| {
                (
                    AtomicString::from_utf16(parameter.name.Span16().unwrap_or_default()),
                    Rc::new(parameter.r#type.clone()),
                    parameter.default_value.clone(),
                )
            })
            .collect()
    }
    pub(crate) fn FunctionReturnType(&self, function: &StyleRuleFunctionRef) -> Rc<CSSSyntaxDefinition> {
        Rc::new(function.GetReturnType().clone())
    }
    pub(crate) fn ConsumeFunctionArguments(
        &self,
        stream: &mut TokenStream<'_>,
        parameter_count: usize,
    ) -> Vec<String> {
        use style_sheets::parser::{
            css_parser_token::CSSParserTokenType::{kCommaToken, kLeftBraceToken},
            css_parser_token_stream::BlockGuard,
        };
        let mut arguments = Vec::new();
        while arguments.len() < parameter_count {
            stream.ConsumeWhitespace();
            if stream.AtEnd() || (!arguments.is_empty() && stream.Peek().GetType() != kCommaToken) {
                break;
            }
            if stream.Peek().GetType() == kCommaToken {
                stream.ConsumeIncludingWhitespace();
            }
            let argument = if stream.Peek().GetType() == kLeftBraceToken {
                let mut guard = BlockGuard::new(stream);
                guard.ConsumeWhitespace();
                let start = guard.LookAheadOffset();
                guard.SkipUntilPeekedTypeIs(&[]);
                let end = guard.LookAheadOffset();
                guard.StringRangeAt(start, end - start).ToString()
            } else {
                let start = stream.LookAheadOffset();
                stream.SkipUntilPeekedTypeIs(&[kCommaToken]);
                let end = stream.LookAheadOffset();
                stream.StringRangeAt(start, end - start).ToString()
            };
            if argument.empty() {
                break;
            }
            arguments.push(argument);
        }
        arguments
    }
    pub(crate) fn FunctionAsGroup(&self, function: &StyleRuleFunctionRef) -> Rc<Vec<Rc<StyleRuleBase>>> {
        Rc::new(function.ChildRules().clone())
    }
    pub(crate) fn RuleChildren(&self, group: &Vec<Rc<StyleRuleBase>>) -> Vec<Rc<StyleRuleBase>> {
        group.clone()
    }
    pub(crate) fn FunctionRuleKind(&self, rule: &StyleRuleBase) -> FunctionRuleKind {
        match rule {
            style_sheets::style_rule::StyleRuleBase::FunctionDeclarations(_) => {
                FunctionRuleKind::Declarations
            }
            style_sheets::style_rule::StyleRuleBase::Supports(_) => FunctionRuleKind::Supports,
            style_sheets::style_rule::StyleRuleBase::Media(_) => FunctionRuleKind::Media,
            style_sheets::style_rule::StyleRuleBase::Container(_) => FunctionRuleKind::Container,
            style_sheets::style_rule::StyleRuleBase::Navigation(_) => FunctionRuleKind::Navigation,
            _ => FunctionRuleKind::Other,
        }
    }
    pub(crate) fn FunctionRuleGroup(&self, rule: &StyleRuleBase) -> Rc<Vec<Rc<StyleRuleBase>>> {
        let children = match rule {
            style_sheets::style_rule::StyleRuleBase::Supports(rule) => rule.ChildRules(),
            style_sheets::style_rule::StyleRuleBase::Media(rule) => rule.ChildRules(),
            style_sheets::style_rule::StyleRuleBase::Container(rule) => rule.ChildRules(),
            style_sheets::style_rule::StyleRuleBase::Navigation(rule) => rule.ChildRules(),
            _ => {
                self.unsupported("css-function-rule-group");
                return Rc::new(Vec::new());
            }
        };
        Rc::new(children.clone())
    }
    pub(crate) fn FunctionRuleDeclarations(
        &self,
        rule: &StyleRuleBase,
    ) -> Vec<(CSSPropertyName, Variable)> {
        let style_sheets::style_rule::StyleRuleBase::FunctionDeclarations(declarations) = rule else {
            self.unsupported("css-function-declarations-kind");
            return Vec::new();
        };
        let properties = declarations.Properties();
        let collect = |values: &[CSSPropertyValue]| {
            values
                .iter()
                .filter_map(|property| {
                    let CSSValuePayload::kUnparsedDeclarationClass(value) =
                        property.Value().Payload()
                    else {
                        self.unsupported("css-function-declaration-value");
                        return None;
                    };
                    Some((property.Name(), value.data.clone()))
                })
                .collect()
        };
        match properties.as_ref() {
            CSSPropertyValueSetRuleHandle::Immutable(set) => collect(set.Properties()),
            CSSPropertyValueSetRuleHandle::Mutable(set) => collect(set.borrow().Properties()),
        }
    }
    pub(crate) fn SupportsConditionIsSupported(&self, rule: &StyleRuleBase) -> bool {
        match rule {
            style_sheets::style_rule::StyleRuleBase::Supports(rule) => rule.ConditionIsSupported(),
            _ => {
                self.unsupported("functional-supports-kind");
                false
            }
        }
    }
    pub(crate) fn EvaluateFunctionalMediaRule(&self, rule: &StyleRuleBase) -> bool {
        match rule {
            style_sheets::style_rule::StyleRuleBase::Media(rule) => {
                rule.MediaQueries().is_none_or(|set| {
                    let values = MediaValuesCached::new(&self.media);
                    style_sheets::media_queries::MediaQueryEvaluator::new(&values).Eval(set)
                })
            }
            _ => {
                self.unsupported("functional-media-kind");
                false
            }
        }
    }
    pub(crate) fn ContainerRuleQueries(&self, rule: &StyleRuleBase) -> Rc<ContainerSet> {
        match rule {
            style_sheets::style_rule::StyleRuleBase::Container(rule) => {
                Rc::new(rule.GetContainerQuerySet().clone())
            }
            _ => {
                self.unsupported("functional-container-kind");
                Rc::new(ContainerSet::new(Vec::new()))
            }
        }
    }
    pub(crate) fn EvaluateNavigationRule(&self, rule: &StyleRuleBase) -> bool {
        self.unsupported("functional-navigation");
        false
    }
    pub(crate) fn AttributeCycleNode(&self, name: &AtomicString) -> CSSPropertyName {
        CSSPropertyName::custom(name.clone())
    }
    pub(crate) fn CSSArgumentGrammarEnabled(&self) -> bool {
        self.substitution_context
            .attributes
            .is_some_and(|attributes| attributes.CSSArgumentGrammarEnabled())
    }
    pub(crate) fn ConsumeAttrType(&self, stream: &mut TokenStream<'_>) -> Option<AttributeType> {
        ConsumeAttributeType(stream)
    }
    pub(crate) fn DefaultAttrType(&self) -> AttributeType {
        AttributeType::RawString
    }
    pub(crate) fn AttrTypeIsSyntax(&self, attr_type: &AttributeType) -> bool {
        // The stable production path admits the legacy literal/unit grammar.
        // CSS syntax definitions remain explicitly gated at document assembly.
        false
    }
    pub(crate) fn ParseAttrType(
        &self,
        attr_type: &AttributeType,
        value: String,
        context: &ParserContext,
        local: &mut CSSParserLocalContext,
    ) -> Option<Rc<ResolverValue>> {
        match ParseAttributeValue(&value, *attr_type) {
            Ok(Some(data)) => Some(self.NewUnparsedValue(data, None)),
            Ok(None) => None,
            Err(VariableResolutionError::Unsupported(operation)) => {
                self.unsupported(operation);
                None
            }
            Err(_) => None,
        }
    }
    pub(crate) fn ElementLowercaseIfNecessary(
        &self,
        element: &ElementResolveContext,
        name: AtomicString,
    ) -> AtomicString {
        // PersistentAttributeSource already owns the HTML lowercasing policy.
        name
    }
    pub(crate) fn ElementGetAttributeNS(
        &self,
        element: &ElementResolveContext,
        namespace: &AtomicString,
        name: &AtomicString,
    ) -> String {
        if !namespace.IsNull() {
            return String::default();
        }
        let Some(attributes) = self.substitution_context.attributes else {
            self.unsupported("attr-owner");
            return String::default();
        };
        attributes.SetHasAttrFunction();
        attributes.GetAttribute(name)
    }
    pub(crate) fn ParseVariableDeclarationValue(
        &self,
        value: String,
        animation_tainted: bool,
        context: &ParserContext,
    ) -> Option<Variable> {
        let property = ParseCustomProperty(
            "--rechrom-variable-declaration",
            &value,
            false,
            context.Mode(),
        )
        .ok()?;
        let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload() else {
            return None;
        };
        let mut data = (*value.data).clone();
        data.is_animation_tainted |= animation_tainted;
        Some(Rc::new(data))
    }
    pub(crate) fn ElementSupportsBaseAppearance(
        &self,
        element: &ElementResolveContext,
        appearance: AppearanceValue,
    ) -> bool {
        // Element::SupportsBaseAppearance returns false immediately for every
        // non-base appearance. This is the common first-argument path for the
        // UA sheet and must not turn a valid -internal-auto-base() value into
        // an adapter fallback.
        if !matches!(
            appearance,
            AppearanceValue::kBase | AppearanceValue::kBaseSelect
        ) {
            return false;
        }
        let (Some(document), Some(node)) = (self.document, element.element) else {
            self.unsupported("base-appearance-owner");
            return false;
        };
        SupportsBaseAppearance(document, node, appearance)
    }
    pub(crate) fn SetNeedsToUpdateComplexSafeAreaConstraints(&self) {
        // The EnvironmentVariableResolver is the typed owner of this state;
        // resolving safe-area-inset-bottom through it records the dependency.
    }
    pub(crate) fn ElementTreeScopeRootShadowRoot(
        &self,
        element: &ElementResolveContext,
    ) -> Option<Rc<()>> {
        // ElementResolveContext represents a document-tree element. Shadow-tree
        // elements stay on the typed fallback path before this adapter.
        None
    }
    pub(crate) fn ShadowRootIsUserAgent(&self, root: &()) -> bool {
        self.unsupported("shadow-root");
        false
    }
    pub(crate) fn ResolveEnvironmentVariable(
        &self,
        name: &AtomicString,
        indices: Vec<u32>,
        record_metrics: bool,
    ) -> Option<Variable> {
        let Some(environment) = self.substitution_context.environment else {
            self.unsupported("environment-variable-owner");
            return None;
        };
        environment.ResolveEnvironmentVariable(name, &indices)
    }
    pub(crate) fn ContainerQueries(&self, queries: &ContainerSet) -> Vec<Rc<ContainerQuery>> {
        queries.Queries().to_vec()
    }
    pub(crate) fn QuerySelector(&self, query: &ContainerQuery) -> Rc<ContainerSelector> {
        Rc::new(ContainerSelector::FromQuery(query))
    }
    pub(crate) fn SelectorSelectsAnyContainer(&self, selector: &ContainerSelector) -> bool {
        if selector.HasUnknownFeature() {
            self.unsupported("container-query-unknown-feature");
        }
        selector.SelectsAnyContainer()
    }
    pub(crate) fn QuerySetDependencyFlags(&self, query: &ContainerQuery, result: &mut MatchResult) {
        ContainerSelector::FromQuery(query).SetDependencyFlags(result)
    }
    pub(crate) fn QueryDetermineStartingElement(
        &self,
        element: &ElementResolveContext,
        pseudo: layout_style::style::computed_style_constants::PseudoId,
        selector: &ContainerSelector,
        nearest_size_container: Option<&ElementResolveContext>,
    ) -> Option<Rc<ElementResolveContext>> {
        let Some(runtime) = self.container_runtime else {
            self.unsupported("container-query-owner");
            return None;
        };
        let Some(subject) = element.element else {
            self.unsupported("container-query-subject");
            return None;
        };
        runtime
            .DetermineStartingElement(
                subject,
                pseudo,
                selector,
                nearest_size_container.and_then(|element| element.element),
            )
            .map(|node| {
                Rc::new(ElementResolveContext::new(
                    Some(node),
                    None,
                    element.root_element_style.clone(),
                    PseudoId::kPseudoIdNone,
                ))
            })
    }
    pub(crate) fn QueryFindContainer(
        &self,
        starting: Option<&ElementResolveContext>,
        selector: &ContainerSelector,
        scope: Option<&dyn TreeScope>,
    ) -> Option<Rc<ElementResolveContext>> {
        let Some(runtime) = self.container_runtime else {
            self.unsupported("container-query-owner");
            return None;
        };
        let node = runtime.FindContainer(starting.and_then(|element| element.element), selector)?;
        Some(Rc::new(ElementResolveContext::ForElement(node)))
    }
    pub(crate) fn NearestContainerChange(&self) -> ContainerQueryChange {
        ContainerQueryChange::NearestContainer
    }
    pub(crate) fn DescendantContainersChange(&self) -> ContainerQueryChange {
        ContainerQueryChange::DescendantContainers
    }
    pub(crate) fn QueryEvalAndAdd(
        &self,
        container: &ElementResolveContext,
        query: &ContainerQuery,
        change: ContainerQueryChange,
        result: &mut MatchResult,
    ) -> bool {
        let Some(runtime) = self.container_runtime else {
            self.unsupported("container-query-owner");
            return false;
        };
        let Some(node) = container.element else {
            self.unsupported("container-query-container");
            return false;
        };
        match runtime.Evaluate(node, query) {
            Ok(evaluation) => {
                ApplyContainerUnitDependencies(evaluation.unit_flags, result);
                if evaluation.value == KleeneValue::kUnknown {
                    self.unsupported("container-query-state-unavailable");
                    false
                } else {
                    evaluation.value == KleeneValue::kTrue
                }
            }
            Err(operation) => {
                self.unsupported(operation);
                false
            }
        }
    }
    pub(crate) fn NumericSyntaxParse(
        &self,
        text: String,
        context: &ParserContext,
        local: &mut CSSParserLocalContext,
        animation_tainted: bool,
        attr_tainted: bool,
    ) -> Option<Rc<ResolverValue>> {
        let data = Self::numeric_variable_data(&text)?;
        match CSSSyntaxDefinition::CreateNumericSyntax().ParseTokens(&data) {
            Ok(value) => Some(value),
            Err(crate::css_syntax_definition::SyntaxValueError::Invalid) => None,
            Err(crate::css_syntax_definition::SyntaxValueError::Unsupported(_)) => {
                let mut stream =
                    CSSParserTokenStream::FromTokenizer(VariableTokenReplay::new(&data));
                stream.ConsumeWhitespace();
                let expression =
                    match crate::css_math_expression_node::ConsumeMathFunction(&mut stream) {
                        Ok(expression) => expression,
                        Err(MathError::UnsupportedFunction) => {
                            self.unsupported("numeric-syntax-unsupported-function");
                            return None;
                        }
                        Err(MathError::UnsupportedTypedArithmetic) => {
                            self.unsupported("numeric-syntax-unsupported-typed-arithmetic");
                            return None;
                        }
                        Err(_) => return None,
                    };
                if !stream.AtEnd()
                    || !matches!(
                        expression.Category(),
                        CalculationResultCategory::Number
                            | CalculationResultCategory::Length
                            | CalculationResultCategory::Percent
                            | CalculationResultCategory::Angle
                            | CalculationResultCategory::Time
                            | CalculationResultCategory::Resolution
                    )
                {
                    return None;
                }
                Some(css_values::math(expression, ValueRange::All))
            }
        }
    }
    pub(crate) fn PrimitiveIsCalculated(&self, value: &ResolverValue) -> bool {
        value.IsMathFunctionValue()
    }
    pub(crate) fn PrimitiveIsPx(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| value.GetType() == UnitType::kPixels)
            || Self::primitive_math_value(value)
                .is_some_and(|value| value.Category() == CalculationResultCategory::Length)
    }
    pub(crate) fn PrimitiveIsPercentage(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| value.GetType() == UnitType::kPercentage)
            || Self::primitive_math_value(value)
                .is_some_and(|value| value.Category() == CalculationResultCategory::Percent)
    }
    pub(crate) fn PrimitiveIsLength(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| value.IsLength())
            || Self::primitive_math_value(value)
                .is_some_and(|value| value.Category() == CalculationResultCategory::Length)
    }
    pub(crate) fn PrimitiveIsResolvableBeforeLayout(&self, value: &ResolverValue) -> bool {
        Self::primitive_math_value(value)
            .is_none_or(|value| value.Category() != CalculationResultCategory::LengthFunction)
    }
    pub(crate) fn PrimitiveIsNumber(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| value.IsNumber())
            || Self::primitive_math_value(value)
                .is_some_and(|value| value.Category() == CalculationResultCategory::Number)
    }
    pub(crate) fn PrimitiveIsAngle(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| {
            matches!(
                value.GetType(),
                UnitType::kDegrees | UnitType::kRadians | UnitType::kGradians | UnitType::kTurns
            )
        }) || Self::primitive_math_value(value)
            .is_some_and(|value| value.Category() == CalculationResultCategory::Angle)
    }
    pub(crate) fn PrimitiveIsTime(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| {
            matches!(
                value.GetType(),
                UnitType::kSeconds | UnitType::kMilliseconds
            )
        }) || Self::primitive_math_value(value)
            .is_some_and(|value| value.Category() == CalculationResultCategory::Time)
    }
    pub(crate) fn PrimitiveIsResolution(&self, value: &ResolverValue) -> bool {
        Self::primitive_literal(value).is_some_and(|value| value.IsResolution())
            || Self::primitive_math_value(value)
                .is_some_and(|value| value.Category() == CalculationResultCategory::Resolution)
    }
    pub(crate) fn PrimitiveConvertToUnzoomedLength(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> Length {
        state.AddLengthConversionFlags(Self::viewport_length_flags(value));
        let media = state.CssToLengthConversionData().media.clone();
        let mut resolver = self.math_length_resolver(state, &media);
        let result = if let Some(value) = Self::primitive_literal(value) {
            if value.GetType() == UnitType::kPercentage {
                Some(Length::Percent(CSSValueClampingUtils::ClampLength(
                    value.DoubleValue(),
                )))
            } else if value.IsLength() {
                resolver
                    .ComputeLength(value.DoubleValue(), value.GetType())
                    .ok()
                    .map(|pixels| Length::Fixed(CSSValueClampingUtils::ClampLength(pixels)))
            } else {
                None
            }
        } else if let Some(value) = Self::primitive_math_value(value) {
            value.ConvertToLength(&mut resolver).ok()
        } else {
            None
        };
        result.unwrap_or_else(|| {
            self.unsupported("primitive-length-conversion-context");
            Length::Fixed(0.0)
        })
    }
    pub(crate) fn PrimitiveCreateFromLength(&self, length: Length, zoom: f32) -> Rc<ResolverValue> {
        if length.IsFixed() {
            css_values::numeric(length.Pixels() as f64 / zoom as f64, UnitType::kPixels)
        } else if length.IsPercent() {
            css_values::numeric(length.PercentValue() as f64, UnitType::kPercentage)
        } else if length.IsCalculated() {
            match crate::css_math_expression_node::CSSMathExpressionNode::FromCalculationValue(
                &length.GetCalculationValue(),
                zoom,
            ) {
                Ok(expression) => css_values::math(
                    expression,
                    if length.GetCalculationValue().GetValueRange()
                        == LengthValueRange::kNonNegative
                    {
                        ValueRange::NonNegative
                    } else {
                        ValueRange::All
                    },
                ),
                Err(_) => {
                    self.unsupported("primitive-from-length-unsupported-calculation-node");
                    self.unset()
                }
            }
        } else {
            self.unsupported("primitive-from-length-unsupported-calculation-node");
            self.unset()
        }
    }
    pub(crate) fn PrimitiveComputeNumber(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> f64 {
        let percentage = self.PrimitiveIsPercentage(value);
        let value = self.compute_primitive(value, state, "primitive-number");
        if percentage {
            value / 100.0
        } else {
            value
        }
    }
    pub(crate) fn PrimitiveComputeDegrees(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> f64 {
        CSSValueClampingUtils::ClampAngle(self.compute_primitive(value, state, "primitive-degrees"))
    }
    pub(crate) fn PrimitiveComputeSeconds(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> f64 {
        CSSValueClampingUtils::ClampTime(self.compute_primitive(value, state, "primitive-seconds"))
    }
    pub(crate) fn PrimitiveComputeDotsPerPixel(
        &self,
        value: &ResolverValue,
        state: &StyleResolverState<'_>,
    ) -> f64 {
        self.compute_primitive(value, state, "primitive-resolution")
    }
    pub(crate) fn NewNumericLiteralValue(&self, value: f64, unit: UnitType) -> Rc<ResolverValue> {
        css_values::numeric(value, unit)
    }
    pub(crate) fn FeatureBounds(
        &self,
        feature: &MediaQueryFeatureExpNode,
    ) -> MediaQueryExpBounds<ResolverValue> {
        feature.Bounds().clone()
    }
    pub(crate) fn FeatureName(&self, feature: &MediaQueryFeatureExpNode) -> AtomicString {
        feature.MediaFeature().clone()
    }
    pub(crate) fn FeatureReferenceValue(
        &self,
        feature: &MediaQueryFeatureExpNode,
    ) -> Rc<ResolverValue> {
        let value = feature.ReferenceValue();
        Rc::new(ResolverValue::new(
            CSSValuePayload::kUnparsedDeclarationClass(
                css_values::CSSUnparsedDeclarationValue {
                    data: value.data.clone(),
                    mode: value.mode,
                    base_url: value.base_url.clone(),
                    resource_fetch_restriction: value.resource_fetch_restriction,
                },
            ),
        ))
    }
    pub(crate) fn EvalStyleRange(
        &self,
        reference: &ResolverValue,
        bound: &ResolverValue,
        op: MediaQueryOperator,
        left: bool,
    ) -> KleeneValue {
        style_sheets::media_queries::media_query_evaluator::EvalStyleRangeValues(
            reference, bound, op, left,
        )
    }
    pub(crate) fn VariableEqualsIgnoringAttrTainting(
        &self,
        left: &CSSVariableData,
        right: &CSSVariableData,
    ) -> bool {
        left.original_text == right.original_text
            && left.is_animation_tainted == right.is_animation_tainted
    }
    pub(crate) fn ConsumeIfCondition(
        &self,
        context: &ParserContext,
        stream: &mut TokenStream<'_>,
    ) -> Rc<IfCondition> {
        let mut parser = CSSIfParser::new(context);
        parser.ConsumeIfCondition(stream).unwrap_or_else(|| {
            self.unsupported("if-condition-parse");
            Rc::new(IfCondition::Unknown(stream.RemainingText().ToString()))
        })
    }
    pub(crate) fn EvaluateFunctionalMediaQuery(
        &self,
        query: &QuerySet,
    ) -> bool {
        let values = MediaValuesCached::new(&self.media);
        style_sheets::media_queries::MediaQueryEvaluator::new(&values).Eval(query)
    }
    pub(crate) fn IsSimpleSum(&self, text: String) -> bool {
        IsSimpleLengthSum(&text)
    }
    pub(crate) fn CustomPropertyMetadata(
        &self,
        name: &AtomicString,
    ) -> CSSProperty {
        cascade_expansion::CustomPropertyMetadata(name, self.property_registry)
    }
    pub(crate) fn SurrogateFor(&self, property: &CSSProperty, direction: WritingDirectionMode) -> CSSProperty {
        *CSSProperty::Get(ResolvePhysical(property.PropertyID(), direction))
    }
    pub(crate) fn ExpandCascade(
        &self,
        properties: &MatchedProperties,
        index: usize,
        visitor: &mut dyn FnMut(CascadePriority, CSSPropertyName),
    ) {
        if properties
            .properties
            .AsAny()
            .downcast_ref::<CSSPropertyValueSetRuleHandle>()
            .is_none()
        {
            self.unsupported("property-value-set-type");
            return;
        }
        cascade_expansion::ExpandCascade(properties, index, self.property_registry, visitor);
    }
    pub(crate) fn PropertyValueAt(
        &self,
        set: &dyn MatchedPropertySet,
        declaration: usize,
    ) -> Rc<ResolverValue> {
        {
            let Some(set) = set
                .AsAny()
                .downcast_ref::<CSSPropertyValueSetRuleHandle>()
            else {
                self.unsupported("property-value-set-type");
                return self.unset();
            };
            match set {
                CSSPropertyValueSetRuleHandle::Immutable(set) => set
                    .Properties()
                    .get(declaration)
                    .map(CSSPropertyValue::ValueRef),
                CSSPropertyValueSetRuleHandle::Mutable(set) => set
                    .borrow()
                    .Properties()
                    .get(declaration)
                    .map(CSSPropertyValue::ValueRef),
            }
            .unwrap_or_else(|| {
                self.unsupported("property-value-index");
                self.unset()
            })
        }
    }
    pub(crate) fn InterpolationEntries(
        &self,
        map: &ActiveInterpolationsMap,
    ) -> Vec<(CSSPropertyName, Rc<ActiveInterpolations>)> {
        map.entries.clone()
    }
    pub(crate) fn CSSPropertyHandle(&self, property: &CSSProperty) -> CSSPropertyName {
        property.GetCSSPropertyName()
    }
    pub(crate) fn CustomPropertyHandle(&self, name: &AtomicString) -> CSSPropertyName {
        CSSPropertyName::custom(name.clone())
    }
    pub(crate) fn FindInterpolation(
        &self,
        map: &ActiveInterpolationsMap,
        handle: &CSSPropertyName,
    ) -> Option<Rc<ActiveInterpolations>> {
        map.entries
            .iter()
            .find(|(name, _)| name == handle)
            .map(|(_, interpolations)| interpolations.clone())
    }
    pub(crate) fn FirstInterpolationIsInvalidatable(
        &self,
        interpolations: &ActiveInterpolations,
    ) -> bool {
        interpolations.kind == InterpolationKind::Invalidatable
    }
    pub(crate) fn ApplyInvalidatableInterpolationStack(
        &self,
        interpolations: &ActiveInterpolations,
        state: &StyleResolverState<'_>,
        cascade: &mut StyleCascade<'_, '_>,
        resolver: &mut CascadeResolver,
    ) {
        if interpolations.kind != InterpolationKind::Invalidatable {
            self.unsupported("invalidatable-interpolation-kind");
            return;
        }
        // The existing AnimationStyleSample boundary carries the result of
        // sampling each effect, not keyframe interpolation objects. It can
        // therefore express Blink's replace composite only. ApplyStack's
        // result for that representable subset is the highest composite-order
        // sample, i.e. the last effect in the document's BTreeMap order.
        let Some(value) = interpolations.values.last().cloned() else {
            self.unsupported("empty-invalidatable-interpolation-stack");
            return;
        };
        self.ApplySampledInterpolation(
            interpolations,
            value,
            CascadeOrigin::kAnimation,
            state,
            cascade,
            resolver,
        );
    }
    pub(crate) fn ApplyTransitionInterpolation(
        &self,
        interpolations: &ActiveInterpolations,
        state: &StyleResolverState<'_>,
        cascade: &mut StyleCascade<'_, '_>,
        resolver: &mut CascadeResolver,
    ) {
        if interpolations.kind != InterpolationKind::Transition
            || interpolations.values.len() != 1
        {
            self.unsupported("transition-interpolation-stack");
            return;
        }
        self.ApplySampledInterpolation(
            interpolations,
            interpolations.values[0].clone(),
            CascadeOrigin::kTransition,
            state,
            cascade,
            resolver,
        );
    }
    pub(crate) fn ApplyPhysicalProperty(
        &self,
        name: &CSSPropertyName,
        property: &CSSProperty,
        state: &StyleResolverState<'_>,
        value: &ResolverValue,
    ) {
        {
            if name.IsCustomProperty() || property.PropertyID() == CSSPropertyID::kVariable {
                self.ApplyCustomProperty(name, property, state, value);
                return;
            }
            // StyleBuilder::ApplyProperty reads state.ParentStyle() as a
            // borrowed pointer; do not root a new handle per declaration.
            let parent = state.ParentStyleRef();
            let parent = parent.as_ref().map(|p| Self::style(p));
            // cpp: style_resolver_state.cc:451-469 ResolveLightDarkPair.
            // Production longhand application is the computed style owner below the
            // translated cascade, so select the retained pair only after the
            // cascade-affecting color-scheme pass has established this
            // element's UsedColorScheme.
            let resolved_light_dark = match value.Payload() {
                CSSValuePayload::kLightDarkValuePairClass(pair) => {
                    let selected = if state.StyleBuilder().UsedColorScheme()
                        == layout_style::style::color_scheme::mojom::blink::ColorScheme::kLight
                    {
                        pair.AsValuePair().first.clone()
                    } else {
                        pair.AsValuePair().second.clone()
                    };
                    Some(state.ResolveLightDarkPair(selected))
                }
                _ => None,
            };
            let value = resolved_light_dark.as_deref().unwrap_or(value);
            state.AddLengthConversionFlags(Self::viewport_length_flags(value));
            // cpp: longhands_custom.cc:2396-2430 Color::ApplyValue and generated color
            // longhands resolve system colors through StyleResolverState before
            // storing the retained keyword and platform color. Keep that
            // document-owned decision at the cascade boundary for every color
            // slot instead of making package-local converters guess a theme.
            if let CSSValuePayload::kIdentifierClass(identifier) = value.Payload() {
                // cpp: style_builder_converter.cc:160-186,2911-2915
                // (ConvertStyleColor): -webkit-focus-ring-color is not a
                // system keyword; it resolves at style building time to
                // LayoutTheme::FocusRingColor(used_color_scheme) and is stored
                // as a plain numeric StyleColor (for the visited slot too).
                if identifier.0 == CSSValueID::kWebkitFocusRingColor {
                    let used_color_scheme = state.StyleBuilder().UsedColorScheme();
                    let color = StyleColor::from_color(crate::layout_theme::FocusRingColor(
                        used_color_scheme,
                    ));
                    let mut builder = state.StyleBuilderMut();
                    if property.PropertyID() == CSSPropertyID::kColor {
                        builder.SetColor(&color);
                        builder.SetColorIsInherited(false);
                        builder.SetColorIsCurrentColor(false);
                        return;
                    }
                    if property.PropertyID() == CSSPropertyID::kInternalVisitedColor {
                        builder.SetInternalVisitedColor(&color);
                        builder.SetInternalVisitedColorIsCurrentColor(false);
                        return;
                    }
                    if crate::properties::longhand_dispatch::ApplyConvertedColor(
                        property.PropertyID(),
                        &mut builder,
                        &color,
                    )
                    .is_ok()
                    {
                        return;
                    }
                }
                let system_keyword = match identifier.0 {
                    CSSValueID::kWebkitLink
                        if property.PropertyID() == CSSPropertyID::kInternalVisitedColor =>
                    {
                        Some(CSSValueID::kVisitedtext)
                    }
                    CSSValueID::kWebkitLink => Some(CSSValueID::kLinktext),
                    CSSValueID::kWebkitActivelink => Some(CSSValueID::kActivetext),
                    keyword
                        if StyleColor::IsSystemColorIncludingDeprecatedKeyword(keyword)
                            || StyleColor::IsSystemColorKeyword(keyword) =>
                    {
                        Some(keyword)
                    }
                    _ => None,
                };
                if let Some(system_keyword) = system_keyword {
                    let unresolved = StyleColor::from_keyword(system_keyword);
                    let used_color_scheme = {
                        let builder = state.StyleBuilder();
                        builder.UsedColorScheme()
                    };
                    // HTMLBodyElement's legacy link attributes override only
                    // Blink's internal UA keywords. Standard system colors
                    // such as LinkText continue through LayoutTheme.
                    let body_color = match identifier.0 {
                        CSSValueID::kWebkitLink
                            if property.PropertyID() == CSSPropertyID::kInternalVisitedColor =>
                        {
                            self.visited_link_color.as_ref()
                        }
                        CSSValueID::kWebkitLink => self.link_color.as_ref(),
                        CSSValueID::kWebkitActivelink => self.active_link_color.as_ref(),
                        _ => None,
                    };
                    let resolved = body_color
                        .cloned()
                        .map(|color| StyleColor::from_color_and_keyword(color, system_keyword))
                        .or_else(|| {
                            // -webkit-link / -webkit-activelink resolve
                            // through TextLinkColors' fixed defaults
                            // (text_link_colors.cc:34-39), never the
                            // ColorProvider LinkText / ActiveText take.
                            let system_colors = match identifier.0 {
                                CSSValueID::kWebkitLink | CSSValueID::kWebkitActivelink => {
                                    crate::layout_theme::SystemColorContext::default()
                                }
                                _ => self.system_colors,
                            };
                            crate::layout_theme::ResolveSystemColor(
                                &unresolved,
                                used_color_scheme,
                                system_colors,
                            )
                        });
                    if let Some(color) = resolved {
                        let mut builder = state.StyleBuilderMut();
                        if property.PropertyID() == CSSPropertyID::kColor {
                            builder.SetColor(&color);
                            builder.SetColorIsInherited(false);
                            builder.SetColorIsCurrentColor(false);
                            return;
                        }
                        if property.PropertyID() == CSSPropertyID::kInternalVisitedColor {
                            builder.SetInternalVisitedColor(&color);
                            builder.SetInternalVisitedColorIsCurrentColor(false);
                            return;
                        }
                        if crate::properties::longhand_dispatch::ApplyConvertedColor(
                            property.PropertyID(),
                            &mut builder,
                            &color,
                        )
                        .is_ok()
                        {
                            return;
                        }
                    }
                }
            }
            // cpp: generated longhands.cc BackgroundImage::ApplyValue and
            // MaskImage::ApplyValue call StyleResolverState::ResolveForImage
            // for every layer. A light-dark() image is nested inside the
            // comma-separated CSSValueList, unlike a color-valued longhand's
            // top-level pair, so preserve that per-layer translated step here.
            let resolved_image_layers = if matches!(
                property.PropertyID(),
                CSSPropertyID::kBackgroundImage | CSSPropertyID::kMaskImage
            ) {
                if let CSSValuePayload::kValueListClass(list) = value.Payload() {
                    Some(css_values::list(
                        list.values
                            .iter()
                            .cloned()
                            .map(|image| state.ResolveGradients(image))
                            .collect(),
                        list.separator,
                    ))
                } else {
                    None
                }
            } else {
                None
            };
            let value = resolved_image_layers.as_deref().unwrap_or(value);
            let resolved_system_font = match value.Payload() {
                CSSValuePayload::kPendingSystemFontValueClass(system) => {
                    let Some(document) = self.document else {
                        self.unsupported("system-font-document-owner");
                        return;
                    };
                    let system_font_settings = self
                        .font_metrics
                        .and_then(|fonts| fonts.SystemFontSettings())
                        .unwrap_or_default();
                    match ResolveSystemFontLonghand(
                        property.PropertyID(),
                        system.system_font_id,
                        document,
                        &system_font_settings,
                    ) {
                        Ok(value) => Some(value),
                        Err(_) => {
                            self.unsupported("system-font-platform-owner");
                            return;
                        }
                    }
                }
                _ => None,
            };
            let value = resolved_system_font.as_deref().unwrap_or(value);
            // cpp: longhands_custom.cc:8480-8499 Resize::ApplyValue. The
            // internal textarea value is deliberately resolved from the
            // retained document setting at application time and never mapped
            // to a constant in the generic keyword converter.
            if property.PropertyID() == CSSPropertyID::kResize
                && matches!(
                    value.Payload(),
                    CSSValuePayload::kIdentifierClass(identifier)
                        if identifier.0 == CSSValueID::kInternalTextareaAuto
                )
            {
                let Some(document) = self.document else {
                    self.unsupported("textarea-resize-settings-owner");
                    return;
                };
                state
                    .StyleBuilderMut()
                    .SetResize(if document.TextAreasAreResizable() {
                        style_values::EResize::kBoth
                    } else {
                        style_values::EResize::kNone
                    });
                return;
            }
            // StyleBuilder::ApplyProperty reads the state's
            // CSSToLengthConversionData in place. The longhand appliers below
            // receive the builder and values, never the state, so the shared
            // borrow cannot overlap a conversion-data update.
            let conversion_data = state.CssToLengthConversionData();
            let conversion_media = &conversion_data.media;
            let result = if let Some(images) = self.image_resolver {
                style_builder::ApplyWithImageResolverColorSchemeAndRootStyle(
                    property.PropertyID(),
                    &mut state.StyleBuilderMut(),
                    parent,
                    value,
                    self.root_font_size,
                    conversion_media,
                    images,
                    self.color_scheme_settings,
                    self.document_element_style
                        .get()
                        .map(Self::style),
                    self.text_link_text_color,
                    self.font_metrics,
                    self.document.map(|document| {
                        (document.DefaultFixedFontSize(), document.DefaultFontSize())
                    }),
                )
            } else {
                style_builder::ApplyWithColorSchemeSettingsAndRootStyle(
                    property.PropertyID(),
                    &mut state.StyleBuilderMut(),
                    parent,
                    value,
                    self.root_font_size,
                    conversion_media,
                    self.color_scheme_settings,
                    self.document_element_style
                        .get()
                        .map(Self::style),
                    self.text_link_text_color,
                    self.font_metrics,
                    self.document.map(|document| {
                        (document.DefaultFixedFontSize(), document.DefaultFontSize())
                    }),
                )
            };
            if let Err(error) = result {
                if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()) } {
                    eprintln!(
                        "typed longhand rejected property={:?} class={:?} value={}",
                        property.PropertyID(),
                        value.GetClassType(),
                        value.CssText().Utf8()
                    );
                }
                use crate::properties::longhand_dispatch::LonghandApplicationError;
                match error {
                    // Explicit unsupported declarations are removed by the
                    // typed RuleSet projection. Reaching this branch therefore
                    // means `all` expanded to a property that the current
                    // ComputedStyle model does not expose. Its value has no
                    // observable slot to write, so keep the typed cascade
                    // atomic instead of abandoning every supported sibling.
                    LonghandApplicationError::Unsupported(_) => {}
                    LonghandApplicationError::InvalidValue(id) => self
                        .fallback
                        .borrow_mut()
                        .push(CascadeFallback::InvalidProperty(id)),
                }
            }
        }
    }
    pub(crate) fn EnsureScopedValue(
        &self,
        value: Rc<ResolverValue>,
        scope: Option<&dyn TreeScope>,
    ) -> Rc<ResolverValue> {
        value
    }
    pub(crate) fn NewUnsetValue(&self) -> Rc<ResolverValue> {
        self.unset()
    }
    pub(crate) fn MathValueHasAnchorFunctions(&self, value: &ResolverValue) -> bool {
        // The translated CSSMathExpressionNode currently has no anchor or
        // anchor-size node variant: those functions remain parser-level typed
        // Unsupported and cannot be present in this payload. For every math
        // value admitted by the production parser the source predicate is
        // therefore exactly false.
        false
    }
    pub(crate) fn UnparsedContainsSafeAreaInsetBottom(&self, value: &ResolverValue) -> bool {
        let CSSValuePayload::kUnparsedDeclarationClass(value) = value.Payload() else {
            return false;
        };
        let mut stream = CSSParserTokenStream::FromTokenizer(VariableTokenReplay::new(&value.data));
        ContainsSafeAreaInsetBottom(&mut stream)
    }
    pub(crate) fn DocumentTreeScope(&self) -> Rc<dyn TreeScope> {
        Rc::new(DocumentScope)
    }
    pub(crate) fn DocumentElement(&self) -> Option<Rc<ElementResolveContext>> {
        self.document_element.get().cloned()
    }
    pub(crate) fn StandardizedBrowserZoomEnabled(&self) -> bool {
        false
    }
    pub(crate) fn SmallerViewportUnitsEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::SmallerViewportUnitsEnabled()
    }
    pub(crate) fn BuilderScrollbarGutter(
        &self,
        builder: &layout_style::style::computed_style::ComputedStyleBuilder,
    ) -> ScrollbarGutter {
        ScrollbarGutter::from_bits(builder.ScrollbarGutter() as i32)
    }
    pub(crate) fn ComputeScrollbarWidthsForViewportUnits(
        &self,
        overflow_x: EOverflow,
        overflow_y: EOverflow,
        gutter: ScrollbarGutter,
        width: EScrollbarWidth,
        writing_mode: WritingMode,
    ) -> gfx::Size {
        use layout_style_paint::scrollbar_metrics::{
            ComputeScrollbarWidthsForViewportUnitsFromInputs, StyleBasedScrollbarData,
        };
        use paint_input_types::layout_input_types::ScrollbarThemeMetrics;

        let theme = ScrollbarThemeMetrics {
            auto_thickness: self.media.scrollbar_theme_auto_thickness,
            thin_thickness: self.media.scrollbar_theme_thin_thickness,
            uses_overlay_scrollbars: self.media.scrollbar_theme_uses_overlay_scrollbars,
            ..Default::default()
        };
        ComputeScrollbarWidthsForViewportUnitsFromInputs(
            StyleBasedScrollbarData {
                overflow_x,
                overflow_y,
                gutter,
                width,
                writing_mode,
            },
            self.media.visual_viewport_supplies_scrollbars,
            self.media.hide_scrollbars,
            &theme,
        )
    }
    pub(crate) fn BorderImageLonghands(&self) -> &[CSSPropertyID] {
        &[
            CSSPropertyID::kBorderImageSource,
            CSSPropertyID::kBorderImageSlice,
            CSSPropertyID::kBorderImageWidth,
            CSSPropertyID::kBorderImageOutset,
            CSSPropertyID::kBorderImageRepeat,
        ]
    }
    pub(crate) fn CSSLineClampEnabled(&self) -> bool {
        false
    }
    pub(crate) fn CSSLineClampAsShorthandEnabled(&self) -> bool {
        false
    }
}

// Runs `f` over the atom's text as UTF-8 without a heap String for the usual
// short custom-property name. Blink looks its variable maps and the
// PropertyRegistry up by the AtomicString itself; Rechrom's side tables are
// keyed by UTF-8 text, so the per-lookup `AtomicString::Utf8` copy is avoided
// by encoding into a stack buffer (same lossy conversion as `Utf8`).
pub(crate) fn WithUtf8Name<R>(name: &AtomicString, f: impl FnOnce(&str) -> R) -> R {
    let units = name.utf16_units().unwrap_or_default();
    let mut buffer = [0u8; 256];
    let mut length = 0;
    for character in char::decode_utf16(units.iter().copied()) {
        let character = character.unwrap_or(char::REPLACEMENT_CHARACTER);
        if length + character.len_utf8() > buffer.len() {
            return f(&name.Utf8());
        }
        length += character.encode_utf8(&mut buffer[length..]).len();
    }
    f(std::str::from_utf8(&buffer[..length]).expect("encoded UTF-8 is valid"))
}