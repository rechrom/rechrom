//! The frame editing owner a hit node reaches through
//! Node::GetDocument().GetFrame() (`FrameView::editing_positions`):
//! LayoutObject::PositionForPoint and the caret positions of
//! hit_test_result.cc:203-280, FrameSelection::Contains
//! (hit_test_result.cc:387-394) and the frame queries EventHandler's cursor
//! selection makes (event_handler.cc:573-854). The frame's EditingUnit owners
//! answer them over the frame's FrameHost: the lifecycle door first (outside
//! any view), then one borrowed FrameView per read. Results are DOM position
//! values and geometry; no Layout loan outlives a read.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/layout/hit_test_result.cc, core/editing/frame_selection.cc,
//! core/input/event_handler.cc, core/frame/local_frame_view.cc
//! VisibleContentRect.
use foundation::{Persistent, PhysicalOffset};
use interaction_editing_core::core::editing::editing_behavior::InteractionTextSettings;
use interaction_editing_core::core::editing::editing_position_context::resident_editing_positions::{
    QueryCaretPosition, QueryPositionForPoint,
};
use interaction_hit_testing::core::layout::hit_test_result::{
    CaretPositionQuery, HitTestPositionData,
};
use interaction_hit_testing::frame::{FrameView, IsFrameViewOpen, LifecycleTarget};
use layout::queries::hit_test::LayoutObject;

use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use interaction_hit_testing::FrameHostBinding;
use layout::values::SelectionState;
use std::rc::Rc;

use crate::SelectionEngine;

// Kept: the hit node borrows its LocalFrame's current view and text settings.
// A lifecycle update can rebind them, so resolve them again for the read.
pub trait ISelectionGeometry {
    fn FrameHost(&self) -> Option<FrameHostBinding>;
    fn TextSettings(&self) -> Option<InteractionTextSettings>;
    fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>>;
    fn Endpoints(&self) -> &SelectionState;
}

/// One hit in the object's local coordinates. A selection implementation
/// can read the live node identity without retaining a layout owner.
pub struct SelectionHit<'a> {
    object: &'a Persistent<LayoutObject>,
    pub point: &'a PhysicalOffset,
}

impl<'a> SelectionHit<'a> {
    pub fn new(object: &'a Persistent<LayoutObject>, point: &'a PhysicalOffset) -> Self {
        Self { object, point }
    }

    fn Object(&self) -> Option<&LayoutObject> {
        // The hit result roots this object for the entire synchronous call.
        unsafe { self.object.Get().as_ref() }
    }

    pub fn Node(&self) -> Option<dom::Node> {
        self.Object()?.DOMNodeHandle()
    }
}

impl SelectionEngine {
    /// LayoutObject::PositionForPoint on the hit LayoutObject
    /// (hit_test_result.cc:203-251).
    pub fn QueryPositionForPoint(
        &self,
        geometry: &dyn ISelectionGeometry,
        hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        geometry.PrepareLocalRootQuery();
        let settings = geometry.TextSettings()?;
        geometry
            .ReadView(|view| {
                QueryPositionForPoint(
                    view.dom.GetDocument(),
                    view.LayoutOutput()?,
                    hit.Object()?,
                    hit.point,
                    Self::PositionOptions(&settings),
                    &settings.ui_locale,
                )
            })
            .flatten()
    }
    /// HitTestResult's caret positions (hit_test_result.cc:253-280).
    pub fn QueryCaretPosition(
        &self,
        geometry: &dyn ISelectionGeometry,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        geometry.PrepareLocalRootQuery();
        let settings = geometry.TextSettings()?;
        geometry
            .ReadView(|view| {
                QueryCaretPosition(
                    view.dom.GetDocument(),
                    view.LayoutOutput()?,
                    node,
                    query,
                    &settings.ui_locale,
                )
            })
            .flatten()
    }

    /// FrameSelection::Contains (frame_selection.cc): the frame's
    /// FrameSelection hit-tests its LayoutView through its own frame view.
    pub fn QuerySelectionContains(
        &self,
        geometry: &dyn ISelectionGeometry,
        point: &PhysicalOffset,
    ) -> bool {
        let Some(selection) = geometry.FrameSelection() else {
            return false;
        };
        let Some(settings) = geometry.TextSettings() else {
            return false;
        };
        interaction_editing_core::core::editing::frame_selection_positions::ContainsPoint(
            &selection, &settings, *point,
        )
        // A frame whose LayoutView cannot be hit-tested contains no point.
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

    /// LayoutObject::PositionForPoint's options from the editing behavior.
    fn PositionOptions(
        settings: &InteractionTextSettings,
    ) -> layout::values::EditingPositionOptions {
        layout::values::EditingPositionOptions {
            move_caret_to_horizontal_boundary_when_past_top_or_bottom: settings
                .editing_behavior
                .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
            ..Default::default()
        }
    }
}

impl dyn ISelectionGeometry + '_ {
    /// One read of the frame's view (LocalFrame::View()); None before the
    /// frame's FrameHost is bound or once the frame is gone.
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        let frame = self.FrameHost()?;
        frame.ReadView(read).ok()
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
