//! The document paint resources a fragment's painters read, for PrePaint's
//! retained-node admission. Chromium painters read these values from the
//! Document / LocalFrame / LocalFrameView; PrePaint records the usage on its
//! retained node and compares the recorded document resources against the
//! current ones only for the resource kinds that node paints with.

use std::sync::Arc;

use super::{FragmentKind, FragmentPaintData, PaintResources};

/// The document paint resources a fragment's painters read (viewport,
/// fonts, images), as a usage mask for SamePaintResourcesFor. PrePaint
/// records it on its retained node; it changes only with the fragment's own
/// style or content, which the source dirty bits already report.
pub fn PaintResourceUsage(fragment: &FragmentPaintData) -> u8 {
    let paint = &fragment.paint;
    // Only box fragments with a source paint nine-piece images.
    let nine_piece_images = fragment.kind == FragmentKind::kBox && paint.HasSource();
    // The live style is read in place, as Chromium's PrePaint reads
    // `object.StyleRef()` (paint_invalidator.cc, box_paint_invalidator.cc);
    // the fixed-attachment check is
    // ComputedStyle::HasFixedAttachmentBackgroundImage.
    let (fixed_background, style_images, has_clip) = match paint.SourceStyle() {
        Some(style) => (
            style.HasFixedAttachmentBackgroundImage(),
            fragment.DocumentStyleResources().image_resource_id.is_some()
                // Box fragments paint nine-piece images from the style
                // (border-image, mask-box-image, reflection mask).
                || (nine_piece_images
                    && (!style.BorderImage().GetImage().is_null()
                        || !style.MaskBoxImage().GetImage().is_null()
                        || unsafe { style.BoxReflect().as_ref() }.is_some_and(|reflection| {
                            reflection.Mask().HasImage()
                                && !reflection.Mask().GetImage().is_null()
                        })))
                || style.HasBackgroundImage()
                || style.MaskLayers().AnyLayerHasImage()
                || style.HasFilter()
                || style.HasBoxReflect()
                || style.HasBackdropFilter(),
            foundation::WEB_MODULES.svg.is_some() && style.ClipPath().is_some(),
        ),
        None => (false, false, false),
    };
    // Viewport-relative painters, which also read the base background facts.
    // The canvas background is painted by the LayoutView root fragment
    // (IsLayoutView), so it needs no separate admission here.
    let viewport = paint.IsLayoutView()
        || super::FragmentPaintData::IsPageContainer(fragment)
        || fixed_background;
    let svg_content = paint.SvgShape().is_some() || fragment.ViewSvgText().is_some();
    let images = paint.replaced_is_image
        || paint.VideoFrameResourceId().is_some()
        || fragment
            .ViewReplacedContent()
            .is_some_and(|content| content.is_canvas || content.video_uses_poster)
        || style_images
        || fragment.ResidentBoxFragment().is_some_and(|box_fragment| box_fragment.IsTable())
        || svg_content;
    // A clip or pattern may read vector text even on a fragment with no
    // text run. Avoid resolving the entire clip graph just to record usage.
    let fonts = !paint.glyph_runs.is_empty()
        || has_clip
        || (foundation::WEB_MODULES.svg.is_some() && svg_content);
    u8::from(viewport) * RESOURCE_VIEWPORT
        | u8::from(fonts) * RESOURCE_FONTS
        | u8::from(images) * RESOURCE_IMAGES
}

/// Whether two document paint-resource values paint the same for a fragment
/// with `usage` (PaintResourceUsage). Uncached; callers memoize per pass.
pub fn SamePaintResourcesFor(a: &Arc<PaintResources>, b: &Arc<PaintResources>, usage: u8) -> bool {
    Arc::ptr_eq(a, b) || resources_equal_for_usage(a, b, usage)
}

const RESOURCE_VIEWPORT: u8 = 1 << 0;
const RESOURCE_FONTS: u8 = 1 << 1;
const RESOURCE_IMAGES: u8 = 1 << 2;
const RESOURCE_BASE_BACKGROUND: u8 = 1 << 3;

/// Every resource usage except images and canvases. An image or canvas
/// catalog change reaches exactly its client LayoutObjects
/// (ImageResourceObserver::ImageChanged; `invalidate_paint_resource_clients`
/// marks them for paint invalidation), so a document-wide PrePaint
/// comparison need not visit every object for it.
pub const RESOURCE_USAGE_WITHOUT_IMAGE_CLIENTS: u8 = RESOURCE_VIEWPORT | RESOURCE_FONTS;

/// Root viewport geometry is handled by the view and its fixed-background
/// clients (LocalFrameView::FrameRectsChanged, local_frame_view.cc:602-612).
/// Retain the backdrop and font checks independently of the viewport size.
pub const RESOURCE_USAGE_FOR_ROOT_PREPAINT: u8 = RESOURCE_BASE_BACKGROUND | RESOURCE_FONTS;

fn resources_equal_for_usage(a: &PaintResources, b: &PaintResources, usage: u8) -> bool {
    // These are immutable resource-provider identities, not the catalog
    // allocation rebuilt by every export. New storage conservatively dirties.
    let PaintResources {
        fonts,
        font_outlines,
        images,
        canvases,
        device_pixel_ratio,
        preferred_color_scheme,
        layout_zoom_factor,
        base_background_color,
        paints_opaque_base_background,
        should_clear_document_background,
        viewport,
    } = a;
    *device_pixel_ratio == b.device_pixel_ratio
        && *preferred_color_scheme == b.preferred_color_scheme
        && *layout_zoom_factor == b.layout_zoom_factor
        // The base background (ViewPainter's opaque backdrop and clear)
        // is read only by the view, canvas-background and page-container
        // painters, which all carry RESOURCE_VIEWPORT. A document laid out
        // both as itself and as a document image alternates these facts;
        // that must not dirty every other fragment of the document.
        && (usage & RESOURCE_VIEWPORT == 0 || *viewport == b.viewport)
        && (usage & (RESOURCE_VIEWPORT | RESOURCE_BASE_BACKGROUND) == 0
            || (*base_background_color == b.base_background_color
                && *paints_opaque_base_background == b.paints_opaque_base_background
                && *should_clear_document_background == b.should_clear_document_background))
        && (usage & RESOURCE_FONTS == 0
            || (font_outlines == &b.font_outlines
                && fonts.len() == b.fonts.len()
                && (fonts.ptr_eq(&b.fonts)
                    || fonts.iter().zip(b.fonts.iter()).all(|(a, b)| {
                        font_engine::embedder::SharedFontBytes::ptr_eq(&a.bytes, &b.bytes) && a == b
                    }))))
        && (usage & RESOURCE_IMAGES == 0
            || (images.len() == b.images.len()
                && images.iter().zip(b.images.iter()).all(|(a, b)| a == b)
                && canvases.len() == b.canvases.len()
                && canvases.iter().zip(b.canvases.iter()).all(|(a, b)| a == b)))
}
