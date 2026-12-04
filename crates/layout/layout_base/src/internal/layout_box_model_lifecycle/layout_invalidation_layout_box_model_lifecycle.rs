#![allow(non_snake_case)]

use std::ffi::c_void;

use foundation::MakeGarbageCollected;
use crate::inline_cursor::InlineCursor;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;
use layout_style::style::style_position_anchor::Type as AnchorType;

use crate::inline_paint_context::InlinePaintContext;

use super::super::anchor_position_scroll_data::AnchorPositionScrollData;
use super::super::layout_box_model_object::LayoutBoxModelObject;
use super::super::layout_input::LiveNode;
use super::super::layout_object::{
    GetElementAnchorPositionScrollData, ImplicitAnchorElement, LayoutObject,
    SetElementAnchorPositionScrollData, StyleChangeContext,
};
use super::super::loader::resource::image_resource_observer::CanDeferInvalidation;

// C++'s unqualified call in LayoutBoxModelObject::StyleDidChange is virtual.
// cpp: layoutng/internal/layout_box_model_lifecycle.cc:63
use crate::block_virtual_dispatch::DispatchLayoutBoxModelUpdateFromStyle;

// cpp: layoutng/internal/layout_box_model_lifecycle.cc:18-37
fn NeedsAnchorPositionScrollData(element: LiveNode<'_>, style: &ComputedStyle) -> bool {
    if !style.HasOutOfFlowPosition() {
        return false;
    }
    match style.GetDefaultAnchorData().GetType() {
        AnchorType::kNone => false,
        AnchorType::kAuto => ImplicitAnchorElement(element).is_some(),
        AnchorType::kName => true,
        AnchorType::kNormal => std::process::abort(),
    }
}

impl LayoutBoxModelObject {
    // The pending Rust owner must retain its sole LayoutObject base at offset
    // zero. This static base call must not redispatch to the derived override.
    fn object_base_mut(&mut self) -> &mut LayoutObject {
        unsafe { &mut *(self as *mut LayoutBoxModelObject).cast::<LayoutObject>() }
    }

    // Source: core/layout/layout_box_model_object.cc:110-125. The base
    // destruction removes this object from its parent first, so
    // WillBeRemovedFromTree -> RemoveLayers invalidates the layer's former
    // relationships while it is still attached; only then is it destroyed.
    #[inline(never)]
    pub fn WillBeDestroyed(&mut self) {
        self.CheckIsNotDestroyed();
        self.object_base_mut().WillBeDestroyed();
        if self.HasLayer() {
            self.DestroyLayer();
        } else {
            self.DisposeScrollableAreaForPaintLayer();
        }
        // Our layer should have been destroyed and cleared by now.
        debug_assert!(!self.HasLayer());
        debug_assert!(self.Layer().is_null());
    }

    // cpp: layoutng/internal/layout_box_model_lifecycle.cc:45-53
    pub fn StyleWillChange(
        &mut self,
        diff: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        style_change_context: &mut StyleChangeContext,
    ) {
        self.CheckIsNotDestroyed();
        self.object_base_mut()
            .StyleWillChange(diff, old_style, new_style, style_change_context);
    }

    // cpp: layoutng/internal/layout_box_model_lifecycle.cc:55-75
    #[inline(never)]
    pub fn StyleDidChange(
        &mut self,
        diff: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        style_change_context: &StyleChangeContext,
    ) {
        self.CheckIsNotDestroyed();
        self.object_base_mut()
            .StyleDidChange(diff, old_style, new_style, style_change_context);
        unsafe { DispatchLayoutBoxModelUpdateFromStyle(self) };
        self.UpdateTransformAfterStyleChange(diff, old_style, new_style);
        self.UpdateLayerAfterStyleChange(old_style);
        let layer = self.Layer();
        if !layer.is_null() {
            // Source: core/layout/layout_box_model_object.cc:294 and
            // core/paint/paint_layer.cc:2416-2418,2435-2453.
            unsafe { &mut *layer }.UpdateScrollableArea();
            // Source: core/paint/paint_layer.cc:2435-2443,2505-2510.
            unsafe { &mut *layer }.UpdateStackingAfterStyleChange(old_style);
            let scrollable_area = self.GetScrollableArea();
            if !scrollable_area.is_null() {
                unsafe { &mut *scrollable_area }.UpdateAfterStyleChange(old_style);
            }
        }
        // DynamicTo<Element>(GetNode()) is the real DOM element; its
        // AnchorPositionScrollData lives on its ElementRareData.
        if let Some(element) = self.GetDOMNode().filter(|node| node.IsElementNode()) {
            if NeedsAnchorPositionScrollData(element, new_style) {
                // Element::EnsureAnchorPositionScrollData (element.cc).
                if GetElementAnchorPositionScrollData(element).is_null() {
                    SetElementAnchorPositionScrollData(
                        element,
                        MakeGarbageCollected(AnchorPositionScrollData::new(element.Handle())),
                    );
                }
            } else if !GetElementAnchorPositionScrollData(element).is_null() {
                // Element::RemoveAnchorPositionScrollData (element.cc).
                SetElementAnchorPositionScrollData(element, std::ptr::null_mut());
            }
        }
    }

    // Source: core/layout/layout_box_model_object.cc:442-460.
    pub fn RecalcVisualOverflow(&mut self) {
        self.CheckIsNotDestroyed();
        if self.IsInline() && self.IsInLayoutNGInlineFormattingContext() {
            debug_assert!(self.HasSelfPaintingLayer());
            let mut cursor = InlineCursor::default();
            let mut inline_context = InlinePaintContext::default();
            cursor.MoveToLayoutObject(self.object_base_mut());
            while cursor.IsNotNull() {
                let mut scoped_items = inline_context.ScopeInlineBoxAncestors(&cursor);
                cursor
                    .Current()
                    .RecalcInkOverflow(&cursor, &mut scoped_items);
                cursor.MoveToNextForSameLayoutObject();
            }
            return;
        }
        self.object_base_mut().RecalcVisualOverflowBase();
    }

    // cpp: layoutng/internal/layout_box_model_lifecycle.cc:82-87
    pub fn ImageChanged(&mut self, _image: *const c_void, _defer: CanDeferInvalidation) {
        std::process::abort();
    }
}
