//! Per-object FragmentData bindings shared by retained restyles and deferred
//! transform updates. Both read the same live LayoutObject style.
use super::*;

pub(crate) fn RefreshObjectPaintStyle(
    state: &crate::layout_engine::LayoutPaintState,
    object: &LayoutObject,
) {
    let source = object;
    let object = std::ptr::from_ref(source);
    let client_id = unsafe { &*(object as *const DisplayItemClient) }.Id() as u64;
    // Only the style-derived slice changes on a paint-only restyle;
    // the rest of the sidecar is the retained FragmentData.
    let current = RetainedStyleBindingOf(object);
    let live_style_facts = current.live_style_facts;
    let invalidation = ReadyPrePaintInvalidation(object);
    state.VisitBoundObjectPaintData(source, &mut |node| {
        if node.paint.DisplayItemClientId() != client_id {
            return;
        }
        node.paint.background_is_known_to_be_obscured = false;
        node.paint.BindSourceObject(object);
        node.pre_paint_invalidation = invalidation;
        node.paint.BindSourceStyle(current.style);
        // FragmentData identity is owned by this retained physical
        // fragment. ExportPaintProperties has no physical-fragment
        // context and therefore reports the LayoutObject's first
        // FragmentData; do not collapse fragmented boxes back to it.
        node.paint.BindLiveStyleFacts(live_style_facts);
        node.paint.background_fill_layer_count = current.background_fill_layer_count;
        node.paint.has_background = current.has_background;
        node.paint.background_any_local_attachment_image =
            current.background_any_local_attachment_image;
        node.paint.background_any_default_attachment_image =
            current.background_any_default_attachment_image;
        node.paint.background_any_layer_uses_content_box =
            current.background_any_layer_uses_content_box;
    });
}

/// Make the style a deferred transform update reads current on every
/// sidecar of `object`'s FragmentData.
///
/// Source: paint_property_tree_builder.cc:4842-4888
/// (PaintPropertyTreeBuilder::DirectlyUpdateTransformMatrix reads
/// `object.StyleRef()`). PaintLayer::StyleDidChange deferred this object's
/// transform change (paint_layer.cc:2463-2473), so no PrePaint visit rebinds
/// its sidecar through the current publication: after a Layout publication
/// the sidecar keeps an earlier publication's binding, which the paint-only
/// refresh above skips, and the retained PrePaint node would keep resolving
/// the matrix from the previous ComputedStyle.
pub(super) fn refresh_deferred_transform_paint_style(
    state: &crate::layout_engine::LayoutPaintState,
    object: &LayoutObject,
) {
    let client_id =
        unsafe { &*(object as *const LayoutObject as *const DisplayItemClient) }.Id() as u64;
    let current = RetainedStyleBindingOf(object);
    let live_style_facts = current.live_style_facts;
    state.VisitObjectPaintData(object, &mut |node| {
        if node.paint.DisplayItemClientId() != client_id {
            return;
        }
        node.paint.BindSourceObject(object);
        node.paint.BindSourceStyle(current.style);
        node.paint.BindLiveStyleFacts(live_style_facts);
    });
}
