//! PaintArtifactCompositor's reads of the live nodes and recorded items it
//! borrows (paint_artifact_compositor.cc). Display items are Paint's own
//! type, so their reads are free functions over the borrowed item.
use crate::commit::skia_region::SkRegion;
use super::*;
use crate::commit::{paint::NodeId, skia_value_backend::PaintSkiaBackend};
use crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper_transform_cache::WithTransformCache;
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
    pub fn DirectCompositingReasonsForDebugging(&self) -> CpuCompositingReasons {
        read(|a| {
            CpuCompositingReasons::from_source(&self.node().DirectCompositingReasonsForDebugging(a))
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
    pub fn DirectCompositingReasonsForDebugging(&self) -> CpuCompositingReasons {
        read(|a| {
            CpuCompositingReasons::from_source(&self.node().state(a).direct_compositing_reasons)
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

/// The DisplayItem::Type values PaintArtifactCompositor::GetCompositingReasons
/// distinguishes (paint_artifact_compositor.cc:1640-1680).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArtifactDisplayItemType {
    FixedAttachmentBackground,
    Caret,
    ScrollbarHorizontal,
    ScrollbarVertical,
    ForeignLayerCanvas,
    ForeignLayerDevToolsOverlay,
    ForeignLayerPlugin,
    ForeignLayerVideo,
    ForeignLayerRemoteFrame,
    ForeignLayerLinkHighlight,
    ForeignLayerViewportScroll,
    ForeignLayerViewportScrollbar,
    ForeignLayerViewTransitionContent,
    Other,
}

// Source: display_item.h IsForeignLayer().
pub fn DisplayItemIsForeignLayer(item: &DisplayItem) -> bool {
    let t = item.id.r#type.0;
    (paint_artifact::display_item_id::DisplayItemIdType::kForeignLayerFirst.0
        ..=paint_artifact::display_item_id::DisplayItemIdType::kForeignLayerLast.0)
        .contains(&t)
}
// Source: foreign_layer_display_item.h GetLayer(); the resident cc layer.
pub fn DisplayItemForeignLayerBorrow(item: &DisplayItem) -> crate::cc::layers::layer::LayerBorrow {
    item.GetForeignLayer()
        .AsAny()
        .downcast_ref::<CpuForeignLayer>()
        .expect("ForeignLayerDisplayItem owner must match the active compositor backend")
        .Layer()
        .borrow()
}
// Source: scrollbar_display_item.h ScrollTranslation().
pub fn DisplayItemScrollTranslation(item: &DisplayItem) -> Option<TransformNode> {
    item.scroll_translation
        .as_ref()
        .map(|n| TransformNode::from_arc(n.clone()))
}
// Source: display_item.h GetType(), for the cases of the
// PaintArtifactCompositor::GetCompositingReasons switch
// (paint_artifact_compositor.cc:1641-1670), foreign layers included.
pub fn DisplayItemGetType(item: &DisplayItem) -> ArtifactDisplayItemType {
    use paint_artifact::display_item_id::DisplayItemIdType as T;
    use ArtifactDisplayItemType as D;
    let t = item.id.r#type;
    match t {
        T::kFixedAttachmentBackground => D::FixedAttachmentBackground,
        T::kCaret => D::Caret,
        T::kScrollbarHorizontal => D::ScrollbarHorizontal,
        T::kScrollbarVertical => D::ScrollbarVertical,
        T::kForeignLayerCanvas => D::ForeignLayerCanvas,
        T::kForeignLayerDevToolsOverlay => D::ForeignLayerDevToolsOverlay,
        T::kForeignLayerPlugin => D::ForeignLayerPlugin,
        T::kForeignLayerVideo => D::ForeignLayerVideo,
        T::kForeignLayerRemoteFrame => D::ForeignLayerRemoteFrame,
        T::kForeignLayerLinkHighlight => D::ForeignLayerLinkHighlight,
        T::kForeignLayerViewportScroll => D::ForeignLayerViewportScroll,
        T::kForeignLayerViewportScrollbar => D::ForeignLayerViewportScrollbar,
        T::kForeignLayerViewTransitionContent => D::ForeignLayerViewTransitionContent,
        _ => D::Other,
    }
}
pub trait CpuCanvasSnapshot {
    fn Snapshot(&self, child: NodeId) -> Option<CpuPaintRecord<SkRegion>>;
}
