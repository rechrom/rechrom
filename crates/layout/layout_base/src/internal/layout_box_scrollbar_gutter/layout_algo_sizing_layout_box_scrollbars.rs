//! Chromium LayoutBox scrollbar and stable-gutter sizing.
//!
//! Scrollbar decisions are queried for many boxes during layout. The complete
//! geometry calculation stays out of line so sampling profiles attribute the
//! cumulative work to the sizing library, while scalar admissions remain
//! inlineable.

#![allow(non_snake_case)]

use foundation::{EOverflow, LayoutUnit, OverlayScrollbarClipBehavior};
use layout_geometry::geometry::box_strut::PhysicalBoxStrut;

use super::super::layout_box::LayoutBox;
use super::super::layout_box_layout::{ShouldClampToContentBox, ShouldIncludeScrollbarGutter};
use super::super::layout_node_metadata::Node;
use super::super::scrollbar_orientation::ScrollbarOrientation;
use super::super::scrollbar_theme_metrics::ScrollbarThemeThickness;

// Source: core/layout/layout_box.cc:461-475.
fn HypotheticalScrollbarThickness(box_: &LayoutBox, orientation: ScrollbarOrientation) -> i32 {
    let scrollable_area = box_.GetScrollableArea();
    if !scrollable_area.is_null() {
        return unsafe { &*scrollable_area }.HypotheticalScrollbarThickness(orientation, true);
    }
    ScrollbarThemeThickness(
        box_.ScrollbarThemeForLayout(),
        box_.StyleRef().UsedScrollbarWidth(),
    )
}

impl LayoutBox {
    // cpp: layoutng/internal/layout_box_layout.cc:29-37
    pub fn CanSkipComputeScrollbars(&self) -> bool {
        self.CheckIsNotDestroyed();
        ((!self.IsLayoutView()
            && (self.StyleRef().IsOverflowVisibleAlongBothAxes() || !self.HasNonVisibleOverflow()))
            || {
                let scrollable_area = self.GetScrollableArea();
                !scrollable_area.is_null()
                    && !unsafe { &*scrollable_area }.HasHorizontalScrollbar()
                    && !unsafe { &*scrollable_area }.HasVerticalScrollbar()
            })
            && self.StyleRef().IsScrollbarGutterAuto()
    }

    // cpp: layoutng/internal/layout_box_layout.cc:54-114
    #[inline(never)]
    pub fn ComputeScrollbarsInternal(
        &self,
        clamp_to_content_box: ShouldClampToContentBox,
        overlay_scrollbar_clip_behavior: OverlayScrollbarClipBehavior,
        include_scrollbar_gutter: ShouldIncludeScrollbarGutter,
    ) -> PhysicalBoxStrut {
        self.CheckIsNotDestroyed();
        let mut scrollbars = PhysicalBoxStrut::default();
        let scrollable_area = self.GetScrollableArea();

        if include_scrollbar_gutter == ShouldIncludeScrollbarGutter::kIncludeScrollbarGutter
            && self.HasScrollbarGutters(ScrollbarOrientation::kVerticalScrollbar)
        {
            let gutter_size = LayoutUnit::from_signed(HypotheticalScrollbarThickness(
                self,
                ScrollbarOrientation::kVerticalScrollbar,
            ));
            if self.ShouldPlaceVerticalScrollbarOnLeft() {
                scrollbars.left = gutter_size;
                if self.StyleRef().IsScrollbarGutterBothEdges() {
                    scrollbars.right = gutter_size;
                }
            } else {
                scrollbars.right = gutter_size;
                if self.StyleRef().IsScrollbarGutterBothEdges() {
                    scrollbars.left = gutter_size;
                }
            }
        } else if !scrollable_area.is_null() {
            let width = unsafe { &*scrollable_area }
                .VerticalScrollbarWidth(overlay_scrollbar_clip_behavior);
            if self.ShouldPlaceVerticalScrollbarOnLeft() {
                scrollbars.left = LayoutUnit::from_signed(width);
            } else {
                scrollbars.right = LayoutUnit::from_signed(width);
            }
        }

        if include_scrollbar_gutter == ShouldIncludeScrollbarGutter::kIncludeScrollbarGutter
            && self.HasScrollbarGutters(ScrollbarOrientation::kHorizontalScrollbar)
        {
            let gutter_size = LayoutUnit::from_signed(HypotheticalScrollbarThickness(
                self,
                ScrollbarOrientation::kHorizontalScrollbar,
            ));
            scrollbars.bottom = gutter_size;
            if self.StyleRef().IsScrollbarGutterBothEdges() {
                scrollbars.top = gutter_size;
            }
        } else if !scrollable_area.is_null() {
            scrollbars.bottom = LayoutUnit::from_signed(
                unsafe { &*scrollable_area }
                    .HorizontalScrollbarHeight(overlay_scrollbar_clip_behavior),
            );
        }

        if scrollbars.left > LayoutUnit::default()
            && clamp_to_content_box == ShouldClampToContentBox::kClampToContentBox
        {
            let max_width = self.StitchedSize().width
                - (self.BorderOutsets() + self.PaddingOutsets()).HorizontalSum();
            scrollbars.left = std::cmp::min(scrollbars.left, max_width.ClampNegativeToZero());
        }
        scrollbars
    }

