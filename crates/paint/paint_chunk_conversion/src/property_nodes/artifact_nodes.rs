//! PaintArtifactCompositor's reads of the live nodes it borrows
//! (paint_artifact_compositor.cc). The display-item reads stay with
//! PaintArtifactCompositor in layerize_compositing.
use super::*;
use cc_paint::NodeId;
use paint_artifact::geometry_mapper_source::geometry_mapper_transform_cache::WithTransformCache;
impl TransformNode {
    pub fn HasDirectCompositingReasons(&self) -> bool {
        read(|a| {
            self.node().HasDirectCompositingReasons(a)
        })
    }
    pub fn NearestDirectlyCompositedAncestor(&self) -> Option<Self> {
        WithTransformCache(self, |c| c.nearest_directly_composited_ancestor())
    }
    pub fn RequiresCompositingForFixedPositionOnly(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForFixedPositionOnly(a)
        })
    }
    pub fn RequiresCompositingForStickyPositionOnly(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForStickyPositionOnly(a)
        })
    }
    pub fn RequiresCompositingForFixedPosition(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForFixedPosition(a)
        })
    }
    pub fn RequiresCompositingForStickyPosition(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForStickyPosition(a)
        })
    }
    pub fn ScrollTranslationState(&self) -> Self {
        WithTransformCache(self, |c| c.scroll_translation_state())
    }
    pub fn ClearChangedToRoot(&self, s: i32) {
        super::clear_transform_changed(self.as_arc(), s)
    }
    pub fn DirectCompositingReasonsForDebugging(&self) -> CompositingReasons {
        read(|a| {
            CompositingReasons::from_source(&self.node().DirectCompositingReasonsForDebugging(a))
        })
    }
    // Source: paint_artifact_compositor.cc:460-467 (node pointer and ToJSON).
    pub fn DebugPointer(&self) -> String {
        format!("{:p}", Arc::as_ptr(self.as_arc()))
    }
    pub fn DebugJSONString(&self) -> String {
        self.node().ToString()
    }
}
impl EffectNode {
    pub fn CanvasChildId(&self) -> NodeId {
        read(|a| {
            NodeId(self.node().CanvasChildId(a))
        })
    }
    pub fn HasCanvasChildState(&self) -> bool {
        read(|a| {
            self.node().HasCanvasChildState(a)
        })
    }
    pub fn CanvasChildContentTransform(&self) -> TransformNode {
        read(|a| {
            super::TransformNode::from_arc(self.node().CanvasChildContentTransform(a).clone())
        })
    }
    pub fn CanvasChildContentClip(&self) -> ClipNode {
        read(|a| {
            super::ClipNode::from_arc(self.node().CanvasChildContentClip(a).clone())
        })
    }
    pub fn CanvasChildContentEffect(&self) -> Self {
        read(|a| {
            Self::from_arc(self.node().CanvasChildContentEffect(a).clone())
        })
    }
    pub fn IsInDrawableCanvasSubtree(&self) -> bool {
        read(|a| {
            self.node().IsInDrawableCanvasSubtree(a)
        })
    }
    pub fn DrawsContent(&self) -> bool {
        read(|a| {
            self.node().DrawsContent(a)
        })
    }
    pub fn DirectCompositingReasonsForDebugging(&self) -> CompositingReasons {
        read(|a| {
            CompositingReasons::from_source(&self.node().state(a).direct_compositing_reasons)
        })
    }
    pub fn DebugPointer(&self) -> String {
        format!("{:p}", Arc::as_ptr(self.as_arc()))
    }
    pub fn DebugJSONString(&self) -> String {
        self.node().ToString()
    }
}
impl ClipNode {
    pub fn DebugPointer(&self) -> String {
        format!("{:p}", Arc::as_ptr(self.as_arc()))
    }
    pub fn DebugJSONString(&self) -> String {
        self.node().ToString()
    }
}
impl PropertyTreeState {
    pub fn SetEffectNode(&mut self, n: EffectNode) {
        self.set_effect(n)
    }
    pub fn SetClipNode(&mut self, n: ClipNode) {
        self.set_clip(n)
    }
    pub fn ClearChangedToRoot(&self, s: i32) {
        self.clear_changed_to_root(s)
    }
}
