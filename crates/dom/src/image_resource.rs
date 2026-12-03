#![allow(non_snake_case)]

use foundation::LifecycleInvalidation;
use layout::values::{ConstraintSpace, PaintImage};

use crate::error::invalid_argument;
use crate::{persistent_document::DOM, ImageResourceMetadata};

// cpp: dom/image_resource.h:15-18
// cpp: dom/image_resource.cc:14-39
pub fn AddImageResource(
    owner: &mut DOM,
    constraints: &mut ConstraintSpace,
    source: String,
    image: PaintImage,
) {
    AddImageResourceWithContent(owner, constraints, source, image, None);
}
pub fn AddImageResourceWithContent(
    owner: &mut DOM,
    constraints: &mut ConstraintSpace,
    source: String,
    image: PaintImage,
    content: Option<std::rc::Rc<crate::persistent_document::DOMImageResourceContent>>,
) {
    if source.is_empty() {
        invalid_argument("image source must not be empty");
    }
    if image.id == 0
        || image.width == 0
        || image.height == 0
        || !image.resolution_scale.is_finite()
        || image.resolution_scale <= 0.0
        || image
            .content_dpr
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
        || image.BitmapPixels().is_some_and(|pixels| {
            pixels.len()
                != (image.width as usize)
                    .wrapping_mul(image.height as usize)
                    .wrapping_mul(4)
        })
    {
        invalid_argument("image resource requires an id, dimensions, scale and RGBA pixels");
    }
    let duplicate_id = constraints
        .images
        .iter()
        .any(|existing| existing.id == image.id);
    if duplicate_id {
        invalid_argument("image resource id must be unique");
    }

    let natural_width = image.width as f64 / image.resolution_scale;
    let natural_height = image.height as f64 / image.resolution_scale;
    let is_document_image = image.IsDocumentImage();
    let maybe_animated = image.MaybeAnimated();
    let known_to_be_opaque = image
        .BitmapPixels()
        .is_some_and(|pixels| pixels.chunks_exact(4).all(|pixel| pixel[3] == 255));
    owner
        .GetDocumentMut()
        .SetImageResourceIsDocument(image.id, is_document_image);
    owner
        .GetDocumentMut()
        .SetImageResourceMaybeAnimated(image.id, maybe_animated);
    owner
        .GetDocumentMut()
        .SetImageResourceContentDPR(image.id, image.content_dpr);
    // Populate the same canonical content before synchronous completion
    // notification; Style and input retain this immutable decoder value.
    let content = content
        .or_else(|| owner.GetDocument().ImageResourceContentFor(&source))
        .unwrap_or_else(crate::persistent_document::DOMImageResourceContent::Pending);
    content.SetIsSVGImage(is_document_image);
    content.SetImageSnapshot(std::sync::Arc::new(image.clone()));
    owner.GetDocumentMut().SetImageResourceWithContent(
        source,
        ImageResourceMetadata {
            id: image.id,
            natural_width,
            natural_height,
            resolution_scale: image.resolution_scale,
            orientation: image.orientation,
            known_to_be_opaque,
            is_cors_same_origin: image.is_cors_same_origin,
        },
        Some(content),
    );
    constraints.PushImage(image);
}

// Resource completion owner methods. The fetcher that owns the request calls
// these synchronously when its resource changes; they change the document's
// image content owners and the shared image catalog in place and return only
// the lifecycle phases the change made dirty. Root and child documents run
// the same code.

/// ImageResourceContent::UpdateImage -> NotifyObservers
/// (core/loader/resource/image_resource_content.cc:485-603, 355-412), whose
/// observers are ImageLoader::ImageNotifyFinished (core/loader/
/// image_loader.cc:763), LayoutImage::ImageChanged (core/layout/
/// layout_image.cc:139) and the StyleFetchedImage clients. Completion updates
/// intrinsic metadata and the resource ids of existing style consumers
/// without changing their URL references, so style is re-resolved and
/// geometry is stale; pending DOM/sheet discovery is left as it is.
pub fn ImageNotifyFinished(
    owner: &mut DOM,
    constraints: &mut ConstraintSpace,
    source: String,
    image: PaintImage,
    content: Option<std::rc::Rc<crate::persistent_document::DOMImageResourceContent>>,
) -> LifecycleInvalidation {
    AddImageResourceWithContent(owner, constraints, source, image, content);
    LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
}

/// ImageLoader::ImageNotifyFinished with an errored content
/// (core/loader/image_loader.cc:763) after ResourceFetcher::HandleLoaderError
/// (platform/loader/fetch/resource_fetcher.cc:2680). Like successful
/// completion, the document marks the actual image clients for an
/// immutable-style refresh when the failure changed them.
pub fn ImageNotifyFailed(owner: &mut DOM, source: String) -> LifecycleInvalidation {
    if owner.GetDocumentMut().SetImageResourceFailed(source) {
        LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
    } else {
        LifecycleInvalidation::NONE
    }
}

