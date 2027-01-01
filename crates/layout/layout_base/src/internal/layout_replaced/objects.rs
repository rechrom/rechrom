#![allow(non_snake_case)]

use std::cell::{Cell, RefCell, UnsafeCell};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use foundation::{DynamicTo, InterpolationQuality, LayoutRatioFromSizeF, LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize, ToFlooredSize, ToRoundedSize};
use style_values::{EAspectRatioType};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;
use layout_style::style::natural_sizing_info::{
    ConcreteObjectSizePhysical, PhysicalNaturalSizingInfo,
};
use layout_style::style::style_difference::StyleDifference;

use super::super::hit_test_phase::HitTestPhase;
use super::super::layout_box::LayoutBox;
use super::super::layout_object::{HitTestLocation, HitTestResult, LayoutObject, PaintInfo};
use super::super::loader::fetch::resource_priority::ResourcePriority;

// The member bodies are base modules beside this interface (R7a):
// `layout_replaced_core` (core/layout/layout_replaced.cc, layout_image.cc),
// `layout_video` (layout_video.cc) and `layout_media` (layout_media.cc).
use super::layout_media as media_impl;
use super::layout_replaced_core as core_impl;
use super::layout_video as video_impl;

// cpp: core/layout/layout_replaced.h:46-195
#[repr(C)]
pub struct LayoutReplaced {
    box_: LayoutBox,
}

// cpp: core/layout/layout_replaced.h:197-202
impl foundation::DowncastFrom<LayoutObject> for LayoutReplaced {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsLayoutReplaced()
    }
}

const _: () = assert!(std::mem::offset_of!(LayoutReplaced, box_) == 0);

impl LayoutReplaced {
    // Base-first helper for the core LayoutBox field construction; the C++
    // constructor body is `layout_replaced_core::LayoutReplacedNew`.
    pub fn FromLayoutBox(box_: LayoutBox) -> Self {
        Self { box_ }
    }

    // cpp: core/layout/layout_replaced.h:48-49
    // This base is abstract in C++; only derived constructors call it.
    pub fn new(element: Option<dom_node::Node>) -> Self {
        core_impl::LayoutReplacedNew(element)
    }

    // cpp: core/layout/layout_replaced.h:51-69
    pub fn ReplacedContentRect(&self) -> PhysicalRect {
        core_impl::LayoutReplacedContentRect(self)
    }
    pub fn ReplacedContentRectFrom(&self, base: &PhysicalRect) -> PhysicalRect {
        core_impl::LayoutReplacedContentRectFrom(self, base)
    }
    pub fn PreSnappedRectForPersistentSizing(rect: &PhysicalRect) -> PhysicalRect {
        // cpp: core/layout/layout_replaced.cc:504-507
        let rounded = ToRoundedSize(rect.size);
        PhysicalRect::new(
            rect.offset,
            PhysicalSize::new(
                LayoutUnit::from_signed(rounded.width()),
                LayoutUnit::from_signed(rounded.height()),
            ),
        )
    }
    pub fn kDefaultWidth() -> i32 {
        core_impl::LayoutReplacedDefaultWidth()
    }
    pub fn kDefaultHeight() -> i32 {
        core_impl::LayoutReplacedDefaultHeight()
    }

    // cpp: core/layout/layout_replaced.h:70-89
    pub fn CanHaveChildren(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }
    pub fn DrawsBackgroundOntoContentLayer(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }
    pub fn PaintReplaced(&self, _info: &PaintInfo, _offset: &PhysicalOffset) {
        self.CheckIsNotDestroyed();
    }
    pub fn HasObjectFit(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().GetObjectFit() != ComputedStyleInitialValues::InitialObjectFit()
    }

