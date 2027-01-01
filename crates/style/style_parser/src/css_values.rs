// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Concrete CSSValue subclasses (core/css/css_*_value.h) for the property parser.
//! Rechrom glue: one module gathers the subclasses Blink keeps one file each.
//! Unparsed declarations retain token identity until computed-value substitution.
//! Unavailable derived classes remain uninhabited and report typed Unsupported.
#![allow(non_snake_case)]
use crate::css_numeric_literal_value::CSSNumericLiteralValue;
use crate::css_primitive_value::UnitType;
use crate::css_value::*;
use crate::css_value_keywords::GetCSSValueName;
use foundation::{AddFloatToHash, AddIntToHash, Color, ColorSpace, HashInt, HashInts, HueInterpolationMethod, String};
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use style_values::{CSSPropertyID, CSSValueID};
use foundation::{Length, LengthType};
use memory_allocator::MemoryAllocator;
use std::cell::OnceCell;
use std::rc::Rc;
use crate::css_property_value_set::MutablePropertySetRef;

mod counter_value;
pub use counter_value::{counter, CSSCounterValue};
mod scoped_keyword_value;
pub use scoped_keyword_value::{scoped_keyword, CSSScopedKeywordValue};

mod font_style_value;
pub use font_style_value::CSSFontStyleRangeValue;

pub type Value = CSSValue;
pub type PropertyValue = crate::css_property_value::CSSPropertyValue;

pub enum Unavailable {}

// The parsed and computed style computed image values share one typed URL owner.
pub use layout_style::css::css_url_data::{CSSUrlData, KURL};

// cpp: core/css/css_cursor_image_value.h:38-62; .cc:39-73.
#[derive(Clone)]
pub struct CSSCursorImageValue {
    pub image_value: ValueRef,
    pub hot_spot: gfx::Point,
    pub hot_spot_specified: bool,
}
impl CSSValueSubclass for CSSCursorImageValue {
    fn CustomCSSText(&self) -> String {
        let image = self.image_value.CssText().Utf8();
        if self.hot_spot_specified {
            String::from(format!("{} {} {}", image, self.hot_spot.x(), self.hot_spot.y()).as_str())
        } else {
            String::from(image.as_str())
        }
    }
    fn Equals(&self, other: &Self) -> bool {
        self.hot_spot_specified == other.hot_spot_specified
            && (!self.hot_spot_specified || self.hot_spot == other.hot_spot)
            && self.image_value == other.image_value
    }
}
pub fn cursor_image(
    image_value: ValueRef,
    hot_spot_specified: bool,
    hot_spot: gfx::Point,
) -> ValueRef {
    Value::Shared(CSSValuePayload::kCursorImageClass(
        CSSCursorImageValue {
            image_value,
            hot_spot_specified,
            hot_spot,
        },
    ))
}

