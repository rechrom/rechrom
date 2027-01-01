// C++ virtual calls dispatch through the most-derived LayoutObject vtable.
// The translated block hierarchy is base-first, so its explicit runtime
// class selects the same overrides. Other derived classes must register and
// implement their own dispatch before they can execute through this host.
#![allow(non_snake_case)]

use crate::internal::layout_block::LayoutBlock;
use crate::internal::layout_block_flow::LayoutBlockFlow;
use crate::internal::layout_box::LayoutBox;
use crate::internal::layout_box_model_object::LayoutBoxModelObject;
use crate::internal::layout_inline::LayoutInline;
use crate::internal::layout_object::{LayoutObject, LayoutObjectClass, LayoutObjectTypeTags};
use crate::internal::layout_object::{RecalcScrollableOverflowResult, StyleChangeContext};
use crate::internal::layout_object_child_list::LayoutObjectChildList;
use crate::internal::layout_replaced::{
    LayoutInputReplaced, LayoutMedia, LayoutReplaced, LayoutVideo, VideoDisplayMode,
};
use crate::internal::layout_text::LayoutText;
use crate::internal::layout_view::LayoutView;
use crate::internal::map_coordinates_flags::MapCoordinatesFlags;
use crate::internal::outline_info::LayoutOutlineInfo;
use crate::internal::outline_rect_collector::OutlineRectCollector;
use crate::physical_box_fragment::PhysicalBoxFragment;
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::{LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize};
use layout_geometry::geometry::box_strut::{BoxStrut, PhysicalBoxStrut};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::outline_type::OutlineType;
use layout_style::style::style_difference::StyleDifference;

// The flex, grid and SVG objects live in downstream crates, while
// cpp: layoutng/internal/layout_object.h:2023-2029
// cpp: layoutng_flex/layout_flexible_box.h:33-37
pub extern "Rust" fn DispatchLayoutObjectStitchedRowGapIndex(
    object: *const LayoutObject,
    fragment: &PhysicalBoxFragment,
    gap_index: usize,
    line_index: Option<usize>,
) -> usize {
    if class(object) == LayoutObjectClass::FlexibleBox {
        unsafe { &*object }
            .ObjectEngines()
            .Flex()
            .StitchedRowGapIndex(object, fragment, gap_index, line_index)
    } else if class(object) == LayoutObjectClass::Grid {
        unsafe { &*object }
            .ObjectEngines()
            .Grid()
            .StitchedRowGapIndex(object, fragment, gap_index, line_index)
    } else {
        unsafe { &*object }.StitchedRowGapIndexBase(fragment, gap_index, line_index)
    }
}

fn class(object: *const LayoutObject) -> LayoutObjectClass {
    assert!(!object.is_null());
    let class = unsafe { &*object }.RuntimeClass();
    assert_ne!(
        class,
        LayoutObjectClass::Base,
        "unregistered LayoutObject subclass"
    );
    class
}

// cpp: layoutng/internal/layout_object.h:835-842
// cpp: layoutng/internal/layout_box_model_object.h:362-365
pub extern "Rust" fn DispatchLayoutObjectIsBoxModelObject(object: *const LayoutObject) -> bool {
    !matches!(
        class(object),
        LayoutObjectClass::Base | LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText
    )
}

// cpp: layoutng/internal/layout_box.h:1286-1289
pub extern "Rust" fn DispatchLayoutObjectIsBox(object: *const LayoutObject) -> bool {
    if class(object).IsTableClass() {
        return true;
    }

    matches!(
        class(object),
        LayoutObjectClass::Box
            | LayoutObjectClass::Block
            | LayoutObjectClass::GridLanes
            | LayoutObjectClass::MathMLBlock
            | LayoutObjectClass::FlexibleBox
            | LayoutObjectClass::Grid
            | LayoutObjectClass::BlockFlow
            | LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::ListItem
            | LayoutObjectClass::OutsideListMarker
            | LayoutObjectClass::TextCombine
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::TextControlInnerEditor
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::Replaced
            | LayoutObjectClass::SvgRoot
            | LayoutObjectClass::View
    )
}

// cpp: third_party/blink/renderer/core/layout/layout_object.h:2052-2055
// cpp: third_party/blink/renderer/core/layout/layout_box.h:600-603
pub extern "Rust" fn DispatchLayoutObjectIsFragmentLessBox(object: *const LayoutObject) -> bool {
    if DispatchLayoutObjectIsBox(object) {
        unsafe { &*object.cast::<LayoutBox>() }.IsFragmentLessBox()
    } else {
        unsafe { &*object }.IsFragmentLessBoxBase()
    }
}

// cpp: layoutng/internal/layout_block.h:225-228
pub extern "Rust" fn DispatchLayoutObjectIsLayoutBlock(object: *const LayoutObject) -> bool {
    if class(object).IsTableClass() {
        return class(object) != LayoutObjectClass::TableColumn;
    }

    matches!(
        class(object),
        LayoutObjectClass::Block
            | LayoutObjectClass::GridLanes
            | LayoutObjectClass::MathMLBlock
            | LayoutObjectClass::FlexibleBox
            | LayoutObjectClass::Grid
            | LayoutObjectClass::BlockFlow
            | LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::ListItem
            | LayoutObjectClass::OutsideListMarker
            | LayoutObjectClass::TextCombine
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::TextControlInnerEditor
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::View
    )
}

// cpp: layoutng/internal/layout_block_flow.h:70-73
pub extern "Rust" fn DispatchLayoutObjectIsLayoutBlockFlow(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::BlockFlow
            | LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::ListItem
            | LayoutObjectClass::OutsideListMarker
            | LayoutObjectClass::TextCombine
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::TextControlInnerEditor
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::View
    )
}

// cpp: layoutng/internal/layout_view.h:107-110
pub extern "Rust" fn DispatchLayoutObjectIsLayoutView(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::View
}

// cpp: layoutng/internal/layout_object.h:1033-1036,1044-1047
pub extern "Rust" fn DispatchLayoutObjectIsLayoutInline(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::Inline
            | LayoutObjectClass::SvgInline
            | LayoutObjectClass::SvgTSpan
            | LayoutObjectClass::SvgTextPath
            | LayoutObjectClass::InlineListItem
            | LayoutObjectClass::InsideListMarker
    )
}

pub extern "Rust" fn DispatchLayoutObjectIsText(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText
    )
}

pub extern "Rust" fn DispatchLayoutObjectIsQuote(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::Inline
        && unsafe { &*object }.TypeTags().Has(LayoutObjectTypeTags::kQuote)
}

pub extern "Rust" fn DispatchLayoutObjectIsCounter(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::Text && unsafe { (*object.cast::<LayoutText>()).is_counter_ }
}

// The C++ base returns false for these virtual predicates, and none of the
// registered block/box/view classes overrides them. An unregistered derived
// class is rejected by class() until its actual override is connected.
macro_rules! block_false_predicates {
    ($($name:ident),* $(,)?) => {$ (
        pub extern "Rust" fn $name(object: *const LayoutObject) -> bool {
            class(object);
            false
        }
    )*};
}

block_false_predicates!(
    DispatchLayoutObjectIsFrameSet,
    DispatchLayoutObjectIsLayoutCustom,
    DispatchLayoutObjectIsCustomLayoutLoaded,
    DispatchLayoutObjectIsRuby,
    DispatchLayoutObjectIsViewTransitionRoot,
);

fn EmbeddedIdentity(
    object: *const LayoutObject,
) -> Option<crate::internal::layout_input::EmbeddedContentKind> {
    if class(object) != LayoutObjectClass::Replaced {
        return None;
    }
    // LayoutTreeBuilder creates LayoutIFrame for HTMLFrameElementBase /
    // HTMLFencedFrameElement and LayoutEmbeddedObject for HTMLPlugInElement
    // (html_iframe_element.cc, html_plugin_element.cc CreateLayoutObject);
    // the creation-time type tag records the choice.
    use crate::internal::layout_input::EmbeddedContentKind;
    let tags = unsafe { &*object }.TypeTags();
    if tags.Has(LayoutObjectTypeTags::kFrame) {
        Some(EmbeddedContentKind::Frame)
    } else if tags.Has(LayoutObjectTypeTags::kEmbeddedObject) {
        Some(EmbeddedContentKind::Object)
    } else {
        None
    }
}
// Source layout_embedded_content.h:75-78, layout_iframe.h:48-51,
// layout_embedded_object.h:62-65. Preserve the native derived identity just
// as LayoutImage does below, independently of whether a child frame exists.
pub extern "Rust" fn DispatchLayoutObjectIsLayoutEmbeddedContent(
    object: *const LayoutObject,
) -> bool {
    EmbeddedIdentity(object).is_some()
}
pub extern "Rust" fn DispatchLayoutObjectIsLayoutIFrame(object: *const LayoutObject) -> bool {
    EmbeddedIdentity(object) == Some(crate::internal::layout_input::EmbeddedContentKind::Frame)
}
pub extern "Rust" fn DispatchLayoutObjectIsEmbeddedObject(object: *const LayoutObject) -> bool {
    EmbeddedIdentity(object) == Some(crate::internal::layout_input::EmbeddedContentKind::Object)
}

// cpp: core/layout/layout_media.h:76-78
pub extern "Rust" fn DispatchLayoutObjectIsMedia(object: *const LayoutObject) -> bool {
    if class(object) != LayoutObjectClass::Replaced {
        return false;
    }
    // HTMLMediaElement::CreateLayoutObject; generated content binds no node_.
    unsafe { &*object }
        .TypeTags()
        .Has(LayoutObjectTypeTags::kMedia)
}

// cpp: core/layout/layout_video.h:83-85
pub extern "Rust" fn DispatchLayoutObjectIsVideo(object: *const LayoutObject) -> bool {
    if class(object) != LayoutObjectClass::Replaced {
        return false;
    }
    // HTMLVideoElement::CreateLayoutObject.
    unsafe { &*object }
        .TypeTags()
        .Has(LayoutObjectTypeTags::kVideo)
}

// Chromium creates LayoutImage for ordinary HTML images, image-submit
// controls, and ImageContentData's anonymous generated object. Rechrom keeps
// those derived identities on the DOM node while sharing LayoutReplaced's
// Rust representation, so the assembled vtable dispatch must restore the
// LayoutImage overrides instead of inferring image-ness in Paint.
// cpp: core/layout/layout_image.h:135-138,158-161
fn IsLayoutImageIdentity(
    runtime_class: LayoutObjectClass,
    style_generated: bool,
    html_image: bool,
    image_input: bool,
) -> bool {
    runtime_class == LayoutObjectClass::Replaced && (style_generated || html_image || image_input)
}

