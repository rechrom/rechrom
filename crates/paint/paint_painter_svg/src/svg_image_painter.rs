#![allow(non_snake_case)]

// Painter family: svg. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

//! SVGImagePainter: the foreground of a LayoutSVGImage.
//!
//! Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/paint/svg_image_painter.cc:40-171 and
//! core/svg/svg_preserve_aspect_ratio.cc:201-300 (TransformRect). The image is
//! the LayoutImageResource's image, a Document image-catalog entry; the
//! object bounding box and preserveAspectRatio come from the LayoutSVGImage
//! (`FragmentPaintData::SvgImage`).

use std::cell::RefCell;

use paint_input_types::layout_input::{Size, SvgImagePaintData};

use crate::drawing_recorder::DrawingRecorder;
use crate::paint_auto_dark_mode::{ElementRole, GetImageAutoDarkModeForStyle};
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintPhase, ResolveDocumentImageContainerKey};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::svg_model_object_painter::{SVGDrawingRecorder, SVGModelObjectPainter, SVGPaintOffset};
use crate::svg_object_painter::IsVisible;
use crate::PaintRect;

/// SVGPreserveAspectRatio::TransformRect (svg_preserve_aspect_ratio.cc:
/// 201-300): fit `src_rect` (the image) into `dest_rect` (the object
/// bounding box) for the element's align and meetOrSlice. `align_x` /
/// `align_y` are -1, 0, 1 for Min, Mid, Max.
fn TransformRect(aspect: &SvgImagePaintData, dest_rect: &mut PaintRect, src_rect: &mut PaintRect) {
    if aspect.preserve_none {
        return;
    }
    let image_width = src_rect.width;
    let image_height = src_rect.height;
    let orig_dest_width = dest_rect.width;
    let orig_dest_height = dest_rect.height;
    let width_to_height_multiplier = src_rect.height / src_rect.width;
    if !aspect.slice {
        // kSvgMeetorsliceMeet.
        if orig_dest_height > orig_dest_width * width_to_height_multiplier {
            dest_rect.height = orig_dest_width * width_to_height_multiplier;
            match aspect.align_y {
                0 => dest_rect.y += orig_dest_height / 2.0 - dest_rect.height / 2.0,
                1 => dest_rect.y += orig_dest_height - dest_rect.height,
                _ => {}
            }
        }
        if orig_dest_width > orig_dest_height / width_to_height_multiplier {
            dest_rect.width = orig_dest_height / width_to_height_multiplier;
            match aspect.align_x {
                0 => dest_rect.x += orig_dest_width / 2.0 - dest_rect.width / 2.0,
                1 => dest_rect.x += orig_dest_width - dest_rect.width,
                _ => {}
            }
        }
        return;
    }
    // kSvgMeetorsliceSlice.
    if orig_dest_height < orig_dest_width * width_to_height_multiplier {
        let dest_to_src_multiplier = src_rect.width / dest_rect.width;
        src_rect.height = dest_rect.height * dest_to_src_multiplier;
        match aspect.align_y {
            0 => src_rect.y += image_height / 2.0 - src_rect.height / 2.0,
            1 => src_rect.y += image_height - src_rect.height,
            _ => {}
        }
    }
    if orig_dest_width < orig_dest_height / width_to_height_multiplier {
        let dest_to_src_multiplier = src_rect.height / dest_rect.height;
        src_rect.width = dest_rect.width * dest_to_src_multiplier;
        match aspect.align_x {
            0 => src_rect.x += image_width / 2.0 - src_rect.width / 2.0,
            1 => src_rect.x += image_width - src_rect.width,
            _ => {}
        }
    }
}

