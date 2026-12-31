#![allow(non_snake_case)]

pub mod clip_path_values;

use std::sync::Arc;

use foundation::{BlendMode, LineCap, LineJoin, TransformOperationType, WindRule};
use style_values::{EBorderStyle, EShapeRendering, EVectorEffect};
use foundation::{Length, TranslateTransformOperation};
use layout_style::style::{
    border_image_length::BorderImageLength,
    computed_style::ComputedStyle,
    computed_style_constants::{
        BackgroundEdgeOrigin, CompositingOperator, EFillAttachment, EFillBox, EFillMaskMode,
        EFillRepeat, EFillSizeType, EPaintOrder,
    },
    fill_layer::FillLayer,
    filter_operation::{
        BasicColorMatrixFilterOperation, BasicComponentTransferFilterOperation,
        BlurFilterOperation, ColorMatrixFilterOperation, ComponentTransferFilterOperation,
        ComponentTransferType, ConvolveMatrixEdgeMode, ConvolveMatrixFilterOperation,
        DropShadowFilterOperation, OperationType as FilterOperationType, ReferenceFilterOperation,
        TurbulenceFilterOperation, TurbulenceType,
    },
    filter_operations::FilterOperations,
    generated_gradient_image::{
        GeneratedGradientData, RadialGradientExtent, RadialGradientShape, ResolvedGradient,
    },
    nine_piece_image::NinePieceImage,
    shadow_data::ShadowStyle,
    style_fetched_image::FetchedImage,
    svg_paint::{SVGPaint, SVGPaintType},
};

use paint_input_types::{
    layout_input::{BorderLineStyle, Offset, PaintShadow, TransformMatrix},
    layout_input_types::Color,
    paint_input::{
        BackgroundAttachment, BackgroundBox, BackgroundImageLayer, BackgroundRepeat,
        BackgroundRepeatRule, BackgroundSizeMode, NinePieceImagePaint, NinePieceImageWidth,
        NinePieceImageWidths, PaintBlendMode, PaintCanvasFilter, PaintColorInterpolationSpace,
        PaintColorStop, PaintComponentTransferFunction, PaintComponentTransferType,
        PaintConvolveEdgeMode, PaintCornerRadii, PaintCornerRadius, PaintFilterOperation,
        PaintFilterType, PaintHueInterpolationMethod, PaintImageTileRule, PaintMaskComposite,
        PaintMaskImageState, PaintMaskLayer, PaintMaskMode, PaintRadialExtent, PaintRadialShape,
        PaintReflectionDirection, PaintShader, PaintShaderKind, PaintSpreadMethod,
        PaintTransform, PaintTransformOperation, PaintTransformOperationKind, PaintTransformOrigin,
        PaintTurbulenceType, SvgPaintComponent, SvgStrokeLineCap,
        SvgStrokeLineJoin,
    },
};

use paint_input_types::layout_input::{Edges, PaintImage, Size};

pub fn ColorValue(value: foundation::Color) -> Color {
    // cpp: foundation/graphics_types/graphics/color.cc Color::toSkColor4f.
    // Paint Color is explicitly normalized extended sRGB. Convert at this
    // single ownership boundary so every text/background/border/SVG/filter
    // and gradient-stop path sees the same color-space semantics.
    let (red, green, blue) = value.ToSRGB();
    Color {
        red,
        green,
        blue,
        alpha: value.Alpha(),
    }
}

pub fn StyleColor(
    style: &ComputedStyle,
    value: &layout_style::css::style_color::StyleColor,
) -> Color {
    ColorValue(value.Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), None))
}

pub fn TextEmphasisColor(style: &ComputedStyle) -> Color {
    StyleColor(style, style.TextEmphasisColor())
}

fn LengthParts(value: &Length) -> (f64, f64) {
    if value.IsFixed() {
        return (value.Pixels() as f64, 0.0);
    }
    if value.IsPercent() {
        return (0.0, value.PercentValue() as f64);
    }
    if value.IsCalculated() {
        let calculation = value.GetCalculationValue();
        if !calculation.IsExpression() {
            let pair = calculation.GetPixelsAndPercent();
            return (
                if pair.has_explicit_pixels {
                    pair.pixels as f64
                } else {
                    0.0
                },
                if pair.has_explicit_percent {
                    pair.percent as f64
                } else {
                    0.0
                },
            );
        }
    }
    (0.0, 0.0)
}

fn LengthExpression(value: &Length) -> Option<Arc<foundation::CalculationValue>> {
    if !value.IsCalculated() {
        return None;
    }
    let calculation = value.GetCalculationValue();
    calculation.IsExpression().then_some(calculation)
}

fn Corner(value: &foundation::LengthSize) -> (PaintCornerRadius, PaintCornerRadius) {
    let x = LengthParts(value.Width());
    let y = LengthParts(value.Height());
    (
        PaintCornerRadius { x: x.0, y: y.0 },
        PaintCornerRadius { x: x.1, y: y.1 },
    )
}

/// Fixed radii (None without any radius), percentage radii and corner
/// curvatures of `style`, read at paint time from the live ComputedStyle.
pub fn BorderRadiiParts(
    style: &ComputedStyle,
) -> (
    Option<PaintCornerRadii>,
    PaintCornerRadii,
    paint_input_types::paint_input::PaintCornerCurvatures,
) {
    let corners = [
        Corner(style.BorderTopLeftRadius()),
        Corner(style.BorderTopRightRadius()),
        Corner(style.BorderBottomRightRadius()),
        Corner(style.BorderBottomLeftRadius()),
    ];
    let fixed = PaintCornerRadii {
        top_left: corners[0].0,
        top_right: corners[1].0,
        bottom_right: corners[2].0,
        bottom_left: corners[3].0,
    };
    let percentages = PaintCornerRadii {
        top_left: corners[0].1,
        top_right: corners[1].1,
        bottom_right: corners[2].1,
        bottom_left: corners[3].1,
    };
    let radii = (fixed.HasRadius() || percentages.HasRadius()).then_some(fixed);
    let curvatures = paint_input_types::paint_input::PaintCornerCurvatures([
        style.CornerTopLeftShape().Exponent(),
        style.CornerTopRightShape().Exponent(),
        style.CornerBottomRightShape().Exponent(),
        style.CornerBottomLeftShape().Exponent(),
    ]);
    (radii, percentages, curvatures)
}

pub fn ShadowValue(
    style: &ComputedStyle,
    shadow: &layout_style::style::shadow_data::ShadowData,
) -> PaintShadow {
    PaintShadow {
        offset: Offset {
            x: shadow.X() as f64,
            y: shadow.Y() as f64,
        },
        blur_radius: shadow.BlurRadius() as f64,
        spread: shadow.Spread() as f64,
        color: StyleColor(style, shadow.GetColor()),
        inset: shadow.Style() == ShadowStyle::kInset,
    }
}

