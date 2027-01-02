// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/dom/presentation_attribute_style.cc,
// html/html_element.cc, html/html_table_*_element.cc, html/html_font_element.cc,
// html/html_image_element.cc, html/html_iframe_element.cc,
// html/html_br_element.cc, svg/svg_element.cc, mathml/mathml_*_element.cc.
// Element::PresentationAttributeStyle and
// AdditionalPresentationAttributeStyle, which
// StyleResolver::MatchPresentationalHints (style_resolver.cc:1250-1276)
// transfers at author presentational-hint origin, and the MathML custom style
// properties of StyleResolver::ApplyMathMLCustomStyleProperties
// (style_resolver.cc:1566-1595).
#![allow(non_snake_case)]

use memory_allocator::{AllocatedString, MemoryAllocator};
use style_parser::css_value::ValueRef;
use super::*;

use crate::css_primitive_value::UnitType;
use crate::css_value::CSSValuePayload;
use foundation::Length;

/// HTMLDimension::HTMLDimensionType (html_dimension.h).
#[derive(Clone, Copy, PartialEq, Eq)]
enum HTMLDimensionType {
    kAbsolute,
    kPercentage,
    kRelative,
}

/// cpp: core/html/html_dimension.cc:145-192 ParseDimensionValue
/// (https://html.spec.whatwg.org/C/#rules-for-parsing-dimension-values):
/// leading HTML whitespace, at least one ASCII digit, optional `.` and
/// digits; a `%` or `*` directly after the number sets the type and anything
/// else after it is ignored, so `height="148px"` is 148 pixels.
fn ParseDimensionValue(value: &str) -> Option<(f64, HTMLDimensionType)> {
    let bytes = value.as_bytes();
    let mut current = 0;
    while current < bytes.len() && matches!(bytes[current], b' ' | b'\t' | b'\n' | b'\x0C' | b'\r')
    {
        current += 1;
    }
    let number_start = current;
    if current >= bytes.len() || !bytes[current].is_ascii_digit() {
        return None;
    }
    while current < bytes.len() && bytes[current].is_ascii_digit() {
        current += 1;
    }
    if current < bytes.len() && bytes[current] == b'.' {
        current += 1;
        while current < bytes.len() && bytes[current].is_ascii_digit() {
            current += 1;
        }
    }
    let number = value[number_start..current]
        .trim_end_matches('.')
        .parse::<f64>()
        .ok()?;
    let dimension_type = match bytes.get(current) {
        Some(b'%') => HTMLDimensionType::kPercentage,
        Some(b'*') => HTMLDimensionType::kRelative,
        _ => HTMLDimensionType::kAbsolute,
    };
    // CSSValueClampingUtils::ClampDouble.
    Some((number.min(f64::from(f32::MAX)), dimension_type))
}

/// HTMLElement::ApplyAspectRatioToStyle's `ParseDimensionValue(...) &&
/// IsAbsolute()` (html_element.cc:1096-1100).
fn HTMLAbsoluteDimension(value: &str) -> Option<f64> {
    match ParseDimensionValue(value)? {
        (number, HTMLDimensionType::kAbsolute) => Some(number),
        _ => None,
    }
}

/// The MathMLElement::AddMath*IfNeeded properties StyleResolver selects in
/// ApplyMathMLCustomStyleProperties.
#[derive(Clone, Copy)]
pub(super) enum MathMLProperty {
    Baseline,
    PaddedDepth,
    PaddedLSpace,
    PaddedVOffset,
    FractionBarThickness,
    LSpace,
    RSpace,
    MinSize,
    MaxSize,
}