fn IsLayoutImage(object: *const LayoutObject) -> bool {
    let runtime_class = class(object);
    if runtime_class != LayoutObjectClass::Replaced {
        return false;
    }
    let object = unsafe { &*object };
    // ImageContentData can create a detached LayoutImage without any
    // DOM attachment. Only the image factory can identify that subtype.
    if object.IsAnonymous() {
        return object.TypeTags().Has(LayoutObjectTypeTags::kImageElement);
    }
    // A non-anonymous object the DOM holds no node for is generated content
    // (ImageContentData's LayoutImage).
    if object.DOMNodeHandle().is_none() {
        return IsLayoutImageIdentity(runtime_class, true, false, false);
    }
    // HTMLImageElement / ImageInputType::CreateLayoutObject, recorded on the
    // object at creation.
    let image_element = object.TypeTags().Has(LayoutObjectTypeTags::kImageElement);
    IsLayoutImageIdentity(runtime_class, false, image_element, false)
}

pub extern "Rust" fn DispatchLayoutObjectIsLayoutImage(object: *const LayoutObject) -> bool {
    IsLayoutImage(object)
}

pub extern "Rust" fn DispatchLayoutObjectIsImage(object: *const LayoutObject) -> bool {
    IsLayoutImage(object)
}

#[cfg(test)]
mod layout_image_identity_tests {
    use super::*;

    #[test]
    fn replaced_html_image_has_layout_image_virtual_identity() {
        assert!(IsLayoutImageIdentity(
            LayoutObjectClass::Replaced,
            false,
            true,
            false,
        ));
    }

    #[test]
    fn replaced_image_input_has_layout_image_virtual_identity() {
        assert!(IsLayoutImageIdentity(
            LayoutObjectClass::Replaced,
            false,
            false,
            true,
        ));
    }

    #[test]
    fn generated_replaced_content_has_layout_image_virtual_identity() {
        assert!(IsLayoutImageIdentity(
            LayoutObjectClass::Replaced,
            true,
            false,
            false,
        ));
    }

    #[test]
    fn canvas_and_non_replaced_objects_are_not_layout_images() {
        assert!(!IsLayoutImageIdentity(
            LayoutObjectClass::Replaced,
            false,
            false,
            false,
        ));
        assert!(!IsLayoutImageIdentity(
            LayoutObjectClass::Box,
            true,
            true,
            false,
        ));
    }
}

// cpp: core/layout/layout_html_canvas.h:48-48
pub extern "Rust" fn DispatchLayoutObjectIsCanvas(object: *const LayoutObject) -> bool {
    class(object);
    // HTMLCanvasElement::CreateLayoutObject.
    unsafe { &*object }
        .TypeTags()
        .Has(LayoutObjectTypeTags::kCanvas)
}

// cpp: third_party/blink/renderer/core/layout/layout_object.h:2160-2161
// cpp: third_party/blink/renderer/core/layout/layout_object.cc:4514-4522
// cpp: third_party/blink/renderer/core/layout/layout_view.h:179-183
pub extern "Rust" fn LayoutObjectCanHaveAdditionalCompositingReasonsProvider(
    object: &LayoutObject,
) -> bool {
    if object.IsVideo() {
        return true;
    }
    if class(object) == LayoutObjectClass::View {
        unsafe { &*(object as *const LayoutObject).cast::<LayoutView>() }
            .CanHaveAdditionalCompositingReasons()
    } else {
        object.CanHaveAdditionalCompositingReasonsBase()
    }
}

pub extern "Rust" fn LayoutObjectAdditionalCompositingReasonsProvider(
    object: &LayoutObject,
) -> foundation::CompositingReasons {
    if object.IsVideo() {
        let video = unsafe { &*(object as *const LayoutObject).cast::<LayoutVideo>() };
        return if video.GetDisplayMode() == VideoDisplayMode::Video
            && video.ElementState().has_compositor_layer
        {
            foundation::CompositingReasons::FromReasons(&[foundation::CompositingReason::kVideo])
        } else {
            foundation::CompositingReasons::default()
        };
    }
    if class(object) == LayoutObjectClass::View {
        unsafe { &*(object as *const LayoutObject).cast::<LayoutView>() }
            .AdditionalCompositingReasons()
    } else {
        object.AdditionalCompositingReasonsBase()
    }
}

// cpp: third_party/blink/renderer/core/layout/layout_object.h:3615-3618
// cpp: third_party/blink/renderer/core/layout/layout_text.h:396-398
// cpp: third_party/blink/renderer/core/layout/layout_image.h:149-152
// Not referenced: `LayoutObject::CanBeSelectionLeafInternal` calls the private
// dispatch in `inline/layout_object_editing_queries.rs`. It was an exported
// symbol nobody declared; kept as the source-aligned override set.
#[allow(dead_code)]
pub fn DispatchLayoutObjectCanBeSelectionLeafInternal(object: *const LayoutObject) -> bool {
    match class(object) {
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &*object.cast::<LayoutText>() }.CanBeSelectionLeafInternal()
        }
        _ if IsLayoutImage(object) => true,
        _ => unsafe { &*object }.CanBeSelectionLeafInternalBase(),
    }
}

// cpp: third_party/blink/renderer/core/layout/layout_box.h:214-217
// cpp: third_party/blink/renderer/core/layout/layout_image.h:168-171
pub extern "Rust" fn LayoutBoxBackgroundShouldAlwaysBeClippedProvider(box_: &LayoutBox) -> bool {
    let object = box_ as *const LayoutBox as *const LayoutObject;
    if IsLayoutImage(object) {
        true
    } else {
        box_.BackgroundShouldAlwaysBeClippedBase()
    }
}

pub extern "Rust" fn DispatchLayoutObjectIsLayoutTableCol(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TableColumn
}

pub extern "Rust" fn DispatchLayoutObjectIsTable(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::Table
}

pub extern "Rust" fn DispatchLayoutObjectIsTableCaption(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TableCaption
}

pub extern "Rust" fn DispatchLayoutObjectIsTableCell(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TableCell
}

pub extern "Rust" fn DispatchLayoutObjectIsTableRow(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TableRow
}

pub extern "Rust" fn DispatchLayoutObjectIsTableSection(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TableSection
}

// cpp: layoutng_svg/layout_svg_group.h:26-29
// cpp: layoutng_svg/layout_svg_shape.h:20-21
pub extern "Rust" fn DispatchLayoutObjectIsSVG(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgRoot
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgInline
            | LayoutObjectClass::SvgTSpan
            | LayoutObjectClass::SvgTextPath
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::SvgInlineText
    )
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGContainer(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
    )
}

// core/layout/svg/layout_svg_hidden_container.h and
// layout_svg_resource_container.h: most-derived source SVG resource kinds.
pub extern "Rust" fn DispatchLayoutObjectIsSVGHiddenContainer(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
    )
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGResourceContainer(
    object: *const LayoutObject,
) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
    )
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGShape(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgShape
}

