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

use paint_artifact::svg_image_geometry::SVGImageGeometry;
use paint_input_types::layout_input::SvgImagePaintData;

use crate::drawing_recorder::DrawingRecorder;
use crate::paint_auto_dark_mode::{ElementRole, GetImageAutoDarkModeForStyle};
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintPhase};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::svg_model_object_painter::{SVGDrawingRecorder, SVGModelObjectPainter, SVGPaintOffset};
use crate::svg_object_painter::IsVisible;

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
        // LayoutImageResource::ImageOrientation: the element's computed
        // image-orientation (from-image by default).
        let image_orientation = if style.ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation
        {
            image.orientation
        } else {
            Default::default()
        };
        let Some(geometry) = SVGImageGeometry::Resolve(
            data,
            image,
            image_orientation,
            zoom,
            self.node.DocumentResources().map(|resources| &**resources),
            (!style.ColorSchemeFlagsIsNormal()).then_some(u8::from(matches!(
                style.UsedColorScheme(),
                layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
            ))),
        ) else {
            return;
        };
        let paint_offset = SVGPaintOffset(self.node);
        let mut dest_rect = geometry.destination;
        dest_rect.x += paint_offset.x;
        dest_rect.y += paint_offset.y;
        let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
            style,
            self.node
                .DocumentResources()
                .map_or(1.0, |resources| resources.layout_zoom_factor),
            dest_rect,
            geometry.source,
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
                source_rect: geometry.RecordSource(image),
                resource_id: image.id,
                image_interpolation_quality: style.GetInterpolationQuality(),
                dynamic_range_limit: *style.GetDynamicRangeLimit(),
                image_decoding_mode: fragment.paint.ImageDecodingMode(),
                image_orientation,
                use_dark_mode_for_image,
                document_image_container_key: geometry.container,
                ..Default::default()
            },
            self.node,
        );
    }
}
