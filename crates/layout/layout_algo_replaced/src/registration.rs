#![allow(non_snake_case)]

use foundation::{MakeGarbageCollected, To};
use layout_base::internal::algorithm_entry::LayoutAlgorithmEntryFor;
use layout_base::internal::layout_input_node::LayoutInputNode;
use layout_base::internal::layout_object_factory_set::LayoutObjectCreation;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_replaced::{
    LayoutInputReplaced, LayoutMedia, LayoutReplaced, LayoutVideo,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::natural_sizing_info::PhysicalNaturalSizingInfo;

use layout_base::internal::layout_replaced::layout_replaced_core::LayoutReplacedRespectsCSSOverflow;
use layout_base::internal::layout_replaced::layout_video;
use crate::replaced_layout_algorithm::ReplacedLayoutAlgorithm;

// cpp: layoutng_replaced/assembly.cc:14-18
// HTMLVideoElement / HTMLMediaElement / HTMLImageElement::CreateLayoutObject,
// read on the real element under the TreeUpdate lease; generated image
// content is a LayoutImage marked by SetIsGeneratedContent
// (ImageContentData::CreateLayoutObject, core/style/content_data.cc).
fn CreateReplacedObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    let node = creation.node;
    let element = (!creation.style_generated)
        .then(|| creation.LiveNode())
        .flatten();
    if element.is_some_and(|element| element.IsVideoElement()) {
        MakeGarbageCollected(LayoutVideo::new(node)).cast()
    } else if element.is_some_and(|element| element.IsMediaElement()) {
        MakeGarbageCollected(LayoutMedia::new(node)).cast()
    } else {
        let image = MakeGarbageCollected(LayoutInputReplaced::new(node));
        unsafe { &*image }.SetIsGeneratedContent(creation.style_generated);
        image.cast()
    }
}

// cpp: layoutng_replaced/assembly.cc:19-23
#[inline(never)]
fn NaturalSizingInfo(node: &LayoutInputNode) -> PhysicalNaturalSizingInfo {
    let _trace = browser_tracing::span("layout", "layout_algo_replaced.NaturalSizingInfo");
    let replaced = To::<LayoutReplaced>(node.GetLayoutBox().cast::<LayoutObject>());
    unsafe { &*replaced }.ComputeNaturalSizingInfo()
}

// Chromium updates this LayoutImage member when the image resource changes.
// The callback keeps the retained-tree update in layout_invalidation while the
// concrete derived representation remains owned by layout_algo_replaced.
fn UpdateImageState(replaced: &mut LayoutReplaced, ratio: f64, resource_error: bool) {
    assert!(replaced.IsLayoutImage());
    let image = unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutInputReplaced>() };
    image.SetImageDevicePixelRatio(ratio as f32);
    if !resource_error {
        image.UpdateNaturalDimensionsFromElementInput();
    }
}

// Source: core/loader/image_loader.cc, ImageLoader::UpdateLayoutObject;
// core/layout/layout_image_resource.cc, LayoutImageResource::SetImageResource.
fn UpdateImageResource(
    replaced: &mut LayoutReplaced,
    update: image_resource::ImageResourceContentUpdate,
) -> bool {
    assert!(replaced.IsLayoutImage());
    let image = unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutInputReplaced>() };
    let notified = image.UpdateImageResource(update);
    if notified && !image.ImageResource().ErrorOccurred() {
        // cpp: core/layout/layout_image.cc LayoutImage::ImageChanged: "Per the
        // spec, we let the server-sent header override srcset/other sources
        // of dpr": a cached image with a Content-DPR header value sets
        // image_device_pixel_ratio_ = 1 / DevicePixelRatioHeaderValue().
        let content_dpr = image
            .ImageResource()
            .CachedImage()
            .and_then(|content| content.ImageSnapshot())
            .and_then(|snapshot| snapshot.content_dpr)
            .filter(|dpr| dpr.is_finite() && *dpr > 0.0);
        if let Some(dpr) = content_dpr {
            image.SetImageDevicePixelRatio((1.0 / dpr) as f32);
        }
        image.UpdateNaturalDimensionsFromImageResource();
    }
    notified
}

