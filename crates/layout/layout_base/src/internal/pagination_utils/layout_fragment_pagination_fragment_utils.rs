// Page border-box discovery and stitched page geometry are fragment topology
// utilities. They compile through the reciprocal core facade until the source
// type cycle is removed.

use super::*;
use foundation::{LayoutUnit, PhysicalSize};
use layout_geometry::geometry::box_strut::PhysicalBoxStrut;
use layout_style::style::{page_orientation::PageOrientation, page_size_type::PageSizeType};

/// Blink public/web/web_print_page_description.h. Physical CSS pixels
/// before the print backend applies the page-orientation transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintPageDescription {
    pub size: PhysicalSize,
    /// Scale the page border box and its contents at their paper offset.
    /// The sheet and generated margin boxes are already in paper coordinates.
    pub target_scale: f32,
    /// Space for browser headers and footers. An author margin box can
    /// suppress an edge without changing the page's content area.
    pub margins: PhysicalBoxStrut,
    pub orientation: PageOrientation,
    pub page_size_type: PageSizeType,
}

/// One accepted page's content in the document and on the target sheet.
/// Both rectangles are physical CSS pixels. Clip in sheet space after
/// mapping a point as target.origin + scale * (point - stitched.origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintPageContent {
    pub stitched: PhysicalRect,
    pub target: PhysicalRect,
    pub scale: f32,
}

/// Borrow the accepted page links from either LayoutView or a paint
/// lease. Ordinary screen children never represent pages.
/// Blink core/layout/pagination_utils.cc:338-368,397-454.
#[derive(Clone, Copy, Default)]
pub(crate) struct PrintPages<'a>(&'a [PhysicalFragmentLink]);

impl<'a> PrintPages<'a> {
    pub(crate) fn FromRoot(root: &'a PhysicalBoxFragment) -> Self {
        if root.IsPaginatedRoot() {
            Self(root.Children())
        } else {
            Self::default()
        }
    }

    pub(crate) fn Count(self) -> usize {
        self.0.len()
    }

    pub(crate) fn Container(self, index: usize) -> Option<&'a PhysicalBoxFragment> {
        let link = self.0.get(index)?;
        if link.GetBoxType() != BoxType::kPageContainer {
            return None;
        }
        // Page containers are box fragments retained by this view's root.
        unsafe { link.get().cast::<PhysicalBoxFragment>().as_ref() }
    }

    pub(crate) fn Content(self, index: usize) -> Option<PrintPageContent> {
        let container = self.Container(index)?;
        let (border, offset) = GetPageBorderBoxWithOffset(container);
        let stitched = self.StitchedAreaRect(index, GetPageArea(border))?;
        let scale = container.PageTargetScale();
        // Blink core/frame/pagination_state.cc:73-122. The link is already
        // in paper coordinates. Header margins may be suppressed by margin
        // boxes, so PrintPageDescription::margins cannot supply this offset.
        let mut target = border.ContentRect();
        if scale != 1. {
            target.offset.Scale(scale);
            target.size.ScaleFloat(scale);
        }
        target.offset += offset;
        Some(PrintPageContent { stitched, target, scale })
    }

    fn StitchedAreaRect(self, index: usize, area: &PhysicalBoxFragment) -> Option<PhysicalRect> {
        if index == 0 {
            return Some(area.LocalRect());
        }
        let first = GetPageArea(GetPageBorderBox(self.Container(0)?));
        let previous = if index == 1 {
            first
        } else {
            GetPageArea(GetPageBorderBox(self.Container(index - 1)?))
        };
        Some(StitchedPageContentRect(area, first, previous.GetBreakToken()))
    }
}

// Blink core/layout/pagination_utils.cc:490-544 (6c1d401fcca5).
// Only the border box size needs scaling. Its offset is already snapped
// in the target coordinate system.
pub(crate) fn GetPageDescriptionFromLayout(
    page_container: &PhysicalBoxFragment,
) -> PrintPageDescription {
    let size = page_container.Size();
    let style = page_container.Style();
    let link = GetPageBorderBoxLink(page_container);
    let target_scale = page_container.PageTargetScale();
    let mut border = PhysicalRect::new(link.offset, link.Size());
    if target_scale != 1. {
        border.size.ScaleFloat(target_scale);
    }
    let mut margins = PhysicalBoxStrut::from_size_and_inner(&size, &border);

    // A corner box may occupy two edges. Keep the four strips fixed as
    // we clear the reported margins for intersecting boxes.
    let zero = LayoutUnit::default();
    let top = PhysicalRect::from_units(zero, zero, size.width, margins.top);
    let right = PhysicalRect::from_units(border.Right(), zero, margins.right, size.height);
    let bottom = PhysicalRect::from_units(zero, border.Bottom(), size.width, margins.bottom);
    let left = PhysicalRect::from_units(zero, zero, margins.left, size.height);
    for child in page_container.Children() {
        if child.GetBoxType() != BoxType::kPageMargin {
            continue;
        }
        let rect = PhysicalRect::new(child.offset, child.Size());
        if rect.Intersects(&top) {
            margins.top = zero;
        }
        if rect.Intersects(&right) {
            margins.right = zero;
        }
        if rect.Intersects(&bottom) {
            margins.bottom = zero;
        }
        if rect.Intersects(&left) {
            margins.left = zero;
        }
    }
    PrintPageDescription {
        size,
        target_scale,
        margins,
        orientation: style.GetPageOrientation(),
        page_size_type: style.GetPageSizeType(),
    }
}

