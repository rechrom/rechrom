//! Blink core/page FrameTree as Interaction reaches it: parent, children,
//! owner elements and a nested [`FrameView`] of another frame. The frame tree
//! and its LocalFrame owners live in the embedder (browser); its methods are
//! [`FrameHost`]'s (the one upward trait for the frame's owners).
//!
//! [`FrameTreeChildFrames`] is LayoutEmbeddedContent's child-frame query
//! (layout_embedded_content.cc:236-277 entering the child LayoutView's
//! HitTestNoLifecycleUpdate, layout_view.cc:160-231) over that host.

use super::frame_host::FrameHost;
use super::frame_view::{FrameView, FrameViewError};
use super::InteractionFrameId;
use crate::resident::traversal::HitTestEngines;
use crate::core::layout::{
    hit_test_location::HitTestLocation,
    hit_test_result::HitTestResultRequest,
    layout_embedded_content_hit_test::{
        ChildFrameHitTestResult, LocalChildFrameFacts, LocalChildFrameHitTest,
    },
    native_hit_test::NativeHitTestRequiredPort,
};
use crate::resident::child_frame_query::{
    LocalChildFrameIdentity, PreparedLocalChildFrameQueries,
};
use crate::resident::layout_view_query::{
    PreparedLayoutViewLifecycle, PreparedResidentLayoutView,
};
use crate::resident::query_services::{ResidentDOMNodes, ResidentQueryServices, ResidentQueryViewport};

impl FrameView<'_> {
    /// Node::GetDocument().GetFrame() after a hit that may have crossed a
    /// LocalFrame boundary. Keep local reads on this view. A nested view
    /// must still have the same Document when it lends its layout.
    pub fn ReadNodeOwner<T>(
        &self,
        node: &dom::Node,
        read: impl FnOnce(&FrameView<'_>, usize) -> T,
    ) -> Result<Option<T>, FrameViewError> {
        if let Some(index) = node.Index(self.dom.GetDocument()) {
            return Ok(Some(read(self, index)));
        }
        let Some(frame) = self.tree.FrameOfNode(node) else {
            return Ok(None);
        };
        self.tree.ReadFrameView(frame, |view| {
            let index = node.Index(view.dom.GetDocument())?;
            Some(read(view, index))
        })
    }

    /// Borrow the current document's committed root and SVG resources
    /// together. A nested LayoutView can have layout output before its
    /// paint input is committed. Reject that query before entering the walk.
    /// The caller controls lifecycle admission and the frame's hit cache.
    pub fn WithHitTestGeometry<T>(
        &self,
        read: impl FnOnce(
            layout::result::LayoutOutput<'_>,
            layout::result::PaintFragmentCursor<'_>,
            &FrameTreeChildFrames<'_>,
        ) -> T,
    ) -> Option<T> {
        let output = self.LayoutOutput()?;
        let result = self.LayoutResult()?;
        let cursor = layout::result::PaintFragmentCursor::TryFromHandle(result.Handle())?;
        // LayoutSVGShape resolves paint servers against this frame's tree.
        // Returning from a nested query restores the parent scope.
        let _svg_resources = self.layout.Pointer().SVGResourceQueryScope();
        let child_frames = FrameTreeChildFrames { tree: self.tree };
        Some(read(output, cursor, &child_frames))
    }
}

/// HTMLFrameOwnerElement::ContentFrame: the frame an owner element hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRef {
    /// A LocalFrame of this frame tree.
    Local(InteractionFrameId),
    /// A RemoteFrame (out of this local root).
    Remote,
    /// No content frame.
    None,
}

/// LayoutEmbeddedContent's same-local-root child-frame queries over the
/// frame tree: each child is re-validated by its Document generation and
/// read through a nested [`FrameView`] (no retained frame index).
pub struct FrameTreeChildFrames<'a> {
    pub tree: &'a dyn FrameHost,
}

impl PreparedLocalChildFrameQueries for FrameTreeChildFrames<'_> {
    fn ForFrame<'q>(
        &'q self,
        frame_identity: u64,
        traversal: &'q HitTestEngines,
    ) -> Result<Box<dyn LocalChildFrameHitTest + 'q>, NativeHitTestRequiredPort> {
        let generation = self
            .tree
            .Generation(frame_identity)
            .ok_or(NativeHitTestRequiredPort::LocalChildFrame { frame_identity })?;
        Ok(Box::new(ChildFrameQuery {
            traversal,
            tree: self.tree,
            frame: frame_identity,
            generation,
        }))
    }
}

/// One child LocalFrame's query, valid while the frame keeps the Document
/// generation it was opened for.
struct ChildFrameQuery<'a> {
    traversal: &'a HitTestEngines,
    tree: &'a dyn FrameHost,
    frame: InteractionFrameId,
    generation: u64,
}