// ComputedStyle owns the canonical FilterOperation chain.  Preserve each CSS
// operation at the Layout -> Paint boundary instead of reducing `filter` to
// the layout-only HasFilter bit.  Paint's effect property tree and raster
// lowering already consume this ordered payload.
// cpp: core/style/filter_operation.h:63-81,200-225,272-299,320-401
pub fn Filters(
    style: &ComputedStyle,
    filters: &FilterOperations,
) -> Vec<PaintFilterOperation> {
    filters
        .Operations()
        .iter()
        .filter_map(|member| {
            let operation = unsafe { member.Get().as_ref()? };
            let mut output = PaintFilterOperation::default();
            output.uses_current_color = operation.UsesCurrentColor();
            output.r#type = match operation.GetType() {
                FilterOperationType::kReference => PaintFilterType::kReference,
                FilterOperationType::kGrayscale => PaintFilterType::kGrayscale,
                FilterOperationType::kSepia => PaintFilterType::kSepia,
                FilterOperationType::kSaturate => PaintFilterType::kSaturate,
                FilterOperationType::kHueRotate => PaintFilterType::kHueRotate,
                FilterOperationType::kLuminanceToAlpha => PaintFilterType::kLuminanceToAlpha,
                FilterOperationType::kColorMatrix => PaintFilterType::kColorMatrix,
                FilterOperationType::kInvert => PaintFilterType::kInvert,
                FilterOperationType::kOpacity => PaintFilterType::kOpacity,
                FilterOperationType::kBrightness => PaintFilterType::kBrightness,
                FilterOperationType::kContrast => PaintFilterType::kContrast,
                FilterOperationType::kBlur => PaintFilterType::kBlur,
                FilterOperationType::kDropShadow => PaintFilterType::kDropShadow,
                FilterOperationType::kConvolveMatrix => PaintFilterType::kConvolveMatrix,
                FilterOperationType::kComponentTransfer => PaintFilterType::kComponentTransfer,
                FilterOperationType::kTurbulence => PaintFilterType::kTurbulence,
                _ => {
                    output.r#type = PaintFilterType::kReference;
                    output.reference_error = Some(format!(
                        "unsupported source filter operation {:?}",
                        operation.GetType()
                    ));
                    return Some(output);
                }
            };
            unsafe {
                match operation.GetType() {
                    FilterOperationType::kReference => {
                        let reference =
                            &*(operation as *const _ as *const ReferenceFilterOperation);
                        let url = reference.Url().Utf8();
                        output.reference_url = Some(url.clone());
                        output.reference_error = Some(if url.starts_with('#') {
                            format!("missing local SVG filter {url}")
                        } else {
                            format!("external SVG filter IRI {url}")
                        });
                    }
                    FilterOperationType::kGrayscale
                    | FilterOperationType::kSepia
                    | FilterOperationType::kSaturate
                    | FilterOperationType::kHueRotate
                    | FilterOperationType::kLuminanceToAlpha => {
                        output.amount = (&*(operation as *const _
                            as *const BasicColorMatrixFilterOperation))
                            .Amount();
                    }
                    FilterOperationType::kColorMatrix => {
                        output.color_matrix = (&*(operation as *const _
                            as *const ColorMatrixFilterOperation))
                            .Values()
                            .iter()
                            .map(|value| f64::from(*value))
                            .collect();
                    }
                    FilterOperationType::kInvert
                    | FilterOperationType::kOpacity
                    | FilterOperationType::kBrightness
                    | FilterOperationType::kContrast => {
                        output.amount = (&*(operation as *const _
                            as *const BasicComponentTransferFilterOperation))
                            .Amount();
                    }
                    FilterOperationType::kBlur => {
                        output.amount = LengthParts(
                            (&*(operation as *const _ as *const BlurFilterOperation))
                                .StdDeviation(),
                        )
                        .0;
                    }
                    FilterOperationType::kDropShadow => {
                        let shadow = (&*(operation as *const _
                            as *const DropShadowFilterOperation))
                            .Shadow();
                        output.offset = Offset {
                            x: shadow.X() as f64,
                            y: shadow.Y() as f64,
                        };
                        output.blur_radius = shadow.BlurRadius() as f64;
                        output.color = StyleColor(style, shadow.GetColor());
                        output.color.alpha *= shadow.Opacity();
                    }
                    FilterOperationType::kConvolveMatrix => {
                        let source =
                            &*(operation as *const _ as *const ConvolveMatrixFilterOperation);
                        let size = source.KernelSize();
                        let target = source.TargetOffset();
                        output.canvas_filter = Some(PaintCanvasFilter::kConvolveMatrix {
                            order_x: size.width(),
                            order_y: size.height(),
                            divisor: f64::from(source.Divisor()),
                            bias: f64::from(source.Bias()),
                            target_x: target.x(),
                            target_y: target.y(),
                            edge_mode: match source.EdgeMode() {
                                ConvolveMatrixEdgeMode::kUnknown => PaintConvolveEdgeMode::kUnknown,
                                ConvolveMatrixEdgeMode::kDuplicate => {
                                    PaintConvolveEdgeMode::kDuplicate
                                }
                                ConvolveMatrixEdgeMode::kWrap => PaintConvolveEdgeMode::kWrap,
                                ConvolveMatrixEdgeMode::kNone => PaintConvolveEdgeMode::kNone,
                            },
                            preserve_alpha: source.PreserveAlpha(),
                            kernel: source
                                .KernelMatrix()
                                .iter()
                                .map(|value| f64::from(*value))
                                .collect(),
                        });
                    }
                    FilterOperationType::kComponentTransfer => {
                        let source =
                            &*(operation as *const _ as *const ComponentTransferFilterOperation);
                        output.canvas_filter = Some(PaintCanvasFilter::kComponentTransfer {
                            functions: source.Functions().clone().map(|function| {
                                PaintComponentTransferFunction {
                                    r#type: match function.r#type {
                                        ComponentTransferType::kUnknown => {
                                            PaintComponentTransferType::kUnknown
                                        }
                                        ComponentTransferType::kIdentity => {
                                            PaintComponentTransferType::kIdentity
                                        }
                                        ComponentTransferType::kTable => {
                                            PaintComponentTransferType::kTable
                                        }
                                        ComponentTransferType::kDiscrete => {
                                            PaintComponentTransferType::kDiscrete
                                        }
                                        ComponentTransferType::kLinear => {
                                            PaintComponentTransferType::kLinear
                                        }
                                        ComponentTransferType::kGamma => {
                                            PaintComponentTransferType::kGamma
                                        }
                                    },
                                    slope: f64::from(function.slope),
                                    intercept: f64::from(function.intercept),
                                    amplitude: f64::from(function.amplitude),
                                    exponent: f64::from(function.exponent),
                                    offset: f64::from(function.offset),
                                    table_values: function
                                        .table_values
                                        .into_iter()
                                        .map(f64::from)
                                        .collect(),
                                }
                            }),
                        });
                    }
                    FilterOperationType::kTurbulence => {
                        let source = &*(operation as *const _ as *const TurbulenceFilterOperation);
                        output.canvas_filter = Some(PaintCanvasFilter::kTurbulence {
                            kind: match source.Type() {
                                TurbulenceType::kUnknown => PaintTurbulenceType::kUnknown,
                                TurbulenceType::kFractalNoise => PaintTurbulenceType::kFractalNoise,
                                TurbulenceType::kTurbulence => PaintTurbulenceType::kTurbulence,
                            },
                            base_x: f64::from(source.BaseFrequencyX()),
                            base_y: f64::from(source.BaseFrequencyY()),
                            octaves: source.NumOctaves(),
                            seed: f64::from(source.Seed()),
                            stitch: source.StitchTiles(),
                        });
                    }
                    _ => unreachable!("unsupported filter type was rejected above"),
                }
            }
            Some(output)
        })
        .collect()
}

/// Blink appends box reflection after the authored filter chain.  Keep the
/// four CSS directions here; PrePaint resolves the final flip axis and the
/// size-dependent percentage/edge offset for the physical fragment.
pub fn AppendBoxReflection(style: &ComputedStyle, output: &mut Vec<PaintFilterOperation>) {
    let Some(reflection) = (unsafe { style.BoxReflect().as_ref() }) else {
        return;
    };
    use layout_style::css::css_reflection_direction::CSSReflectionDirection as D;
    let offset = reflection.Offset();
    let (pixels, percent) = LengthParts(offset);
    let calculation = if offset.IsCalculated() {
        let calculation = offset.GetCalculationValue();
        calculation.IsExpression().then_some(calculation)
    } else {
        None
    };
    output.push(PaintFilterOperation {
        r#type: PaintFilterType::kBoxReflect,
        reflection_direction: match reflection.Direction() {
            D::kReflectionAbove => PaintReflectionDirection::kAbove,
            D::kReflectionBelow => PaintReflectionDirection::kBelow,
            D::kReflectionLeft => PaintReflectionDirection::kLeft,
            D::kReflectionRight => PaintReflectionDirection::kRight,
        },
        reflection_offset: pixels,
        reflection_offset_percentage: percent,
        reflection_offset_calculation: calculation,
        reflection_has_mask: reflection.Mask().HasImage(),
        ..PaintFilterOperation::default()
    });
}