    // cpp: core/layout/layout_replaced.h:98-123
    pub fn GetNaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        core_impl::DispatchLayoutReplacedGetNaturalDimensions(self)
    }
    pub fn ComputeNaturalSizingInfo(&self) -> PhysicalNaturalSizingInfo {
        core_impl::LayoutReplacedComputeNaturalSizingInfo(self)
    }
    // cpp: core/layout/layout_replaced.h:111-117,156-159
    pub fn NaturalSizeChanged(&mut self) {
        core_impl::LayoutReplacedNaturalSizeChanged(self)
    }
    pub fn StyleDidChange(
        &mut self,
        diff: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        style_change_context: &super::super::layout_object::StyleChangeContext,
    ) {
        core_impl::LayoutReplacedStyleDidChange(self, diff, old_style, new_style, style_change_context)
    }
    // cpp: core/layout/layout_replaced.h:64-64
    pub fn RecalcVisualOverflow(&mut self) {
        core_impl::LayoutReplacedRecalcVisualOverflow(self)
    }
    pub fn RespectsCSSOverflow(&self) -> bool {
        // RecalcVisualOverflow also runs from PrePaint, after the temporary
        // layout pass scope has unwound. LayoutObject retains the exact factory
        // set installed when this concrete object was created; use that owner
        // instead of a thread-local construction scope.
        unsafe { self.FactorySet().as_ref() }
            .expect("LayoutReplaced requires a resident factory set")
            .Replaced()
            .RespectsCSSOverflow(self)
    }
    pub fn ClipsToContentBox(&self) -> bool {
        core_impl::LayoutReplacedClipsToContentBox(self)
    }
    // cpp: core/layout/layout_replaced.h:179-180
    pub fn ComputeSpeculativeDecodeSize(&self) -> gfx::Size {
        core_impl::LayoutReplacedComputeSpeculativeDecodeSize(self)
    }
    // cpp: core/layout/layout_replaced.h:83-83
    pub fn LocalSelectionVisualRect(&self) -> PhysicalRect {
        core_impl::LayoutReplacedLocalSelectionVisualRect(self)
    }
    // cpp: core/layout/layout_replaced.h:161-161
    pub fn PositionForPoint(
        &self,
        point: &PhysicalOffset,
    ) -> super::super::editing::forward::PositionWithAffinity {
        core_impl::LayoutReplacedPositionForPoint(self, point)
    }

    // cpp: core/layout/layout_replaced.h:125-154
    pub fn ShouldApplyObjectViewBox(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.RuntimeClass() != super::super::layout_object::LayoutObjectClass::SvgRoot
    }
    pub fn HitTestChildren(
        &self,
        result: &mut HitTestResult,
        location: &HitTestLocation,
        offset: &PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        core_impl::LayoutReplacedHitTestChildren(self, result, location, offset, phase)
    }
    // cpp: core/layout/layout_replaced.h:139-147
    pub fn IsInSelfHitTestingPhase(&self, phase: HitTestPhase) -> bool {
        self.CheckIsNotDestroyed();
        let box_: &LayoutBox = self;
        if box_.IsInSelfHitTestingPhase(phase) {
            return true;
        }
        self.RespectsCSSOverflow() && phase == HitTestPhase::kSelfBlockBackground
    }
    pub fn ComputeReplacedContentRect(
        &self,
        base: &PhysicalRect,
        sizing: &PhysicalNaturalSizingInfo,
    ) -> PhysicalRect {
        core_impl::LayoutReplacedComputeReplacedContentRect(self, base, sizing)
    }

    // cpp: core/layout/layout_replaced.h:163-177
    pub fn IsLayoutReplaced(&self) -> bool {
        self.CheckIsNotDestroyed();
        true
    }
    pub fn IsMonolithic(&self) -> bool {
        self.CheckIsNotDestroyed();
        true
    }
    pub fn ComputeCanCompositeBackgroundAttachmentFixed(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: core/layout/layout_replaced.h:186-194
    fn ComputeObjectViewBoxRect(&self, sizing: &PhysicalNaturalSizingInfo) -> Option<PhysicalRect> {
        core_impl::LayoutReplacedComputeObjectViewBoxRect(self, sizing)
    }
    fn ComputeObjectFitAndPositionRect(
        &self,
        base: &PhysicalRect,
        sizing: &PhysicalNaturalSizingInfo,
    ) -> PhysicalRect {
        core_impl::LayoutReplacedComputeObjectFitAndPositionRect(self, base, sizing)
    }

    // cpp: core/layout/layout_replaced.h:197-202
    pub fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsLayoutReplaced()
    }
}

impl Deref for LayoutReplaced {
    type Target = LayoutBox;
    fn deref(&self) -> &Self::Target {
        &self.box_
    }
}
impl DerefMut for LayoutReplaced {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.box_
    }
}

// cpp: core/layout/layout_image_resource.h:37-86
// cpp: core/layout/layout_image_resource.cc:42-75
// LayoutImageResource retains the producer's original ImageResourceContent
// identity. ImageLoader decides when a candidate is complete; this owner keeps
// the previous completed candidate during a pending source change.
pub struct LayoutImageResource {
    cached_image_: Option<Rc<dyn image_resource::ImageResourceContentLease>>,
}

