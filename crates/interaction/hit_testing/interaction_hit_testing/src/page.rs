//! Page and widget entry points. Only the caller that owns a lifecycle
//! barrier advances it. Owner reads borrow the current view or a nested child.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/layout/layout_view.cc:123-231, core/dom/tree_scope.cc:246-271.
use crate::{
    core::layout::{hit_test_location::HitTestLocation, hit_test_request::RequestType},
    frame::{FrameView, FrameViewError, LifecycleTarget},
    prepared::{PreparedHitTest, ResidentCursorError, WithPreparedHitTest},
    FragmentHitTestEngine, FrameHostBinding, HitTestEngines, HitTestTraversalEngine,
    IFragmentHitTestEngine, IHitTestTraversalEngine, ITouchAdjustmentEngine, TouchAdjustmentEngine,
};

use std::rc::Rc;

pub struct HitTestingEngine {
    traversal: Rc<HitTestEngines>,
}

impl Default for HitTestingEngine {
    fn default() -> Self {
        Self::new(
            Box::new(HitTestTraversalEngine),
            Box::new(FragmentHitTestEngine),
            Box::new(TouchAdjustmentEngine),
        )
    }
}

#[derive(Debug)]
pub enum FrameScrollError {
    LifecycleNotReady,
    DetachedFrame,
    Query(ResidentCursorError),
}

/// The widget's hit test of the local root `root` (WebFrameWidgetImpl::
/// HitTestResultForRootFramePos / ComputeBlockBound -> EventHandler::
/// PerformHitTest -> LayoutView::HitTest): LayoutView::HitTest first brings
/// the frame view to PrePaintClean (UpdateAllLifecyclePhasesExceptPaint
/// (kHitTest), layout_view.cc:139-151), so a hit test never reads stale
/// FragmentData. `false` when the local root has no laid-out LayoutView,
/// where EventHandler::PerformHitTest leaves the result empty
/// (event_handler.cc:384-387).
fn LayoutViewHitTestBarrier(root: &FrameHostBinding) -> Result<bool, ResidentCursorError> {
    match root.UpdateLifecycle(LifecycleTarget::PrePaintClean) {
        Ok(()) => Ok(true),
        Err(FrameViewError::NoLayout) => Ok(false),
        Err(_) => Err(ResidentCursorError::MissingFrameGeometry),
    }
}

impl HitTestingEngine {
    pub fn new(
        layers: Box<dyn IHitTestTraversalEngine>,
        fragments: Box<dyn IFragmentHitTestEngine>,
        touch: Box<dyn ITouchAdjustmentEngine>,
    ) -> Self {
        Self {
            traversal: Rc::new(HitTestEngines {
                layers,
                fragments,
                touch,
            }),
        }
    }

    /// Retained frame clients share this instance across all input turns.
    pub fn Traversal(&self) -> &Rc<HitTestEngines> {
        &self.traversal
    }

