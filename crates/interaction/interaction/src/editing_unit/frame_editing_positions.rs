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
use interaction_editing::core::editing::editing_behavior::InteractionTextSettings;
use interaction_editing::core::editing::editing_position_context::resident_editing_positions::{
    QueryCaretPosition, QueryPositionForPoint, ResidentEditingPositionQueries,
};
use interaction_hit_testing::core::layout::hit_test_result::{
    CaretPositionQuery, HitTestPositionData,
};
use interaction_hit_testing::frame::{FrameView, IsFrameViewOpen, LifecycleTarget};
use layout::queries::hit_test::LayoutObject;

use super::FrameEditing;
use crate::engine::components::{ISelectionEngine, SelectionGeometry};

/// One hit in the object's local coordinates. A selection implementation
/// can read the live node identity without retaining a layout owner.
pub struct SelectionHit<'a> {
    object: &'a Persistent<LayoutObject>,
    pub point: &'a PhysicalOffset,
}

impl SelectionHit<'_> {
    fn Object(&self) -> Option<&LayoutObject> {
        // The hit result roots this object for the entire synchronous call.
        unsafe { self.object.Get().as_ref() }
    }

    pub fn Node(&self) -> Option<dom::Node> {
        self.Object()?.DOMNodeHandle()
    }
}

