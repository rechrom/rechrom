// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element_rare_data_vector.h
// (SavedLayerScrollOffset / SetSavedLayerScrollOffset,
// LastRememberedBlockSize / SetLastRememberedBlockSize,
// LastRememberedInlineSize / SetLastRememberedInlineSize,
// GetOutOfFlowData / SetOutOfFlowData, GetAnchorPositionScrollData /
// SetAnchorPositionScrollData), element_rare_data_vector.cc, element.cc
// (Element::SavedLayerScrollOffset, Element::SetLastRememberedInlineSize,
// Element::EnsureAnchorPositionScrollData), node.h (Node::layout_object_,
// SetLayoutObject, GetLayoutObject) and
// core/html/canvas/image_element_base.h (last_painted_image_id_).
//
//! The Element facts Layout and Paint write back onto the DOM node.
//!
//! Blink keeps these on `ElementRareDataVector`, allocated on first use, and
//! core/layout writes them through `Element` while the Element is a `const`
//! borrow of the LayoutObject's `GetNode()` in many callers. Rechrom's
//! Layout borrows the Document arena shared (`&PersistentDocument`) for its
//! lifecycle, so every field here is a `Cell` (or a traced slot behind a
//! `RefCell`) with a Blink-named `&self` setter. The DOM never interprets
//! these values; Layout owns their meaning, as in Blink.
//!
//! `OutOfFlowData` (core/css) and `AnchorPositionScrollData` (core/layout)
//! are types defined above this crate. Their slots are opaque traced GC roots
//! ([`ElementRareDataLayoutSlot`]); `layout_base` owns the typed accessors.

use gfx::Vector2dF;
use foundation::{LayoutUnit, Persistent};
use std::cell::{Cell, RefCell};

/// Blink `ScrollOffset` (gfx::Vector2dF), as core/layout names it.
pub type ScrollOffset = Vector2dF;

/// An opaque traced GC slot for a layout-side object Blink stores in
/// ElementRareDataVector as a `Member<T>` of a type this crate cannot name.
/// The Persistent root keeps the object alive while the element names it,
/// as Element::Trace keeps the Member alive in Blink.
#[derive(Default)]
pub struct ElementRareDataLayoutSlot {
    slot: RefCell<Persistent<()>>,
}

impl ElementRareDataLayoutSlot {
    /// The stored managed object, or null.
    pub fn Get(&self) -> *mut () {
        self.slot.borrow().Get()
    }
    /// Store `object` (a managed layout-heap object, or null to clear).
    pub fn Set(&self, object: *mut ()) {
        self.slot.borrow_mut().Assign(object);
    }
    pub fn Clear(&self) {
        self.slot.borrow_mut().Clear();
    }
}

impl std::fmt::Debug for ElementRareDataLayoutSlot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ElementRareDataLayoutSlot")
            .field("set", &!self.Get().is_null())
            .finish()
    }
}

/// The layout-written part of Blink's ElementRareDataVector.
#[derive(Debug)]
pub struct ElementRareData {
    // element_rare_data_vector.h: last_remembered_block_size_ /
    // last_remembered_inline_size_ (std::optional<LayoutUnit>), written by
    // ResizeObserver's contain-intrinsic-size observation and read by
    // LayoutBox::OverrideIntrinsicContent{Inline,Block}Size.
    last_remembered_inline_size: Cell<Option<LayoutUnit>>,
    last_remembered_block_size: Cell<Option<LayoutUnit>>,
    // element_rare_data_vector.h: saved_layer_scroll_offset_, written by
    // PaintLayerScrollableArea::Dispose and consumed by its constructor
    // (paint_layer_scrollable_area.cc:170-176, 218-220).
    saved_layer_scroll_offset: Cell<ScrollOffset>,
    // MathMLOperatorElement::is_vertical_ lives with the element. Only
    // the selected math package knows the character classification.
    math_operator_is_vertical: std::cell::OnceCell<bool>,
    // image_element_base.h: last_painted_image_id_, updated by ImagePainter.
    last_painted_image_id: Cell<::image_resource::PaintImageId>,
    // element_rare_data_vector.h: Member<OutOfFlowData> (core/css).
    out_of_flow_data: ElementRareDataLayoutSlot,
    // element_rare_data_vector.h: Member<AnchorPositionScrollData>
    // (core/layout).
    anchor_position_scroll_data: ElementRareDataLayoutSlot,
}