    fn WithResidentQuery<T>(
        &self,
        view: &FrameView<'_>,
        read: impl FnOnce(&PreparedHitTest<'_>) -> Result<T, ResidentCursorError>,
    ) -> Result<T, ResidentCursorError> {
        WithPreparedHitTest(view, Some(self.traversal.as_ref()), read)
            .map_err(|_| ResidentCursorError::PrePaintNotReady)?
    }

    /// WebFrameWidgetImpl::GetScrollableContainerIdAt (widget_input_handler_
    /// manager.cc FindScrollTargetOnMainThread, the compositor's main-thread
    /// hit test): the read-only hit of the local root `root` at `point` into
    /// child frame content, then the first wheel-scrollable area of the hit
    /// node's chain in the frame whose Document holds it (ScrollManager's
    /// ScrollableAreaTraversal). The hit test takes LayoutView::HitTest's
    /// lifecycle barrier itself (`LayoutViewHitTestBarrier`); each frame is
    /// read through one view.
    pub fn ScrollableContainerAt(
        &self,
        root: &FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
        if !LayoutViewHitTestBarrier(root)? {
            // EventHandler::PerformHitTest without a laid-out LayoutView
            // leaves the result empty: GetScrollableContainerId is
            // kInvalidElementId.
            return Ok(None);
        }
        root.ReadView(|view| {
            // WebFrameWidgetImpl::CoreHitTestResultAt (web_frame_widget_impl.cc:3884-3889).
            let point = view
                .ViewportToFrame(point_in_viewport)
                .ok_or(ResidentCursorError::MissingFrameGeometry)?;
            self.WithResidentQuery(view, |query| {
                query.ScrollContainer(HitTestLocation::FromPointF(point))
            })
        })
        .map_err(|_| ResidentCursorError::MissingFrameGeometry)?
    }

    /// TreeScope::HitTestPoint / ElementsFromPoint's LayoutView::HitTest of
    /// `frame` at `point` (CSS pixels of the frame's viewport; tree_scope.cc:
    /// 246-261, 422-436): LayoutView::HitTest's PrePaintClean barrier
    /// (layout_view.cc:123-150), then the read-only, active hit of the
    /// frame's own content, list-based when `list_based`. The hit node ids
    /// in result order; the TreeScope projection is DOM's.
    pub fn NodesAtPoint(
        &self,
        frame: &FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError> {
        frame
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?;
        frame
            .ReadView(|view| {
                self.WithResidentQuery(view, |query| {
                    let mut flags = RequestType::kActive as u32;
                    if list_based {
                        flags |=
                            RequestType::kListBased as u32 | RequestType::kPenetratingList as u32;
                    }
                    let result = query.ReadOnlyPoint(point, flags)?;
                    Ok(if list_based {
                        result
                            .ListBasedTestResult()
                            .iter()
                            .map(|node| node.Id())
                            .collect()
                    } else {
                        result
                            .InnerNode()
                            .map(|node| node.Id())
                            .into_iter()
                            .collect()
                    })
                })
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?
    }

    /// Read-only visual hit after the local root has completed PrePaint.
    /// Do not dispatch input, cross a child frame or force a lifecycle update.
    pub fn VisualNodeAtPoint(
        &self,
        view: &FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError> {
        self.WithResidentQuery(view, |query| {
            let result =
                query.ReadOnlyPoint(point, RequestType::kIgnorePointerEventsNone as u32)?;
            Ok(result.InnerNode().map(|node| node.Id()))
        })
    }

    /// Document::caretRangeFromPoint / caretPositionFromPoint's caret
    /// position of `frame` at `point` (CSS pixels of the frame's viewport):
    /// HitTestInDocument (LayoutView::HitTest after its PrePaintClean
    /// barrier, read-only and active) and HitTestResult::GetPosition
    /// (document.cc caretRangeFromPoint, hit_test_result.cc:203-251). None
    /// when the hit has no position. The position is answered parent
    /// anchored (Position::ParentAnchoredEquivalent): its container node's id
    /// and the offset in it.
    pub fn CaretPositionAtPoint(
        &self,
        frame: &FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError> {
        use crate::core::layout::hit_test_result::HitTestPositionAnchor;
        frame
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)?;
        let result = frame
            .ReadView(|view| {
                self.WithResidentQuery(view, |query| {
                    query.ReadOnlyPoint(point, RequestType::kActive as u32)
                })
            })
            .map_err(|_| ResidentCursorError::MissingFrameGeometry)??;
        let Some(position) = result.GetPosition() else {
            return Ok(None);
        };
        Ok(frame
            .ReadView(|view| {
                let document = view.dom.GetDocument();
                let index = position.IndexIn(document)?;
                let node = position.node.Id();
                match position.anchor {
                    HitTestPositionAnchor::OffsetInAnchor => Some((node, position.offset)),
                    HitTestPositionAnchor::AfterChildren => {
                        Some((node, document.Node(index).Children().len()))
                    }
                    HitTestPositionAnchor::BeforeAnchor | HitTestPositionAnchor::AfterAnchor => {
                        let parent = document.Node(index).Parent()?;
                        let child_index = document
                            .Node(parent)
                            .Children()
                            .iter()
                            .position(|&child| child == index)?;
                        let after =
                            usize::from(position.anchor == HitTestPositionAnchor::AfterAnchor);
                        Some((document.Node(parent).Id(), child_index + after))
                    }
                }
            })
            .ok()
            .flatten())
    }

    /// WebFrameWidgetImpl::ComputeBlockBound (web_frame_widget_impl.cc:616-
    /// 651) at `point` of the local root `root`, read through its view.
    pub fn BlockBoundsAt(
        &self,
        root: &FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError> {
        if !LayoutViewHitTestBarrier(root)? {
            // No hit node: ComputeBlockBound returns gfx::Rect()
            // (web_frame_widget_impl.cc:630-632).
            return Ok(gfx::Rect::default());
        }
        root.ReadView(|view| {
            // The widget has already mapped the tap out of the visual
            // viewport. This is a root-frame point, not a CSSOM point.
            let point = view
                .ConvertFromRootFrame(gfx::PointF::new(point.x as f32, point.y as f32))
                .ok_or(ResidentCursorError::MissingFrameGeometry)?;
            self.WithResidentQuery(view, |query| {
                query.BlockBounds(HitTestLocation::FromPointF(point))
            })
        })
        .map_err(|_| ResidentCursorError::MissingFrameGeometry)?
    }

    /// The per-frame scroll query reports missing fragments separately
    /// from failure of a prepared hit. Both use the same SVG resource lease.
    pub fn FrameScrollContainer(
        &self,
        binding: &FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<foundation::CompositorElementId>, FrameScrollError> {
        binding
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(|_| FrameScrollError::LifecycleNotReady)?;
        binding
            .ReadView(|view| {
                WithPreparedHitTest(view, Some(self.traversal.as_ref()), |query| {
                    query.ScrollContainer(query.CSSLocation(point))
                })
            })
            .map_err(|_| FrameScrollError::DetachedFrame)?
            .map_err(|_| FrameScrollError::LifecycleNotReady)?
            .map_err(FrameScrollError::Query)
    }
}