impl<'d> StyleResolver<'d, '_> {
    // cpp: MutableCSSPropertyValueSet::Create(mode).
    pub(super) fn NewMutableCSSPropertyValueSet(
        &self,
        mode: CSSParserMode,
    ) -> RulePropertySetRef {
        let mutable = MutableCSSPropertyValueSet::new_in(mode, self.declarations.owner.clone());
        CSSPropertyValueSetRuleHandle::FromMutable(mutable.IntoShared())
    }

    // cpp: CSSPropertyValueSet::IsEmpty.
    pub(super) fn PropertyValueSetIsEmpty(&self, set: &CSSPropertyValueSetRuleHandle) -> bool {
        match set {
            CSSPropertyValueSetRuleHandle::Immutable(v) => v.Properties().is_empty(),
            CSSPropertyValueSetRuleHandle::Mutable(v) => v.borrow().Properties().is_empty(),
        }
    }

    // cpp: MutableCSSPropertyValueSet::SetLonghandProperty(id, identifier).
    pub(super) fn SetLonghandProperty(
        &self,
        set: &CSSPropertyValueSetRuleHandle,
        property: CSSPropertyID,
        value: CSSValueID,
    ) {
        if !CSS_REGISTRY.HasBuiltin(property) {
            return;
        }
        let CSSPropertyValueSetRuleHandle::Mutable(set) = set else {
            self.unsupported("immutable-declaration-cache");
            return;
        };
        set.borrow_mut()
            .SetLonghandPropertyValue(property, css_values::identifier(value));
    }

    // cpp: MutableCSSPropertyValueSet::SetProperty(id, value, important).
    pub(super) fn SetProperty(
        &self,
        set: &CSSPropertyValueSetRuleHandle,
        property: CSSPropertyID,
        value: &ValueRef,
        important: bool,
    ) {
        let CSSPropertyValueSetRuleHandle::Mutable(set) = set else {
            self.unsupported("base:immutable-declaration-cache");
            return;
        };
        set.borrow_mut()
            .SetProperty(property, value.clone(), important);
    }

    /// Element::AddPropertyToPresentationAttributeStyle(String).
    ///
    /// Presentation attributes are parsed as the CSS longhand they synthesize
    /// and retained in the same mutable property-set owner that
    /// StyleResolver::MatchPresentationalHints transfers at author-hint
    /// origin. Invalid attribute values are ignored by the source parser.
    fn AddPresentationAttributeProperty(
        &self,
        properties: &CSSPropertyValueSetRuleHandle,
        property: CSSPropertyID,
        value: &str,
    ) {
        if !CSS_REGISTRY.HasBuiltin(property) {
            return;
        }
        let Ok(parsed) = style_parser::property_parser::ParseProperty(
            property,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLStandardMode,
        ) else {
            return;
        };
        let CSSPropertyValueSetRuleHandle::Mutable(properties) = properties else {
            self.unsupported("base:immutable-presentation-attribute-style");
            return;
        };
        let mut properties = properties.borrow_mut();
        for parsed_property in parsed {
            properties.SetLonghandProperty(parsed_property);
        }
    }

    /// cpp: HTMLElement::AddHTMLLengthToStyle (html_element.cc:3988-4011).
    ///
    /// ParseDimensionValue reads the leading number and ignores trailing
    /// garbage (`148px` is 148 pixels); relative `*` dimensions are dropped,
    /// percentages kept only where allowed. The value is then added as a px
    /// or % length to the presentation-attribute style.
    fn AddHTMLLengthPresentationAttribute(
        &self,
        properties: &CSSPropertyValueSetRuleHandle,
        property: CSSPropertyID,
        value: &str,
        allow_percentage: bool,
        allow_zero: bool,
    ) {
        let Some((number, dimension_type)) = ParseDimensionValue(value) else {
            return;
        };
        let css_value = match dimension_type {
            HTMLDimensionType::kRelative => return,
            HTMLDimensionType::kPercentage if !allow_percentage => return,
            HTMLDimensionType::kPercentage => format!("{number}%"),
            HTMLDimensionType::kAbsolute => format!("{number}px"),
        };
        if number == 0.0 && !allow_zero {
            return;
        }
        self.AddPresentationAttributeProperty(properties, property, &css_value);
    }

    // cpp: html_body_element.cc:63-68, html_table_element.cc:345-346,
    // html_table_part_element.cc:41-58, html_table_col_element.cc:46-60.
    fn SupportsHTMLBackground(element_name: &str) -> bool {
        matches!(
            element_name,
            "body" | "table" | "col" | "colgroup" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
        )
    }

    // cpp: third_party/blink/renderer/core/html/html_element.cc:4131-4151.
    // The attribute is a URL, not CSS source. Keep the authored URL beside
    // the completed one for CSSOM and ordinary style image resolution.
    fn AddHTMLBackgroundImageToStyle(
        &self,
        properties: &CSSPropertyValueSetRuleHandle,
        value: &str,
    ) {
        let url = value.trim_ascii();
        if url.is_empty() {
            return;
        }
        let resolved = self.document.StyleSheets().ParserEnvironment().urls.Resolve(url);
        let image = css_values::image_from_url_data(css_values::CSSUrlData::new(
            foundation::String::from(url),
            css_values::KURL::FromString(resolved.as_str()),
        ));
        self.SetProperty(properties, CSSPropertyID::kBackgroundImage, &image, false);
    }

    fn HTMLPresentationAttributeApplies(element_name: &str, attribute_name: &str) -> bool {
        if attribute_name == "background" {
            return Self::SupportsHTMLBackground(element_name);
        }
        if matches!(
            attribute_name,
            "align" | "contenteditable" | "hidden" | "lang" | "dir" | "draggable"
        ) {
            return true;
        }
        match element_name {
            "br" => attribute_name == "clear",
            "body" => matches!(
                attribute_name,
                "marginwidth"
                    | "leftmargin"
                    | "marginheight"
                    | "topmargin"
                    | "bgcolor"
                    | "text"
            ),
            "table" => matches!(
                attribute_name,
                "width"
                    | "height"
                    | "bgcolor"
                    | "valign"
                    | "align"
                    | "cellspacing"
                    | "border"
                    | "bordercolor"
                    | "frame"
                    | "rules"
            ),
            "thead" | "tbody" | "tfoot" | "tr" => matches!(
                attribute_name,
                "bgcolor" | "valign" | "align" | "height"
            ),
            "td" | "th" => matches!(
                attribute_name,
                "bgcolor" | "valign" | "align" | "height" | "width" | "nowrap"
            ),
            "font" => matches!(attribute_name, "size" | "color" | "face"),
            "img" => matches!(
                attribute_name,
                "width" | "height" | "border" | "vspace" | "hspace" | "align" | "valign"
            ),
            "video" | "canvas" => matches!(attribute_name, "width" | "height"),
            "iframe" => matches!(attribute_name, "width" | "height" | "align" | "frameborder"),
            _ => false,
        }
    }

    fn ApplyAspectRatioToStyle(
        &self,
        properties: &CSSPropertyValueSetRuleHandle,
        element_name: &str,
        width: &str,
        height: &str,
    ) {
        // HTMLCanvasElement::CollectStyleForPresentationAttribute
        // (html_canvas_element.cc:1466-1488) maps the integer pair to
        // aspect-ratio only (html_element.cc:1104-1131).
        let dimension = |value: &str| {
            if element_name == "canvas" {
                style_contracts::html_parser_idioms::ParseHTMLNonNegativeInteger(value).map(f64::from)
            } else {
                HTMLAbsoluteDimension(value)
            }
        };
        let (Some(width), Some(height)) = (dimension(width), dimension(height)) else {
            return;
        };
        self.AddPresentationAttributeProperty(
            properties,
            CSSPropertyID::kAspectRatio,
            &format!("auto {width} / {height}"),
        );
    }

    // HTMLImageElement::CollectExtraStyleForPresentationAttribute
    // (html_image_element.cc:221-252). These hints follow the img attributes
    // and remain subject to the author cascade.
    fn CollectPictureSourceStyle(
        &self,
        source: style_contracts::style_document::StyleNode<'_>,
        properties: &CSSPropertyValueSetRuleHandle,
    ) {
        let width = source.FindAttribute("width").map(|a| a.value.as_str());
        let height = source.FindAttribute("height").map(|a| a.value.as_str());
        if width.is_none() && height.is_none() {
            return;
        }
        for (property, value) in [(CSSPropertyID::kWidth, width), (CSSPropertyID::kHeight, height)] {
            if let Some(value) = value {
                self.AddHTMLLengthPresentationAttribute(properties, property, value, true, true);
            } else {
                self.SetLonghandProperty(properties, property, CSSValueID::kAuto);
            }
        }
        if let (Some(width), Some(height)) = (width, height) {
            self.ApplyAspectRatioToStyle(properties, "img", width, height);
        } else {
            self.SetLonghandProperty(properties, CSSPropertyID::kAspectRatio, CSSValueID::kAuto);
        }
    }

    fn CollectHTMLPresentationAttribute(
        &self,
        element_name: &str,
        attribute_name: &str,
        value: &str,
        other_attribute: &dyn Fn(&str) -> Option<String>,
        properties: &CSSPropertyValueSetRuleHandle,
    ) {
        let length = |this: &Self, property, percentages, zero| {
            this.AddHTMLLengthPresentationAttribute(properties, property, value, percentages, zero)
        };
        if attribute_name == "background" && Self::SupportsHTMLBackground(element_name) {
            self.AddHTMLBackgroundImageToStyle(properties, value);
            return;
        }
        if attribute_name == "lang" {
            // html_element.cc:455-460, element.cc:12683-12715. Language is
            // an inherited CSS string. Empty explicitly resets the locale.
            if value.is_empty() {
                self.SetLonghandProperty(properties, CSSPropertyID::kWebkitLocale, CSSValueID::kAuto);
            } else {
                let language = css_values::string(foundation::String::from(value));
                self.SetProperty(properties, CSSPropertyID::kWebkitLocale, &language, false);
            }
            return;
        }
        // cpp: core/html/html_element.cc:384-412. Editing reads the resolved
        // UserModify value, so contenteditable must enter the ordinary
        // presentation-hint cascade instead of being reinterpreted by DOM or
        // Interaction after style resolution.
        if attribute_name == "contenteditable" {
            let value = value.to_ascii_lowercase();
            let user_modify = if value.is_empty() || value == "true" {
                Some(CSSValueID::kReadWrite)
            } else if value == "plaintext-only" {
                Some(CSSValueID::kReadWritePlaintextOnly)
            } else if value == "false" {
                Some(CSSValueID::kReadOnly)
            } else {
                None
            };
            if let Some(user_modify) = user_modify {
                self.SetLonghandProperty(properties, CSSPropertyID::kWebkitUserModify, user_modify);
                if user_modify != CSSValueID::kReadOnly {
                    self.SetLonghandProperty(
                        properties,
                        CSSPropertyID::kOverflowWrap,
                        CSSValueID::kBreakWord,
                    );
                    self.SetLonghandProperty(
                        properties,
                        CSSPropertyID::kWebkitLineBreak,
                        CSSValueID::kAfterWhiteSpace,
                    );
                }
            }
            return;
        }
        // cpp: core/html/html_br_element.cc:34-50. `all` is the legacy
        // synonym for CSS `both`; every other non-empty token is parsed by the
        // ordinary clear property parser at the presentation-hint origin.
        if element_name == "br" && attribute_name == "clear" && !value.is_empty() {
            self.AddPresentationAttributeProperty(
                properties,
                CSSPropertyID::kClear,
                if value.eq_ignore_ascii_case("all") {
                    "both"
                } else {
                    value
                },
            );
            return;
        }
        if element_name == "body" {
            match attribute_name {
                "marginwidth" | "leftmargin" => {
                    length(self, CSSPropertyID::kMarginRight, true, true);
                    length(self, CSSPropertyID::kMarginLeft, true, true);
                    return;
                }
                "marginheight" | "topmargin" => {
                    length(self, CSSPropertyID::kMarginBottom, true, true);
                    length(self, CSSPropertyID::kMarginTop, true, true);
                    return;
                }
                "bgcolor" => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kBackgroundColor,
                        value,
                    );
                    return;
                }
                "text" => {
                    self.AddPresentationAttributeProperty(properties, CSSPropertyID::kColor, value);
                    return;
                }
                _ => {}
            }
        }

        if element_name == "table" {
            match attribute_name {
                "width" => {
                    length(self, CSSPropertyID::kWidth, true, false);
                    return;
                }
                "height" => {
                    length(self, CSSPropertyID::kHeight, true, true);
                    return;
                }
                "border" => {
                    let width = value.trim().parse::<u32>().unwrap_or(1);
                    for property in [
                        CSSPropertyID::kBorderTopWidth,
                        CSSPropertyID::kBorderRightWidth,
                        CSSPropertyID::kBorderBottomWidth,
                        CSSPropertyID::kBorderLeftWidth,
                    ] {
                        self.AddPresentationAttributeProperty(
                            properties,
                            property,
                            &format!("{width}px"),
                        );
                    }
                    return;
                }
                "bordercolor" => {
                    if !value.is_empty() {
                        for property in [
                            CSSPropertyID::kBorderTopColor,
                            CSSPropertyID::kBorderRightColor,
                            CSSPropertyID::kBorderBottomColor,
                            CSSPropertyID::kBorderLeftColor,
                        ] {
                            self.AddPresentationAttributeProperty(properties, property, value);
                        }
                    }
                    return;
                }
                "bgcolor" => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kBackgroundColor,
                        value,
                    );
                    return;
                }
                "valign" => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kVerticalAlign,
                        value,
                    );
                    return;
                }
                "cellspacing" => {
                    length(
                        self,
                        CSSPropertyID::kWebkitBorderHorizontalSpacing,
                        false,
                        true,
                    );
                    length(
                        self,
                        CSSPropertyID::kWebkitBorderVerticalSpacing,
                        false,
                        true,
                    );
                    return;
                }
                "align" => {
                    if value.eq_ignore_ascii_case("center") {
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kMarginInlineStart,
                            "auto",
                        );
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kMarginInlineEnd,
                            "auto",
                        );
                    } else {
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kFloat,
                            value,
                        );
                    }
                    return;
                }
                _ => {}
            }
        }

        if matches!(
            element_name,
            "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
        ) {
            match attribute_name {
                "bgcolor" => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kBackgroundColor,
                        value,
                    );
                    return;
                }
                "valign" => {
                    let value = if value.eq_ignore_ascii_case("middle") {
                        "middle"
                    } else {
                        value
                    };
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kVerticalAlign,
                        value,
                    );
                    return;
                }
                "align" => {
                    let value = if value.eq_ignore_ascii_case("middle")
                        || value.eq_ignore_ascii_case("center")
                    {
                        "-webkit-center"
                    } else if value.eq_ignore_ascii_case("left") {
                        "-webkit-left"
                    } else if value.eq_ignore_ascii_case("right") {
                        "-webkit-right"
                    } else {
                        value
                    };
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kTextAlign,
                        value,
                    );
                    return;
                }
                "height" => {
                    length(
                        self,
                        CSSPropertyID::kHeight,
                        true,
                        element_name != "td" && element_name != "th",
                    );
                    return;
                }
                "width" if matches!(element_name, "td" | "th") => {
                    length(self, CSSPropertyID::kWidth, true, false);
                    return;
                }
                "nowrap" if matches!(element_name, "td" | "th") => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kWhiteSpaceCollapse,
                        "collapse",
                    );
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kTextWrapMode,
                        "nowrap",
                    );
                    return;
                }
                _ => {}
            }
        }

        if element_name == "font" {
            match attribute_name {
                "color" => {
                    self.AddPresentationAttributeProperty(properties, CSSPropertyID::kColor, value);
                    return;
                }
                "face" if !value.is_empty() => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kFontFamily,
                        value,
                    );
                    return;
                }
                "size" => {
                    if let Some(keyword) =
                        style_contracts::values::CssValueFromFontSizeNumber(value.as_bytes())
                    {
                        self.SetLonghandProperty(properties, CSSPropertyID::kFontSize, keyword);
                    }
                    return;
                }
                _ => {}
            }
        }

        // cpp: core/html/html_iframe_element.cc:172-208.
        // Iframe dimensions are ordinary author-origin presentation hints.
        // Keeping them in the retained presentation declaration set lets
        // author CSS override the attributes and gives LayoutNG the canonical
        // ComputedStyle height instead of falling back to the 300x150 replaced
        // element default.
        if element_name == "iframe" {
            match attribute_name {
                "width" => {
                    length(self, CSSPropertyID::kWidth, true, true);
                    return;
                }
                "height" => {
                    length(self, CSSPropertyID::kHeight, true, true);
                    return;
                }
                "align" => {
                    let lower = value.to_ascii_lowercase();
                    if matches!(lower.as_str(), "left" | "right") {
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kFloat,
                            &lower,
                        );
                    }
                    let vertical = match lower.as_str() {
                        "absmiddle" | "abscenter" => Some("middle"),
                        "absbottom" => Some("bottom"),
                        "left" | "right" | "top" => Some("top"),
                        "middle" | "center" => Some("-webkit-baseline-middle"),
                        "bottom" => Some("baseline"),
                        "texttop" => Some("text-top"),
                        _ => None,
                    };
                    if let Some(vertical) = vertical {
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kVerticalAlign,
                            vertical,
                        );
                    }
                    return;
                }
                "frameborder" => {
                    if value.trim().parse::<i32>().unwrap_or(0) == 0 {
                        for property in [
                            CSSPropertyID::kBorderTopWidth,
                            CSSPropertyID::kBorderRightWidth,
                            CSSPropertyID::kBorderBottomWidth,
                            CSSPropertyID::kBorderLeftWidth,
                        ] {
                            self.AddPresentationAttributeProperty(properties, property, "0px");
                        }
                    }
                    return;
                }
                _ => {}
            }
        }

        if matches!(element_name, "img" | "video" | "canvas") {
            // cpp: core/html/media/html_video_element.cc:318-340 and
            // core/html/html_image_element.cc
            // HTMLImageElement::CollectStyleForPresentationAttribute: each of
            // width/height also maps both attributes to `aspect-ratio: auto
            // w / h` (HTMLElement::ApplyAspectRatioToStyle) when the other one
            // is present.
            match attribute_name {
                "width" => {
                    if element_name != "canvas" {
                        length(self, CSSPropertyID::kWidth, true, true);
                    }
                    if let Some(height) = other_attribute("height") {
                        self.ApplyAspectRatioToStyle(properties, element_name, value, &height);
                    }
                    return;
                }
                "height" => {
                    if element_name != "canvas" {
                        length(self, CSSPropertyID::kHeight, true, true);
                    }
                    if let Some(width) = other_attribute("width") {
                        self.ApplyAspectRatioToStyle(properties, element_name, &width, value);
                    }
                    return;
                }
                _ => {}
            }
        }

        if element_name == "img" {
            match attribute_name {
                "vspace" => {
                    length(self, CSSPropertyID::kMarginTop, true, true);
                    length(self, CSSPropertyID::kMarginBottom, true, true);
                    return;
                }
                "hspace" => {
                    length(self, CSSPropertyID::kMarginLeft, true, true);
                    length(self, CSSPropertyID::kMarginRight, true, true);
                    return;
                }
                "border" => {
                    let width = value.trim().parse::<u32>().unwrap_or(0);
                    for side in ["top", "right", "bottom", "left"] {
                        let (width_property, style_property) = match side {
                            "top" => (
                                CSSPropertyID::kBorderTopWidth,
                                CSSPropertyID::kBorderTopStyle,
                            ),
                            "right" => (
                                CSSPropertyID::kBorderRightWidth,
                                CSSPropertyID::kBorderRightStyle,
                            ),
                            "bottom" => (
                                CSSPropertyID::kBorderBottomWidth,
                                CSSPropertyID::kBorderBottomStyle,
                            ),
                            _ => (
                                CSSPropertyID::kBorderLeftWidth,
                                CSSPropertyID::kBorderLeftStyle,
                            ),
                        };
                        self.AddPresentationAttributeProperty(
                            properties,
                            width_property,
                            &format!("{width}px"),
                        );
                        self.AddPresentationAttributeProperty(properties, style_property, "solid");
                    }
                    return;
                }
                "align" => {
                    let lower = value.to_ascii_lowercase();
                    if matches!(lower.as_str(), "left" | "right") {
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kFloat,
                            &lower,
                        );
                    }
                    let vertical = match lower.as_str() {
                        "absmiddle" | "abscenter" => Some("middle"),
                        "absbottom" => Some("bottom"),
                        "left" | "right" | "top" => Some("top"),
                        "middle" | "center" => Some("-webkit-baseline-middle"),
                        "bottom" => Some("baseline"),
                        "texttop" => Some("text-top"),
                        _ => None,
                    };
                    if let Some(vertical) = vertical {
                        self.AddPresentationAttributeProperty(
                            properties,
                            CSSPropertyID::kVerticalAlign,
                            vertical,
                        );
                    }
                    return;
                }
                "valign" => {
                    self.AddPresentationAttributeProperty(
                        properties,
                        CSSPropertyID::kVerticalAlign,
                        value,
                    );
                    return;
                }
                _ => {}
            }
        }

        if attribute_name == "align" {
            self.AddPresentationAttributeProperty(
                properties,
                CSSPropertyID::kTextAlign,
                if value.eq_ignore_ascii_case("middle") {
                    "center"
                } else {
                    value
                },
            );
        }
    }

    /// MathMLElement::CollectStyleForPresentationAttribute(scriptlevel).
    ///
    /// Blink first validates the unsigned payload and then lets the CSS
    /// math-depth parser consume either the absolute integer or add(integer).
    fn MathMLScriptLevelPropertyValue(value: &str) -> Option<String> {
        let bytes = value.as_bytes();
        if bytes
            .first()
            .is_some_and(|byte| *byte == b'+' || *byte == b'-')
        {
            // Preserve the fixed source's validation slice: after detecting a
            // sign it validates the final code unit before constructing add()
            // from the original attribute text. The property parser remains
            // the authority for the complete signed integer.
            let last = value.chars().next_back()?;
            last.to_digit(10)?;
            Some(format!("add({value})"))
        } else {
            value.parse::<u32>().ok()?;
            Some(value.to_owned())
        }
    }

    /// MathMLElement::ParseMathLength.
    ///
    /// The source returns the parsed CSSPrimitiveValue to both presentation
    /// hint collection and custom-style conversion. Keeping that primitive as
    /// the shared owner avoids reparsing the element-specific attributes with a
    /// broader width/height grammar.
    fn MathMLAttributePrimitiveValue(
        &self,
        element: usize,
        attribute_name: &str,
        allow_percentages: bool,
        nonnegative: bool,
    ) -> Option<ValueRef> {
        let attribute = self
            .document
            .Query(element).node
            .FindAttribute(attribute_name)?;
        let parsed = style_parser::property_parser::ParseProperty(
            CSSPropertyID::kTop,
            &foundation::String::from(attribute.value.as_str()),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .ok()?;
        let [property] = parsed.as_slice() else {
            return None;
        };
        let CSSValuePayload::kNumericLiteralClass(value) = property.Value().Payload() else {
            // ParseMathLength rejects CSSMathFunctionValue after parsing.
            return None;
        };
        if nonnegative && value.DoubleValue() < 0.0 {
            return None;
        }
        if value.GetType() == UnitType::kPercentage && !allow_percentages {
            return None;
        }
        Some(property.ValueRef())
    }

    fn SetMathMLLengthPresentationAttribute(
        &self,
        properties: &CSSPropertyValueSetRuleHandle,
        property: CSSPropertyID,
        value: ValueRef,
    ) {
        if !CSS_REGISTRY.HasBuiltin(property) {
            return;
        }
        let CSSPropertyValueSetRuleHandle::Mutable(properties) = properties else {
            self.unsupported("base:immutable-presentation-attribute-style");
            return;
        };
        properties
            .borrow_mut()
            .SetLonghandPropertyValue(property, value);
    }

    /// MathMLElement::ParseMathLength / AddMathLengthToComputedStyle.
    ///
    /// Blink parses these attributes with the strict CSS length-percentage
    /// grammar, rejects calculated values, then converts the retained primitive
    /// with the resolver state's CSSToLengthConversionData. Reuse the production
    /// longhand parser for the same token grammar and the existing typed length
    /// resolver for font/root/viewport/zoom conversion. Invalid attributes are
    /// ignored; a valid unit whose conversion owner is not available rejects the
    /// whole translated trial through `unsupported`.
    fn MathMLAttributeLength(
        &self,
        element: usize,
        attribute_name: &str,
        allow_percentages: bool,
        nonnegative: bool,
        state: &mut StyleResolverState,
    ) -> Option<Length> {
        let primitive = self.MathMLAttributePrimitiveValue(
            element,
            attribute_name,
            allow_percentages,
            nonnegative,
        )?;
        let CSSValuePayload::kNumericLiteralClass(value) = primitive.Payload() else {
            unreachable!("MathMLAttributePrimitiveValue retains only numeric literals")
        };
        let number = value.DoubleValue();
        let unit = value.GetType();
        if unit == UnitType::kPercentage {
            return Some(Length::Percent(number));
        }

        let builder = &mut state.builder;
        let mut resolver = style_builder::MathLengthResolver(
            CSSPropertyID::kInvalid,
            builder.GetFontDescription().ComputedSize(),
            self.collaborators.root_font_size,
            builder.EffectiveZoom(),
            self.media,
            Some(style_builder::CurrentComputedLineHeight(builder)),
            self.collaborators.root_style.as_ref().map(|style| {
                let style = unsafe { &*style.Get() };
                style.ComputedLineHeight() / style.EffectiveZoom()
            }),
        );
        let pixels = match crate::css_math_expression_node::CSSMathLengthResolver::ComputeLength(
            &mut resolver,
            number,
            unit,
        ) {
            Ok(value) => value,
            Err(_) => {
                self.unsupported("base:mathml-length-conversion");
                return None;
            }
        };
        match unit {
            UnitType::kEms | UnitType::kQuirkyEms => builder.SetHasEmUnits(),
            UnitType::kRems => builder.SetHasRootRelativeUnits(),
            UnitType::kViewportWidth
            | UnitType::kViewportHeight
            | UnitType::kViewportMin
            | UnitType::kViewportMax
            | UnitType::kSmallViewportWidth
            | UnitType::kSmallViewportHeight
            | UnitType::kLargeViewportWidth
            | UnitType::kLargeViewportHeight => builder.SetHasStaticViewportUnits(),
            UnitType::kDynamicViewportWidth | UnitType::kDynamicViewportHeight => {
                builder.SetHasDynamicViewportUnits()
            }
            _ => {}
        }
        Some(Length::Fixed(
            crate::css_value_clamping_utils::CSSValueClampingUtils::ClampLength(pixels),
        ))
    }
    // cpp: Element::PresentationAttributeStyle (element.cc) over
    // ComputePresentationAttributeStyle (presentation_attribute_style.cc:
    // 138-187). Blink keeps an element's presentation style in its
    // ElementData until an attribute changes, and shares HTML styles through
    // the PresentationAttributeCache keyed by tag name and attribute values.
    // Rechrom's resolver has no ElementData slot, so the document's
    // declaration cache keys the style by everything the build below reads
    // (namespace, tag name, the element's attributes except `style`, the
    // directionality hint and, for <svg>, IsOutermostSVG). An unchanged
    // element therefore gets the same property-set owner on every recalc, as
    // in Blink, and the MatchedPropertiesCache can match it again.
    pub(super) fn PresentationAttributeStyle(
        &self,
        element: usize,
    ) -> Option<RulePropertySetRef> {
        let cache = self.declarations.presentation_attributes.first()?;
        let view = self.document.Query(element);
        let node = view.node;
        let namespace = node.Namespace();
        // HasExtraStyleForPresentationAttribute (html_image_element.h:245,
        // presentation_attribute_style.cc:110). The cache key covers the
        // element's own attributes only, not the selected picture source.
        let source = view.PictureSource();
        if source.is_some() || (namespace != DOMNamespace::kHTML && namespace != DOMNamespace::kSVG) {
            return self.CreatePresentationAttributeStyle(element, source);
        }
        let direction = view.DirectionalityPresentationalHint();
        if namespace == DOMNamespace::kHTML
            && direction.is_none()
            && !node.AttributesWithoutUpdate().iter().any(|attribute| {
                attribute.namespace_uri.is_empty()
                    && Self::HTMLPresentationAttributeApplies(node.Name(), &attribute.local_name)
            })
        {
            return None;
        }
        // cpp: core/dom/presentation_attribute_style.cc:112-121. A relative
        // background URL depends on Document::BaseURL, outside the shared key.
        if namespace == DOMNamespace::kHTML
            && Self::SupportsHTMLBackground(node.Name())
            && node.AttributesWithoutUpdate().iter().any(|attribute| {
                attribute.namespace_uri.is_empty() && attribute.local_name == "background"
            })
        {
            return self.CreatePresentationAttributeStyle(element, None);
        }
        // SVGElement::CollectStyleForPresentationAttribute reads the
        // synchronized attributes; HTML reads AttributesWithoutUpdate. Only
        // the lazily synchronized `style` attribute differs, and it is not
        // part of the key.
        let attributes = if namespace == DOMNamespace::kSVG {
            node.Attributes()
        } else {
            node.AttributesWithoutUpdate()
        };
        let outermost_svg = namespace == DOMNamespace::kSVG
            && node.Name() == "svg"
            && style_computed::element::IsOutermostSVG(self.document, element);
        let key = PresentationAttributeCacheKey {
            namespace,
            tag_name: node.Name(),
            attributes,
            direction,
            outermost_svg,
        };
        let hash = key.Hash();
        if let Some(entry) = cache.borrow().Get(hash) {
            if entry.Matches(&key) {
                return entry.value.clone();
            }
            // cpp: presentation_attribute_style.cc:147-149: a colliding entry
            // disables caching for this element.
            return self.CreatePresentationAttributeStyle(element, None);
        }
        let clean_before = self.failures.borrow().is_empty();
        let style = self.CreatePresentationAttributeStyle(element, None);
        // A build that recorded an unsupported operation rejects the whole
        // resolution; never replay its partial style from the cache.
        if clean_before && self.failures.borrow().is_empty() {
            cache.borrow_mut()
                .Insert(hash, key.ToEntry(style.clone(), &self.declarations.owner));
        }
        style
    }

    fn CreatePresentationAttributeStyle(
        &self,
        element: usize,
        source: Option<style_contracts::style_document::StyleNode<'_>>,
    ) -> Option<RulePropertySetRef> {
        let view = self.document.Query(element);
        let node = view.node;
        let has_html_presentation_attribute = node.Namespace() == DOMNamespace::kHTML
            && node.AttributesWithoutUpdate().iter().any(|attribute| {
                attribute.namespace_uri.is_empty()
                    && Self::HTMLPresentationAttributeApplies(node.Name(), &attribute.local_name)
            });
        if node.Namespace() == DOMNamespace::kHTML
            && source.is_none()
            && !has_html_presentation_attribute
            && view.DirectionalityPresentationalHint().is_none()
        {
            return None;
        }
        let properties = self.NewMutableCSSPropertyValueSet(
            CSSParserMode::kHTMLStandardMode,
        );
        // Chromium HTMLElement::CollectStyleForPresentationAttribute,
        // html_element.cc:412-420 (6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
        // hidden is an HTML presentation hint, not an unoverrideable UA rule
        // or an attachment override. MatchPresentationalHints supplies its
        // cascade origin; canonical ComputedStyle owns the resulting display.
        if node.Namespace() == DOMNamespace::kHTML {
            for attribute in node
                .AttributesWithoutUpdate()
                .iter()
                .filter(|attribute| attribute.namespace_uri.is_empty())
            {
                if attribute.local_name == "hidden" {
                    let (property, value) = if attribute.value.eq_ignore_ascii_case("until-found") {
                        (CSSPropertyID::kContentVisibility, CSSValueID::kHidden)
                    } else {
                        (CSSPropertyID::kDisplay, CSSValueID::kNone)
                    };
                    self.SetLonghandProperty(properties.as_ref(), property, value);
                    continue;
                }
                self.CollectHTMLPresentationAttribute(
                    node.Name(),
                    &attribute.local_name,
                    &attribute.value,
                    &|name| {
                        node.AttributesWithoutUpdate()
                            .iter()
                            .find(|other| other.namespace_uri.is_empty() && other.local_name == name)
                            .map(|other| other.value.to_string())
                    },
                    &properties,
                );
            }
            if let Some(source) = source {
                self.CollectPictureSourceStyle(source, &properties);
            }
        }
        if node.Namespace() == DOMNamespace::kSVG {
            // SVGElement::CollectStyleForPresentationAttribute feeds the same
            // retained property-set owner as other presentational hints. Do
            // not bypass MatchPresentationalHints or repair fill/stroke after
            // the cascade: author rules must override these declarations.
            if let CSSPropertyValueSetRuleHandle::Mutable(set) = properties.as_ref() {
                let mut set = set.borrow_mut();
                for property in crate::svg_presentation_attributes::CollectPresentationAttributes(
                    self.document,
                    element,
                ) {
                    set.SetLonghandProperty(property);
                }
            }
        } else if node.Namespace() == DOMNamespace::kMathML {
            // cpp: mathml/mathml_element.cc:36-124. These attributes synthesize
            // ordinary CSS declarations; their cascade position is owned by
            // MatchPresentationalHints rather than by MathML post-processing.
            if let Some(value) = node
                .FindAttribute("dir")
                .map(|attribute| attribute.value.as_str())
            {
                let direction = if value.eq_ignore_ascii_case("ltr") {
                    Some(CSSValueID::kLtr)
                } else if value.eq_ignore_ascii_case("rtl") {
                    Some(CSSValueID::kRtl)
                } else {
                    None
                };
                if let Some(direction) = direction {
                    self.SetLonghandProperty(
                        properties.as_ref(),
                        CSSPropertyID::kDirection,
                        direction,
                    );
                }
            }
            if let Some(value) = node
                .FindAttribute("mathsize")
                .map(|attribute| attribute.value.as_str())
            {
                let lower = value.to_ascii_lowercase();
                let disallowed = lower == "medium"
                    || lower.ends_with("large")
                    || lower.ends_with("small")
                    || lower == "smaller"
                    || lower == "larger"
                    || lower == "math";
                if !disallowed {
                    self.AddPresentationAttributeProperty(
                        properties.as_ref(),
                        CSSPropertyID::kFontSize,
                        value,
                    );
                }
            }
            for (attribute_name, property) in [
                ("mathbackground", CSSPropertyID::kBackgroundColor),
                ("mathcolor", CSSPropertyID::kColor),
            ] {
                if let Some(value) = node
                    .FindAttribute(attribute_name)
                    .map(|attribute| attribute.value.as_str())
                {
                    self.AddPresentationAttributeProperty(properties.as_ref(), property, value);
                }
            }
            if let Some(value) = node
                .FindAttribute("scriptlevel")
                .and_then(|attribute| Self::MathMLScriptLevelPropertyValue(&attribute.value))
            {
                self.AddPresentationAttributeProperty(
                    properties.as_ref(),
                    CSSPropertyID::kMathDepth,
                    &value,
                );
            }
            if let Some(value) = node
                .FindAttribute("displaystyle")
                .map(|attribute| attribute.value.as_str())
            {
                let math_style = if value.eq_ignore_ascii_case("false") {
                    Some(CSSValueID::kCompact)
                } else if value.eq_ignore_ascii_case("true") {
                    Some(CSSValueID::kNormal)
                } else {
                    None
                };
                if let Some(math_style) = math_style {
                    self.SetLonghandProperty(
                        properties.as_ref(),
                        CSSPropertyID::kMathStyle,
                        math_style,
                    );
                }
            }
            // cpp: mathml/mathml_token_element.cc:28-48. The legacy
            // mathvariant presentation hint is deliberately limited to
            // mathvariant=normal on <mi>.
            if node.Name() == "mi"
                && node
                    .FindAttribute("mathvariant")
                    .is_some_and(|attribute| attribute.value.eq_ignore_ascii_case("normal"))
            {
                self.SetLonghandProperty(
                    properties.as_ref(),
                    CSSPropertyID::kTextTransform,
                    CSSValueID::kNone,
                );
            }

            // cpp: mathml/mathml_space_element.cc:25-65 and
            // mathml/mathml_padded_element.cc:62-84. These element-specific
            // hints reuse ParseMathLength's strict, non-calculated,
            // non-percentage, nonnegative primitive. mspace height is the sum
            // of its height and depth attributes when both are valid.
            match node.Name() {
                "mspace" => {
                    if let Some(width) =
                        self.MathMLAttributePrimitiveValue(element, "width", false, true)
                    {
                        self.SetMathMLLengthPresentationAttribute(
                            properties.as_ref(),
                            CSSPropertyID::kWidth,
                            width,
                        );
                    }
                    let height = self.MathMLAttributePrimitiveValue(element, "height", false, true);
                    let depth = self.MathMLAttributePrimitiveValue(element, "depth", false, true);
                    match (height, depth) {
                        (Some(_), Some(_)) => {
                            let height = &node
                                .FindAttribute("height")
                                .expect("validated MathML height attribute exists")
                                .value;
                            let depth = &node
                                .FindAttribute("depth")
                                .expect("validated MathML depth attribute exists")
                                .value;
                            self.AddPresentationAttributeProperty(
                                properties.as_ref(),
                                CSSPropertyID::kHeight,
                                &format!("calc({height} + {depth})"),
                            );
                        }
                        (Some(value), None) | (None, Some(value)) => {
                            self.SetMathMLLengthPresentationAttribute(
                                properties.as_ref(),
                                CSSPropertyID::kHeight,
                                value,
                            );
                        }
                        (None, None) => {}
                    }
                }
                "mpadded" => {
                    if let Some(width) =
                        self.MathMLAttributePrimitiveValue(element, "width", false, true)
                    {
                        self.SetMathMLLengthPresentationAttribute(
                            properties.as_ref(),
                            CSSPropertyID::kWidth,
                            width,
                        );
                    }
                }
                _ => {}
            }
        } else if let Some(direction) = self
            .document
            .Query(element).DirectionalityPresentationalHint()
        {
            self.SetLonghandProperty(
                properties.as_ref(),
                CSSPropertyID::kDirection,
                match direction {
                    TextDirection::kLtr => CSSValueID::kLtr,
                    TextDirection::kRtl => CSSValueID::kRtl,
                },
            );
        }
        (!self.PropertyValueSetIsEmpty(properties.as_ref())).then_some(properties)
    }
    pub(super) fn AdditionalPresentationAttributeStyle(
        &self,
        element: usize,
    ) -> Option<RulePropertySetRef> {
        let cache = self.declarations.table_cell_padding.first()?;
        let node = self.document.Query(element).node;
        if node.Namespace() != DOMNamespace::kHTML || !matches!(node.Name(), "td" | "th") {
            return None;
        }
        // HTMLTableCellElement::AdditionalPresentationAttributeStyle reads
        // the nearest table's shared cell style. Build the same author-hint
        // declaration owner for this resolution; no layout or flattened style
        // representation crosses the package boundary.
        let mut ancestor = self.document.FlatTreeParentElement(element);
        let table = loop {
            let index = ancestor?;
            let candidate = self.document.Query(index).node;
            if candidate.IsHTMLElement("table") {
                break candidate;
            }
            ancestor = self.document.FlatTreeParentElement(index);
        };
        let padding = table
            .FindAttribute("cellpadding")
            .and_then(|attribute| attribute.value.trim().parse::<u32>().ok())
            .unwrap_or(1);
        if padding == 0 {
            return None;
        }
        // cpp: HTMLTableElement::AdditionalCellStyle / CreateSharedCellStyle
        // (html_table_element.cc) keep one shared cell style per table
        // (shared_cell_style_), rebuilt only when cellpadding changes; it depends on the padding alone, so the document keeps one
        // owner per padding value and every cell gets the same one.
        if let Some(shared) = cache.borrow().get(&padding) {
            return Some(shared.clone());
        }
        let properties = self.NewMutableCSSPropertyValueSet(
            CSSParserMode::kHTMLQuirksMode,
        );
        for property in [
            CSSPropertyID::kPaddingTop,
            CSSPropertyID::kPaddingRight,
            CSSPropertyID::kPaddingBottom,
            CSSPropertyID::kPaddingLeft,
        ] {
            self.AddPresentationAttributeProperty(&properties, property, &format!("{padding}px"));
        }
        let properties = (!self.PropertyValueSetIsEmpty(&properties)).then_some(properties);
        if let Some(shared) = &properties {
            cache.borrow_mut()
                .insert(padding, shared.clone());
        }
        properties
    }

    // cpp: MathMLSpaceElement / MathMLPaddedElement::AddMathBaselineIfNeeded and siblings
    // (mathml_element.cc:186-196, mathml_space_element.cc:14-22, mathml_padded_element.cc:15-52,
    // mathml_fraction_element.cc:16-22, mathml_operator_element.cc:255-289).
    pub(super) fn AddMathPropertyIfNeeded(
        &self,
        element: usize,
        state: &mut StyleResolverState,
        property: MathMLProperty,
    ) {
        use MathMLProperty::*;
        let (attribute, allow_percentages, nonnegative) = match property {
            Baseline => ("height", false, true),
            PaddedDepth => ("depth", false, true),
            PaddedLSpace => ("lspace", false, true),
            PaddedVOffset => ("voffset", false, false),
            FractionBarThickness => ("linethickness", true, false),
            LSpace => ("lspace", true, false),
            RSpace => ("rspace", true, false),
            MinSize => ("minsize", true, false),
            MaxSize => ("maxsize", true, false),
        };
        let Some(length) =
            self.MathMLAttributeLength(element, attribute, allow_percentages, nonnegative, state)
        else {
            return;
        };
        match property {
            Baseline => state.builder.SetMathBaselineOwned(length),
            PaddedDepth => state.builder.SetMathPaddedDepthOwned(length),
            PaddedLSpace | LSpace => state.builder.SetMathLSpaceOwned(length),
            PaddedVOffset => state.builder.SetMathPaddedVOffsetOwned(length),
            FractionBarThickness => state.builder.SetMathFractionBarThicknessOwned(length),
            RSpace => state.builder.SetMathRSpaceOwned(length),
            MinSize => state.builder.SetMathMinSizeOwned(length),
            MaxSize => state.builder.SetMathMaxSizeOwned(length),
        }
    }
}