fn BoxValue(value: EFillBox) -> BackgroundBox {
    match value {
        EFillBox::kBorder => BackgroundBox::kBorderBox,
        EFillBox::kContent => BackgroundBox::kContentBox,
        EFillBox::kPadding => BackgroundBox::kPaddingBox,
        EFillBox::kText => BackgroundBox::kText,
        EFillBox::kBorderArea => BackgroundBox::kBorderArea,
        EFillBox::kBorderAreaText => BackgroundBox::kBorderAreaText,
        EFillBox::kFillBox => BackgroundBox::kFillBox,
        EFillBox::kStrokeBox => BackgroundBox::kStrokeBox,
        EFillBox::kViewBox => BackgroundBox::kViewBox,
        EFillBox::kNoClip => BackgroundBox::kNoClip,
    }
}

/// Background color belongs to the bottom fill layer.  Its clip therefore
/// comes from the last source FillLayer even when that layer has `image:none`
/// and is intentionally absent from the projected image vector.
pub fn BottomBackgroundClip(style: &ComputedStyle) -> BackgroundBox {
    let mut layer = style.BackgroundLayers() as *const FillLayer;
    let mut clip = style.BackgroundLayers().Clip();
    while let Some(current) = unsafe { layer.as_ref() } {
        clip = current.Clip();
        layer = current.Next();
    }
    BoxValue(clip)
}

fn RepeatValue(value: EFillRepeat) -> BackgroundRepeatRule {
    match value {
        EFillRepeat::kRepeatFill => BackgroundRepeatRule::kRepeat,
        EFillRepeat::kNoRepeatFill => BackgroundRepeatRule::kNoRepeat,
        EFillRepeat::kRoundFill => BackgroundRepeatRule::kRound,
        EFillRepeat::kSpaceFill => BackgroundRepeatRule::kSpace,
    }
}

pub fn BlendValue(value: BlendMode) -> PaintBlendMode {
    use BlendMode as N;
    use PaintBlendMode as P;
    match value {
        N::kNormal => P::kNormal,
        N::kMultiply => P::kMultiply,
        N::kScreen => P::kScreen,
        N::kOverlay => P::kOverlay,
        N::kDarken => P::kDarken,
        N::kLighten => P::kLighten,
        N::kColorDodge => P::kColorDodge,
        N::kColorBurn => P::kColorBurn,
        N::kHardLight => P::kHardLight,
        N::kSoftLight => P::kSoftLight,
        N::kDifference => P::kDifference,
        N::kExclusion => P::kExclusion,
        N::kHue => P::kHue,
        N::kSaturation => P::kSaturation,
        N::kColor => P::kColor,
        N::kLuminosity => P::kLuminosity,
        N::kPlusLighter => P::kPlusLighter,
    }
}

/// Freeze a generated StyleImage into the renderer-neutral shader payload.
/// The same boundary is used by fill layers and generated `content`, so the
/// source StyleImage remains the sole owner above Layout/Paint.
pub fn ComputeGeneratedImageShader(
    style: &ComputedStyle,
    image: &layout_style::style::style_image::StyleImage,
) -> Option<Arc<PaintShader>> {
    let gradient = ResolvedGradient(image)?;
    let interpolation = |space: foundation::ColorSpace, hue: foundation::HueInterpolationMethod| {
        use foundation::ColorSpace as F;
        use PaintColorInterpolationSpace as P;
        let space = match space {
            F::kNone => P::kNone,
            F::kSRGB => P::kSRGB,
            F::kSRGBLegacy => P::kSRGBLegacy,
            F::kSRGBLinear => P::kSRGBLinear,
            F::kDisplayP3 => P::kDisplayP3,
            F::kDisplayP3Linear => P::kDisplayP3Linear,
            F::kHSL => P::kHSL,
            F::kHWB => P::kHWB,
            F::kA98RGB => P::kA98RGB,
            F::kProPhotoRGB => P::kProPhotoRGB,
            F::kRec2020 => P::kRec2020,
            F::kRec2100Linear => P::kRec2100Linear,
            F::kLab => P::kLab,
            F::kLch => P::kLch,
            F::kOklab => P::kOklab,
            F::kOklch => P::kOklch,
            F::kXYZD50 => P::kXYZD50,
            F::kXYZD65 => P::kXYZD65,
        };
        let hue = match hue {
            foundation::HueInterpolationMethod::kShorter => PaintHueInterpolationMethod::kShorter,
            foundation::HueInterpolationMethod::kLonger => PaintHueInterpolationMethod::kLonger,
            foundation::HueInterpolationMethod::kIncreasing => {
                PaintHueInterpolationMethod::kIncreasing
            }
            foundation::HueInterpolationMethod::kDecreasing => {
                PaintHueInterpolationMethod::kDecreasing
            }
        };
        (space, hue)
    };
    let stops = |values: &[layout_style::style::generated_gradient_image::GradientStop]| {
        values
            .iter()
            .map(|stop| {
                let resolved =
                    stop.color
                        .Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), None);
                let (source_color_space, _) = interpolation(
                    resolved.GetColorSpace(),
                    foundation::HueInterpolationMethod::kShorter,
                );
                PaintColorStop {
                    offset: stop.offset,
                    color: ColorValue(resolved),
                    source_color_space,
                    source_components: [
                        resolved.Param0(),
                        resolved.Param1(),
                        resolved.Param2(),
                        resolved.Alpha(),
                    ],
                    missing_components: u8::from(resolved.Param0IsNone())
                        | (u8::from(resolved.Param1IsNone()) << 1)
                        | (u8::from(resolved.Param2IsNone()) << 2)
                        | (u8::from(resolved.AlphaIsNone()) << 3),
                    offset_length: stop.offset_length,
                    is_hint: stop.is_hint,
                }
            })
            .collect()
    };
    let shader = match gradient {
        GeneratedGradientData::Linear(gradient) => {
            let (color_interpolation_space, hue_interpolation_method) = interpolation(
                gradient.color_interpolation_space,
                gradient.hue_interpolation_method,
            );
            PaintShader {
                kind: PaintShaderKind::kLinearGradient,
                spread: if gradient.repeating {
                    PaintSpreadMethod::kRepeat
                } else {
                    PaintSpreadMethod::kPad
                },
                start: Offset {
                    x: gradient.start[0],
                    y: gradient.start[1],
                },
                end: Offset {
                    x: gradient.end[0],
                    y: gradient.end[1],
                },
                // core/css/css_gradient_value.cc:1287-1292. Preserve the
                // authored angle for CSSOM and convert polar to bearing
                // degrees only for EndPointsFromAngle.
                linear_angle: gradient.angle_degrees.map(|degrees| {
                    if gradient.prefixed { 90.0 - degrees } else { degrees }
                }),
                linear_corner: gradient.corner,
                stops: stops(&gradient.stops),
                unit_coordinates: true,
                color_interpolation_space,
                hue_interpolation_method,
                ..PaintShader::default()
            }
        }
        GeneratedGradientData::Radial(gradient) => {
            let (color_interpolation_space, hue_interpolation_method) = interpolation(
                gradient.color_interpolation_space,
                gradient.hue_interpolation_method,
            );
            PaintShader {
                kind: PaintShaderKind::kRadialGradient,
                spread: if gradient.repeating {
                    PaintSpreadMethod::kRepeat
                } else {
                    PaintSpreadMethod::kPad
                },
                center: Offset {
                    x: gradient.center_x.percent,
                    y: gradient.center_y.percent,
                },
                center_offset: Offset {
                    x: gradient.center_x.pixels,
                    y: gradient.center_y.pixels,
                },
                focal: Offset {
                    x: gradient.center_x.percent,
                    y: gradient.center_y.percent,
                },
                radius: gradient.radius_x.percent,
                radius_offset: gradient.radius_x.pixels,
                radius_y: Some(gradient.radius_y.percent),
                radius_y_offset: gradient.radius_y.pixels,
                radial_shape: match gradient.shape {
                    RadialGradientShape::Circle => PaintRadialShape::kCircle,
                    RadialGradientShape::Ellipse => PaintRadialShape::kEllipse,
                },
                radial_extent: match gradient.extent {
                    RadialGradientExtent::Explicit => PaintRadialExtent::kExplicit,
                    RadialGradientExtent::ClosestSide => PaintRadialExtent::kClosestSide,
                    RadialGradientExtent::ClosestCorner => PaintRadialExtent::kClosestCorner,
                    RadialGradientExtent::FarthestSide => PaintRadialExtent::kFarthestSide,
                    RadialGradientExtent::FarthestCorner => PaintRadialExtent::kFarthestCorner,
                },
                stops: stops(&gradient.stops),
                unit_coordinates: true,
                color_interpolation_space,
                hue_interpolation_method,
                ..PaintShader::default()
            }
        }
        GeneratedGradientData::Conic(gradient) => {
            let (color_interpolation_space, hue_interpolation_method) = interpolation(
                gradient.color_interpolation_space,
                gradient.hue_interpolation_method,
            );
            PaintShader {
                kind: PaintShaderKind::kConicGradient,
                spread: if gradient.repeating {
                    PaintSpreadMethod::kRepeat
                } else {
                    PaintSpreadMethod::kPad
                },
                center: Offset {
                    x: gradient.center_x.percent,
                    y: gradient.center_y.percent,
                },
                center_offset: Offset {
                    x: gradient.center_x.pixels,
                    y: gradient.center_y.pixels,
                },
                rotation_angle: gradient.angle_degrees,
                stops: stops(&gradient.stops),
                unit_coordinates: true,
                color_interpolation_space,
                hue_interpolation_method,
                ..PaintShader::default()
            }
        }
    };
    Some(Arc::new(shader))
}

