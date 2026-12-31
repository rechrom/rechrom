use crate::{polygon::DrawPolygon, tree::BspTree, QuadSink};
use render_contracts::shared;
use std::{collections::VecDeque, io};
use viz::adapter::{AggregatedRenderPass, Transform};

// Source: components/viz/service/display/direct_renderer.cc:591-604.
// The fallible visitor propagates the first backend failure out of the walk.
pub(super) fn FlushPolygons(
    pass: &AggregatedRenderPass,
    polygons: &mut VecDeque<DrawPolygon>,
    draw: &mut QuadSink<'_>,
) -> io::Result<()> {
    if polygons.is_empty() {
        return Ok(());
    }
    BspTree::new(polygons).traverse_with_action_handler(&mut |item| {
        // Source: components/viz/service/display/bsp_walk_action.cc:17-40.
        let index = item.original_ref;
        let transform = &shared(pass, &pass.quad_list[index]).quad_to_target_transform;
        let mut inverse = Transform::default();
        if !transform.GetInverse(&mut inverse) {
            return Ok(());
        }
        item.transform_to_layer_space(&inverse);
        // Source: components/viz/service/display/direct_renderer.cc:566-584.
        if !item.is_split {
            return draw(index, None);
        }
        let mut fragments = Vec::new();
        item.to_quads_2d(&mut fragments);
        draw(index, Some(&fragments))
    })
}