/// cpp: core/dom/presentation_attribute_style.cc:48-74,138-187
/// (PresentationAttributeCacheKey / PresentationAttributeCache): the
/// document's presentation-attribute styles keyed by what building one reads
/// (see StyleResolver::PresentationAttributeStyle). One entry per hash, a
/// colliding key is not cached, and the cache is cleared past
/// kPresentationAttributeCacheMaximumSize entries, as in Blink.
pub(super) struct PresentationAttributeCache {
    entries: std::collections::HashMap<
        u64, PresentationAttributeCacheEntry, std::hash::RandomState, MemoryAllocator,
    >,
}

pub(super) struct PresentationAttributeCacheEntry {
    namespace: DOMNamespace,
    tag_name: AllocatedString,
    // (namespace URI, local name, value) of every attribute but `style`, in
    // attribute order (later presentation hints override earlier ones).
    attributes: Vec<(AllocatedString, AllocatedString, AllocatedString), MemoryAllocator>,
    direction: Option<TextDirection>,
    outermost_svg: bool,
    pub(super) value: Option<RulePropertySetRef>,
}

struct PresentationAttributeCacheKey<'k> {
    namespace: DOMNamespace,
    tag_name: &'k str,
    attributes: &'k [style_contracts::values::DOMAttribute],
    direction: Option<TextDirection>,
    outermost_svg: bool,
}

