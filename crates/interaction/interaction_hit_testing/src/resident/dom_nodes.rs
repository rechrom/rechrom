//! The DOM side of one resident hit-test query: the live document whose
//! Layout the traversal walks, and the services its nodes read
//! (core/dom/node.rs). Native nodes the traversal reaches become DOM node
//! handles here; id-only queries use Layout's existing node index. No lookup
//! directory or node tree is kept.
use std::{rc::Rc, sync::Arc};

use ::layout::input::Node as NativeNode;
use ::layout::output::LayoutOutput;
use ::layout::paint::PaintFragmentCursor;
use foundation::Persistent;

use super::child_frame_query::PreparedLocalChildFrameQueries;
use super::editing_positions::ResidentEditingPositionQueries;
use crate::core::dom::node::{
    HitTestDiagnostics, InteractionDocument, Node, NodeContext, HitTestNode,
    ResidentCursorCapability,
};
use crate::core::layout::layout_embedded_content_hit_test::ChildFrameView;
use crate::core::layout::native_hit_test::NativeHitTestRequiredPort;

pub struct ResidentDOMNodes<'a> {
    document: InteractionDocument,
    layout: LayoutOutput<'a>,
    fragments: PaintFragmentCursor<'a>,
    child_frames: &'a dyn PreparedLocalChildFrameQueries,
    context: Rc<NodeContext>,
}
impl<'a> ResidentDOMNodes<'a> {
    pub fn new(
        document: InteractionDocument,
        layout: LayoutOutput<'a>,
        fragments: PaintFragmentCursor<'a>,
        child_frames: &'a dyn PreparedLocalChildFrameQueries,
        editing_positions: Rc<dyn ResidentEditingPositionQueries>,
        native_paths: Arc<dyn foundation::native_path::NativePathFactory>,
    ) -> Self {
        Self {
            document,
            layout,
            fragments,
            child_frames,
            context: NodeContext::new(Some(editing_positions), Some(native_paths)),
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
    fn NativeForId(&self, id: u64) -> Option<Persistent<NativeNode>> {
        let node = self.layout.Node(id)?;
        let cursor = self.fragments.ForPaintObject(node.PaintObjectIdentity())?;
        let object = unsafe { cursor.Cursor().GetLayoutObject().as_ref() }?;
        let native = object.GetNode();
        (!native.is_null()).then(|| Persistent::from_ptr(native))
    }
    pub fn NodeForId(&self, id: u64) -> Option<HitTestNode> {
        Node::ForId(
            &self.document,
            id,
            self.NativeForId(id),
            self.context.clone(),
        )
        .map(Rc::new)
    }
    pub fn NodeForNative(&self, native: &NativeNode) -> Option<HitTestNode> {
        Node::ForNative(&self.document, native, self.context.clone()).map(Rc::new)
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
    pub fn ResolveNode(&self, id: u64) -> Option<HitTestNode> {
        self.NodeForId(id)
    }
    pub fn ResolveNativeNode(&self, node: &NativeNode) -> Option<HitTestNode> {
        self.NodeForNative(node)
    }
    /// Document::documentElement.
    pub fn DocumentElement(&self) -> Option<HitTestNode> {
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