fn BackgroundLayer(style: &ComputedStyle, layer: &FillLayer) -> Option<BackgroundImageLayer> {
    let image = unsafe { layer.GetImage().as_ref() }?;
    let image = layout_style::style::style_mask_source_image::MaskSourceImage(image)
        .and_then(|mask| mask.FetchedImage())
        .unwrap_or(image);
    let mut output = BackgroundImageLayer::default();
    output.can_render = image.CanRender();
    output.has_intrinsic_size = image.HasIntrinsicSize();
    output.image_occludes_next_layers = layer.ImageOccludesNextLayers(style);
    if let Some(shader) = ComputeGeneratedImageShader(style, image) {
        output.shader = Some(shader);
    } else if let Some(fetched) = FetchedImage(image) {
        output.resource_id = fetched.ResourceId();
        output.source_url = fetched.SourceURL().to_owned();
        output.image_resolution_scale = fetched.ResolutionScale();
    } else {
        return None;
    }
    BackgroundLayerGeometry(layer, &mut output);
    Some(output)
}

fn BackgroundLayerGeometry(layer: &FillLayer, output: &mut BackgroundImageLayer) {
    output.origin = BoxValue(layer.Origin());
    output.clip = BoxValue(layer.Clip());
    output.attachment = match layer.Attachment() {
        EFillAttachment::kScroll => BackgroundAttachment::kScroll,
        EFillAttachment::kLocal => BackgroundAttachment::kLocal,
        EFillAttachment::kFixed => BackgroundAttachment::kFixed,
    };
    output.blend_mode = BlendValue(layer.GetBlendMode());
    output.repeat_rule_x = Some(RepeatValue(layer.Repeat().x));
    output.repeat_rule_y = Some(RepeatValue(layer.Repeat().y));
    output.repeat = match (layer.Repeat().x, layer.Repeat().y) {
        (EFillRepeat::kRepeatFill, EFillRepeat::kNoRepeatFill) => BackgroundRepeat::kRepeatX,
        (EFillRepeat::kNoRepeatFill, EFillRepeat::kRepeatFill) => BackgroundRepeat::kRepeatY,
        (EFillRepeat::kNoRepeatFill, EFillRepeat::kNoRepeatFill) => BackgroundRepeat::kNoRepeat,
        _ => BackgroundRepeat::kRepeat,
    };

    let x = LengthParts(layer.PositionX());
    let y = LengthParts(layer.PositionY());
    output.position_x_calculation = LengthExpression(layer.PositionX());
    output.position_y_calculation = LengthExpression(layer.PositionY());
    output.position_x_has_nonzero_percent =
        layer.PositionX().HasPercent() && !layer.PositionX().IsZero();
    output.position_y_has_nonzero_percent =
        layer.PositionY().HasPercent() && !layer.PositionY().IsZero();
    output.position_x_from_right = output.position_x_calculation.is_some()
        && layer.BackgroundXOrigin() == BackgroundEdgeOrigin::kRight;
    output.position_y_from_bottom = output.position_y_calculation.is_some()
        && layer.BackgroundYOrigin() == BackgroundEdgeOrigin::kBottom;
    output.origin_x_from_right = layer.BackgroundXOrigin() == BackgroundEdgeOrigin::kRight;
    output.origin_y_from_bottom = layer.BackgroundYOrigin() == BackgroundEdgeOrigin::kBottom;
    output.position.x = x.1 / 100.0;
    output.position.y = y.1 / 100.0;
    output.position_offset.x = x.0;
    output.position_offset.y = y.0;
    if layer.BackgroundXOrigin() == BackgroundEdgeOrigin::kRight {
        output.position.x = 1.0 - output.position.x;
        output.position_offset.x = -output.position_offset.x;
    }
    if layer.BackgroundYOrigin() == BackgroundEdgeOrigin::kBottom {
        output.position.y = 1.0 - output.position.y;
        output.position_offset.y = -output.position_offset.y;
    }
    output.size_mode = match layer.SizeType() {
        EFillSizeType::kContain => BackgroundSizeMode::kContain,
        EFillSizeType::kCover => BackgroundSizeMode::kCover,
        EFillSizeType::kSizeNone => BackgroundSizeMode::kAuto,
        EFillSizeType::kSizeLength => BackgroundSizeMode::kExplicit,
    };
    if layer.SizeType() == EFillSizeType::kSizeLength {
        let width = LengthParts(layer.SizeLength().Width());
        let height = LengthParts(layer.SizeLength().Height());
        output.width_calculation = LengthExpression(layer.SizeLength().Width());
        output.height_calculation = LengthExpression(layer.SizeLength().Height());
        if !layer.SizeLength().Width().IsAuto() {
            // A calculated length may carry both terms.  Keeping them
            // mutually exclusive turns `calc(50% + 10px)` into `50%` and
            // shifts every repeat/round/space decision downstream.
            output.width = (width.0 != 0.0 || width.1 == 0.0).then_some(width.0);
            output.width_percentage = (width.1 != 0.0).then_some(width.1 / 100.0);
        }
        if !layer.SizeLength().Height().IsAuto() {
            output.height = (height.0 != 0.0 || height.1 == 0.0).then_some(height.0);
            output.height_percentage = (height.1 != 0.0).then_some(height.1 / 100.0);
        }
    }
}

pub fn Backgrounds(style: &ComputedStyle) -> Vec<BackgroundImageLayer> {
    let mut output = Vec::new();
    let mut layer = style.BackgroundLayers() as *const FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        if let Some(mut projected) = BackgroundLayer(style, current) {
            projected.paints_background_color = current.Next().is_null();
            output.push(projected);
        }
        layer = current.Next();
    }
    output
}

pub fn BackgroundFillLayerCount(style: &ComputedStyle) -> usize {
    let mut count = 0;
    let mut layer = style.BackgroundLayers() as *const FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        count += 1;
        layer = current.Next();
    }
    count
}

fn MaskComposite(value: CompositingOperator) -> Option<PaintMaskComposite> {
    match value {
        CompositingOperator::kAdd => Some(PaintMaskComposite::kAdd),
        CompositingOperator::kSubtract => Some(PaintMaskComposite::kSubtract),
        CompositingOperator::kIntersect => Some(PaintMaskComposite::kIntersect),
        CompositingOperator::kExclude => Some(PaintMaskComposite::kExclude),
        _ => None,
    }
}