// core/layout/svg/layout_svg_image.h IsSVGImage / IsOfType(kLayoutObjectSVGImage).
pub extern "Rust" fn DispatchLayoutObjectIsSVGImage(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgImage
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGRoot(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgRoot
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGForeignObject(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgForeignObject
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGInline(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::SvgInline | LayoutObjectClass::SvgTSpan | LayoutObjectClass::SvgTextPath
    )
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGText(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgText
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGInlineText(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgInlineText
}

pub extern "Rust" fn DispatchLayoutObjectLocalToSVGParentTransform(
    object: *const LayoutObject,
) -> AffineTransform {
    class(object);
    if matches!(
        class(object),
        LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgRoot
    ) {
        let object = unsafe { &*object };
        if let Some(svg) = object.SvgLayout() {
            return svg.LocalToParentTransform(object);
        }
    }
    unsafe { &*object }.LocalToSVGParentTransformBase()
}

pub extern "Rust" fn DispatchLayoutObjectSetNeedsTextMetricsUpdate(object: *mut LayoutObject) {
    if class(object) == LayoutObjectClass::SvgText {
        unsafe { &*object }
            .ObjectEngines()
            .Svg()
            .SvgTextNeedsMetricsUpdate(unsafe { &mut *object });
    } else {
        unsafe { &mut *object }.SetNeedsTextMetricsUpdateBase();
    }
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGTSpan(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgTSpan
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGTextPath(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::SvgTextPath
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGTransformableContainer(
    object: *const LayoutObject,
) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgForeignObject
    )
}

// cpp: layoutng_flex/layout_flexible_box.h:57-60
pub extern "Rust" fn DispatchLayoutObjectIsFlexibleBox(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::FlexibleBox
}

// LayoutBR shares LayoutText's runtime class in the translated hierarchy.
// Its source node preserves the more specific kind needed by IsBR().
pub extern "Rust" fn DispatchLayoutObjectIsBR(object: *const LayoutObject) -> bool {
    if !matches!(
        class(object),
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText
    ) {
        return false;
    }
    // HTMLBRElement::CreateLayoutObject creates LayoutBR.
    unsafe { &*object }
        .TypeTags()
        .Has(LayoutObjectTypeTags::kBR)
}

// cpp: core/layout/layout_replaced.h:163-166
pub extern "Rust" fn DispatchLayoutObjectIsLayoutReplaced(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::Replaced | LayoutObjectClass::SvgRoot
    )
}

// LayoutReplaced itself inherits LayoutObject's default. The only override
// in the source hierarchy are SVGForeignObject and LayoutVideo.
// cpp: core/layout/layout_object.h:737-740
// cpp: core/layout/svg/layout_svg_foreign_object.h:62-65
pub extern "Rust" fn DispatchLayoutObjectIsReplacedNormalFlowStackingContext(
    object: *const LayoutObject,
    style: &ComputedStyle,
) -> bool {
    if unsafe { &*object }.IsVideo() {
        let video = unsafe { &*object.cast::<LayoutVideo>() };
        return foundation::RuntimeEnabledFeatures::StackingContextIsNotStackedEnabled()
            && style.GetPosition() == style_values::EPosition::kStatic
            && video.ElementState().has_controls;
    }
    match class(object) {
        LayoutObjectClass::SvgForeignObject => {
            unsafe { &*object }.CheckIsNotDestroyed();
            true
        }
        _ => unsafe { &*object }.IsReplacedNormalFlowStackingContextBase(style),
    }
}

// cpp: core/layout/layout_replaced.h:70-73
pub extern "Rust" fn DispatchLayoutObjectCanHaveChildren(object: *const LayoutObject) -> bool {
    if unsafe { &*object }.IsMedia() {
        return true;
    }
    // cpp: layout/mathml/layout_mathml_block.cc LayoutMathMLBlock::CanHaveChildren
    if class(object) == LayoutObjectClass::MathMLBlock
        && unsafe { &*object }
            .GetNode()
            .is_some_and(|node| node.IsMathMLElement() && node.LocalName() == "mspace")
    {
        return false;
    }
    if class(object) == LayoutObjectClass::TableColumn {
        return unsafe { &*object }.StyleRef().Display()
            == style_values::EDisplay::kTableColumnGroup;
    }

    if matches!(
        class(object),
        LayoutObjectClass::Replaced | LayoutObjectClass::SvgShape | LayoutObjectClass::SvgImage
    ) {
        false
    } else {
        unsafe { &*object }.CanHaveChildrenBase()
    }
}

pub extern "Rust" fn DispatchLayoutObjectIsChildAllowed(
    object: *const LayoutObject,
    child: *mut LayoutObject,
    style: &ComputedStyle,
) -> bool {
    if unsafe { &*object }.IsMedia() {
        return unsafe { &*object.cast::<LayoutMedia>() }.IsChildAllowed(unsafe { &*child }, style);
    }
    if class(object) == LayoutObjectClass::MathMLBlock {
        return unsafe { &*child }
            .GetNode()
            .is_some_and(|node| node.IsMathMLElement());
    }
    if class(object) == LayoutObjectClass::TableColumn {
        return unsafe { &*child }.IsLayoutTableCol()
            && style.Display() == style_values::EDisplay::kTableColumn;
    }

    match class(object) {
        LayoutObjectClass::SvgRoot
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::SvgText => unsafe { &*object }
            .ObjectEngines()
            .Svg()
            .SvgIsChildAllowed(unsafe { &*object }, child, style),
        LayoutObjectClass::View => {
            unsafe { &*object.cast::<LayoutView>() }.IsChildAllowed(child, style)
        }
        _ => unsafe { &*object }.IsChildAllowedBase(child, style),
    }
}

// cpp: layoutng_forms/layout_text_control_multi_line.h:18-21
pub extern "Rust" fn DispatchLayoutObjectIsTextArea(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TextControlMultiLine
}

// cpp: layoutng_forms/layout_text_control_single_line.h:18-21
pub extern "Rust" fn DispatchLayoutObjectIsTextField(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TextControlSingleLine
}

// cpp: layoutng_forms/layout_text_control_inner_editor.h:23-26
pub extern "Rust" fn DispatchLayoutObjectIsTextControlInnerEditor(
    object: *const LayoutObject,
) -> bool {
    class(object) == LayoutObjectClass::TextControlInnerEditor
}

// cpp: layoutng_forms/layout_fieldset.h:44-47
pub extern "Rust" fn DispatchLayoutObjectIsFieldset(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::Fieldset
}

// cpp: layoutng_list/layout_list_item.h:50-53
pub extern "Rust" fn DispatchLayoutObjectIsLayoutListItem(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::ListItem
}

// cpp: layoutng_list/layout_inline_list_item.h:32-34
pub extern "Rust" fn DispatchLayoutObjectIsInlineListItem(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::InlineListItem
}

// cpp: layoutng_list/layout_inside_list_marker.h:43-47
pub extern "Rust" fn DispatchLayoutObjectIsLayoutInsideListMarker(
    object: *const LayoutObject,
) -> bool {
    class(object) == LayoutObjectClass::InsideListMarker
}

// cpp: layoutng_list/layout_outside_list_marker.h:39-43
pub extern "Rust" fn DispatchLayoutObjectIsLayoutOutsideListMarker(
    object: *const LayoutObject,
) -> bool {
    class(object) == LayoutObjectClass::OutsideListMarker
}

// The registered block and inline host classes inherit this no-op base
// implementation. The list-item package will supply its override when added.
// cpp: layoutng/internal/layout_block_flow.h:133-133
pub extern "Rust" fn DispatchLayoutBlockFlowWillCollectInlines(flow: *mut LayoutBlockFlow) {
    unsafe { &mut *flow }.WillCollectInlinesBase();
}

pub extern "Rust" fn DispatchLayoutObjectIsLayoutTextCombine(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::TextCombine
}

// cpp: layoutng/internal/layout_box.h:1181-1184
pub extern "Rust" fn DispatchLayoutObjectIsEligibleForPaintOrLayoutContainment(
    object: *const LayoutObject,
) -> bool {
    if class(object).IsTableClass() {
        return matches!(
            class(object),
            LayoutObjectClass::Table
                | LayoutObjectClass::TableCell
                | LayoutObjectClass::TableCaption
        );
    }

    matches!(
        class(object),
        LayoutObjectClass::Box
            | LayoutObjectClass::Block
            | LayoutObjectClass::GridLanes
            | LayoutObjectClass::MathMLBlock
            | LayoutObjectClass::FlexibleBox
            | LayoutObjectClass::Grid
            | LayoutObjectClass::BlockFlow
            | LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::ListItem
            | LayoutObjectClass::OutsideListMarker
            | LayoutObjectClass::TextCombine
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::TextControlInnerEditor
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::Replaced
            | LayoutObjectClass::SvgRoot
            | LayoutObjectClass::View
    )
}

// cpp: layoutng/internal/layout_block_flow.cc:147-151
pub extern "Rust" fn DispatchLayoutObjectIsInitialLetterBox(object: *const LayoutObject) -> bool {
    match class(object) {
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::View => {
            unsafe { &*object.cast::<LayoutBlockFlow>() }.IsInitialLetterBox()
        }
        _ => false,
    }
}

// cpp: layoutng/internal/layout_box.h:624-627
pub extern "Rust" fn DispatchLayoutObjectIsValidColumnSpannerInTree(
    object: *const LayoutObject,
) -> bool {
    if class(object).IsTableClass() {
        return unsafe { &*object.cast::<LayoutBox>() }
            .IsValidColumnSpannerInTreeWithCurrentStyle();
    }
    match class(object) {
        LayoutObjectClass::Box
        | LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::Grid
        | LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::Replaced
        | LayoutObjectClass::SvgRoot
        | LayoutObjectClass::View => {
            unsafe { &*object.cast::<LayoutBox>() }.IsValidColumnSpannerInTreeWithCurrentStyle()
        }
        _ => false,
    }
}

// cpp: layoutng/internal/layout_block.cc:102-135
// cpp: layoutng/internal/layout_block_flow.cc:214-291
// cpp: layoutng/internal/layout_view_layout.cc:59-65
pub extern "Rust" fn DispatchLayoutObjectAddChild(
    object: *mut LayoutObject,
    child: *mut LayoutObject,
    before_child: *mut LayoutObject,
) {
    if unsafe { &*object }.IsMedia() {
        let children = unsafe { &*object.cast::<LayoutMedia>() }.Children();
        unsafe { &mut *children }.InsertChildNode(object, child, before_child, true);
        return;
    }
    if class(object).IsTableClass() {
        unsafe { &*object }.ObjectEngines().Table().AddChild(
            unsafe { &mut *object },
            child,
            before_child,
        );
        return;
    }

    match class(object) {
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &mut *object.cast::<LayoutInline>() }.AddChild(child, before_child)
        }
        LayoutObjectClass::TextControlInnerEditor => {
            unsafe { &*object }
                .ObjectEngines()
                .Forms()
                .InnerEditorAddChild(
                    unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                    child,
                    before_child,
                );
        }
        LayoutObjectClass::Fieldset => {
            unsafe { &*object }
                .ObjectEngines()
                .Fieldset()
                .FieldsetAddChild(
                    unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                    child,
                    before_child,
                );
        }
        LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject => {
            unsafe { &*object }.ObjectEngines().Svg().SvgGroupAddChild(
                unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                child,
                before_child,
            );
        }
        LayoutObjectClass::SvgText => {
            unsafe { &*object }.ObjectEngines().Svg().SvgTextAddChild(
                unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                child,
                before_child,
            );
        }
        LayoutObjectClass::SvgRoot => {
            unsafe { &*object }.ObjectEngines().Svg().SvgRootAddChild(
                unsafe { &mut *object },
                child,
                before_child,
            );
        }
        LayoutObjectClass::View => {
            unsafe { &mut *object.cast::<LayoutView>() }.AddChild(child, before_child)
        }
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine => {
            unsafe { &mut *object.cast::<LayoutBlockFlow>() }.AddChild(child, before_child)
        }
        LayoutObjectClass::Grid => {
            unsafe { &*object }
                .ObjectEngines()
                .Grid()
                .AddChild(object, child, before_child)
        }
        LayoutObjectClass::MathMLBlock => {
            unsafe { &*object }.ObjectEngines().MathML().AddChild(
                unsafe { &mut *object.cast::<LayoutBlock>() },
                child,
                before_child,
            )
        }
        LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::FlexibleBox => {
            unsafe { &mut *object.cast::<LayoutBlock>() }.AddChildBase(child, before_child)
        }
        other => panic!("AddChild is not implemented for {other:?}"),
    }
}

// cpp: layoutng/internal/layout_block.h:180-183
pub extern "Rust" fn DispatchLayoutObjectVirtualChildren(
    object: *const LayoutObject,
) -> *mut LayoutObjectChildList {
    if unsafe { &*object }.IsMedia() {
        return unsafe { &*object.cast::<LayoutMedia>() }.Children();
    }
    if class(object).IsTableClass() {
        return unsafe { &*object }
            .ObjectEngines()
            .Table()
            .VirtualChildren(unsafe { &*object });
    }

    match class(object) {
        LayoutObjectClass::SvgRoot => unsafe { &*object }
            .ObjectEngines()
            .Svg()
            .SvgRootChildren(unsafe { &*object }),
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &*object.cast::<LayoutInline>() }.VirtualChildren()
                as *const LayoutObjectChildList as *mut LayoutObjectChildList
        }
        LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::Grid
        | LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::View => {
            unsafe { &*object.cast::<LayoutBlock>() }.VirtualChildrenBase()
        }
        _ => unsafe { &*object }.VirtualChildrenBase(),
    }
}

