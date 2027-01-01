#![allow(non_snake_case)]

use foundation::{Traceable, Visitor};
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object::{LayoutObjectClass, StyleChangeContext};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;

use crate::inline_item::LayoutInlineListItem;
use crate::ordinal::ListItemOrdinal;
use crate::marker::ListMarker;

// cpp: layoutng_list/layout_list_item.h:15-18,60-61
#[repr(C)]
pub struct LayoutListItem {
    flow: LayoutBlockFlow,
    ordinal: ListItemOrdinal,
}

impl LayoutListItem {
    // cpp: layoutng_list/layout_list_item.cc:12-14
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let mut flow = LayoutBlockFlow::new(element);
        flow.SetRuntimeClass(LayoutObjectClass::ListItem);
        flow.SetInline(false);
        // core/layout/list/layout_list_item.cc:14-18.
        flow.SetConsumesSubtreeChangeNotification();
        flow.RegisterSubtreeChangeListenerOnDescendants(true);
        Self {
            flow,
            ordinal: ListItemOrdinal::new(),
        }
    }

    // cpp: layoutng_list/layout_list_item.h:20-23
    pub fn Ordinal(&self) -> &ListItemOrdinal {
        &self.ordinal
    }

    // cpp: layoutng_list/layout_list_item.h:27-31
    // To<Element>(GetNode())->PseudoElementLayoutObject(kPseudoIdMarker).
    pub fn Marker(&self) -> *mut LayoutObject {
        crate::marker::MarkerLayoutObject(self.GetNode())
    }

    // cpp: layoutng_list/layout_list_item.cc:17-20
    pub fn WillBeDestroyed(&mut self) {
        self.flow.WillBeDestroyed();
    }

    // cpp: layoutng_list/layout_list_item.cc:32-40
    pub fn StyleDidChange(
        &mut self,
        diff: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        style_change_context: &StyleChangeContext,
    ) {
        self.flow
            .StyleDidChange(diff, old_style, new_style, style_change_context);
        ListMarker::ItemStyleDidChange(self.Marker(), old_style, new_style);
    }

    // cpp: layoutng_list/layout_list_item.cc:42-46
    pub fn OrdinalValueChanged(&mut self) {
        let marker = self.Marker();
        let list_marker = ListMarker::GetMut(marker);
        if !list_marker.is_null() {
            unsafe { &mut *list_marker }.OrdinalValueChanged(unsafe { &mut *marker });
        }
    }

    // cpp: layoutng_list/layout_list_item.cc:48-49
    // core/layout/list/layout_list_item.cc:85-90.
    pub fn SubtreeDidChange(&mut self) {
        let marker = self.Marker();
        let list_marker = ListMarker::GetMut(marker);
        if !list_marker.is_null() {
            unsafe { &mut *list_marker }.UpdateMarkerContentIfNeeded(unsafe { &mut *marker });
        }
    }

    // cpp: layoutng_list/layout_list_item.h:36-36
    // cpp: layoutng_list/layout_list_item.cc:51-53
    pub fn WillCollectInlines(&mut self) {
        self.UpdateMarkerTextIfNeeded();
    }

    // cpp: layoutng_list/layout_list_item.h:33-33
    // cpp: layoutng_list/layout_list_item.cc:55-59
    pub fn UpdateMarkerTextIfNeeded(&mut self) {
        let marker = self.Marker();
        let list_marker = ListMarker::GetMut(marker);
        if !list_marker.is_null() {
            unsafe { &mut *list_marker }.UpdateMarkerTextIfNeeded(unsafe { &mut *marker });
        }
    }

    // cpp: layoutng_list/layout_list_item.h:25-25
    // cpp: layoutng_list/layout_list_item.cc:61-64
    pub fn Value(&self) -> i32 {
        self.ordinal.Value(self.GetNode())
    }

    // cpp: layoutng_list/layout_list_item.h:38-38
    // cpp: layoutng_list/layout_list_item.cc:66-91
    pub fn FindSymbolMarkerLayoutText(object: *const LayoutObject) -> *const LayoutObject {
        if object.is_null() {
            return std::ptr::null();
        }
        let list_marker = ListMarker::Get(object);
        if !list_marker.is_null() {
            return unsafe { &*list_marker }.SymbolMarkerLayoutText(unsafe { &*object });
        }
        let object_ref = unsafe { &*object };
        if object_ref.IsLayoutListItem() {
            return Self::FindSymbolMarkerLayoutText(
                unsafe { &*object.cast::<LayoutListItem>() }.Marker(),
            );
        }
        if object_ref.IsInlineListItem() {
            return Self::FindSymbolMarkerLayoutText(
                unsafe { &*object.cast::<LayoutInlineListItem>() }.Marker(),
            );
        }
        if object_ref.IsAnonymousBlockFlow() || object_ref.IsLayoutTextCombine() {
            return Self::FindSymbolMarkerLayoutText(object_ref.Parent());
        }
        std::ptr::null()
    }

    // cpp: layoutng_list/layout_list_item.h:40-43
    pub fn GetName(&self) -> &'static str {
        "LayoutListItem"
    }
}

impl std::ops::Deref for LayoutListItem {
    type Target = LayoutBlockFlow;
    fn deref(&self) -> &Self::Target {
        &self.flow
    }
}

impl std::ops::DerefMut for LayoutListItem {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.flow
    }
}

impl Traceable for LayoutListItem {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.flow.Trace(visitor);
    }
}

// Source DowncastTraits<LayoutListItem>, layout_list_item.h:65-71. The
// canonical runtime class owns the type test; DynamicTo performs the cast.
impl foundation::DowncastFrom<LayoutObject> for LayoutListItem {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsLayoutListItem()
    }
}