/// Freeze the source mask FillLayer chain together with its mask-only fields.
/// Background and mask layers share image geometry in Blink, but mask mode and
/// compositing live on FillLayer and must cross the paint boundary as well.
pub fn Masks(style: &ComputedStyle) -> Vec<PaintMaskLayer> {
    // A sole `none` means no mask, but `none` inside an active layer list is a
    // non-drawing slot that preserves the original bottom-layer identity.
    if !style.MaskLayers().AnyLayerHasImage() {
        return Vec::new();
    }
    let mut output = Vec::new();
    let mut layer = style.MaskLayers() as *const FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        let style_image = unsafe { current.GetImage().as_ref() };
        let image_state = match style_image {
            Some(image) if !image.IsLoaded() && !image.ErrorOccurred() => {
                PaintMaskImageState::kLoading
            }
            Some(image) if image.CanRender() => PaintMaskImageState::kReady,
            _ => PaintMaskImageState::kInvalid,
        };
        let local = style_image
            .and_then(layout_style::style::style_mask_source_image::MaskSourceImage)
            .filter(|mask| mask.IsLocal());
        let image = local
            .map(|_| BackgroundImageLayer::default())
            .or_else(|| BackgroundLayer(style, current))
            .or_else(|| {
                style_image.is_none().then(|| {
                    let mut image = BackgroundImageLayer::default();
                    BackgroundLayerGeometry(current, &mut image);
                    image
                })
            });
        let composite = MaskComposite(current.CompositingOperator());
        if let (Some(image), Some(composite)) = (image, composite) {
            output.push(PaintMaskLayer {
                svg_reference: local.map(|mask| paint_input_types::paint_input::SvgMaskReference {
                    id: mask.NormalizedFragment(),
                    scope: mask.ResourceScope().unwrap(),
                    graph: None,
                    target_id: None,
                    viewport: None,
                }),
                match_source: current.MaskMode() == EFillMaskMode::kMatchSource,
                source_error: style_image
                    .and_then(layout_style::style::style_mask_source_image::MaskSourceImage)
                    .filter(|mask| !mask.IsLocal() && !mask.NormalizedFragment().is_empty())
                    .and_then(|mask| mask.FetchedImage())
                    .and_then(FetchedImage)
                    .filter(|image| image.IsDocumentImage())
                    .map(|_| "external SVG mask target selection".to_owned()),
                image,
                image_state,
                mode: match current.MaskMode() {
                    EFillMaskMode::kLuminance => PaintMaskMode::kLuminance,
                    // CSS generated images and ordinary images use alpha for
                    // match-source; SVG <mask> resources take the luminance
                    // path before becoming this generated-image subtype.
                    EFillMaskMode::kAlpha | EFillMaskMode::kMatchSource => PaintMaskMode::kAlpha,
                },
                composite,
            });
        }
        layer = current.Next();
    }
    output
}

pub fn MaskReferences(
    style: &ComputedStyle,
) -> Vec<paint_input_types::paint_input::SvgMaskReference> {
    if !style.MaskLayers().AnyLayerHasImage() {
        return Vec::new();
    }
    let mut output: Vec<paint_input_types::paint_input::SvgMaskReference> = Vec::new();
    let mut layer = style.MaskLayers() as *const FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        let local = unsafe { current.GetImage().as_ref() }
            .and_then(layout_style::style::style_mask_source_image::MaskSourceImage)
            .filter(|mask| mask.IsLocal());
        if let Some(mask) = local {
            let reference = paint_input_types::paint_input::SvgMaskReference {
                id: mask.NormalizedFragment(),
                scope: mask.ResourceScope().unwrap(),
                graph: None,
                target_id: None,
                viewport: None,
            };
            if !output
                .iter()
                .any(|existing| existing.id == reference.id && existing.scope == reference.scope)
            {
                output.push(reference);
            }
        }
        layer = current.Next();
    }
    output
}

fn BorderImageRule(
    value: layout_style::style::nine_piece_image::ENinePieceImageRule,
) -> PaintImageTileRule {
    use layout_style::style::nine_piece_image::ENinePieceImageRule as N;
    match value {
        N::kStretchImageRule => PaintImageTileRule::kStretch,
        N::kRoundImageRule => PaintImageTileRule::kRound,
        N::kSpaceImageRule => PaintImageTileRule::kSpace,
        N::kRepeatImageRule => PaintImageTileRule::kRepeat,
    }
}

fn ResolveBorderImageLength(value: &BorderImageLength, border: f64, basis: f64) -> f64 {
    if value.IsNumber() {
        return (value.Number() * border).max(0.0);
    }
    let length = value.length();
    if length.IsAuto() {
        return f64::NAN;
    }
    let (pixels, percent) = LengthParts(length);
    (pixels + basis * percent / 100.0).max(0.0)
}

fn ResolveBorderImageSlice(value: &Length, scale: f64, maximum: f64) -> f64 {
    let resolved = if value.IsFixed() {
        f64::from(value.Pixels()) * scale
    } else {
        let (_, percent) = LengthParts(value);
        maximum * percent / 100.0
    };
    foundation::LayoutUnit::FromFloatRound(resolved.clamp(0.0, maximum) as f32).ToDouble()
}

fn BorderImageWidthValue(value: &BorderImageLength) -> NinePieceImageWidth {
    if value.IsNumber() {
        return NinePieceImageWidth::Number(value.Number());
    }
    let length = value.length();
    if length.IsAuto() {
        return NinePieceImageWidth::Auto;
    }
    let (pixels, percentage) = LengthParts(length);
    NinePieceImageWidth::Length {
        pixels,
        percentage,
        calculation: LengthExpression(length),
    }
}

pub fn FetchedNinePieceImageResourceId(
    image: &layout_style::style::style_image::StyleImage,
) -> Option<u64> {
    FetchedImage(image).map(|fetched| fetched.ResourceId())
}

/// Freeze the source NinePieceImage after the physical fragment size is known.
/// Width syntax remains typed so NinePieceImageGrid can resolve percentages
/// against the final pixel-snapped area. Raster slices stay in image pixel
/// space, exactly as the grid expects.
pub fn ComputeNinePieceImageForFragment(
    style: &ComputedStyle,
    source: &NinePieceImage,
    fragment_size: Size,
    borders: Edges,
    image: Option<&PaintImage>,
) -> Option<NinePieceImagePaint> {
    let style_image = unsafe { source.GetImage().as_ref() }?;
    let is_loaded = style_image.IsLoaded();
    let can_render = style_image.CanRender();
    let respect_orientation = style_image.ForceOrientationIfNecessary(style.ImageOrientation())
        == foundation::RespectImageOrientationEnum::kRespectImageOrientation;
    let image_orientation = image
        .filter(|_| respect_orientation)
        .map_or(image_resource::ImageOrientation::default(), |image| {
            image.orientation
        });
    let fetched = FetchedImage(style_image);
    let resource_id = fetched.map_or(0, |fetched| fetched.ResourceId());
    let outset = source.Outset();
    let outsets = Edges {
        top: ResolveBorderImageLength(outset.Top(), borders.top, fragment_size.height),
        right: ResolveBorderImageLength(outset.Right(), borders.right, fragment_size.width),
        bottom: ResolveBorderImageLength(outset.Bottom(), borders.bottom, fragment_size.height),
        left: ResolveBorderImageLength(outset.Left(), borders.left, fragment_size.width),
    };
    debug_assert!(
        [outsets.top, outsets.right, outsets.bottom, outsets.left]
            .iter()
            .all(|value| value.is_finite()),
        "border-image-outset cannot be auto"
    );
    let area_width = fragment_size.width + outsets.left + outsets.right;
    let area_height = fragment_size.height + outsets.top + outsets.bottom;
    let source_widths = source.BorderSlices();
    let widths = NinePieceImageWidths {
        top: BorderImageWidthValue(source_widths.Top()),
        right: BorderImageWidthValue(source_widths.Right()),
        bottom: BorderImageWidthValue(source_widths.Bottom()),
        left: BorderImageWidthValue(source_widths.Left()),
    };
    let effective_zoom = f64::from(style.EffectiveZoom()).max(f64::MIN_POSITIVE);
    let shader = ComputeGeneratedImageShader(style, style_image);
    let (image_size, scale) = if shader.is_some() {
        // StyleGeneratedImage::ImageSize returns the default object size. Its
        // unzoomed size is smaller by EffectiveZoom, so fixed slice numbers
        // are scaled by zoom exactly as NinePieceImagePainter does in Blink.
        (
            Size {
                width: area_width,
                height: area_height,
            },
            effective_zoom,
        )
    } else if let Some(image) = image {
        let (width, height) =
            image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
        (
            Size { width, height },
            fetched
                .map(|fetched| fetched.ResolutionScale())
                .unwrap_or(image.resolution_scale)
                .max(f64::MIN_POSITIVE),
        )
    } else {
        // Pending and unsupported StyleImages still suppress fallback borders.
        return Some(NinePieceImagePaint {
            resource_id,
            is_loaded,
            can_render,
            image_orientation,
            widths,
            border_widths: borders,
            horizontal_rule: BorderImageRule(source.HorizontalRule()),
            vertical_rule: BorderImageRule(source.VerticalRule()),
            fill: source.Fill(),
            ..NinePieceImagePaint::default()
        });
    };
    let slices = Edges {
        top: ResolveBorderImageSlice(source.ImageSlices().Top(), scale, image_size.height),
        right: ResolveBorderImageSlice(source.ImageSlices().Right(), scale, image_size.width),
        bottom: ResolveBorderImageSlice(source.ImageSlices().Bottom(), scale, image_size.height),
        left: ResolveBorderImageSlice(source.ImageSlices().Left(), scale, image_size.width),
    };
    Some(NinePieceImagePaint {
        resource_id,
        is_loaded,
        can_render,
        image_resolution_scale: scale,
        image_size,
        image_orientation,
        shader,
        slices,
        widths,
        border_widths: borders,
        outsets,
        horizontal_rule: BorderImageRule(source.HorizontalRule()),
        vertical_rule: BorderImageRule(source.VerticalRule()),
        fill: source.Fill(),
    })
}