// cpp: layoutng/internal/layout_block.h:96-99
// cpp: layoutng/internal/layout_block_flow.h:107-110
// cpp: layoutng/internal/layout_view.h:102-105
pub extern "Rust" fn DispatchLayoutObjectGetName(object: *const LayoutObject) -> &'static str {
    match class(object) {
        LayoutObjectClass::Table => return "LayoutTable",
        LayoutObjectClass::TableCaption => return "LayoutTableCaption",
        LayoutObjectClass::TableCell => return "LayoutTableCell",
        LayoutObjectClass::TableRow => return "LayoutTableRow",
        LayoutObjectClass::TableSection => return "LayoutTableSection",
        LayoutObjectClass::TableColumn => {
            return if unsafe { &*object }.StyleRef().Display()
                == style_values::EDisplay::kTableColumn
            {
                "LayoutTableCol"
            } else {
                "LayoutTableColGroup"
            };
        }
        _ => {}
    }

    match class(object) {
        LayoutObjectClass::View => "LayoutView",
        LayoutObjectClass::BlockFlow => "LayoutBlockFlow",
        LayoutObjectClass::MathMLBlockFlow => "LayoutMathMLBlockFlow",
        LayoutObjectClass::ListItem => "LayoutListItem",
        LayoutObjectClass::InlineListItem => "LayoutInlineListItem",
        LayoutObjectClass::SvgInline => "LayoutSVGInline",
        LayoutObjectClass::SvgTSpan => "LayoutSVGTSpan",
        LayoutObjectClass::SvgTextPath => "LayoutSVGTextPath",
        LayoutObjectClass::SvgText => "LayoutSVGText",
        LayoutObjectClass::SvgInlineText => "LayoutSVGInlineText",
        LayoutObjectClass::Inline if DispatchLayoutObjectIsQuote(object) => "LayoutQuote",
        LayoutObjectClass::Inline => "LayoutInline",
        LayoutObjectClass::Text if DispatchLayoutObjectIsCounter(object) => "LayoutCounter",
        LayoutObjectClass::Text => "LayoutText",
        LayoutObjectClass::InsideListMarker => "LayoutInsideListMarker",
        LayoutObjectClass::OutsideListMarker => "LayoutOutsideListMarker",
        LayoutObjectClass::TextCombine => "LayoutTextCombine",
        LayoutObjectClass::TextControlSingleLine => "LayoutTextControlSingleLine",
        LayoutObjectClass::TextControlMultiLine => "LayoutTextControlMultiLine",
        LayoutObjectClass::TextControlInnerEditor => "LayoutTextControlInnerEditor",
        LayoutObjectClass::SvgGroup => "LayoutSVGGroup",
        LayoutObjectClass::SvgHiddenContainer => "LayoutSVGHiddenContainer",
        LayoutObjectClass::SvgResourceClipper => "LayoutSVGResourceClipper",
        LayoutObjectClass::SvgResourceMasker => "LayoutSVGResourceMasker",
        LayoutObjectClass::SvgResourceLinearGradient => "LayoutSVGResourceLinearGradient",
        LayoutObjectClass::SvgResourceRadialGradient => "LayoutSVGResourceRadialGradient",
        LayoutObjectClass::SvgResourcePattern => "LayoutSVGResourcePattern",
        LayoutObjectClass::SvgResourceFilter => "LayoutSVGResourceFilter",
        LayoutObjectClass::SvgResourceMarker => "LayoutSVGResourceMarker",
        LayoutObjectClass::SvgViewportContainer => "LayoutSVGViewportContainer",
        LayoutObjectClass::SvgForeignObject => "LayoutSVGForeignObject",
        LayoutObjectClass::SvgShape => "LayoutSVGShape",
        LayoutObjectClass::SvgImage => "LayoutSVGImage",
        LayoutObjectClass::SvgRoot => "LayoutSVGRoot",
        LayoutObjectClass::Fieldset => "LayoutFieldset",
        LayoutObjectClass::Replaced if unsafe { &*object }.IsVideo() => "LayoutVideo",
        LayoutObjectClass::Replaced if unsafe { &*object }.IsMedia() => "LayoutMedia",
        LayoutObjectClass::Replaced if IsLayoutImage(object) => "LayoutImage",
        LayoutObjectClass::Replaced => "LayoutInputReplaced",
        LayoutObjectClass::FlexibleBox => "LayoutFlexibleBox",
        LayoutObjectClass::Grid => "LayoutGrid",
        LayoutObjectClass::Block => "LayoutBlock",
        LayoutObjectClass::GridLanes => "LayoutGridLanes",
        LayoutObjectClass::MathMLBlock => "LayoutMathMLBlock",
        other => panic!("GetName is not implemented for {other:?}"),
    }
}

// cpp: layoutng/internal/layout_block_flow.cc:132-135,565-603
pub extern "Rust" fn DispatchLayoutBlockFlowAllowsInlineChildren(
    flow: *const LayoutBlockFlow,
) -> bool {
    assert!(!flow.is_null());
    if class(flow.cast::<LayoutObject>()) == LayoutObjectClass::TextControlInnerEditor {
        return unsafe { &*flow }
            .ObjectEngines()
            .Forms()
            .InnerEditorAllowsInlineChildren(unsafe { &*flow });
    }
    unsafe { &*flow }.AllowsInlineChildrenBase()
}

// cpp: layoutng/internal/layout_block_flow.h:95-95
// cpp: layoutng/internal/layout_block_flow.cc:536-563
pub extern "Rust" fn DispatchLayoutBlockFlowAllowsColumns(flow: *const LayoutBlockFlow) -> bool {
    assert!(!flow.is_null());
    class(flow.cast::<LayoutObject>());
    unsafe { &*flow }.AllowsColumnsBase()
}

pub extern "Rust" fn DispatchLayoutBlockFlowCreatesNewFormattingContext(
    flow: *const LayoutBlockFlow,
) -> bool {
    assert!(!flow.is_null());
    if matches!(
        class(flow.cast::<LayoutObject>()),
        // Blink core/layout/mathml/layout_mathml_block_flow.h:24-40.
        LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
    ) {
        return true;
    }
    unsafe { &*flow }.CreatesNewFormattingContextBase()
}

// cpp: layoutng/internal/layout_block_flow.h:87-90
// cpp: layoutng/internal/layout_view_layout.cc:223-226
pub extern "Rust" fn DispatchLayoutBlockFlowIsFragmentationContextRoot(
    flow: *const LayoutBlockFlow,
) -> bool {
    assert!(!flow.is_null());
    if class(flow.cast::<LayoutObject>()) == LayoutObjectClass::View {
        unsafe { &*flow.cast::<LayoutView>() }.IsFragmentationContextRoot()
    } else {
        unsafe { &*flow }.IsFragmentationContextRootBase()
    }
}

// cpp: layoutng/internal/layout_box.h:773-787
pub extern "Rust" fn LayoutBoxCreatesNewFormattingContextProvider(box_: &LayoutBox) -> bool {
    match class(box_ as *const LayoutBox as *const LayoutObject) {
        LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText => true,
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::View => {
            unsafe { &*(box_ as *const LayoutBox as *const LayoutBlockFlow) }
                .CreatesNewFormattingContextBase()
        }
        _ => box_.CreatesNewFormattingContextBase(),
    }
}

pub extern "Rust" fn LayoutBoxIsFragmentationContextRootProvider(box_: &LayoutBox) -> bool {
    let object = box_ as *const LayoutBox as *const LayoutObject;
    match class(object) {
        LayoutObjectClass::View => {
            unsafe { &*object.cast::<LayoutView>() }.IsFragmentationContextRoot()
        }
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption => {
            unsafe { &*object.cast::<LayoutBlockFlow>() }.IsFragmentationContextRootBase()
        }
        LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText => {
            unsafe { &*object.cast::<LayoutBlockFlow>() }.IsFragmentationContextRootBase()
        }
        _ => box_.IsFragmentationContextRootBase(),
    }
}

// cpp: layoutng/internal/layout_object.h:634-637
// cpp: layoutng/internal/layout_box.h:1195-1198
pub extern "Rust" fn LayoutObjectIsEligibleForSizeContainmentProvider(
    object: &LayoutObject,
) -> bool {
    if class(object).IsTableClass() {
        return class(object) == LayoutObjectClass::TableCaption;
    }

    is_box_class(class(object))
}

// cpp: layoutng/internal/layout_box.h:718-721
// cpp: layoutng/internal/layout_view_layout.cc:184-187
pub extern "Rust" fn LayoutBoxShouldPlaceBlockDirectionScrollbarOnLogicalLeftProvider(
    box_: &LayoutBox,
) -> bool {
    assert!(is_box_class(class(
        box_ as *const LayoutBox as *const LayoutObject
    )));
    box_.ShouldPlaceBlockDirectionScrollbarOnLogicalLeftBase()
}

// cpp: layoutng/internal/layout_box_geometry.cc:244-252
pub extern "Rust" fn LayoutBoxEffectiveRootScrollerViewportSizeProvider(
    box_: &LayoutBox,
) -> PhysicalSize {
    assert!(is_box_class(class(
        box_ as *const LayoutBox as *const LayoutObject
    )));
    unsafe { &*box_.View() }.ViewRect().size
}

// cpp: layoutng/internal/layout_box_model_tree.cc:200-203
// cpp: layoutng/internal/layout_box_geometry.cc:376-387
pub extern "Rust" fn DispatchLayoutBoxModelObjectContainingBlockLogicalWidthForContent(
    owner: *const LayoutBoxModelObject,
) -> LayoutUnit {
    let runtime_class = class(owner.cast::<LayoutObject>());
    if is_box_class(runtime_class) {
        unsafe { &*owner.cast::<LayoutBox>() }.ContainingBlockLogicalWidthForContent()
    } else {
        unsafe { &*owner }.ContainingBlockLogicalWidthForContentBase()
    }
}

// cpp: layoutng/internal/layout_box_model_tree.cc:77-92
pub extern "Rust" fn DispatchLayoutBoxModelObjectMoveChildrenTo(
    owner: *mut LayoutBoxModelObject,
    to: *mut LayoutBoxModelObject,
    start_child: *mut LayoutObject,
    end_child: *mut LayoutObject,
    before_child: *mut LayoutObject,
    full_remove_insert: bool,
) {
    class(owner.cast::<LayoutObject>());
    unsafe { &mut *owner }.MoveChildrenToBase(
        to,
        start_child,
        end_child,
        before_child,
        full_remove_insert,
    );
}

// cpp: layoutng/internal/layout_sticky_constraints.cc:103-106
pub extern "Rust" fn DispatchLayoutBoxModelObjectStickyContainer(
    owner: *const LayoutBoxModelObject,
) -> *mut LayoutBlock {
    if class(owner.cast()).IsTableClass() {
        return unsafe { &*owner }
            .ObjectEngines()
            .Table()
            .StickyContainer(unsafe { &*owner.cast::<LayoutBox>() });
    }

    class(owner.cast::<LayoutObject>());
    unsafe { &*owner }.ContainingBlock()
}

// cpp: layoutng/internal/layout_object_core_services.cc:436-446
// cpp: layoutng/internal/layout_sticky_constraints.cc:137-149
// cpp: layoutng/internal/layout_box_geometry.cc:389-402
pub extern "Rust" fn DispatchLayoutObjectOffsetFromContainerInternal(
    object: *const LayoutObject,
    container: *const LayoutObject,
    mode: MapCoordinatesFlags,
) -> PhysicalOffset {
    let runtime_class = class(object);
    if is_box_class(runtime_class) {
        unsafe { &*object.cast::<LayoutBox>() }.OffsetFromContainerInternal(container, mode)
    } else {
        unsafe { &*object.cast::<LayoutBoxModelObject>() }
            .OffsetFromContainerInternal(container, mode)
    }
}

