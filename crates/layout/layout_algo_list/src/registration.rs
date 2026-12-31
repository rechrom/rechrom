#![allow(non_snake_case)]

use foundation::{AtomicString, LayoutUnit, MakeGarbageCollected};
use layout_base::internal::layout_input::NodeKind;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::{
    ILayoutObjectFactory, IListLayoutEngine, LayoutObjectCreation,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;
use style_values::EListStylePosition;

use crate::layout_inline_list_item::LayoutInlineListItem;
use crate::layout_inside_list_marker::LayoutInsideListMarker;
use crate::layout_list_item::LayoutListItem;
use crate::layout_outside_list_marker::LayoutOutsideListMarker;
use crate::list_marker::ListMarker;

// cpp: layoutng_list/assembly.cc:15-23
fn UpdateMarkerText(object: &mut LayoutObject) {
    let _trace = browser_tracing::span("layout", "layout_algo_list.UpdateMarkerText");
    if object.IsLayoutListItem() {
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutListItem>() }
            .UpdateMarkerTextIfNeeded();
    } else if object.IsInlineListItem() {
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutInlineListItem>() }
            .UpdateMarkerTextIfNeeded();
    }
}

// cpp: layoutng_list/assembly.cc:25-28
fn MarkerOccupiesWholeLine(marker: &LayoutObject) -> bool {
    debug_assert!(marker.IsLayoutOutsideListMarker());
    unsafe { &*(marker as *const LayoutObject).cast::<LayoutOutsideListMarker>() }
        .NeedsOccupyWholeLine()
}

// cpp: layoutng_list/assembly.cc:30-32
fn SymbolMarkerText(item: *const LayoutObject) -> *const LayoutObject {
    LayoutListItem::FindSymbolMarkerLayoutText(item)
}

// cpp: layoutng_list/assembly.cc:34-37
fn SymbolWidth(style: &ComputedStyle, list_style: &AtomicString) -> LayoutUnit {
    let _trace = browser_tracing::span("layout", "layout_algo_list.MeasureSymbol");
    ListMarker::WidthOfSymbol(style, list_style)
}

// cpp: layoutng_list/assembly.cc:39-46
fn OutsideMarkerInlineOffset(object: &LayoutObject, marker_inline_size: LayoutUnit) -> LayoutUnit {
    let _trace = browser_tracing::span("layout", "layout_algo_list.PositionOutsideMarker");
    debug_assert!(object.IsLayoutOutsideListMarker());
    let marker = unsafe { &*(object as *const LayoutObject).cast::<LayoutOutsideListMarker>() };
    let list_item = marker.Marker().ListItem(marker);
    ListMarker::InlineMarginsForOutside(
        marker.StyleRef(),
        unsafe { &*list_item }.StyleRef(),
        marker_inline_size,
    )
    .0
}

// cpp: layoutng_list/assembly.cc:48-71
fn CreateListObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    let _trace = browser_tracing::span("layout", "layout_algo_list.CreateObject");
    let element = creation.node;
    if creation.kind == NodeKind::kListMarker {
        // MarkerPseudoElement::CreateLayoutObject reads the list item's
        // style (`parentElement()->ComputedStyleRef()`), the style of the
        // LayoutObject the marker attaches under.
        let parent = unsafe { creation.parent.as_ref() };
        let marker = if parent.is_some_and(|parent| {
            parent.StyleRef().ListStylePosition() == EListStylePosition::kInside
        }) {
            MakeGarbageCollected(LayoutInsideListMarker::new(element)) as *mut LayoutObject
        } else {
            MakeGarbageCollected(LayoutOutsideListMarker::new(element)) as *mut LayoutObject
        };
        // ListMarker::UpdateMarkerContentIfNeeded + UpdateMarkerText
        // (list_marker.cc:147-215,267-335): the ::marker box is not
        // style-generated (it carries its PseudoElement node), and its text
        // child is built by the DOM's LayoutTreeBuilder already resolved, so
        // the marker's text type is classified here from the same styles
        // MarkerText reads. Without it a disc/circle/square marker stayed
        // kNotText, SymbolMarkerLayoutText returned null and the bullet was
        // shaped and painted as a font glyph instead of PaintSymbol's shape.
        if let Some(parent) = parent {
            let marker_data = ListMarker::GetMut(marker);
            unsafe { &mut *marker_data }.ResolveMarkerTextType(_style, parent.StyleRef());
        }
        return marker;
    }
    // cpp: layout_object.cc LayoutObject::CreateObject: EDisplay::kInlineListItem
    // makes a LayoutInlineListItem; the block list items go through
    // CreateBlockFlowOrListItem to a LayoutListItem.
    if _style.Display() == style_values::EDisplay::kInlineListItem {
        return MakeGarbageCollected(LayoutInlineListItem::new(element)) as *mut LayoutObject;
    }
    MakeGarbageCollected(LayoutListItem::new(element)) as *mut LayoutObject
}

// The base-first representation preserves the same original derived virtual.
fn SubtreeDidChange(object: &mut LayoutObject) {
    if object.IsInlineListItem() {
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutInlineListItem>() }
            .SubtreeDidChange();
    } else {
        debug_assert!(object.IsLayoutListItem());
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutListItem>() }.SubtreeDidChange();
    }
}

// cpp: layoutng_list/assembly.h:2-2
// cpp: layoutng_list/assembly.cc:73-79
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.list = Some(std::sync::Arc::new(ListLayoutEngine));
}

pub struct ListLayoutEngine;

impl ILayoutObjectFactory for ListLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        CreateListObject(creation, style)
    }
}

impl IListLayoutEngine for ListLayoutEngine {
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_list"
    }
    fn SubtreeDidChange(&self, object: &mut LayoutObject) {
        SubtreeDidChange(object)
    }
    fn UpdateMarkerText(&self, object: &mut LayoutObject) {
        UpdateMarkerText(object)
    }
    fn MarkerOccupiesWholeLine(&self, marker: &LayoutObject) -> bool {
        MarkerOccupiesWholeLine(marker)
    }
    fn SymbolMarkerText(&self, item: &LayoutObject) -> *const LayoutObject {
        SymbolMarkerText(item)
    }
    fn SymbolWidth(&self, style: &ComputedStyle, list_style: &AtomicString) -> LayoutUnit {
        SymbolWidth(style, list_style)
    }
    fn OutsideMarkerInlineOffset(&self, object: &LayoutObject, width: LayoutUnit) -> LayoutUnit {
        OutsideMarkerInlineOffset(object, width)
    }
    fn ListItemValue(&self, object: &LayoutObject) -> Option<i32> {
        crate::LayoutEditingListItemValue(object)
    }
}
