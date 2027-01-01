// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/css_computed_style_declaration.h:69-81;
// css_computed_style_declaration.cc:62-67,140-175,229-237,332-390,465-482.
//! Synchronous computed declaration over Element's canonical style owner.
//! The caller completes the lifecycle before lending this borrow. Editing
//! reads typed values. GetPropertyValue serializes the requested value for
//! CSSOM without invoking the DOM or parsing the declaration again.
use style_parser::css_value::ValueRef;
use style_values::{CSSPropertyID, CSSValueID};
use layout_style::style::computed_style::ComputedStyle;
use style_model::css_property_name::CSSPropertyName;
use style_parser::{
    css_property_value::CSSPropertyValue, css_property_value_set::MutableCSSPropertyValueSet,
};
use style_parser::css_values as values;
pub use crate::css_value_from_computed_style::{
    CSSValueFromComputedStyle, CSSValueFromComputedStyleWithLayoutObject,
    ComputedStyleLayoutObject, ComputedStyleValueError, ComputedStyleValueOptions,
};
pub type ComputedPropertySet = MutableCSSPropertyValueSet;

#[derive(Clone, Copy)]
pub struct CSSComputedStyleDeclaration<'a> {
    style: Option<&'a ComputedStyle>,
    options: ComputedStyleValueOptions,
}
impl<'a> CSSComputedStyleDeclaration<'a> {
    pub fn new(style: Option<&'a ComputedStyle>, options: ComputedStyleValueOptions) -> Self {
        Self { style, options }
    }
    /// css_computed_style_declaration.cc:103-112: the generated order and
    /// first-use exposure-filtered cache belong to this declaration owner.
    pub fn ComputableProperties() -> Result<&'static [CSSPropertyID], ComputedStyleValueError> {
        static PROPERTIES: std::sync::OnceLock<
            Result<Vec<CSSPropertyID>, ComputedStyleValueError>,
        > = std::sync::OnceLock::new();
        match PROPERTIES.get_or_init(|| {
            style_model::css_property_names::RegisteredComputableProperties
                .iter()
                .copied()
                .filter_map(|property| {
                    match style_model::computed_property_exposure::IsComputablePropertyWebExposed(
                        property,
                    ) {
                        Some(true) => Some(Ok(property)),
                        Some(false) => None,
                        None => Some(Err(ComputedStyleValueError::ContextDependentExposure(
                            property,
                        ))),
                    }
                })
                .collect()
        }) {
            Ok(properties) => Ok(properties.as_slice()),
            Err(error) => Err(*error),
        }
    }
    /// Source CopyProperties always queries each real property in source
    /// order. An untranslated value remains a precise typed error rather
    /// than silently becoming a missing property in the returned set.
    pub fn CopyProperties(&self) -> Result<ComputedPropertySet, ComputedStyleValueError> {
        if self.style.is_none() {
            return Ok(ComputedPropertySet::FromProperties(&[]));
        }
        self.CopyPropertiesInSet(Self::ComputableProperties()?)
    }
    pub fn CopyPropertiesInSet(
        &self,
        properties: &[CSSPropertyID],
    ) -> Result<ComputedPropertySet, ComputedStyleValueError> {
        let mut list = Vec::with_capacity(properties.len());
        for &property in properties {
            if let Some(value) = self.GetPropertyCSSValue(property)? {
                list.push(CSSPropertyValue::new(
                    &CSSPropertyName::new(property),
                    value,
                    false,
                    false,
                    0,
                    false,
                ));
            }
        }
        Ok(ComputedPropertySet::FromProperties(&list))
    }
    pub fn GetPropertyCSSValue(
        &self,
        property: CSSPropertyID,
    ) -> Result<Option<ValueRef>, ComputedStyleValueError> {
        if property == CSSPropertyID::kVariable {
            return Ok(None);
        }
        let Some(style) = self.style else {
            return Ok(None);
        };
        match CSSValueFromComputedStyle(property, style, self.options) {
            Ok(value) => Ok(Some(value)),
            // CSSValueFromComputedStyleInternal's nullptr.
            Err(ComputedStyleValueError::NoValue(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }
    /// css_computed_style_declaration.cc:332-390 GetPropertyCSSValue for
    /// script: the property is resolved against the element's layout
    /// object facts (`None`: no layout object), then serialized as
    /// GetPropertyValue does. An untranslated property serializes as "".
    pub fn GetPropertyValue(
        &self,
        property: CSSPropertyID,
        layout_object: Option<&ComputedStyleLayoutObject>,
    ) -> String {
        let Some(style) = self.style else {
            return String::new();
        };
        if property == CSSPropertyID::kVariable {
            return String::new();
        }
        CSSValueFromComputedStyleWithLayoutObject(property, style, layout_object, self.options)
            .map(|value| value.CssText().Utf8())
            .unwrap_or_default()
    }
    /// CSSProperty::IsLayoutDependent for the properties whose resolved
    /// value reads the layout object (longhands_custom.cc Width/Height,
    /// Margin*/Padding* IsLayoutDependent; shorthands through their
    /// longhands): which facts the caller must supply.
    pub fn LayoutObjectFactsFor(property: CSSPropertyID) -> LayoutObjectFacts {
        use CSSPropertyID as P;
        if !style_model::css_registry::CSS_REGISTRY.HasBuiltin(property) {
            return LayoutObjectFacts::default();
        }
        let longhands: &[CSSPropertyID] = match property {
            P::kMargin | P::kPadding | P::kInset => {
                style_model::property_metadata::ShorthandFor(property)
            }
            _ => std::slice::from_ref(&property),
        };
        let mut facts = LayoutObjectFacts::default();
        for &id in longhands {
            style_model::match_css_property!(id, {
                P::kWidth | P::kHeight | P::kInlineSize | P::kBlockSize => facts.used_size = true,
                P::kMarginTop
                | P::kMarginRight
                | P::kMarginBottom
                | P::kMarginLeft
                | P::kMarginBlockStart
                | P::kMarginBlockEnd
                | P::kMarginInlineStart
                | P::kMarginInlineEnd => facts.margin = true,
                P::kPaddingTop
                | P::kPaddingRight
                | P::kPaddingBottom
                | P::kPaddingLeft
                | P::kPaddingBlockStart
                | P::kPaddingBlockEnd
                | P::kPaddingInlineStart
                | P::kPaddingInlineEnd => facts.padding = true,
                // GridTemplateColumns/Rows::IsLayoutDependent: a grid
                // container resolves to its used track sizes.
                P::kGridTemplateColumns => facts.grid_columns = true,
                P::kGridTemplateRows => facts.grid_rows = true,
                // Top/Right/Bottom/Left::IsLayoutDependent: a positioned box.
                P::kTop | P::kRight | P::kBottom | P::kLeft => facts.position_offset = true,
                // TransformOrigin/PerspectiveOrigin::IsLayoutDependent: a box
                // resolves the origin against its border box.
                P::kTransformOrigin | P::kPerspectiveOrigin => facts.border_box = true,
                // Transform::IsLayoutDependent (longhands_custom.cc:10470-10474).
                P::kTransform => facts.transform_reference = true,
                // Overlay reads the layout object's element top-layer state
                // (longhands_custom.cc:12279-12294).
                P::kOverlay => facts.top_layer = true,
                _ => {},
            });
        }
        if matches!(property, P::kMarginBlock | P::kMarginInline) {
            facts.margin = true;
        }
        if matches!(property, P::kPaddingBlock | P::kPaddingInline) {
            facts.padding = true;
        }
        // InsetBlock/InsetInline::IsLayoutDependent (shorthands_custom.cc
        // 4101-4104, 4149-4152): a box resolves its logical insets.
        if matches!(property, P::kInsetBlock | P::kInsetInline) {
            facts.position_offset = true;
        }
        // Grid / GridTemplate read grid-template-rows/-columns (and, for
        // grid-template, whether the element is a grid container).
        if style_model::css_registry::CSS_REGISTRY.HasCanonical(P::kGrid)
            && matches!(property, P::kGrid | P::kGridTemplate)
        {
            facts.grid_columns = true;
            facts.grid_rows = true;
        }
        facts
    }
}

/// Which ComputedStyleLayoutObject facts a property's resolved value reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutObjectFacts {
    pub used_size: bool,
    pub margin: bool,
    pub padding: bool,
    pub grid_columns: bool,
    pub grid_rows: bool,
    pub position_offset: bool,
    pub border_box: bool,
    pub transform_reference: bool,
    pub top_layer: bool,
}
impl LayoutObjectFacts {
    pub fn Any(&self) -> bool {
        self.used_size
            || self.margin
            || self.padding
            || self.grid_columns
            || self.grid_rows
            || self.position_offset
            || self.border_box
            || self.transform_reference
            || self.top_layer
    }
}
impl CSSComputedStyleDeclaration<'_> {
    pub fn GetFontSizeCSSValuePreferringKeyword(&self) -> Option<ValueRef> {
        let style = self.style?;
        let font = style.GetFontDescription();
        let keyword = match font.KeywordSize() {
            0 => {
                return Some(crate::computed_style_utils::ZoomAdjustedPixelValue(
                    font.ComputedPixelSize() as f64,
                    style,
                ))
            }
            1 => CSSValueID::kXxSmall,
            2 => CSSValueID::kXSmall,
            3 => CSSValueID::kSmall,
            4 => CSSValueID::kMedium,
            5 => CSSValueID::kLarge,
            6 => CSSValueID::kXLarge,
            7 => CSSValueID::kXxLarge,
            8 => CSSValueID::kXxxLarge,
            _ => unreachable!("canonical FontDescription keyword size"),
        };
        Some(values::identifier(keyword))
    }
    pub fn IsMonospaceFont(&self) -> bool {
        self.style
            .is_some_and(|style| style.GetFontDescription().IsMonospace())
    }
}

/// Generated CSS property Exposure projection for the editing property cache.
/// `known_exposed` is Chromium's explicit unconditional-web bit, not IsInternal
/// or a local editing allowlist. Context-dependent properties require their
/// real ExecutionContext exposure owner instead of guessing false.
/// Source: build/scripts/core/css/css_properties.py:160-165;
/// make_css_property_names.py:87-93; css_properties.cc.tmpl:51-67.
pub fn IsEditingPropertyWebExposed(
    property: CSSPropertyID,
) -> Result<bool, ComputedStyleValueError> {
    use style_model::css_property_names::{FindProperty, RegisteredPropertyName};
    if !style_model::css_registry::CSS_REGISTRY.HasBuiltin(property) {
        return Ok(false);
    }
    let entry = RegisteredPropertyName(property)
        .and_then(|name| FindProperty(name.as_bytes()))
        .ok_or(ComputedStyleValueError::ContextDependentExposure(property))?;
    if !entry.IsKnownExposed() {
        return Err(ComputedStyleValueError::ContextDependentExposure(property));
    }
    Ok(true)
}