// cpp: layoutng/internal/layout_object_core_services.cc:280-292
// cpp: layoutng/internal/layout_block.cc:334-338
pub extern "Rust" fn DispatchLayoutObjectRecalcScrollableOverflow(
    object: *mut LayoutObject,
) -> RecalcScrollableOverflowResult {
    let runtime_class = class(object);
    if IsLayoutBlockClass(runtime_class) {
        unsafe { &mut *object.cast::<LayoutBlock>() }.RecalcScrollableOverflow()
    } else {
        unsafe { &mut *object }.RecalcScrollableOverflow()
    }
}

fn IsLayoutBlockClass(runtime_class: LayoutObjectClass) -> bool {
    matches!(
        runtime_class,
        LayoutObjectClass::Table
            | LayoutObjectClass::TableRow
            | LayoutObjectClass::TableSection
            | LayoutObjectClass::Block
            | LayoutObjectClass::GridLanes
            | LayoutObjectClass::MathMLBlock
            | LayoutObjectClass::FlexibleBox
            | LayoutObjectClass::Grid
            | LayoutObjectClass::BlockFlow
            | LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::ListItem
            | LayoutObjectClass::OutsideListMarker
            | LayoutObjectClass::TextCombine
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::TextControlInnerEditor
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::View
    )
}

// Source: core/layout/layout_object.cc:2268-2278,
// core/layout/layout_box_model_object.cc:442-459,
// core/layout/layout_block.cc:629-641, core/layout/layout_text.cc:1486-1495,
// core/layout/layout_replaced.cc:301-319 and
// core/layout/svg/layout_svg_root.cc:215-220.
pub extern "Rust" fn DispatchLayoutObjectRecalcVisualOverflow(object: *mut LayoutObject) {
    let runtime_class = class(object);
    // LayoutSVGRoot derives from LayoutReplaced and its source override begins
    // with LayoutReplaced::RecalcVisualOverflow(). The translated SVG package
    // adds the unclipped SVG contents rect after that same base dispatch.
    if matches!(
        runtime_class,
        LayoutObjectClass::Replaced | LayoutObjectClass::SvgRoot
    ) {
        unsafe { &mut *object.cast::<LayoutReplaced>() }.RecalcVisualOverflow();
        if runtime_class == LayoutObjectClass::SvgRoot {
            unsafe { &mut *object }.UpdateSvg(|svg, root| svg.AddRootVisualOverflow(root));
        }
        return;
    }
    if IsLayoutBlockClass(runtime_class) {
        unsafe { &mut *object.cast::<LayoutBlock>() }.RecalcVisualOverflow();
        return;
    }
    if matches!(
        runtime_class,
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText
    ) {
        #[cfg(debug_assertions)]
        unsafe { &mut *object.cast::<LayoutText>() }.RecalcVisualOverflow();
        #[cfg(not(debug_assertions))]
        unsafe { &mut *object }.RecalcVisualOverflowBase();
        return;
    }
    unsafe { &mut *object.cast::<LayoutBoxModelObject>() }.RecalcVisualOverflow();
}

// cpp: core/layout/layout_box_model_object.h:173-173,
// core/layout/layout_box.h:326-326 and core/layout/layout_inline.h:155-155.
pub extern "Rust" fn DispatchLayoutBoxModelObjectVisualOverflowRect(
    object: &LayoutBoxModelObject,
) -> PhysicalRect {
    let layout_object = object as *const LayoutBoxModelObject as *const LayoutObject;
    match class(layout_object) {
        LayoutObjectClass::Inline
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &*layout_object.cast::<LayoutInline>() }.VisualOverflowRect()
        }
        LayoutObjectClass::Box
        | LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::Grid
        | LayoutObjectClass::Table
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableColumn
        | LayoutObjectClass::TableRow
        | LayoutObjectClass::TableSection
        | LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::SvgRoot
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::Replaced
        | LayoutObjectClass::View => {
            unsafe { &*layout_object.cast::<LayoutBox>() }.VisualOverflowRect()
        }
        runtime_class => {
            panic!("VisualOverflowRect is not a LayoutBoxModelObject virtual for {runtime_class:?}")
        }
    }
}

// cpp: third_party/blink/renderer/core/layout/layout_box_model_object.cc:522-543
pub extern "Rust" fn LayoutBoxModelObjectVisualOverflowRectIncludingFilters(
    object: &LayoutBoxModelObject,
) -> PhysicalRect {
    if object.IsSVGRoot() {
        return object
            .RequireSvgLayout()
            .RootVisualOverflowIncludingFilters(object);
    }
    LayoutBoxModelObjectApplyFiltersToRect(object, &object.VisualOverflowRect())
}

// cpp: third_party/blink/renderer/core/layout/layout_box_model_object.cc:526-543
pub extern "Rust" fn LayoutBoxModelObjectApplyFiltersToRect(
    object: &LayoutBoxModelObject,
    rect: &PhysicalRect,
) -> PhysicalRect {
    if !object.HasReflection() && !object.StyleRef().HasFilter() {
        return *rect;
    }

    let layer = object.Layer();
    if !layer.is_null() {
        return unsafe { &*layer }.MapRectForFilter(rect);
    }

    debug_assert!(object.IsSVGChild());
    PhysicalRect::EnclosingRect(&object.StyleRef().Filter().MapRect(&gfx::RectF::from(*rect)))
}

// cpp: core/layout/layout_object.h:2812-2816. The concrete methods retain
// their source-package implementations; this is only the C++ vtable edge.
pub extern "Rust" fn DispatchLayoutObjectAddOutlineRects(
    object: &LayoutObject,
    collector: &mut dyn OutlineRectCollector,
    info: *mut LayoutOutlineInfo,
    additional_offset: &PhysicalOffset,
    outline_type: OutlineType,
) {
    match object.RuntimeClass() {
        LayoutObjectClass::Inline
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &*(object as *const LayoutObject as *const LayoutInline) }.AddOutlineRects(
                collector,
                info,
                additional_offset,
                outline_type,
            )
        }
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::View => {
            unsafe { &*(object as *const LayoutObject as *const LayoutBlockFlow) }.AddOutlineRects(
                collector,
                info,
                additional_offset,
                outline_type,
            )
        }
        LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::Grid
        | LayoutObjectClass::Table => {
            unsafe { &*(object as *const LayoutObject as *const LayoutBlock) }.AddOutlineRects(
                collector,
                info,
                additional_offset,
                outline_type,
            )
        }
        LayoutObjectClass::Box
        | LayoutObjectClass::TableColumn
        | LayoutObjectClass::TableRow
        | LayoutObjectClass::TableSection
        | LayoutObjectClass::SvgRoot
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::Replaced => {
            unsafe { &*(object as *const LayoutObject as *const LayoutBox) }.AddOutlineRects(
                collector,
                info,
                additional_offset,
                outline_type,
            )
        }
        _ => object.AddOutlineRectsBase(collector, info, additional_offset, outline_type),
    }
}

// cpp: layoutng/internal/layout_object.h:2854-2857
pub extern "Rust" fn DispatchLayoutObjectUpdateAnonymousChildStyle(
    object: *const LayoutObject,
    child: *const LayoutObject,
    builder: &mut ComputedStyleBuilder,
) {
    if class(object) == LayoutObjectClass::Fieldset {
        unsafe { &*object }
            .ObjectEngines()
            .Fieldset()
            .FieldsetUpdateAnonymousChildStyle(
                unsafe { &*object.cast::<LayoutBlockFlow>() },
                child,
                builder,
            );
        return;
    }
    unsafe { &*object }.UpdateAnonymousChildStyleBase(child, builder)
}

// cpp: layoutng_forms/layout_fieldset.h:48-48
// cpp: layoutng_forms/layout_fieldset.cc:68-114
pub extern "Rust" fn DispatchLayoutObjectInsertedIntoTree(object: *mut LayoutObject) {
    if class(object).IsTableClass() {
        unsafe { &*object }
            .ObjectEngines()
            .Table()
            .InsertedIntoTree(unsafe { &mut *object });
        return;
    }

    if class(object) == LayoutObjectClass::SvgText {
        unsafe { &*object }
            .ObjectEngines()
            .Svg()
            .SvgTextInsertedIntoTree(unsafe { &mut *object.cast::<LayoutBlockFlow>() });
    } else if class(object) == LayoutObjectClass::Fieldset {
        unsafe { &*object }
            .ObjectEngines()
            .Fieldset()
            .FieldsetInsertedIntoTree(unsafe { &mut *object.cast::<LayoutBlockFlow>() });
    } else {
        unsafe { &mut *object }.InsertedIntoTreeBase();
        // core/layout/list/layout_list_item.cc:28-32 and
        // core/layout/list/layout_inline_list_item.cc:33-41.
        if matches!(class(object), LayoutObjectClass::ListItem | LayoutObjectClass::InlineListItem) {
            let item = unsafe { &*object };
            let list = item.ListLayout();
            list.ItemInsertedOrRemoved(item);
            // HTMLLIElement::AttachLayoutTree parses an explicit value on
            // attachment, including when display:none becomes visible.
            // core/html/html_li_element.cc:128-148.
            if let Some(node) = item.GetNode().filter(|n| n.ExplicitListItemValue().is_some()) {
                list.UpdateFromElement(node);
            }
        }
    }
}

pub extern "Rust" fn DispatchLayoutObjectWillBeRemovedFromTree(object: *mut LayoutObject) {
    if class(object).IsTableClass() {
        unsafe { &*object }
            .ObjectEngines()
            .Table()
            .WillBeRemovedFromTree(unsafe { &mut *object });
        return;
    }

    if class(object) == LayoutObjectClass::SvgText {
        unsafe { &*object }
            .ObjectEngines()
            .Svg()
            .SvgTextWillBeRemovedFromTree(unsafe { &mut *object.cast::<LayoutBlockFlow>() });
    } else {
        unsafe { &mut *object }.WillBeRemovedFromTreeBase();
        // core/layout/list/layout_list_item.cc:34-38 and
        // core/layout/list/layout_inline_list_item.cc:33-41.
        if matches!(class(object), LayoutObjectClass::ListItem | LayoutObjectClass::InlineListItem) {
            let item = unsafe { &*object };
            item.ListLayout().ItemInsertedOrRemoved(item);
        }
    }
}

// cpp: layoutng_forms/layout_fieldset.h:30-35
pub extern "Rust" fn LayoutBoxContentLayoutBoxProvider(box_: &mut LayoutBox) -> *mut LayoutBox {
    if class(box_ as *mut LayoutBox as *mut LayoutObject) == LayoutObjectClass::Fieldset {
        box_.ObjectEngines().Fieldset().FieldsetContentLayoutBox(unsafe {
            &*(box_ as *const LayoutBox as *const LayoutBlockFlow)
        })
    } else {
        box_.ContentLayoutBoxBase()
    }
}