    // cpp: layoutng/internal/layout_box_scrollbar_gutter.cc:32-41
    pub fn UsesOverlayScrollbars(&self) -> bool {
        self.CheckIsNotDestroyed();
        // `StyleRef().HasCustomScrollbarStyle(DynamicTo<Element>(GetNode()))`:
        // ComputedStyle reads the element only for its null check, so the
        // real element's presence (under the Document lease) stands in for it.
        let has_element = self.GetDOMNode().is_some_and(|node| node.IsElementNode());
        if has_element
            && self.StyleRef().HasCustomScrollbarStyle(
                std::ptr::NonNull::<layout_style::style::forward::Element>::dangling().as_ptr(),
            )
        {
            return false;
        }
        self.ScrollbarThemeForLayout().uses_overlay_scrollbars
    }

    // cpp: layoutng/internal/layout_box_scrollbar_gutter.cc:43-74
    pub fn HasScrollbarGutters(&self, orientation: ScrollbarOrientation) -> bool {
        self.CheckIsNotDestroyed();
        if self.StyleRef().IsScrollbarGutterAuto() || !self.RespectsCSSOverflow() {
            return false;
        }
        debug_assert!(self.StyleRef().IsScrollbarGutterStable());

        // Viewport overflow:visible behaves as auto, and clip as hidden.
        // The root's gutter propagates independently of the body's overflow.
        let viewport_overflow = |overflow| {
            if self.IsLayoutView() {
                match overflow {
                    EOverflow::kVisible => EOverflow::kAuto,
                    EOverflow::kClip => EOverflow::kHidden,
                    value => value,
                }
            } else {
                overflow
            }
        };
        if orientation == ScrollbarOrientation::kVerticalScrollbar {
            let overflow = viewport_overflow(self.StyleRef().OverflowY());
            self.StyleRef().IsHorizontalWritingMode()
                && matches!(
                    overflow,
                    EOverflow::kAuto | EOverflow::kScroll | EOverflow::kHidden
                )
                && !self.UsesOverlayScrollbars()
                && (self.IsLayoutView()
                    || self.GetNode() != self.ViewportDefiningElementForLayout() as *mut Node)
        } else {
            let overflow = viewport_overflow(self.StyleRef().OverflowX());
            !self.StyleRef().IsHorizontalWritingMode()
                && matches!(
                    overflow,
                    EOverflow::kAuto | EOverflow::kScroll | EOverflow::kHidden
                )
                && !self.UsesOverlayScrollbars()
                && (self.IsLayoutView()
                    || self.GetNode() != self.ViewportDefiningElementForLayout() as *mut Node)
        }
    }
}
