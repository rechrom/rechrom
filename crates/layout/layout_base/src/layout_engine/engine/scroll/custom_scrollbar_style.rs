//! Custom scrollbar part styles (core/layout/custom_scrollbar.cc).
//!
//! Blink's CustomScrollbar resolves each part's `::-webkit-scrollbar*` style
//! synchronously from Layout (UpdateScrollbarPart ->
//! GetScrollbarPseudoElementStyle -> LayoutObject::
//! GetUncachedPseudoElementStyle, custom_scrollbar.cc:137-165, 240-288)
//! whenever the scrollbar is created, its style source restyles
//! (StyleChanged), or its hovered / pressed part or enabled state changes
//! (custom_scrollbar.cc:86-135). Layout cannot call Style here, so the
//! Scrollbar owner marks itself pending at those same points
//! (`Scrollbar::StyleChanged`), the Page reads the pending requests through
//! `LayoutQuery::PendingCustomScrollbarStyleRequests`, asks Style for each
//! part (`StyleEngine::StyleForScrollbarPart`) and hands the styles back as
//! `LayoutMutation::CustomScrollbarStyles`, which runs the rest of
//! CustomScrollbar::UpdateScrollbarParts on the same Scrollbar owner.
//! PaintLayerScrollableArea::UpdateScrollCornerStyle's corner request
//! travels the same way.
#![allow(non_snake_case)]

use foundation::scrollbar_part::{ScrollbarPart, ScrollbarPartStyleState};
use foundation::DynamicTo;
use layout_style::style::computed_style::ComputedStyle;

use crate::internal::layout_object::LayoutObject;
use crate::internal::layout_scrollable_area::PaintLayerScrollableArea;
use crate::internal::layout_view::LayoutView;
use crate::internal::scrollbar::Scrollbar;
use crate::internal::scrollbar_orientation::ScrollbarOrientation;
use crate::layout_engine::LayoutEngine;

/// The parts CustomScrollbar::UpdateScrollbarParts updates, in its order
/// (custom_scrollbar.cc:174-178).
pub const CUSTOM_SCROLLBAR_PARTS: [ScrollbarPart; 9] = [
    ScrollbarPart::kScrollbarBGPart,
    ScrollbarPart::kBackButtonStartPart,
    ScrollbarPart::kForwardButtonStartPart,
    ScrollbarPart::kBackTrackPart,
    ScrollbarPart::kThumbPart,
    ScrollbarPart::kForwardTrackPart,
    ScrollbarPart::kBackButtonEndPart,
    ScrollbarPart::kForwardButtonEndPart,
    ScrollbarPart::kTrackBGPart,
];

/// Which owner of a PaintLayerScrollableArea a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomScrollbarSlot {
    /// PaintLayerScrollableArea::HorizontalScrollbar.
    Horizontal,
    /// PaintLayerScrollableArea::VerticalScrollbar.
    Vertical,
    /// The temporary CustomScrollbar of
    /// CustomScrollbar::HypotheticalScrollbarThickness (custom_scrollbar.cc:
    /// 60-74), retained on the area for the horizontal axis.
    HypotheticalHorizontal,
    /// The same for the vertical axis.
    HypotheticalVertical,
    /// The scroll corner part (PaintLayerScrollableArea::
    /// UpdateScrollCornerStyle); its request has no scrollbar state.
    Corner,
}

/// One pending part-style request: the area (by its registered identity),
/// the owner on it, the style source's node (LayoutObject::
/// GetUncachedPseudoElementStyle asks its first element ancestor-or-self)
/// and the live Scrollbar facts the scrollbar pseudo-classes match (None for
/// the corner).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomScrollbarStyleRequest {
    pub area: usize,
    pub slot: CustomScrollbarSlot,
    pub style_source_node_id: u64,
    pub scrollbar: Option<ScrollbarPartStyleState>,
}

/// The first node at or above the style source LayoutObject: an anonymous
/// source answers through its DOM ancestor (LayoutObject::GetNode chain).
fn StyleSourceNodeId(source: *mut LayoutObject) -> Option<u64> {
    let mut current = source;
    while let Some(object) = unsafe { current.as_ref() } {
        if let Some(node) = object.DOMNodeHandle() {
            return Some(node.Id());
        }
        current = object.Parent();
    }
    None
}

fn SlotScrollbar(area: &PaintLayerScrollableArea, slot: CustomScrollbarSlot) -> *mut Scrollbar {
    let [hypothetical_horizontal, hypothetical_vertical] = area.HypotheticalScrollbarStyleOwners();
    match slot {
        CustomScrollbarSlot::Horizontal => area.HorizontalScrollbar(),
        CustomScrollbarSlot::Vertical => area.VerticalScrollbar(),
        CustomScrollbarSlot::HypotheticalHorizontal => hypothetical_horizontal,
        CustomScrollbarSlot::HypotheticalVertical => hypothetical_vertical,
        CustomScrollbarSlot::Corner => std::ptr::null_mut(),
    }
}