fn IsStyleAttribute(attribute: &style_contracts::values::DOMAttribute) -> bool {
    attribute.namespace_uri.is_empty() && attribute.local_name == "style"
}

impl PresentationAttributeCacheKey<'_> {
    fn KeyAttributes(&self) -> impl Iterator<Item = &style_contracts::values::DOMAttribute> {
        self.attributes.iter().filter(|attribute| !IsStyleAttribute(attribute))
    }

    // cpp: presentation_attribute_style.cc:93-101
    // ComputePresentationAttributeCacheHash.
    fn Hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.namespace as u8).hash(&mut hasher);
        self.tag_name.hash(&mut hasher);
        for attribute in self.KeyAttributes() {
            attribute.namespace_uri.hash(&mut hasher);
            attribute.local_name.hash(&mut hasher);
            attribute.value.hash(&mut hasher);
        }
        self.direction
            .map(|direction| direction == TextDirection::kLtr)
            .hash(&mut hasher);
        self.outermost_svg.hash(&mut hasher);
        hasher.finish()
    }

    fn ToEntry(
        &self,
        value: Option<RulePropertySetRef>,
        owner: &MemoryAllocator,
    ) -> PresentationAttributeCacheEntry {
        let mut attributes = Vec::with_capacity_in(self.attributes.len(), owner.clone());
        attributes.extend(self.KeyAttributes().map(|attribute| {
            (
                AllocatedString::copy_in(&attribute.namespace_uri, owner),
                AllocatedString::copy_in(&attribute.local_name, owner),
                AllocatedString::copy_in(&attribute.value, owner),
            )
        }));
        PresentationAttributeCacheEntry {
            namespace: self.namespace,
            tag_name: AllocatedString::copy_in(self.tag_name, owner),
            attributes,
            direction: self.direction,
            outermost_svg: self.outermost_svg,
            value,
        }
    }
}

