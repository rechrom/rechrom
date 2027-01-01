// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/hit_test_result.cc:203-280,387-394 and
//! core/editing/frame_selection.cc:931-970.
//! The parent prepares the frame before borrowing its current layout.
//! Never hold a view across an update or a second hit test.
use crate::{
    PageFrameSelection, SelectionContainment, SelectionEngine, SelectionHit,
    SelectionPositionContext,
};
use foundation::PhysicalOffset;
use interaction_editing_core::core::editing::editing_behavior::InteractionTextSettings;
use interaction_hit_testing::core::layout::hit_test_result::{
    CaretPositionQuery, HitTestPositionData,
};
use interaction_hit_testing::{
    frame::{IsFrameViewOpen, LifecycleTarget},
    FrameHostBinding,
};
use layout::values::SelectionState;
use std::rc::Rc;

// Kept: the hit node borrows its LocalFrame's current view and text settings.
// A lifecycle update can rebind them, so resolve them again for the read.
pub trait ISelectionGeometry {
    fn FrameHost(&self) -> Option<FrameHostBinding>;
    fn TextSettings(&self) -> Option<InteractionTextSettings>;
    fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>>;
    fn Endpoints(&self) -> &SelectionState;
}

impl SelectionEngine {
    pub fn QueryPositionForPoint(
        &self,
        geometry: &dyn ISelectionGeometry,
        hit: SelectionHit,
    ) -> Option<HitTestPositionData> {
        geometry.WithPosition(hit.node, |ctx| self.geometry.PositionForPoint(ctx, hit))
    }

    pub fn QueryCaretPosition(
        &self,
        geometry: &dyn ISelectionGeometry,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        geometry.WithPosition(node, |ctx| self.geometry.CaretPosition(ctx, node, query))
    }

    /// Resident queries treat unavailable geometry as outside the selection.
    /// Input dispatch retains the error for the event handler.
    pub fn QuerySelectionContains(
        &self,
        geometry: &dyn ISelectionGeometry,
        point: &PhysicalOffset,
    ) -> bool {
        let (Some(frame), Some(settings)) = (geometry.FrameSelection(), geometry.TextSettings())
        else {
            return false;
        };
        self.geometry
            .ContainsPoint(
                SelectionContainment {
                    frame: &frame,
                    settings: &settings,
                },
                point,
            )
            .unwrap_or(false)
    }
    /// FrameSelection::ComputeVisibleSelectionInDOMTree().IsNone() over the
    /// frame's SelectionEditor endpoints.
    pub fn QueryVisibleSelectionInDomTreeIsNone(&self, geometry: &dyn ISelectionGeometry) -> bool {
        let endpoints = geometry.Endpoints();
        endpoints.DOMSelection().is_none()
            && endpoints.Document().is_none()
            && endpoints.ActiveControl().is_none()
    }
}

impl dyn ISelectionGeometry + '_ {
    fn WithPosition(
        &self,
        node: dom::Node,
        read: impl FnOnce(SelectionPositionContext<'_>) -> Option<HitTestPositionData>,
    ) -> Option<HitTestPositionData> {
        self.PrepareLocalRootQuery();
        let settings = self.TextSettings()?;
        let frame = self.FrameSelection()?;
        let view = frame.SelectionView();
        if view.document_root.ArenaId() != node.ArenaId() {
            return None;
        }
        read(SelectionPositionContext::new(
            view.document_root,
            &view.host,
            &settings,
        ))
    }

    /// LayoutView::HitTest's barrier before a resident position query of the
    /// local root (its LocalFrameView at PrePaintClean); a child frame's
    /// query is admitted after its own preparation, and a query made while a
    /// view is open runs under that view's barrier.
    fn PrepareLocalRootQuery(&self) {
        let Some(frame) = self.FrameHost() else {
            return;
        };
        if IsFrameViewOpen() || frame.host.Root() != frame.frame {
            return;
        }
        let _ = frame.UpdateLifecycle(LifecycleTarget::PrePaintClean);
    }
}