// cpp: layoutng_forms/layout_fieldset.h:65-67
// cpp: layoutng_forms/layout_fieldset.cc:214-226
pub extern "Rust" fn LayoutBoxScrollWidthProvider(box_: &LayoutBox) -> LayoutUnit {
    if class(box_ as *const LayoutBox as *const LayoutObject) == LayoutObjectClass::Fieldset {
        box_.ObjectEngines()
            .Fieldset()
            .FieldsetScrollWidth(unsafe { &*(box_ as *const LayoutBox as *const LayoutBlockFlow) })
    } else {
        box_.ScrollWidthBase()
    }
}

pub extern "Rust" fn LayoutBoxScrollHeightProvider(box_: &LayoutBox) -> LayoutUnit {
    if class(box_ as *const LayoutBox as *const LayoutObject) == LayoutObjectClass::Fieldset {
        box_.ObjectEngines()
            .Fieldset()
            .FieldsetScrollHeight(unsafe { &*(box_ as *const LayoutBox as *const LayoutBlockFlow) })
    } else {
        box_.ScrollHeightBase()
    }
}

// cpp: layoutng/internal/layout_object_core_services.cc:190-203
// cpp: layoutng/internal/layout_box_lifecycle.cc:52-99
// cpp: layoutng/internal/layout_block.cc:340-379
// cpp: layoutng/internal/layout_block_flow.cc:605-624
// cpp: layoutng/internal/layout_view_layout.cc:214-221
pub extern "Rust" fn DispatchLayoutObjectStyleWillChange(
    object: *mut LayoutObject,
    difference: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    context: &mut StyleChangeContext,
) {
    let runtime_class = class(object);
    if matches!(
        runtime_class,
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText
    ) {
        #[cfg(feature = "translation_in_progress")]
        {
            unsafe { &*object.cast::<LayoutText>() }
                .StyleWillChange(difference, old_style, new_style, context);
            return;
        }
        #[cfg(not(feature = "translation_in_progress"))]
        panic!("text style dispatch requires the inline assembly");
    } else if is_box_class(runtime_class) {
        unsafe { &mut *object.cast::<LayoutBox>() }
            .StyleWillChange(difference, old_style, new_style, context);
    } else {
        unsafe { &mut *object.cast::<LayoutBoxModelObject>() }
            .StyleWillChange(difference, old_style, new_style, context);
    }
}

pub extern "Rust" fn DispatchLayoutObjectStyleDidChange(
    object: *mut LayoutObject,
    difference: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    context: &StyleChangeContext,
) {
    match class(object) {
        LayoutObjectClass::ListItem | LayoutObjectClass::InlineListItem => {
            unsafe { &*object }.ListLayout().StyleDidChange(
                unsafe { &mut *object },
                difference,
                old_style,
                new_style,
                context,
            )
        }
        LayoutObjectClass::Grid => unsafe { &*object }
            .ObjectEngines()
            .Grid()
            .StyleDidChange(object, difference, old_style, new_style, context),
        LayoutObjectClass::Table
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableColumn
        | LayoutObjectClass::TableRow
        | LayoutObjectClass::TableSection => {
            unsafe { &*object }.ObjectEngines().Table().StyleDidChange(
                unsafe { &mut *object },
                difference,
                old_style,
                new_style,
                context,
            )
        }

        LayoutObjectClass::TextControlInnerEditor => {
            unsafe { &*object }
                .ObjectEngines()
                .Forms()
                .InnerEditorStyleDidChange(
                    unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                    difference,
                    old_style,
                    new_style,
                    context,
                );
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &mut *object.cast::<LayoutText>() }
                .StyleDidChange(difference, old_style, new_style, context)
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &mut *object.cast::<LayoutInline>() }
                .StyleDidChange(difference, old_style, new_style, context);
            // core/layout/layout_quote.cc:80-90. Style changes can replace
            // the quote pairs even when the nesting depth stays the same.
            if DispatchLayoutObjectIsQuote(object) {
                unsafe { &mut *object.cast::<crate::layout_quote::LayoutQuote>() }.UpdateText();
            }
        }
        #[cfg(not(feature = "translation_in_progress"))]
        LayoutObjectClass::Text
        | LayoutObjectClass::SvgInlineText
        | LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InsideListMarker => {
            panic!("inline style dispatch requires the inline assembly")
        }
        LayoutObjectClass::View => unsafe { &mut *object.cast::<LayoutView>() }.StyleDidChange(
            difference,
            unsafe { old_style.as_ref() },
            new_style,
            context,
        ),
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::Fieldset => unsafe { &mut *object.cast::<LayoutBlockFlow>() }
            .StyleDidChange(difference, old_style, new_style, context),
        LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper => {
            unsafe { &*object }
                .ObjectEngines()
                .Svg()
                .SvgContainerStyleDidChange(
                    unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                    difference,
                    old_style,
                    new_style,
                    context,
                );
        }
        LayoutObjectClass::SvgShape => {
            unsafe { &*object }
                .ObjectEngines()
                .Svg()
                .SvgShapeStyleDidChange(
                    unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                    difference,
                    old_style,
                    new_style,
                    context,
                );
        }
        LayoutObjectClass::SvgImage => {
            unsafe { &*object }
                .ObjectEngines()
                .Svg()
                .SvgImageStyleDidChange(
                    unsafe { &mut *object.cast::<LayoutBlockFlow>() },
                    difference,
                    old_style,
                    new_style,
                    context,
                );
        }
        LayoutObjectClass::SvgForeignObject | LayoutObjectClass::SvgText => {
            unsafe { &mut *object.cast::<LayoutBlockFlow>() }
                .StyleDidChange(difference, old_style, new_style, context)
        }
        LayoutObjectClass::MathMLBlock => {
            let block = unsafe { &mut *object.cast::<LayoutBlock>() };
            block.StyleDidChange(difference, old_style, new_style, context);
            if unsafe { old_style.as_ref() }
                .is_some_and(|old| old.MathStyle() != new_style.MathStyle())
                && block
                    .ObjectEngines()
                    .MathML()
                    .NeedsLayoutOnMathStyleChange(block)
            {
                block.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                    &raw const crate::internal::layout_invalidation_reason::kAttributeChanged,
                );
            }
        }
        LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::FlexibleBox => unsafe { &mut *object.cast::<LayoutBlock>() }
            .StyleDidChange(difference, old_style, new_style, context),
        LayoutObjectClass::Replaced if unsafe { &*object }.IsVideo() => {
            crate::internal::layout_replaced::layout_video::StyleDidChange(
                unsafe { &mut *object.cast::<LayoutVideo>() },
                difference,
                old_style,
                new_style,
                context,
            )
        }
        LayoutObjectClass::Replaced if IsLayoutImage(object) || unsafe { &*object }.IsMedia() => {
            unsafe { &mut *object.cast::<LayoutInputReplaced>() }
                .StyleDidChange(difference, old_style, new_style, context)
        }
        LayoutObjectClass::Replaced | LayoutObjectClass::SvgRoot => {
            unsafe { &mut *object.cast::<LayoutReplaced>() }
                .StyleDidChange(difference, old_style, new_style, context)
        }
        LayoutObjectClass::Box => unsafe { &mut *object.cast::<LayoutBox>() }
            .StyleDidChange(difference, old_style, new_style, context),
        LayoutObjectClass::BoxModelObject => unsafe { &mut *object.cast::<LayoutBoxModelObject>() }
            .StyleDidChange(difference, old_style, new_style, context),
        LayoutObjectClass::Base => unreachable!(),
    }
}

// cpp: layoutng/internal/layout_object_core_services.cc:224-230
// cpp: layoutng/internal/layout_box_model_lifecycle.cc:39-43
// cpp: layoutng/internal/layout_box_lifecycle.cc:33-38
// cpp: layoutng/internal/layout_block.cc:63-67
// cpp: layoutng/internal/layout_view_layout.cc:194-202
pub extern "Rust" fn DispatchLayoutObjectWillBeDestroyed(object: *mut LayoutObject) {
    match class(object) {
        LayoutObjectClass::Grid => unsafe { &mut *object.cast::<LayoutBlock>() }.WillBeDestroyed(),
        LayoutObjectClass::Table
        | LayoutObjectClass::TableRow
        | LayoutObjectClass::TableSection => {
            unsafe { &mut *object.cast::<LayoutBlock>() }.WillBeDestroyed()
        }
        LayoutObjectClass::TableColumn => {
            unsafe { &mut *object.cast::<LayoutBox>() }.WillBeDestroyed()
        }

        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            // LayoutTextFragment::WillBeDestroyed (layout_text_fragment.cc:84-94)
            // clears its link to the pseudo-element before base destruction.
            let text = unsafe { &mut *object.cast::<LayoutText>() };
            if text.is_counter_ {
                unsafe { &mut *object.cast::<crate::layout_counter::LayoutCounter>() }
                    .WillBeDestroyed();
            } else if text.IsTextFragment() {
                unsafe { &mut *object.cast::<crate::layout_text_fragment::LayoutTextFragment>() }
                    .WillBeDestroyed();
            } else {
                text.WillBeDestroyed();
            }
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &mut *object.cast::<LayoutInline>() }.WillBeDestroyed()
        }
        #[cfg(not(feature = "translation_in_progress"))]
        LayoutObjectClass::Text
        | LayoutObjectClass::SvgInlineText
        | LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            panic!("inline destruction requires the inline assembly")
        }
        LayoutObjectClass::View => unsafe { &mut *object.cast::<LayoutView>() }.WillBeDestroyed(),
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox => {
            unsafe { &mut *object.cast::<LayoutBlock>() }.WillBeDestroyed()
        }
        LayoutObjectClass::Box | LayoutObjectClass::Replaced | LayoutObjectClass::SvgRoot => {
            unsafe { &mut *object.cast::<LayoutBox>() }.WillBeDestroyed()
        }
        LayoutObjectClass::BoxModelObject => {
            unsafe { &mut *object.cast::<LayoutBoxModelObject>() }.WillBeDestroyed()
        }
        LayoutObjectClass::Base => unreachable!(),
    }
}

// cpp: layoutng/internal/layout_object.h:3398-3402
pub extern "Rust" fn DispatchLayoutObjectAnonymousHasStylePropagationOverride(
    object: *mut LayoutObject,
) -> bool {
    class(object);
    false
}