pub fn BorderStyle(value: EBorderStyle) -> BorderLineStyle {
    use BorderLineStyle as P;
    use EBorderStyle as N;
    match value {
        N::kNone => P::kNone,
        N::kHidden => P::kHidden,
        N::kSolid => P::kSolid,
        N::kDashed => P::kDashed,
        N::kDotted => P::kDotted,
        N::kDouble => P::kDouble,
        N::kGroove => P::kGroove,
        N::kRidge => P::kRidge,
        N::kInset => P::kInset,
        N::kOutset => P::kOutset,
    }
}

fn PushTranslate(output: &mut PaintTransform, translate: &TranslateTransformOperation) {
    let operation_type =
        <TranslateTransformOperation as foundation::TransformOperation>::GetType(translate);
    let x = LengthParts(translate.XLength());
    let y = LengthParts(translate.YLength());
    output.operations.push(PaintTransformOperation {
        kind: if matches!(
            operation_type,
            TransformOperationType::kTranslateZ | TransformOperationType::kTranslate3D
        ) {
            PaintTransformOperationKind::kTranslate3D
        } else {
            PaintTransformOperationKind::kTranslate
        },
        pixels: Offset { x: x.0, y: y.0 },
        percentages: Offset { x: x.1, y: y.1 },
        z: translate.Z(),
        ..PaintTransformOperation::default()
    });
}

pub fn PushMatrix(output: &mut PaintTransform, matrix: gfx::Transform) {
    output.operations.push(PaintTransformOperation {
        kind: PaintTransformOperationKind::kMatrix,
        matrix: TransformMatrix {
            values: matrix.GetColMajor(),
        },
        ..PaintTransformOperation::default()
    });
}

pub fn Translate(style: &ComputedStyle) -> Option<PaintTransform> {
    let translate = style.Translate();
    if translate.is_null() {
        return None;
    }
    let mut output = PaintTransform::default();
    PushTranslate(&mut output, unsafe { &*translate });
    Some(output)
}

pub fn Rotate(style: &ComputedStyle) -> Option<PaintTransform> {
    let rotate = style.Rotate();
    if rotate.is_null() {
        return None;
    }
    let rotate = unsafe { &*rotate };
    let mut matrix = gfx::Transform::default();
    rotate.Apply(&mut matrix, &gfx::SizeF::new(0.0, 0.0));
    Some(PaintTransform {
        operations: vec![PaintTransformOperation {
            kind: PaintTransformOperationKind::kRotate,
            matrix: TransformMatrix {
                values: matrix.GetColMajor(),
            },
            vector: [rotate.X(), rotate.Y(), rotate.Z()],
            angle: rotate.Angle(),
            ..PaintTransformOperation::default()
        }],
    })
}

pub fn Scale(style: &ComputedStyle) -> Option<PaintTransform> {
    let scale = style.Scale();
    if scale.is_null() {
        return None;
    }
    let scale = unsafe { &*scale };
    let mut matrix = gfx::Transform::default();
    scale.Apply(&mut matrix, &gfx::SizeF::new(0.0, 0.0));
    Some(PaintTransform {
        operations: vec![PaintTransformOperation {
            kind: PaintTransformOperationKind::kScale,
            matrix: TransformMatrix {
                values: matrix.GetColMajor(),
            },
            vector: [scale.X(), scale.Y(), scale.Z()],
            ..PaintTransformOperation::default()
        }],
    })
}

pub fn Transform(style: &ComputedStyle) -> Option<PaintTransform> {
    let mut output = PaintTransform::default();

    // PaintPropertyTreeBuilder updates independent translate/rotate/scale
    // before this legacy transform node. Keep this payload to the source list.
    for operation in style.Transform().Operations().iter() {
        let operation = operation.GetNonNull().expect("transform operation is null");
        let operation = unsafe { operation.as_ref() };
        if matches!(
            operation.GetType(),
            TransformOperationType::kTranslate
                | TransformOperationType::kTranslateX
                | TransformOperationType::kTranslateY
                | TransformOperationType::kTranslateZ
                | TransformOperationType::kTranslate3D
        ) {
            let translate = unsafe {
                &*(operation as *const dyn foundation::TransformOperation
                    as *const TranslateTransformOperation)
            };
            PushTranslate(&mut output, translate);
        } else {
            let mut matrix = gfx::Transform::default();
            operation.Apply(&mut matrix, &gfx::SizeF::new(0.0, 0.0));
            PushMatrix(&mut output, matrix);
        }
    }
    (!output.operations.is_empty()).then_some(output)
}

pub fn TransformOrigin(style: &ComputedStyle) -> PaintTransformOrigin {
    let origin = style.GetTransformOrigin();
    let x = LengthParts(origin.X());
    let y = LengthParts(origin.Y());
    PaintTransformOrigin {
        pixels: Offset { x: x.0, y: y.0 },
        percentages: Offset { x: x.1, y: y.1 },
        z: origin.Z() as f64,
    }
}

pub fn PerspectiveOrigin(style: &ComputedStyle) -> PaintTransformOrigin {
    let origin = style.PerspectiveOrigin();
    let x = LengthParts(origin.X());
    let y = LengthParts(origin.Y());
    PaintTransformOrigin {
        pixels: Offset { x: x.0, y: y.0 },
        percentages: Offset { x: x.1, y: y.1 },
        z: 0.0,
    }
}

fn PaintOrder(value: EPaintOrder) -> [SvgPaintComponent; 3] {
    use SvgPaintComponent::{kFill as F, kMarkers as M, kStroke as S};
    match value {
        EPaintOrder::kPaintOrderNormal | EPaintOrder::kPaintOrderFillStrokeMarkers => [F, S, M],
        EPaintOrder::kPaintOrderFillMarkersStroke => [F, M, S],
        EPaintOrder::kPaintOrderStrokeFillMarkers => [S, F, M],
        EPaintOrder::kPaintOrderStrokeMarkersFill => [S, M, F],
        EPaintOrder::kPaintOrderMarkersFillStroke => [M, F, S],
        EPaintOrder::kPaintOrderMarkersStrokeFill => [M, S, F],
    }
}

