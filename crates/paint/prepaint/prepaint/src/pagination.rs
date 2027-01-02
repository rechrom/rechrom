//! Content properties between the page border and the document layers.
//! Blink core/frame/pagination_state.cc:73-122.

use layout::result::PrintPageContent;
use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, ClipPaintPropertyNodeState, PaintPropertyNodeStore,
    TransformPaintPropertyNode, TransformPaintPropertyNodeState,
};
use paint_artifact::PaintRect;
use paint_input_types::layout_input::TransformMatrix;
use paint_properties::PropertyTreeState;
use std::sync::Arc;

/// All fragmentainers share the same page window. Keep the nodes of
/// earlier recordings intact when the window or its parent changes.
pub(crate) struct PageProperties {
    parent: PropertyTreeState,
    pub content: PropertyTreeState,
    pub cull: PaintRect,
}

impl PageProperties {
    pub fn Ensure(
        slot: &mut Option<Self>,
        store: &mut PaintPropertyNodeStore,
        parent: &PropertyTreeState,
        page: PrintPageContent,
    ) {
        if slot
            .as_ref()
            .is_some_and(|old| old.parent.nodes.same_nodes(&parent.nodes))
        {
            return;
        }
        let mut content = parent.clone();
        AttachPageContent(store, &mut content, page);
        // PrintContext::PageRect (core/page/print_context.cc:71-91) and
        // WebLocalFrameImpl::SpoolPage (web_local_frame_impl.cc:472-485).
        // At the page-area boundary the screen scroll has already been
        // excluded. Test ink in stitched coordinates, before the paper
        // transform and the destination clip.
        let cull = PaintRect {
            x: page.stitched.offset.left.ToDouble(),
            y: page.stitched.offset.top.ToDouble(),
            width: page.stitched.size.width.ToDouble(),
            height: page.stitched.size.height.ToDouble(),
        }
        .enclosing();
        *slot = Some(Self {
            parent: parent.clone(),
            content,
            cull,
        });
    }
}

/// Clip in paper space. Map the selected stitched origin to the page's
/// content origin, including paper fitting.
fn AttachPageContent(
    store: &mut PaintPropertyNodeStore,
    properties: &mut PropertyTreeState,
    page: PrintPageContent,
) {
    let clip = PaintRect {
        x: page.target.offset.left.ToDouble(),
        y: page.target.offset.top.ToDouble(),
        width: page.target.size.width.ToDouble(),
        height: page.target.size.height.ToDouble(),
    };
    let scale = f64::from(page.scale);
    let mut matrix = TransformMatrix::default();
    matrix.values[0] = scale;
    matrix.values[5] = scale;
    matrix.values[12] = clip.x - scale * page.stitched.offset.left.ToDouble();
    matrix.values[13] = clip.y - scale * page.stitched.offset.top.ToDouble();

    properties.clip_id = store.SlotId(None);
    properties.nodes.clip = Arc::new(
        ClipPaintPropertyNode::new(
            Default::default(),
            properties.clip_id,
            ClipPaintPropertyNodeState {
                parent: Some(properties.nodes.clip.clone()),
                local_transform_space: properties.nodes.transform.clone(),
                rect: Some(clip),
                radii: Default::default(),
                layout_clip_rects: Default::default(),
                clip_path: None,
                clip_path_error: None,
                pixel_moving_filter: None,
            },
        )
        .with_layout_clips(),
    );
    AttachTransform(store, properties, matrix);
}

// Blink paint_property_tree_builder.cc:4771-4801. Page borders are
// outside the content clip. Scale around the already-positioned box.
pub(crate) fn FitBorder(
    store: &mut PaintPropertyNodeStore,
    properties: &mut PropertyTreeState,
    origin: paint_input_types::layout_input::Offset,
    scale: f32,
) {
    let scale = f64::from(scale);
    let mut matrix = TransformMatrix::default();
    matrix.values[0] = scale;
    matrix.values[5] = scale;
    matrix.values[12] = origin.x * (1. - scale);
    matrix.values[13] = origin.y * (1. - scale);
    AttachTransform(store, properties, matrix);
}

fn AttachTransform(
    store: &mut PaintPropertyNodeStore,
    properties: &mut PropertyTreeState,
    matrix: TransformMatrix,
) {
    let parent = &properties.nodes.transform;
    properties.transform_id = store.SlotId(None);
    properties.nodes.transform = Arc::new(TransformPaintPropertyNode::new(
        Default::default(),
        properties.transform_id,
        TransformPaintPropertyNodeState {
            compositor: Default::default(),
            parent: Some(parent.clone()),
            matrix,
            origin: [0.; 3],
            flattens_inherited_transform: false,
            rendering_context_id: 0,
            backface_visibility: Default::default(),
            scroll: None,
            scroll_parent_scroll_translation: None,
            sticky_constraint: None,
            direct_compositing_reasons: Default::default(),
        },
    ));
}
