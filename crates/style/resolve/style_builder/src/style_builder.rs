// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Concrete branches of StyleBuilder/StyleBuilderConverter. Untranslated
//! values remain typed errors; no CSS text participates in property application.
#![allow(non_snake_case)]
use style_parser::css_value::ValueRef;
use foundation::StableSort;
use crate::{
    css_primitive_value::UnitType,
    css_value::CSSValuePayload,
    media_queries::MediaValuesCachedData,
    css_values::Value,
    properties::{css_property::CSSProperty, longhand_dispatch::*},
};
use foundation::{Color, IsHorizontalWritingMode};
use style_model::css_registry::{CSSLonghand, CSSModule, CSS_REGISTRY};
use style_values::{CSSPropertyID, CSSValueID};
use foundation::{Length, LengthType};
use layout_style::{
    css::style_color::StyleColor,
    style::{
        computed_style::{ComputedStyle, ComputedStyleBuilder},
        computed_style_constants::{
            ContentDistributionType, ContentPosition, EAnimPlayState, FlexWrapMode, ItemPosition,
            ItemPositionType, OverflowAlignment,
        },
        computed_style_initial_values::ComputedStyleInitialValues,
        css_timing_data::{
            EaseType, FillMode, LinearEasingPoint, PlaybackDirection, StepPosition, TimingDelay,
            TimingFunction, TransitionBehavior, TransitionProperty,
        },
        style_content_alignment_data::StyleContentAlignmentData,
        style_flex_wrap_data::StyleFlexWrapData,
        style_self_alignment_data::StyleSelfAlignmentData,
    },
};
mod anchor_application;
mod animation_application;
mod border_application;
mod box_geometry_application;
mod column_rule_application;
mod corner_application;
mod grid_application;
mod initial_scope_application;
mod layout_misc_application;
mod line_application;
mod list_counter_application;
mod palette_internal_application;
mod reflection_application;
mod rule_inset_application;
mod scroll_application;
mod stable_misc_application;
mod svg_application;
mod svg_presentation_application;
mod text_application;
mod text_box_application;
mod timeline_application;
mod transform_application;
mod typography_application;
mod viewport_application;
mod writing_direction_application;

mod font_core_application;

mod font_variant_application;

mod border_image_application;
mod color_application;
mod color_ui_application;
mod content_application;
mod effects_application;
mod grid_lanes_application;
mod interaction_application;
mod motion_application;
mod render_delay_application;
mod shape_application;
mod timeline_trigger_application;
mod view_transition_application;
pub use color_ui_application::ColorSchemeSettings;

/// Style's font-relative length input. The browser supplies the same resolved
/// font catalog that Layout will use; Style keeps ownership of CSS unit
/// conversion and never reaches into Layout's objects.
// Kept: platform service injected by the embedding (AGENTS 1.5).
pub trait FontMetricsResolver {
    /// Mirrors CSSFontSelector::WillUseFontData at Style's package boundary.
    /// Implementations may record a pure cache miss, but must not perform
    /// platform discovery or I/O from Style.
    fn WillUseFont(&self, _description: &font_engine::description::FontDescription) {}