// cpp: layoutng/internal/layout_object_core_services.cc:150-162
// cpp: layoutng/internal/layout_block_flow.cc:293-348
pub extern "Rust" fn DispatchLayoutObjectRemoveChild(
    object: *mut LayoutObject,
    old_child: *mut LayoutObject,
) {
    if unsafe { &*object }.IsMedia() {
        let children = unsafe { &*object.cast::<LayoutMedia>() }.Children();
        unsafe { &mut *children }.RemoveChildNode(object, old_child, true);
        return;
    }
    if class(object).IsTableClass() {
        unsafe { &*object }
            .ObjectEngines()
            .Table()
            .RemoveChild(unsafe { &mut *object }, old_child);
        return;
    }

    match class(object) {
        LayoutObjectClass::Grid => unsafe { &*object }
            .ObjectEngines()
            .Grid()
            .RemoveChild(object, old_child),
        LayoutObjectClass::SvgRoot => {
            unsafe { &*object }
                .ObjectEngines()
                .Svg()
                .SvgRootRemoveChild(unsafe { &mut *object }, old_child);
        }
        LayoutObjectClass::SvgText => {
            unsafe { &*object }
                .ObjectEngines()
                .Svg()
                .SvgTextRemoveChild(unsafe { &mut *object.cast::<LayoutBlockFlow>() }, old_child);
        }
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::View => {
            unsafe { &mut *object.cast::<LayoutBlockFlow>() }.RemoveChildBase(old_child)
        }
        _ => unsafe { &mut *object }.RemoveChildBase(old_child),
    }
}

// cpp: layoutng/internal/layout_box_model_object.h:350-353
// cpp: layoutng/internal/layout_block_flow.cc:350-358
pub extern "Rust" fn DispatchLayoutBoxModelObjectCanMergeWith(
    owner: *const LayoutBoxModelObject,
    other: &LayoutBoxModelObject,
) -> bool {
    match class(owner.cast()) {
        LayoutObjectClass::Table => return other.IsTable(),
        LayoutObjectClass::TableCell => return other.IsTableCell(),
        LayoutObjectClass::TableRow => return other.IsTableRow(),
        LayoutObjectClass::TableSection => return other.IsTableSection(),
        _ => {}
    }

    match class(owner.cast::<LayoutObject>()) {
        LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::View => {
            unsafe { &*owner.cast::<LayoutBlockFlow>() }.CanMergeWithBase(other)
        }
        _ => unsafe { &*owner }.CanMergeWithBase(other),
    }
}

// cpp: layoutng/internal/layout_block.cc:254-258
pub extern "Rust" fn LayoutBoxCreateAnonymousBoxWithSameTypeAsProvider(
    box_: &LayoutBox,
    parent: *const LayoutObject,
) -> *mut LayoutBox {
    if class(box_ as *const LayoutBox as *const LayoutObject).IsTableClass() {
        return box_.ObjectEngines().Table().CreateAnonymous(box_, parent);
    }

    match class(box_ as *const LayoutBox as *const LayoutObject) {
        LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::Grid
        | LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::View => unsafe { &*(box_ as *const LayoutBox as *const LayoutBlock) }
            .CreateAnonymousBoxWithSameTypeAs(parent),
        _ => box_.CreateAnonymousBoxWithSameTypeAsBase(parent),
    }
}

// cpp: layoutng/internal/layout_box.h:909-921
pub extern "Rust" fn InvalidateLayoutResultCacheAfterMeasureProvider(box_: &LayoutBox) {
    if class(box_ as *const LayoutBox as *const LayoutObject).IsTableClass() {
        box_.ObjectEngines().Table().InvalidateAfterMeasure(box_);
        return;
    }

    assert!(is_box_class(class(
        box_ as *const LayoutBox as *const LayoutObject
    )));
    box_.InvalidateLayoutResultCacheAfterMeasureBase()
}

pub extern "Rust" fn LayoutBoxIntrinsicLogicalWidthsBorderSizesProvider(
    box_: &LayoutBox,
) -> *const BoxStrut {
    if class(box_ as *const LayoutBox as *const LayoutObject).IsTableClass() {
        return box_.ObjectEngines().Table().IntrinsicBorders(box_);
    }

    assert!(is_box_class(class(
        box_ as *const LayoutBox as *const LayoutObject
    )));
    box_.IntrinsicLogicalWidthsBorderSizesBase()
}

pub extern "Rust" fn LayoutBoxSetIntrinsicLogicalWidthsBorderSizesProvider(
    box_: &mut LayoutBox,
    borders: &BoxStrut,
) {
    if class(box_ as *mut LayoutBox as *mut LayoutObject).IsTableClass() {
        let table = unsafe { box_.FactorySet().as_ref() }
            .expect("resident table cell")
            .Table();
        table.SetIntrinsicBorders(box_, borders);
        return;
    }

    assert!(is_box_class(class(
        box_ as *mut LayoutBox as *mut LayoutObject
    )));
    box_.SetIntrinsicLogicalWidthsBorderSizesBase(borders)
}

// cpp: layoutng/internal/layout_box_model_object.h:192-203
pub extern "Rust" fn DispatchLayoutBoxModelObjectPaddingOutsets(
    owner: *const LayoutBoxModelObject,
) -> PhysicalBoxStrut {
    if class(owner.cast()).IsTableClass() {
        return unsafe { &*owner }
            .ObjectEngines()
            .Table()
            .PaddingOutsets(unsafe { &*owner.cast::<LayoutBox>() });
    }

    class(owner.cast::<LayoutObject>());
    unsafe { &*owner }.PaddingOutsetsBase()
}

pub extern "Rust" fn DispatchLayoutBoxModelObjectBorderOutsets(
    owner: *const LayoutBoxModelObject,
) -> PhysicalBoxStrut {
    if class(owner.cast()).IsTableClass() {
        return unsafe { &*owner }
            .ObjectEngines()
            .Table()
            .BorderOutsets(unsafe { &*owner.cast::<LayoutBox>() });
    }

    class(owner.cast::<LayoutObject>());
    unsafe { &*owner }.BorderOutsetsBase()
}

fn is_box_class(class: LayoutObjectClass) -> bool {
    if class.IsTableClass() {
        return true;
    }

    matches!(
        class,
        LayoutObjectClass::Box
            | LayoutObjectClass::Block
            | LayoutObjectClass::GridLanes
            | LayoutObjectClass::MathMLBlock
            | LayoutObjectClass::FlexibleBox
            | LayoutObjectClass::Grid
            | LayoutObjectClass::BlockFlow
            | LayoutObjectClass::MathMLBlockFlow
            | LayoutObjectClass::ListItem
            | LayoutObjectClass::OutsideListMarker
            | LayoutObjectClass::TextCombine
            | LayoutObjectClass::TextControlSingleLine
            | LayoutObjectClass::TextControlMultiLine
            | LayoutObjectClass::TextControlInnerEditor
            | LayoutObjectClass::Fieldset
            | LayoutObjectClass::TableCell
            | LayoutObjectClass::TableCaption
            | LayoutObjectClass::SvgGroup
            | LayoutObjectClass::SvgViewportContainer
            | LayoutObjectClass::SvgHiddenContainer
            | LayoutObjectClass::SvgResourceMasker
            | LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient
            | LayoutObjectClass::SvgResourcePattern
            | LayoutObjectClass::SvgResourceFilter
            | LayoutObjectClass::SvgResourceMarker
            | LayoutObjectClass::SvgResourceClipper
            | LayoutObjectClass::SvgForeignObject
            | LayoutObjectClass::SvgShape
            | LayoutObjectClass::SvgImage
            | LayoutObjectClass::SvgText
            | LayoutObjectClass::Replaced
            | LayoutObjectClass::SvgRoot
            | LayoutObjectClass::View
    )
}

// cpp: layoutng/internal/layout_box_model_lifecycle.cc:63
// cpp: layoutng/internal/layout_box.h:1220
// cpp: layoutng/internal/layout_view.h:355
pub extern "Rust" fn DispatchLayoutBoxModelUpdateFromStyle(object: *mut LayoutBoxModelObject) {
    match class(object.cast::<LayoutObject>()) {
        LayoutObjectClass::Grid => unsafe { &mut *object.cast::<LayoutBox>() }.UpdateFromStyle(),
        LayoutObjectClass::Table
        | LayoutObjectClass::TableCaption
        | LayoutObjectClass::TableCell
        | LayoutObjectClass::TableColumn
        | LayoutObjectClass::TableRow
        | LayoutObjectClass::TableSection => {
            unsafe { &mut *object.cast::<LayoutBox>() }.UpdateFromStyle()
        }

        LayoutObjectClass::View => unsafe { &mut *object.cast::<LayoutView>() }.UpdateFromStyle(),
        LayoutObjectClass::Box
        | LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::Fieldset => {
            unsafe { &mut *object.cast::<LayoutBox>() }.UpdateFromStyle()
        }
        LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText => {
            unsafe { &mut *object.cast::<LayoutBox>() }.UpdateFromStyle()
        }
        LayoutObjectClass::Replaced | LayoutObjectClass::SvgRoot => {
            unsafe { &mut *object.cast::<LayoutBox>() }.UpdateFromStyle()
        }
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker
        | LayoutObjectClass::BoxModelObject => unsafe { &mut *object }.UpdateFromStyle(),
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText | LayoutObjectClass::Base => {
            unreachable!()
        }
    }
}

// cpp: layoutng/internal/layout_box_fragment_data.cc:133-155
pub extern "Rust" fn DispatchLayoutObjectHasInlineFragments(object: *const LayoutObject) -> bool {
    match class(object) {
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &*object.cast::<LayoutText>() }.HasInlineFragments()
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &*object.cast::<LayoutInline>() }.HasInlineFragments()
        }
        class if is_box_class(class) => {
            unsafe { &*object.cast::<LayoutBox>() }.HasInlineFragments()
        }
        _ => unsafe { &*object }.HasInlineFragmentsBase(),
    }
}

pub extern "Rust" fn DispatchLayoutObjectFirstInlineFragmentItemIndex(
    object: *const LayoutObject,
) -> usize {
    match class(object) {
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &*object.cast::<LayoutText>() }.FirstInlineFragmentItemIndex()
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &*object.cast::<LayoutInline>() }.FirstInlineFragmentItemIndex()
        }
        class if is_box_class(class) => {
            unsafe { &*object.cast::<LayoutBox>() }.FirstInlineFragmentItemIndex()
        }
        _ => unsafe { &*object }.FirstInlineFragmentItemIndexBase(),
    }
}

pub extern "Rust" fn DispatchLayoutObjectClearFirstInlineFragmentItemIndex(
    object: *mut LayoutObject,
) {
    match class(object) {
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &mut *object.cast::<LayoutText>() }.ClearFirstInlineFragmentItemIndex()
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &mut *object.cast::<LayoutInline>() }.ClearFirstInlineFragmentItemIndex()
        }
        class if is_box_class(class) => {
            unsafe { &mut *object.cast::<LayoutBox>() }.ClearFirstInlineFragmentItemIndex()
        }
        _ => unsafe { &mut *object }.ClearFirstInlineFragmentItemIndexBase(),
    }
}

pub extern "Rust" fn DispatchLayoutObjectSetFirstInlineFragmentItemIndex(
    object: *mut LayoutObject,
    index: usize,
) {
    match class(object) {
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &mut *object.cast::<LayoutText>() }.SetFirstInlineFragmentItemIndex(index)
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &mut *object.cast::<LayoutInline>() }.SetFirstInlineFragmentItemIndex(index)
        }
        class if is_box_class(class) => {
            unsafe { &mut *object.cast::<LayoutBox>() }.SetFirstInlineFragmentItemIndex(index)
        }
        _ => unsafe { &mut *object }.SetFirstInlineFragmentItemIndexBase(index),
    }
}