impl ChildFrameQuery<'_> {
    fn Required(&self) -> NativeHitTestRequiredPort {
        NativeHitTestRequiredPort::LocalChildFrame {
            frame_identity: self.frame,
        }
    }
    /// The frame still holds the same Document and is attached.
    fn Valid(&self, view: &FrameView<'_>) -> bool {
        view.view.generation == self.generation && view.view.attached
    }
}

impl LocalChildFrameHitTest for ChildFrameQuery<'_> {
    fn Facts(&self) -> Result<LocalChildFrameFacts, NativeHitTestRequiredPort> {
        self.tree
            .ReadFrame(self.frame, |view| {
                self.Valid(view).then(|| LocalChildFrameFacts {
                    should_throttle_rendering: view.view.should_throttle_rendering,
                    has_document: true,
                    is_prepaint_clean: view.IsPrePaintClean(),
                    has_layout_view: view.layout.Pointer().HasLayoutView(),
                })
            })
            .ok()
            .flatten()
            .ok_or_else(|| self.Required())
    }
    fn HitTestNoLifecycleUpdate<'r>(
        &self,
        location: &HitTestLocation,
        request: &HitTestResultRequest<'r, ()>,
    ) -> Result<ChildFrameHitTestResult<'r>, NativeHitTestRequiredPort> {
        let mut outcome: Option<Result<ChildFrameHitTestResult<'r>, NativeHitTestRequiredPort>> =
            None;
        self.tree
            .WithFrame(self.frame, &mut |view| {
                outcome = Some(self.HitTestView(view, location, request));
            })
            .map_err(|_| self.Required())?;
        let result = outcome.ok_or_else(|| self.Required())??;
        // The child must still be the same Document after the query.
        if self.tree.Generation(self.frame) != Some(self.generation) {
            return Err(self.Required());
        }
        Ok(result)
    }
}

impl ChildFrameQuery<'_> {
    fn HitTestView<'r>(
        &self,
        view: &FrameView<'_>,
        location: &HitTestLocation,
        request: &HitTestResultRequest<'r, ()>,
    ) -> Result<ChildFrameHitTestResult<'r>, NativeHitTestRequiredPort> {
        if !self.Valid(view) {
            return Err(self.Required());
        }
        view.WithHitTestGeometry(|_, cursor, child_frames| {
            let layout_view = view
                .layout
                .Pointer()
                .ResidentLayoutView()
                .ok_or_else(|| self.Required())?;
            let nodes = ResidentDOMNodes::new(
                view.document.clone(),
                child_frames,
                view.editing_positions.clone(),
                view.native_paths.clone(),
            );
            // A nested child view's points are already in its own frame space
            // (the parent's LayoutEmbeddedContent converted them).
            let viewport = NestedFrameViewport;
            let services = ResidentQueryServices::new(
                self.traversal, view.paint, cursor, &nodes, &viewport, view.paths,
            );
            let lifecycle = FrameViewLifecycle { view };
            let query = PreparedResidentLayoutView::new(
                layout_view,
                cursor,
                &services,
                &lifecycle,
                view.hit_test,
            )?;
            let hit = query.HitTestNoLifecycleUpdate(location, request)?;
            nodes.CheckQuery().map_err(|_| self.Required())?;
            Ok(hit)
        })
        .ok_or_else(|| self.Required())?
    }
}

/// The nested child's viewport: identity conversions, as the child is
/// reached from its parent's LayoutEmbeddedContent in its own coordinates.
struct NestedFrameViewport;
impl ResidentQueryViewport for NestedFrameViewport {
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
}

/// LocalFrameView's lifecycle facts LayoutView::HitTestNoLifecycleUpdate
/// reads (layout_view.cc:160-231), from the frame's view.
pub struct FrameViewLifecycle<'a, 'v> {
    pub view: &'a FrameView<'v>,
}

impl PreparedLayoutViewLifecycle for FrameViewLifecycle<'_, '_> {
    fn Identity(&self) -> LocalChildFrameIdentity {
        LocalChildFrameIdentity {
            frame: self.view.frame,
            local_root: self.view.view.local_root,
            document_generation: self.view.view.generation,
        }
    }
    fn IsPrePaintClean(&self) -> bool {
        self.view.IsPrePaintClean()
    }
    fn PreparedRevision(&self) -> u64 {
        self.view.view.prepared_revision
    }
    fn DomTreeVersion(&self) -> u64 {
        self.view.dom.GetDocument().DomTreeVersion()
    }
    fn FrameSize(&self) -> Option<gfx::Size> {
        Some(self.view.view.size)
    }
    fn DocumentToFrameOffset(&self) -> foundation::PhysicalOffset {
        -self
            .view
            .layout
            .Pointer()
            .LayoutViewScrolledContentOffset()
            .expect("prepared child LayoutView")
    }
    fn HasActiveUnboundedElements(&self) -> bool {
        // No unbounded activation producer exists; the source feature is
        // disabled, so LayoutView never enters this branch.
        assert!(!foundation::RuntimeEnabledFeatures::UnboundedElementEnabled());
        false
    }
}
