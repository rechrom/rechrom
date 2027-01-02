//! Geometry shared by SVGImagePainter and retained SVG pattern images.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/paint/svg_image_painter.cc:94-171.

use image_resource::{ContainerKey, ImageOrientation, PaintImage};
use paint_input_types::layout_input::{Size, SvgImagePaintData};
use paint_input_types::PaintResources;

use crate::{PaintRect, ResolveDocumentImageContainerKey};

pub struct SVGImageGeometry {
    pub destination: PaintRect,
    pub source: PaintRect,
    pub container: Option<ContainerKey>,
}

impl SVGImageGeometry {
    pub fn Resolve(
        data: &SvgImagePaintData,
        image: &PaintImage,
        orientation: ImageOrientation,
        zoom: f64,
        resources: Option<&PaintResources>,
        embedding_color_scheme: Option<u8>,
    ) -> Option<Self> {
        // SVGImagePainter::ComputeImageViewportSize. With align=none
        // resolve the natural viewport first, then stretch it at draw time.
        let default_size = (data.bounds_width * zoom, data.bounds_height * zoom);
        let (width, height) = if data.preserve_none {
            match image.DocumentNaturalSizing() {
                Some(natural) => natural.ConcreteObjectSize(zoom, default_size),
                None => orientation.oriented_size(
                    f64::from(image.width) * zoom,
                    f64::from(image.height) * zoom,
                ),
            }
        } else {
            default_size
        };
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let container = ResolveDocumentImageContainerKey(
            image,
            Size { width, height },
            zoom,
            resources,
            embedding_color_scheme,
        );
        // LayoutImageResource::GetImage returns an SVGImageForContainer
        // (layout_image_resource.cc:209-235). Its SizeAsFloat is the zoomed
        // container, even for an SVG with explicit intrinsic dimensions
        // (svg_image_for_container.cc:83-85). A bitmap keeps its own size.
        let (source_width, source_height) = match &container {
            Some(key) => {
                let (w, h) = key.unrounded_size();
                (w * key.zoom(), h * key.zoom())
            }
            None => orientation.oriented_size(f64::from(image.width), f64::from(image.height)),
        };
        if source_width <= 0.0 || source_height <= 0.0 {
            return None;
        }
        let mut source = PaintRect {
            x: 0.0,
            y: 0.0,
            width: source_width,
            height: source_height,
        };
        let mut destination = PaintRect {
            x: data.bounds_offset.x,
            y: data.bounds_offset.y,
            width: data.bounds_width,
            height: data.bounds_height,
        };
        TransformRect(data, &mut destination, &mut source);
        if destination.width <= 0.0 || destination.height <= 0.0 {
            return None;
        }
        Some(Self {
            destination,
            source,
            container,
        })
    }

    /// The retained record uses PaintImage::SourceSizeForContainer for its
    /// coordinate space (cc_paint/image_values.rs). Convert the fitted crop
    /// only when recording, after all viewport-based geometry decisions.
    pub fn RecordSource(&self, image: &PaintImage) -> PaintRect {
        let Some(key) = &self.container else {
            return self.source;
        };
        let (w, h) = key.unrounded_size();
        let (rw, rh) = image.SourceSizeForContainer(Some(key));
        let sx = rw / (w * key.zoom());
        let sy = rh / (h * key.zoom());
        PaintRect {
            x: self.source.x * sx,
            y: self.source.y * sy,
            width: self.source.width * sx,
            height: self.source.height * sy,
        }
    }
}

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