/// The StyleRequest scrollbar facts of `scrollbar` (style_request.h;
/// selector_checker.cc CheckScrollbarPseudoClass reads them).
fn ScrollbarStyleState(scrollbar: &Scrollbar) -> ScrollbarPartStyleState {
    ScrollbarPartStyleState {
        enabled: scrollbar.Enabled(),
        horizontal: scrollbar.Orientation() == ScrollbarOrientation::kHorizontalScrollbar,
        hovered_part: scrollbar.HoveredPart(),
        pressed_part: scrollbar.PressedPart(),
        native_theme_has_buttons: scrollbar.ThemeMetrics().has_buttons,
        scroll_corner_visible: scrollbar.IsScrollCornerVisible(),
    }
}

impl LayoutEngine {
    fn RegisteredAreasForCustomScrollbars(
        &self,
    ) -> Vec<foundation::Persistent<PaintLayerScrollableArea>> {
        let Some(tree) = self.GetLayoutTree() else {
            return Vec::new();
        };
        let Some(view) = (unsafe { DynamicTo::<LayoutView>(tree.Root() as *const _).as_ref() })
        else {
            return Vec::new();
        };
        view.RegisteredScrollableAreas()
    }

    /// The custom scrollbars and scroll corners whose part styles must be
    /// resolved again: created, restyled, or hovered / pressed since their
    /// last resolution (the points where Blink's CustomScrollbar calls
    /// UpdateScrollbarParts / UpdateScrollbarPart).
    pub fn PendingCustomScrollbarStyleRequests(&self) -> Vec<CustomScrollbarStyleRequest> {
        let _scope = self.NativeScrollPassScope();
        let mut requests = Vec::new();
        for area in self.RegisteredAreasForCustomScrollbars() {
            let identity = area.Get() as usize;
            let area = unsafe { &*area.Get() };
            if area.HasBeenDisposed() {
                continue;
            }
            for slot in [
                CustomScrollbarSlot::Horizontal,
                CustomScrollbarSlot::Vertical,
                CustomScrollbarSlot::HypotheticalHorizontal,
                CustomScrollbarSlot::HypotheticalVertical,
            ] {
                let Some(scrollbar) = (unsafe { SlotScrollbar(area, slot).as_ref() }) else {
                    continue;
                };
                if !scrollbar.IsCustomScrollbar() || !scrollbar.CustomPartStyleUpdatePending() {
                    continue;
                }
                let Some(node) = StyleSourceNodeId(scrollbar.StyleSource()) else {
                    continue;
                };
                requests.push(CustomScrollbarStyleRequest {
                    area: identity,
                    slot,
                    style_source_node_id: node,
                    scrollbar: Some(ScrollbarStyleState(scrollbar)),
                });
            }
            if area.ScrollCornerStyleUpdatePending() {
                if let Some(node) = area.ScrollCornerStyleSource().and_then(StyleSourceNodeId) {
                    requests.push(CustomScrollbarStyleRequest {
                        area: identity,
                        slot: CustomScrollbarSlot::Corner,
                        style_source_node_id: node,
                        scrollbar: None,
                    });
                }
            }
        }
        requests
    }

    /// Runs CustomScrollbar::UpdateScrollbarParts' part updates and its
    /// thickness check (custom_scrollbar.cc:173-215) with the styles Style
    /// resolved for `request`, or UpdateScrollCornerStyle's for a corner.
    /// None when the owner is gone (the request is stale); Some(true) when
    /// the thickness changed and the box needs layout.
    pub(crate) fn ApplyCustomScrollbarStyles(
        &mut self,
        request: CustomScrollbarStyleRequest,
        styles: &[(ScrollbarPart, Option<&ComputedStyle>)],
    ) -> Option<bool> {
        let _scope = self.NativeScrollPassScope();
        let area = self
            .RegisteredAreasForCustomScrollbars()
            .into_iter()
            .find(|area| area.Get() as usize == request.area)?;
        let area = unsafe { &*area.Get() };
        if area.HasBeenDisposed() {
            return None;
        }
        if request.slot == CustomScrollbarSlot::Corner {
            let style = styles
                .iter()
                .find_map(|(_, style)| *style)
                .map_or(std::ptr::null(), |style| style as *const ComputedStyle);
            area.PublishScrollCornerStyle(style);
            return Some(false);
        }
        let scrollbar = unsafe { SlotScrollbar(area, request.slot).as_ref() }?;
        if !scrollbar.IsCustomScrollbar() {
            return None;
        }
        // custom_scrollbar.cc:174-178, each through UpdateScrollbarPart
        // (240-288): a part without a style (or display:none) has no
        // LayoutCustomScrollbarPart.
        for part in CUSTOM_SCROLLBAR_PARTS {
            let style = styles
                .iter()
                .find(|(styled, _)| *styled == part)
                .and_then(|(_, style)| *style)
                .map_or(std::ptr::null(), |style| style as *const ComputedStyle);
            scrollbar.SetCustomPartStyle(part, style);
        }
        scrollbar.DidUpdateCustomPartStyles();
        Some(scrollbar.FinishCustomPartStyles())
    }

    /// Whether the last accepted `LayoutMutation::CustomScrollbarStyles`
    /// changed a scrollbar thickness (the box needs layout) rather than only
    /// the part styles (paint invalidation).
    pub fn LastCustomScrollbarStyleNeedsLayout(&self) -> bool {
        self.last_custom_scrollbar_style_needs_layout_
    }
}