/// SVGImage animation frame (core/svg/graphics/svg_image.cc:732
/// ServiceAnimations) -> ImageResourceContent::Changed
/// (image_resource_content.cc:654-658), which notifies observers without
/// finishing: the content keeps its intrinsic size and stable id, and its
/// snapshot gains the new frame revision and container variant. Paint
/// consumes the frame as an image-resource change.
pub fn UpdateImageFrame(
    owner: &DOM,
    constraints: &mut ConstraintSpace,
    source: &str,
    frame: &image_resource::DocumentImageFrame,
) -> LifecycleInvalidation {
    let images = constraints.ImagesMut();
    let image = images
        .iter_mut()
        .find(|image| image.id == frame.resource_id)
        .unwrap_or_else(|| invalid_argument("animated image resource missing"));
    if image.width != frame.intrinsic_size.width || image.height != frame.intrinsic_size.height {
        invalid_argument("animated image changed intrinsic dimensions");
    }
    if frame.revision <= image.revision {
        invalid_argument("animated image revision must increase");
    }
    image.revision = frame.revision;
    image.UpdateDocumentFrameMetadata(frame);
    image.document_container_key = Some(frame.container_key.clone());
    let image_resource::PaintImageContent::Document(content) = &image.content else {
        invalid_argument("document image frame targeted a bitmap resource")
    };
    image.content = image_resource::PaintImageContent::Document(std::sync::Arc::new(
        content.with_variant(frame.container_key.clone(), frame.record.clone()),
    ));
    let snapshot = std::sync::Arc::new(image.clone());
    if let Some(content) = owner.GetDocument().ImageResourceContentFor(source) {
        content.SetImageSnapshot(snapshot);
    }
    LifecycleInvalidation::PAINT_RESOURCES
}

/// ImageResourceContent::UpdateImage with a changed size
/// (image_resource_content.cc:485-603) -> LayoutImage::ImageChanged's
/// intrinsic-size branch (core/layout/layout_image.cc:139) and the StyleImage
/// clients. StyleFetchedImage retains the resource's natural size and
/// resolution, so actual consumers (CSS backgrounds, masks, border images,
/// generated content) re-resolve style to observe the new intrinsic
/// dimensions; a layout-only invalidation would keep their old immutable
/// StyleImage payload.
pub fn ImageSizeChanged(
    owner: &mut DOM,
    constraints: &mut ConstraintSpace,
    source: &str,
    resource_id: image_resource::ImageId,
    revision: u64,
    size: image_resource::IntrinsicSize,
) -> LifecycleInvalidation {
    let images = constraints.ImagesMut();
    let image = images
        .iter_mut()
        .find(|image| image.id == resource_id)
        .unwrap_or_else(|| invalid_argument("document image resource missing"));
    if revision <= image.revision || size.width == 0 || size.height == 0 {
        invalid_argument("invalid document image intrinsic size revision");
    }
    image.width = size.width;
    image.height = size.height;
    image.revision = revision;
    let metadata = ImageResourceMetadata {
        id: resource_id,
        natural_width: size.width as f64 / image.resolution_scale,
        natural_height: size.height as f64 / image.resolution_scale,
        resolution_scale: image.resolution_scale,
        orientation: image.orientation,
        known_to_be_opaque: false,
        is_cors_same_origin: image.is_cors_same_origin,
    };
    if !owner
        .GetDocumentMut()
        .UpdateImageResourceIntrinsicSize(source, metadata)
    {
        invalid_argument("document image source missing");
    }
    owner.InvalidateLayout();
    LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
}

/// HTMLMediaElement::Repaint / SizeChanged (core/html/media/
/// html_media_element.cc:4142-4160) for a new presented frame: the element's
/// frame metadata and the software VideoPainter fallback in the image
/// catalog change in place, and LayoutVideo::NaturalSizeChanged
/// (core/layout/layout_video.cc:49-54) dirties layout only when the frame
/// geometry changed. The original multiplanar `resource` is validated here;
/// the caller then hands it to the compositor (VideoFrameCompositor), which
/// this owner does not hold. The changed foreign layer is a paint-chunk
/// change, so the retained scroll-only update is revoked as well (`paint`).
pub fn SetCurrentVideoFrame(
    owner: &mut DOM,
    constraints: &mut ConstraintSpace,
    node_id: u64,
    frame: PaintImage,
    resource: &image_resource::VideoFrameResource,
) -> LifecycleInvalidation {
    use image_resource::{PaintImageAnimationMetadata, PaintImageAnimationType, PaintImageContent};
    let valid_metadata = matches!(
        &frame.compositor_metadata,
        Ok(metadata)
            if matches!(
                metadata.animation,
                PaintImageAnimationMetadata::Known(info)
                    if info.animation_type == PaintImageAnimationType::Video
            )
    );
    let valid_pixels = matches!(&frame.content, PaintImageContent::Bitmap(pixels)
        if (frame.width as usize)
            .checked_mul(frame.height as usize)
            .and_then(|count| count.checked_mul(4)) == Some(pixels.len()));
    if frame.id == 0
        || frame.paint_image_id == image_resource::PaintImageId::INVALID
        || frame.width == 0
        || frame.height == 0
        || !valid_metadata
        || !valid_pixels
    {
        invalid_argument("video frame requires typed metadata and RGBA pixels");
    }
    let previous = owner.GetDocument().VideoFrameMetadataFor(node_id);
    if previous.is_some_and(|previous| {
        previous.resource_id != frame.id || frame.revision <= previous.revision
    }) {
        invalid_argument("video frame identity must be stable and revision must increase");
    }
    let geometry_changed = owner.GetDocumentMut().SetVideoFrameMetadata(
        node_id,
        crate::VideoFrameMetadata {
            resource_id: frame.id,
            revision: frame.revision,
            width: frame.width,
            height: frame.height,
        },
    );
    if !resource.Validate()
        || resource.width != frame.width
        || resource.height != frame.height
        || resource.orientation != frame.orientation
    {
        invalid_argument("video frame resource must match the software fallback");
    }
    if let Some(existing) = constraints
        .ImagesMut()
        .iter_mut()
        .find(|image| image.id == frame.id)
    {
        *existing = frame;
    } else {
        constraints.PushImage(frame);
    }
    let mut invalidation = LifecycleInvalidation::PAINT_RESOURCES | LifecycleInvalidation::PAINT;
    if geometry_changed {
        invalidation |= LifecycleInvalidation::LAYOUT;
    }
    invalidation
}
