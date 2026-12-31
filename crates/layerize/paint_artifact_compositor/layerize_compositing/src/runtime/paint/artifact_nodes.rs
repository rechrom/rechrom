//! PaintArtifactCompositor's reads of the recorded items it borrows
//! (paint_artifact_compositor.cc). Display items are Paint's own type, so
//! their reads are free functions over the borrowed item. The node reads
//! moved with the node handles to `paint_chunk_conversion::property_nodes`.
use super::*;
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

// Source: display_item.h:229-233,249 IsForeignLayer().
pub fn DisplayItemIsForeignLayer(item: &DisplayItem) -> bool {
    let t = item.id.r#type.0;
    (paint_artifact::display_item_id::DisplayItemIdType::kForeignLayerFirst.0
        ..=paint_artifact::display_item_id::DisplayItemIdType::kForeignLayerLast.0)
        .contains(&t)
}
// Source: foreign_layer_display_item.h:34-37 GetLayer(); the resident cc layer.
pub fn DisplayItemForeignLayerBorrow(item: &DisplayItem) -> crate::cc::layers::layer::LayerBorrow {
    item.GetForeignLayer()
        .AsAny()
        .downcast_ref::<ForeignLayerRef>()
        .expect("ForeignLayerDisplayItem owner must match the active compositor backend")
        .Layer()
        .borrow()
}
// Source: scrollbar_display_item.h:45-48 ScrollTranslation().
pub fn DisplayItemScrollTranslation(item: &DisplayItem) -> Option<TransformNode> {
    item.scroll_translation
        .as_ref()
        .map(|n| TransformNode::from_arc(n.clone()))
}
// Source: display_item.h:221 GetType(), for the cases of the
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
