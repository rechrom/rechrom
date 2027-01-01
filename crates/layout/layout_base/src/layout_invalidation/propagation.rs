//! Invalidation propagation over the LayoutObject tree.
//!
//! The ancestor and descendant walks behind LayoutObject's dirty-bit setters
//! (core/layout/layout_object.cc MarkContainerChainForLayout,
//! SetNeedsCollectInlines, InvalidateIntrinsicLogicalWidths,
//! SetShouldCheckForPaintInvalidation, ...). Each walk stays out of line so a
//! sampling profiler attributes it to invalidation; the LayoutObject methods
//! in `internal::layout_tree_invalidation` and
//! `internal::layout_geometry_invalidation` call them.

use crate::internal::layout_object::{LayoutObject, MarkingBehavior};

fn NonNull(object: *mut LayoutObject) -> Option<*mut LayoutObject> {
    (!object.is_null()).then_some(object)
}

fn Parent(object: *mut LayoutObject) -> Option<*mut LayoutObject> {
    NonNull(unsafe { &*object }.Parent())
}

fn Container(object: *mut LayoutObject) -> Option<*mut LayoutObject> {
    NonNull(unsafe { &*object }.Container())
}

fn ContainingBlock(object: *mut LayoutObject) -> Option<*mut LayoutObject> {
    NonNull(unsafe { &*object }.ContainingBlock() as *mut LayoutObject)
}

fn IsOutOfFlowPositioned(object: *mut LayoutObject) -> bool {
    unsafe { &*object }.StyleRef().HasOutOfFlowPosition()
}

// cpp: layoutng/internal/layout_tree_invalidation.cc:66-71
#[inline(never)]
pub fn propagate_may_contain_anchor(start: *mut LayoutObject) -> usize {
    let mut marked = 0;
    let mut current = Some(start);
    while let Some(object) = current {
        if unsafe { &*object }.MayContainAnchor() {
            break;
        }
        unsafe { &mut *object }.SetSelfMayContainAnchor();
        marked += 1;
        current = Parent(object);
    }
    marked
}

// cpp: layoutng/internal/layout_tree_invalidation.cc:137-154
#[inline(never)]
pub fn propagate_needs_collect_inlines(start: *mut LayoutObject) -> usize {
    let mut marked = 0;
    let mut current = Some(start);
    while let Some(object) = current {
        if unsafe { &*object }.NeedsCollectInlines() {
            break;
        }
        unsafe { &mut *object }.SetNeedsCollectInlinesFlag(true);
        marked += 1;
        if !unsafe { &*object }.IsLayoutInline() {
            break;
        }
        current = Parent(object);
    }
    marked
}

// cpp: layoutng/internal/layout_tree_invalidation.cc:207-227
#[inline(never)]
pub fn propagate_intrinsic_widths_dirty(source: *mut LayoutObject) -> usize {
    let mut marked = 0;
    let mut current = Container(source);
    while let Some(object) = current {
        if unsafe { &*object }.IntrinsicLogicalWidthsDirty()
            && !crate::internal::layout_tree_invalidation::ShouldInvalidateBeyond(unsafe {
                &*object
            })
        {
            break;
        }
        let container = Container(object);
        if container.is_none() && !unsafe { &*object }.IsLayoutView() {
            break;
        }
        unsafe { &mut *object }
            .bitfields_
            .layout_invalidation_
            .set_intrinsic_logical_widths_dirty(true);
        marked += 1;
        if IsOutOfFlowPositioned(object) {
            break;
        }
        current = container;
    }
    marked
}

/// Mark the nearest container chain for either full-child or simplified
/// layout. Out-of-flow descendants jump to their containing block and switch
/// the remainder of the chain to simplified layout.
// cpp: layoutng/internal/layout_object_core_services.cc:232-260
#[inline(never)]
pub fn propagate_container_chain_for_layout(start: *mut LayoutObject) -> usize {
    propagate_container_chain_for_layout_with_schedule(start, true)
}

// Chromium layout_object.cc:1606-1679.
#[inline(never)]
pub(crate) fn propagate_container_chain_for_layout_with_schedule(
    start: *mut LayoutObject,
    schedule_relayout: bool,
) -> usize {
    let mut marked = 0;
    let mut current = Container(start);
    let mut last = start;
    let mut simplified = unsafe { &*start }.NeedsSimplifiedLayoutOnly();
    while let Some(mut object) = current {
        if unsafe { &*object }.SelfNeedsFullLayout() {
            break;
        }
        let mut container = Container(object);
        if !unsafe { &*last }.IsTextOrSVGChild() && IsOutOfFlowPositioned(last) {
            let Some(containing_block) = ContainingBlock(last) else {
                break;
            };
            object = containing_block;
            container = Container(object);
            simplified = true;
        }
        let current_object = unsafe { &mut *object };
        if simplified {
            if current_object.NeedsSimplifiedLayout() {
                break;
            }
            current_object.SetNeedsSimplifiedLayout(true);
        } else {
            if current_object.ChildNeedsFullLayout() {
                break;
            }
            current_object.SetChildNeedsFullLayout(true);
        }
        marked += 1;
        current_object.MarkSelfPaintingLayerForVisualOverflowRecalc();
        // A relayout root itself must be dirty. Its clean ancestors are
        // updated through the fragment spine after all its siblings finish.
        if schedule_relayout && current_object.IsRelayoutBoundary() {
            if let Some(view) = unsafe { current_object.View().as_ref() } {
                if view.ScheduleRelayoutOfSubtree(current_object) {
                    break;
                }
            }
        }
        last = object;
        current = container;
    }
    marked
}

