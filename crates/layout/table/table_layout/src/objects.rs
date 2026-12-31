//! Rust dispatch of the source table subclasses' virtual methods.
#![allow(non_snake_case)]
use crate::{
    table::LayoutTable, caption::LayoutTableCaption,
    cell::LayoutTableCell, column::LayoutTableColumn,
    row::LayoutTableRow, section::LayoutTableSection,
};
use foundation::{OverlayScrollbarClipBehavior, PhysicalOffset, PhysicalRect, PhysicalSize};
use layout_base::internal::{
    layout_block::LayoutBlock,
    layout_block_flow::LayoutBlockFlow,
    layout_box::LayoutBox,
    layout_object::{LayoutObject, LayoutObjectClass, StyleChangeContext},
    layout_object_child_list::LayoutObjectChildList,
    layout_object_factory_set::ITableLayoutObjectEngine,
};
use layout_geometry::geometry::box_strut::{BoxStrut, PhysicalBoxStrut};
use layout_style::style::{computed_style::ComputedStyle, style_difference::StyleDifference};
// All source subclasses embed their immediate base at offset zero; the runtime
// class is checked before selecting the concrete Rust override.
macro_rules! object_mut {
    ($object:expr,$ty:ty) => {
        unsafe { &mut *(($object as *mut LayoutObject).cast::<$ty>()) }
    };
}
macro_rules! box_ref {
    ($object:expr,$ty:ty) => {
        unsafe { &*(($object as *const LayoutBox).cast::<$ty>()) }
    };
}
macro_rules! box_mut {
    ($object:expr,$ty:ty) => {
        unsafe { &mut *(($object as *mut LayoutBox).cast::<$ty>()) }
    };
}
impl ITableLayoutObjectEngine for crate::engine::TableLayoutEngine {
    fn AddChild(
        &self,
        object: &mut LayoutObject,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => object_mut!(object, LayoutTable).AddChild(child, before),
            LayoutObjectClass::TableRow => {
                object_mut!(object, LayoutTableRow).AddChild(child, before)
            }
            LayoutObjectClass::TableSection => {
                object_mut!(object, LayoutTableSection).AddChild(child, before)
            }
            LayoutObjectClass::TableCell | LayoutObjectClass::TableCaption => {
                object_mut!(object, LayoutBlockFlow).AddChildBase(child, before)
            }
            LayoutObjectClass::TableColumn => object.AddChildBase(child, before),
            other => panic!("table virtual called for {other:?}"),
        }
    }
    fn RemoveChild(&self, object: &mut LayoutObject, child: *mut LayoutObject) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => object_mut!(object, LayoutTable).RemoveChild(child),
            LayoutObjectClass::TableRow => object_mut!(object, LayoutTableRow).RemoveChild(child),
            LayoutObjectClass::TableSection => {
                object_mut!(object, LayoutTableSection).RemoveChild(child)
            }
            LayoutObjectClass::TableCell | LayoutObjectClass::TableCaption => {
                object_mut!(object, LayoutBlockFlow).RemoveChildBase(child)
            }
            LayoutObjectClass::TableColumn => object.RemoveChildBase(child),
            other => panic!("table virtual called for {other:?}"),
        }
    }
    fn StyleDidChange(
        &self,
        object: &mut LayoutObject,
        diff: StyleDifference,
        old: *const ComputedStyle,
        new: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => {
                object_mut!(object, LayoutTable).StyleDidChange(diff, old, new, context)
            }
            LayoutObjectClass::TableCaption => {
                object_mut!(object, LayoutTableCaption).StyleDidChange(diff, old, new, context)
            }
            LayoutObjectClass::TableCell => {
                object_mut!(object, LayoutTableCell).StyleDidChange(diff, old, new, context)
            }
            LayoutObjectClass::TableColumn => {
                object_mut!(object, LayoutTableColumn).StyleDidChange(diff, old, new, context)
            }
            LayoutObjectClass::TableRow => {
                object_mut!(object, LayoutTableRow).StyleDidChange(diff, old, new, context)
            }
            LayoutObjectClass::TableSection => {
                object_mut!(object, LayoutTableSection).StyleDidChange(diff, old, new, context)
            }
            other => panic!("table virtual called for {other:?}"),
        }
    }
    fn InsertedIntoTree(&self, object: &mut LayoutObject) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableColumn => {
                object_mut!(object, LayoutTableColumn).InsertedIntoTree()
            }
            _ => object.InsertedIntoTreeBase(),
        }
    }
    fn WillBeRemovedFromTree(&self, object: &mut LayoutObject) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableColumn => {
                object_mut!(object, LayoutTableColumn).WillBeRemovedFromTree()
            }
            LayoutObjectClass::TableCell => {
                object_mut!(object, LayoutTableCell).WillBeRemovedFromTree()
            }
            LayoutObjectClass::TableRow => {
                object_mut!(object, LayoutTableRow).WillBeRemovedFromTree()
            }
            LayoutObjectClass::TableSection => {
                object_mut!(object, LayoutTableSection).WillBeRemovedFromTree()
            }
            _ => object.WillBeRemovedFromTreeBase(),
        }
    }
    fn VirtualChildren(&self, object: &LayoutObject) -> *mut LayoutObjectChildList {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableColumn => {
                unsafe { &*(object as *const LayoutObject).cast::<LayoutTableColumn>() }
                    .VirtualChildren()
            }
            _ => unsafe { &*(object as *const LayoutObject).cast::<LayoutBlock>() }
                .VirtualChildrenBase(),
        }
    }
    fn CreateAnonymous(&self, object: &LayoutBox, parent: *const LayoutObject) -> *mut LayoutBox {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => {
                box_ref!(object, LayoutTable).CreateAnonymousBoxWithSameTypeAs(parent)
            }
            LayoutObjectClass::TableCell => {
                box_ref!(object, LayoutTableCell).CreateAnonymousBoxWithSameTypeAs(parent)
            }
            LayoutObjectClass::TableRow => {
                box_ref!(object, LayoutTableRow).CreateAnonymousBoxWithSameTypeAs(parent)
            }
            LayoutObjectClass::TableSection => {
                box_ref!(object, LayoutTableSection).CreateAnonymousBoxWithSameTypeAs(parent)
            }
            LayoutObjectClass::TableCaption => {
                box_ref!(object, LayoutBlock).CreateAnonymousBoxWithSameTypeAs(parent)
            }
            LayoutObjectClass::TableColumn => object.CreateAnonymousBoxWithSameTypeAsBase(parent),
            other => panic!("table virtual called for {other:?}"),
        }
    }
    fn BorderOutsets(&self, object: &LayoutBox) -> PhysicalBoxStrut {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => box_ref!(object, LayoutTable).BorderOutsets(),
            LayoutObjectClass::TableCell => box_ref!(object, LayoutTableCell).BorderOutsets(),
            _ => object.BorderOutsetsBase(),
        }
    }
    fn PaddingOutsets(&self, object: &LayoutBox) -> PhysicalBoxStrut {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => box_ref!(object, LayoutTable).PaddingOutsets(),
            _ => object.PaddingOutsetsBase(),
        }
    }
    fn StickyContainer(&self, object: &LayoutBox) -> *mut LayoutBlock {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableRow => box_ref!(object, LayoutTableRow).StickyContainer(),
            LayoutObjectClass::TableCell => box_ref!(object, LayoutTableCell).StickyContainer(),
            _ => object.ContainingBlock(),
        }
    }
    fn InvalidateAfterMeasure(&self, object: &LayoutBox) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableCell => {
                box_ref!(object, LayoutTableCell).InvalidateLayoutResultCacheAfterMeasure()
            }
            _ => object.InvalidateLayoutResultCacheAfterMeasureBase(),
        }
    }
    fn IntrinsicBorders(&self, object: &LayoutBox) -> *const BoxStrut {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableCell => {
                box_ref!(object, LayoutTableCell).IntrinsicLogicalWidthsBorderSizes()
            }
            _ => object.IntrinsicLogicalWidthsBorderSizesBase(),
        }
    }
    fn SetIntrinsicBorders(&self, object: &mut LayoutBox, borders: &BoxStrut) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableCell => {
                box_mut!(object, LayoutTableCell).SetIntrinsicLogicalWidthsBorderSizes(borders)
            }
            _ => object.SetIntrinsicLogicalWidthsBorderSizesBase(borders),
        }
    }
    fn StitchedSize(&self, object: &LayoutBox) -> PhysicalSize {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableColumn => box_ref!(object, LayoutTableColumn).StitchedSize(),
            _ => object.StitchedSizeBase(),
        }
    }
    fn PhysicalLocation(&self, object: &LayoutBox) -> PhysicalOffset {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableColumn => {
                box_ref!(object, LayoutTableColumn).PhysicalLocation()
            }
            _ => object.PhysicalLocationBase(),
        }
    }
    fn OverflowClipRect(
        &self,
        object: &LayoutBox,
        behavior: OverlayScrollbarClipBehavior,
    ) -> PhysicalRect {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::Table => box_ref!(object, LayoutTable).OverflowClipRect(behavior),
            _ => object.OverflowClipRectWithBehaviorBase(behavior),
        }
    }
    fn ColSpan(&self, object: &LayoutBox) -> u32 {
        debug_assert_eq!(object.RuntimeClass(), LayoutObjectClass::TableCell);
        box_ref!(object, LayoutTableCell).ColSpan()
    }
    fn ComputedRowSpan(&self, object: &LayoutBox) -> u32 {
        debug_assert_eq!(object.RuntimeClass(), LayoutObjectClass::TableCell);
        box_ref!(object, LayoutTableCell).ComputedRowSpan()
    }
    fn UpdateFromElement(&self, object: &mut LayoutObject) {
        debug_assert!(object.RuntimeClass().IsTableClass());
        match object.RuntimeClass() {
            LayoutObjectClass::TableColumn => {
                object_mut!(object, LayoutTableColumn).UpdateFromElement()
            }
            _ => object.UpdateFromElementBase(),
        }
    }
    fn QuadsInAncestor(
        &self,
        object: &LayoutObject,
        quads: &mut foundation::Vector<gfx::QuadF>,
        ancestor: *const layout_base::internal::layout_box_model_object::LayoutBoxModelObject,
        mode: layout_base::internal::map_coordinates_flags::MapCoordinatesFlags,
        box_type: layout_base::internal::layout_object::BoxQuadType,
    ) {
        if object.RuntimeClass() == LayoutObjectClass::TableColumn {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutTableColumn>() }
                .QuadsInAncestorInternal(quads, ancestor, mode, box_type);
        } else {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutBox>() }
                .QuadsInAncestorInternal(quads, ancestor, mode, box_type);
        }
    }
    fn FocusgroupFacts(
        &self,
        object: &LayoutObject,
    ) -> Option<dom_values::table_focusgroup::TableFocusgroupFacts<*const LayoutObject>> {
        crate::focus::Read(object)
    }
    fn InnerTextRowNeedsNewline(&self, object: &LayoutObject) -> bool {
        crate::table::LayoutInnerTextTableRowNeedsNewline(object)
    }
    fn TextIteratorTableFacts(&self, object: &LayoutObject) -> (bool, bool, bool) {
        crate::table::LayoutTextIteratorTableFacts(object)
    }
    fn InsertTableChild(
        &self,
        parent: &mut LayoutObject,
        child: &mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        crate::insert::InsertTableChild(parent, child, before)
    }
}
