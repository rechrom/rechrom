//! The DOM side of one resident hit-test query: the live document whose
//! Layout the traversal walks, and the services its nodes read
//! (core/dom/node.rs). Native nodes the traversal reaches become DOM node
//! handles here; id-only queries use Layout's existing node index. No lookup
//! directory or node tree is kept.
use std::{rc::Rc, sync::Arc};

use ::layout::values::Node as NativeNode;
use ::layout::result::PaintFragmentCursor;

use super::child_frame_query::PreparedLocalChildFrameQueries;
use super::editing_positions::ResidentEditingPositionQueries;
use crate::core::dom::node::{
    HitTestDiagnostics, InteractionDocument, NodeContext, ResidentCursorCapability,
};
use crate::core::layout::layout_embedded_content_hit_test::ChildFrameView;
use crate::core::layout::native_hit_test::NativeHitTestRequiredPort;

pub struct ResidentDOMNodes<'a> {
    document: InteractionDocument,
    child_frames: &'a dyn PreparedLocalChildFrameQueries,
    context: Rc<NodeContext>,
}
impl<'a> ResidentDOMNodes<'a> {
    pub fn new(
        document: InteractionDocument,
        child_frames: &'a dyn PreparedLocalChildFrameQueries,
        editing_positions: Rc<dyn ResidentEditingPositionQueries>,
        native_paths: Arc<dyn foundation::native_path::NativePathFactory>,
    ) -> Self {
        Self {
            context: NodeContext::new(
                document.clone(),
                Some(editing_positions),
                Some(native_paths),
            ),
            document,
            child_frames,
        }
    }
    pub fn Document(&self) -> &InteractionDocument {
        &self.document
    }
    pub fn Context(&self) -> &Rc<NodeContext> {
        &self.context
    }
    pub fn Diagnostics(&self) -> &Rc<HitTestDiagnostics> {
        &self.context.diagnostics
    }
    /// A capability a node of this query needed and could not get.
    pub fn CheckQuery(&self) -> Result<(), ResidentCursorCapability> {
        self.context.diagnostics.Check()
    }
    /// Layout's node index names the DOM node; the handle is dom::Node.
    pub fn NodeForId(&self, id: u64) -> Option<dom::Node> {
        self.context.NodeForId(id)
    }
    pub fn NodeForNative(&self, native: &NativeNode) -> Option<dom::Node> {
        self.context.NodeForNative(native)
    }

    // Source layout_embedded_content.cc:236: only a genuine absent or remote
    // Frame lacks a LocalFrameView. An iframe tag alone is no Frame.
    pub fn EmbeddedChildFrameView(
        &self,
        native: &NativeNode,
    ) -> Result<ChildFrameView<'_>, NativeHitTestRequiredPort> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document
            .FindNodeById(native.InputId())
            .ok_or(NativeHitTestRequiredPort::EmbeddedContent)?;
        let Some(frame) = document.ContentFrame(index) else {
            return Ok(ChildFrameView::NoLocalFrame);
        };
        if frame.IsRemoteFrame() {
            return Ok(ChildFrameView::NoLocalFrame);
        }
        let frame_identity = frame.Identity();
        // Release the parent's document borrow before entering the prepared
        // child query owner. It only borrows same-local-root resident owners.
        drop(owner);
        self.child_frames
            .ForFrame(frame_identity)
            .map(ChildFrameView::Local)
    }
    pub fn ResolveNode(&self, id: u64) -> Option<dom::Node> {
        self.NodeForId(id)
    }
    pub fn ResolveNativeNode(&self, node: &NativeNode) -> Option<dom::Node> {
        self.NodeForNative(node)
    }
    /// Document::documentElement.
    pub fn DocumentElement(&self) -> Option<dom::Node> {
        let id = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .DocumentElement()
                .map(|index| document.Node(index).Id())?
        };
        self.NodeForId(id)
    }
    /// Whether the layer is represented via a view transition, and whether
    /// its node has a ::view-transition pseudo element.
    pub fn TransitionFacts(&self, cursor: PaintFragmentCursor<'_>) -> (bool, bool) {
        let object = unsafe { cursor.Cursor().GetLayoutObject().as_ref() }
            .expect("resident layer LayoutObject");
        let node = unsafe { object.GetNode().as_ref() }.map(|node| node.InputId());
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let represented =
            document.LayoutObjectRepresentedViaViewTransition(node, object.IsLayoutView());
        let has_pseudo = node
            .and_then(|id| document.FindNodeById(id))
            .is_some_and(|index| {
                document
                    .GeneratedPseudoElement(
                        index,
                        layout_style::style::computed_style_constants::PseudoId::kPseudoIdViewTransition,
                    )
                    .is_some()
            });
        (represented, has_pseudo)
    }
}