impl Default for ElementRareData {
    fn default() -> Self {
        Self {
            last_remembered_inline_size: Cell::new(None),
            last_remembered_block_size: Cell::new(None),
            saved_layer_scroll_offset: Cell::new(ScrollOffset::default()),
            math_operator_is_vertical: std::cell::OnceCell::new(),
            last_painted_image_id: Cell::new(::image_resource::PaintImageId::INVALID),
            out_of_flow_data: ElementRareDataLayoutSlot::default(),
            anchor_position_scroll_data: ElementRareDataLayoutSlot::default(),
        }
    }
}

/// Element::CloneWithoutAttributesAndChildren creates a fresh Element: none of
/// these layout-written facts are copied to a clone.
impl Clone for ElementRareData {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl ElementRareData {
    // Blink core/mathml/mathml_operator_element.cc:76-82,227-233.
    // Changing the token discards the dictionary flags but preserves
    // the first axis. A newly cloned element starts without one.
    pub fn IsVerticalMathOperator(&self, classify: impl FnOnce() -> bool) -> bool {
        *self.math_operator_is_vertical.get_or_init(classify)
    }

    // element.h: Element::LastRememberedInlineSize / LastRememberedBlockSize.
    pub fn LastRememberedInlineSize(&self) -> Option<LayoutUnit> {
        self.last_remembered_inline_size.get()
    }
    pub fn LastRememberedBlockSize(&self) -> Option<LayoutUnit> {
        self.last_remembered_block_size.get()
    }
    // element.cc: Element::SetLastRememberedInlineSize / BlockSize.
    pub fn SetLastRememberedInlineSize(&self, size: Option<LayoutUnit>) {
        self.last_remembered_inline_size.set(size);
    }
    pub fn SetLastRememberedBlockSize(&self, size: Option<LayoutUnit>) {
        self.last_remembered_block_size.set(size);
    }

    // element.cc: Element::SavedLayerScrollOffset / SetSavedLayerScrollOffset.
    pub fn SavedLayerScrollOffset(&self) -> ScrollOffset {
        self.saved_layer_scroll_offset.get()
    }
    pub fn SetSavedLayerScrollOffset(&self, offset: ScrollOffset) {
        self.saved_layer_scroll_offset.set(offset);
    }

    /// ImageElementBase::last_painted_image_id_: store the id ImagePainter
    /// painted and return the previous one (image_element_base.cc:232-248).
    pub fn ReplaceLastPaintedImageId(
        &self,
        id: ::image_resource::PaintImageId,
    ) -> ::image_resource::PaintImageId {
        self.last_painted_image_id.replace(id)
    }
    pub fn LastPaintedImageId(&self) -> ::image_resource::PaintImageId {
        self.last_painted_image_id.get()
    }

    /// The opaque `Member<OutOfFlowData>` slot; layout_base types it.
    pub fn OutOfFlowDataSlot(&self) -> &ElementRareDataLayoutSlot {
        &self.out_of_flow_data
    }
    /// The opaque `Member<AnchorPositionScrollData>` slot; layout_base types
    /// it.
    pub fn AnchorPositionScrollDataSlot(&self) -> &ElementRareDataLayoutSlot {
        &self.anchor_position_scroll_data
    }
}

/// Node::layout_object_ (node.h): the LayoutObject the LayoutTreeBuilder
/// attached for this node. The DOM cannot name LayoutObject (it lives above
/// this crate), so the slot holds an untraced opaque pointer, as Blink's
/// Node::layout_object_ is a raw edge the layout tree owns. Only the
/// LayoutTreeBuilder writes it (attach, and clear on detach/destroy);
/// `layout_base` owns the typed accessor.
#[derive(Default)]
pub struct LayoutObjectSlot {
    object: Cell<Option<std::ptr::NonNull<()>>>,
}

impl LayoutObjectSlot {
    pub fn Get(&self) -> *mut () {
        self.object
            .get()
            .map_or(std::ptr::null_mut(), std::ptr::NonNull::as_ptr)
    }
    pub fn Set(&self, object: *mut ()) {
        self.object.set(std::ptr::NonNull::new(object));
    }
}

/// A cloned Node has no LayoutObject until it is attached.
impl Clone for LayoutObjectSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for LayoutObjectSlot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LayoutObjectSlot")
            .field("object", &self.Get())
            .finish()
    }
}