// SVG paint values of a ComputedStyle, read at paint time as the SVG
// painters in Chromium read ComputedStyle.
pub fn SvgFill(style: &ComputedStyle) -> Option<Color> {
    SvgColor(style, style.FillPaint(), style.InternalVisitedFillPaint(), style.FillOpacity())
}
pub fn SvgStroke(style: &ComputedStyle) -> Option<Color> {
    SvgColor(style, style.StrokePaint(), style.InternalVisitedStrokePaint(), style.StrokeOpacity())
}
pub fn SvgFillReference(style: &ComputedStyle) -> Option<String> {
    style.FillPaint().HasUrl().then(|| style.FillPaint().GetUrl().Utf8())
}
pub fn SvgStrokeReference(style: &ComputedStyle) -> Option<String> {
    style.StrokePaint().HasUrl().then(|| style.StrokePaint().GetUrl().Utf8())
}
pub fn SvgStrokeWidth(style: &ComputedStyle) -> f64 {
    LengthParts(style.StrokeWidth().length()).0
}
pub fn SvgStrokeDashOffset(style: &ComputedStyle) -> f64 {
    LengthParts(style.StrokeDashOffset()).0
}
pub fn SvgStrokeDashArray(style: &ComputedStyle) -> Vec<f64> {
    let dash_array = style.StrokeDashArray();
    if dash_array.is_null() {
        return Vec::new();
    }
    unsafe { &*dash_array }
        .iter()
        .map(|length| LengthParts(length).0)
        .collect()
}
pub fn SvgStrokeLineCapValue(style: &ComputedStyle) -> SvgStrokeLineCap {
    match style.CapStyle() {
        LineCap::kButtCap => SvgStrokeLineCap::kButt,
        LineCap::kRoundCap => SvgStrokeLineCap::kRound,
        LineCap::kSquareCap => SvgStrokeLineCap::kSquare,
    }
}
pub fn SvgStrokeLineJoinValue(style: &ComputedStyle) -> SvgStrokeLineJoin {
    match style.JoinStyle() {
        LineJoin::kMiterJoin => SvgStrokeLineJoin::kMiter,
        LineJoin::kRoundJoin => SvgStrokeLineJoin::kRound,
        LineJoin::kBevelJoin => SvgStrokeLineJoin::kBevel,
    }
}
pub fn SvgStrokeMiterLimit(style: &ComputedStyle) -> f64 {
    style.StrokeMiterLimit() as f64
}
pub fn SvgFillEvenOdd(style: &ComputedStyle) -> bool {
    style.FillRule() == WindRule::RULE_EVENODD
}
pub fn SvgNonScalingStroke(style: &ComputedStyle) -> bool {
    style.VectorEffect() == EVectorEffect::kNonScalingStroke
}
// svg_shape_painter.cc:99-102 disables antialiasing for these two
// shape-rendering values and enables it for auto/geometricPrecision.
pub fn SvgShapeAntialias(style: &ComputedStyle) -> bool {
    !matches!(
        style.ShapeRendering(),
        EShapeRendering::kCrispedges | EShapeRendering::kOptimizespeed
    )
}
pub fn SvgPaintOrder(style: &ComputedStyle) -> [SvgPaintComponent; 3] {
    PaintOrder(style.PaintOrder())
}