// cpp: layoutng/internal/layout_tree_invalidation.cc:73-89
#[inline(never)]
pub fn propagate_inside_multicol(root: *mut LayoutObject, inside_multicol: bool) -> usize {
    let mut updated = 0;
    let mut current = Some(root);
    while let Some(object) = current {
        let object_ref = unsafe { &mut *object };
        let was_inside_multicol = object_ref.IsInsideMulticol();
        object_ref.SetIsInsideMulticol(inside_multicol);
        updated += 1;
        current = if inside_multicol == was_inside_multicol || object_ref.IsMulticolContainer() {
            NonNull(object_ref.NextInPreOrderAfterChildren(unsafe { &*root }))
        } else {
            NonNull(object_ref.NextInPreOrder(unsafe { &*root }))
        };
    }
    updated
}

// cpp: layoutng/internal/layout_tree_invalidation.cc:91-103
#[inline(never)]
pub fn propagate_subtree_change_listener(root: *mut LayoutObject, value: bool) -> usize {
    fn visit(object: *mut LayoutObject, value: bool) -> usize {
        let bitfields = &mut unsafe { &mut *object }.bitfields_;
        if bitfields.subtree_change_listener_registered_ == value {
            return 0;
        }
        bitfields.subtree_change_listener_registered_ = value;
        let mut updated = 1;
        let mut child = NonNull(unsafe { &*object }.SlowFirstChild());
        while let Some(current) = child {
            updated += visit(current, value);
            child = NonNull(unsafe { &*current }.NextSibling());
        }
        updated
    }

    visit(root, value)
}

/// Mark a layout-caused paint invalidation and propagate the distinct
/// descendant-layout bit through ancestors until an existing proof is found.
// cpp: layoutng/internal/layout_geometry_invalidation.cc:72-94
#[inline(never)]
pub fn propagate_layout_paint_invalidation(source: *mut LayoutObject) -> usize {
    let source_ref = unsafe { &mut *source };
    if source_ref.ShouldCheckLayoutForPaintInvalidation() {
        debug_assert!(source_ref.ShouldCheckForPaintInvalidation());
        return 0;
    }
    source_ref.bitfields_.should_check_for_paint_invalidation_ = true;
    source_ref
        .bitfields_
        .should_check_layout_for_paint_invalidation_ = true;
    let mut marked = 1;
    let mut ancestor = Parent(source);
    while let Some(object) = ancestor {
        let object_ref = unsafe { &mut *object };
        if object_ref.DescendantShouldCheckLayoutForPaintInvalidation() {
            break;
        }
        object_ref.bitfields_.should_check_for_paint_invalidation_ = true;
        object_ref
            .bitfields_
            .descendant_should_check_layout_for_paint_invalidation_ = true;
        marked += 1;
        ancestor = Parent(object);
    }
    marked
}

/// Mark a paint-only invalidation. Ancestors need only the aggregate paint
/// check bit, so propagation stops at the first already-marked object.
// cpp: layoutng/internal/layout_geometry_invalidation.cc:96-108
#[inline(never)]
pub fn propagate_paint_invalidation(source: *mut LayoutObject) -> usize {
    let mut marked = 0;
    let mut current = Some(source);
    while let Some(object) = current {
        let object_ref = unsafe { &mut *object };
        if object_ref.ShouldCheckForPaintInvalidation() {
            break;
        }
        object_ref.bitfields_.should_check_for_paint_invalidation_ = true;
        marked += 1;
        current = Parent(object);
    }
    marked
}

/// Mark the parent-to-containing-block path after a spanner or out-of-flow
/// positioning change. Intermediate containers are marked locally; the
/// containing block performs the ordinary container-chain propagation.
// cpp: layoutng/internal/layout_tree_invalidation.cc:156-188
#[inline(never)]
pub fn propagate_spanner_or_oof_parent_change(source: *mut LayoutObject) -> usize {
    let Some(mut current) = Parent(source) else {
        return 0;
    };
    let containing_block = ContainingBlock(source);
    let mut marked = 0;
    while Some(current) != containing_block {
        unsafe { &mut *current }.SetChildNeedsLayoutWithBehavior(MarkingBehavior::kMarkOnlyThis);
        marked += 1;
        let Some(container) = Container(current) else {
            return marked;
        };
        current = container;
    }
    if let Some(containing_block) = containing_block {
        unsafe { &mut *containing_block }.SetChildNeedsLayout();
        marked += 1;
    }
    marked
}