impl FrameEditing {
    // A retained hit can outlive the engine. Resolve it before a lifecycle
    // update or a layout read, and keep it alive through listener reentry.
    fn WithSelection<T>(
        &self,
        read: impl FnOnce(&dyn ISelectionEngine, &SelectionGeometry<'_>) -> T,
    ) -> Option<T> {
        let components = self.components.upgrade()?;
        Some(read(
            components.selection.as_deref()?,
            &SelectionGeometry(self),
        ))
    }

    /// LayoutObject::PositionForPoint on the hit LayoutObject
    /// (hit_test_result.cc:203-251).
    pub(crate) fn NativePositionForPoint(
        &self,
        hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        self.PrepareLocalRootQuery();
        let settings = self.TextSettings()?;
        self.ReadView(|view| {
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
    pub(crate) fn NativeCaretPosition(
        &self,
        node: u64,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        self.PrepareLocalRootQuery();
        let settings = self.TextSettings()?;
        self.ReadView(|view| {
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
    pub(crate) fn NativeSelectionContains(&self, point: &PhysicalOffset) -> bool {
        let Some(selection) = self.FrameSelection() else {
            return false;
        };
        let Some(view) = selection.SelectionView() else {
            return false;
        };
        let Some(settings) = self.TextSettings() else {
            return false;
        };
        let has_layout_view = self
            .ReadView(|view| view.LayoutOutput().is_some())
            .unwrap_or(false);
        interaction_editing::core::editing::frame_selection_positions::ContainsPoint(
            selection.clone(),
            selection.DocumentOwner().clone(),
            view.as_ref(),
            settings,
            *point,
            has_layout_view,
        )
        // A frame whose LayoutView cannot be hit-tested contains no point.
        .unwrap_or(false)
    }
    /// FrameSelection::ComputeVisibleSelectionInDOMTree().IsNone() over the
    /// frame's SelectionEditor endpoints.
    pub(crate) fn NativeVisibleSelectionInDomTreeIsNone(&self) -> bool {
        self.selections.DOMSelection().is_none()
            && self.selections.Document().is_none()
            && self.selections.ActiveControl().is_none()
    }

    /// One read of the frame's view (LocalFrame::View()); None before the
    /// frame's FrameHost is bound or once the frame is gone.
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        let frame = self.frame_host.borrow().clone()?;
        frame.ReadView(read).ok()
    }
    /// Page::GetSettings's editing behavior and the UI locale (ChromeClient).
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        let chrome = self.chrome.borrow().clone()?;
        chrome.InteractionTextSettings()
    }
    /// LayoutView::HitTest's barrier before a resident position query of the
    /// local root (its LocalFrameView at PrePaintClean); a child frame's
    /// query is admitted after its own preparation, and a query made while a
    /// view is open runs under that view's barrier.
    fn PrepareLocalRootQuery(&self) {
        let Some(frame) = self.frame_host.borrow().clone() else {
            return;
        };
        if IsFrameViewOpen() || frame.host.Root() != frame.frame {
            return;
        }
        let _ = frame.UpdateLifecycle(LifecycleTarget::PrePaintClean);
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

impl ResidentEditingPositionQueries for FrameEditing {
    /// LocalFrameView::VisibleContentRect(kExcludeScrollbars): the
    /// VisualViewport's visible rect for a scalable main frame, else the
    /// LayoutView scroller's.
    fn VisibleContentRectExcludingScrollbars(&self) -> gfx::RectF {
        self.ReadView(|view| view.VisibleContentRectExcludingScrollbars())
            .flatten()
            .unwrap_or_default()
    }
    fn SelectionContains(&self, point: &PhysicalOffset) -> bool {
        self.WithSelection(|selection, geometry| selection.ContainsPoint(geometry, point))
            .unwrap_or(false)
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        self.WithSelection(|selection, geometry| {
            selection.VisibleSelectionInDomTreeIsNone(geometry)
        })
        .unwrap_or(true)
    }
    /// Document::UpdateStyleAndLayout(DocumentUpdateReason::kCursor).
    fn UpdateCursorStyleAndLayout(&self) {
        if let Some(frame) = self.frame_host.borrow().clone() {
            let _ = frame.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        }
    }
    /// Node::CanStartSelection's locked-ancestor style-tree update
    /// (node.cc:2038-2044).
    fn UpdateSelectionStyleTree(&self, node: u64) {
        if let Some(frame) = self.frame_host.borrow().clone() {
            let _ = frame.UpdateLifecycle(LifecycleTarget::StyleAndLayoutTreeForNode(node));
        }
    }
    fn ContentLocalToRootAncestorPoint(&self, point: gfx::PointF) -> gfx::PointF {
        self.ReadView(|view| {
            let local = view
                .LayoutOutput()?
                .CursorContentLocalToRootAncestorPoint(point);
            Some(view.ConvertToRootFrame(local))
        })
        .flatten()
        .unwrap_or(point)
    }
    fn MapContentRectToRootAncestorSpace(&self, rect: gfx::RectF) -> gfx::RectF {
        self.ReadView(|view| {
            let local = view
                .LayoutOutput()?
                .CursorMapContentRectToRootAncestorSpace(rect);
            Some(view.ConvertToRootFrameRect(local))
        })
        .flatten()
        .unwrap_or(rect)
    }
    fn PositionForPoint(
        &self,
        object: &Persistent<LayoutObject>,
        point: &PhysicalOffset,
    ) -> Option<HitTestPositionData> {
        self.WithSelection(|selection, geometry| {
            selection.PositionForPoint(geometry, SelectionHit { object, point })
        })?
    }
    fn CaretPosition(&self, node: u64, query: CaretPositionQuery) -> Option<HitTestPositionData> {
        self.WithSelection(|selection, geometry| selection.CaretPosition(geometry, node, query))?
    }
}

/// The editing owner of a Document no attached frame Interaction serves (a
/// detached frame): no selection, no geometry, no positions.
pub struct DetachedEditingPositions;

impl ResidentEditingPositionQueries for DetachedEditingPositions {
    fn VisibleContentRectExcludingScrollbars(&self) -> gfx::RectF {
        Default::default()
    }
    fn SelectionContains(&self, _: &PhysicalOffset) -> bool {
        false
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        true
    }
    fn UpdateCursorStyleAndLayout(&self) {}
    fn UpdateSelectionStyleTree(&self, _: u64) {}
    fn ContentLocalToRootAncestorPoint(&self, point: gfx::PointF) -> gfx::PointF {
        point
    }
    fn MapContentRectToRootAncestorSpace(&self, rect: gfx::RectF) -> gfx::RectF {
        rect
    }
    fn PositionForPoint(
        &self,
        _: &Persistent<LayoutObject>,
        _: &PhysicalOffset,
    ) -> Option<HitTestPositionData> {
        None
    }
    fn CaretPosition(&self, _: u64, _: CaretPositionQuery) -> Option<HitTestPositionData> {
        None
    }
}