impl LayoutImageResource {
    pub fn new() -> Self {
        Self {
            cached_image_: None,
        }
    }
    pub fn Update(&mut self, update: image_resource::ImageResourceContentUpdate) -> bool {
        let same = match (&self.cached_image_, &update.content) {
            (Some(current), Some(next)) => Rc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        };
        if same {
            // ImageNotifyFinished keeps the same ImageResourceContent owner,
            // but its decoded metadata and error state become observable.
            return update.complete;
        }
        if !update.complete && self.cached_image_.is_some() {
            return false;
        }
        self.cached_image_ = update.content;
        true
    }
    pub fn CachedImage(&self) -> Option<Rc<dyn image_resource::ImageResourceContentLease>> {
        self.cached_image_.clone()
    }
    pub fn HasImage(&self) -> bool {
        self.cached_image_.is_some()
    }
    pub fn ErrorOccurred(&self) -> bool {
        self.cached_image_
            .as_ref()
            .is_some_and(|content| content.ErrorOccurred())
    }
    pub fn IsLoading(&self) -> bool {
        self.cached_image_
            .as_ref()
            .is_some_and(|content| content.IsLoading())
    }
    pub fn Metadata(&self) -> Option<image_resource::ImageResourceMetadata> {
        self.cached_image_
            .as_ref()
            .and_then(|content| content.Metadata())
    }
    /// `DynamicTo<SVGImage>(cached_image_->GetImage())` and
    /// SVGImageForContainer::GetNaturalDimensions
    /// (layout_image_resource.cc:153-158): the SVG image's natural sizing,
    /// `None` for a bitmap image.
    pub fn DocumentNaturalSizing(&self) -> Option<image_resource::ImageNaturalSizing> {
        self.cached_image_
            .as_ref()
            .and_then(|content| content.ImageSnapshot())
            .and_then(|image| image.DocumentNaturalSizing())
    }
}

impl Default for LayoutImageResource {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutObject {
    // Blink core/style/content_data.cc:84-95. Detached generated content
    // has no DOM attachment transaction. Use the owner's selected image
    // factory and keep the resources on the anonymous object for Paint.
    pub fn CreateAnonymousContentImage(
        &self,
        content: &layout_style::style::content_data::ImageContentData,
    ) -> *mut LayoutObject {
        use crate::internal::layout_input::{NodeKind, StyleResourceData};
        use crate::internal::layout_object_factory_set::LayoutObjectCreation;
        use layout_style::style::style_fetched_image::FetchedImage;

        let factory = self.ObjectEngines().replaced.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "generated images require the replaced layout module",
            ))
        });
        let creation = LayoutObjectCreation {
            node: None,
            kind: NodeKind::kReplaced,
            style_generated: true,
            text: &foundation::String::from(""),
            first_letter: None,
            counter: None,
            parent: self,
        };
        let child = factory.Create(&creation, self.StyleRef());
        let object = unsafe { child.as_mut() }.expect("generated content requires a LayoutImage");
        object.SetInputOwnerForAnonymous(self);
        let Some(image) = (unsafe { content.GetImage().as_ref() }) else {
            // The factory supplied the empty LayoutImageResource.
            object.SetPseudoElementStyle(self);
            return child;
        };
        object.SetPseudoElementStyleWithMatchParentSize(self, image.IsGeneratedImage());
        let mut resources = StyleResourceData::default();
        if let Some(fetched) = FetchedImage(image) {
            let id = fetched.ResourceId();
            resources.image_resource_id = (id != 0).then_some(id);
        } else {
            resources.replaced_image_shader =
                layout_style_paint::style_paint_values::ComputeGeneratedImageShader(
                    self.StyleRef(),
                    image,
                );
        }
        object.AttachmentMut().style_resources = std::sync::Arc::new(resources);
        let replaced = DynamicTo::<LayoutInputReplaced>(child);
        unsafe { replaced.as_ref() }
            .expect("the replaced factory must create a LayoutImage")
            .SetStyleImage(content.GetImage(), false);
        child
    }
}