// Source: HTMLVideoElement::UpdatePosterImage -> LayoutImageResource::SetImageResource,
// followed by LayoutVideo::ImageChanged/UpdateNaturalSize on the same object.
fn UpdateVideoPosterResource(
    replaced: &mut LayoutReplaced,
    update: image_resource::ImageResourceContentUpdate,
) -> bool {
    assert!(replaced.IsVideo());
    let video = unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutVideo>() };
    let notified = video.UpdateImageResource(update);
    if notified && !video.ImageResource().ErrorOccurred() {
        video.UpdateNaturalDimensionsFromImageResource();
    }
    if notified {
        layout_video::UpdateNaturalSize(video);
        video.InvalidateCompositing();
        video.SetShouldDoFullPaintInvalidation();
    }
    notified
}

fn UseBrokenImageResource(
    replaced: &mut LayoutReplaced,
    variants: image_resource::platform_resources::BrokenImageResourceVariants,
    device_scale_factor: f64,
) -> bool {
    assert!(replaced.IsLayoutImage());
    let image = unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutInputReplaced>() };
    let notified = image.UseBrokenImage(variants, device_scale_factor);
    if notified {
        image.UpdateNaturalDimensionsFromImageResource();
    }
    notified
}

fn ImageResourceFacts(
    replaced: &LayoutReplaced,
) -> layout_base::internal::layout_object_factory_set::ReplacedImageResourceFacts {
    assert!(replaced.IsLayoutImage());
    let image = unsafe { &*(replaced as *const LayoutReplaced).cast::<LayoutInputReplaced>() };
    let resource = image.ImageResource();
    // LayoutImage::ImageChanged: a Content-DPR header value overrides the
    // element's candidate density (layout_image.cc).
    let device_pixel_ratio = resource
        .CachedImage()
        .and_then(|content| content.ImageSnapshot())
        .and_then(|snapshot| snapshot.content_dpr)
        .filter(|dpr| dpr.is_finite() && *dpr > 0.0)
        .map_or(image.ImageDevicePixelRatio(), |dpr| (1.0 / dpr) as f32);
    layout_base::internal::layout_object_factory_set::ReplacedImageResourceFacts {
        metadata: resource.Metadata(),
        error: resource.ErrorOccurred(),
        device_pixel_ratio,
    }
}

// Source: core/layout/layout_video.cc:165-173.
fn UpdateVideoState(replaced: &mut LayoutReplaced) {
    assert!(replaced.IsVideo());
    let video = unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutVideo>() };
    video.UpdateFromElement();
}

// cpp: layoutng_replaced/assembly.h:3-3
// cpp: layoutng_replaced/assembly.cc:26-30
pub fn Register(registry: &mut LayoutRegistry) {
    registry.algorithms.replaced_sizing.performance_owner = Some("layout_algo_replaced");
    registry.objects.replaced = Some(CreateReplacedObject);
    registry.objects.replaced_respects_css_overflow = Some(LayoutReplacedRespectsCSSOverflow);
    registry.objects.replaced_image_state_updater = Some(UpdateImageState);
    registry.objects.replaced_image_resource_updater = Some(UpdateImageResource);
    registry.objects.replaced_video_poster_resource_updater = Some(UpdateVideoPosterResource);
    registry.objects.replaced_broken_image_resource_updater = Some(UseBrokenImageResource);
    registry.objects.replaced_image_resource_facts = Some(ImageResourceFacts);
    registry.objects.replaced_video_state_updater = Some(UpdateVideoState);
    registry.algorithms.replaced =
        LayoutAlgorithmEntryFor::<ReplacedLayoutAlgorithm>("layout_algo_replaced");
    registry.algorithms.replaced_sizing.natural_sizing_info = Some(NaturalSizingInfo);
}
