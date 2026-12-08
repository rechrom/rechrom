//! Blink core/page FrameTree as Interaction reaches it: parent, children,
//! owner elements and a nested [`FrameView`] of another frame. The frame tree
//! and its LocalFrame owners live in the embedder (browser); this trait is
//! the one small facet it implements for the tree.
//!
//! [`FrameTreeChildFrames`] is LayoutEmbeddedContent's child-frame query
//! (layout_embedded_content.cc:236-277 entering the child LayoutView's
//! HitTestNoLifecycleUpdate, layout_view.cc:160-231) over that facet.

use super::frame_view::{FrameView, FrameViewError};
use super::InteractionFrameId;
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

/// The Page's FrameTree seen from Interaction (frame_tree.h, frame.h,
/// html_frame_owner_element.h).
// Kept: embedder service (core/frame FrameTree and the LocalFrame owners live
// in browser).
pub trait FrameTreeView {
    /// Page::MainFrame (the local root).
    fn Root(&self) -> InteractionFrameId;
    /// Frame::Tree().Parent(); None for the main frame or a detached frame.
    fn Parent(&self, frame: InteractionFrameId) -> Option<InteractionFrameId>;
    /// Frame::Tree() children in tree order.
    fn Children(&self, frame: InteractionFrameId) -> Vec<InteractionFrameId>;
    /// Frame::DeprecatedLocalOwner: the HTMLFrameOwnerElement of `frame` in
    /// its parent's Document (its node handle).
    fn OwnerElement(&self, frame: InteractionFrameId) -> Option<dom::Node>;
    /// HTMLFrameOwnerElement::ContentFrame of `owner` (a node of the
    /// Document of `parent`).
    fn ContentFrame(&self, parent: InteractionFrameId, owner: &dom::Node) -> FrameRef;
    /// The frame's current Document generation (bumped when its Document is
    /// replaced); None once the frame left the tree.
    fn Generation(&self, frame: InteractionFrameId) -> Option<u64>;
    /// Lends `frame`'s [`FrameView`] for one nested read (a child-frame
    /// descent, a conversion through the parent view). Shared borrows only;
    /// `Busy` when an owner is borrowed mutably up the stack.
    fn WithFrame(
        &self,
        frame: InteractionFrameId,
        read: &mut dyn FnMut(&FrameView<'_>),
    ) -> Result<(), FrameViewError>;
}

impl dyn FrameTreeView + '_ {
    /// [`FrameTreeView::WithFrame`] returning the closure's value.
    pub fn ReadFrame<T>(
        &self,
        frame: InteractionFrameId,
        read: impl FnOnce(&FrameView<'_>) -> T,
    ) -> Result<T, FrameViewError> {
        let mut read = Some(read);
        let mut value = None;
        self.WithFrame(frame, &mut |view| {
            if let Some(read) = read.take() {
                value = Some(read(view));
            }
        })?;
        value.ok_or(FrameViewError::Detached)
    }
}

/// LayoutEmbeddedContent's same-local-root child-frame queries over the
/// frame tree: each child is re-validated by its Document generation and
/// read through a nested [`FrameView`] (no retained frame index).
pub struct FrameTreeChildFrames<'a> {
    pub tree: &'a dyn FrameTreeView,
}

impl PreparedLocalChildFrameQueries for FrameTreeChildFrames<'_> {
    fn ForFrame(
        &self,
        frame_identity: u64,
    ) -> Result<Box<dyn LocalChildFrameHitTest + '_>, NativeHitTestRequiredPort> {
        let generation = self
            .tree
            .Generation(frame_identity)
            .ok_or(NativeHitTestRequiredPort::LocalChildFrame { frame_identity })?;
        Ok(Box::new(ChildFrameQuery {
            tree: self.tree,
            frame: frame_identity,
            generation,
        }))
    }
}

/// One child LocalFrame's query, valid while the frame keeps the Document
/// generation it was opened for.
struct ChildFrameQuery<'a> {
    tree: &'a dyn FrameTreeView,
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
        let result = view.LayoutResult().ok_or_else(|| self.Required())?;
        let cursor = result.PaintCursor();
        let layout_view = view
            .layout
            .Pointer()
            .ResidentLayoutView()
            .ok_or_else(|| self.Required())?;
        view.LayoutOutput().ok_or_else(|| self.Required())?;
        let child_frames = FrameTreeChildFrames { tree: view.tree };
        let nodes = ResidentDOMNodes::new(
            view.document.clone(),
            &child_frames,
            view.editing_positions.clone(),
            view.native_paths.clone(),
        );
        // A nested child view's points are already in its own frame space
        // (the parent's LayoutEmbeddedContent converted them).
        let viewport = NestedFrameViewport;
        let services = ResidentQueryServices::new(view.paint, cursor, &nodes, &viewport, view.paths);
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