// cpp: core/layout/layout_image.h:47-49,183-200
// cpp: core/layout/layout_image.cc:60-60
// Architecture-preserving specialization used by the assembled LayoutImage.
// It retains Chromium's derived LayoutImage state while decoded resource input
// continues to enter through the DOM/layout projection boundary.
#[repr(C)]
pub struct LayoutInputReplaced {
    replaced_: LayoutReplaced,
    image_resource_: RefCell<LayoutImageResource>,
    natural_dimensions_: RefCell<PhysicalNaturalSizingInfo>,
    image_device_pixel_ratio_: Cell<f32>,
    is_generated_content_: Cell<bool>,
    // cpp: core/layout/layout_image_resource_style_image.h:66 style_image_.
    // ImageContentData::CreateLayoutObject (core/style/content_data.cc)
    // installs a LayoutImageResourceStyleImage over the content's StyleImage;
    // generated content (and list-marker images) size from it. The image is
    // owned by the ContentData / ListStyleImage of this object's own style,
    // and the tree builder installs it again whenever that style changes.
    style_image_: Cell<*mut layout_style::style::style_image::StyleImage>,
    // ListMarker::UpdateMarkerImage creates a LayoutListMarkerImage
    // (core/layout/list/layout_list_marker_image.h) for a list-style-image;
    // Rechrom keeps the class as this flag on the one LayoutImage type.
    is_list_marker_image_: Cell<bool>,
    did_increment_visually_non_empty_pixel_count_: Cell<bool>,
    cached_resource_priority_: Cell<Option<ResourcePriority>>,
    cached_speculative_decode_size_: Cell<gfx::Size>,
    cached_speculative_decode_quality_: Cell<InterpolationQuality>,
    // cpp: core/layout/layout_image.h (last_paint_rect_).
    last_paint_rect_: Cell<PhysicalRect>,
}

// cpp: core/layout/layout_image.h:212-217
impl foundation::DowncastFrom<LayoutObject> for LayoutInputReplaced {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsLayoutImage()
    }
}

const _: () = assert!(std::mem::offset_of!(LayoutInputReplaced, replaced_) == 0);