// cpp: css_identifier_value.h:43-57; css_identifier_value.cc:30-42
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CSSIdentifierValue(pub CSSValueID);
impl CSSValueSubclass for CSSIdentifierValue {
    fn CustomCSSText(&self) -> String {
        String::from(GetCSSValueName(self.0))
    }
    fn Equals(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl CSSValueCustomHash for CSSIdentifierValue {
    fn CustomHash(&self) -> u32 {
        self.0 as u32
    }
}
// cpp: css_color.h:25-38; platform/graphics/color.cc:891-902,1022-1109.
// Production color consumer currently constructs legacy sRGB only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CSSColor(pub Color);
impl CSSValueSubclass for CSSColor {
    fn CustomCSSText(&self) -> String {
        let component = |value: f32, none: bool| {
            if none {
                "none".to_owned()
            } else {
                format!("{value}")
            }
        };
        let p0 = component(self.0.Param0(), self.0.Param0IsNone());
        let p1 = component(self.0.Param1(), self.0.Param1IsNone());
        let p2 = component(self.0.Param2(), self.0.Param2IsNone());
        let percent1 = if self.0.Param1IsNone() {
            "none".to_owned()
        } else {
            format!("{}%", self.0.Param1() * 100.0)
        };
        let percent2 = if self.0.Param2IsNone() {
            "none".to_owned()
        } else {
            format!("{}%", self.0.Param2() * 100.0)
        };
        let alpha = if self.0.AlphaIsNone() {
            " / none".to_owned()
        } else if self.0.IsOpaque() {
            std::string::String::new()
        } else {
            format!(" / {}", self.0.Alpha())
        };
        let text = match self.0.GetColorSpace() {
            ColorSpace::kSRGBLegacy => {
                let r = self.0.Param0().round() as u8;
                let g = self.0.Param1().round() as u8;
                let b = self.0.Param2().round() as u8;
                if self.0.IsOpaque() {
                    format!("rgb({r}, {g}, {b})")
                } else {
                    format!("rgba({r}, {g}, {b}, {})", self.0.Alpha())
                }
            }
            ColorSpace::kHSL => format!("hsl({p0} {percent1} {percent2}{alpha})"),
            ColorSpace::kHWB => format!("hwb({p0} {percent1} {percent2}{alpha})"),
            ColorSpace::kLab => format!("lab({p0} {p1} {p2}{alpha})"),
            ColorSpace::kLch => format!("lch({p0} {p1} {p2}{alpha})"),
            ColorSpace::kOklab => format!("oklab({p0} {p1} {p2}{alpha})"),
            ColorSpace::kOklch => format!("oklch({p0} {p1} {p2}{alpha})"),
            space => {
                let name = match space {
                    ColorSpace::kSRGB => "srgb",
                    ColorSpace::kSRGBLinear => "srgb-linear",
                    ColorSpace::kDisplayP3 => "display-p3",
                    ColorSpace::kDisplayP3Linear => "display-p3-linear",
                    ColorSpace::kA98RGB => "a98-rgb",
                    ColorSpace::kProPhotoRGB => "prophoto-rgb",
                    ColorSpace::kRec2020 => "rec2020",
                    ColorSpace::kRec2100Linear => "rec2100-linear",
                    ColorSpace::kXYZD50 => "xyz-d50",
                    ColorSpace::kXYZD65 => "xyz-d65",
                    ColorSpace::kNone => "srgb",
                    _ => unreachable!(),
                };
                format!("color({name} {p0} {p1} {p2}{alpha})")
            }
        };
        String::from(text.as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl CSSValueCustomHash for CSSColor {
    fn CustomHash(&self) -> u32 {
        let mut hash = HashInt(self.0.GetColorSpace() as u32);
        for value in [
            self.0.Param0(),
            self.0.Param1(),
            self.0.Param2(),
            self.0.Alpha(),
        ] {
            AddFloatToHash(&mut hash, value);
        }
        for none in [
            self.0.Param0IsNone(),
            self.0.Param1IsNone(),
            self.0.Param2IsNone(),
            self.0.AlphaIsNone(),
        ] {
            AddIntToHash(&mut hash, none as u32);
        }
        hash
    }
}
// cpp: css_value_pair.h:33-65; css_value_pair.cc:26-71
pub struct CSSValuePair {
    pub first: ValueRef,
    pub second: ValueRef,
    pub drop_identical: bool,
}

// cpp: css_light_dark_value_pair.h:16-31;
// css_light_dark_value_pair.cc:12-19. The pair deliberately remains a
// distinct CSSValue class even though its storage is CSSValuePair: resolver
// state must choose a branch from the element's used color scheme before
// ordinary color conversion.
pub struct CSSLightDarkValuePair {
    pair: CSSValuePair,
}

// core/css/css_relative_color_value.cc:16-73,101-108. Keep the
// origin and channel values unresolved until style conversion.
pub struct CSSRelativeColorValue {
    pub origin_color: ValueRef,
    pub color_interpolation_space: ColorSpace,
    pub channels: [ValueRef; 3],
    pub alpha: Option<ValueRef>,
}

impl CSSValueSubclass for CSSRelativeColorValue {
    fn CustomCSSText(&self) -> String {
        use ColorSpace::*;
        let space = match self.color_interpolation_space {
            kSRGBLegacy => "rgb",
            kHSL => "hsl",
            kHWB => "hwb",
            kLab => "lab",
            kLch => "lch",
            kOklab => "oklab",
            kOklch => "oklch",
            kSRGB => "srgb",
            kSRGBLinear => "srgb-linear",
            kDisplayP3 => "display-p3",
            kDisplayP3Linear => "display-p3-linear",
            kA98RGB => "a98-rgb",
            kProPhotoRGB => "prophoto-rgb",
            kRec2020 => "rec2020",
            kRec2100Linear => "rec2100-linear",
            kXYZD50 => "xyz-d50",
            kXYZD65 => "xyz-d65",
            kNone => unreachable!("relative color without a color space"),
        };
        let predefined = Color::IsPredefinedColorSpace(self.color_interpolation_space);
        let mut result = String::from(if predefined { "color" } else { space });
        result.push_str("(from ");
        result.push_str(&self.origin_color.CssText().Utf8());
        if predefined {
            result.push_str(" ");
            result.push_str(space);
        }
        for channel in &self.channels {
            result.push_str(" ");
            result.push_str(&channel.CssText().Utf8());
        }
        if let Some(alpha) = &self.alpha {
            result.push_str(" / ");
            result.push_str(&alpha.CssText().Utf8());
        }
        result.push_str(")");
        result
    }

    fn Equals(&self, other: &Self) -> bool {
        self.color_interpolation_space == other.color_interpolation_space
            && self.origin_color == other.origin_color
            && self.channels == other.channels
            && self.alpha == other.alpha
    }
}

impl CSSValueRandom for CSSRelativeColorValue {
    fn HasRandomFunctions(&self) -> bool {
        self.origin_color.HasRandomFunctions()
            || self.channels.iter().any(|value| value.HasRandomFunctions())
            || self
                .alpha
                .as_ref()
                .is_some_and(|value| value.HasRandomFunctions())
    }
}

pub fn relative_color(value: CSSRelativeColorValue) -> ValueRef {
    Value::Shared(CSSValuePayload::kRelativeColorClass(value))
}

// cpp: css_color_mix_value.h:20-78; css_color_mix_value.cc:14-67.
// Percentages remain typed CSS values so normalization happens at computed
// value time. The interpolation space and hue method are retained verbatim for
// computed-value color conversion.
pub struct CSSColorMixValue {
    pub color1: ValueRef,
    pub color2: ValueRef,
    pub percentage1: Option<ValueRef>,
    pub percentage2: Option<ValueRef>,
    pub color_interpolation_space: ColorSpace,
    pub hue_interpolation_method: HueInterpolationMethod,
}

impl CSSColorMixValue {
    // cpp: css_color_mix_value.cc:13-58. Keep an absent percentage
    // distinct from a provided expression that needs a length resolver.
    fn ComputePercentage(value: &ValueRef) -> Option<f64> {
        match value.Payload() {
            CSSValuePayload::kNumericLiteralClass(n) if n.GetType() == UnitType::kPercentage => {
                Some(n.DoubleValue())
            }
            CSSValuePayload::kMathFunctionClass(math) => math.GetValueIfKnown(),
            _ => None,
        }
    }

    pub fn NormalizePercentages(&self) -> Option<(f64, f64)> {
        let first = match &self.percentage1 {
            Some(value) => Some(Self::ComputePercentage(value)?),
            None => None,
        };
        let second = match &self.percentage2 {
            Some(value) => Some(Self::ComputePercentage(value)?),
            None => None,
        };
        let mut p1 = first.unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
        let mut p2 = second.unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
        if first.is_some() && second.is_none() {
            p2 = 1.0 - p1;
        } else if first.is_none() && second.is_some() {
            p1 = 1.0 - p2;
        }
        if p1 == 0.0 && p2 == 0.0 {
            return None;
        }
        let scale = p1 + p2;
        p1 /= scale;
        p2 /= scale;
        Some((if p1 == 0.0 { 1.0 } else { p2 }, scale.min(1.0)))
    }

    // cpp: css_color_mix_value.cc:69-95. Only literals participate
    // in omission/complement rules for the specified value.
    fn PercentageValuesForSerialization(&self) -> (Option<ValueRef>, Option<ValueRef>) {
        let literal = |value: &ValueRef| match value.Payload() {
            CSSValuePayload::kNumericLiteralClass(n) => Some(n.DoubleValue()),
            _ => None,
        };
        if let Some(first) = self.percentage1.as_ref().and_then(literal) {
            if first == 50.0 {
                if self.percentage2.is_none()
                    || self.percentage2.as_ref().and_then(literal) == Some(50.0)
                {
                    return (None, None);
                }
            } else if self.percentage2.is_none() {
                return (
                    self.percentage1.clone(),
                    Some(numeric(100.0 - first, UnitType::kPercentage)),
                );
            }
        } else if self.percentage1.is_none() {
            if let Some(second) = self.percentage2.as_ref().and_then(literal) {
                if second == 50.0 {
                    return (None, None);
                }
                return (
                    Some(numeric(100.0 - second, UnitType::kPercentage)),
                    self.percentage2.clone(),
                );
            }
        }
        (self.percentage1.clone(), self.percentage2.clone())
    }
}

impl CSSValueSubclass for CSSColorMixValue {
    fn CustomCSSText(&self) -> String {
        let (percentage1, percentage2) = self.PercentageValuesForSerialization();
        let mut text = String::from("color-mix(");
        // cpp: css_color_mix_value.cc:97-118. Omit the default space.
        if self.color_interpolation_space != ColorSpace::kOklab
            || self.hue_interpolation_method != HueInterpolationMethod::kShorter
        {
            text.push_str("in ");
            text.push_str(match self.color_interpolation_space {
                ColorSpace::kSRGB => "srgb",
                ColorSpace::kSRGBLinear => "srgb-linear",
                ColorSpace::kDisplayP3 => "display-p3",
                ColorSpace::kHSL => "hsl",
                ColorSpace::kHWB => "hwb",
                ColorSpace::kA98RGB => "a98-rgb",
                ColorSpace::kProPhotoRGB => "prophoto-rgb",
                ColorSpace::kRec2020 => "rec2020",
                ColorSpace::kLab => "lab",
                ColorSpace::kLch => "lch",
                ColorSpace::kOklab => "oklab",
                ColorSpace::kOklch => "oklch",
                ColorSpace::kXYZD50 => "xyz-d50",
                ColorSpace::kXYZD65 => "xyz-d65",
                _ => "oklab",
            });
            if Color::ColorSpaceHasHue(self.color_interpolation_space)
                && self.hue_interpolation_method != HueInterpolationMethod::kShorter
            {
                text.push_str(match self.hue_interpolation_method {
                    HueInterpolationMethod::kShorter => " shorter hue",
                    HueInterpolationMethod::kLonger => " longer hue",
                    HueInterpolationMethod::kIncreasing => " increasing hue",
                    HueInterpolationMethod::kDecreasing => " decreasing hue",
                });
            }
            text.push_str(", ");
        }
        text.push_str(&self.color1.CssText().Utf8());
        if let Some(value) = percentage1 {
            text.push_str(" ");
            text.push_str(&value.CssText().Utf8());
        }
        text.push_str(", ");
        text.push_str(&self.color2.CssText().Utf8());
        if let Some(value) = percentage2 {
            text.push_str(" ");
            text.push_str(&value.CssText().Utf8());
        }
        text.push_str(")");
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.color1.as_ref() == other.color1.as_ref()
            && self.color2.as_ref() == other.color2.as_ref()
            && self.percentage1.as_deref() == other.percentage1.as_deref()
            && self.percentage2.as_deref() == other.percentage2.as_deref()
            && self.color_interpolation_space == other.color_interpolation_space
            && self.hue_interpolation_method == other.hue_interpolation_method
    }
}

impl CSSValueRandom for CSSColorMixValue {
    fn HasRandomFunctions(&self) -> bool {
        self.color1.HasRandomFunctions()
            || self.color2.HasRandomFunctions()
            || self
                .percentage1
                .as_ref()
                .is_some_and(|value| value.HasRandomFunctions())
            || self
                .percentage2
                .as_ref()
                .is_some_and(|value| value.HasRandomFunctions())
    }
}

pub fn color_mix(
    color1: ValueRef,
    color2: ValueRef,
    percentage1: Option<ValueRef>,
    percentage2: Option<ValueRef>,
    color_interpolation_space: ColorSpace,
    hue_interpolation_method: HueInterpolationMethod,
) -> ValueRef {
    Value::Shared(CSSValuePayload::kColorMixClass(
        CSSColorMixValue {
            color1,
            color2,
            percentage1,
            percentage2,
            color_interpolation_space,
            hue_interpolation_method,
        },
    ))
}

impl CSSValueSubclass for CSSLightDarkValuePair {
    fn CustomCSSText(&self) -> String {
        let mut text = String::from("light-dark(");
        text.push_str(&self.pair.first.CssText().Utf8());
        text.push_str(", ");
        text.push_str(&self.pair.second.CssText().Utf8());
        text.push_str(")");
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.pair.Equals(&other.pair)
    }
}

// cpp: css_light_dark_value_pair.h:13-21, its CSSValuePair base view.
impl CSSLightDarkValuePair {
    pub fn AsValuePair(&self) -> &CSSValuePair {
        &self.pair
    }
}

pub fn light_dark(first: ValueRef, second: ValueRef) -> ValueRef {
    Value::Shared(CSSValuePayload::kLightDarkValuePairClass(
        CSSLightDarkValuePair {
            pair: CSSValuePair {
                first,
                second,
                drop_identical: false,
            },
        },
    ))
}
// cpp: css_ratio_value.h:23-51; css_ratio_value.cc:14-36.
pub struct CSSRatioValue {
    pub first: ValueRef,
    pub second: ValueRef,
}
impl CSSValueSubclass for CSSRatioValue {
    fn CustomCSSText(&self) -> String {
        let mut text = self.first.CssText();
        text.push_str(" / ");
        text.push_str(&self.second.CssText().Utf8());
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.first.as_ref() == other.first.as_ref() && self.second.as_ref() == other.second.as_ref()
    }
}
impl CSSValueRandom for CSSRatioValue {
    fn HasRandomFunctions(&self) -> bool {
        self.first.HasRandomFunctions() || self.second.HasRandomFunctions()
    }
}
pub fn ratio(first: ValueRef, second: ValueRef) -> ValueRef {
    Value::Shared(CSSValuePayload::kRatioClass(CSSRatioValue {
        first,
        second,
    }))
}
impl CSSValueSubclass for CSSValuePair {
    fn CustomCSSText(&self) -> String {
        let mut text = self.first.CssText();
        if !self.drop_identical || self.first.as_ref() != self.second.as_ref() {
            text.push_str(" ");
            text.push_str(&self.second.CssText().Utf8());
        }
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.first.as_ref() == other.first.as_ref() && self.second.as_ref() == other.second.as_ref()
    }
}
impl CSSValueCustomHash for CSSValuePair {
    fn CustomHash(&self) -> u32 {
        HashInts(self.first.Hash(), self.second.Hash())
    }
}
impl CSSValueRandom for CSSValuePair {
    fn HasRandomFunctions(&self) -> bool {
        self.first.HasRandomFunctions() || self.second.HasRandomFunctions()
    }
}
// cpp: css_content_distribution_value.h:18-47; .cc:14-69.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CSSContentDistributionValue {
    pub distribution: CSSValueID,
    pub position: CSSValueID,
    pub overflow: CSSValueID,
}
impl CSSValueSubclass for CSSContentDistributionValue {
    fn CustomCSSText(&self) -> String {
        let mut items = Vec::new();
        if self.distribution != CSSValueID::kInvalid {
            items.push(identifier(self.distribution));
        }
        if self.position != CSSValueID::kInvalid {
            if matches!(
                self.position,
                CSSValueID::kFirstBaseline | CSSValueID::kLastBaseline
            ) {
                items.push(identifier(if self.position == CSSValueID::kFirstBaseline {
                    CSSValueID::kFirst
                } else {
                    CSSValueID::kLast
                }));
                items.push(identifier(CSSValueID::kBaseline));
            } else {
                if self.overflow != CSSValueID::kInvalid {
                    items.push(identifier(self.overflow));
                }
                items.push(identifier(self.position));
            }
        }
        list(items, ListSeparator::Space).CssText()
    }
    fn Equals(&self, other: &Self) -> bool {
        self == other
    }
}
impl CSSValueCustomHash for CSSContentDistributionValue {
    fn CustomHash(&self) -> u32 {
        HashInts(
            self.distribution as u32,
            HashInts(self.position as u32, self.overflow as u32),
        )
    }
}
// cpp: css_custom_ident_value.h:21-78; .cc:20-30,85-106,118-126.
// Parsing constructs literal names/property IDs. TreeScope/ident() bindings are
// unavailable in this dispatch and are explicit collaborators, never fabricated.
mod grid_values;
pub use crate::css_border_image_slice_value::{CSSBorderImageSliceValue, CSSQuadValue};
pub use grid_values::CSSGridTemplateAreasValue;

pub struct CSSCustomIdentValue {
    pub name: foundation::AtomicString,
    pub property: CSSPropertyID,
    // CSSCustomIdentValue(const ScopedCSSName&) preserves the original weak
    // TreeScope identity. It does not populate a parsed name with a new scope.
    pub tree_scope: foundation::WeakMember<style_values::TreeScope>,
}
impl CSSValueSubclass for CSSCustomIdentValue {
    fn CustomCSSText(&self) -> String {
        if self.property != CSSPropertyID::kInvalid {
            String::from(crate::css_property_names::RegisteredPropertyName(self.property)
                .expect("custom ident must reference an enabled property"))
        } else {
            crate::css_markup::SerializeIdentifier(
                &String::from_utf16(self.name.utf16_units().unwrap_or_default()),
                false,
            )
        }
    }
    fn Equals(&self, other: &Self) -> bool {
        self.property == other.property
            && self.name == other.name
            && self.tree_scope == other.tree_scope
    }
}
impl CSSValueCustomHash for CSSCustomIdentValue {
    fn CustomHash(&self) -> u32 {
        if self.property != CSSPropertyID::kInvalid {
            HashInt(self.property as u32)
        } else {
            self.name.Hash()
        }
    }
}
impl CSSValueRandom for CSSCustomIdentValue {
    fn HasRandomFunctions(&self) -> bool {
        false
    }
}
impl CSSValueTreeScope for CSSCustomIdentValue {
    fn PopulateWithTreeScope<'a>(&'a self, _: Option<&'a ()>) -> &'a Value {
        panic!("CSSCustomIdentValue::PopulateWithTreeScope requires application TreeScope binding")
    }
}
pub fn custom_ident(name: &String, property: CSSPropertyID) -> ValueRef {
    let mut value = Value::new(CSSValuePayload::kCustomIdentClass(CSSCustomIdentValue {
        name: if property == CSSPropertyID::kInvalid {
            foundation::AtomicString::from_utf16(name.Span16().unwrap_or_default())
        } else {
            foundation::AtomicString::default()
        },
        property,
        tree_scope: foundation::WeakMember::default(),
    }));
    value
        .StateMut()
        .SetNeedsTreeScopePopulation(property == CSSPropertyID::kInvalid);
    value.IntoShared()
}
/// CSSCustomIdentValue(const ScopedCSSName&), css_custom_ident_value.cc:36-39.
pub fn scoped_custom_ident(name: &style_values::ScopedCSSName) -> ValueRef {
    Value::Shared(CSSValuePayload::kCustomIdentClass(
        CSSCustomIdentValue {
            name: name.GetName().clone(),
            property: CSSPropertyID::kInvalid,
            tree_scope: foundation::WeakMember::from_ptr(name.GetTreeScope().cast_mut()),
        },
    ))
}
// cpp: css_counter_content_value.h:42-119; .cc:14-70.
// The document-root production path has no bound TreeScope. Keep the names
// typed and the scope-population dependency visible until that service exists.
pub struct CSSCounterContentValue {
    pub identifier: ValueRef,
    pub list_style: ValueRef,
    pub separator: String,
}
impl CSSValueSubclass for CSSCounterContentValue {
    fn CustomCSSText(&self) -> String {
        let mut text = String::from(if self.separator.length() == 0 {
            "counter("
        } else {
            "counters("
        });
        text.push_string(&self.identifier.CssText());
        if self.separator.length() != 0 {
            text.push_str(", ");
            text.push_string(&crate::css_markup::SerializeString(&self.separator));
        }
        let CSSValuePayload::kCustomIdentClass(style) = self.list_style.Payload() else {
            unreachable!("symbols() requires anonymous CounterStyle binding")
        };
        if style.name != "decimal" {
            text.push_str(", ");
            text.push_string(&self.list_style.CssText());
        }
        text.push_str(")");
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.identifier == other.identifier
            && self.list_style == other.list_style
            && self.separator == other.separator
    }
}
impl CSSValueRandom for CSSCounterContentValue {
    fn HasRandomFunctions(&self) -> bool {
        self.identifier.HasRandomFunctions() || self.list_style.HasRandomFunctions()
    }
}
impl CSSValueTreeScope for CSSCounterContentValue {
    fn PopulateWithTreeScope<'a>(&'a self, _: Option<&'a ()>) -> &'a Value {
        panic!(
            "CSSCounterContentValue::PopulateWithTreeScope requires application TreeScope binding"
        )
    }
}
pub fn counter_content(
    identifier: ValueRef,
    list_style: ValueRef,
    separator: String,
) -> ValueRef {
    let mut value = Value::new(CSSValuePayload::kCounterContentClass(
        CSSCounterContentValue {
            identifier,
            list_style,
            separator,
        },
    ));
    value.StateMut().SetNeedsTreeScopePopulation(true);
    value.IntoShared()
}
// cpp: css_image_value.h:39-107; .cc:49-50,159-175,196-201.
// This is the un-fetched URL image value. A Document/resource service must
// bind URL resolution, referrer/request modifiers and a cached StyleImage;
// production application reports Unsupported before manufacturing an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSSImageValue {
    pub url: String,
    pub url_data: CSSUrlData,
}
impl CSSValueSubclass for CSSImageValue {
    fn CustomCSSText(&self) -> String {
        let mut text = String::from("url(");
        text.push_string(&crate::css_markup::SerializeString(
            self.url_data.ValueForSerialization(),
        ));
        text.push_str(")");
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.url_data == other.url_data
    }
}
impl CSSValueSubresources for CSSImageValue {
    fn HasFailedOrCanceledSubresources(&self) -> bool {
        false
    }
}
impl CSSValueUrl for CSSImageValue {
    fn ReResolveUrl(&self) {
        panic!("CSSImageValue::ReResolveURL requires application Document/URL binding")
    }
}
pub fn image(url: String) -> ValueRef {
    image_from_url_data(CSSUrlData::unresolved(url))
}
pub fn image_from_url_data(url_data: CSSUrlData) -> ValueRef {
    Value::Shared(CSSValuePayload::kImageClass(CSSImageValue {
        url: url_data.resolved_url.clone(),
        url_data,
    }))
}

// cpp: css_image_set_option_value.h:21-56 / css_image_set_value.h:41-81. Keep the
// authored candidates immutable; computed-style application selects one for
// the current device scale and carries its resolution on StyleFetchedImage.
pub struct CSSImageSetOptionValue {
    pub image: ValueRef,
    pub resolution: f32,
}
impl CSSValueSubclass for CSSImageSetOptionValue {
    fn CustomCSSText(&self) -> String {
        String::from(format!("{} {}x", self.image.CssText().Utf8(), self.resolution).as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.image == other.image && self.resolution.to_bits() == other.resolution.to_bits()
    }
}
impl CSSValueRandom for CSSImageSetOptionValue {
    fn HasRandomFunctions(&self) -> bool {
        self.image.HasRandomFunctions()
    }
}

pub struct CSSImageSetValue {
    pub list: CSSValueList,
}
impl CSSValueSubclass for CSSImageSetValue {
    fn CustomCSSText(&self) -> String {
        String::from(format!("image-set({})", self.list.CustomCSSText().Utf8()).as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.list.Equals(&other.list)
    }
}
impl CSSValueRandom for CSSImageSetValue {
    fn HasRandomFunctions(&self) -> bool {
        self.list.HasRandomFunctions()
    }
}
impl CSSValueSubresources for CSSImageSetValue {
    fn HasFailedOrCanceledSubresources(&self) -> bool {
        self.list.HasFailedOrCanceledSubresources()
    }
}
impl CSSValueListSubclass for CSSImageSetValue {
    fn AsValueList(&self) -> &CSSValueList {
        &self.list
    }
}
pub fn image_set_option(image: ValueRef, resolution: f32) -> ValueRef {
    Value::Shared(CSSValuePayload::kImageSetOptionClass(
        CSSImageSetOptionValue { image, resolution },
    ))
}
pub fn image_set(options: Vec<ValueRef>) -> ValueRef {
    Value::Shared(CSSValuePayload::kImageSetClass(
        CSSImageSetValue {
            list: CSSValueList::new(options, ListSeparator::Comma),
        },
    ))
}
// cpp: css_uri_value.h:23-60. This URL retains parsed identity until the
// document supplies its real SVG resource binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSSURIValue {
    pub url: String,
    pub url_data: CSSUrlData,
}
impl CSSValueSubclass for CSSURIValue {
    fn CustomCSSText(&self) -> String {
        let mut text = String::from("url(");
        text.push_string(&crate::css_markup::SerializeString(
            self.url_data.ValueForSerialization(),
        ));
        text.push_str(")");
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.url_data == other.url_data
    }
}
impl CSSValueUrl for CSSURIValue {
    fn ReResolveUrl(&self) {
        panic!("CSSURIValue::ReResolveURL requires application Document/URL binding")
    }
}
pub fn uri(url: String) -> ValueRef {
    uri_from_url_data(CSSUrlData::unresolved(url))
}
pub fn uri_from_url_data(url_data: CSSUrlData) -> ValueRef {
    Value::Shared(CSSValuePayload::kURIClass(CSSURIValue {
        url: url_data.resolved_url.clone(),
        url_data,
    }))
}
// cpp: css_gradient_value.h:67-86 CSSGradientColorStop, :181-237 CSSLinearGradientValue;
// css_gradient_value.cc:1192-1276,1649-1669 (unprefixed branches).
#[derive(Clone, PartialEq)]
pub struct CSSGradientColorStop {
    pub color: Option<ValueRef>,
    pub offset: Option<ValueRef>,
}
#[derive(Clone)]
pub struct CSSLinearGradientValue {
    pub prefixed: bool,
    pub angle: Option<ValueRef>,
    pub end_x: Option<CSSValueID>,
    pub end_y: Option<CSSValueID>,
    pub repeating: bool,
    pub color_interpolation_space: ColorSpace,
    pub hue_interpolation_method: HueInterpolationMethod,
    pub stops: Vec<CSSGradientColorStop>,
}
impl CSSLinearGradientValue {
    pub fn Degrees(&self) -> Option<f64> {
        let CSSValuePayload::kNumericLiteralClass(angle) = self.angle.as_ref()?.Payload() else {
            return None;
        };
        Some(
            angle.DoubleValue()
                * match angle.GetType() {
                    UnitType::kDegrees => 1.0,
                    UnitType::kRadians => 180.0 / std::f64::consts::PI,
                    UnitType::kGradians => 0.9,
                    UnitType::kTurns => 360.0,
                    _ => return None,
                },
        )
    }
}
impl CSSValueSubclass for CSSLinearGradientValue {
    // css_gradient_value.cc:1204-1276. Keep the original syntax in CSSOM.
    fn CustomCSSText(&self) -> String {
        let mut result = std::string::String::new();
        if self.prefixed {
            result.push_str("-webkit-");
        }
        if self.repeating {
            result.push_str("repeating-");
        }
        result.push_str("linear-gradient(");
        let mut wrote_something = false;
        let angle_written = self.angle.as_ref().is_some_and(|angle| match angle.Payload() {
            CSSValuePayload::kMathFunctionClass(_) => true,
            CSSValuePayload::kNumericLiteralClass(_) => self.prefixed || self.Degrees() != Some(180.0),
            _ => false,
        });
        if angle_written {
            result.push_str(&self.angle.as_ref().unwrap().CssText().Utf8());
            wrote_something = true;
        } else if (self.end_x.is_some() || self.end_y.is_some())
            && (self.prefixed || self.end_x.is_some() || self.end_y != Some(CSSValueID::kBottom))
        {
            if !self.prefixed {
                result.push_str("to ");
            }
            let sides = [self.end_x, self.end_y]
                .into_iter()
                .flatten()
                .map(GetCSSValueName)
                .collect::<Vec<_>>();
            result.push_str(&sides.join(" "));
            wrote_something = true;
        }
        if !self.prefixed {
            AppendGradientColorSpace(
                &mut result,
                &mut wrote_something,
                self.color_interpolation_space,
                self.hue_interpolation_method,
                &self.stops,
            );
        }
        AppendCSSTextForColorStops(&mut result, wrote_something, &self.stops);
        result.push(')');
        String::from(result.as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.prefixed == other.prefixed
            && self.angle == other.angle
            && self.end_x == other.end_x
            && self.end_y == other.end_y
            && self.repeating == other.repeating
            && self.color_interpolation_space == other.color_interpolation_space
            && self.hue_interpolation_method == other.hue_interpolation_method
            && self.stops == other.stops
    }
}
impl CSSValueRandom for CSSLinearGradientValue {
    fn HasRandomFunctions(&self) -> bool {
        self.angle.as_ref().is_some_and(|v| v.HasRandomFunctions())
            || self.stops.iter().any(|stop| {
                [&stop.color, &stop.offset]
                    .into_iter()
                    .flatten()
                    .any(|v| v.HasRandomFunctions())
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSRadialGradientShape {
    Circle,
    Ellipse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSRadialGradientExtent {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
}

#[derive(Clone)]
pub struct CSSRadialGradientValue {
    pub shape: Option<CSSRadialGradientShape>,
    pub extent: Option<CSSRadialGradientExtent>,
    pub size_x: Option<ValueRef>,
    pub size_y: Option<ValueRef>,
    pub position_x: ValueRef,
    pub position_y: ValueRef,
    pub repeating: bool,
    pub color_interpolation_space: ColorSpace,
    pub hue_interpolation_method: HueInterpolationMethod,
    pub stops: Vec<CSSGradientColorStop>,
}
impl CSSValueSubclass for CSSRadialGradientValue {
    // css_gradient_value.cc:1768-1821 (unprefixed branch).
    fn CustomCSSText(&self) -> String {
        let mut result = std::string::String::from(if self.repeating {
            "repeating-radial-gradient("
        } else {
            "radial-gradient("
        });
        let mut wrote_something = false;
        // The only ambiguous case that needs an explicit shape to be provided
        // is when a sizing keyword is used (or all sizing is omitted).
        if self.shape.is_some_and(|shape| shape != CSSRadialGradientShape::Ellipse)
            && (self.extent.is_some() || self.size_x.is_none())
        {
            result.push_str("circle");
            wrote_something = true;
        }
        if let Some(extent) = self
            .extent
            .filter(|extent| *extent != CSSRadialGradientExtent::FarthestCorner)
        {
            if wrote_something {
                result.push(' ');
            }
            result.push_str(match extent {
                CSSRadialGradientExtent::ClosestSide => "closest-side",
                CSSRadialGradientExtent::ClosestCorner => "closest-corner",
                CSSRadialGradientExtent::FarthestSide => "farthest-side",
                CSSRadialGradientExtent::FarthestCorner => "farthest-corner",
            });
            wrote_something = true;
        } else if self.extent.is_none() {
            if let Some(size_x) = &self.size_x {
                if wrote_something {
                    result.push(' ');
                }
                result.push_str(&size_x.CssText().Utf8());
                if let Some(size_y) = &self.size_y {
                    result.push(' ');
                    result.push_str(&size_y.CssText().Utf8());
                }
                wrote_something = true;
            }
        }
        wrote_something |=
            AppendGradientPosition(&mut result, &self.position_x, &self.position_y, wrote_something);
        AppendGradientColorSpace(
            &mut result,
            &mut wrote_something,
            self.color_interpolation_space,
            self.hue_interpolation_method,
            &self.stops,
        );
        AppendCSSTextForColorStops(&mut result, wrote_something, &self.stops);
        result.push(')');
        String::from(result.as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.shape == other.shape
            && self.extent == other.extent
            && self.size_x == other.size_x
            && self.size_y == other.size_y
            && self.position_x == other.position_x
            && self.position_y == other.position_y
            && self.repeating == other.repeating
            && self.color_interpolation_space == other.color_interpolation_space
            && self.hue_interpolation_method == other.hue_interpolation_method
            && self.stops == other.stops
    }
}
impl CSSValueRandom for CSSRadialGradientValue {
    fn HasRandomFunctions(&self) -> bool {
        [&self.size_x, &self.size_y]
            .into_iter()
            .flatten()
            .any(|value| value.HasRandomFunctions())
            || self.position_x.HasRandomFunctions()
            || self.position_y.HasRandomFunctions()
            || GradientStopsHaveRandom(&self.stops)
    }
}

#[derive(Clone)]
pub struct CSSConicGradientValue {
    pub angle: Option<ValueRef>,
    pub position_x: ValueRef,
    pub position_y: ValueRef,
    pub repeating: bool,
    pub color_interpolation_space: ColorSpace,
    pub hue_interpolation_method: HueInterpolationMethod,
    pub stops: Vec<CSSGradientColorStop>,
}
impl CSSValueSubclass for CSSConicGradientValue {
    // css_gradient_value.cc:2192-2238 (AppendAngle, CustomCSSText).
    fn CustomCSSText(&self) -> String {
        let mut result = std::string::String::from(if self.repeating {
            "repeating-conic-gradient("
        } else {
            "conic-gradient("
        });
        let mut wrote_something = false;
        if let Some(angle) = &self.angle {
            // 0deg is the default, so we don't need to write it.
            let is_zero = matches!(angle.Payload(), CSSValuePayload::kNumericLiteralClass(literal)
                if literal.DoubleValue() == 0.0);
            if !is_zero {
                result.push_str("from ");
                result.push_str(&angle.CssText().Utf8());
                wrote_something = true;
            }
        }
        wrote_something |=
            AppendGradientPosition(&mut result, &self.position_x, &self.position_y, wrote_something);
        AppendGradientColorSpace(
            &mut result,
            &mut wrote_something,
            self.color_interpolation_space,
            self.hue_interpolation_method,
            &self.stops,
        );
        AppendCSSTextForColorStops(&mut result, wrote_something, &self.stops);
        result.push(')');
        String::from(result.as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.angle == other.angle
            && self.position_x == other.position_x
            && self.position_y == other.position_y
            && self.repeating == other.repeating
            && self.color_interpolation_space == other.color_interpolation_space
            && self.hue_interpolation_method == other.hue_interpolation_method
            && self.stops == other.stops
    }
}
impl CSSValueRandom for CSSConicGradientValue {
    fn HasRandomFunctions(&self) -> bool {
        self.angle
            .as_ref()
            .is_some_and(|value| value.HasRandomFunctions())
            || self.position_x.HasRandomFunctions()
            || self.position_y.HasRandomFunctions()
            || GradientStopsHaveRandom(&self.stops)
    }
}

// css_gradient_value.cc:1649-1669 AppendCSSTextForColorStops.
fn AppendCSSTextForColorStops(
    result: &mut std::string::String,
    mut requires_separator: bool,
    stops: &[CSSGradientColorStop],
) {
    for stop in stops {
        if requires_separator {
            result.push_str(", ");
        } else {
            requires_separator = true;
        }
        if let Some(color) = &stop.color {
            result.push_str(&color.CssText().Utf8());
        }
        if stop.color.is_some() && stop.offset.is_some() {
            result.push(' ');
        }
        if let Some(offset) = &stop.offset {
            result.push_str(&offset.CssText().Utf8());
        }
    }
}

// css_gradient_value.cc:84-99 PositionCSSValueIsDefault, 102-132 AppendPosition.
fn AppendGradientPosition(
    result: &mut std::string::String,
    x: &ValueRef,
    y: &ValueRef,
    wrote_something: bool,
) -> bool {
    let is_default = |position: &ValueRef| match position.Payload() {
        CSSValuePayload::kNumericLiteralClass(value) => {
            value.GetType() == UnitType::kPercentage && value.DoubleValue() == 50.0
        }
        // Center computes to 50%.
        CSSValuePayload::kIdentifierClass(value) => value.0 == CSSValueID::kCenter,
        _ => false,
    };
    if is_default(x) && is_default(y) {
        return false;
    }
    if wrote_something {
        result.push(' ');
    }
    result.push_str("at ");
    result.push_str(&x.CssText().Utf8());
    result.push(' ');
    result.push_str(&y.CssText().Utf8());
    true
}

// css_gradient_value.cc:1162-1190 ShouldSerializeColorSpace, and the
// "in <space>" clause each CustomCSSText appends after it.
fn AppendGradientColorSpace(
    result: &mut std::string::String,
    wrote_something: &mut bool,
    space: ColorSpace,
    hue: HueInterpolationMethod,
    stops: &[CSSGradientColorStop],
) {
    if space == ColorSpace::kNone {
        return;
    }
    let has_only_legacy_colors = stops.iter().all(|stop| match stop.color.as_deref() {
        Some(color) => match color.Payload() {
            CSSValuePayload::kColorClass(CSSColor(color)) => {
                Color::IsLegacyColorSpace(color.GetColorSpace())
            }
            _ => true,
        },
        None => true,
    });
    // OKLab is the default and should not be serialized unless all colors are
    // legacy colors.
    if !has_only_legacy_colors && space == ColorSpace::kOklab {
        return;
    }
    // sRGB is the default if all colors are legacy colors and should not be
    // serialized.
    if has_only_legacy_colors && space == ColorSpace::kSRGB {
        return;
    }
    let Some(text) = GradientInterpolationText(space, hue) else {
        return;
    };
    if *wrote_something {
        result.push(' ');
    }
    *wrote_something = true;
    result.push_str(&text);
}

// color.cc Color::SerializeInterpolationSpace, prefixed with "in ".
fn GradientInterpolationText(space: ColorSpace, hue: HueInterpolationMethod) -> Option<std::string::String> {
    let mut text = format!(
        "in {}",
        match space {
            ColorSpace::kSRGB => "srgb",
            ColorSpace::kSRGBLinear => "srgb-linear",
            ColorSpace::kDisplayP3 => "display-p3",
            ColorSpace::kHSL => "hsl",
            ColorSpace::kHWB => "hwb",
            ColorSpace::kA98RGB => "a98-rgb",
            ColorSpace::kProPhotoRGB => "prophoto-rgb",
            ColorSpace::kRec2020 => "rec2020",
            ColorSpace::kLab => "lab",
            ColorSpace::kLch => "lch",
            ColorSpace::kOklab => "oklab",
            ColorSpace::kOklch => "oklch",
            ColorSpace::kXYZD50 => "xyz-d50",
            ColorSpace::kXYZD65 => "xyz-d65",
            _ => return None,
        }
    );
    if Color::ColorSpaceHasHue(space) && hue != HueInterpolationMethod::kShorter {
        text.push(' ');
        text.push_str(match hue {
            HueInterpolationMethod::kShorter => "shorter hue",
            HueInterpolationMethod::kLonger => "longer hue",
            HueInterpolationMethod::kIncreasing => "increasing hue",
            HueInterpolationMethod::kDecreasing => "decreasing hue",
        });
    }
    Some(text)
}

fn GradientStopsHaveRandom(stops: &[CSSGradientColorStop]) -> bool {
    stops.iter().any(|stop| {
        [&stop.color, &stop.offset]
            .into_iter()
            .flatten()
            .any(|value| value.HasRandomFunctions())
    })
}
// cpp: css_font_feature_value.h:42-65; .cc:40-69.
pub struct CSSFontFeatureValue {
    pub tag: foundation::AtomicString,
    pub value: ValueRef,
}
impl CSSValueSubclass for CSSFontFeatureValue {
    fn CustomCSSText(&self) -> String {
        let mut text = crate::css_markup::SerializeString(&String::from_utf16(
            self.tag.utf16_units().unwrap_or_default(),
        ));
        let omit = matches!(self.value.Payload(), CSSValuePayload::kNumericLiteralClass(n) if n.DoubleValue() as i32 == 1);
        if !omit {
            text.push_str(" ");
            text.push_string(&self.value.CssText());
        }
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.tag == other.tag && self.value == other.value
    }
}
impl CSSValueRandom for CSSFontFeatureValue {
    fn HasRandomFunctions(&self) -> bool {
        self.value.HasRandomFunctions()
    }
}
// cpp: css_font_variation_value.h:18-38; .cc:14-40.
pub struct CSSFontVariationValue {
    pub tag: foundation::AtomicString,
    pub value: ValueRef,
}
impl CSSValueSubclass for CSSFontVariationValue {
    fn CustomCSSText(&self) -> String {
        let mut text = crate::css_markup::SerializeString(&String::from_utf16(
            self.tag.utf16_units().unwrap_or_default(),
        ));
        text.push_str(" ");
        text.push_string(&self.value.CssText());
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.tag == other.tag && self.value == other.value
    }
}
impl CSSValueRandom for CSSFontVariationValue {
    fn HasRandomFunctions(&self) -> bool {
        self.value.HasRandomFunctions()
    }
}
// cpp: css_shadow_value.h:43-64; css_shadow_value.cc:29-98.
// Shared by box-shadow and text-shadow. Omitted optional components remain
// absent in specified values; zero/currentcolor defaults bind in the converter.
pub struct CSSShadowValue {
    pub x: ValueRef,
    pub y: ValueRef,
    pub blur: Option<ValueRef>,
    pub spread: Option<ValueRef>,
    pub style: Option<ValueRef>,
    pub color: Option<ValueRef>,
}
impl CSSValueSubclass for CSSShadowValue {
    fn CustomCSSText(&self) -> String {
        let mut parts = Vec::new();
        if let Some(color) = &self.color {
            parts.push(color.CssText().Utf8());
        }
        parts.push(self.x.CssText().Utf8());
        parts.push(self.y.CssText().Utf8());
        for value in [&self.blur, &self.spread, &self.style]
            .into_iter()
            .flatten()
        {
            parts.push(value.CssText().Utf8());
        }
        String::from(parts.join(" ").as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.color == other.color
            && self.x == other.x
            && self.y == other.y
            && self.blur == other.blur
            && self.spread == other.spread
            && self.style == other.style
    }
}
impl CSSValueRandom for CSSShadowValue {
    fn HasRandomFunctions(&self) -> bool {
        self.x.HasRandomFunctions()
            || self.y.HasRandomFunctions()
            || [&self.blur, &self.spread, &self.style, &self.color]
                .into_iter()
                .flatten()
                .any(|value| value.HasRandomFunctions())
    }
}
// cpp: css_string_value.h:16-31; .cc:12-17.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSSStringValue(pub String);
impl CSSValueSubclass for CSSStringValue {
    fn CustomCSSText(&self) -> String {
        crate::css_markup::SerializeString(&self.0)
    }
    fn Equals(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl CSSValueCustomHash for CSSStringValue {
    fn CustomHash(&self) -> u32 {
        foundation::AtomicString::from_utf16(self.0.Span16().unwrap_or_default()).Hash()
    }
}
// cpp: css_repeat_style_value.h:19-45; .cc:12-76.
pub struct CSSRepeatStyleValue {
    pub x: ValueRef,
    pub y: ValueRef,
}
impl CSSValueSubclass for CSSRepeatStyleValue {
    fn CustomCSSText(&self) -> String {
        if self.x == self.y {
            return self.x.CssText();
        }
        if self.AxisID(&self.x) == CSSValueID::kRepeat
            && self.AxisID(&self.y) == CSSValueID::kNoRepeat
        {
            return String::from("repeat-x");
        }
        if self.AxisID(&self.x) == CSSValueID::kNoRepeat
            && self.AxisID(&self.y) == CSSValueID::kRepeat
        {
            return String::from("repeat-y");
        }
        let mut text = self.x.CssText();
        text.push_str(" ");
        text.push_string(&self.y.CssText());
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.x == other.x && self.y == other.y
    }
}
impl CSSRepeatStyleValue {
    fn AxisID(&self, value: &Value) -> CSSValueID {
        match value.Payload() {
            CSSValuePayload::kIdentifierClass(value) => value.0,
            _ => panic!("CSSRepeatStyleValue requires CSSIdentifierValue axes"),
        }
    }
    pub fn IsRepeat(&self) -> bool {
        self.AxisID(&self.x) == CSSValueID::kRepeat && self.AxisID(&self.y) == CSSValueID::kRepeat
    }
}
impl CSSValueRandom for CSSRepeatStyleValue {
    fn HasRandomFunctions(&self) -> bool {
        self.x.HasRandomFunctions() || self.y.HasRandomFunctions()
    }
}
// cpp: css_trigger_attachment_value.h:30-66; .cc:12-54.
pub struct CSSTriggerAttachmentValue {
    pub name: ValueRef,
    pub enter: ValueRef,
    pub exit: Option<ValueRef>,
}
impl CSSValueSubclass for CSSTriggerAttachmentValue {
    fn CustomCSSText(&self) -> String {
        let mut text = self.name.CssText();
        text.push_str(" ");
        text.push_string(&self.enter.CssText());
        if let Some(exit) = &self.exit {
            text.push_str(" ");
            text.push_string(&exit.CssText());
        }
        text
    }
    fn Equals(&self, other: &Self) -> bool {
        self.name == other.name
            && Rc::ptr_eq(&self.enter, &other.enter)
            && match (&self.exit, &other.exit) {
                (Some(first), Some(second)) => Rc::ptr_eq(first, second),
                (None, None) => true,
                _ => false,
            }
    }
}
impl CSSValueRandom for CSSTriggerAttachmentValue {
    fn HasRandomFunctions(&self) -> bool {
        self.name.HasRandomFunctions()
    }
}
impl CSSValueTreeScope for CSSTriggerAttachmentValue {
    fn PopulateWithTreeScope<'a>(&'a self, _: Option<&'a ()>) -> &'a Value {
        panic!(
            "CSSTriggerAttachmentValue::PopulateWithTreeScope requires application TreeScope binding"
        )
    }
}
// cpp: css_timing_function_value.h:67-126; .cc:57-109.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CSSCubicBezierTimingFunctionValue(pub [f64; 4]);
impl CSSValueSubclass for CSSCubicBezierTimingFunctionValue {
    fn CustomCSSText(&self) -> String {
        let args = self
            .0
            .iter()
            .map(|&n| numeric(n, UnitType::kNumber).CssText().Utf8())
            .collect::<Vec<_>>()
            .join(", ");
        String::from(format!("cubic-bezier({args})").as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self == other
    }
}
pub struct CSSStepsTimingFunctionValue {
    pub steps: ValueRef,
    pub position: CSSValueID,
}
impl CSSValueSubclass for CSSStepsTimingFunctionValue {
    fn CustomCSSText(&self) -> String {
        let count = self.steps.CssText().Utf8();
        if matches!(self.position, CSSValueID::kEnd | CSSValueID::kJumpEnd) {
            String::from(format!("steps({count})").as_str())
        } else {
            String::from(format!("steps({count}, {})", GetCSSValueName(self.position)).as_str())
        }
    }
    fn Equals(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.steps, &other.steps) && self.position == other.position
    }
}
impl CSSValueRandom for CSSStepsTimingFunctionValue {
    fn HasRandomFunctions(&self) -> bool {
        self.steps.HasRandomFunctions()
    }
}
// cpp: css_timing_function_value.h:46-65; .cc:36-55.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearEasingPoint {
    pub input: f64,
    pub output: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct CSSLinearTimingFunctionValue(pub Vec<LinearEasingPoint>);
impl CSSValueSubclass for CSSLinearTimingFunctionValue {
    fn CustomCSSText(&self) -> String {
        let points = self
            .0
            .iter()
            .map(|point| {
                format!(
                    "{} {}%",
                    numeric(point.output, UnitType::kNumber).CssText().Utf8(),
                    numeric(point.input, UnitType::kNumber).CssText().Utf8()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        String::from(format!("linear({points})").as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self == other
    }
}
// cpp: css_font_family_value.h:23-46; css_font_family_value.cc:29-42
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSSFontFamilyValue(pub String);
impl CSSValueSubclass for CSSFontFamilyValue {
    fn CustomCSSText(&self) -> String {
        // cpp: css_markup.cc:225-232; css_parsing_utils.cc:4415-4432.
        // CSSFontFamilySerialization is experimental and disabled by default.
        let name = self.0.Utf8();
        let reserved = [
            "inherit",
            "initial",
            "unset",
            "revert",
            "revert-layer",
            "default",
            "serif",
            "sans-serif",
            "monospace",
            "cursive",
            "fantasy",
            "system-ui",
            "ui-serif",
            "ui-sans-serif",
            "ui-monospace",
            "ui-rounded",
            "math",
            "fangsong",
        ];
        if reserved.iter().any(|word| name.eq_ignore_ascii_case(word))
            || !crate::css_markup::IsCSSTokenizerIdentifier(&foundation::StringView::from(&self.0))
        {
            crate::css_markup::SerializeString(&self.0)
        } else {
            self.0.clone()
        }
    }
    fn Equals(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
// cpp: css_font_face_src_value.cc:110-140. URL resolution/loading belongs to
// the document consumer; parser values retain the decoded CSS URL reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontFaceResource {
    Local(String),
    Url(CSSUrlData),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CSSFontFaceSrcValue {
    pub resource: FontFaceResource,
    pub format: Option<String>,
    pub technologies: Vec<CSSValueID>,
}
impl CSSValueSubclass for CSSFontFaceSrcValue {
    fn CustomCSSText(&self) -> String {
        let (function, resource) = match &self.resource {
            FontFaceResource::Local(name) => ("local", name),
            FontFaceResource::Url(url) => ("url", url.ValueForSerialization()),
        };
        let mut text = format!(
            "{function}({})",
            crate::css_markup::SerializeString(resource).Utf8()
        );
        if let Some(format) = &self.format {
            text.push_str(&format!(
                " format({})",
                crate::css_markup::SerializeString(format).Utf8()
            ));
        }
        if !self.technologies.is_empty() {
            text.push_str(" tech(");
            text.push_str(
                &self
                    .technologies
                    .iter()
                    .map(|id| GetCSSValueName(*id))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            text.push(')');
        }
        String::from_utf16(&text.encode_utf16().collect::<Vec<_>>())
    }
    fn Equals(&self, other: &Self) -> bool {
        self == other
    }
}
impl CSSValueSubresources for CSSFontFaceSrcValue {
    fn HasFailedOrCanceledSubresources(&self) -> bool {
        false
    }
}
// cpp: css_unicode_range_value.cc:41-51.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CSSUnicodeRangeValue {
    pub from: u32,
    pub to: u32,
}
impl CSSValueSubclass for CSSUnicodeRangeValue {
    fn CustomCSSText(&self) -> String {
        String::from(
            if self.from == self.to {
                format!("U+{:X}", self.from)
            } else {
                format!("U+{:X}-{:X}", self.from, self.to)
            }
            .as_str(),
        )
    }
    fn Equals(&self, other: &Self) -> bool {
        self == other
    }
}
// cpp: css_inherited_value.h:30-48; css_initial_value.h:30-46; css_unset_value.h:19-32;
// css_revert_value.h:19-33; css_revert_layer_value.h:19-33; css_revert_rule_value.h:24-38.
macro_rules! wide_keyword {
    ($name:ident,$text:literal) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;
        impl CSSValueSubclass for $name {
            fn CustomCSSText(&self) -> String {
                String::from($text)
            }
            fn Equals(&self, _: &Self) -> bool {
                true
            }
        }
    };
}
wide_keyword!(CSSInheritedValue, "inherit");
wide_keyword!(CSSInitialValue, "initial");
wide_keyword!(CSSUnsetValue, "unset");
wide_keyword!(CSSRevertValue, "revert");
wide_keyword!(CSSRevertLayerValue, "revert-layer");
wide_keyword!(CSSRevertRuleValue, "revert-rule");

// cpp: css_initial_color_value.h:17-36;
// css_initial_color_value.cc:12-18. This internal value is inserted into the
// document element's MatchResult at the lowest UA priority. It is distinct
// from the CSS-wide `initial` keyword because Color::ApplyValue resolves it
// only after color-scheme has established the builder's used scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CSSInitialColorValue;
impl CSSValueSubclass for CSSInitialColorValue {
    fn CustomCSSText(&self) -> String {
        String::default()
    }
    fn Equals(&self, _: &Self) -> bool {
        true
    }
}

// cpp: css_pending_system_font_value.h:26-50; .cc:14-36. The font shorthand
// expands one retained marker to every font longhand, deferring the platform
// family/size lookup until the document resolver applies each property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CSSPendingSystemFontValue {
    pub system_font_id: CSSValueID,
}
impl CSSValueSubclass for CSSPendingSystemFontValue {
    fn CustomCSSText(&self) -> String {
        String::default()
    }
    fn Equals(&self, other: &Self) -> bool {
        self.system_font_id == other.system_font_id
    }
}

// cpp: css_variable_data.h:31-169; css_variable_data.cc:24-117,158-164.
// Retained tokenizer output is the Rust ownership equivalent of OriginalText:
// substitution copies tokens, preserving token boundaries without re-tokenizing.
#[derive(Clone, Debug)]
pub struct VariableToken {
    pub token: crate::css_parser_token::CSSParserToken,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct CSSVariableData {
    pub tokens: Vec<VariableToken, memory_allocator::MemoryAllocator>,
    pub original_text: String,
    pub features: u8,
    pub is_animation_tainted: bool,
    pub is_attr_tainted: bool,
}
impl CSSVariableData {
    pub const MAX_VARIABLE_BYTES: usize = 2_097_152;
    pub const HAS_FONT_UNITS: u8 = 1;
    pub const HAS_ROOT_FONT_UNITS: u8 = 2;
    pub const HAS_LINE_HEIGHT_UNITS: u8 = 4;
    pub const HAS_DASHED_FUNCTIONS: u8 = 8;
    pub const HAS_REFERENCES: u8 = 16;
    pub const HAS_RANDOM_FUNCTIONS: u8 = 32;
    // css_variable_data.h:51-70 and style_cascade.cc:1170-1175.
    // The sequence already has its features and taint flags. It is not a
    // declaration: a substituted CSS-wide keyword must reach the cascade.
    pub fn Create(
        original_text: String,
        is_animation_tainted: bool,
        is_attr_tainted: bool,
        features: u8,
    ) -> Self {
        let mut tokens = Vec::new_in(original_text.allocator());
        tokens.extend(Self::Tokenize(&original_text));
        Self {
            tokens,
            original_text,
            features,
            is_animation_tainted,
            is_attr_tainted,
        }
    }

    // This port retains tokens for ParsePropertyTokens. Preserve comments
    // and exact source spans for both declared and substituted sequences.
    pub(crate) fn Tokenize(text: &String) -> impl Iterator<Item = VariableToken> + '_ {
        use crate::css_parser_token::CSSParserTokenType::kEOFToken;
        use crate::css_tokenizer::CSSTokenizer;
        use foundation::StringView;
        let mut tokenizer = CSSTokenizer::new(StringView::from(text), 0);
        std::iter::from_fn(move || {
            let token = tokenizer.TokenizeSingleWithComments();
            if token.GetType() == kEOFToken {
                return None;
            }
            let start = tokenizer.PreviousOffset();
            let lexeme = StringView::from(text)
                .Substring(start, tokenizer.Offset() - start)
                .ToString();
            Some(VariableToken { token, text: lexeme })
        })
    }

    pub fn NeedsVariableResolution(&self) -> bool {
        self.features & Self::HAS_REFERENCES != 0
    }
    pub fn ExtractFeatures(token: &crate::css_parser_token::CSSParserToken) -> u8 {
        use crate::css_parser_token::CSSParserTokenType::*;
        let mut features = 0;
        if token.GetType() == kDimensionToken {
            features |= match token.GetUnitType() {
                UnitType::kEms
                | UnitType::kChs
                | UnitType::kExs
                | UnitType::kIcs
                | UnitType::kCaps => Self::HAS_FONT_UNITS,
                UnitType::kRems
                | UnitType::kRexs
                | UnitType::kRchs
                | UnitType::kRics
                | UnitType::kRlhs
                | UnitType::kRcaps => Self::HAS_ROOT_FONT_UNITS,
                UnitType::kLhs => Self::HAS_LINE_HEIGHT_UNITS,
                _ => 0,
            };
        }
        if token.GetType() == kFunctionToken {
            // Only @function consumers need dashed calls marked for substitution.
            if CSS_REGISTRY.Contains(CSSModule::Functions)
                && token.Value().Span16().starts_with(&[b'-' as u16; 2])
            {
                features |= Self::HAS_DASHED_FUNCTIONS;
            }
            if token.FunctionId() == Some(CSSValueID::kRandom) {
                features |= Self::HAS_RANDOM_FUNCTIONS;
            }
            if matches!(
                token.FunctionId(),
                Some(
                    CSSValueID::kVar
                        | CSSValueID::kEnv
                        | CSSValueID::kAttr
                        | CSSValueID::kInherit
                        | CSSValueID::kIf
                )
            ) {
                features |= Self::HAS_REFERENCES;
            }
        }
        features
    }
    // cpp: css_variable_data.cc:119-156 Serialize EOF escape handling.
    pub fn Serialize(&self) -> String {
        use crate::css_parser_token::CSSParserTokenType::*;
        if self
            .original_text
            .CodeUnitAt(self.original_text.length().wrapping_sub(1))
            != b'\\' as u16
        {
            return self.original_text.clone();
        }
        let mut units = self.original_text.Span16().unwrap_or_default().to_vec();
        units.pop();
        let last = self
            .tokens
            .iter()
            .rfind(|item| item.token.GetType() != kCommentToken)
            .map_or(kEOFToken, |item| item.token.GetType());
        if last != kStringToken {
            units.push(0xfffd);
        }
        if last == kStringToken {
            units.push(b'"' as u16);
        }
        if last == kUrlToken {
            units.push(b')' as u16);
        }
        String::Create8BitIfPossible(&units)
    }
    pub fn FromTokens(tokens: Vec<VariableToken>, animation: bool, attr: bool) -> Self {
        Self::FromOwnedTokens(
            memory_allocator::MemoryAllocator::default().adopt_vec(tokens), animation, attr,
        )
    }

    pub fn FromOwnedTokens(
        tokens: Vec<VariableToken, memory_allocator::MemoryAllocator>,
        animation: bool,
        attr: bool,
    ) -> Self {
        let units = tokens
            .iter()
            .flat_map(|item| item.text.Span16().unwrap_or_default().iter().copied())
            .collect::<Vec<_>>();
        let original_text = String::create_narrowest_in(&units, tokens.allocator());
        let mut features = 0;
        for item in &tokens {
            features |= Self::ExtractFeatures(&item.token);
        }
        Self {
            tokens,
            original_text,
            features,
            is_animation_tainted: animation,
            is_attr_tainted: attr,
        }
    }
}
// cpp: css_unparsed_declaration_value.h:21-62; .cc:12-32.
#[derive(Clone)]
pub struct CSSUnparsedDeclarationValue {
    pub data: Rc<CSSVariableData>,
    pub mode: crate::css_parser_mode::CSSParserMode,
    pub base_url: KURL,
    pub resource_fetch_restriction: crate::css_resource_fetch_restriction::ResourceFetchRestriction,
}
impl CSSValueSubclass for CSSUnparsedDeclarationValue {
    fn CustomCSSText(&self) -> String {
        self.data.Serialize()
    }
    fn Equals(&self, other: &Self) -> bool {
        self.data.original_text == other.data.original_text
            && self.data.is_attr_tainted == other.data.is_attr_tainted
    }
}
impl CSSValueCustomHash for CSSUnparsedDeclarationValue {
    fn CustomHash(&self) -> u32 {
        if let Some(bytes) = self.data.original_text.Span8() {
            foundation::rapidhash::rapidhash(bytes) as u32
        } else {
            let bytes = self
                .data
                .original_text
                .Span16()
                .unwrap_or_default()
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect::<Vec<_>>();
            foundation::rapidhash::rapidhash(&bytes) as u32
        }
    }
}
impl CSSValueRandom for CSSUnparsedDeclarationValue {
    fn HasRandomFunctions(&self) -> bool {
        self.data.features & CSSVariableData::HAS_RANDOM_FUNCTIONS != 0
    }
}
// cpp: css_pending_substitution_value.h:17-46; .cc:12-26.
pub struct CSSPendingSubstitutionValue {
    pub shorthand: CSSPropertyID,
    pub value: ValueRef,
}
impl CSSValueSubclass for CSSPendingSubstitutionValue {
    fn CustomCSSText(&self) -> String {
        String::from("")
    }
    fn Equals(&self, other: &Self) -> bool {
        self.value == other.value
    }
}
pub fn unparsed(data: CSSVariableData, mode: crate::css_parser_mode::CSSParserMode) -> ValueRef {
    unparsed_with_base(data, mode, KURL::Null)
}
pub fn unparsed_with_base(
    data: CSSVariableData,
    mode: crate::css_parser_mode::CSSParserMode,
    base_url: KURL,
) -> ValueRef {
    unparsed_with_context(
        data,
        mode,
        base_url,
        crate::css_resource_fetch_restriction::ResourceFetchRestriction::kNone,
    )
}
pub fn unparsed_with_context(
    data: CSSVariableData,
    mode: crate::css_parser_mode::CSSParserMode,
    base_url: KURL,
    resource_fetch_restriction: crate::css_resource_fetch_restriction::ResourceFetchRestriction,
) -> ValueRef {
    unparsed_with_context_in(data, mode, base_url, resource_fetch_restriction, &Default::default())
}

pub fn unparsed_with_context_in(
    data: CSSVariableData,
    mode: crate::css_parser_mode::CSSParserMode,
    base_url: KURL,
    resource_fetch_restriction: crate::css_resource_fetch_restriction::ResourceFetchRestriction,
    owner: &MemoryAllocator,
) -> ValueRef {
    Value::SharedIn(CSSValuePayload::kUnparsedDeclarationClass(
        CSSUnparsedDeclarationValue {
            data: Rc::new(data),
            mode,
            base_url,
            resource_fetch_restriction,
        },
    ), owner)
}
pub fn pending_substitution(shorthand: CSSPropertyID, value: ValueRef) -> ValueRef {
    let owner = Rc::allocator(&value).clone();
    Rc::new_in(Value::new(CSSValuePayload::kPendingSubstitutionValueClass(
        CSSPendingSubstitutionValue { shorthand, value },
    )), owner)
}

// This enum has no inhabitants and cannot become a CSSValue payload. It keeps
// untranslated derived-class dependencies explicit in CSSValue's dispatch.
pub enum UnavailableCSSValue {}
impl CSSValueSubclass for UnavailableCSSValue {
    fn CustomCSSText(&self) -> String {
        match *self {}
    }
    fn Equals(&self, _: &Self) -> bool {
        match *self {}
    }
}
impl CSSValueCustomHash for UnavailableCSSValue {
    fn CustomHash(&self) -> u32 {
        match *self {}
    }
}
impl CSSValueRandom for UnavailableCSSValue {
    fn HasRandomFunctions(&self) -> bool {
        match *self {}
    }
}
impl CSSValueSubresources for UnavailableCSSValue {
    fn HasFailedOrCanceledSubresources(&self) -> bool {
        match *self {}
    }
}
impl CSSValueUrl for UnavailableCSSValue {
    fn ReResolveUrl(&self) {
        match *self {}
    }
}
impl CSSValueListSubclass for UnavailableCSSValue {
    fn AsValueList(&self) -> &CSSValueList {
        match *self {}
    }
}
impl UnavailableCSSValue {
    pub fn AsValuePair(&self) -> &CSSValuePair {
        match *self {}
    }
}
impl CSSValueTreeScope for UnavailableCSSValue {
    fn PopulateWithTreeScope<'a>(&'a self, _: Option<&'a ()>) -> &'a Value {
        match *self {}
    }
}
// CSSValue::Create(const Length&, float) (css_value.cc:119-138) factories.
// cpp: css_identifier_value.cc:55-83
pub fn CreateIdentifierFromLength(length: &Length) -> ValueRef {
    let id = match length.GetType() {
        LengthType::kAuto => CSSValueID::kAuto,
        LengthType::kMinContent => CSSValueID::kMinContent,
        LengthType::kMaxContent => CSSValueID::kMaxContent,
        LengthType::kStretch => CSSValueID::kStretch,
        LengthType::kFitContent => CSSValueID::kFitContent,
        LengthType::kContent => CSSValueID::kContent,
        _ => unreachable!("CSSValue::CreateFromLength identifier precondition"),
    };
    identifier(id)
}
// cpp: CSSPrimitiveValue::CreateFromLength / CSSMathFunctionValue::Create.
pub fn CreatePrimitiveFromLength(length: &Length, zoom: f32) -> ValueRef {
    if length.IsFixed() {
        numeric((length.Pixels() / zoom) as f64, UnitType::kPixels)
    } else if length.IsPercent() {
        numeric(length.PercentValue() as f64, UnitType::kPercentage)
    } else if length.IsCalculated() {
        let value = length.GetCalculationValue();
        // CSSPrimitiveValue::CreateFromLength collapses a non-expression
        // calculation with zero pixels to its (range-clamped) percentage.
        if !value.IsExpression() && value.Pixels() == 0.0 {
            let percent = value.Percent();
            return numeric(
                if value.IsNonNegative() {
                    percent.max(0.0)
                } else {
                    percent
                } as f64,
                UnitType::kPercentage,
            );
        }
        let expression =
            crate::css_math_expression_node::CSSMathExpressionNode::FromCalculationValue(
                &value, zoom,
            )
            .expect("computed length must have a serializable calculation");
        math(
            expression,
            if value.IsNonNegative() {
                crate::css_math_function_value::ValueRange::NonNegative
            } else {
                crate::css_math_function_value::ValueRange::All
            },
        )
    } else if length.IsFlex() {
        numeric(length.FlexValue() as f64, UnitType::kFlex)
    } else {
        unreachable!("CSSPrimitiveValue::CreateFromLength precondition")
    }
}
// cpp: css_identifier_value.cc:15-23; css_numeric_literal_value.cc:33-80;
// css_value_pool.h:61,105-140. Production Rc values share source cached payloads.
// Both cache domains are dense. Allocate the slots on first use in each
// thread, and only construct a CSSValue when its slot is first requested.
const NUMERIC_SLOTS: usize = 256;
thread_local! {
    // CSSValuePool's five immutable CSS-wide keywords have no Document,
    // URL, variable or scope state. Share only the value, not its declaration.
    static WIDE_CACHE: [OnceCell<ValueRef>; 5] = const { [const { OnceCell::new() }; 5] };
    static IDENTIFIER_CACHE: Vec<OnceCell<ValueRef>> =
        vec![OnceCell::new(); style_values::kNumCSSValueKeywords as usize];
    static NUMERIC_CACHE: Vec<OnceCell<ValueRef>> =
        vec![OnceCell::new(); 3 * NUMERIC_SLOTS];
}
// cpp: css_string_value.h:16-31.
pub fn string(value: String) -> ValueRef {
    string_in(value, &Default::default())
}

pub fn string_in(value: String, owner: &MemoryAllocator) -> ValueRef {
    Value::SharedIn(CSSValuePayload::kStringClass(CSSStringValue(
        value,
    )), owner)
}

// cpp: longhands_custom.cc:3066-3067,3108 ParseContentValue. Content shares
// Chromium's CSSValueList payloads, including after attr() replay.
pub fn content_list(items: Vec<ValueRef>) -> ValueRef {
    list(
        vec![list(items, ListSeparator::Space)],
        ListSeparator::Slash,
    )
}

pub fn identifier(id: CSSValueID) -> ValueRef {
    IDENTIFIER_CACHE.with(|cache| {
        cache[id as usize]
            .get_or_init(|| {
                Value::Shared(CSSValuePayload::kIdentifierClass(
                    CSSIdentifierValue(id),
                ))
            })
            .clone()
    })
}
pub fn numeric(number: f64, unit: UnitType) -> ValueRef {
    numeric_in(number, unit, &Default::default())
}

pub fn numeric_in(number: f64, unit: UnitType, owner: &MemoryAllocator) -> ValueRef {
    let cached_unit = match unit {
        UnitType::kNumber | UnitType::kInteger => Some((0, UnitType::kInteger)),
        UnitType::kPixels => Some((1, unit)),
        UnitType::kPercentage => Some((2, unit)),
        _ => None,
    };
    if let Some((group, unit)) = cached_unit {
        if (0.0..=255.0).contains(&number)
            && number == number.trunc()
            && !(number == 0.0 && number.is_sign_negative())
        {
            return NUMERIC_CACHE.with(|cache| {
                cache[group * NUMERIC_SLOTS + number as usize]
                    .get_or_init(|| {
                        Value::Shared(CSSValuePayload::kNumericLiteralClass(
                            CSSNumericLiteralValue::Create(number, unit),
                        ))
                    })
                    .clone()
            });
        }
    }
    Value::SharedIn(CSSValuePayload::kNumericLiteralClass(
        CSSNumericLiteralValue::Create(number, unit),
    ), owner)
}
pub fn color(color: Color) -> ValueRef {
    color_in(color, &Default::default())
}

pub fn color_in(color: Color, owner: &MemoryAllocator) -> ValueRef {
    Value::SharedIn(CSSValuePayload::kColorClass(CSSColor(color)), owner)
}
pub fn initial_color() -> ValueRef {
    Value::Shared(CSSValuePayload::kInitialColorValueClass(
        CSSInitialColorValue,
    ))
}
pub fn pending_system_font(system_font_id: CSSValueID) -> ValueRef {
    Value::Shared(CSSValuePayload::kPendingSystemFontValueClass(
        CSSPendingSystemFontValue { system_font_id },
    ))
}
pub fn wide(id: CSSValueID) -> Option<ValueRef> {
    let (slot, payload) = match id {
        CSSValueID::kInherit => (0, CSSValuePayload::kInheritedClass(CSSInheritedValue)),
        CSSValueID::kInitial => (1, CSSValuePayload::kInitialClass(CSSInitialValue)),
        CSSValueID::kUnset => (2, CSSValuePayload::kUnsetClass(CSSUnsetValue)),
        CSSValueID::kRevert => (3, CSSValuePayload::kRevertClass(CSSRevertValue)),
        CSSValueID::kRevertLayer => (4, CSSValuePayload::kRevertLayerClass(CSSRevertLayerValue)),
        _ => return None,
    };
    Some(WIDE_CACHE.with(|cache| {
        cache[slot].get_or_init(|| Value::Shared(payload)).clone()
    }))
}

// cpp: css_value_list.h:32-95; css_value_list.cc:156-221 CustomCSSText/Equals/
// CustomHash/HasFailedOrCanceledSubresources/MayContainUrl/ReResolveUrl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ListSeparator {
    Space = 0,
    Comma = 1,
    Slash = 2,
}
pub struct CSSValueList {
    pub values: Vec<ValueRef, MemoryAllocator>,
    pub separator: ListSeparator,
    scoped: std::cell::OnceCell<Box<Value>>,
}
impl CSSValueList {
    pub fn new(values: Vec<ValueRef>, separator: ListSeparator) -> Self {
        Self::new_in(values, separator, &Default::default())
    }
    fn new_in(values: Vec<ValueRef>, separator: ListSeparator, owner: &MemoryAllocator) -> Self {
        Self {
            values: owner.adopt_vec(values),
            separator,
            scoped: std::cell::OnceCell::new(),
        }
    }
    /// Keep the backing array and its allocator when editing a copied list.
    pub fn IntoValue(mut self) -> ValueRef {
        let owner = self.values.allocator().clone();
        let needs_scope = self.values.iter().any(|v| v.State().NeedsTreeScopePopulation());
        self.scoped = OnceCell::new();
        let mut value = Value::new(CSSValuePayload::kValueListClass(self));
        value.StateMut().SetNeedsTreeScopePopulation(needs_scope);
        Rc::new_in(value, owner)
    }
    // Source css_value_list.cc:35-39,98-117. Copies retain CSSValue owners.
    pub fn Copy(&self) -> Self {
        Self {
            values: self.values.clone(),
            separator: self.separator,
            scoped: OnceCell::new(),
        }
    }
    pub fn HasValue(&self, value: &Value) -> bool {
        self.values.iter().any(|item| item.as_ref() == value)
    }
    pub fn Append(&mut self, value: ValueRef) {
        self.values.push(value);
    }
    // css_value_list.h:54-58; css_value_list.cc:65-72.
    pub fn length(&self) -> usize {
        self.values.len()
    }
    pub fn Item(&self, index: usize) -> &ValueRef {
        &self.values[index]
    }
    pub fn RemoveAll(&mut self, value: &Value) -> bool {
        let previous_length = self.values.len();
        self.values.retain(|candidate| candidate.as_ref() != value);
        self.values.len() != previous_length
    }
}
impl CSSValueSubclass for CSSValueList {
    fn CustomCSSText(&self) -> String {
        let separator = match self.separator {
            ListSeparator::Space => " ",
            ListSeparator::Comma => ", ",
            ListSeparator::Slash => " / ",
        };
        String::from(
            self.values
                .iter()
                .map(|value| value.CssText().Utf8())
                .collect::<Vec<_>>()
                .join(separator)
                .as_str(),
        )
    }
    fn Equals(&self, other: &Self) -> bool {
        self.separator == other.separator && self.values == other.values
    }
}
impl CSSValueCustomHash for CSSValueList {
    fn CustomHash(&self) -> u32 {
        let mut hash = self.separator as u32;
        for value in &self.values {
            AddIntToHash(&mut hash, value.Hash());
        }
        hash
    }
}
impl CSSValueRandom for CSSValueList {
    fn HasRandomFunctions(&self) -> bool {
        self.values.iter().any(|value| value.HasRandomFunctions())
    }
}
impl CSSValueSubresources for CSSValueList {
    fn HasFailedOrCanceledSubresources(&self) -> bool {
        self.values
            .iter()
            .any(|value| value.HasFailedOrCanceledSubresources())
    }
}
impl CSSValueList {
    // cpp: css_value_list.cc:208-215 MayContainUrl.
    pub fn MayContainUrl(&self) -> bool {
        self.values.iter().any(|value| value.MayContainUrl())
    }
}

// cpp: css_bracketed_value_list.h:13-28. Grid line names are a distinct
// CSSValue subclass even though their children use the ordinary space-list
// storage and iteration contract.
pub struct CSSBracketedValueList {
    pub list: CSSValueList,
}
impl CSSValueSubclass for CSSBracketedValueList {
    fn CustomCSSText(&self) -> String {
        String::from(format!("[{}]", self.list.CustomCSSText().Utf8()).as_str())
    }
    fn Equals(&self, other: &Self) -> bool {
        self.list.Equals(&other.list)
    }
}
impl CSSValueListSubclass for CSSBracketedValueList {
    fn AsValueList(&self) -> &CSSValueList {
        &self.list
    }
}
pub fn grid_line_names(values: Vec<ValueRef>) -> ValueRef {
    Value::Shared(CSSValuePayload::kGridLineNamesClass(
        CSSBracketedValueList {
            list: CSSValueList::new(values, ListSeparator::Space),
        }.into(),
    ))
}

// cpp: css_grid_auto_repeat_value.{h,cc}. Auto-repeat retains its keyword
// independently from the repeated typed entries so computed conversion can
// select the computed style auto-fill/auto-fit repeater without inspecting CSS text.
pub struct CSSGridAutoRepeatValue {
    pub kind: CSSValueID,
    pub list: CSSValueList,
}
impl CSSValueSubclass for CSSGridAutoRepeatValue {
    fn CustomCSSText(&self) -> String {
        String::from(
            format!(
                "repeat({}, {})",
                GetCSSValueName(self.kind),
                self.list.CustomCSSText().Utf8()
            )
            .as_str(),
        )
    }
    fn Equals(&self, other: &Self) -> bool {
        self.kind == other.kind && self.list.Equals(&other.list)
    }
}
impl CSSValueListSubclass for CSSGridAutoRepeatValue {
    fn AsValueList(&self) -> &CSSValueList {
        &self.list
    }
}

// cpp: css_grid_integer_repeat_value.{h,cc}. Keep the count expression typed
// until computed-value conversion, and retain the parser's track-count clamp.
pub struct CSSGridIntegerRepeatValue {
    pub repetitions: ValueRef,
    pub extra_clamp: u32,
    pub list: CSSValueList,
}
impl CSSGridIntegerRepeatValue {
    pub fn ClampRepetitions(&self, repetitions: u32) -> u32 {
        repetitions
            .min(layout_style::style::grid_area::K_GRID_MAX_TRACKS as u32)
            .min(self.extra_clamp)
    }
}
impl CSSValueSubclass for CSSGridIntegerRepeatValue {
    fn CustomCSSText(&self) -> String {
        String::from(
            format!(
                "repeat({}, {})",
                self.repetitions.CssText().Utf8(),
                self.list.CustomCSSText().Utf8()
            )
            .as_str(),
        )
    }
    fn Equals(&self, other: &Self) -> bool {
        self.repetitions == other.repetitions && self.list.Equals(&other.list)
    }
}
impl CSSValueListSubclass for CSSGridIntegerRepeatValue {
    fn AsValueList(&self) -> &CSSValueList {
        &self.list
    }
}
impl CSSValueRandom for CSSGridIntegerRepeatValue {
    fn HasRandomFunctions(&self) -> bool {
        self.repetitions.HasRandomFunctions()
    }
}
impl CSSValueUrl for CSSValueList {
    fn ReResolveUrl(&self) {
        for value in &self.values {
            value.ReResolveUrl();
        }
    }
}
impl CSSValueTreeScope for CSSValueList {
    // cpp: css_value_list.cc:128-154 PopulateWithTreeScope. Production lists contain
    // only literals, identifiers, font families, and nested lists with no
    // scope-dependent payload. A Box retains the source GC result's lifetime;
    // no raw self-pointer is required to return the allocated base value.
    fn PopulateWithTreeScope<'a>(&'a self, _: Option<&'a ()>) -> &'a Value {
        assert!(
            self.values
                .iter()
                .all(|value| !value.State().NeedsTreeScopePopulation()),
            "CSSValueList::PopulateWithTreeScope requires application TreeScope binding for custom identifiers"
        );
        self.scoped.get_or_init(|| {
            Box::new(Value::new(CSSValuePayload::kValueListClass(CSSValueList {
                values: self.values.clone(),
                separator: self.separator,
                scoped: std::cell::OnceCell::new(),
            })))
        })
    }
}
// cpp: css_function_value.h:14-40; css_function_value.cc:14-21.
pub struct CSSFunctionValue {
    pub function_id: CSSValueID,
    pub arguments: CSSValueList,
}
impl CSSValueSubclass for CSSFunctionValue {
    fn CustomCSSText(&self) -> String {
        String::from(
            format!(
                "{}({})",
                GetCSSValueName(self.function_id),
                self.arguments.CustomCSSText().Utf8()
            )
            .as_str(),
        )
    }
    fn Equals(&self, other: &Self) -> bool {
        self.function_id == other.function_id && self.arguments.Equals(&other.arguments)
    }
}
impl CSSValueListSubclass for CSSFunctionValue {
    fn AsValueList(&self) -> &CSSValueList {
        &self.arguments
    }
}
pub fn function(function_id: CSSValueID, arguments: Vec<ValueRef>) -> ValueRef {
    function_in(function_id, arguments, &Default::default())
}

pub fn function_in(function_id: CSSValueID, arguments: Vec<ValueRef>, owner: &MemoryAllocator) -> ValueRef {
    Value::SharedIn(CSSValuePayload::kFunctionClass(
        CSSFunctionValue {
            function_id,
            arguments: CSSValueList::new_in(arguments, ListSeparator::Comma, owner),
        },
    ), owner)
}
// cpp: css_axis_value.cc:22-114. The computed style list retains typed primitive values.
pub struct CSSAxisValue {
    pub axis_name: CSSValueID,
    pub dimensions: CSSValueList,
}
impl CSSAxisValue {
    pub fn new(mut dimensions: Vec<ValueRef>) -> Self {
        assert_eq!(dimensions.len(), 3);
        let mut axis_name = CSSValueID::kInvalid;
        if let Some(numbers) = dimensions
            .iter()
            .map(|v| match v.Payload() {
                CSSValuePayload::kNumericLiteralClass(n) => Some(n.DoubleValue()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        {
            for index in 0..3 {
                if numbers[index] > 0.0
                    && (0..3).all(|other| other == index || numbers[other] == 0.0)
                {
                    dimensions[index] = numeric(1.0, UnitType::kNumber);
                    axis_name = [CSSValueID::kX, CSSValueID::kY, CSSValueID::kZ][index];
                    break;
                }
            }
        }
        Self {
            axis_name,
            dimensions: CSSValueList::new(dimensions, ListSeparator::Space),
        }
    }
}
impl CSSValueSubclass for CSSAxisValue {
    fn CustomCSSText(&self) -> String {
        if self.axis_name == CSSValueID::kInvalid {
            self.dimensions.CustomCSSText()
        } else {
            String::from(GetCSSValueName(self.axis_name))
        }
    }
    fn Equals(&self, other: &Self) -> bool {
        self.dimensions.Equals(&other.dimensions)
    }
}
impl CSSValueListSubclass for CSSAxisValue {
    fn AsValueList(&self) -> &CSSValueList {
        &self.dimensions
    }
}
pub fn list(values: Vec<ValueRef>, separator: ListSeparator) -> ValueRef {
    list_in(values, separator, &Default::default())
}

pub fn list_in(values: Vec<ValueRef>, separator: ListSeparator, owner: &MemoryAllocator) -> ValueRef {
    CSSValueList::new_in(values, separator, owner).IntoValue()
}
/// Source named-color table; excludes context-dependent system/current colors.
pub fn NamedColor(id: CSSValueID) -> Option<Color> {
    crate::property_parser_metadata::NamedColor(GetCSSValueName(id))
}

pub fn math(
    expression: crate::css_math_expression_node::CSSMathExpressionNode,
    range: crate::css_math_function_value::ValueRange,
) -> ValueRef {
    Value::Shared(CSSValuePayload::kMathFunctionClass(
        crate::css_math_function_value::CSSMathFunctionValue::Create(expression, range),
    ))
}

// cpp: css_alternate_value.h:17-43; css_alternate_value.cc:14-38.
pub struct CSSAlternateValue {
    pub function: CSSFunctionValue,
    pub aliases: CSSValueList,
}
impl CSSValueSubclass for CSSAlternateValue {
    fn CustomCSSText(&self) -> String {
        String::from(
            format!(
                "{}({})",
                GetCSSValueName(self.function.function_id),
                self.aliases.CustomCSSText().Utf8()
            )
            .as_str(),
        )
    }
    fn Equals(&self, other: &Self) -> bool {
        self.function.Equals(&other.function) && self.aliases.Equals(&other.aliases)
    }
}
impl CSSValueRandom for CSSAlternateValue {
    fn HasRandomFunctions(&self) -> bool {
        self.function.arguments.HasRandomFunctions() || self.aliases.HasRandomFunctions()
    }
}
pub fn alternate(function_id: CSSValueID, aliases: Vec<ValueRef>) -> ValueRef {
    Value::Shared(CSSValuePayload::kAlternateClass(
        CSSAlternateValue {
            function: CSSFunctionValue {
                function_id,
                arguments: CSSValueList::new(Vec::new(), ListSeparator::Comma),
            },
            aliases: CSSValueList::new(aliases, ListSeparator::Comma),
        },
    ))
}

/// PropertySetCSSStyleDeclaration's concrete retained mutable-set owner.
/// The CSSOM facade and editing share this exact Rc and CSSValue allocations.
pub struct PropertySetCSSStyleDeclaration {
    execution_context:
        Option<Rc<crate::execution_context::ExecutionContext>>,
    pub(crate) properties: MutablePropertySetRef,
}
impl PropertySetCSSStyleDeclaration {
    // cpp: css_property_value_set.cc:886-899 (MakeGarbageCollected<
    // PropertySetCSSStyleDeclaration>(execution_context, *this)).
    pub fn new(
        context: Option<&Rc<crate::execution_context::ExecutionContext>>,
        set: MutablePropertySetRef,
    ) -> Rc<Self> {
        Rc::new(Self {
            properties: set,
            execution_context: context.cloned(),
        })
    }
    pub fn GetExecutionContext(
        &self,
    ) -> Option<Rc<crate::execution_context::ExecutionContext>> {
        self.execution_context
            .as_ref()
            .filter(|context| !context.IsContextDestroyed())
            .cloned()
    }
    pub fn PropertySetOwner(&self) -> MutablePropertySetRef {
        self.properties.clone()
    }
}


impl crate::media_query_exp::MediaQueryExpSerialization for Value {
    fn CssText(&self) -> String {
        self.CssText()
    }
}

impl crate::media_query_exp::MediaQueryExpSerialization for CSSUnparsedDeclarationValue {
    fn CssText(&self) -> String {
        self.CustomCSSText()
    }
}

impl crate::media_query_exp::MediaQueryExpUnitFlags for Value {
    fn GetUnitFlags(&self) -> u32 {
        match self.Payload() {
            CSSValuePayload::kNumericLiteralClass(value) => value.GetUnitFlags(),
            CSSValuePayload::kMathFunctionClass(value) => value.GetUnitFlags(),
            _ => 0,
        }
    }
}

#[test]
fn css_wide_keywords_share_only_identical_values() {
    let ids = [
        CSSValueID::kInherit, CSSValueID::kInitial, CSSValueID::kUnset,
        CSSValueID::kRevert, CSSValueID::kRevertLayer,
    ];
    for id in ids {
        let value = wide(id).unwrap();
        for other in ids {
            assert_eq!(Rc::ptr_eq(&value, &wide(other).unwrap()), id == other);
        }
    }
    assert!(wide(CSSValueID::kAuto).is_none());
}