pub extern "Rust" fn DispatchLayoutObjectInlineFormattingContextWillChange(
    object: *mut LayoutObject,
    new_value: bool,
) {
    match class(object) {
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &mut *object.cast::<LayoutText>() }
                .InLayoutNGInlineFormattingContextWillChange(new_value)
        }
        #[cfg(feature = "translation_in_progress")]
        LayoutObjectClass::Inline
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => unsafe { &mut *object.cast::<LayoutInline>() }
            .InLayoutNGInlineFormattingContextWillChange(new_value),
        class if is_box_class(class) => unsafe { &mut *object.cast::<LayoutBox>() }
            .InLayoutNGInlineFormattingContextWillChange(new_value),
        _ => unsafe { &mut *object }.InLayoutNGInlineFormattingContextWillChangeBase(new_value),
    }
}

// cpp: layoutng/internal/layout_block.cc:63-67
pub extern "Rust" fn DispatchLayoutObjectRespectsCSSOverflow(object: &LayoutObject) -> bool {
    if matches!(
        class(object),
        LayoutObjectClass::TableRow | LayoutObjectClass::TableSection
    ) {
        return false;
    }
    if matches!(
        class(object),
        LayoutObjectClass::Table | LayoutObjectClass::TableCell | LayoutObjectClass::TableCaption
    ) {
        return unsafe { &*(object as *const LayoutObject).cast::<LayoutBlock>() }
            .RespectsCSSOverflow();
    }
    if class(object) == LayoutObjectClass::TableColumn {
        return object.RespectsCSSOverflowBase();
    }

    match class(object) {
        LayoutObjectClass::Fieldset => false,
        LayoutObjectClass::Replaced | LayoutObjectClass::SvgRoot => {
            unsafe { &*(object as *const LayoutObject as *const LayoutReplaced) }
                .RespectsCSSOverflow()
        }
        LayoutObjectClass::Block
        | LayoutObjectClass::GridLanes
        | LayoutObjectClass::MathMLBlock
        | LayoutObjectClass::FlexibleBox
        | LayoutObjectClass::Grid
        | LayoutObjectClass::BlockFlow
        | LayoutObjectClass::MathMLBlockFlow
        | LayoutObjectClass::ListItem
        | LayoutObjectClass::OutsideListMarker
        | LayoutObjectClass::TextCombine
        | LayoutObjectClass::TextControlSingleLine
        | LayoutObjectClass::TextControlMultiLine
        | LayoutObjectClass::TextControlInnerEditor
        | LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgForeignObject
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::View => {
            unsafe { &*(object as *const LayoutObject as *const LayoutBlock) }.RespectsCSSOverflow()
        }
        LayoutObjectClass::Box => object.RespectsCSSOverflowBase(),
        other => panic!("RespectsCSSOverflow is not registered for {other:?}"),
    }
}

pub extern "Rust" fn LayoutBoxStitchedSizeProvider(box_: &LayoutBox) -> PhysicalSize {
    if box_.RuntimeClass().IsTableClass() {
        box_.ObjectEngines().Table().StitchedSize(box_)
    } else {
        box_.StitchedSizeBase()
    }
}
pub extern "Rust" fn LayoutBoxPhysicalLocationProvider(box_: &LayoutBox) -> PhysicalOffset {
    if box_.IsSVGForeignObject() {
        return box_.RequireSvgLayout().ForeignObjectLocation(box_);
    }
    if box_.RuntimeClass().IsTableClass() {
        box_.ObjectEngines().Table().PhysicalLocation(box_)
    } else {
        box_.PhysicalLocationBase()
    }
}
pub extern "Rust" fn LayoutBoxOverflowClipRectProvider(
    box_: &LayoutBox,
    behavior: foundation::OverlayScrollbarClipBehavior,
) -> foundation::PhysicalRect {
    if box_.IsLayoutView() {
        return unsafe { &*(box_ as *const LayoutBox).cast::<LayoutView>() }
            .OverflowClipRectWithBehavior(behavior);
    }
    if box_.RuntimeClass().IsTableClass() {
        box_.ObjectEngines()
            .Table()
            .OverflowClipRect(box_, behavior)
    } else {
        box_.OverflowClipRectWithBehaviorBase(behavior)
    }
}
pub extern "Rust" fn DispatchLayoutObjectVisualRectRespectsVisibility(
    object: *const LayoutObject,
) -> bool {
    if matches!(
        class(object),
        LayoutObjectClass::Table
            | LayoutObjectClass::TableRow
            | LayoutObjectClass::TableSection
            | LayoutObjectClass::TableColumn
    ) {
        false
    } else {
        unsafe { &*object }.VisualRectRespectsVisibilityBase()
    }
}
pub extern "Rust" fn DispatchLayoutObjectUpdateFromElement(object: *mut LayoutObject) {
    if unsafe { &*object }.IsVideo() {
        unsafe { &mut *object.cast::<LayoutVideo>() }.UpdateFromElement();
        return;
    }
    if class(object).IsTableClass() {
        unsafe { &*object }
            .ObjectEngines()
            .Table()
            .UpdateFromElement(unsafe { &mut *object });
    } else {
        unsafe { &mut *object }.UpdateFromElementBase();
    }
}

// cpp: layoutng_grid/layout_grid.h:87-96,108-109
/// LayoutGrid::TrackSizesForComputedStyle (layout_grid.cc:281-320) of a
/// grid container; `None` for any other object or before grid layout.
pub(crate) fn GridTrackSizesForComputedStyle(
    object: *const LayoutObject,
    columns: bool,
) -> Option<Vec<foundation::LayoutUnit>> {
    if class(object) != LayoutObjectClass::Grid {
        return None;
    }
    unsafe { &*object }
        .ObjectEngines()
        .Grid()
        .TrackSizesForComputedStyle(object, columns)
}
// cpp: layoutng_grid/layout_grid.h:102-105
pub extern "Rust" fn DispatchLayoutObjectIsLayoutGrid(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::Grid
}
// cpp: layout/grid_lanes/layout_grid_lanes.h LayoutGridLanes::IsLayoutGridLanes
pub extern "Rust" fn DispatchLayoutObjectIsLayoutGridLanes(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::GridLanes
}

// cpp: layout/mathml/layout_mathml_block.h LayoutMathMLBlock::IsMathML
pub extern "Rust" fn DispatchLayoutObjectIsMathML(object: *const LayoutObject) -> bool {
    matches!(
        class(object),
        LayoutObjectClass::MathMLBlock | LayoutObjectClass::MathMLBlockFlow
    )
}

// cpp: layout/mathml/layout_mathml_block.cc LayoutMathMLBlock::IsMathMLRoot
pub extern "Rust" fn DispatchLayoutObjectIsMathMLRoot(object: *const LayoutObject) -> bool {
    class(object) == LayoutObjectClass::MathMLBlock
        && unsafe { &*object }
            .GetNode()
            .is_some_and(|node| node.IsMathMLElement() && node.LocalName() == "math")
}

// cpp: layoutng/internal/layout_object.h:943-945
pub extern "Rust" fn DispatchLayoutObjectIsLayoutGridOrGridLanes(
    object: *const LayoutObject,
) -> bool {
    DispatchLayoutObjectIsLayoutGrid(object) || DispatchLayoutObjectIsLayoutGridLanes(object)
}
// cpp: layoutng/internal/layout_box_geometry.cc:61-67
// cpp: layoutng_grid/layout_grid.cc:27-38
pub extern "Rust" fn LayoutBoxAdjustOutOfFlowContainingBlockForAnchorProvider(
    box_: &LayoutBox,
    data: crate::algorithm_data::LayoutAlgorithmData,
    style: &ComputedStyle,
    padding: &layout_geometry::geometry::logical_rect::LogicalRect,
    query: &LayoutBox,
) -> layout_geometry::geometry::logical_rect::LogicalRect {
    // Blink core/layout/anchor_evaluator_impl.cc:658-683.
    match box_.RuntimeClass() {
        LayoutObjectClass::Grid => box_.ObjectEngines()
            .Grid()
            .AdjustAnchorContainingBlock(box_, data, style, padding, query),
        LayoutObjectClass::GridLanes => box_.ObjectEngines()
            .GridLanes()
            .AdjustAnchorContainingBlock(box_, data, padding, query),
        _ => *padding,
    }
}

pub extern "Rust" fn DispatchLayoutObjectIsSVGViewportContainer(
    object: *const LayoutObject,
) -> bool {
    class(object) == LayoutObjectClass::SvgViewportContainer
}

// Source: core/layout/layout_object.h:2496-2510,3628-3634. The native
// object class selects the same most-derived source quad override.
pub extern "Rust" fn DispatchLayoutObjectQuadsInAncestorInternal(
    object: &LayoutObject,
    quads: &mut foundation::Vector<gfx::QuadF>,
    ancestor: *const LayoutBoxModelObject,
    mode: MapCoordinatesFlags,
    box_type: crate::internal::layout_object::BoxQuadType,
) {
    object.CheckIsNotDestroyed();
    match object.RuntimeClass() {
        LayoutObjectClass::Text | LayoutObjectClass::SvgInlineText => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutText>() }
                .QuadsInAncestorInternal(quads, ancestor, mode, box_type);
        }
        LayoutObjectClass::Inline
        | LayoutObjectClass::InlineListItem
        | LayoutObjectClass::InsideListMarker => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutInline>() }
                .QuadsInAncestorInternal(quads, ancestor, mode, box_type);
        }
        LayoutObjectClass::View => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutView>() }
                .QuadsInAncestorInternal(quads, ancestor, mode, box_type);
        }
        LayoutObjectClass::TableColumn => {
            object
                .ObjectEngines()
                .Table()
                .QuadsInAncestor(object, quads, ancestor, mode, box_type);
        }
        LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern
        | LayoutObjectClass::SvgResourceFilter
        | LayoutObjectClass::SvgResourceMarker
        | LayoutObjectClass::SvgResourceClipper => {
            // Source: core/layout/svg/layout_svg_hidden_container.h:57-62.
        }
        LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::SvgInline
        | LayoutObjectClass::SvgTSpan
        | LayoutObjectClass::SvgTextPath => {
            object
                .ObjectEngines()
                .Svg()
                .SvgQuadsInAncestor(object, quads, ancestor, mode, box_type);
        }
        _ if object.IsBox() => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutBox>() }
                .QuadsInAncestorInternal(quads, ancestor, mode, box_type);
        }
        _ => object.QuadsInAncestorInternalBase(quads, ancestor, mode, box_type),
    }
}