impl LayoutInputReplaced {
    // cpp: core/layout/layout_image.h:49-49
    // cpp: core/layout/layout_image.cc:52-52
    pub fn new(element: Option<dom_node::Node>) -> Self {
        Self {
            replaced_: LayoutReplaced::new(element),
            image_resource_: RefCell::new(LayoutImageResource::new()),
            natural_dimensions_: RefCell::new(PhysicalNaturalSizingInfo::default()),
            // layout_image.cc:52 `image_device_pixel_ratio_(1.0f)`; the
            // attachment sets the element's density right after construction
            // (SetImageDevicePixelRatio, as HTMLImageElement::AttachLayoutTree
            // does).
            image_device_pixel_ratio_: Cell::new(1.0),
            // layout_image.h `is_generated_content_ = false`; generated
            // content sets it through SetIsGeneratedContent right after
            // construction (ImageContentData::CreateLayoutObject).
            is_generated_content_: Cell::new(false),
            style_image_: Cell::new(std::ptr::null_mut()),
            is_list_marker_image_: Cell::new(false),
            did_increment_visually_non_empty_pixel_count_: Cell::new(false),
            cached_resource_priority_: Cell::new(None),
            cached_speculative_decode_size_: Cell::new(gfx::Size::default()),
            cached_speculative_decode_quality_: Cell::new(foundation::kInterpolationNone),
            last_paint_rect_: Cell::new(PhysicalRect::default()),
        }
    }
    pub fn GetName(&self) -> &'static str {
        if self.IsLayoutImage() {
            "LayoutImage"
        } else {
            "LayoutInputReplaced"
        }
    }
    pub fn GetNaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        core_impl::LayoutInputReplacedGetNaturalDimensions(self)
    }
    pub fn NaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        self.CheckIsNotDestroyed();
        self.natural_dimensions_.borrow().clone()
    }
    // cpp: core/layout/layout_image.cc:411-421
    // LayoutImage::MutableForPainting::UpdatePaintedRect. Chromium invalidates
    // the DisplayItemClient here with kImage; the painter receives `true` and
    // rejects the cached drawing instead.
    pub fn UpdatePaintedRect(&self, paint_rect: PhysicalRect) -> bool {
        let changed = self.last_paint_rect_.get() != paint_rect;
        self.last_paint_rect_.set(paint_rect);
        changed
    }
    pub fn ImageResource(&self) -> std::cell::Ref<'_, LayoutImageResource> {
        self.CheckIsNotDestroyed();
        self.image_resource_.borrow()
    }
    pub fn UpdateImageResource(&self, update: image_resource::ImageResourceContentUpdate) -> bool {
        self.CheckIsNotDestroyed();
        self.image_resource_.borrow_mut().Update(update)
    }
    pub fn UseBrokenImage(
        &self,
        variants: image_resource::platform_resources::BrokenImageResourceVariants,
        device_scale_factor: f64,
    ) -> bool {
        let content = if device_scale_factor >= 2.0 {
            variants.scale200
        } else {
            variants.scale100
        };
        self.UpdateImageResource(image_resource::ImageResourceContentUpdate {
            content: Some(content),
            complete: true,
        })
    }
    // cpp: core/layout/layout_image.cc:208-221
    // LayoutImage::UpdateNaturalSizeIfNeeded: the natural dimensions come
    // from the LayoutImageResource; an error retains the last successful
    // natural_dimensions_ (layout_image.cc:218-220). Until size is available
    // the image represents nothing (0 x 0). The default has both dimensions
    // (natural_sizing_info.h:46-58), while None() would select the default
    // object size for a resource with no intrinsic dimensions.
    pub fn UpdateNaturalDimensionsFromElementInput(&self) {
        self.CheckIsNotDestroyed();
        if !self.style_image_.get().is_null() {
            self.UpdateNaturalDimensionsFromStyleImage();
            return;
        }
        let resource = self.ImageResource();
        if resource.ErrorOccurred() {
            return;
        }
        if resource.Metadata().is_some() {
            self.UpdateNaturalDimensionsFromImageResource();
        } else {
            *self.natural_dimensions_.borrow_mut() = PhysicalNaturalSizingInfo::default();
        }
    }
    // Source: core/layout/layout_image.cc:208-221 and
    // LayoutImageResource::ImageSize. The resource owner, not DOM projection,
    // is authoritative once ImageLoader has installed a content identity.
    pub fn UpdateNaturalDimensionsFromImageResource(&self) {
        self.CheckIsNotDestroyed();
        let resource = self.ImageResource();
        if resource.ErrorOccurred() {
            return;
        }
        let Some(metadata) = resource.Metadata() else {
            return;
        };
        let scale = self.ImageDevicePixelRatio() as f64;
        let zoom = self.StyleRef().EffectiveZoom();
        // layout_image_resource.cc:145-170 LayoutImageResource::
        // GetNaturalDimensions: an SVGImage reports SVGImageForContainer::
        // GetNaturalDimensions (only the dimensions its root <svg> specifies
        // and its aspect ratio); the zoom multiplier and the image device
        // pixel ratio scale the natural size, never the ratio.
        if let Some(svg) = resource.DocumentNaturalSizing() {
            let factor = zoom as f64 * scale;
            let sizing_info = layout_style::style::natural_sizing_info::NaturalSizingInfo {
                size: gfx::SizeF::new(
                    (svg.width.unwrap_or(0.0) * factor) as f32,
                    (svg.height.unwrap_or(0.0) * factor) as f32,
                ),
                aspect_ratio: svg.aspect_ratio.map_or_else(Default::default, |(width, height)| {
                    gfx::SizeF::new(width as f32, height as f32)
                }),
                has_width: svg.width.is_some(),
                has_height: svg.height.is_some(),
            };
            *self.natural_dimensions_.borrow_mut() =
                PhysicalNaturalSizingInfo::FromSizingInfo(&sizing_info);
            return;
        }
        let respect_orientation = self.StyleRef().ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation;
        let (width, height) = metadata.NaturalSize(respect_orientation);
        let mut sizing_info = PhysicalNaturalSizingInfo::None();
        sizing_info.has_width = true;
        sizing_info.has_height = true;
        sizing_info.size = PhysicalSize::new(
            LayoutUnit::from_f64(width * scale * zoom as f64),
            LayoutUnit::from_f64(height * scale * zoom as f64),
        );
        if !sizing_info.size.IsEmpty() {
            sizing_info.aspect_ratio = sizing_info.size;
        }
        *self.natural_dimensions_.borrow_mut() = sizing_info;
    }
    // cpp: core/style/content_data.cc ImageContentData::CreateLayoutObject
    // (`SetImageResource(MakeGarbageCollected<LayoutImageResourceStyleImage>
    // (image_))`), then LayoutImage::UpdateNaturalSizeIfNeeded. Returns
    // whether the natural dimensions changed.
    pub fn SetStyleImage(
        &self,
        image: *mut layout_style::style::style_image::StyleImage,
        list_marker_image: bool,
    ) -> bool {
        self.CheckIsNotDestroyed();
        self.style_image_.set(image);
        self.is_list_marker_image_.set(list_marker_image);
        let previous = self.natural_dimensions_.borrow().clone();
        self.UpdateNaturalDimensionsFromElementInput();
        *self.natural_dimensions_.borrow() != previous
    }
    // cpp: core/layout/layout_image.cc:208-221 UpdateNaturalSizeIfNeeded over
    // a LayoutImageResourceStyleImage
    // (layout_image_resource_style_image.h:46-52,
    // layout_image_resource_style_image.cc:79-92): a StyleImage that cannot
    // render yet "represents nothing" (0x0); otherwise the natural sizing
    // comes from StyleImage::GetNaturalSizingInfo at the effective zoom with
    // the forced orientation. An error keeps the previous dimensions.
    pub fn IsListMarkerImage(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.is_list_marker_image_.get()
    }
    // cpp: core/layout/list/layout_list_marker_image.cc:20-48
    // LayoutListMarkerImage::GetNaturalDimensions: an image without natural
    // width and height takes its concrete object size against a default
    // object size of (ascent/2 x ascent/2).
    pub fn ListMarkerImageNaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        let sizing_info = self.NaturalDimensions();
        if !sizing_info.size.IsEmpty() {
            return sizing_info;
        }
        let style = self.StyleRef();
        let natural_dimensions = unsafe { self.style_image_.get().as_ref() }.map_or_else(
            PhysicalNaturalSizingInfo::None,
            |image| {
                let orientation = image.ForceOrientationIfNecessary(style.ImageOrientation());
                PhysicalNaturalSizingInfo::FromSizingInfo(
                    &image.GetNaturalSizingInfo(style.EffectiveZoom(), orientation),
                )
            },
        );
        // LayoutListMarkerImage::DefaultSize.
        let default_size = unsafe { style.GetFont().as_ref() }
            .and_then(|font| unsafe { font.PrimaryFont().as_ref() })
            .map_or_else(
                || PhysicalSize::new(LayoutUnit::from_signed(300), LayoutUnit::from_signed(150)),
                |font_data| {
                    let bullet_width =
                        LayoutUnit::from_f64(f64::from(font_data.GetFontMetrics().Ascent()) / 2.0);
                    PhysicalSize::new(bullet_width, bullet_width)
                },
            );
        PhysicalNaturalSizingInfo::MakeFixed(&ConcreteObjectSizePhysical(
            &natural_dimensions,
            &default_size,
        ))
    }
    fn UpdateNaturalDimensionsFromStyleImage(&self) {
        let image = unsafe { &*self.style_image_.get() };
        let mut new_natural_dimensions = PhysicalNaturalSizingInfo::default();
        if image.CanRender() {
            let style = self.StyleRef();
            let orientation = image.ForceOrientationIfNecessary(style.ImageOrientation());
            new_natural_dimensions = PhysicalNaturalSizingInfo::FromSizingInfo(
                &image.GetNaturalSizingInfo(style.EffectiveZoom(), orientation),
            );
        }
        if !image.ErrorOccurred() {
            *self.natural_dimensions_.borrow_mut() = new_natural_dimensions;
        }
    }
    // cpp: core/layout/layout_image.h:74-90
    pub fn SetIsGeneratedContent(&self, generated: bool) {
        self.CheckIsNotDestroyed();
        if generated && self.IsAnonymous() {
            self.SetIsAnonymousImage();
        }
        self.is_generated_content_.set(generated);
    }
    pub fn IsGeneratedContent(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.is_generated_content_.get()
    }
    pub fn SetImageDevicePixelRatio(&self, factor: f32) {
        self.CheckIsNotDestroyed();
        self.image_device_pixel_ratio_.set(factor);
    }
    pub fn ImageDevicePixelRatio(&self) -> f32 {
        self.CheckIsNotDestroyed();
        self.image_device_pixel_ratio_.get()
    }

    // cpp: core/layout/layout_image.cc:195-205
    pub fn IncrementVisuallyNonEmptyPixelCountIfNeeded(&self) {
        self.CheckIsNotDestroyed();
        if self.did_increment_visually_non_empty_pixel_count_.get() {
            return;
        }
        // The element's ImageLoader content has loaded or failed
        // (`CachedImage()->IsLoaded()`), as ImageChanged gates it; read on
        // the real element under the Document lease.
        let loaded = self
            .GetNode()
            .filter(|node| node.IsElementNode())
            .and_then(|node| node.GetDocument().ImageLoaderLayoutUpdate(node.Index()))
            .and_then(|update| update.content)
            .is_some_and(|content| content.Metadata().is_some() || content.ErrorOccurred());
        if !loaded {
            return;
        }
        let view = self.View();
        if view.is_null() {
            return;
        }
        let zoom = self.StyleRef().EffectiveZoom();
        let mut default_object_size =
            PhysicalSize::new(LayoutUnit::from_signed(300), LayoutUnit::from_signed(150));
        default_object_size.ScaleFloat(zoom);
        let mut concrete_object_size =
            ConcreteObjectSizePhysical(&self.NaturalDimensions(), &default_object_size);
        concrete_object_size.ScaleFloat(1.0 / zoom);
        unsafe { &mut *view }
            .IncrementVisuallyNonEmptyPixelCount(&ToFlooredSize(&concrete_object_size));
        self.did_increment_visually_non_empty_pixel_count_.set(true);
    }
    // cpp: core/layout/layout_image.cc:398-409
    // cpp: core/layout/layout_image.h:55-55
    pub fn IsUnsizedImage(&self) -> bool {
        self.CheckIsNotDestroyed();
        let style = self.StyleRef();
        let explicit_width = style.LogicalWidth().HasOnlyFixedAndPercent();
        let explicit_height = style.LogicalHeight().HasOnlyFixedAndPercent();
        let has_aspect_ratio = style.AspectRatio().GetType() == EAspectRatioType::kRatio;
        let is_fixed_size = (explicit_width && explicit_height)
            || (has_aspect_ratio && (explicit_width || explicit_height));
        !is_fixed_size
    }
    pub fn StyleDidChange(
        &mut self,
        diff: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        style_change_context: &super::super::layout_object::StyleChangeContext,
    ) {
        core_impl::LayoutInputReplacedStyleDidChange(
                self,
                diff,
                old_style,
                new_style,
                style_change_context,
            )
    }

    // cpp: core/layout/layout_image.cc:241-269
    // cpp: core/layout/layout_image.h:102-107,205-209
    pub fn ComputeResourcePriority(&self) -> ResourcePriority {
        let priority = self.replaced_.ComputeResourcePriority();
        self.cached_resource_priority_.set(Some(priority));
        priority
    }
    pub fn CachedResourcePriority(&self) -> Option<ResourcePriority> {
        self.cached_resource_priority_.get()
    }
    pub fn ComputeSpeculativeDecodeSize(&self) -> gfx::Size {
        let size = self.replaced_.ComputeSpeculativeDecodeSize();
        self.cached_speculative_decode_size_.set(size);
        size
    }
    pub fn CachedSpeculativeDecodeSize(&self) -> gfx::Size {
        self.cached_speculative_decode_size_.get()
    }
    pub fn ComputeSpeculativeDecodeQuality(&self) -> InterpolationQuality {
        // cpp: core/layout/layout_object.cc:4819-4822
        let quality = self.StyleRef().GetInterpolationQuality();
        self.cached_speculative_decode_quality_.set(quality);
        quality
    }
    pub fn CachedSpeculativeDecodeQuality(&self) -> InterpolationQuality {
        self.cached_speculative_decode_quality_.get()
    }
}