#[inline(never)]
pub fn GetPageBorderBoxLink(page_container: &PhysicalBoxFragment) -> &PhysicalFragmentLink {
    debug_assert_eq!(page_container.GetBoxType(), BoxType::kPageContainer);
    for child in page_container.Children() {
        if child.GetBoxType() == BoxType::kPageBorderBox {
            return child;
        }
    }
    panic!("page container has no page border box")
}

#[inline(never)]
pub fn GetPageBorderBox(page_container: &PhysicalBoxFragment) -> &PhysicalBoxFragment {
    GetPageBorderBoxWithOffset(page_container).0
}

pub(crate) fn GetPageBorderBoxWithOffset(
    page_container: &PhysicalBoxFragment,
) -> (&PhysicalBoxFragment, foundation::PhysicalOffset) {
    let link = GetPageBorderBoxLink(page_container);
    let fragment = link.get();
    assert!(!fragment.is_null());
    debug_assert!(unsafe { &*fragment }.IsBox());
    let border = unsafe { &*fragment.cast::<PhysicalBoxFragment>() };
    (border, link.offset)
}

/// The anonymous sheet and border objects are outside the document tree.
/// The page area is a fragmentainer for the LayoutView itself (Blink
/// core/layout/page_border_box_layout_algorithm.cc:26-63). Follow that
/// fragment link within the current result, including on continuation pages.
pub(crate) fn GetPageAreaWithView(
    page_border_box: &PhysicalBoxFragment,
) -> Option<(&PhysicalBoxFragment, &crate::internal::layout_view::LayoutView)> {
    use crate::internal::layout_view::LayoutView;
    let area = GetPageArea(page_border_box);
    let object = area.GetSelfOrContainerLayoutObject();
    let view = unsafe { foundation::DynamicTo::<LayoutView>(object).as_ref() }?;
    Some((area, view))
}

#[inline(never)]
pub fn GetPageArea(page_border_box: &PhysicalBoxFragment) -> &PhysicalBoxFragment {
    debug_assert_eq!(page_border_box.GetBoxType(), BoxType::kPageBorderBox);
    debug_assert_eq!(page_border_box.Children().len(), 1);
    let fragment = page_border_box.Children()[0].get();
    assert!(!fragment.is_null());
    assert!(unsafe { &*fragment }.IsBox());
    let page_area = unsafe { &*fragment.cast::<PhysicalBoxFragment>() };
    debug_assert_eq!(page_area.GetBoxType(), BoxType::kPageArea);
    page_area
}

#[inline(never)]
pub fn StitchedPageContentRect(
    page_area: &PhysicalBoxFragment,
    first_page_area: &PhysicalBoxFragment,
    previous_break_token: *const BlockBreakToken,
) -> PhysicalRect {
    debug_assert_eq!(page_area.GetBoxType(), BoxType::kPageArea);
    debug_assert_eq!(first_page_area.GetBoxType(), BoxType::kPageArea);

    let mut physical_page_rect = page_area.LocalRect();
    if previous_break_token.is_null() {
        return physical_page_rect;
    }

    let consumed_block_size = unsafe { &*previous_break_token }.ConsumedBlockSize();
    let block_end = page_area.Style().GetWritingDirection().BlockEnd();
    if block_end == PhysicalDirection::kLeft {
        physical_page_rect.offset.left += first_page_area.Size().width;
        physical_page_rect.offset.left -= consumed_block_size + page_area.Size().width;
    } else if block_end == PhysicalDirection::kRight {
        physical_page_rect.offset.left += consumed_block_size;
    } else {
        assert_eq!(block_end, PhysicalDirection::kDown);
        physical_page_rect.offset.top += consumed_block_size;
    }
    physical_page_rect
}
