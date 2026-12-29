//! Document's original rendering lifecycle, independent of engine placement.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/dom/document_lifecycle.h:60-93,191-218; .cc:65-190,228-255.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The frame view that runs this Document's rendering lifecycle.
/// Document::UpdateStyleAndLayoutTree, UpdateStyleAndLayout and
/// UpdateStyleAndLayoutForNode (core/dom/document.cc) drive Style and Layout
/// through the frame's LocalFrameView; `dom_node` sits below both engines, so
/// the Page installs its frame view here when it binds the Document.
// Kept: embedder service (the Page's LocalFrameView runs Style and Layout).
#[allow(non_snake_case)]
pub trait DocumentUpdateHost {
    /// Document::UpdateStyleAndLayoutTree.
    fn UpdateStyleAndLayoutTree(&self);
    /// Document::UpdateStyleAndLayout.
    fn UpdateStyleAndLayout(&self);
    /// Document::UpdateStyleAndLayoutForNode.
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LifecycleState {
    Uninitialized,
    Inactive,
    VisualUpdatePending,
    InStyleRecalc,
    StyleClean,
    InPerformLayout,
    AfterPerformLayout,
    LayoutClean,
    InCompositingInputsUpdate,
    CompositingInputsClean,
    InPrePaint,
    PrePaintClean,
    InPaint,
    PaintClean,
    Stopping,
    Stopped,
}

pub struct DocumentLifecycle {
    pub(crate) document_node_id: Cell<u64>,
    state: Cell<LifecycleState>,
    no_transition_count: Cell<u32>,
    style_version: Cell<u64>,
    update_host: RefCell<Option<Rc<dyn DocumentUpdateHost>>>,
}
impl DocumentLifecycle {
    /// Document's constructor advances its initially uninitialized lifecycle
    /// to inactive (document.cc:1128), before attaching a LocalFrame.
    pub fn Inactive() -> Self {
        let lifecycle = Self {
            document_node_id: Cell::new(0),
            state: Cell::new(LifecycleState::Uninitialized),
            no_transition_count: Cell::new(0),
            style_version: Cell::new(0),
            update_host: RefCell::new(None),
        };
        lifecycle.AdvanceTo(LifecycleState::Inactive);
        lifecycle
    }
    pub fn GetState(&self) -> LifecycleState {
        self.state.get()
    }
    pub fn IsActive(&self) -> bool {
        self.GetState() > LifecycleState::Inactive && self.GetState() < LifecycleState::Stopping
    }
    pub fn AdvanceTo(&self, next: LifecycleState) {
        debug_assert_eq!(
            self.no_transition_count.get(),
            0,
            "DocumentLifecycle transition disallowed by source hit-test scope"
        );
        debug_assert!(
            self.CanAdvanceTo(next),
            "invalid document lifecycle {:?} -> {:?}",
            self.GetState(),
            next
        );
        self.state.set(next);
    }
    /// DocumentLifecycle::AdvanceTo for an owner that runs one phase of a
    /// lifecycle another owner may not have started: PrePaint and Paint
    /// advance the Document they paint (LocalFrameView::
    /// RunPrePaintLifecyclePhase / RunPaintLifecyclePhase,
    /// local_frame_view.cc:2884-2937, 3137-3242) only when the transition is
    /// valid, so an isolated or inactive Document (an SVG image's, a test
    /// fixture's) keeps its state. Returns whether the state advanced.
    pub fn TryAdvanceTo(&self, next: LifecycleState) -> bool {
        if self.no_transition_count.get() != 0 || !self.CanAdvanceTo(next) {
            return false;
        }
        self.state.set(next);
        true
    }
    pub fn EnsureStateAtMost(&self, next: LifecycleState) {
        debug_assert_eq!(
            self.no_transition_count.get(),
            0,
            "DocumentLifecycle rewind disallowed by source hit-test scope"
        );
        use LifecycleState::*;
        debug_assert!(matches!(
            next,
            VisualUpdatePending | StyleClean | LayoutClean
        ));
        if self.GetState() <= next {
            return;
        }
        debug_assert!(
            self.CanRewind(),
            "cannot rewind document lifecycle {:?} -> {:?}",
            self.GetState(),
            next
        );
        self.state.set(next);
    }
    /// ScheduleLayoutTreeUpdate rewinds completed rendering state. Changes
    /// during an owning lifecycle pass are consumed by that pass's dirty bits.
    pub fn ScheduleVisualUpdate(&self) {
        // Document::ScheduleLayoutTreeUpdate: one source scheduling transition,
        // not one increment for each invalidation while an update is pending.
        if self.CanRewind() && self.GetState() > LifecycleState::VisualUpdatePending {
            self.EnsureStateAtMost(LifecycleState::VisualUpdatePending);
            self.style_version
                .set(self.style_version.get().wrapping_add(1));
            use browser_tracing::timeline as tl;
            tl::instant(tl::DETAIL, "ScheduleStyleRecalculation", &|| {
                tl::json!({"data":{"frame":tl::frame().id.to_string()}})
            });
        }
    }
    /// The frame view LocalFrame::SetView attaches (the Page, for this Document).
    /// The host holds only weak references to its frame, so owning it here
    /// makes no cycle.
    pub fn SetUpdateHost(&self, host: Rc<dyn DocumentUpdateHost>) {
        *self.update_host.borrow_mut() = Some(host);
    }
    fn UpdateHost(&self) -> Option<Rc<dyn DocumentUpdateHost>> {
        self.update_host.borrow().clone()
    }
    /// Document::UpdateStyleAndLayoutTree; no-op without a live frame view.
    pub fn UpdateStyleAndLayoutTree(&self) {
        if let Some(host) = self.UpdateHost() {
            host.UpdateStyleAndLayoutTree();
        }
    }
    /// Document::UpdateStyleAndLayout; no-op without a live frame view.
    pub fn UpdateStyleAndLayout(&self) {
        if let Some(host) = self.UpdateHost() {
            host.UpdateStyleAndLayout();
        }
    }
    /// Document::UpdateStyleAndLayoutForNode; no-op without a live frame view.
    pub fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        if let Some(host) = self.UpdateHost() {
            host.UpdateStyleAndLayoutForNode(node_id);
        }
    }
    pub fn StyleVersion(&self) -> u64 {
        self.style_version.get()
    }
    // LocalFrameView::ScheduleRelayout / ScheduleRelayoutOfSubtree.
    pub fn TraceInvalidateLayout(node_id: u64) {
        use browser_tracing::timeline as tl;
        tl::instant(tl::DETAIL, "InvalidateLayout", &|| {
            tl::json!({"data":{"frame":tl::frame().id.to_string(),"nodeId":node_id}})
        });
    }
    pub fn ScheduleLayout(&self) {
        if self.CanRewind() {
            Self::TraceInvalidateLayout(self.document_node_id.get());
            self.EnsureStateAtMost(LifecycleState::StyleClean);
        }
    }
    fn CanRewind(&self) -> bool {
        use LifecycleState::*;
        matches!(
            self.GetState(),
            StyleClean
                | AfterPerformLayout
                | LayoutClean
                | CompositingInputsClean
                | PrePaintClean
                | PaintClean
        )
    }
    fn CanAdvanceTo(&self, next: LifecycleState) -> bool {
        use LifecycleState::*;
        if next == Stopping {
            return true;
        }
        match self.GetState() {
            Uninitialized => next == Inactive,
            Inactive => next == StyleClean,
            VisualUpdatePending => matches!(
                next,
                InStyleRecalc | InPerformLayout | InCompositingInputsUpdate
            ),
            InStyleRecalc => next == StyleClean,
            StyleClean => matches!(
                next,
                InStyleRecalc
                    | InPerformLayout
                    | StyleClean
                    | LayoutClean
                    | InCompositingInputsUpdate
            ),
            InPerformLayout => next == AfterPerformLayout,
            AfterPerformLayout => matches!(next, InPerformLayout | LayoutClean),
            LayoutClean => matches!(
                next,
                InStyleRecalc
                    | InPerformLayout
                    | LayoutClean
                    | StyleClean
                    | InCompositingInputsUpdate
                    | InPrePaint
            ),
            InCompositingInputsUpdate => next == CompositingInputsClean,
            CompositingInputsClean => {
                matches!(next, InStyleRecalc | InCompositingInputsUpdate | InPrePaint)
            }
            InPrePaint => next == PrePaintClean,
            PrePaintClean => matches!(
                next,
                InPaint | InStyleRecalc | InCompositingInputsUpdate | InPrePaint
            ),
            InPaint => next == PaintClean,
            PaintClean => matches!(
                next,
                InStyleRecalc | CompositingInputsClean | InPrePaint | InPaint
            ),
            Stopping => next == Stopped,
            Stopped => false,
        }
    }
}

/// DocumentLifecycle::DisallowTransitionScope, h:117-136. The same Rc owner
/// permits a synchronous query guard without retaining a RefCell document borrow.
pub struct DisallowTransitionScope {
    owner: std::rc::Rc<DocumentLifecycle>,
}
impl DocumentLifecycle {
    pub fn DisallowTransition(self: &std::rc::Rc<Self>) -> DisallowTransitionScope {
        self.no_transition_count.set(
            self.no_transition_count
                .get()
                .checked_add(1)
                .expect("lifecycle scope count overflow"),
        );
        DisallowTransitionScope {
            owner: self.clone(),
        }
    }
}
impl Drop for DisallowTransitionScope {
    fn drop(&mut self) {
        self.owner.no_transition_count.set(
            self.owner
                .no_transition_count
                .get()
                .checked_sub(1)
                .expect("balanced lifecycle scope"),
        );
    }
}