impl Deref for LayoutInputReplaced {
    type Target = LayoutReplaced;
    fn deref(&self) -> &Self::Target {
        &self.replaced_
    }
}
impl DerefMut for LayoutInputReplaced {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.replaced_
    }
}

// Source: core/layout/layout_media.h:46-96, layout_video.h:42-102.
// Keep distinct derived allocations and the native child-list/cache members.
// All base subobjects have offset zero, as required by assembled C++ virtuals.
#[repr(C)]
pub struct LayoutMedia {
    image_: LayoutInputReplaced,
    children_: UnsafeCell<super::super::layout_object_child_list::LayoutObjectChildList>,
}
impl LayoutMedia {
    pub fn new(element: Option<dom_node::Node>) -> Self {
        Self {
            image_: LayoutInputReplaced::new(element),
            children_: UnsafeCell::new(Default::default()),
        }
    }
    pub fn Children(&self) -> *mut super::super::layout_object_child_list::LayoutObjectChildList {
        self.CheckIsNotDestroyed();
        self.children_.get()
    }
    // Source: core/layout/layout_media.h:53-56.
    pub fn CanHaveChildren(&self) -> bool {
        self.CheckIsNotDestroyed();
        true
    }
    pub fn GetName(&self) -> &'static str {
        if self.IsVideo() {
            "LayoutVideo"
        } else {
            "LayoutMedia"
        }
    }
    pub fn ComputePanelWidth(&self, media_rect: &PhysicalRect) -> LayoutUnit {
        media_impl::LayoutMediaComputePanelWidth(self, media_rect)
    }
    pub fn IsChildAllowed(&self, child: &LayoutObject, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        if style.HasOutOfFlowPosition()
            || (style.IsFloating() && !style.IsInsideDisplayIgnoringFloatingChildren())
        {
            return false;
        }
        assert!(child.DOMNodeHandle().is_some());
        let Some(element) = child.GetNode().filter(|node| node.IsElementNode()) else {
            return false;
        };
        // The child's media-element class (IsA<MediaControls>,
        // IsA<TextTrackContainer>, ...) on the real node.
        match element
            .GetDocument()
            .MediaChildKindForLayout(element.Index())
        {
            Some(super::super::layout_input::MediaChildKind::Controls) => child.IsFlexibleBox(),
            Some(
                super::super::layout_input::MediaChildKind::TextTrackContainer
                | super::super::layout_input::MediaChildKind::RemotingInterstitial
                | super::super::layout_input::MediaChildKind::PictureInPictureInterstitial,
            ) => true,
            None => false,
        }
    }
}
impl Deref for LayoutMedia {
    type Target = LayoutInputReplaced;
    fn deref(&self) -> &Self::Target {
        &self.image_
    }
}
impl DerefMut for LayoutMedia {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.image_
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoDisplayMode {
    Poster,
    Video,
}
#[repr(C)]
pub struct LayoutVideo {
    media_: LayoutMedia,
    natural_dimensions_: RefCell<PhysicalNaturalSizingInfo>,
}
impl LayoutVideo {
    pub fn new(element: Option<dom_node::Node>) -> Self {
        Self {
            media_: LayoutMedia::new(element),
            natural_dimensions_: RefCell::new(PhysicalNaturalSizingInfo::None()),
        }
    }
    pub fn ElementState(&self) -> super::super::layout_input::VideoLayoutState {
        self.CheckIsNotDestroyed();
        // HTMLVideoElement's player and poster facts, read live on the real
        // element under the Document lease.
        let element = self.GetNode().expect("LayoutVideo has its HTMLVideoElement");
        element
            .GetDocument()
            .VideoLayoutStateForElement(element.Index())
            .expect("HTMLVideoElement publishes its player/poster layout facts")
    }
    // Source: core/layout/layout_video.cc:119-132.
    pub fn GetDisplayMode(&self) -> VideoDisplayMode {
        let state = self.ElementState();
        if (state.show_poster || !state.has_available_video_frame) && state.poster_url_present {
            VideoDisplayMode::Poster
        } else {
            VideoDisplayMode::Video
        }
    }
    pub fn CachedNaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        self.natural_dimensions_.borrow().clone()
    }
    pub fn SetCachedNaturalDimensions(&self, sizing: PhysicalNaturalSizingInfo) {
        *self.natural_dimensions_.borrow_mut() = sizing;
    }
    pub fn PosterNaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        self.media_.image_.NaturalDimensions()
    }
    pub fn RefreshPosterNaturalDimensions(&self) {
        self.media_.image_.UpdateNaturalDimensionsFromElementInput();
    }
    pub fn UpdateFromElement(&mut self) {
        video_impl::LayoutVideoUpdateFromElement(self)
    }
    pub fn InvalidateCompositing(&mut self) {
        video_impl::LayoutVideoInvalidateCompositing(self)
    }
}
impl Deref for LayoutVideo {
    type Target = LayoutMedia;
    fn deref(&self) -> &Self::Target {
        &self.media_
    }
}
impl DerefMut for LayoutVideo {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.media_
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutMedia, image_) == 0);
const _: () = assert!(std::mem::offset_of!(LayoutVideo, media_) == 0);