impl PresentationAttributeCacheEntry {
    // cpp: presentation_attribute_style.cc:54-59 operator!= on the key.
    fn Matches(&self, key: &PresentationAttributeCacheKey<'_>) -> bool {
        self.namespace == key.namespace
            && self.tag_name == key.tag_name
            && self.direction == key.direction
            && self.outermost_svg == key.outermost_svg
            && self
                .attributes
                .iter()
                .map(|(namespace, name, value)| (namespace.as_str(), name.as_str(), value.as_str()))
                .eq(key.KeyAttributes().map(|attribute| {
                    (
                        attribute.namespace_uri.as_str(),
                        attribute.local_name.as_str(),
                        attribute.value.as_str(),
                    )
                }))
    }
}

impl PresentationAttributeCache {
    // cpp: presentation_attribute_style.cc:173
    // kPresentationAttributeCacheMaximumSize.
    const kMaximumSize: usize = 4096;

    pub(super) fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            entries: std::collections::HashMap::with_hasher_in(Default::default(), owner),
        }
    }

    fn Get(&self, hash: u64) -> Option<&PresentationAttributeCacheEntry> {
        self.entries.get(&hash)
    }

    // cpp: presentation_attribute_style.cc:172-184.
    fn Insert(&mut self, hash: u64, entry: PresentationAttributeCacheEntry) {
        if self.entries.len() > Self::kMaximumSize {
            self.entries.clear();
        }
        self.entries.insert(hash, entry);
    }
}