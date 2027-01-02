#![allow(non_snake_case)]

use foundation::{AtomicString, LayoutUnit, MakeGarbageCollected};
use layout_base::internal::layout_input::{LiveNode, NodeKind};
use layout_base::internal::layout_object::{LayoutObject, StyleChangeContext};
use layout_base::internal::layout_object_factory_set::{
    ILayoutObjectFactory, IListLayoutEngine, LayoutObjectCreation, OutsideMarkerPlacement,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;
use std::sync::Arc;

use crate::inline_item::LayoutInlineListItem;
use crate::inside::LayoutInsideListMarker;
use crate::item::LayoutListItem;
use crate::marker::ListMarker;
use crate::ordinal::ListItemOrdinal;
use crate::outside::LayoutOutsideListMarker;

// cpp: layoutng_list/assembly.cc:15-23
fn UpdateMarkerText(object: &mut LayoutObject) {
    let _trace = browser_tracing::span("layout", "list_markers.UpdateMarkerText");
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
    let _trace = browser_tracing::span("layout", "list_markers.MeasureSymbol");
    ListMarker::WidthOfSymbol(style, list_style)
}

// cpp: layoutng_list/assembly.cc:39-46
fn OutsideMarkerInlineOffset(object: &LayoutObject, marker_inline_size: LayoutUnit) -> LayoutUnit {
    let _trace = browser_tracing::span("layout", "list_markers.OutsideMarkerInlineOffset");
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
    style: &ComputedStyle,
) -> *mut LayoutObject {
    let _trace = browser_tracing::span("layout", "list_markers.CreateObject");
    let element = creation.node;
    if creation.kind == NodeKind::kListMarker {
        // MarkerPseudoElement::CreateLayoutObject reads the list item's
        // style (`parentElement()->ComputedStyleRef()`), the style of the
        // LayoutObject the marker attaches under.
        let parent = unsafe { creation.parent.as_ref() };
        let marker = if parent.is_some_and(|parent| parent.StyleRef().MarkerShouldBeInside()) {
            MakeGarbageCollected(LayoutInsideListMarker::new(element)) as *mut LayoutObject
        } else {
            MakeGarbageCollected(LayoutOutsideListMarker::new(element)) as *mut LayoutObject
        };
        // The text child is attached empty. Its first measurement or
        // inline collection will resolve the ordinal and classify symbols.
        if let Some(parent) = parent {
            let marker_data = ListMarker::GetMut(marker);
            unsafe { &mut *marker_data }.InitializeMarkerText(style, parent.StyleRef());
        }
        return marker;
    }
    // cpp: layout_object.cc LayoutObject::CreateObject: EDisplay::kInlineListItem
    // makes a LayoutInlineListItem; the block list items go through
    // CreateBlockFlowOrListItem to a LayoutListItem.
    if style.Display() == style_values::EDisplay::kInlineListItem {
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
pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IListLayoutEngine>) {
    registry.objects.list = Some(engine);
}

#[derive(Default)]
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
        env!("CARGO_PKG_NAME")
    }
    fn ItemInsertedOrRemoved(&self, item: &LayoutObject) {
        ListItemOrdinal::ItemInsertedOrRemoved(item)
    }
    fn UpdateFromElement(&self, node: LiveNode<'_>) {
        ListItemOrdinal::UpdateFromElement(node);
    }
    fn ListItemCounter(
        &self,
        node: LiveNode<'_>,
    ) -> Option<layout_style::style::counter_directives::CounterDirectives> {
        ListItemOrdinal::ListItemCounter(node)
    }
    fn StyleDidChange(
        &self,
        item: &mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        let object = item as *mut LayoutObject;
        if item.IsInlineListItem() {
            unsafe { &mut *object.cast::<LayoutInlineListItem>() }
                .StyleDidChange(difference, old_style, new_style, context);
        } else {
            debug_assert!(item.IsLayoutListItem());
            unsafe { &mut *object.cast::<LayoutListItem>() }
                .StyleDidChange(difference, old_style, new_style, context);
        }
    }
    fn SubtreeDidChange(&self, object: &mut LayoutObject) {
        SubtreeDidChange(object)
    }
    fn MarkerText(&self, node: LiveNode<'_>, style: &ComputedStyle) -> String {
        let _trace = browser_tracing::span("layout", "list_markers.MarkerText");
        ListMarker::MarkerText(node, style)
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
    fn RelativeSymbolMarkerRect(
        &self,
        style: &ComputedStyle,
        list_style: &AtomicString,
        width: LayoutUnit,
    ) -> foundation::PhysicalRect {
        let _trace = browser_tracing::span("layout", "list_markers.RelativeSymbolMarkerRect");
        ListMarker::RelativeSymbolMarkerRect(style, list_style, width)
    }
    fn OutsideMarkerInlineOffset(&self, object: &LayoutObject, width: LayoutUnit) -> LayoutUnit {
        OutsideMarkerInlineOffset(object, width)
    }
    fn OutsideMarkerBaseline(
        &self,
        direction: foundation::WritingDirectionMode,
        content: &layout_base::physical_fragment::PhysicalFragment,
    ) -> Option<LayoutUnit> {
        crate::placement::ContentAlignmentBaseline(direction, content)
    }
    fn PositionOutsideMarker(
        &self,
        marker: &LayoutObject,
        result: &layout_base::layout_result::LayoutResult,
        builder: &mut layout_base::box_fragment_builder::BoxFragmentBuilder,
        placement: OutsideMarkerPlacement<'_>,
    ) {
        let _trace = browser_tracing::span("layout", "list_markers.PositionOutsideMarker");
        crate::placement::Position(marker, result, builder, placement);
    }
    fn ListItemValue(&self, object: &LayoutObject) -> Option<i32> {
        // core/editing/commands/break_blockquote_command.cc:51-62.
        // The block list item owns the lazy value. Editing borrows just the scalar.
        unsafe { foundation::DynamicTo::<LayoutListItem>(object).as_ref() }.map(|item| item.Value())
    }
}