pub fn SvgColor(
    style: &ComputedStyle,
    paint: &SVGPaint,
    visited_paint: &SVGPaint,
    opacity: f32,
) -> Option<Color> {
    if paint.paint_type == SVGPaintType::kNone || !paint.HasColor() {
        return None;
    }
    let mut color = ColorValue(style.VisitedDependentSvgPaint(paint, visited_paint));
    color.alpha *= opacity;
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundation::{color::ColorSpace,  Member};
    use layout_style::style::computed_style::ComputedStyleBuilder;
    use layout_style::style::filter_operation::{
        BasicColorMatrixFilterOperation, BlurFilterOperation, DropShadowFilterOperation,
        FilterOperation, OperationType as FilterOperationType,
    };
    use layout_style::style::filter_operations::FilterOperations;
    use layout_style::style::generated_gradient_image::{
        CSSImageGeneratorValue, CSSLinearGradientValue, GradientStop, LinearGradientData,
        StyleGeneratedImage,
    };
    use layout_style::style::style_image::StyleImage;

    fn near(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.005,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn wide_gamut_colors_convert_to_extended_srgb_at_paint_boundary() {
        let p3_red = ColorValue(foundation::Color::FromColorSpace(
            ColorSpace::kDisplayP3,
            Some(1.0),
            Some(0.0),
            Some(0.0),
            Some(0.4),
        ));
        // Chromium's conversion deliberately preserves extended-sRGB values;
        // the destination backend performs its normal gamut clipping.
        assert!(p3_red.red > 1.0);
        assert!(p3_red.green < 0.0);
        assert!(p3_red.blue < 0.0);
        near(p3_red.alpha, 0.4);

        let lab_white = ColorValue(foundation::Color::FromColorSpace(
            ColorSpace::kLab,
            Some(100.0),
            Some(0.0),
            Some(0.0),
            Some(1.0),
        ));
        near(lab_white.red, 1.0);
        near(lab_white.green, 1.0);
        near(lab_white.blue, 1.0);

        let oklab_gray = ColorValue(foundation::Color::FromColorSpace(
            ColorSpace::kOklab,
            Some(0.5),
            Some(0.0),
            Some(0.0),
            Some(1.0),
        ));
        near(oklab_gray.red, 0.3886);
        near(oklab_gray.green, 0.3886);
        near(oklab_gray.blue, 0.3886);
    }

    #[test]
    fn percent_radii_and_zoomed_shadows_cross_only_at_paint_export() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        let radius = foundation::LengthSize::new(&Length::Percent(50.0), &Length::Percent(50.0));
        builder.SetBorderTopLeftRadius(&radius);
        builder.SetBorderTopRightRadius(&radius);
        builder.SetBorderBottomRightRadius(&radius);
        builder.SetBorderBottomLeftRadius(&radius);
        let style = unsafe { &*builder.TakeStyle() };
        let (radii, percentages, _) = BorderRadiiParts(style);
        assert_eq!(percentages.top_left.x, 50.0);
        assert_eq!(percentages.bottom_right.y, 50.0);
        assert!(radii.is_some());
    }

    #[test]
    fn independent_transforms_keep_distinct_paint_property_payloads() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetTranslate(Member::from_ptr(foundation::MakeGarbageCollected(
            foundation::TranslateTransformOperation::new(
                Length::Percent(25.0),
                Length::Fixed(8.0),
                0.0,
                TransformOperationType::kTranslate,
            ),
        )));
        builder.SetRotate(Member::from_ptr(foundation::MakeGarbageCollected(
            foundation::RotateTransformOperation::new(30.0, TransformOperationType::kRotate),
        )));
        builder.SetScale(Member::from_ptr(foundation::MakeGarbageCollected(
            foundation::ScaleTransformOperation::new(2.0, 3.0, 1.0, TransformOperationType::kScale),
        )));
        let mut legacy = foundation::TransformOperations::default();
        legacy.PushTranslate(Length::Fixed(4.0), Length::Fixed(5.0));
        builder.SetTransform(&legacy);
        let style = unsafe { &*builder.TakeStyle() };

        assert_eq!(Translate(style).unwrap().operations.len(), 1);
        assert_eq!(
            Rotate(style).unwrap().operations[0].kind,
            PaintTransformOperationKind::kRotate
        );
        assert_eq!(
            Scale(style).unwrap().operations[0].kind,
            PaintTransformOperationKind::kScale
        );
        let transform = Transform(style).unwrap();
        assert_eq!(transform.operations.len(), 1);
        assert_eq!(transform.operations[0].pixels.x, 4.0);
    }

    #[test]
    fn filter_chain_crosses_paint_boundary_with_ordered_payloads() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        let mut filters = FilterOperations::new();
        filters.OperationsMut().push(Member::from_ptr(
            foundation::MakeGarbageCollected(BasicColorMatrixFilterOperation::new(
                0.35,
                FilterOperationType::kGrayscale,
            ))
            .cast::<FilterOperation>(),
        ));
        filters.OperationsMut().push(Member::from_ptr(
            foundation::MakeGarbageCollected(BlurFilterOperation::new(&Length::Fixed(4.5)))
                .cast::<FilterOperation>(),
        ));
        filters.OperationsMut().push(Member::from_ptr(
            foundation::MakeGarbageCollected(DropShadowFilterOperation::new(
                layout_style::style::shadow_data::ShadowData::new(
                    gfx::Vector2dF::new(2.0, -3.0),
                    8.0,
                    0.0,
                    ShadowStyle::kNormal,
                    layout_style::css::style_color::StyleColor::from_color(
                        foundation::Color::FromRGBA(10, 20, 30, 128),
                    ),
                    1.0,
                ),
            ))
            .cast::<FilterOperation>(),
        ));
        filters.OperationsMut().push(Member::from_ptr(
            foundation::MakeGarbageCollected(DropShadowFilterOperation::new(
                layout_style::style::shadow_data::ShadowData::new(
                    gfx::Vector2dF::new(1.0, 1.0),
                    2.0,
                    0.0,
                    ShadowStyle::kNormal,
                    layout_style::css::style_color::StyleColor::CurrentColor(),
                    1.0,
                ),
            ))
            .cast::<FilterOperation>(),
        ));
        builder.SetFilterOwned(filters);
        let style = unsafe { &*builder.TakeStyle() };

        let filters = Filters(style, style.Filter());
        assert_eq!(filters.len(), 4);
        assert_eq!(filters[0].r#type, PaintFilterType::kGrayscale);
        assert_eq!(filters[0].amount, 0.35);
        assert_eq!(filters[1].r#type, PaintFilterType::kBlur);
        assert_eq!(filters[1].amount, 4.5);
        assert_eq!(filters[2].r#type, PaintFilterType::kDropShadow);
        assert_eq!(filters[2].offset, Offset { x: 2.0, y: -3.0 });
        assert_eq!(filters[2].blur_radius, 8.0);
        assert!((filters[2].color.alpha - 128.0 / 255.0).abs() < 1e-6);
        assert!(!filters[2].uses_current_color);
        assert!(filters[3].uses_current_color);
    }

    #[test]
    fn generated_background_crosses_only_at_paint_export() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        let data = LinearGradientData {
            prefixed: false,
            start: [0.0, 0.0],
            end: [1.0, 1.0],
            angle_degrees: None,
            corner: None,
            repeating: false,
            color_interpolation_space: foundation::ColorSpace::kNone,
            hue_interpolation_method: foundation::HueInterpolationMethod::kShorter,
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: layout_style::css::style_color::StyleColor::from_color(
                        foundation::Color::FromRGBA(0, 180, 255, 255),
                    ),
                    offset_length: 0.0,
                    is_hint: false,
                },
                GradientStop {
                    offset: 1.0,
                    color: layout_style::css::style_color::StyleColor::from_color(
                        foundation::Color::FromRGBA(255, 220, 0, 255),
                    ),
                    offset_length: 0.0,
                    is_hint: false,
                },
            ],
        };
        let generator =
            foundation::MakeGarbageCollected(CSSLinearGradientValue::FromResolved(data));
        let image = foundation::MakeGarbageCollected(StyleGeneratedImage::new(
            generator.cast::<CSSImageGeneratorValue>(),
            layout_style::css::css_to_length_conversion_data::ContainerSizes::default(),
        ))
        .cast::<StyleImage>();
        builder.AccessBackgroundLayers().SetImage(image);
        let style = unsafe { &*builder.TakeStyle() };

        let background_images = Backgrounds(style);
        assert_eq!(background_images.len(), 1);
        let shader = background_images[0]
            .shader
            .as_ref()
            .expect("source generated image must export a shader");
        assert_eq!(shader.kind, PaintShaderKind::kLinearGradient);
        assert_eq!(shader.stops.len(), 2);
    }

    #[test]
    fn generated_mask_crosses_paint_boundary_with_mask_properties() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        let data = LinearGradientData {
            prefixed: false,
            start: [0.0, 0.0],
            end: [0.0, 1.0],
            angle_degrees: Some(75.0),
            corner: None,
            repeating: false,
            color_interpolation_space: foundation::ColorSpace::kNone,
            hue_interpolation_method: foundation::HueInterpolationMethod::kShorter,
            stops: vec![
                GradientStop {
                    offset: 0.3,
                    color: layout_style::css::style_color::StyleColor::from_color(
                        foundation::Color::FromRGBA(0, 0, 0, 255),
                    ),
                    offset_length: 0.0,
                    is_hint: false,
                },
                GradientStop {
                    offset: 0.8,
                    color: layout_style::css::style_color::StyleColor::from_color(
                        foundation::Color::FromRGBA(0, 0, 0, 166),
                    ),
                    offset_length: 0.0,
                    is_hint: false,
                },
            ],
        };
        let generator =
            foundation::MakeGarbageCollected(CSSLinearGradientValue::FromResolved(data));
        let image = foundation::MakeGarbageCollected(StyleGeneratedImage::new(
            generator.cast::<CSSImageGeneratorValue>(),
            layout_style::css::css_to_length_conversion_data::ContainerSizes::default(),
        ))
        .cast::<StyleImage>();
        let mask = builder.AccessMaskLayers();
        mask.SetImage(image);
        mask.SetMaskMode(EFillMaskMode::kLuminance);
        mask.SetCompositingOperator(CompositingOperator::kIntersect);
        let style = unsafe { &*builder.TakeStyle() };

        let mask_images = Masks(style);
        assert_eq!(mask_images.len(), 1);
        assert_eq!(mask_images[0].mode, PaintMaskMode::kLuminance);
        assert_eq!(mask_images[0].composite, PaintMaskComposite::kIntersect);
        let shader = mask_images[0]
            .image
            .shader
            .as_ref()
            .expect("source generated mask must export a shader");
        assert_eq!(shader.kind, PaintShaderKind::kLinearGradient);
        assert_eq!(shader.linear_angle, Some(75.0));
        assert_eq!(shader.stops.len(), 2);
    }

    #[test]
    fn svg_visited_fill_and_stroke_replace_rgb_but_keep_unvisited_alpha() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetInsideLink(style_values::EInsideLink::kInsideVisitedLink);
        builder.SetFillPaintOwned(SVGPaint::from_color(foundation::Color::FromRGBA(
            255, 0, 0, 64,
        )));
        builder.SetInternalVisitedFillPaintOwned(SVGPaint::from_color(
            foundation::Color::FromRGBA(0, 255, 0, 230),
        ));
        builder.SetStrokePaintOwned(SVGPaint::from_color(foundation::Color::FromRGBA(
            0, 0, 255, 128,
        )));
        builder.SetInternalVisitedStrokePaintOwned(SVGPaint::from_color(
            foundation::Color::FromRGBA(255, 255, 0, 26),
        ));
        builder.SetFillOpacity(0.5);
        builder.SetStrokeOpacity(0.25);
        let style = unsafe { &*builder.TakeStyle() };

        let fill = SvgFill(style).expect("visited fill");
        near(fill.red, 0.0);
        near(fill.green, 1.0);
        near(fill.blue, 0.0);
        near(fill.alpha, 64.0 / 255.0 * 0.5);
        let stroke = SvgStroke(style).expect("visited stroke");
        near(stroke.red, 1.0);
        near(stroke.green, 1.0);
        near(stroke.blue, 0.0);
        near(stroke.alpha, 128.0 / 255.0 * 0.25);
    }

    #[test]
    fn svg_stroke_and_geometry_properties_cross_paint_boundary() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetStrokeWidthOwned(layout_style::style::unzoomed_length::UnzoomedLength::new(
            &Length::Fixed(1.5),
        ));
        builder.SetStrokeDashOffset(&Length::Fixed(2.0));
        builder.SetStrokeMiterLimit(7.0);
        builder.SetCapStyle(LineCap::kRoundCap);
        builder.SetJoinStyle(LineJoin::kBevelJoin);
        builder.SetFillRule(WindRule::RULE_EVENODD);
        builder.SetClipRule(WindRule::RULE_EVENODD);
        builder.SetVectorEffect(EVectorEffect::kNonScalingStroke);
        builder.SetShapeRendering(EShapeRendering::kCrispedges);
        builder.SetPaintOrder(EPaintOrder::kPaintOrderStrokeMarkersFill);
        let style = unsafe { &*builder.TakeStyle() };

        assert_eq!(SvgStrokeWidth(style), 1.5);
        assert_eq!(SvgStrokeDashOffset(style), 2.0);
        assert_eq!(SvgStrokeMiterLimit(style), 7.0);
        assert_eq!(SvgStrokeLineCapValue(style), SvgStrokeLineCap::kRound);
        assert_eq!(SvgStrokeLineJoinValue(style), SvgStrokeLineJoin::kBevel);
        assert!(SvgFillEvenOdd(style));
        assert!(SvgNonScalingStroke(style));
        assert!(!SvgShapeAntialias(style));
        assert_eq!(
            SvgPaintOrder(style),
            [
                SvgPaintComponent::kStroke,
                SvgPaintComponent::kMarkers,
                SvgPaintComponent::kFill,
            ]
        );
    }
}
