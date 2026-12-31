//! Hit results can outlive their Document. Retain only a weak frame
//! reference and pin the live units for one synchronous query. The caller's
//! selection engine decides whether to prepare Layout or read a view.

use foundation::{Persistent, PhysicalOffset};
use interaction_editing::{
    core::editing::{
        editing_behavior::InteractionTextSettings, local_frame_selection::PageFrameSelection,
    },
    ISelectionGeometry, SelectionHit,
};
use interaction_hit_testing::{
    core::layout::hit_test_result::{CaretPositionQuery, HitTestPositionData},
    frame::{FrameView, LifecycleTarget},
    resident::editing_positions::ResidentEditingPositionQueries,
};
use layout::queries::hit_test::LayoutObject;
use std::rc::{Rc, Weak};

use crate::engine::components::{ISelectionEngine, SelectionGeometry};
use crate::frame::FrameUnits;

impl ISelectionGeometry for SelectionGeometry<'_> {
    fn FrameHost(&self) -> Option<interaction_hit_testing::FrameHostBinding> {
        self.0.frame_host.borrow().clone()
    }

    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        let chrome = self.0.frame_clients.borrow().as_ref()?.chrome.clone();
        chrome.InteractionTextSettings()
    }

    fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>> {
        self.0.editing.FrameSelection()
    }

    fn Endpoints(&self) -> &layout::values::SelectionState {
        self.0.editing.Selections()
    }
}

pub(crate) struct FrameEditingPositions(Weak<FrameUnits>);

impl FrameEditingPositions {
    pub(crate) fn ForFrame(units: &Rc<FrameUnits>) -> Rc<Self> {
        units
            .editing_positions
            .get_or_init(|| Rc::new(Self(Rc::downgrade(units))))
            .clone()
    }

    fn WithSelection<T>(
        &self,
        read: impl FnOnce(&dyn ISelectionEngine, &SelectionGeometry<'_>) -> T,
    ) -> Option<T> {
        let units = self.0.upgrade()?;
        Some(read(
            units.components.selection.as_deref()?,
            &SelectionGeometry(&units),
        ))
    }

    fn Host(&self) -> Option<crate::frame_host::FrameHostBinding> {
        self.0.upgrade()?.frame_host.borrow().clone()
    }

    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        self.Host()?.ReadView(read).ok()
    }
}

impl ResidentEditingPositionQueries for FrameEditingPositions {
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
        if let Some(frame) = self.Host() {
            let _ = frame.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        }
    }
    /// Node::CanStartSelection's locked-ancestor style-tree update
    /// (node.cc:2038-2044).
    fn UpdateSelectionStyleTree(&self, node: u64) {
        if let Some(frame) = self.Host() {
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
            selection.PositionForPoint(geometry, SelectionHit::new(object, point))
        })?
    }
    fn CaretPosition(&self, node: dom::Node, query: CaretPositionQuery) -> Option<HitTestPositionData> {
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
    fn CaretPosition(&self, _: dom::Node, _: CaretPositionQuery) -> Option<HitTestPositionData> {
        None
    }
}
