use super::*;
use crate::hit_testing_unit::cursor::ResidentCursorError;

// Kept: hit tests over borrowed resident frame views are an independent capability.
pub trait IHitTestingEngine: 'static {
    /// The same traversal used by page queries, lent to input and selection.
    fn Traversal(&self) -> &Rc<interaction_hit_testing::HitTestEngines>;
    // A hit node can outlive this query and must retain the position service.
    fn EditingPositions(
        &self,
        _frame: &Interaction<'_>,
    ) -> Option<Rc<dyn crate::embedder::editing::ResidentEditingPositionQueries>> {
        None
    }
    fn Attach(&self, _ctx: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn ScrollableContainerAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError>;
    fn NodesAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError>;
    fn VisualNodeAtPoint(
        &self,
        view: &interaction_hit_testing::frame::FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError>;
    fn CaretPositionAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError>;
    fn BlockBoundsAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError>;
    fn FrameScrollContainer(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<foundation::CompositorElementId>, InteractionError>;
}

pub use interaction_hit_testing::HitTestingEngine;

impl crate::queries::PageQuery<'_> {
    pub fn ScrollableContainerAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
        match &self.0.components.hit_testing {
            Some(engine) => engine.ScrollableContainerAt(root, point_in_viewport),
            None => Ok(None),
        }
    }
    pub fn NodesAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError> {
        match &self.0.components.hit_testing {
            Some(engine) => engine.NodesAtPoint(frame, point, list_based),
            None => Ok(Vec::new()),
        }
    }
    pub fn VisualNodeAtPoint(
        &self,
        view: &interaction_hit_testing::frame::FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError> {
        match &self.0.components.hit_testing {
            Some(engine) => engine.VisualNodeAtPoint(view, point),
            None => Ok(None),
        }
    }
    pub fn CaretPositionAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError> {
        match &self.0.components.hit_testing {
            Some(engine) => engine.CaretPositionAtPoint(frame, point),
            None => Ok(None),
        }
    }
    pub fn BlockBoundsAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError> {
        match &self.0.components.hit_testing {
            Some(engine) => engine.BlockBoundsAt(root, point),
            None => Ok(gfx::Rect::default()),
        }
    }
}
