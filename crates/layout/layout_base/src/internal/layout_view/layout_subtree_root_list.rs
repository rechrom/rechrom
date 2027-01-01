//! LocalFrameView::ScheduleRelayoutOfSubtree and PerformLayout. In this
//! assembly the resident LayoutView owns the frame's pending native objects,
//! as it does for pending transform, sticky and snap updates.
use super::{LayoutObject, LayoutView};
use crate::internal::block_node::BlockNode;
use crate::internal::layout_box::LayoutBox;
use crate::internal::layout_invalidation_reason;
use crate::physical_box_fragment::PhysicalBoxFragment;
use foundation::{DynamicTo, Member, To, Visitor};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct LayoutSubtreeRootList {
    roots: RefCell<HashMap<usize, Member<LayoutObject>>>,
    performing_layout: Cell<bool>,
}

impl LayoutSubtreeRootList {
    pub(super) fn Trace(&self, visitor: &mut Visitor) {
        for root in self.roots.borrow().values() {
            visitor.Trace(root);
        }
    }
}

impl LayoutView {
    // Chromium core/frame/local_frame_view.cc:1660-1692.
    pub(crate) fn ScheduleRelayoutOfSubtree(&self, root: &LayoutObject) -> bool {
        let list = &self.layout_subtree_root_list_;
        if self.NeedsLayout() || list.performing_layout.get() {
            return false;
        }
        let ptr = std::ptr::from_ref(root).cast_mut();
        list.roots
            .borrow_mut()
            .insert(ptr as usize, Member::from_ptr(ptr));
        true
    }

    pub(crate) fn ClearLayoutSubtreeRoot(&self, object: &LayoutObject) {
        self.layout_subtree_root_list_
            .roots
            .borrow_mut()
            .remove(&(std::ptr::from_ref(object) as usize));
    }
}

impl LayoutObject {
    /// LocalFrameView::NeedsLayout (local_frame_view.cc:1708-1718). The
    /// LayoutView itself stays clean when only a local root needs layout.
    pub fn FrameViewNeedsLayout(&self) -> bool {
        self.NeedsLayout()
            || (self.IsLayoutView() && {
                let view = unsafe { &*To::<LayoutView>(self as *const LayoutObject) };
                !view.layout_subtree_root_list_.roots.borrow().is_empty()
            })
    }

    // DisplayLockUtilities::LockedAncestorPreventingLayout, alongside
    // HasLockedAncestorPreventingPaint.
    fn HasLockedAncestorPreventingLayout(&self) -> bool {
        let mut ancestor = self.Parent();
        while let Some(parent) = unsafe { ancestor.as_ref() } {
            if parent.ChildLayoutBlockedByDisplayLock() {
                return true;
            }
            ancestor = parent.Parent();
        }
        false
    }
}

// The root is owned by the engine's tree throughout synchronous RunLayout.
// Never enqueue roots while layout itself is marking descendants dirty
// (layout_object.cc:1610-1619).
pub(crate) struct PerformLayoutScope(*const LayoutView);

impl PerformLayoutScope {
    pub(crate) fn new(root: &LayoutObject) -> Self {
        let view = DynamicTo::<LayoutView>(root as *const LayoutObject);
        if let Some(view) = unsafe { view.as_ref() } {
            debug_assert!(!view.layout_subtree_root_list_.performing_layout.get());
            view.layout_subtree_root_list_.performing_layout.set(true);
        }
        Self(view)
    }

    // LocalFrameView::LayoutFromRootObject and PerformLayout
    // (local_frame_view.cc:680-716,725-730,775-823).
    pub(crate) fn LayoutSubtrees(&self) -> usize {
        let Some(view) = (unsafe { self.0.as_ref() }) else {
            return 0;
        };
        let list = &view.layout_subtree_root_list_;
        if list.roots.borrow().is_empty() {
            return 0;
        }
        let mut roots = Vec::new();
        let mut spines = HashMap::new();
        for (_, member) in list.roots.borrow_mut().drain() {
            let root = unsafe { &mut *member.Get() };
            if root.WasDestroyedForTreeUpdate()
                || !std::ptr::eq(root.View(), self.0)
                || !root.NeedsLayout()
            {
                continue;
            }
            // A document-wide invalidation supersedes pending local work.
            // Recheck eligibility since a restyle can change the boundary.
            if view.NeedsLayout()
                || root.SelfNeedsFullLayout()
                || !root.IsRelayoutBoundary()
                || root.HasLockedAncestorPreventingLayout()
            {
                root.MarkContainerChainForLayoutWithSchedule(false);
                continue;
            }
            let container = root.ContainingNGBox();
            if unsafe { container.as_ref() }
                .is_some_and(|parent| parent.PhysicalFragmentCount() > 0)
            {
                *spines.entry(container).or_insert(0usize) += 1;
            }
            roots.push((root.Depth(), member, container));
        }
        roots.sort_unstable_by_key(|(depth, _, _)| std::cmp::Reverse(*depth));
        let mut laid_out = 0;
        for (_, member, container) in roots {
            let root = unsafe { &mut *member.Get() };
            if view.NeedsLayout() || root.SelfNeedsFullLayout() {
                root.MarkContainerChainForLayoutWithSchedule(false);
                continue;
            }
            if !root.NeedsLayout() {
                continue;
            }
            let box_ = unsafe { &mut *To::<LayoutBox>(member.Get()) };
            box_.LayoutSubtreeRoot();
            laid_out += 1;
            if let Some(count) = spines.get_mut(&container) {
                *count -= 1;
                if *count == 0 {
                    unsafe { &mut *container }.RebuildFragmentTreeSpine();
                }
            }
            if let Some(parent) = unsafe { box_.Container().as_mut() } {
                parent.SetShouldCheckForPaintInvalidation();
            }
        }
        laid_out
    }
}

impl Drop for PerformLayoutScope {
    fn drop(&mut self) {
        if let Some(view) = unsafe { self.0.as_ref() } {
            view.layout_subtree_root_list_.performing_layout.set(false);
        }
    }
}

impl LayoutBox {
    // Chromium core/layout/layout_box.cc:970-1011. Eligibility guarantees
    // one cached result. Its constraint space belongs to the previous
    // layout, not the document's viewport.
    fn LayoutSubtreeRoot(&mut self) {
        let previous = unsafe { &*self.GetSingleCachedLayoutResult() };
        let space = previous.GetConstraintSpaceForCaching();
        debug_assert_eq!(space.GetWritingMode(), self.StyleRef().GetWritingMode());
        let result = BlockNode::new(self).Layout(
            space,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        let result = unsafe { &*result };
        if self.IsOutOfFlowPositioned() {
            result.CopyMutableOutOfFlowData(previous);
        }
        let old =
            unsafe { &*To::<PhysicalBoxFragment>(previous.GetPhysicalFragment() as *const _) };
        let new = unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _) };
        if old.FirstBaseline() != new.FirstBaseline()
            || old.LastBaseline() != new.LastBaseline()
            || new.HasPropagatedLayoutObjects()
        {
            if let Some(parent) = unsafe { self.ContainingBlock().as_mut() } {
                parent.SetNeedsLayout(&raw const layout_invalidation_reason::kChildChanged);
            }
        }
    }
}