    fn Metrics(
        &self,
        description: &font_engine::description::FontDescription,
    ) -> Option<font_engine::description::FontMetrics>;
    /// Scale factors for font-size: math on the selected parent font.
    fn MathScriptScales(
        &self,
        _description: &font_engine::description::FontDescription,
    ) -> Option<(f32, f32)> {
        None
    }
    /// FontCache's system font settings (font_cache.h:173-211), which
    /// LayoutThemeFontProviderWin reads for the system font keywords. The
    /// retained FontEngine shares its owner; None means no embedder settings.
    fn SystemFontSettings(
        &self,
    ) -> Option<std::sync::Arc<font_engine::system::SystemFontSettings>> {
        None
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct PropertyConversionContext<'a> {
    pub root_line_height: Option<f32>,
    pub document_text_color: Option<Color>,
    pub font_metrics: Option<&'a dyn FontMetricsResolver>,
    pub root_style: Option<&'a ComputedStyle>,
    // cpp: Settings::GetDefaultFixedFontSize/GetDefaultFontSize, in the same
    // tuple order used by FontBuilderBackend::DefaultFontSizes.
    pub default_font_sizes: Option<(f32, f32)>,
}

pub fn ApplyWithColorSchemeSettings(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    settings: ColorSchemeSettings,
) -> Result {
    RequireBuiltin(id)?;
    if color_ui_application::IsColorUIProperty(id) {
        return color_ui_application::Apply(id, b, parent, v, media, settings);
    }
    Apply(id, b, parent, v, root, media)
}

pub fn ApplyWithColorSchemeSettingsAndRootStyle(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    settings: ColorSchemeSettings,
    root_style: Option<&ComputedStyle>,
    document_text_color: Option<Color>,
    font_metrics: Option<&dyn FontMetricsResolver>,
    default_font_sizes: Option<(f32, f32)>,
) -> Result {
    RequireBuiltin(id)?;
    if color_ui_application::IsColorUIProperty(id) {
        return color_ui_application::Apply(id, b, parent, v, media, settings);
    }
    ApplyWithPropertyContext(
        id,
        b,
        parent,
        v,
        root,
        media,
        PropertyConversionContext {
            root_line_height: root_style
                .map(|style| style.ComputedLineHeight() / style.EffectiveZoom()),
            document_text_color,
            font_metrics,
            root_style,
            default_font_sizes,
        },
    )
}

type Result = std::result::Result<(), LonghandApplicationError>;

// Each public entry may apply a special case before the general dispatch.
#[inline(always)]
fn RequireBuiltin(id: CSSPropertyID) -> Result {
    if CSS_REGISTRY.HasBuiltin(id) {
        Ok(())
    } else {
        Err(LonghandApplicationError::Unsupported(id))
    }
}

/// A fetched image keeps the resource owner's existing identity and its real
/// computed style StyleImage. Only the resource owner may supply this binding.
pub struct FetchedImageBinding {
    resource_id: Option<std::num::NonZeroU64>,
    image: std::ptr::NonNull<layout_style::style::style_image::StyleImage>,
}
impl FetchedImageBinding {
    /// The resource owner supplies a live, GC-traced fetched subtype. This
    /// checked binding cannot turn a generated or pending object into a fetch.
    ///
    /// # Safety
    /// `image` must point to a live GC allocation whose computed style subtype and
    /// resource owner retain the supplied resource identity.
    pub unsafe fn FromResource(
        resource_id: std::num::NonZeroU64,
        image: std::ptr::NonNull<layout_style::style::style_image::StyleImage>,
    ) -> std::result::Result<Self, LonghandApplicationError> {
        if !unsafe { image.as_ref() }.IsImageResource() {
            return Err(LonghandApplicationError::InvalidValue(
                CSSPropertyID::kBackgroundImage,
            ));
        }
        Ok(Self {
            resource_id: Some(resource_id),
            image,
        })
    }
    /// Bind an admitted URL with no published renderable resource. Pending
    /// and failed requests keep fetched-image identity and the resource owner's
    /// URL; their concrete StyleImage carries the distinct lifecycle state.
    pub unsafe fn FromUnpublished(
        image: std::ptr::NonNull<layout_style::style::style_image::StyleImage>,
    ) -> std::result::Result<Self, LonghandApplicationError> {
        if !unsafe { image.as_ref() }.IsImageResource() {
            return Err(LonghandApplicationError::InvalidValue(
                CSSPropertyID::kBackgroundImage,
            ));
        }
        Ok(Self {
            resource_id: None,
            image,
        })
    }
    pub fn ResourceId(&self) -> Option<std::num::NonZeroU64> {
        self.resource_id
    }
    pub fn Image(&self) -> std::ptr::NonNull<layout_style::style::style_image::StyleImage> {
        self.image
    }
}
// cpp: element_style_resources.h:64-95. The element's image resources.
pub use crate::element_style_resources::ElementStyleResources;
// css_to_style_map.cc:119-131, StyleResolverState::GetStyleImage. The calling
// document/resource service installs genuine fetched objects through this
// interface; absent bindings remain typed Unsupported, never a null URL image.
pub fn ApplyWithImageResolver(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    images: &ElementStyleResources<'_>,
) -> Result {
    RequireBuiltin(id)?;
    if CSS_REGISTRY.Contains(CSSModule::Effects) && id == CSSPropertyID::kWebkitBoxReflect {
        return reflection_application::Apply(b, parent, v, root, media, Some(images));
    }
    if CSS_REGISTRY.Longhand(id) == CSSLonghand::BorderImage {
        return border_image_application::Apply(id, b, parent, v, root, media, Some(images));
    }
    if matches!(
        id,
        CSSPropertyID::kBackgroundImage | CSSPropertyID::kMaskImage
    ) {
        return ApplyLayerImages(id, b, parent, v, root, media, Some(images));
    }
    if CSS_REGISTRY.Contains(CSSModule::Lists) && id == CSSPropertyID::kListStyleImage {
        return list_counter_application::Apply(id, b, parent, v, root, media, Some(images));
    }
    if CSS_REGISTRY.Contains(CSSModule::Lists) && id == CSSPropertyID::kContent {
        return content_application::Apply(b, parent, v, root, media, Some(images));
    }
    if CSS_REGISTRY.Contains(CSSModule::Effects)
        && matches!(id, CSSPropertyID::kShapeOutside | CSSPropertyID::kClipPath)
    {
        return effects_application::Apply(id, b, parent, v, root, media, Some(images));
    }
    Apply(id, b, parent, v, root, media)
}

pub fn ApplyWithImageResolverAndColorSchemeSettings(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    images: &ElementStyleResources<'_>,
    settings: ColorSchemeSettings,
    font_metrics: Option<&dyn FontMetricsResolver>,
) -> Result {
    RequireBuiltin(id)?;
    if color_ui_application::IsColorUIProperty(id) {
        return color_ui_application::Apply(id, b, parent, v, media, settings);
    }
    if matches!(
        id,
        CSSPropertyID::kWebkitBoxReflect
            | CSSPropertyID::kBackgroundImage
            | CSSPropertyID::kMaskImage
            | CSSPropertyID::kListStyleImage
            | CSSPropertyID::kContent
            | CSSPropertyID::kShapeOutside
            | CSSPropertyID::kClipPath
    ) || CSS_REGISTRY.Longhand(id) == CSSLonghand::BorderImage
    {
        return ApplyWithImageResolver(id, b, parent, v, root, media, images);
    }
    ApplyWithPropertyContext(
        id,
        b,
        parent,
        v,
        root,
        media,
        PropertyConversionContext {
            font_metrics,
            ..Default::default()
        },
    )
}

pub fn ApplyWithImageResolverColorSchemeAndRootStyle(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    images: &ElementStyleResources<'_>,
    settings: ColorSchemeSettings,
    root_style: Option<&ComputedStyle>,
    document_text_color: Option<Color>,
    font_metrics: Option<&dyn FontMetricsResolver>,
    default_font_sizes: Option<(f32, f32)>,
) -> Result {
    RequireBuiltin(id)?;
    if color_ui_application::IsColorUIProperty(id) {
        return color_ui_application::Apply(id, b, parent, v, media, settings);
    }
    let length_context = PropertyConversionContext {
        root_line_height: root_style
            .map(|style| style.ComputedLineHeight() / style.EffectiveZoom()),
        document_text_color,
        font_metrics,
        root_style,
        default_font_sizes,
    };
    // Resource-bearing properties keep their existing image owner. Some of
    // those properties also contain lengths (for example border-image widths
    // and -webkit-box-reflect offsets), so install the same document-root
    // line-height owner that the ordinary property route receives.
    if matches!(
        id,
        CSSPropertyID::kWebkitBoxReflect
            | CSSPropertyID::kBackgroundImage
            | CSSPropertyID::kMaskImage
            | CSSPropertyID::kListStyleImage
            | CSSPropertyID::kContent
            | CSSPropertyID::kShapeOutside
            | CSSPropertyID::kClipPath
    ) || CSS_REGISTRY.Longhand(id) == CSSLonghand::BorderImage
    {
        let uses_lh = UsesLengthUnit(v, UnitType::kLhs);
        let uses_rlh = UsesLengthUnit(v, UnitType::kRlhs);
        let result = if let Some(root_line_height) = length_context.root_line_height {
            let mut scoped_media = media.clone();
            scoped_media.style_root_line_height = Some(root_line_height);
            ApplyWithImageResolver(id, b, parent, v, root, &scoped_media, images)
        } else {
            ApplyWithImageResolver(id, b, parent, v, root, media, images)
        };
        MarkLineHeightUnitDependencies(b, result.is_ok(), uses_lh, uses_rlh);
        return result;
    }
    ApplyWithPropertyContext(id, b, parent, v, root, media, length_context)
}

// cpp: css_gradient_value.cc:656-837 AddStops and the three CreateGradient methods
// (1371-1465 linear, 1924-2021 radial, 2241-2273 conic).
// Keep target-size-dependent geometry and stop positions symbolic here; Paint
// owns their final normalization against the generated image tile.
fn GradientLengthParts(value: &foundation::Length) -> Option<(f64, f64)> {
    if value.IsFixed() {
        return Some((0.0, value.Pixels() as f64));
    }
    if value.IsPercent() {
        return Some((value.PercentValue() as f64 / 100.0, 0.0));
    }
    if value.IsCalculated() {
        let calculation = value.GetCalculationValue();
        if !calculation.IsExpression() {
            let pair = calculation.GetPixelsAndPercent();
            return Some((
                if pair.has_explicit_percent {
                    pair.percent as f64 / 100.0
                } else {
                    0.0
                },
                if pair.has_explicit_pixels {
                    pair.pixels as f64
                } else {
                    0.0
                },
            ));
        }
    }
    None
}

fn ResolveGradientLength(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<
    layout_style::style::generated_gradient_image::GradientLength,
    LonghandApplicationError,
> {
    use layout_style::style::generated_gradient_image::GradientLength;
    let length = text_application::ConvertLength(id, b, value, root, media)?;
    let (percent, pixels) =
        GradientLengthParts(&length).ok_or(LonghandApplicationError::Unsupported(id))?;
    Ok(GradientLength { percent, pixels })
}

fn ResolveGradientPosition(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &Value,
    horizontal: bool,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<
    layout_style::style::generated_gradient_image::GradientLength,
    LonghandApplicationError,
> {
    use layout_style::style::generated_gradient_image::GradientLength;
    if let CSSValuePayload::kIdentifierClass(keyword) = value.Payload() {
        return Ok(GradientLength {
            percent: match keyword.0 {
                CSSValueID::kLeft | CSSValueID::kTop => 0.0,
                CSSValueID::kRight | CSSValueID::kBottom => 1.0,
                CSSValueID::kCenter => 0.5,
                _ => return Err(LonghandApplicationError::InvalidValue(id)),
            },
            pixels: 0.0,
        });
    }
    if let CSSValuePayload::kValuePairClass(pair) = value.Payload() {
        let CSSValuePayload::kIdentifierClass(edge) = pair.first.Payload() else {
            return Err(LonghandApplicationError::InvalidValue(id));
        };
        let mut offset = ResolveGradientLength(id, b, &pair.second, root, media)?;
        let far = if horizontal {
            edge.0 == CSSValueID::kRight
        } else {
            edge.0 == CSSValueID::kBottom
        };
        if far {
            offset.percent = 1.0 - offset.percent;
            offset.pixels = -offset.pixels;
        }
        return Ok(offset);
    }
    ResolveGradientLength(id, b, value, root, media)
}

#[derive(Clone, Copy)]
enum GradientStopUnit {
    Length,
    Angle,
}

fn ResolveGradientAngle(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<f64, LonghandApplicationError> {
    if let CSSValuePayload::kNumericLiteralClass(number) = value.Payload() {
        return Ok(number.DoubleValue()
            * match number.GetType() {
                UnitType::kDegrees => 1.0,
                UnitType::kRadians => 180.0 / std::f64::consts::PI,
                UnitType::kGradians => 0.9,
                UnitType::kTurns => 360.0,
                UnitType::kPercentage => 3.6,
                _ if number.DoubleValue() == 0.0 => 1.0,
                _ => return Err(LonghandApplicationError::InvalidValue(id)),
            });
    }
    let CSSValuePayload::kMathFunctionClass(math) = value.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    let mut resolver = MathLengthResolver(
        id,
        b.GetFontDescription().ComputedSize(),
        root,
        b.EffectiveZoom(),
        media,
        Some(CurrentComputedLineHeight(b)),
        None,
    );
    math.ComputeValue(&mut resolver, None)
        .map_err(|_| LonghandApplicationError::Unsupported(id))
}

fn ResolveGradientStops(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    stops: &[crate::css_values::CSSGradientColorStop],
    unit: GradientStopUnit,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<
    Vec<layout_style::style::generated_gradient_image::GradientStop>,
    LonghandApplicationError,
> {
    use layout_style::style::generated_gradient_image::{GradientLength, GradientStop};
    if stops.is_empty() {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let mut positions = Vec::with_capacity(stops.len());
    for stop in stops {
        let position = if let Some(value) = &stop.offset {
            match unit {
                GradientStopUnit::Length => ResolveGradientLength(id, b, value, root, media)?,
                GradientStopUnit::Angle => GradientLength {
                    percent: ResolveGradientAngle(id, b, value, root, media)? / 360.0,
                    pixels: 0.0,
                },
            }
        } else {
            GradientLength {
                percent: f64::NAN,
                pixels: f64::NAN,
            }
        };
        positions.push(position);
    }
    if positions[0].percent.is_nan() {
        positions[0] = GradientLength::default();
    }
    if positions
        .last()
        .is_some_and(|position| position.percent.is_nan())
    {
        *positions.last_mut().unwrap() = GradientLength {
            percent: 1.0,
            pixels: 0.0,
        };
    }
    let mut left = 0;
    while left + 1 < positions.len() {
        let right = (left + 1..positions.len())
            .find(|&index| !positions[index].percent.is_nan())
            .unwrap();
        let count = (right - left) as f64;
        let percent_delta = (positions[right].percent - positions[left].percent) / count;
        let pixel_delta = (positions[right].pixels - positions[left].pixels) / count;
        for index in left + 1..right {
            let step = (index - left) as f64;
            positions[index] = GradientLength {
                percent: positions[left].percent + percent_delta * step,
                pixels: positions[left].pixels + pixel_delta * step,
            };
        }
        left = right;
    }
    positions
        .into_iter()
        .zip(stops)
        .map(|(position, stop)| {
            let is_hint = stop.color.is_none();
            let color = if let Some(value) = &stop.color {
                color_ui_application::ConvertStyleColorValue(id, b, value)?
            } else {
                layout_style::css::style_color::StyleColor::from_color(Color::kTransparent)
            };
            Ok(GradientStop {
                offset: position.percent,
                offset_length: position.pixels,
                color,
                is_hint,
            })
        })
        .collect()
}

fn ResolveLinearGradient(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &crate::css_values::CSSLinearGradientValue,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<
    layout_style::style::generated_gradient_image::LinearGradientData,
    LonghandApplicationError,
> {
    use layout_style::style::generated_gradient_image::LinearGradientData;
    let (start, end, angle_degrees, corner) = if let Some(angle) = &value.angle {
        (
            [0.0, 0.0],
            [0.0, 1.0],
            Some(ResolveGradientAngle(id, b, angle, root, media)?),
            None,
        )
    } else if value.prefixed {
        // core/css/css_gradient_value.cc:1400-1409. Reflect each supplied
        // start coordinate across the box. These are actual corners, not
        // the perpendicular projection used by "to <corner>".
        let axis = |side, far| match side {
            None => (0.0, 0.0),
            Some(id) if id == far => (1.0, 0.0),
            Some(_) => (0.0, 1.0),
        };
        let (x0, x1) = axis(value.end_x, CSSValueID::kRight);
        let (y0, y1) = axis(value.end_y, CSSValueID::kBottom);
        ([x0, y0], [x1, y1], None, None)
    } else if value.end_x.is_some() && value.end_y.is_some() {
        let x = if value.end_x == Some(CSSValueID::kRight) {
            1
        } else {
            -1
        };
        let y = if value.end_y == Some(CSSValueID::kBottom) {
            1
        } else {
            -1
        };
        ([0.0, 0.0], [0.0, 1.0], None, Some([x, y]))
    } else {
        let degrees = match value.end_x.or(value.end_y) {
            Some(CSSValueID::kTop) => 0.0,
            Some(CSSValueID::kRight) => 90.0,
            Some(CSSValueID::kLeft) => 270.0,
            _ => 180.0,
        };
        match degrees as i32 {
            0 => ([0.0, 1.0], [0.0, 0.0], None, None),
            90 => ([0.0, 0.0], [1.0, 0.0], None, None),
            270 => ([1.0, 0.0], [0.0, 0.0], None, None),
            _ => ([0.0, 0.0], [0.0, 1.0], None, None),
        }
    };
    Ok(LinearGradientData {
        prefixed: value.prefixed,
        start,
        end,
        angle_degrees,
        corner,
        repeating: value.repeating,
        color_interpolation_space: value.color_interpolation_space,
        hue_interpolation_method: value.hue_interpolation_method,
        stops: ResolveGradientStops(id, b, &value.stops, GradientStopUnit::Length, root, media)?,
    })
}

fn ResolveRadialGradient(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &crate::css_values::CSSRadialGradientValue,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<
    layout_style::style::generated_gradient_image::RadialGradientData,
    LonghandApplicationError,
> {
    use crate::css_values::{CSSRadialGradientExtent as E, CSSRadialGradientShape as S};
    use layout_style::style::generated_gradient_image::{
        GradientLength, RadialGradientData, RadialGradientExtent as RE, RadialGradientShape as RS,
    };
    let shape = match value.shape.unwrap_or(S::Ellipse) {
        S::Circle => RS::Circle,
        S::Ellipse => RS::Ellipse,
    };
    let extent = match value.extent.unwrap_or(E::FarthestCorner) {
        E::ClosestSide => RE::ClosestSide,
        E::ClosestCorner => RE::ClosestCorner,
        E::FarthestSide => RE::FarthestSide,
        E::FarthestCorner => RE::FarthestCorner,
    };
    let explicit = value.size_x.is_some();
    let radius_x = value
        .size_x
        .as_ref()
        .map(|size| ResolveGradientLength(id, b, size, root, media))
        .transpose()?
        .unwrap_or_default();
    let radius_y = value
        .size_y
        .as_ref()
        .map(|size| ResolveGradientLength(id, b, size, root, media))
        .transpose()?
        .unwrap_or_else(|| {
            if shape == RS::Circle {
                radius_x
            } else {
                GradientLength::default()
            }
        });
    Ok(RadialGradientData {
        center_x: ResolveGradientPosition(id, b, &value.position_x, true, root, media)?,
        center_y: ResolveGradientPosition(id, b, &value.position_y, false, root, media)?,
        radius_x,
        radius_y,
        shape,
        extent: if explicit { RE::Explicit } else { extent },
        repeating: value.repeating,
        color_interpolation_space: value.color_interpolation_space,
        hue_interpolation_method: value.hue_interpolation_method,
        stops: ResolveGradientStops(id, b, &value.stops, GradientStopUnit::Length, root, media)?,
    })
}

fn ResolveConicGradient(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &crate::css_values::CSSConicGradientValue,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<
    layout_style::style::generated_gradient_image::ConicGradientData,
    LonghandApplicationError,
> {
    use layout_style::style::generated_gradient_image::ConicGradientData;
    Ok(ConicGradientData {
        center_x: ResolveGradientPosition(id, b, &value.position_x, true, root, media)?,
        center_y: ResolveGradientPosition(id, b, &value.position_y, false, root, media)?,
        angle_degrees: value
            .angle
            .as_ref()
            .map(|angle| ResolveGradientAngle(id, b, angle, root, media))
            .transpose()?
            .unwrap_or(0.0),
        repeating: value.repeating,
        color_interpolation_space: value.color_interpolation_space,
        hue_interpolation_method: value.hue_interpolation_method,
        stops: ResolveGradientStops(id, b, &value.stops, GradientStopUnit::Angle, root, media)?,
    })
}

// cpp: css_to_style_map.cc:119-131. Shared typed image boundary for computed style fields.
fn ResolveStyleImage(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    images: Option<&ElementStyleResources<'_>>,
) -> std::result::Result<
    *mut layout_style::style::style_image::StyleImage,
    LonghandApplicationError,
> {
    use layout_style::style::{
        generated_gradient_image::{
            CSSImageGeneratorValue, CSSLinearGradientValue, StyleGeneratedImage,
        },
        style_image::StyleImage,
    };
    let image = match value.Payload() {
        CSSValuePayload::kIdentifierClass(keyword) if keyword.0 == CSSValueID::kNone => {
            std::ptr::null_mut()
        }
        CSSValuePayload::kImageClass(url) if id == CSSPropertyID::kMaskImage => images
            .ok_or(LonghandApplicationError::Unsupported(id))?
            .ResolveMaskSource(url)?
            .as_ptr(),
        CSSValuePayload::kImageClass(url) => ResolveFetchedImage(id, images, url, None)?,
        CSSValuePayload::kImageSetClass(set) => {
            let mut options = set
                .list
                .values
                .iter()
                .filter_map(|value| match value.Payload() {
                    CSSValuePayload::kImageSetOptionClass(option)
                        if option.resolution.is_finite() && option.resolution > 0.0 =>
                    {
                        Some(option)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            options.stable_sort_by(|left, right| left.resolution.total_cmp(&right.resolution));
            // StyleImageSet::SelectImage uses the effective device scale for
            // the current style environment. Page zoom participates in that
            // scale, so a zoom-only lifecycle must be able to reselect a
            // denser candidate just like a host-DPR change.
            let device_scale =
                if media.device_pixel_ratio.is_finite() && media.device_pixel_ratio > 0.0 {
                    media.device_pixel_ratio
                } else {
                    1.0
                };
            let target = device_scale;
            let option = options
                .iter()
                .copied()
                .find(|option| option.resolution >= target)
                .or_else(|| options.last().copied())
                .ok_or(LonghandApplicationError::InvalidValue(id))?;
            match option.image.Payload() {
                CSSValuePayload::kImageClass(url) => {
                    ResolveFetchedImage(id, images, url, Some(option.resolution))?
                }
                _ => ResolveStyleImage(id, b, &option.image, root, media, images)?,
            }
        }
        CSSValuePayload::kLinearGradientClass(gradient) => {
            let data = ResolveLinearGradient(id, b, gradient, root, media)
                .map_err(|_| LonghandApplicationError::Unsupported(id))?;
            let generator =
                foundation::MakeGarbageCollected(CSSLinearGradientValue::FromResolved(data).WithCSSValue(
                    std::rc::Rc::new(Value::new(CSSValuePayload::kLinearGradientClass(gradient.clone()))),
                ));
            foundation::MakeGarbageCollected(StyleGeneratedImage::new(
                generator.cast::<CSSImageGeneratorValue>(),
                layout_style::css::css_to_length_conversion_data::ContainerSizes::default(),
            ))
            .cast::<StyleImage>()
        }
        CSSValuePayload::kRadialGradientClass(gradient) => {
            use layout_style::style::generated_gradient_image::CSSRadialGradientValue;
            let data = ResolveRadialGradient(id, b, gradient, root, media)
                .map_err(|_| LonghandApplicationError::Unsupported(id))?;
            let generator =
                foundation::MakeGarbageCollected(CSSRadialGradientValue::FromRadial(data).WithCSSValue(
                    std::rc::Rc::new(Value::new(CSSValuePayload::kRadialGradientClass(gradient.clone()))),
                ));
            foundation::MakeGarbageCollected(StyleGeneratedImage::new(
                generator.cast::<CSSImageGeneratorValue>(),
                layout_style::css::css_to_length_conversion_data::ContainerSizes::default(),
            ))
            .cast::<StyleImage>()
        }
        CSSValuePayload::kConicGradientClass(gradient) => {
            use layout_style::style::generated_gradient_image::CSSConicGradientValue;
            let data = ResolveConicGradient(id, b, gradient, root, media)
                .map_err(|_| LonghandApplicationError::Unsupported(id))?;
            let generator =
                foundation::MakeGarbageCollected(CSSConicGradientValue::FromConic(data).WithCSSValue(
                    std::rc::Rc::new(Value::new(CSSValuePayload::kConicGradientClass(gradient.clone()))),
                ));
            foundation::MakeGarbageCollected(StyleGeneratedImage::new(
                generator.cast::<CSSImageGeneratorValue>(),
                layout_style::css::css_to_length_conversion_data::ContainerSizes::default(),
            ))
            .cast::<StyleImage>()
        }
        _ => {
            return Err(LonghandApplicationError::Unsupported(id));
        }
    };
    Ok(image)
}

fn ResolveFetchedImage(
    id: CSSPropertyID,
    images: Option<&ElementStyleResources<'_>>,
    url: &crate::css_values::CSSImageValue,
    resolution: Option<f32>,
) -> std::result::Result<
    *mut layout_style::style::style_image::StyleImage,
    LonghandApplicationError,
> {
    let resolver = images.ok_or(LonghandApplicationError::Unsupported(id))?;
    let binding = match resolution {
        Some(resolution) => resolver.ResolveImageWithResolution(url, resolution),
        None => resolver.ResolveImage(url),
    }
    .map_err(|error| match error {
        LonghandApplicationError::Unsupported(_) => LonghandApplicationError::Unsupported(id),
        LonghandApplicationError::InvalidValue(_) => LonghandApplicationError::InvalidValue(id),
    })?;
    Ok(binding.image.as_ptr())
}

// cpp: generated longhands.cc:3286-3340,10761-10810;
// shared BackgroundImage/MaskImage FillLayer::SetImage/ClearImage loops.
fn ApplyLayerImages(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    images: Option<&ElementStyleResources<'_>>,
) -> Result {
    use layout_style::style::{computed_style_constants::EFillLayerType, fill_layer::FillLayer};
    let mask = id == CSSPropertyID::kMaskImage;
    let initial_image = FillLayer::InitialFillImage(if mask {
        EFillLayerType::kMask
    } else {
        EFillLayerType::kBackground
    });
    let inherit = v.IsInheritedValue();
    let initial = v.IsInitialValue() || v.IsUnsetValue() || inherit && parent.is_none();
    let mut values = Vec::new();
    if initial {
        values.push(initial_image);
    } else if inherit {
        let mut layer = if mask {
            parent.unwrap().MaskLayers()
        } else {
            parent.unwrap().BackgroundLayers()
        } as *const FillLayer;
        while let Some(current) = unsafe { layer.as_ref() } {
            if !current.IsImageSet() {
                break;
            }
            values.push(current.GetImage());
            layer = current.Next();
        }
    } else {
        if let CSSValuePayload::kValueListClass(list) = v.Payload() {
            if list.separator != crate::css_values::ListSeparator::Comma
                || list.values.is_empty()
            {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            for value in &list.values {
                // css_parsing_utils.cc:5515-5539 ParseBackgroundOrMask inserts
                // CSSInitialValue for each omitted image. CSSToStyleMap::
                // MapFillImage (css_to_style_map.cc:119-130) keeps its layer,
                // including a final color-only layer after one or more images.
                values.push(if value.IsInitialValue() {
                    initial_image
                } else {
                    ResolveStyleImage(id, b, value, root, media, images)?
                });
            }
        } else {
            values.push(ResolveStyleImage(id, b, v, root, media, images)?);
        }
    }
    let mut current = if mask {
        b.AccessMaskLayers()
    } else {
        b.AccessBackgroundLayers()
    } as *mut FillLayer;
    let mut previous: *mut FillLayer = std::ptr::null_mut();
    for image in values {
        if current.is_null() {
            current = unsafe { (*previous).EnsureNext() };
        }
        unsafe {
            (*current).SetImage(image);
        }
        previous = current;
        current = unsafe { (*current).NextMut() };
    }
    while let Some(layer) = unsafe { current.as_mut() } {
        layer.ClearImage();
        current = layer.NextMut();
    }
    if inherit && !initial {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    Ok(())
}

// CSSPrimitiveValue::ComputeNumber / ConvertTo<T> share the existing CSSMath
// expression resolver. Missing relative-unit context remains typed Unsupported.
fn ComputeNumber(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<f64, LonghandApplicationError> {
    match v.Payload() {
        CSSValuePayload::kNumericLiteralClass(n)
            if matches!(n.GetType(), UnitType::kNumber | UnitType::kInteger) =>
        {
            Ok(n.DoubleValue())
        }
        CSSValuePayload::kMathFunctionClass(math)
            if math.Category()
                == crate::css_math_expression_node::CalculationResultCategory::Number =>
        {
            math.ComputeValue(
                &mut MathLengthResolver(
                    id,
                    b.GetFontDescription().ComputedSize(),
                    root,
                    b.EffectiveZoom(),
                    media,
                    Some(CurrentComputedLineHeight(b)),
                    None,
                ),
                None,
            )
            .map_err(|_| LonghandApplicationError::Unsupported(id))
        }
        _ => Err(LonghandApplicationError::InvalidValue(id)),
    }
}

// cpp: css_primitive_value.cc:418-424 ComputeLengthDouble; css_numeric_literal_value.cc:131-135
// ComputeLengthPx (the literal has no ComputeLengthDouble).
// Font metric-dependent units are intentionally not approximated with media-query metrics.
pub fn Pixels(
    id: CSSPropertyID,
    value: f64,
    unit: UnitType,
    font: f32,
    root: f32,
    media: &MediaValuesCachedData,
) -> std::result::Result<f64, LonghandApplicationError> {
    // CSSLengthResolver, css_length_resolver.cc:11-117,179-249. Logical
    // viewport units use the target style's writing mode. Min and max
    // select physical dimensions independently of writing mode.
    let viewport_axes = |width: f64, height: f64| {
        if media.style_writing_mode.is_none_or(IsHorizontalWritingMode) {
            (width, height)
        } else {
            (height, width)
        }
    };
    let factor = match unit {
        // SVG attribute parsing produces typed user-unit lengths. Chromium's
        // CSSLengthResolver resolves these like pixels; the caller applies
        // EffectiveZoom once. CSS grammar admission remains with the parser.
        UnitType::kPixels | UnitType::kUserUnits => 1.0,
        UnitType::kEms | UnitType::kQuirkyEms => font as f64,
        UnitType::kRems => root as f64,
        UnitType::kExs => {
            media
                .style_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .ex as f64
        }
        UnitType::kChs => {
            media
                .style_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .ch as f64
        }
        UnitType::kIcs => {
            media
                .style_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .ic as f64
        }
        UnitType::kCaps => {
            media
                .style_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .cap as f64
        }
        UnitType::kRexs => {
            media
                .style_root_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .ex as f64
        }
        UnitType::kRchs => {
            media
                .style_root_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .ch as f64
        }
        UnitType::kRics => {
            media
                .style_root_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .ic as f64
        }
        UnitType::kRcaps => {
            media
                .style_root_font_metrics
                .ok_or(LonghandApplicationError::Unsupported(id))?
                .cap as f64
        }
        UnitType::kCentimeters => 96.0 / 2.54,
        UnitType::kMillimeters => 96.0 / 25.4,
        UnitType::kQuarterMillimeters => 96.0 / 101.6,
        UnitType::kInches => 96.0,
        UnitType::kPoints => 96.0 / 72.0,
        UnitType::kPicas => 16.0,
        UnitType::kViewportWidth | UnitType::kLargeViewportWidth => {
            media.large_viewport_width / 100.0
        }
        UnitType::kViewportHeight | UnitType::kLargeViewportHeight => {
            media.large_viewport_height / 100.0
        }
        UnitType::kViewportInlineSize | UnitType::kLargeViewportInlineSize => {
            viewport_axes(media.large_viewport_width, media.large_viewport_height).0 / 100.0
        }
        UnitType::kViewportBlockSize | UnitType::kLargeViewportBlockSize => {
            viewport_axes(media.large_viewport_width, media.large_viewport_height).1 / 100.0
        }
        UnitType::kViewportMin | UnitType::kLargeViewportMin => {
            media.large_viewport_width.min(media.large_viewport_height) / 100.0
        }
        UnitType::kViewportMax | UnitType::kLargeViewportMax => {
            media.large_viewport_width.max(media.large_viewport_height) / 100.0
        }
        UnitType::kSmallViewportWidth => media.small_viewport_width / 100.0,
        UnitType::kSmallViewportHeight => media.small_viewport_height / 100.0,
        UnitType::kSmallViewportInlineSize => {
            viewport_axes(media.small_viewport_width, media.small_viewport_height).0 / 100.0
        }
        UnitType::kSmallViewportBlockSize => {
            viewport_axes(media.small_viewport_width, media.small_viewport_height).1 / 100.0
        }
        UnitType::kSmallViewportMin => {
            media.small_viewport_width.min(media.small_viewport_height) / 100.0
        }
        UnitType::kSmallViewportMax => {
            media.small_viewport_width.max(media.small_viewport_height) / 100.0
        }
        UnitType::kDynamicViewportWidth => media.dynamic_viewport_width / 100.0,
        UnitType::kDynamicViewportHeight => media.dynamic_viewport_height / 100.0,
        UnitType::kDynamicViewportInlineSize => {
            viewport_axes(media.dynamic_viewport_width, media.dynamic_viewport_height).0 / 100.0
        }
        UnitType::kDynamicViewportBlockSize => {
            viewport_axes(media.dynamic_viewport_width, media.dynamic_viewport_height).1 / 100.0
        }
        UnitType::kDynamicViewportMin => {
            media.dynamic_viewport_width.min(media.dynamic_viewport_height) / 100.0
        }
        UnitType::kDynamicViewportMax => {
            media.dynamic_viewport_width.max(media.dynamic_viewport_height) / 100.0
        }
        // cpp: css_to_length_conversion_data.cc:532-557
        // cpp: css_length_resolver.cc:119-143
        // ContainerSizes is physical. Missing eligible axes use the small
        // viewport, while cqi/cqb select between those physical axes using the
        // target element's writing mode.
        UnitType::kContainerWidth => {
            media
                .style_container_width
                .unwrap_or(media.small_viewport_width)
                / 100.0
        }
        UnitType::kContainerHeight => {
            media
                .style_container_height
                .unwrap_or(media.small_viewport_height)
                / 100.0
        }
        UnitType::kContainerInlineSize => {
            let horizontal = media.style_writing_mode.is_none_or(IsHorizontalWritingMode);
            (if horizontal {
                media
                    .style_container_width
                    .unwrap_or(media.small_viewport_width)
            } else {
                media
                    .style_container_height
                    .unwrap_or(media.small_viewport_height)
            }) / 100.0
        }
        UnitType::kContainerBlockSize => {
            let horizontal = media.style_writing_mode.is_none_or(IsHorizontalWritingMode);
            (if horizontal {
                media
                    .style_container_height
                    .unwrap_or(media.small_viewport_height)
            } else {
                media
                    .style_container_width
                    .unwrap_or(media.small_viewport_width)
            }) / 100.0
        }
        UnitType::kContainerMin => {
            media
                .style_container_width
                .unwrap_or(media.small_viewport_width)
                .min(
                    media
                        .style_container_height
                        .unwrap_or(media.small_viewport_height),
                )
                / 100.0
        }
        UnitType::kContainerMax => {
            media
                .style_container_width
                .unwrap_or(media.small_viewport_width)
                .max(
                    media
                        .style_container_height
                        .unwrap_or(media.small_viewport_height),
                )
                / 100.0
        }
        UnitType::kNumber if value == 0.0 => 1.0,
        _ => return Err(LonghandApplicationError::Unsupported(id)),
    };
    Ok(value * factor)
}

// cpp: css_to_length_conversion_data.cc:101-195 FontSizes::{Ex,Ch,Rex,Rch,Cap,Rcap}
// and css_length_resolver.cc:153-311 ZoomedComputedPixels (no ComputeLength there). Glyph-relative units use the
// selected font's metrics, not the media-query initial-font approximation.
fn PixelsForStyle(
    id: CSSPropertyID,
    value: f64,
    unit: UnitType,
    builder: &mut ComputedStyleBuilder,
    root: f32,
    media: &MediaValuesCachedData,
    context: PropertyConversionContext<'_>,
) -> std::result::Result<f64, LonghandApplicationError> {
    match unit {
        UnitType::kViewportWidth
        | UnitType::kViewportHeight
        | UnitType::kViewportInlineSize
        | UnitType::kViewportBlockSize
        | UnitType::kViewportMin
        | UnitType::kViewportMax
        | UnitType::kSmallViewportWidth
        | UnitType::kSmallViewportHeight
        | UnitType::kSmallViewportInlineSize
        | UnitType::kSmallViewportBlockSize
        | UnitType::kSmallViewportMin
        | UnitType::kSmallViewportMax
        | UnitType::kLargeViewportWidth
        | UnitType::kLargeViewportHeight
        | UnitType::kLargeViewportInlineSize
        | UnitType::kLargeViewportBlockSize
        | UnitType::kLargeViewportMin
        | UnitType::kLargeViewportMax => builder.SetHasStaticViewportUnits(),
        UnitType::kDynamicViewportWidth
        | UnitType::kDynamicViewportHeight
        | UnitType::kDynamicViewportInlineSize
        | UnitType::kDynamicViewportBlockSize
        | UnitType::kDynamicViewportMin
        | UnitType::kDynamicViewportMax => builder.SetHasDynamicViewportUnits(),
        _ => {}
    }
    let glyph = |style: &ComputedStyle| {
        context
            .font_metrics
            .and_then(|resolver| resolver.Metrics(style.GetFontDescription()))
    };
    let current_metrics = || {
        context
            .font_metrics
            .and_then(|resolver| resolver.Metrics(builder.GetFontDescription()))
    };
    let factor = match unit {
        UnitType::kExs => current_metrics()
            .filter(font_engine::description::FontMetrics::HasXHeight)
            .map_or(builder.GetFontDescription().ComputedSize() / 2.0, |m| {
                m.XHeight()
            }),
        UnitType::kChs => current_metrics().map_or(0.0, |m| m.ZeroWidth()),
        UnitType::kIcs => builder.GetFontDescription().ComputedSize(),
        UnitType::kCaps => current_metrics()
            .map_or(builder.GetFontDescription().ComputedSize(), |m| {
                m.CapHeight()
            }),
        UnitType::kRexs => context.root_style.and_then(glyph).map_or(root / 2.0, |m| {
            if m.HasXHeight() {
                m.XHeight()
            } else {
                root / 2.0
            }
        }),
        UnitType::kRchs => context
            .root_style
            .and_then(glyph)
            .map_or(0.0, |m| m.ZeroWidth()),
        UnitType::kRics => root,
        UnitType::kRcaps => context
            .root_style
            .and_then(glyph)
            .map_or(root, |m| m.CapHeight()),
        _ => {
            return Pixels(
                id,
                value,
                unit,
                builder.GetFontDescription().ComputedSize(),
                root,
                media,
            );
        }
    };
    builder.SetHasGlyphRelativeUnits();
    if matches!(
        unit,
        UnitType::kRexs | UnitType::kRchs | UnitType::kRics | UnitType::kRcaps
    ) {
        builder.SetHasRootRelativeUnits();
    }
    Ok(value * f64::from(factor))
}

// cpp: style_builder_converter.cc:2695-2714,2732-2748.
// This is the document StyleResolverState branch; offscreen-canvas defaults
// are a separate converter caller and are not used by property application.
fn ConvertShadow(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &crate::css_values::CSSShadowValue,
    root: f32,
    media: &MediaValuesCachedData,
    root_line_height: Option<f32>,
) -> std::result::Result<layout_style::style::shadow_data::ShadowData, LonghandApplicationError> {
    use layout_style::style::shadow_data::{ShadowData, ShadowStyle};
    let length = |value: &Value| {
        if let CSSValuePayload::kMathFunctionClass(math) = value.Payload() {
            if math.Category() != crate::css_math_expression_node::CalculationResultCategory::Length
            {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            let pixels = math
                .ComputeValue(
                    &mut MathLengthResolver(
                        id,
                        b.GetFontDescription().ComputedSize(),
                        root,
                        b.EffectiveZoom(),
                        media,
                        Some(CurrentComputedLineHeight(b)),
                        root_line_height,
                    ),
                    None,
                )
                .map_err(|_| LonghandApplicationError::Unsupported(id))?;
            return Ok(
                crate::css_value_clamping_utils::CSSValueClampingUtils::ClampLength(pixels)
                    .clamp(-(f32::MAX as f64), f32::MAX as f64) as f32,
            );
        }
        let CSSValuePayload::kNumericLiteralClass(number) = value.Payload() else {
            return Err(LonghandApplicationError::Unsupported(id));
        };
        let unit = number.GetType();
        let mut pixels = Pixels(
            id,
            number.DoubleValue(),
            unit,
            b.GetFontDescription().ComputedSize(),
            root,
            media,
        )?;
        // cpp: CSSLengthResolver::ZoomedComputedPixels. Current-font metrics
        // already carry their effective zoom. The root
        // font input is Blink's specified size, so rem follows
        // FontSizes::Rem(zoom) and still acquires the target zoom here.
        if !matches!(unit, UnitType::kEms | UnitType::kQuirkyEms) {
            pixels *= b.EffectiveZoom() as f64;
        }
        // css_primitive_value.cc:355-360 ComputeLength<float>: ClampLength,
        // then ClampTo<float>; keep extreme literals finite in computed style storage.
        let pixels = crate::css_value_clamping_utils::CSSValueClampingUtils::ClampLength(pixels);
        Ok(pixels.clamp(-(f32::MAX as f64), f32::MAX as f64) as f32)
    };
    if id == CSSPropertyID::kTextShadow && (value.spread.is_some() || value.style.is_some()) {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let offset = gfx::Vector2dF::new(length(&value.x)?, length(&value.y)?);
    let blur = value
        .blur
        .as_deref()
        .map(length)
        .transpose()?
        .unwrap_or(0.0);
    if blur < 0.0 {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let spread = value
        .spread
        .as_deref()
        .map(length)
        .transpose()?
        .unwrap_or(0.0);
    let style = match value.style.as_deref().map(Value::Payload) {
        None => ShadowStyle::kNormal,
        Some(CSSValuePayload::kIdentifierClass(keyword)) if keyword.0 == CSSValueID::kInset => {
            ShadowStyle::kInset
        }
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    };
    let color = match value.color.as_deref() {
        None => StyleColor::CurrentColor(),
        Some(value) => color_ui_application::ConvertStyleColorValue(id, b, value)?,
    };
    Ok(ShadowData::new(offset, blur, spread, style, color, 1.0))
}

// cpp: generated longhands.cc:5556-5569,16772-16785.
fn ApplyShadow(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    inherit: bool,
    initial: bool,
    length_context: PropertyConversionContext<'_>,
) -> Result {
    use foundation::{MakeGarbageCollected, Member};
    use layout_style::style::shadow_list::{ShadowDataVector, ShadowList};
    let shadow = if initial {
        Member::default()
    } else if inherit {
        let p = parent.unwrap();
        if p.EffectiveZoom() != b.EffectiveZoom() {
            return Err(LonghandApplicationError::Unsupported(id));
        }
        Member::from_ptr(if id == CSSPropertyID::kBoxShadow {
            p.BoxShadow()
        } else {
            p.TextShadow()
        })
    } else if matches!(v.Payload(), CSSValuePayload::kIdentifierClass(keyword) if keyword.0 == CSSValueID::kNone)
    {
        Member::default()
    } else {
        let CSSValuePayload::kValueListClass(list) = v.Payload() else {
            return Err(LonghandApplicationError::InvalidValue(id));
        };
        if list.separator != crate::css_values::ListSeparator::Comma
            || list.values.is_empty()
        {
            return Err(LonghandApplicationError::InvalidValue(id));
        }
        let shadows = list
            .values
            .iter()
            .map(|value| {
                let CSSValuePayload::kShadowClass(shadow) = value.Payload() else {
                    return Err(LonghandApplicationError::InvalidValue(id));
                };
                ConvertShadow(id, b, shadow, root, media, length_context.root_line_height)
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Member::from_ptr(MakeGarbageCollected(ShadowList::new(
            ShadowDataVector::from(shadows),
        )))
    };
    if id == CSSPropertyID::kBoxShadow {
        b.SetBoxShadow(shadow);
    } else {
        b.SetTextShadow(shadow);
    }
    if inherit && !initial && v.IsInheritedValue() && !CSSProperty::Get(id).IsInherited() {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    Ok(())
}

fn IsOverflowOutlineProperty(id: CSSPropertyID) -> bool {
    matches!(
        id,
        CSSPropertyID::kOverflowX
            | CSSPropertyID::kOverflowY
            | CSSPropertyID::kZIndex
            | CSSPropertyID::kOutlineColor
            | CSSPropertyID::kOutlineStyle
            | CSSPropertyID::kOutlineWidth
            | CSSPropertyID::kOutlineOffset
    )
}

// cpp: generated longhands.cc:6821-6829,6850-6858;
// style_builder_converter.cc:2287-2294,3823-3837;
// css_identifier_value_mappings.h:1670-1685.
fn ApplyContainer(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    inherit: bool,
    initial: bool,
) -> Result {
    use foundation::{HeapVector, MakeGarbageCollected, Member};
use style_values::{ScopedCSSName, ScopedCSSNameList};
    use layout_style::style::computed_style_constants::EContainerType;
    if id == CSSPropertyID::kContainerName {
        if initial {
            b.SetContainerNameOwned(Member::default());
        } else if inherit {
            b.SetContainerName(parent.unwrap().ContainerName());
        } else if matches!(v.Payload(), CSSValuePayload::kIdentifierClass(value) if value.0 == CSSValueID::kNone)
        {
            b.SetContainerNameOwned(Member::default());
        } else {
            let CSSValuePayload::kValueListClass(list) = v.Payload() else {
                return Err(LonghandApplicationError::InvalidValue(id));
            };
            if list.separator != crate::css_values::ListSeparator::Space
                || list.values.is_empty()
            {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            // Validate before allocating or changing the builder.
            let names = list
                .values
                .iter()
                .map(|value| {
                    let CSSValuePayload::kCustomIdentClass(name) = value.Payload() else {
                        return Err(LonghandApplicationError::InvalidValue(id));
                    };
                    if name.property != CSSPropertyID::kInvalid {
                        return Err(LonghandApplicationError::InvalidValue(id));
                    }
                    Ok(&name.name)
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            // The current production cascade operates on document-root names.
            // Canonical null scope is that domain; shadow TreeScope population and
            // StyleResolverState::SetHasTreeScopedReference remain collaborators.
            let names: HeapVector<Member<ScopedCSSName>> = names
                .into_iter()
                .map(|name| {
                    Member::from_ptr(MakeGarbageCollected(ScopedCSSName::new(
                        name,
                        std::ptr::null(),
                    )))
                })
                .collect();
            b.SetContainerNameOwned(Member::from_ptr(MakeGarbageCollected(
                ScopedCSSNameList::new(names),
            )));
        }
    } else {
        let flags = if initial {
            ComputedStyleInitialValues::InitialContainerType()
        } else if inherit {
            parent.unwrap().ContainerType()
        } else {
            let convert = |value: &Value| {
                let CSSValuePayload::kIdentifierClass(keyword) = value.Payload() else {
                    return Err(LonghandApplicationError::InvalidValue(id));
                };
                Ok(match keyword.0 {
                    CSSValueID::kNormal => EContainerType::kContainerTypeNormal,
                    CSSValueID::kSize => EContainerType::kContainerTypeSize,
                    CSSValueID::kInlineSize => EContainerType::kContainerTypeInlineSize,
                    CSSValueID::kScrollState => EContainerType::kContainerTypeScrollState,
                    CSSValueID::kAnchored => EContainerType::kContainerTypeAnchored,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                }
                .value() as u32)
            };
            match v.Payload() {
                CSSValuePayload::kValueListClass(list) => {
                    if list.separator != crate::css_values::ListSeparator::Space
                        || list.values.is_empty()
                    {
                        return Err(LonghandApplicationError::InvalidValue(id));
                    }
                    let mut flags = 0;
                    for item in &list.values {
                        flags |= convert(item)?;
                    }
                    flags
                }
                _ => convert(v)?,
            }
        };
        b.SetContainerType(flags);
    }
    if inherit && !initial && v.IsInheritedValue() {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    Ok(())
}

// cpp: longhands_custom.cc:7565-7603,7738-7767,7777-7806;
// generated longhands.cc:12089-12099,12120-12133,12174-12176,19755-19771.
fn ApplyOverflowOutline(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    inherit: bool,
    initial: bool,
) -> Result {
    use foundation::{LayoutUnit};
use style_values::{EBorderStyle, EOverflow};
    use CSSPropertyID::*;
    use CSSValueID::*;
    let identifier = || match v.Payload() {
        CSSValuePayload::kIdentifierClass(value) => Ok(value.0),
        _ => Err(LonghandApplicationError::InvalidValue(id)),
    };
    match id {
        kOverflowX | kOverflowY => {
            let x = id == kOverflowX;
            let overflow = if initial {
                if x {
                    ComputedStyleInitialValues::InitialOverflowX()
                } else {
                    ComputedStyleInitialValues::InitialOverflowY()
                }
            } else if inherit {
                let p = parent.unwrap();
                if x {
                    p.OverflowX()
                } else {
                    p.OverflowY()
                }
            } else {
                match identifier()? {
                    kVisible => EOverflow::kVisible,
                    kHidden => EOverflow::kHidden,
                    kScroll => EOverflow::kScroll,
                    kAuto => EOverflow::kAuto,
                    CSSValueID::kOverlay => EOverflow::kOverlay,
                    CSSValueID::kClip => EOverflow::kClip,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                }
            };
            if x {
                b.SetOverflowX(overflow);
                if overflow == EOverflow::kVisible {
                    b.SetHasExplicitOverflowXVisible();
                }
            } else {
                b.SetOverflowY(overflow);
                if overflow == EOverflow::kVisible {
                    b.SetHasExplicitOverflowYVisible();
                }
            }
        }
        kZIndex => {
            if initial
                || inherit && parent.unwrap().HasAutoZIndex()
                || !inherit
                    && matches!(v.Payload(), CSSValuePayload::kIdentifierClass(value) if value.0 == kAuto)
            {
                b.SetHasAutoZIndex();
            } else if inherit {
                b.SetZIndex(parent.unwrap().ZIndex());
            } else {
                let CSSValuePayload::kNumericLiteralClass(number) = v.Payload() else {
                    return Err(LonghandApplicationError::Unsupported(id));
                };
                if number.GetType() != UnitType::kInteger {
                    return Err(LonghandApplicationError::InvalidValue(id));
                }
                // css_numeric_literal_value.cc:137-140 ComputeInteger uses
                // ClampTo<int>(num_); Rust's float cast saturates the same range.
                b.SetZIndex(number.DoubleValue() as i32);
            }
        }
        kOutlineStyle => {
            let (style, auto) = if initial {
                (
                    EBorderStyle::kNone,
                    ComputedStyleInitialValues::InitialOutlineStyleIsAuto(),
                )
            } else if inherit {
                let p = parent.unwrap();
                (p.OutlineStyle(), p.OutlineStyleIsAuto())
            } else {
                let keyword = identifier()?;
                // css_identifier_value_mappings.h:96-110: auto stores dotted
                // plus its independent OutlineIsAuto bit.
                let style = match keyword {
                    kNone => EBorderStyle::kNone,
                    kAuto | kDotted => EBorderStyle::kDotted,
                    kDashed => EBorderStyle::kDashed,
                    kSolid => EBorderStyle::kSolid,
                    kDouble => EBorderStyle::kDouble,
                    kGroove => EBorderStyle::kGroove,
                    kRidge => EBorderStyle::kRidge,
                    CSSValueID::kInset => EBorderStyle::kInset,
                    kOutset => EBorderStyle::kOutset,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                };
                (style, keyword == kAuto)
            };
            b.SetOutlineStyleIsAuto(auto);
            b.SetOutlineStyle(style);
        }
        kOutlineColor => {
            let color = if initial {
                StyleColor::CurrentColor()
            } else if inherit {
                parent.unwrap().OutlineColor().clone()
            } else {
                color_ui_application::ConvertStyleColorValue(id, b, v)?
            };
            b.SetOutlineColor(&color);
        }
        kOutlineWidth | kOutlineOffset => {
            let width = id == kOutlineWidth;
            let length = if initial {
                if width {
                    // OutlineWidth::ApplyInitial uses ZoomedComputedPixels.
                    (ComputedStyleInitialValues::InitialOutlineWidth() as f32 * b.EffectiveZoom())
                        as i32
                } else {
                    ComputedStyleInitialValues::InitialOutlineOffset()
                }
            } else if inherit {
                let p = parent.unwrap();
                // ApplyParentValueIfZoomChanged requires the inherited length
                // conversion data adapter, not a ratio guessed from storage.
                if b.EffectiveZoom() != p.EffectiveZoom() {
                    return Err(LonghandApplicationError::Unsupported(id));
                }
                if width {
                    *p.OutlineWidth()
                } else {
                    *p.OutlineOffset()
                }
            } else {
                if b.EffectiveZoom() != 1.0 {
                    return Err(LonghandApplicationError::Unsupported(id));
                }
                let pixels = match v.Payload() {
                    CSSValuePayload::kIdentifierClass(_) if width => match identifier()? {
                        kThin => 1.0,
                        kMedium => 3.0,
                        kThick => 5.0,
                        _ => return Err(LonghandApplicationError::InvalidValue(id)),
                    },
                    CSSValuePayload::kNumericLiteralClass(number) => Pixels(
                        id,
                        number.DoubleValue(),
                        number.GetType(),
                        b.GetFontDescription().ComputedSize(),
                        root,
                        media,
                    )?,
                    _ => return Err(LonghandApplicationError::Unsupported(id)),
                };
                if width {
                    if pixels < 0.0 {
                        return Err(LonghandApplicationError::InvalidValue(id));
                    }
                    // ConvertBorderWidth computes float before ClampLineWidth.
                    crate::resolver::style_builder_converter::StyleBuilderConverter::ClampLineWidth(
                        pixels as f32 as f64,
                    )
                } else {
                    // style_builder_converter.cc:1992-2003 ConvertOutlineOffset.
                    let absolute = pixels.abs();
                    if absolute > 0.0 && absolute < 1.0 {
                        if pixels > 0.0 {
                            1
                        } else {
                            -1
                        }
                    } else {
                        let integral = absolute
                            .floor()
                            .clamp(0.0, LayoutUnit::Max().ToInt() as f64)
                            as i32;
                        if pixels < 0.0 {
                            -integral
                        } else {
                            integral
                        }
                    }
                }
            };
            if width {
                b.SetOutlineWidthOwned(length);
            } else {
                b.SetOutlineOffsetOwned(length);
            }
        }
        _ => unreachable!(),
    }
    if inherit && !initial && v.IsInheritedValue() {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    Ok(())
}

// cpp: CSSLengthResolver::ZoomedComputedPixels and CSSPrimitiveValue
// ComputeLengthDouble. Existing literal conversion supplies actual font/root
// and viewport metrics; absolute and viewport units use the target zoom.
pub fn MathLengthResolver<'a>(
    id: CSSPropertyID,
    font: f32,
    root: f32,
    zoom: f32,
    media: &'a MediaValuesCachedData,
    line_height: Option<f32>,
    root_line_height: Option<f32>,
) -> impl crate::css_math_expression_node::CSSMathLengthResolver + 'a {
    move |value, unit| {
        if unit == UnitType::kLhs {
            // css_length_resolver.cc:295-297 and
            // css_to_length_conversion_data.cc:208-217. Computed line height
            // is already zoomed for this target style, just like
            // LineHeightSize::Lh(target_zoom).
            return line_height
                .map(|line_height| value * line_height as f64)
                .ok_or(crate::css_math_expression_node::MathError::MissingLengthContext);
        }
        if unit == UnitType::kRlhs {
            return root_line_height
                .or(media.style_root_line_height)
                .map(|line_height| value * line_height as f64 * zoom as f64)
                .ok_or(crate::css_math_expression_node::MathError::MissingLengthContext);
        }
        let pixels = Pixels(id, value, unit, font, root, media)
            .map_err(|_| crate::css_math_expression_node::MathError::MissingLengthContext)?;
        Ok(
            if matches!(
                unit,
                UnitType::kEms
                    | UnitType::kQuirkyEms
                    | UnitType::kExs
                    | UnitType::kChs
                    | UnitType::kIcs
                    | UnitType::kCaps
                    | UnitType::kRexs
                    | UnitType::kRchs
                    | UnitType::kRics
                    | UnitType::kRcaps
            ) {
                pixels
            } else {
                pixels * zoom as f64
            },
        )
    }
}

// Blink style_builder_converter.cc:1735-1759 and css_to_length_conversion_data.cc:
// 391-487. Track conversion visits the CSSValueList of an auto-repeat too.
// Keep the same dependencies so font completion revisits provisional lengths.
fn UsesLengthUnit(value: &Value, unit: UnitType) -> bool {
    match value.Payload() {
        CSSValuePayload::kNumericLiteralClass(value) => value.GetType() == unit,
        CSSValuePayload::kMathFunctionClass(value) => value.expression.UsesUnit(unit),
        CSSValuePayload::kValuePairClass(value) => {
            UsesLengthUnit(&value.first, unit) || UsesLengthUnit(&value.second, unit)
        }
        // The repeat count is stored separately from the list of tracks.
        CSSValuePayload::kGridIntegerRepeatClass(repeat)
            if UsesLengthUnit(&repeat.repetitions, unit) =>
        {
            true
        }
        _ if value.IsValueList() => value
            .ValueListView()
            .values
            .iter()
            .any(|entry| UsesLengthUnit(entry, unit)),
        _ => false,
    }
}

fn MarkLineHeightUnitDependencies(
    b: &mut ComputedStyleBuilder,
    applied: bool,
    uses_lh: bool,
    uses_rlh: bool,
) {
    if applied && uses_lh {
        b.SetHasGlyphRelativeUnits();
        b.SetHasLineHeightRelativeUnits();
    }
    if applied && uses_rlh {
        b.SetHasGlyphRelativeUnits();
        b.SetHasLineHeightRelativeUnits();
        b.SetHasRootRelativeUnits();
    }
}

// css_to_length_conversion_data.cc:208-217 LineHeightSize::Lh. The builder's
// font and line-height are the live StyleResolverState owner after the
// high-priority font/line-height cascade pass.
pub fn CurrentComputedLineHeight(builder: &ComputedStyleBuilder) -> f32 {
    let font = builder.GetFont();
    if font.is_null() {
        return 0.0;
    }
    ComputedStyle::ComputedLineHeightFromLength(builder.LineHeight(), unsafe { &*font })
}
fn ResolveNumericMathList(
    id: CSSPropertyID,
    v: &Value,
) -> std::result::Result<Option<ValueRef>, LonghandApplicationError> {
    match v.Payload() {
        CSSValuePayload::kMathFunctionClass(m) => {
            if matches!(
                m.Category(),
                crate::css_math_expression_node::CalculationResultCategory::Length
                    | crate::css_math_expression_node::CalculationResultCategory::LengthFunction
            ) {
                return Err(LonghandApplicationError::Unsupported(id));
            }
            let value = m
                .ComputeValue(
                    &mut |_, _| {
                        Err(crate::css_math_expression_node::MathError::MissingLengthContext)
                    },
                    None,
                )
                .map_err(|_| LonghandApplicationError::InvalidValue(id))?;
            Ok(Some(crate::css_values::numeric(
                crate::css_value_clamping_utils::CSSValueClampingUtils::ClampDouble(value),
                m.expression
                    .CanonicalUnit()
                    .ok_or(LonghandApplicationError::InvalidValue(id))?,
            )))
        }
        CSSValuePayload::kValueListClass(list) => {
            let mut changed = false;
            let mut values = Vec::new();
            for child in &list.values {
                if let Some(value) = ResolveNumericMathList(id, child)? {
                    changed = true;
                    values.push(value)
                } else {
                    values.push(child.clone())
                }
            }
            Ok(changed.then(|| crate::css_values::list(values, list.separator)))
        }
        _ => Ok(None),
    }
}
// StyleResolverState::UpdateLengthConversionData installs the current
// FontSizeStyle's LineHeightSize before a winning declaration is converted.
// Reconstruct that owner for the production computed style builder and preserve
// Blink's dependency bits only after successful application. This is
// value-generic: no UA selector or control type participates in conversion.
pub fn Apply(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
) -> Result {
    ApplyWithPropertyContext(
        id,
        b,
        parent,
        v,
        root,
        media,
        PropertyConversionContext::default(),
    )
}

fn ApplyWithPropertyContext(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    length_context: PropertyConversionContext<'_>,
) -> Result {
    RequireBuiltin(id)?;
    let uses_lh = UsesLengthUnit(v, UnitType::kLhs);
    let uses_rlh = UsesLengthUnit(v, UnitType::kRlhs);
    let uses_glyph_units = [
        UnitType::kExs,
        UnitType::kChs,
        UnitType::kIcs,
        UnitType::kCaps,
    ]
    .into_iter()
    .any(|unit| UsesLengthUnit(v, unit));
    let uses_root_glyph_units = [
        UnitType::kRexs,
        UnitType::kRchs,
        UnitType::kRics,
        UnitType::kRcaps,
    ]
    .into_iter()
    .any(|unit| UsesLengthUnit(v, unit));
    let scoped_media;
    let media =
        if length_context.root_line_height.is_some() || length_context.font_metrics.is_some() {
            scoped_media = {
                let mut media = media.clone();
                media.style_root_line_height = length_context.root_line_height;
                if let Some(resolver) = length_context.font_metrics {
                    media.style_font_metrics = Some(FontRelativeMetrics(
                        b.GetFontDescription(),
                        resolver.Metrics(b.GetFontDescription()),
                        1.0,
                    ));
                    media.style_root_font_metrics =
                        Some(if let Some(style) = length_context.root_style {
                            FontRelativeMetrics(
                                style.GetFontDescription(),
                                resolver.Metrics(style.GetFontDescription()),
                                b.EffectiveZoom() / style.EffectiveZoom(),
                            )
                        } else {
                            FontRelativeMetrics(
                                b.GetFontDescription(),
                                resolver.Metrics(b.GetFontDescription()),
                                1.0,
                            )
                        });
                }
                media
            };
            &scoped_media
        } else {
            media
        };
    let resolved_line_height_value = match v.Payload() {
        CSSValuePayload::kNumericLiteralClass(value) if value.GetType() == UnitType::kLhs => {
            Some(crate::css_values::numeric(
                value.DoubleValue() * CurrentComputedLineHeight(b) as f64,
                UnitType::kPixels,
            ))
        }
        CSSValuePayload::kNumericLiteralClass(value) if value.GetType() == UnitType::kRlhs => {
            length_context.root_line_height.map(|line_height| {
                crate::css_values::numeric(
                    value.DoubleValue() * line_height as f64 * b.EffectiveZoom() as f64,
                    UnitType::kPixels,
                )
            })
        }
        _ => None,
    };
    let value = resolved_line_height_value.as_deref().unwrap_or(v);
    let result = ApplyResolved(id, b, parent, value, root, media, length_context);
    MarkLineHeightUnitDependencies(b, result.is_ok(), uses_lh, uses_rlh);
    if result.is_ok() && (uses_glyph_units || uses_root_glyph_units) {
        b.SetHasGlyphRelativeUnits();
        if uses_root_glyph_units {
            b.SetHasRootRelativeUnits();
        }
    }
    result
}

fn FontRelativeMetrics(
    description: &font_engine::description::FontDescription,
    metrics: Option<font_engine::description::FontMetrics>,
    scale: f32,
) -> crate::media_queries::media_values_cached::FontRelativeLengthMetrics {
    let size = description.ComputedSize();
    crate::media_queries::media_values_cached::FontRelativeLengthMetrics {
        ex: metrics
            .as_ref()
            .filter(|metrics| metrics.HasXHeight())
            .map_or(size / 2.0, |metrics| metrics.XHeight())
            * scale,
        ch: metrics
            .as_ref()
            .filter(|metrics| metrics.HasZeroWidth())
            .map_or(0.0, |metrics| metrics.ZeroWidth())
            * scale,
        // Blink uses the CJK water ideograph's advance when available. The
        // font service currently exposes no ideographic advance through its
        // metrics boundary, so the specified em fallback is retained here.
        ic: size * scale,
        cap: metrics.as_ref().map_or(size, |metrics| metrics.CapHeight()) * scale,
    }
}

// cpp: style_builder.cc:78-134 ApplyPhysicalProperty, generated longhands.cc Apply* (no source lines).
fn ApplyResolved(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    root: f32,
    media: &MediaValuesCachedData,
    length_context: PropertyConversionContext<'_>,
) -> Result {
    if !crate::corner_features::IsExposed(id) {
        return Err(LonghandApplicationError::Unsupported(id));
    }
    if !crate::render_delay_features::IsExposed(id) {
        return Err(LonghandApplicationError::Unsupported(id));
    }
    if super::position_repeat_application::IsPositionRepeatProperty(id) {
        return super::position_repeat_application::Apply(id, b, parent, v, root, media);
    }
    let longhand = CSS_REGISTRY.Longhand(id);
    style_model::dispatch_css_longhand!(longhand, {
        CSSLonghand::TimelineTrigger => timeline_trigger_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::ViewTransition => view_transition_application::Apply(id, b, parent, v),
        CSSLonghand::Motion => motion_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::Anchor => anchor_application::Apply(id, b, parent, v),
        CSSLonghand::Effects => effects_application::Apply(id, b, parent, v, root, media, None),
        CSSLonghand::Corner => corner_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::InitialScope => initial_scope_application::Apply(id, b, parent, v),
        CSSLonghand::RenderDelay => render_delay_application::ApplyInternal(id, b, parent, v, root, media),
        CSSLonghand::BorderImage => border_image_application::Apply(id, b, parent, v, root, media, None),
        CSSLonghand::Interaction => interaction_application::Apply(id, b, parent, v),
        CSSLonghand::PaletteInternal => palette_internal_application::Apply(id, b, parent, v),
        CSSLonghand::ColumnRule => column_rule_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::RuleInset => rule_inset_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::TextBox => text_box_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::Typography => typography_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::Line => line_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::Scroll => scroll_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::ListCounter => list_counter_application::Apply(id, b, parent, v, root, media, None),
        CSSLonghand::Timeline => timeline_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::Viewport => viewport_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::SVGPresentation => svg_presentation_application::Apply(id, b, parent, v, root, media),
        CSSLonghand::GridLanes => grid_lanes_application::ApplyInternal(b, parent, v),
        CSSLonghand::Reflection => reflection_application::Apply(b, parent, v, root, media, None),
        // Font variants need the inherit and initial flags computed below.
    }, CSSLonghand::FontVariant | CSSLonghand::General);
    if color_application::IsProperty(id) {
        return color_application::Apply(
            id,
            b,
            parent,
            v,
            length_context.document_text_color,
            root,
            media,
        );
    }
    if color_ui_application::IsColorUIProperty(id) {
        return color_ui_application::Apply(
            id,
            b,
            parent,
            v,
            media,
            ColorSchemeSettings::default(),
        );
    }
    if stable_misc_application::IsProperty(id) {
        return stable_misc_application::Apply(id, b, parent, v, root, media);
    }
    if id == CSSPropertyID::kTextEmphasisColor
        && (v.IsInitialValue() || v.IsInheritedValue() || v.IsUnsetValue())
    {
        return typography_application::Apply(id, b, parent, v, root, media);
    }
    if id == CSSPropertyID::kLineHeight {
        return font_variant_application::ApplyLineHeight(b, parent, v, root, media);
    }
    if layout_misc_application::IsLayoutProperty(id) {
        return layout_misc_application::Apply(id, b, parent, v, root, media);
    }
    if box_geometry_application::IsProperty(id) {
        return box_geometry_application::Apply(id, b, parent, v, root, media);
    }
    if matches!(id, CSSPropertyID::kDirection | CSSPropertyID::kWritingMode) {
        return writing_direction_application::Apply(id, b, parent, v);
    }
    if text_application::IsTextProperty(id) {
        return text_application::Apply(id, b, parent, v, root, media);
    }
    if CSS_REGISTRY.Contains(CSSModule::Transforms)
        && transform_application::IsTransformProperty(id)
    {
        return transform_application::Apply(id, b, parent, v, root, media);
    }
    if CSS_REGISTRY.Contains(CSSModule::SVG) && svg_application::IsSVGProperty(id) {
        return svg_application::Apply(id, b, parent, v, root, media);
    }
    if border_application::IsBorderProperty(id) {
        return border_application::Apply(id, b, parent, v, root, media);
    }
    if matches!(
        id,
        CSSPropertyID::kBackgroundImage | CSSPropertyID::kMaskImage
    ) {
        return ApplyLayerImages(id, b, parent, v, root, media, None);
    }
    // Font longhands own their conversion because spacing and size changes
    // must update the staged FontDescription without constructing a platform
    // Font before the layout host installs its resolver. In particular, do
    // not let the generic math fast path call ComputedStyleBuilder's direct
    // SetWordSpacing/SetLetterSpacing helpers.
    if font_core_application::IsProperty(id) {
        let inherit =
            v.IsInheritedValue() || v.IsUnsetValue() && CSSProperty::Get(id).IsInherited();
        let initial = v.IsInitialValue()
            || v.IsUnsetValue() && !CSSProperty::Get(id).IsInherited()
            || inherit && parent.is_none();
        if inherit && !initial && v.IsInheritedValue() {
            b.SetHasExplicitInheritance();
            parent.unwrap().SetChildHasExplicitInheritance();
        }
        return font_core_application::Apply(
            id,
            b,
            parent,
            v,
            root,
            media,
            inherit,
            initial,
            length_context,
        );
    }
    if let CSSValuePayload::kMathFunctionClass(math) = v.Payload() {
        use crate::css_math_expression_node::CalculationResultCategory as C;
        if [
            UnitType::kViewportWidth,
            UnitType::kViewportHeight,
            UnitType::kViewportInlineSize,
            UnitType::kViewportBlockSize,
            UnitType::kViewportMin,
            UnitType::kViewportMax,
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
        ]
        .into_iter()
        .any(|unit| math.expression.UsesUnit(unit))
        {
            b.SetHasStaticViewportUnits();
        }
        if [
            UnitType::kDynamicViewportWidth,
            UnitType::kDynamicViewportHeight,
            UnitType::kDynamicViewportInlineSize,
            UnitType::kDynamicViewportBlockSize,
            UnitType::kDynamicViewportMin,
            UnitType::kDynamicViewportMax,
        ]
        .into_iter()
        .any(|unit| math.expression.UsesUnit(unit))
        {
            b.SetHasDynamicViewportUnits();
        }
        let font = if id == CSSPropertyID::kFontSize {
            parent.map_or(media.em_size, |p| p.GetFontDescription().SpecifiedSize())
        } else {
            b.GetFontDescription().ComputedSize()
        };
        let mut resolver = MathLengthResolver(
            id,
            font,
            root,
            if id == CSSPropertyID::kFontSize {
                1.0
            } else {
                b.EffectiveZoom()
            },
            media,
            Some(CurrentComputedLineHeight(b)),
            length_context.root_line_height,
        );
        if id == CSSPropertyID::kFontSize && math.Category() == C::LengthFunction {
            let number = math
                .ComputeValue(&mut resolver, Some(font as f64))
                .map_err(|_| LonghandApplicationError::Unsupported(id))?;
            return Apply(
                id,
                b,
                parent,
                &crate::css_values::numeric(number, UnitType::kPixels),
                root,
                media,
            );
        }
        if math.Category() == C::LengthFunction {
            let length = math
                .ConvertToLength(&mut resolver)
                .map_err(|_| LonghandApplicationError::Unsupported(id))?;
            return ApplyConvertedLength(id, b, &length);
        }
        let mut number = math
            .ComputeValue(&mut resolver, None)
            .map_err(|_| LonghandApplicationError::Unsupported(id))?;
        let mut unit = math
            .expression
            .CanonicalUnit()
            .ok_or(LonghandApplicationError::InvalidValue(id))?;
        if math.Category() == C::Percent
            && matches!(
                id,
                CSSPropertyID::kOpacity
                    | CSSPropertyID::kFillOpacity
                    | CSSPropertyID::kFloodOpacity
                    | CSSPropertyID::kStopOpacity
                    | CSSPropertyID::kStrokeOpacity
            )
        {
            number /= 100.0;
            unit = UnitType::kNumber;
        }
        number = match math.Category() {
            C::Angle => crate::css_value_clamping_utils::CSSValueClampingUtils::ClampAngle(number),
            C::Length => {
                crate::css_value_clamping_utils::CSSValueClampingUtils::ClampLength(number)
            }
            _ => crate::css_value_clamping_utils::CSSValueClampingUtils::ClampDouble(number),
        };
        if matches!(
            math.range,
            crate::css_math_function_value::ValueRange::Integer
                | crate::css_math_function_value::ValueRange::NonNegativeInteger
                | crate::css_math_function_value::ValueRange::PositiveInteger
        ) {
            unit = UnitType::kInteger;
        }
        return Apply(
            id,
            b,
            parent,
            &crate::css_values::numeric(number, unit),
            root,
            media,
        );
    }
    if CSS_REGISTRY.Contains(CSSModule::Animations) && IsTimingStorageProperty(id) {
        if let Some(value) = ResolveNumericMathList(id, v)? {
            return Apply(id, b, parent, &value, root, media);
        }
    }
    let inherit = v.IsInheritedValue() || v.IsUnsetValue() && CSSProperty::Get(id).IsInherited();
    let initial = v.IsInitialValue()
        || v.IsUnsetValue() && !CSSProperty::Get(id).IsInherited()
        || inherit && parent.is_none();
    if CSS_REGISTRY.Contains(CSSModule::Grid) && grid_application::IsGridProperty(id) {
        return grid_application::Apply(id, b, parent, v, root, media, inherit, initial);
    }
    if CSS_REGISTRY.Contains(CSSModule::Animations)
        && animation_application::IsAnimationProperty(id)
    {
        return animation_application::Apply(id, b, parent, v, root, media, inherit, initial);
    }
    if CSS_REGISTRY.Contains(CSSModule::Fonts) && longhand == CSSLonghand::FontVariant {
        if inherit && !initial && v.IsInheritedValue() {
            b.SetHasExplicitInheritance();
            parent.unwrap().SetChildHasExplicitInheritance();
        }
        return font_variant_application::Apply(id, b, parent, v, inherit, initial);
    }
    if matches!(id, CSSPropertyID::kBoxShadow | CSSPropertyID::kTextShadow) {
        return ApplyShadow(
            id,
            b,
            parent,
            v,
            root,
            media,
            inherit,
            initial,
            length_context,
        );
    }
    if matches!(
        id,
        CSSPropertyID::kContainerName | CSSPropertyID::kContainerType
    ) {
        return ApplyContainer(id, b, parent, v, inherit, initial);
    }
    if IsOverflowOutlineProperty(id) {
        return ApplyOverflowOutline(id, b, parent, v, root, media, inherit, initial);
    }
    if CSS_REGISTRY.Contains(CSSModule::Lists) && id == CSSPropertyID::kContent {
        return content_application::Apply(b, parent, v, root, media, None);
    }
    if CSS_REGISTRY.Contains(CSSModule::Animations) && IsTimingStorageProperty(id) {
        if inherit && !initial && v.IsInheritedValue() {
            b.SetHasExplicitInheritance();
            parent.unwrap().SetChildHasExplicitInheritance();
        }
        return ApplyTimingStorage(id, b, parent, v, inherit, initial);
    }
    if matches!(
        id,
        CSSPropertyID::kFontFeatureSettings
            | CSSPropertyID::kFontVariationSettings
            | CSSPropertyID::kFontStretch
            | CSSPropertyID::kFontKerning
            | CSSPropertyID::kFontOpticalSizing
    ) {
        if inherit && !initial && v.IsInheritedValue() {
            b.SetHasExplicitInheritance();
            parent.unwrap().SetChildHasExplicitInheritance();
        }
        return ApplyFont(id, b, parent, v, root, media, inherit, initial);
    }
    if inherit {
        if v.IsInheritedValue() && !CSSProperty::Get(id).IsInherited() {
            b.SetHasExplicitInheritance();
            parent.unwrap().SetChildHasExplicitInheritance();
        }
        return ApplyInherit(id, b, parent.unwrap());
    }
    if initial {
        return ApplyInitial(id, b);
    }
    match id {
        CSSPropertyID::kAlignContent | CSSPropertyID::kJustifyContent => {
            return ApplyConvertedContentAlignment(id, b, &ConvertContentAlignment(id, v)?);
        }
        CSSPropertyID::kAlignItems
        | CSSPropertyID::kAlignSelf
        | CSSPropertyID::kJustifyItems
        | CSSPropertyID::kJustifySelf => {
            return ApplyConvertedSelfAlignment(id, b, &ConvertSelfAlignment(id, v)?);
        }
        CSSPropertyID::kFlexWrap => {
            return ApplyConvertedFlexWrap(id, b, &ConvertFlexWrap(id, v)?);
        }
        _ => {}
    }
    match v.Payload() {
        // core/css/properties/longhands/longhands_custom.cc:3910-3974.
        // AdjustDisplayKeywords collapses legacy pairs into identifiers.
        // The remaining lists retain the outside, inside and list-item roles.
        CSSValuePayload::kValueListClass(list) if id == CSSPropertyID::kDisplay => {
            use style_parser::property_parser::ValidateDisplayKeywords;
            use style_values::{CSSValueID as V, EDisplay as D};
            let invalid = || LonghandApplicationError::InvalidValue(id);
            let keywords = list.values.iter().map(|v| Identifier(id, v).unwrap_or(V::kInvalid));
            let display = ValidateDisplayKeywords(keywords).ok_or_else(invalid)?;
            let inline = display.outside == Some(V::kInline);
            let (block, inline_type) = match (display.list_item, display.inside) {
                (true, None | Some(V::kFlow)) => (D::kListItem, D::kInlineListItem),
                (true, Some(V::kFlowRoot)) => (D::kFlowRootListItem, D::kInlineFlowRootListItem),
                (false, Some(V::kFlow)) => (D::kBlock, D::kInline),
                (false, Some(V::kFlowRoot)) => (D::kFlowRoot, D::kInlineBlock),
                (false, Some(V::kTable)) => (D::kTable, D::kInlineTable),
                (false, Some(V::kFlex)) => (D::kFlex, D::kInlineFlex),
                (false, Some(V::kGrid)) => (D::kGrid, D::kInlineGrid),
                (false, Some(V::kMath)) => (D::kBlockMath, D::kMath),
                (false, Some(V::kRuby)) => (D::kBlockRuby, D::kRuby),
                _ => return Err(invalid()),
            };
            b.SetDisplay(if inline { inline_type } else { block });
            b.SetDisplayLayoutCustomName(&ComputedStyleInitialValues::InitialDisplayLayoutCustomName());
            Ok(())
        }
        CSSValuePayload::kIdentifierClass(value) => {
            use CSSValueID::*;
            if let Some(width) = match value.0 {
                kThin => Some(1),
                kMedium => Some(3),
                kThick => Some(5),
                _ => None,
            } {
                if ApplyConvertedBorderWidth(id, b, &width).is_ok() {
                    return Ok(());
                }
            }
            let length = match value.0 {
                kAuto => Some(Length::new(0.0, LengthType::kAuto)),
                kNone => Some(Length::new(0.0, LengthType::kNone)),
                kMinContent => Some(Length::new(0.0, LengthType::kMinContent)),
                kMaxContent => Some(Length::new(0.0, LengthType::kMaxContent)),
                kFitContent => Some(Length::new(0.0, LengthType::kFitContent)),
                kStretch => Some(Length::new(0.0, LengthType::kStretch)),
                _ => None,
            };
            if let Some(length) = length {
                if ApplyConvertedLength(id, b, &length).is_ok() {
                    return Ok(());
                }
            }
            let color = if value.0 == kCurrentcolor {
                Some(StyleColor::CurrentColor())
            } else {
                crate::parser::property_parser_metadata::NamedColor(
                    crate::css_value_keywords::GetCSSValueName(value.0),
                )
                .map(StyleColor::from_color)
            };
            if let Some(color) = color {
                return ApplyColor(id, b, parent, &color);
            }
            ApplyIdentifier(id, b, value.0)
        }
        CSSValuePayload::kNumericLiteralClass(value) => {
            if value.IsNumber() {
                if let Ok(()) = ApplyNumber(id, b, value.DoubleValue()) {
                    return Ok(());
                }
            }
            if value.GetType() != UnitType::kPercentage {
                if let Ok(px) = PixelsForStyle(
                    id,
                    value.DoubleValue(),
                    value.GetType(),
                    b,
                    root,
                    media,
                    length_context,
                ) {
                    let width=crate::resolver::style_builder_converter::StyleBuilderConverter::ClampLineWidth(px as f32 as f64);
                    if ApplyConvertedBorderWidth(id, b, &width).is_ok() {
                        return Ok(());
                    }
                }
            }
            let length = if value.GetType() == UnitType::kPercentage {
                Length::Percent(value.DoubleValue())
            } else {
                // CSSPrimitiveValue::ComputeLength<Length>: Length::Fixed of
                // ClampToCSSLengthRange (css_primitive_value.cc:328-332).
                Length::Fixed(layout_style::css::css_primitive_value::ClampToCSSLengthRange(
                    PixelsForStyle(
                        id,
                        value.DoubleValue(),
                        value.GetType(),
                        b,
                        root,
                        media,
                        length_context,
                    )?,
                ))
            };
            ApplyConvertedLength(id, b, &length)
        }
        CSSValuePayload::kColorClass(value) => {
            ApplyColor(id, b, parent, &StyleColor::from_color(value.0))
        }
        _ => Err(LonghandApplicationError::Unsupported(id)),
    }
}

// cpp: generated longhands.cc:2351-2649,2826-2852,17527-17737.
fn IsTimingStorageProperty(id: CSSPropertyID) -> bool {
    matches!(
        id,
        CSSPropertyID::kAnimationDelay
            | CSSPropertyID::kAnimationDuration
            | CSSPropertyID::kAnimationDirection
            | CSSPropertyID::kAnimationFillMode
            | CSSPropertyID::kAnimationIterationCount
            | CSSPropertyID::kAnimationPlayState
            | CSSPropertyID::kAnimationTimingFunction
            | CSSPropertyID::kTransitionDelay
            | CSSPropertyID::kTransitionDuration
            | CSSPropertyID::kTransitionProperty
            | CSSPropertyID::kTransitionBehavior
            | CSSPropertyID::kTransitionTimingFunction
    )
}

fn MapList<T>(
    id: CSSPropertyID,
    value: &Value,
    mut convert: impl FnMut(&Value) -> std::result::Result<T, LonghandApplicationError>,
) -> std::result::Result<Vec<T>, LonghandApplicationError> {
    let CSSValuePayload::kValueListClass(list) = value.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    if list.values.is_empty() {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    list.values.iter().map(|value| convert(value)).collect()
}

// cpp: CSSPrimitiveValue::ComputeSeconds; CSSToStyleMap::MapAnimationTimingDelay.
fn Seconds(id: CSSPropertyID, value: &Value) -> std::result::Result<f64, LonghandApplicationError> {
    let CSSValuePayload::kNumericLiteralClass(number) = value.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    let seconds = match number.GetType() {
        UnitType::kSeconds => number.DoubleValue(),
        UnitType::kMilliseconds => number.DoubleValue() / 1000.0,
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    };
    Ok(seconds)
}

// cpp: CSSToStyleMap::MapAnimationTimingFunction (css_to_style_map.cc:471-529).
fn MapTimingFunction(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<foundation::ScopedRefPtr<TimingFunction>, LonghandApplicationError> {
    use CSSValueID::*;
    let timing = match value.Payload() {
        CSSValuePayload::kIdentifierClass(value) => match value.0 {
            kLinear => TimingFunction::Linear(vec![]),
            kEase => TimingFunction::CubicBezierPreset(EaseType::EASE),
            kEaseIn => TimingFunction::CubicBezierPreset(EaseType::EASE_IN),
            kEaseOut => TimingFunction::CubicBezierPreset(EaseType::EASE_OUT),
            kEaseInOut => TimingFunction::CubicBezierPreset(EaseType::EASE_IN_OUT),
            kStepStart => TimingFunction::Steps {
                number_of_steps: 1,
                step_position: StepPosition::START,
            },
            kStepEnd => TimingFunction::Steps {
                number_of_steps: 1,
                step_position: StepPosition::END,
            },
            _ => return Err(LonghandApplicationError::InvalidValue(id)),
        },
        CSSValuePayload::kCubicBezierTimingFunctionClass(value) => {
            TimingFunction::CubicBezier(value.0)
        }
        CSSValuePayload::kLinearTimingFunctionClass(value) => TimingFunction::Linear(
            value
                .0
                .iter()
                .map(|point| LinearEasingPoint {
                    input: point.input,
                    output: point.output,
                })
                .collect(),
        ),
        CSSValuePayload::kStepsTimingFunctionClass(value) => {
            let resolved = ResolveNumericMathList(id, &value.steps)?;
            let steps_value = resolved.as_deref().unwrap_or(&value.steps);
            let CSSValuePayload::kNumericLiteralClass(number) = steps_value.Payload() else {
                return Err(LonghandApplicationError::InvalidValue(id));
            };
            if !number.IsNumber() {
                return Err(LonghandApplicationError::InvalidValue(id));
            }
            let mut steps = number
                .DoubleValue()
                .round()
                .clamp(i32::MIN as f64, i32::MAX as f64) as i32;
            let position = match value.position {
                kStart => StepPosition::START,
                kEnd => StepPosition::END,
                kJumpBoth => StepPosition::JUMP_BOTH,
                kJumpEnd => StepPosition::JUMP_END,
                kJumpNone => StepPosition::JUMP_NONE,
                kJumpStart => StepPosition::JUMP_START,
                _ => return Err(LonghandApplicationError::InvalidValue(id)),
            };
            if position == StepPosition::JUMP_NONE && steps < 2 {
                steps = 2;
            }
            TimingFunction::Steps {
                number_of_steps: steps,
                step_position: position,
            }
        }
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    };
    Ok(foundation::ScopedRefPtr::new(timing))
}

// cpp: CSSToStyleMap::MapAnimation* (css_to_style_map.cc:254-346,389-397,453-469).
// Conversion completes before mutating any list, retaining the typed error boundary.
fn ApplyTimingStorage(
    id: CSSPropertyID,
    builder: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    value: &Value,
    inherit: bool,
    initial: bool,
) -> Result {
    if initial {
        return ApplyInitial(id, builder);
    }
    if inherit {
        return ApplyInherit(id, builder, parent.unwrap());
    }
    use CSSPropertyID::*;
    use CSSValueID::*;
    match id {
        kAnimationDelay | kTransitionDelay => ApplyConvertedDelayStartList(
            id,
            builder,
            &MapList(id, value, |value| {
                Ok(TimingDelay {
                    time_delay: Seconds(id, value)?,
                    relative_delay: None,
                })
            })?,
        ),
        kAnimationDuration | kTransitionDuration => ApplyConvertedDurationList(
            id,
            builder,
            &MapList(id, value, |value| {
                if matches!(value.Payload(), CSSValuePayload::kIdentifierClass(value) if value.0 == kAuto)
                {
                    return Ok(None);
                }
                let seconds = Seconds(id, value)?;
                if seconds < 0.0 {
                    return Err(LonghandApplicationError::InvalidValue(id));
                }
                Ok(Some(seconds))
            })?,
        ),
        kAnimationDirection => ApplyConvertedDirectionList(
            id,
            builder,
            &MapList(id, value, |value| {
                Ok(match Identifier(id, value)? {
                    kNormal => PlaybackDirection::NORMAL,
                    kAlternate => PlaybackDirection::ALTERNATE_NORMAL,
                    kReverse => PlaybackDirection::REVERSE,
                    kAlternateReverse => PlaybackDirection::ALTERNATE_REVERSE,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                })
            })?,
        ),
        kAnimationFillMode => ApplyConvertedFillModeList(
            id,
            builder,
            &MapList(id, value, |value| {
                Ok(match Identifier(id, value)? {
                    kNone => FillMode::NONE,
                    kForwards => FillMode::FORWARDS,
                    kBackwards => FillMode::BACKWARDS,
                    kBoth => FillMode::BOTH,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                })
            })?,
        ),
        kAnimationIterationCount => ApplyConvertedIterationCountList(
            id,
            builder,
            &MapList(id, value, |value| {
                if matches!(value.Payload(), CSSValuePayload::kIdentifierClass(value) if value.0 == kInfinite)
                {
                    return Ok(f64::INFINITY);
                }
                let CSSValuePayload::kNumericLiteralClass(number) = value.Payload() else {
                    return Err(LonghandApplicationError::InvalidValue(id));
                };
                if !number.IsNumber() || number.DoubleValue() < 0.0 {
                    return Err(LonghandApplicationError::InvalidValue(id));
                }
                Ok(number.DoubleValue())
            })?,
        ),
        kAnimationPlayState => ApplyConvertedPlayStateList(
            id,
            builder,
            &MapList(id, value, |value| {
                Ok(match Identifier(id, value)? {
                    kPaused => EAnimPlayState::kPaused,
                    kRunning => EAnimPlayState::kPlaying,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                })
            })?,
        ),
        kTransitionProperty => ApplyConvertedPropertyList(
            id,
            builder,
            &MapList(id, value, |value| {
                Ok(match value.Payload() {
                    CSSValuePayload::kCustomIdentClass(value) => {
                        if value.property != CSSPropertyID::kInvalid {
                            TransitionProperty::Known(value.property)
                        } else {
                            TransitionProperty::Unknown(value.name.clone())
                        }
                    }
                    CSSValuePayload::kIdentifierClass(value) if value.0 == CSSValueID::kAll => {
                        TransitionProperty::Known(CSSPropertyID::kAll)
                    }
                    CSSValuePayload::kIdentifierClass(value) if value.0 == kNone => {
                        TransitionProperty::None
                    }
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                })
            })?,
        ),
        kTransitionBehavior => ApplyConvertedBehaviorList(
            id,
            builder,
            &MapList(id, value, |value| {
                Ok(match Identifier(id, value)? {
                    kNormal => TransitionBehavior::kNormal,
                    kAllowDiscrete => TransitionBehavior::kAllowDiscrete,
                    _ => return Err(LonghandApplicationError::InvalidValue(id)),
                })
            })?,
        ),
        kAnimationTimingFunction | kTransitionTimingFunction => ApplyConvertedTimingFunctionList(
            id,
            builder,
            &MapList(id, value, |value| MapTimingFunction(id, value))?,
        ),
        _ => Err(LonghandApplicationError::Unsupported(id)),
    }
}

fn Identifier(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<CSSValueID, LonghandApplicationError> {
    if let CSSValuePayload::kIdentifierClass(value) = value.Payload() {
        Ok(value.0)
    } else {
        Err(LonghandApplicationError::InvalidValue(id))
    }
}

// cpp: css_identifier_value_mappings.h:1325-1365.
fn ItemPositionFor(
    id: CSSPropertyID,
    value: CSSValueID,
) -> std::result::Result<ItemPosition, LonghandApplicationError> {
    use CSSValueID::*;
    Ok(match value {
        kLegacy => ItemPosition::kLegacy,
        kAuto => ItemPosition::kAuto,
        kNormal => ItemPosition::kNormal,
        kStretch => ItemPosition::kStretch,
        kBaseline | kFirstBaseline => ItemPosition::kBaseline,
        kLastBaseline => ItemPosition::kLastBaseline,
        kAnchorCenter => ItemPosition::kAnchorCenter,
        kCenter => ItemPosition::kCenter,
        kStart => ItemPosition::kStart,
        kEnd => ItemPosition::kEnd,
        kSelfStart => ItemPosition::kSelfStart,
        kSelfEnd => ItemPosition::kSelfEnd,
        kFlexStart => ItemPosition::kFlexStart,
        kFlexEnd => ItemPosition::kFlexEnd,
        kLeft => ItemPosition::kLeft,
        kRight => ItemPosition::kRight,
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    })
}

// cpp: css_identifier_value_mappings.h:1493-1504.
fn OverflowFor(
    id: CSSPropertyID,
    value: CSSValueID,
) -> std::result::Result<OverflowAlignment, LonghandApplicationError> {
    Ok(match value {
        CSSValueID::kSafe => OverflowAlignment::kSafe,
        CSSValueID::kUnsafe => OverflowAlignment::kUnsafe,
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    })
}

// cpp: style_builder_converter.cc:1434-1462 ConvertSelfOrDefaultAlignmentData.
fn ConvertSelfAlignment(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<StyleSelfAlignmentData, LonghandApplicationError> {
    let mut result = ComputedStyleInitialValues::InitialAlignSelf();
    if let CSSValuePayload::kValuePairClass(pair) = value.Payload() {
        let first = Identifier(id, &pair.first)?;
        let second = Identifier(id, &pair.second)?;
        match first {
            CSSValueID::kLegacy => {
                result.SetPositionType(ItemPositionType::kLegacy);
                result.SetPosition(ItemPositionFor(id, second)?);
            }
            CSSValueID::kFirst | CSSValueID::kLast if second == CSSValueID::kBaseline => {
                result.SetPosition(if first == CSSValueID::kFirst {
                    ItemPosition::kBaseline
                } else {
                    ItemPosition::kLastBaseline
                });
            }
            _ => {
                result.SetOverflow(OverflowFor(id, first)?);
                result.SetPosition(ItemPositionFor(id, second)?);
            }
        }
    } else {
        result.SetPosition(ItemPositionFor(id, Identifier(id, value)?)?);
    }
    Ok(result)
}

// cpp: style_builder_converter.cc:1464-1489 ConvertContentAlignmentData;
// css_identifier_value_mappings.h:1405-1431,1459-1474,1493-1504.
fn ConvertContentAlignment(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<StyleContentAlignmentData, LonghandApplicationError> {
    let CSSValuePayload::kCSSContentDistributionClass(value) = value.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    use CSSValueID::*;
    let mut result = ComputedStyleInitialValues::InitialContentAlignment();
    if value.distribution != kInvalid {
        result.SetDistribution(match value.distribution {
            kSpaceBetween => ContentDistributionType::kSpaceBetween,
            kSpaceAround => ContentDistributionType::kSpaceAround,
            kSpaceEvenly => ContentDistributionType::kSpaceEvenly,
            kStretch => ContentDistributionType::kStretch,
            _ => return Err(LonghandApplicationError::InvalidValue(id)),
        });
    }
    if value.position != kInvalid {
        result.SetPosition(match value.position {
            kNormal => ContentPosition::kNormal,
            kBaseline | kFirstBaseline => ContentPosition::kBaseline,
            kLastBaseline => ContentPosition::kLastBaseline,
            kCenter => ContentPosition::kCenter,
            kStart => ContentPosition::kStart,
            kEnd => ContentPosition::kEnd,
            kFlexStart => ContentPosition::kFlexStart,
            kFlexEnd => ContentPosition::kFlexEnd,
            kLeft => ContentPosition::kLeft,
            kRight => ContentPosition::kRight,
            _ => return Err(LonghandApplicationError::InvalidValue(id)),
        });
    }
    if value.overflow != kInvalid {
        result.SetOverflow(OverflowFor(id, value.overflow)?);
    }
    Ok(result)
}

// cpp: style_builder_converter.cc:404-431 ConvertFlexWrapData.
fn ConvertFlexWrap(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<StyleFlexWrapData, LonghandApplicationError> {
    let mut mode = FlexWrapMode::kNowrap;
    let mut balanced = false;
    let mut process = |value: &Value| -> Result {
        match Identifier(id, value)? {
            CSSValueID::kNowrap => mode = FlexWrapMode::kNowrap,
            CSSValueID::kWrap => mode = FlexWrapMode::kWrap,
            CSSValueID::kWrapReverse => mode = FlexWrapMode::kWrapReverse,
            CSSValueID::kBalance => balanced = true,
            _ => return Err(LonghandApplicationError::InvalidValue(id)),
        }
        Ok(())
    };
    if let CSSValuePayload::kValueListClass(list) = value.Payload() {
        for value in &list.values {
            process(value)?;
        }
    } else {
        process(value)?;
    }
    if balanced && mode == FlexWrapMode::kNowrap {
        mode = FlexWrapMode::kWrap;
    }
    Ok(StyleFlexWrapData::with_balance(mode, balanced))
}
fn ApplyColor(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    _parent: Option<&ComputedStyle>,
    c: &StyleColor,
) -> Result {
    ApplyConvertedColor(id, b, c)
}
// cpp: generated longhands.cc Font* Apply*; style_builder_converter.cc:913-979 ConvertFontSize,
// 1143-1183 ConvertFontWeight;
// font_builder.cc:116-131,284-292,426-633 (unzoomed scalar-font branches).
fn ApplyFont(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    _root: f32,
    _media: &MediaValuesCachedData,
    inherit: bool,
    initial: bool,
) -> Result {
    let mut d = b.GetFontDescription().clone();
    let p = parent.map(ComputedStyle::GetFontDescription);
    match id {
        CSSPropertyID::kFontFeatureSettings => {
            let settings = if inherit && !initial {
                p.unwrap().FeatureSettings().cloned()
            } else if initial {
                None
            } else {
                Some(ConvertFontFeatureSettings(id, v)?)
            };
            d.SetFeatureSettings(settings);
        }
        CSSPropertyID::kFontVariationSettings => {
            let settings = if inherit && !initial {
                p.unwrap().VariationSettings().cloned()
            } else if initial
                || matches!(v.Payload(), CSSValuePayload::kIdentifierClass(i) if i.0 == CSSValueID::kNormal)
            {
                None
            } else {
                Some(ConvertFontVariationSettings(id, v)?)
            };
            d.SetVariationSettings(settings);
        }
        // cpp: generated longhands.cc:381-389,445-453;
        // style_builder_converter.cc:580-608,645-666; font_builder.h:138-144.
        CSSPropertyID::kFontKerning => {
            use font_engine::description::Kerning;
            let kerning = if inherit && !initial {
                p.unwrap().GetKerning()
            } else if initial {
                Kerning::kAutoKerning
            } else {
                match v.Payload() {
                    CSSValuePayload::kIdentifierClass(i) => match i.0 {
                        CSSValueID::kAuto => Kerning::kAutoKerning,
                        CSSValueID::kNormal => Kerning::kNormalKerning,
                        CSSValueID::kNone => Kerning::kNoneKerning,
                        _ => return Err(LonghandApplicationError::InvalidValue(id)),
                    },
                    _ => return Err(LonghandApplicationError::Unsupported(id)),
                }
            };
            d.SetKerning(kerning);
        }
        CSSPropertyID::kFontOpticalSizing => {
            use font_engine::description::OpticalSizing;
            let sizing = if inherit && !initial {
                p.unwrap().FontOpticalSizing()
            } else if initial {
                OpticalSizing::kAutoOpticalSizing
            } else {
                match v.Payload() {
                    CSSValuePayload::kIdentifierClass(i) => match i.0 {
                        CSSValueID::kAuto => OpticalSizing::kAutoOpticalSizing,
                        CSSValueID::kNone => OpticalSizing::kNoneOpticalSizing,
                        _ => return Err(LonghandApplicationError::InvalidValue(id)),
                    },
                    _ => return Err(LonghandApplicationError::Unsupported(id)),
                }
            };
            d.SetFontOpticalSizing(sizing);
        }
        // cpp: generated longhands.cc:579-587; converter.cc:1032-1090.
        CSSPropertyID::kFontStretch => {
            use font_engine::description::{
                kCondensedWidthValue, kExpandedWidthValue, kExtraCondensedWidthValue,
                kExtraExpandedWidthValue, kNormalWidthValue, kSemiCondensedWidthValue,
                kSemiExpandedWidthValue, kUltraCondensedWidthValue, kUltraExpandedWidthValue,
                FontSelectionValue,
            };
            let stretch = if inherit && !initial {
                p.unwrap().Stretch()
            } else if initial {
                kNormalWidthValue
            } else {
                match v.Payload() {
                    CSSValuePayload::kNumericLiteralClass(n)
                        if n.GetType() == UnitType::kPercentage =>
                    {
                        FontSelectionValue::from_double(n.DoubleValue())
                    }
                    CSSValuePayload::kIdentifierClass(i) => match i.0 {
                        CSSValueID::kUltraCondensed => kUltraCondensedWidthValue,
                        CSSValueID::kExtraCondensed => kExtraCondensedWidthValue,
                        CSSValueID::kCondensed => kCondensedWidthValue,
                        CSSValueID::kSemiCondensed => kSemiCondensedWidthValue,
                        CSSValueID::kNormal => kNormalWidthValue,
                        CSSValueID::kSemiExpanded => kSemiExpandedWidthValue,
                        CSSValueID::kExpanded => kExpandedWidthValue,
                        CSSValueID::kExtraExpanded => kExtraExpandedWidthValue,
                        CSSValueID::kUltraExpanded => kUltraExpandedWidthValue,
                        _ => return Err(LonghandApplicationError::InvalidValue(id)),
                    },
                    _ => return Err(LonghandApplicationError::Unsupported(id)),
                }
            };
            d.SetStretch(stretch);
        }
        _ => return Err(LonghandApplicationError::Unsupported(id)),
    }
    StageFontDescription(b, &d);
    Ok(())
}

// cpp: style_builder_converter.cc:676-705. Last occurrence wins and output
// is sorted by the packed OpenType tag, matching Chromium's std::map.
fn ConvertFontFeatureSettings(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<
    font_engine::description::FontFeatureSettings,
    LonghandApplicationError,
> {
    use font_engine::description::{AtomicStringToFourByteTag, FontFeature, FontSettings};
    let mut settings = FontSettings::default();
    if matches!(value.Payload(), CSSValuePayload::kIdentifierClass(i) if i.0 == CSSValueID::kNormal)
    {
        return Ok(std::sync::Arc::new(settings));
    }
    let CSSValuePayload::kValueListClass(list) = value.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    if list.separator != crate::css_values::ListSeparator::Comma || list.values.is_empty()
    {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let mut features = std::collections::BTreeMap::new();
    for item in &list.values {
        let CSSValuePayload::kFontFeatureClass(feature) = item.Payload() else {
            return Err(LonghandApplicationError::InvalidValue(id));
        };
        let CSSValuePayload::kNumericLiteralClass(number) = feature.value.Payload() else {
            return Err(LonghandApplicationError::Unsupported(id));
        };
        features.insert(
            AtomicStringToFourByteTag(&feature.tag),
            number.DoubleValue() as i32,
        );
    }
    for (tag, value) in features {
        settings.Append(FontFeature::new(tag, value));
    }
    Ok(std::sync::Arc::new(settings))
}
// cpp: style_builder_converter.cc:707-743. BTreeMap preserves the same
// deduplication and final tag order as Chromium's HashMap followed by sort.
fn ConvertFontVariationSettings(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<
    font_engine::description::FontVariationSettings,
    LonghandApplicationError,
> {
    use font_engine::description::{AtomicStringToFourByteTag, FontSettings, FontVariationAxis};
    let CSSValuePayload::kValueListClass(list) = value.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    if list.separator != crate::css_values::ListSeparator::Comma || list.values.is_empty()
    {
        return Err(LonghandApplicationError::InvalidValue(id));
    }
    let mut axes = std::collections::BTreeMap::new();
    for item in &list.values {
        let CSSValuePayload::kFontVariationClass(axis) = item.Payload() else {
            return Err(LonghandApplicationError::InvalidValue(id));
        };
        let CSSValuePayload::kNumericLiteralClass(number) = axis.value.Payload() else {
            return Err(LonghandApplicationError::Unsupported(id));
        };
        axes.insert(
            AtomicStringToFourByteTag(&axis.tag),
            number.DoubleValue().clamp(f32::MIN as f64, f32::MAX as f64) as f32,
        );
    }
    let mut settings = FontSettings::default();
    for (tag, value) in axes {
        settings.Append(FontVariationAxis::new(tag, value));
    }
    Ok(std::sync::Arc::new(settings))
}

pub use style_computed::font_builder::StageFontDescription;

// cpp: font_builder.cc:61-73,258-270,686-703.
// Chromium resolves the initial kStandardFamily through the document's
// GenericFontFamilySettings before constructing Font.  The browser font host
// is the owner of platform family names in Rechrom, so retain that boundary by
// expressing the standard setting as the generic serif family.  The macOS,
// Linux and future Windows hosts resolve it to their platform default without
// putting a platform font name in Style or LayoutNG.
pub fn SetInitialStandardFontFamily(description: &mut font_engine::description::FontDescription) {
    description
        .SetGenericFamily(font_engine::description::GenericFamilyType::kStandardFamily);
    description.SetFamily(&font_engine::description::FontFamily::new(
        foundation::AtomicString::from_str("serif"),
        font_engine::description::FontFamilyType::kGenericFamily,
        None,
    ));
}

#[cfg(test)]
mod length_zoom_contract_tests {
    use super::*;
    use crate::css_math_expression_node::CSSMathLengthResolver;

    #[test]
    fn root_font_relative_lengths_apply_target_zoom_once() {
        let media = MediaValuesCachedData::default();
        // The current font is already the computed/zoomed size. The root font
        // is retained as Blink's specified size and acquires the target zoom
        // when a rem value is converted.
        let mut resolver =
            MathLengthResolver(CSSPropertyID::kWidth, 32.0, 16.0, 2.0, &media, None, None);
        assert_eq!(resolver.ComputeLength(1.0, UnitType::kEms).unwrap(), 32.0);
        assert_eq!(resolver.ComputeLength(1.0, UnitType::kRems).unwrap(), 32.0);
        assert_eq!(
            resolver.ComputeLength(8.0, UnitType::kPixels).unwrap(),
            16.0
        );
    }
}

#[cfg(test)]
mod content_remaining_tests {
    use super::*;
    use layout_style::style::content_data::{
        CloneContentData, ContentData, CounterContentData, QuoteContentData, TextContentData,
    };
    #[test]
    fn content_typed_values_build_computed_style_chain_and_survive_gc() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        let properties = crate::parser::property_parser::ParseProperty(
            CSSPropertyID::kContent,
            &foundation::String::from("'a' 'b' open-quote counter(item) counters(item, '') close-quote / 'alt' 'other' counter(item)"),
            false,
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        ).unwrap();
        Apply(
            CSSPropertyID::kContent,
            &mut builder,
            None,
            properties[0].Value(),
            16.0,
            &MediaValuesCachedData::default(),
        )
        .unwrap();
        let style = foundation::Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
        let first = unsafe { (&*style.Get()).GetContentData().unwrap() };
        assert_eq!(
            unsafe { (&*(first as *const TextContentData)).GetText().Utf8() },
            "ab"
        );
        let quote = unsafe { (&*first).Next().unwrap() };
        assert_eq!(
            unsafe { (&*(quote as *const QuoteContentData)).Quote() },
            layout_style::style::computed_style_constants::QuoteType::kOpen
        );
        let counter = unsafe { (&*quote).Next().unwrap() };
        let single = unsafe { &*(counter as *const CounterContentData) };
        assert_eq!(single.Identifier(), "item");
        assert_eq!(single.ListStyle(), "decimal");
        assert!(single.Separator().IsNull());
        let counters = unsafe { (&*counter).Next().unwrap() };
        assert!(!unsafe {
            (&*(counters as *const CounterContentData))
                .Separator()
                .IsNull()
        });
        let mut current = Some(first);
        let mut types = Vec::new();
        while let Some(item) = current {
            let item = unsafe { &*item };
            types.push((
                item.IsText(),
                item.IsQuote(),
                item.IsCounter(),
                item.IsAltText(),
                item.IsAltCounter(),
            ));
            current = item.Next();
        }
        assert_eq!(
            types,
            vec![
                (true, false, false, false, false),
                (false, true, false, false, false),
                (false, false, true, false, false),
                (false, false, true, false, false),
                (false, true, false, false, false),
                (false, false, false, true, false),
                (false, false, false, true, false),
                (false, false, true, false, true),
            ]
        );
        let cloned = foundation::Persistent::from_ptr(
            CloneContentData(unsafe { &*first }) as *mut TextContentData
        );
        drop(_heap);
        foundation::CollectLayoutHeapForTesting();
        assert!(unsafe { (&*cloned.Get() as &dyn ContentData) == (&*first) });
        let _heap = foundation::LayoutHeapScope::new();
        let mut builder = ComputedStyleBuilder::from_style(unsafe { &*style.Get() });
        let before = builder.GetContentData();
        let image = crate::parser::property_parser::ParseProperty(
            CSSPropertyID::kContent,
            &foundation::String::from("url(icon.svg)"),
            false,
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        assert_eq!(
            content_application::Apply(
                &mut builder,
                None,
                image[0].Value(),
                16.0,
                &MediaValuesCachedData::default(),
                None,
            ),
            Err(LonghandApplicationError::Unsupported(
                CSSPropertyID::kContent
            ))
        );
        assert_eq!(
            builder.GetContentData().map(|value| value as *mut ()),
            before.map(|value| value as *mut ())
        );
    }
}

#[cfg(test)]
mod background_linear_image_production_tests {
    use super::*;
    fn apply(b: &mut ComputedStyleBuilder, parent: Option<&ComputedStyle>, css: &str) -> Result {
        let parsed = crate::parser::property_parser::ParseProperty(
            CSSPropertyID::kBackgroundImage,
            &foundation::String::from(css),
            false,
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        Apply(
            CSSPropertyID::kBackgroundImage,
            b,
            parent,
            parsed[0].Value(),
            16.0,
            &MediaValuesCachedData::default(),
        )
    }
    #[test]
    fn generated_gradient_properties_reach_computed_style_layers_and_preserve_dependency_errors() {
        use layout_style::style::generated_gradient_image::{
            CSSLinearGradientValue, GeneratedGradientData,
        };
        let heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut b = ComputedStyleBuilder::from_style(initial);
        apply(
            &mut b,
            None,
            "linear-gradient(to right, red 20%, green, blue 80%), none",
        )
        .unwrap();
        let first = b.AccessBackgroundLayers();
        let image = unsafe { &*(*first).GetImage() };
        assert!(image.IsGeneratedImage());
        assert!(image.CanRender() && image.IsLoaded());
        let value = unsafe { &*(image.CssValue() as *const CSSLinearGradientValue) };
        let GeneratedGradientData::Linear(linear) = value.Data() else {
            panic!("linear gradient payload")
        };
        assert_eq!(linear.start, [0.0, 0.0]);
        assert_eq!(linear.end, [1.0, 0.0]);
        // A generated subtype cannot be supplied as a fetched URL resource.
        assert!(matches!(
            unsafe {
                FetchedImageBinding::FromResource(
                    std::num::NonZeroU64::new(7).unwrap(),
                    std::ptr::NonNull::new((*first).GetImage()).unwrap(),
                )
            },
            Err(LonghandApplicationError::InvalidValue(
                CSSPropertyID::kBackgroundImage
            ))
        ));
        assert_eq!(
            linear.stops.iter().map(|s| s.offset).collect::<Vec<_>>(),
            vec![0.2, 0.5, 0.8]
        );
        let second = unsafe { &*(*first).Next() };
        assert!(second.IsImageSet() && second.GetImage().is_null());
        let previous = unsafe { (*first).GetImage() };
        let size = crate::parser::property_parser::ParseProperty(
            CSSPropertyID::kBackgroundSize,
            &foundation::String::from("calc(2px)"),
            false,
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        Apply(
            CSSPropertyID::kBackgroundSize,
            &mut b,
            None,
            size[0].Value(),
            16.0,
            &MediaValuesCachedData::default(),
        )
        .unwrap();
        assert_eq!(
            b.AccessBackgroundLayers().SizeLength().Width().Pixels(),
            2.0
        );
        assert_eq!(b.AccessBackgroundLayers().GetImage(), previous);
        let mut angled_builder = ComputedStyleBuilder::from_style(initial);
        apply(
            &mut angled_builder,
            None,
            "linear-gradient(45deg, rgba(0,0,0,0), rgba(0,0,0,.03))",
        )
        .unwrap();
        let angled = unsafe { &*(*angled_builder.AccessBackgroundLayers()).GetImage() };
        let angled = unsafe { &*(angled.CssValue() as *const CSSLinearGradientValue) };
        let GeneratedGradientData::Linear(angled) = angled.Data() else {
            panic!("linear gradient payload")
        };
        assert_eq!(angled.angle_degrees, Some(45.0));

        for (css, expected) in [
            (
                "linear-gradient(to bottom right, currentcolor calc(10% + 1px) 30%, 55%, blue)",
                "linear",
            ),
            (
                "repeating-radial-gradient(ellipse closest-side at right 10px bottom 20%, red 2px, blue 50%)",
                "radial",
            ),
            (
                "conic-gradient(from 45deg at 25% 75%, red 0deg 30deg, 60%, blue 75%)",
                "conic",
            ),
        ] {
            let mut gradient_builder = ComputedStyleBuilder::from_style(initial);
            apply(&mut gradient_builder, None, css).unwrap();
            let image = unsafe { &*(*gradient_builder.AccessBackgroundLayers()).GetImage() };
            let value = unsafe { &*(image.CssValue() as *const CSSLinearGradientValue) };
            match (expected, value.Data()) {
                ("linear", GeneratedGradientData::Linear(data)) => {
                    assert_eq!(data.corner, Some([1, 1]));
                    assert_eq!(data.stops.len(), 4);
                    assert!(data.stops[2].is_hint);
                    assert!(image.DependsOnCurrentColor());
                }
                ("radial", GeneratedGradientData::Radial(data)) => {
                    assert!(data.repeating);
                    assert_eq!(data.center_x.percent, 1.0);
                    assert_eq!(data.center_x.pixels, -10.0);
                    assert!(!image.DependsOnCurrentColor());
                }
                ("conic", GeneratedGradientData::Conic(data)) => {
                    assert_eq!(data.angle_degrees, 45.0);
                    assert_eq!(data.stops.len(), 4);
                    assert!(data.stops[2].is_hint);
                }
                _ => panic!("unexpected generated gradient kind"),
            }
        }
        for css in ["url(icon.svg)"] {
            assert_eq!(
                apply(&mut b, None, css),
                Err(LonghandApplicationError::Unsupported(
                    CSSPropertyID::kBackgroundImage
                )),
                "{css}"
            );
            assert_eq!(
                unsafe { (*b.AccessBackgroundLayers()).GetImage() },
                previous
            );
        }
        let parent = foundation::Persistent::from_ptr(b.TakeStyle() as *mut ComputedStyle);
        let p = unsafe { &*parent.Get() };
        let mut child = ComputedStyleBuilder::from_style(initial);
        apply(&mut child, Some(p), "inherit").unwrap();
        assert_eq!(
            unsafe { (*child.AccessBackgroundLayers()).GetImage() },
            previous
        );
        assert!(child.HasExplicitInheritance());
        apply(
            &mut child,
            Some(p),
            "linear-gradient(red 80%, green 20%, blue)",
        )
        .unwrap();
        let image = unsafe { &*(*child.AccessBackgroundLayers()).GetImage() };
        let value = unsafe { &*(image.CssValue() as *const CSSLinearGradientValue) };
        let GeneratedGradientData::Linear(value) = value.Data() else {
            panic!("linear gradient payload")
        };
        assert_eq!(
            value.stops.iter().map(|s| s.offset).collect::<Vec<_>>(),
            // Monotonic clamping is target-size dependent for mixed
            // length-percentage stops and therefore belongs to Paint.
            vec![0.8, 0.2, 1.0]
        );
        assert!(!unsafe { &*(*child.AccessBackgroundLayers()).Next() }.IsImageSet());
        apply(&mut child, Some(p), "initial").unwrap();
        assert!(unsafe { (*child.AccessBackgroundLayers()).GetImage() }.is_null());
        assert!(unsafe { &*child.AccessBackgroundLayers() }.IsImageSet());
        let retained = foundation::Persistent::from_ptr(child.TakeStyle() as *mut ComputedStyle);
        drop(heap);
        foundation::CollectLayoutHeapForTesting();
        assert!(unsafe { &*(*parent.Get()).BackgroundLayers() }.GetImage() == previous);
        assert!(unsafe { &*(*retained.Get()).BackgroundLayers() }
            .GetImage()
            .is_null());
    }
}

#[cfg(test)]
mod shadow_properties_production_tests {
    use super::*;
    fn apply(
        b: &mut ComputedStyleBuilder,
        p: Option<&ComputedStyle>,
        id: CSSPropertyID,
        css: &str,
    ) -> Result {
        let parsed = crate::parser::property_parser::ParseProperty(
            id,
            &foundation::String::from(css),
            false,
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        Apply(
            id,
            b,
            p,
            parsed[0].Value(),
            16.0,
            &MediaValuesCachedData::default(),
        )
    }
    #[test]
    fn shadow_properties_store_computed_style_defaults_components_inheritance_and_gc() {
        use layout_style::style::shadow_data::ShadowStyle;
        let heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut b = ComputedStyleBuilder::from_style(initial);
        // The document engine stages computed font size before resolving em.
        let mut font = b.GetFontDescription().clone();
        font.SetComputedSize(16.0);
        StageFontDescription(&mut b, &font);
        apply(
            &mut b,
            None,
            CSSPropertyID::kBoxShadow,
            "inset red 1px -2px 3px -4px, 0 0",
        )
        .unwrap();
        apply(
            &mut b,
            None,
            CSSPropertyID::kTextShadow,
            "1em 2px 3px rgba(10,20,30,.5), currentcolor -1px -2px",
        )
        .unwrap();
        let shadows = unsafe { &*b.BoxShadow() }.Shadows();
        assert_eq!(shadows.len(), 2);
        assert_eq!(
            (
                shadows[0].X(),
                shadows[0].Y(),
                shadows[0].BlurValue(),
                shadows[0].Spread()
            ),
            (1.0, -2.0, 3.0, -4.0)
        );
        assert_eq!(shadows[0].Style(), ShadowStyle::kInset);
        assert_eq!(
            shadows[0].GetColor().GetColor(),
            foundation::Color::FromRGBA(255, 0, 0, 255)
        );
        assert_eq!(shadows[0].Opacity(), 1.0);
        assert_eq!(shadows[0].BlurAsSigma(), 1.5);
        assert_eq!(
            (
                shadows[1].X(),
                shadows[1].Y(),
                shadows[1].BlurValue(),
                shadows[1].Spread()
            ),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(shadows[1].Style(), ShadowStyle::kNormal);
        assert!(shadows[1].GetColor().IsCurrentColor());
        let text = unsafe { &*b.TextShadow() }.Shadows();
        assert_eq!(
            (
                text[0].X(),
                text[0].Y(),
                text[0].BlurValue(),
                text[0].Spread()
            ),
            (16.0, 2.0, 3.0, 0.0)
        );
        assert_eq!(text[0].Style(), ShadowStyle::kNormal);
        assert!(!text[0].GetColor().IsCurrentColor());
        assert!(text[1].GetColor().IsCurrentColor());
        let parent = foundation::Persistent::from_ptr(b.TakeStyle() as *mut ComputedStyle);
        let p = unsafe { &*parent.Get() };
        let mut child = ComputedStyleBuilder::from_style(initial);
        apply(&mut child, Some(p), CSSPropertyID::kBoxShadow, "inherit").unwrap();
        apply(&mut child, Some(p), CSSPropertyID::kTextShadow, "unset").unwrap();
        assert_eq!(child.BoxShadow(), p.BoxShadow());
        assert_eq!(child.TextShadow(), p.TextShadow());
        assert!(child.HasExplicitInheritance());
        let before = child.BoxShadow();
        assert_eq!(
            apply(
                &mut child,
                None,
                CSSPropertyID::kBoxShadow,
                "1px 2px, canvas 3px 4px"
            ),
            Err(LonghandApplicationError::Unsupported(
                CSSPropertyID::kBoxShadow
            ))
        );
        assert_eq!(child.BoxShadow(), before);
        assert_eq!(
            apply(&mut child, None, CSSPropertyID::kTextShadow, "1px 2ex"),
            Err(LonghandApplicationError::Unsupported(
                CSSPropertyID::kTextShadow
            ))
        );
        assert_eq!(child.TextShadow(), p.TextShadow());
        apply(
            &mut child,
            None,
            CSSPropertyID::kBoxShadow,
            "1e100px -1e100px 1e100px -1e100px",
        )
        .unwrap();
        let extreme = unsafe { &*child.BoxShadow() }.Shadows();
        assert_eq!(
            (
                extreme[0].X(),
                extreme[0].Y(),
                extreme[0].BlurValue(),
                extreme[0].Spread()
            ),
            (f32::MAX, -f32::MAX, f32::MAX, -f32::MAX)
        );
        apply(&mut child, Some(p), CSSPropertyID::kBoxShadow, "unset").unwrap();
        apply(&mut child, Some(p), CSSPropertyID::kTextShadow, "initial").unwrap();
        assert!(child.BoxShadow().is_null() && child.TextShadow().is_null());
        apply(&mut child, Some(p), CSSPropertyID::kBoxShadow, "none").unwrap();
        apply(&mut child, Some(p), CSSPropertyID::kTextShadow, "none").unwrap();
        assert!(child.BoxShadow().is_null() && child.TextShadow().is_null());
        let retained = foundation::Persistent::from_ptr(child.TakeStyle() as *mut ComputedStyle);
        drop(heap);
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(
            unsafe { &*(*parent.Get()).BoxShadow() }.Shadows()[0].Spread(),
            -4.0
        );
        assert_eq!(
            unsafe { &*(*parent.Get()).TextShadow() }.Shadows()[0].X(),
            16.0
        );
        assert!(unsafe { &*retained.Get() }.BoxShadow().is_null());
    }
}

#[cfg(test)]
mod overflow_outline_production_tests {
    use super::*;
    fn declarations(b: &mut ComputedStyleBuilder, parent: Option<&ComputedStyle>, css: &str) {
        let parsed = crate::parser::property_parser::ParseDeclarationList(
            &foundation::String::from(css),
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        );
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        for p in parsed.properties {
            Apply(
                p.PropertyID(),
                b,
                parent,
                p.Value(),
                16.0,
                &MediaValuesCachedData::default(),
            )
            .unwrap();
        }
    }
    #[test]
    fn production_container_name_type_reach_computed_style_style_and_inherit() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut b = ComputedStyleBuilder::from_style(initial);
        declarations(
            &mut b,
            None,
            "container:Card card / anchored scroll-state size",
        );
        assert_eq!(b.ContainerType(), 15);
        let list = unsafe { &*b.ContainerName().Get() };
        let names = list
            .GetNames()
            .iter()
            .map(|name| unsafe { &*name.Get() })
            .collect::<Vec<_>>();
        assert_eq!(
            names.iter().map(|n| n.GetName().Utf8()).collect::<Vec<_>>(),
            vec!["Card", "card"]
        );
        assert!(names.iter().all(|n| n.GetTreeScope().is_null()));
        let p = unsafe { &*b.TakeStyle() };
        let mut child = ComputedStyleBuilder::from_style(initial);
        declarations(
            &mut child,
            Some(p),
            "container-name:inherit;container-type:inherit",
        );
        assert_eq!(child.ContainerType(), 15);
        assert_eq!(child.ContainerName().Get(), p.ContainerName().Get());
        assert!(child.HasExplicitInheritance());
        declarations(&mut child, None, "container:none / inline-size");
        assert!(child.ContainerName().Get().is_null());
        assert_eq!(child.ContainerType(), 1);
        declarations(&mut child, Some(p), "container:initial");
        assert!(child.ContainerName().Get().is_null());
        assert_eq!(child.ContainerType(), 0);
        declarations(
            &mut child,
            None,
            "container-name:inherit;container-type:inherit",
        );
        assert!(child.ContainerName().Get().is_null());
        assert_eq!(child.ContainerType(), 0);
    }
    #[test]
    fn overflow_outline_integer_computed_style_storage_initial_inherit_and_value() {
        use foundation::{LayoutUnit};
use style_values::{EBorderStyle, EOverflow};
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut b = ComputedStyleBuilder::from_style(initial);
        declarations(
            &mut b,
            None,
            "overflow:overlay clip;z-index:-999999999999;outline:.25px auto rgba(10,20,30,.5);outline-offset:-.25px;object-position:right 10% bottom 20%",
        );
        assert_eq!(b.OverflowX(), EOverflow::kOverlay);
        assert_eq!(b.OverflowY(), EOverflow::kClip);
        assert!(!b.HasAutoZIndex());
        assert_eq!(b.ZIndex(), i32::MIN);
        assert_eq!(b.OutlineStyle(), EBorderStyle::kDotted);
        assert!(b.OutlineStyleIsAuto());
        assert_eq!(*b.OutlineWidth(), 1);
        assert_eq!(*b.OutlineOffset(), -1);
        assert!(!b.OutlineColor().IsCurrentColor());
        assert_eq!(b.ObjectPosition().X().PercentValue(), 90.0);
        assert_eq!(b.ObjectPosition().Y().PercentValue(), 80.0);
        let p = unsafe { &*b.TakeStyle() };
        let mut child = ComputedStyleBuilder::from_style(initial);
        declarations(
            &mut child,
            Some(p),
            "overflow-x:inherit;overflow-y:inherit;z-index:inherit;outline-color:inherit;outline-style:inherit;outline-width:inherit;outline-offset:inherit;object-position:inherit",
        );
        assert_eq!(child.OverflowX(), EOverflow::kOverlay);
        assert_eq!(child.OverflowY(), EOverflow::kClip);
        assert_eq!(child.ZIndex(), i32::MIN);
        assert!(!child.HasAutoZIndex());
        assert_eq!(child.OutlineStyle(), EBorderStyle::kDotted);
        assert!(child.OutlineStyleIsAuto());
        assert!(child.OutlineColor() == p.OutlineColor());
        assert_eq!(child.OutlineWidth(), p.OutlineWidth());
        assert_eq!(child.OutlineOffset(), p.OutlineOffset());
        assert!(child.ObjectPosition() == p.ObjectPosition());
        assert!(child.HasExplicitInheritance());
        declarations(
            &mut child,
            Some(p),
            "overflow:initial;z-index:initial;outline:initial;outline-offset:initial;object-position:initial",
        );
        assert_eq!(child.OverflowX(), EOverflow::kVisible);
        assert_eq!(child.OverflowY(), EOverflow::kVisible);
        assert!(child.HasExplicitOverflowXVisible());
        assert!(child.HasExplicitOverflowYVisible());
        assert!(child.HasAutoZIndex());
        assert_eq!(child.ZIndex(), 0);
        assert_eq!(child.OutlineStyle(), EBorderStyle::kNone);
        assert!(!child.OutlineStyleIsAuto());
        assert!(child.OutlineColor().IsCurrentColor());
        assert_eq!(*child.OutlineWidth(), 3);
        assert_eq!(*child.OutlineOffset(), 0);
        assert!(child.ObjectPosition() == initial.ObjectPosition());
        declarations(
            &mut child,
            None,
            "overflow-x:hidden;z-index:999999999999;outline-style:solid;outline-offset:-1.9px;outline-width:999999999999px",
        );
        assert!(child.HasExplicitOverflowXVisible());
        assert_eq!(child.ZIndex(), i32::MAX);
        assert!(!child.OutlineStyleIsAuto());
        assert_eq!(*child.OutlineOffset(), -1);
        assert_eq!(*child.OutlineWidth(), LayoutUnit::Max().ToInt());
        declarations(
            &mut child,
            None,
            "z-index:auto;outline-color:currentcolor;outline-width:thick",
        );
        assert!(child.HasAutoZIndex());
        assert_eq!(child.ZIndex(), 0);
        assert_eq!(*child.OutlineWidth(), 5);
        for value in ["-webkit-focus-ring-color", "canvastext"] {
            let parsed = crate::parser::property_parser::ParseProperty(
                CSSPropertyID::kOutlineColor,
                &foundation::String::from(value),
                false,
                crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
            )
            .unwrap();
            assert_eq!(
                Apply(
                    CSSPropertyID::kOutlineColor,
                    &mut child,
                    None,
                    parsed[0].Value(),
                    16.0,
                    &MediaValuesCachedData::default()
                ),
                Err(LonghandApplicationError::Unsupported(
                    CSSPropertyID::kOutlineColor
                ))
            );
            assert!(child.OutlineColor().IsCurrentColor());
        }
    }
}

#[cfg(test)]
mod font_settings_production_tests {
    use super::*;
    fn declarations(builder: &mut ComputedStyleBuilder, parent: Option<&ComputedStyle>, css: &str) {
        let parsed = crate::parser::property_parser::ParseDeclarationList(
            &foundation::String::from(css),
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        );
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        for property in parsed.properties {
            Apply(
                property.PropertyID(),
                builder,
                parent,
                property.Value(),
                16.0,
                &MediaValuesCachedData::default(),
            )
            .unwrap();
        }
    }
    #[test]
    fn opentype_font_settings_reach_computed_style_style_preserve_last_tags_and_inherit() {
        use font_engine::description::{Kerning, OpticalSizing};
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        declarations(
            &mut builder,
            None,
            "font-feature-settings:'liga' 0,'kern' 1,'liga' 4;font-variation-settings:'wght' 200,'wdth' 87.5,'wght' 620.5;font-stretch:semi-condensed;font-kerning:none;font-optical-sizing:none",
        );
        let font = builder.GetFontDescription();
        let features = font.FeatureSettings().unwrap();
        assert_eq!(
            features
                .iter()
                .map(|value| (value.Tag(), value.Value()))
                .collect::<Vec<_>>(),
            vec![
                (u32::from_be_bytes(*b"kern"), 1),
                (u32::from_be_bytes(*b"liga"), 4)
            ]
        );
        let axes = font.VariationSettings().unwrap();
        assert_eq!(
            axes.iter()
                .map(|value| (value.Tag(), value.Value()))
                .collect::<Vec<_>>(),
            vec![
                (u32::from_be_bytes(*b"wdth"), 87.5),
                (u32::from_be_bytes(*b"wght"), 620.5)
            ]
        );
        assert_eq!(font.Stretch().ToFloat(), 87.5);
        assert_eq!(font.GetKerning(), Kerning::kNoneKerning);
        assert_eq!(font.FontOpticalSizing(), OpticalSizing::kNoneOpticalSizing);
        let parent = unsafe { &*builder.TakeStyle() };
        let mut child = ComputedStyleBuilder::from_style(initial);
        declarations(
            &mut child,
            Some(parent),
            "font-feature-settings:inherit;font-variation-settings:inherit;font-stretch:inherit;font-kerning:inherit;font-optical-sizing:inherit",
        );
        assert!(child.HasExplicitInheritance());
        let font = child.GetFontDescription();
        assert!(std::sync::Arc::ptr_eq(
            font.FeatureSettings().unwrap(),
            parent.GetFontDescription().FeatureSettings().unwrap()
        ));
        assert!(std::sync::Arc::ptr_eq(
            font.VariationSettings().unwrap(),
            parent.GetFontDescription().VariationSettings().unwrap()
        ));
        assert_eq!(font.Stretch(), parent.GetFontDescription().Stretch());
        assert_eq!(font.GetKerning(), Kerning::kNoneKerning);
        assert_eq!(font.FontOpticalSizing(), OpticalSizing::kNoneOpticalSizing);
        declarations(
            &mut child,
            None,
            "font-feature-settings:normal;font-variation-settings:normal;font-stretch:125.5%;font-kerning:normal;font-optical-sizing:auto",
        );
        assert_eq!(
            child.GetFontDescription().FeatureSettings().unwrap().size(),
            0
        );
        assert!(child.GetFontDescription().VariationSettings().is_none());
        assert_eq!(child.GetFontDescription().Stretch().ToFloat(), 125.5);
        assert_eq!(
            child.GetFontDescription().GetKerning(),
            Kerning::kNormalKerning
        );
        assert_eq!(
            child.GetFontDescription().FontOpticalSizing(),
            OpticalSizing::kAutoOpticalSizing
        );
        declarations(
            &mut child,
            None,
            "font-feature-settings:initial;font-variation-settings:initial;font-stretch:initial;font-kerning:initial;font-optical-sizing:initial",
        );
        assert!(child.GetFontDescription().FeatureSettings().is_none());
        assert!(child.GetFontDescription().VariationSettings().is_none());
        assert_eq!(child.GetFontDescription().Stretch().ToFloat(), 100.0);
        assert_eq!(
            child.GetFontDescription().GetKerning(),
            Kerning::kAutoKerning
        );
        assert_eq!(
            child.GetFontDescription().FontOpticalSizing(),
            OpticalSizing::kAutoOpticalSizing
        );
    }
}
