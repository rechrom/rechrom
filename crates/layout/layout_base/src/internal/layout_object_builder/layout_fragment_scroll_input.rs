//! Chromium scroll-input mutation for retained fragment paint state.
//!
//! Included by `layout_object_builder` at the reciprocal assembly boundary.
//! The id-to-record fan-out and scrollable-area synchronization are fragment
//! input work, so their samples should not accrue to the generic tree facade.

use super::*;

/// PaintLayerScrollableArea::FromNode (core/paint/paint_layer_scrollable_area.cc:
/// 188-191) for the element's own LayoutObject.
fn own_scrollable_area(
    object: *mut LayoutObject,
) -> *mut crate::internal::layout_scrollable_area::PaintLayerScrollableArea {
    let box_ = DynamicTo::<crate::internal::layout_box::LayoutBox>(object);
    if box_.is_null() {
        std::ptr::null_mut()
    } else {
        unsafe { &*box_ }.GetScrollableArea()
    }
}

/// The element's own objects that take scroll input (not generated content
/// or text). The document element's scroll input is the viewport's: Blink
/// routes the scrolling element's scroll APIs (Element::setScrollTop and
/// friends, `GetDocument().ScrollingElementNoLayout() == this`) and
/// LocalDOMWindow::scrollTo to the LayoutView's PaintLayerScrollableArea
/// (LocalFrameView::LayoutViewport), and the Page names that scroller by
/// the document element's node id. The html box itself never scrolls (its
/// overflow propagates to the viewport, LayoutBlock::RespectsCSSOverflow).
fn element_records(storage: &LayoutObjectTreeStorage, id: u64) -> Vec<*mut LayoutObject> {
    storage
        .InputKeys(id)
        .iter()
        .filter_map(|key| storage.managed.get(key))
        .filter(|record| !record.input.style_generated && record.input.kind != NodeKind::kText)
        .map(|record| {
            let object = record.object;
            if unsafe { &*object }.IsDocumentElementBox() {
                // The document element's box is the LayoutView's child.
                return unsafe { &*object }.Parent();
            }
            object
        })
        .collect()
}

#[inline(never)]
pub(super) fn update_scroll_offset(
    tree: &mut LayoutObjectTree,
    id: u64,
    offset: crate::internal::layout_input::Offset,
    scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
) -> Option<bool> {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating);
    let objects = element_records(storage, id);
    let mut changed_any = false;
    for &object in &objects {
        // An element without its own area clears the anchor of the nearest
        // ancestor scroller it belongs to.
        let mut area = own_scrollable_area(object);
        let mut ancestor = object;
        while area.is_null() && !ancestor.is_null() {
            let box_model = DynamicTo::<
                crate::internal::layout_box_model_object::LayoutBoxModelObject,
            >(ancestor);
            if !box_model.is_null() {
                area = unsafe { &*box_model }.GetScrollableArea();
            }
            ancestor = unsafe { &*ancestor }.Parent();
        }
        if !area.is_null() {
            // This function is entered only for an explicit scroll
            // mutation. Clear the previous anchor before any layout can
            // compare geometry against that obsolete user-scroll basis.
            unsafe { &mut *area }.ClearScrollAnchorForExplicitScroll();
        }
        // ScrollableArea::SetScrollOffset on the element's own area; the
        // resident area, not SavedLayerScrollOffset, owns live offsets.
        let own = own_scrollable_area(object);
        if !own.is_null() {
            let target = crate::internal::scroll_types::ScrollOffset::new(
                offset.x as f32,
                offset.y as f32,
            );
            let before = unsafe { &*own }.GetScrollOffset();
            unsafe { &mut *own }.UpdateScrollOffset(target, scroll_type);
            if unsafe { &*own }.GetScrollOffset() != before {
                changed_any = true;
                unsafe { &mut *object }.SetNeedsPaintPropertyUpdate();
            }
        }
    }
    (!objects.is_empty()).then_some(changed_any)
}

// Source: core/page/scrolling/scrolling_coordinator.cc:88-100 and
// core/scroll/scrollable_area.cc:911-932.  The compositor reports the admitted
// overlay-visibility result; the resident ScrollableArea remains its owner.
#[inline(never)]
pub(super) fn update_scrollbars_hidden_if_overlay(
    tree: &mut LayoutObjectTree,
    id: u64,
    hidden: bool,
) -> bool {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating);
    let mut changed = false;
    for object in element_records(storage, id) {
        let area = own_scrollable_area(object);
        if !area.is_null() {
            changed |= unsafe { &mut *area }.SetScrollbarsHiddenIfOverlayFromOwner(hidden);
        }
    }
    changed
}