// Source: core/paint/svg_image_painter.h.
pub struct SVGImagePainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> SVGImagePainter<'n, 'f, 'c, 'o> {
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    // Source: svg_image_painter.cc:40-92.
    pub fn Paint(&self, paint_info: &PaintInfo<'c, 'o>) {
        let Some(fragment) = self.node.Fragment() else {
            return;
        };
        let Some(data) = fragment.paint.SvgImage() else {
            return;
        };
        // `layout_svg_image_.ImageResource()->HasImage()`.
        let Some(resource_id) = data.resource_id else {
            return;
        };
        if paint_info.phase != PaintPhase::kForeground {
            return;
        }
        let style = self.node.Style();
        // ScopedSVGPaintState::ComputePaintBehavior(..., visible): an image
        // has no reference-filter-only branch here; hidden content paints
        // nothing.
        if !IsVisible(style) {
            return;
        }
        let Some(image) = self.node.DocumentResources().and_then(|resources| {
            resources
                .images
                .iter()
                .find(|image| image.id == resource_id)
        }) else {
            return;
        };
        if paint_info.IsPrivacyPreserving() && !image.is_cors_same_origin {
            return;
        }
        SVGModelObjectPainter::RecordHitTestData(self.node, self.context, paint_info);
        SVGModelObjectPainter::RecordRegionCaptureData(self.node, self.context);
        let in_drawing = self.context.borrow().InDrawingRecorder();
        let drawing_type =
            crate::display_item_id::DisplayItemIdType::PaintPhaseToDrawingType(paint_info.phase);
        if !in_drawing
            && DrawingRecorder::UseCachedDrawingIfPossible(self.context, self.node, drawing_type)
        {
            return;
        }
        {
            let _drawing = (!in_drawing)
                .then(|| SVGDrawingRecorder::for_phase(self.context, self.node, paint_info.phase));
            self.PaintForeground(paint_info, &data, image);
        }
        SVGModelObjectPainter::PaintOutline(self.node, self.context);
    }

    // Source: svg_image_painter.cc:94-140.
    fn PaintForeground(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        data: &SvgImagePaintData,
        image: &paint_input_types::layout_input::PaintImage,
    ) {
        let style = self.node.Style();
        let zoom = f64::from(style.EffectiveZoom());
        // ComputeImageViewportSize (svg_image_painter.cc:142-171).
        let viewport = Size {
            width: data.bounds_width * zoom,
            height: data.bounds_height * zoom,
        };
        if viewport.width <= 0.0 || viewport.height <= 0.0 {
            return;
        }
        let paint_offset = SVGPaintOffset(self.node);
        let mut dest_rect = PaintRect {
            x: paint_offset.x + data.bounds_offset.x,
            y: paint_offset.y + data.bounds_offset.y,
            width: data.bounds_width,
            height: data.bounds_height,
        };
        // LayoutImageResource::ImageOrientation: the element's computed
        // image-orientation (from-image by default).
        let image_orientation = if style.ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation
        {
            image.orientation
        } else {
            Default::default()
        };
        let (source_width, source_height) =
            image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
        if source_width <= 0.0 || source_height <= 0.0 {
            return;
        }
        let mut src_rect = PaintRect {
            x: 0.0,
            y: 0.0,
            width: source_width,
            height: source_height,
        };
        TransformRect(data, &mut dest_rect, &mut src_rect);
        if dest_rect.width <= 0.0 || dest_rect.height <= 0.0 {
            return;
        }
        let document_image_container_key = ResolveDocumentImageContainerKey(
            image,
            viewport,
            zoom,
            self.node.DocumentResources().map(|resources| &**resources),
            (!style.ColorSchemeFlagsIsNormal()).then_some(u8::from(matches!(
                style.UsedColorScheme(),
                layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
            ))),
        );
        let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
            style,
            self.node
                .DocumentResources()
                .map_or(1.0, |resources| resources.layout_zoom_factor),
            dest_rect,
            src_rect,
            ElementRole::kBackground,
        )
        .ShouldUseRasterDarkMode();
        let fragment = self
            .node
            .Fragment()
            .expect("SVG image Paint owner has a fragment");
        // GraphicsContext::DrawImage(image, decode_mode, ..., dest_rect,
        // &src_rect, kSrcOver, respect_orientation).
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawImageRect,
                phase: paint_info.phase,
                node_id: fragment.ViewNodeId(),
                rect: dest_rect,
                source_rect: src_rect,
                resource_id: image.id,
                image_interpolation_quality: style.GetInterpolationQuality(),
                dynamic_range_limit: *style.GetDynamicRangeLimit(),
                image_decoding_mode: fragment.paint.ImageDecodingMode(),
                image_orientation,
                use_dark_mode_for_image,
                document_image_container_key,
                ..Default::default()
            },
            self.node,
        );
    }
}
