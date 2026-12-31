#![allow(non_snake_case)]
use layout_base::internal::{
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine, IReplacedLayoutEngine,
    },
    min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
};
use layout_base::layout_result::LayoutResult;

use foundation::{MakeGarbageCollected, To};
use layout_base::internal::layout_input_node::LayoutInputNode;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::{
    ILayoutObjectFactory, IReplacedLayoutObjectFactory, LayoutObjectCreation,
    ReplacedImageResourceFacts,
};
use layout_base::internal::layout_replaced::{
    LayoutInputReplaced, LayoutMedia, LayoutReplaced, LayoutVideo,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::natural_sizing_info::PhysicalNaturalSizingInfo;

use crate::algorithm::ReplacedLayoutAlgorithm;
use layout_base::internal::layout_replaced::layout_replaced_core::LayoutReplacedRespectsCSSOverflow;
use layout_base::internal::layout_replaced::layout_video;
use std::sync::Arc;

impl ILayoutObjectFactory for ReplacedLayoutEngine {
    // cpp: layoutng_replaced/assembly.cc:14-18
    // HTMLVideoElement / HTMLMediaElement / HTMLImageElement::CreateLayoutObject,
    // read on the real element under the TreeUpdate lease; generated image
    // content is a LayoutImage marked by SetIsGeneratedContent
    // (ImageContentData::CreateLayoutObject, core/style/content_data.cc).
    fn Create(
        &self,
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
}

// cpp: layoutng_replaced/assembly.cc:19-23
#[inline(never)]
fn NaturalSizingInfo(node: &LayoutInputNode) -> PhysicalNaturalSizingInfo {
    let _trace = browser_tracing::span(
        "layout",
        concat!(env!("CARGO_PKG_NAME"), ".NaturalSizingInfo"),
    );
    let replaced = To::<LayoutReplaced>(node.GetLayoutBox().cast::<LayoutObject>());
    unsafe { &*replaced }.ComputeNaturalSizingInfo()
}

impl IReplacedLayoutObjectFactory for ReplacedLayoutEngine {
    fn RespectsCSSOverflow(&self, replaced: &LayoutReplaced) -> bool {
        LayoutReplacedRespectsCSSOverflow(replaced)
    }

    // LayoutImage::UpdateFromElement and ImageChanged share the resident resource.
    fn UpdateImageState(&self, replaced: &mut LayoutReplaced) -> ReplacedImageResourceFacts {
        let facts = self.ImageResourceFacts(replaced);
        let image =
            unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutInputReplaced>() };
        let ratio = if facts.metadata.is_some() && facts.device_pixel_ratio > 0.0 {
            facts.device_pixel_ratio
        } else {
            1.0
        };
        image.SetImageDevicePixelRatio(ratio);
        if !facts.error {
            image.UpdateNaturalDimensionsFromElementInput();
        }
        facts
    }

    // Source: core/loader/image_loader.cc, ImageLoader::UpdateLayoutObject;
    // core/layout/layout_image_resource.cc, LayoutImageResource::SetImageResource.
    fn UpdateImageResource(
        &self,
        replaced: &mut LayoutReplaced,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool {
        assert!(replaced.IsLayoutImage());
        let image =
            unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutInputReplaced>() };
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
        &self,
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
        &self,
        replaced: &mut LayoutReplaced,
        variants: image_resource::platform_resources::BrokenImageResourceVariants,
        device_scale_factor: f64,
    ) -> bool {
        assert!(replaced.IsLayoutImage());
        let image =
            unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutInputReplaced>() };
        let notified = image.UseBrokenImage(variants, device_scale_factor);
        if notified {
            image.UpdateNaturalDimensionsFromImageResource();
        }
        notified
    }

    fn ImageResourceFacts(&self, replaced: &LayoutReplaced) -> ReplacedImageResourceFacts {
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
        ReplacedImageResourceFacts {
            metadata: resource.Metadata(),
            error: resource.ErrorOccurred(),
            device_pixel_ratio,
        }
    }

    // Source: core/layout/layout_video.cc:165-173.
    fn UpdateVideoState(&self, replaced: &mut LayoutReplaced) {
        assert!(replaced.IsVideo());
        let video = unsafe { &mut *(replaced as *mut LayoutReplaced).cast::<LayoutVideo>() };
        video.UpdateFromElement();
    }
}

// cpp: layoutng_replaced/assembly.h:3-3
// cpp: layoutng_replaced/assembly.cc:26-30
pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IReplacedLayoutEngine>) {
    registry.objects.replaced = Some(engine.clone());
    registry.algorithms.replaced = Some(engine);
}

#[derive(Default)]
pub struct ReplacedLayoutEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for ReplacedLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    #[inline(never)]
    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", concat!(env!("CARGO_PKG_NAME"), ".Layout"));
        ReplacedLayoutAlgorithm::new(params).Layout()
    }

    // Blink block_node.cc:1020-1026 handles replaced widths before caching.
    // replaced_layout_algorithm.cc:40-43 never constructs a builder for this call.
    #[inline(never)]
    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", concat!(env!("CARGO_PKG_NAME"), ".Measure"));
        let params = input.params;
        // BlockNode retains the intrinsic geometry for the entire measurement.
        let geometry = unsafe { &*params.fragment_geometry };
        let mut sizes = MinMaxSizes::default();
        sizes.Assign(geometry.border_box_size.inline_size);
        MinMaxSizesResult::new(sizes, params.node.DependsOnBlockConstraints(params.space))
    }
}

impl IReplacedLayoutEngine for ReplacedLayoutEngine {
    fn NaturalSizingInfo(&self, node: &LayoutInputNode) -> PhysicalNaturalSizingInfo {
        NaturalSizingInfo(node)
    }
}
