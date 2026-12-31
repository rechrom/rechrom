//! Selected CPU renderer utility; other Viz utilities remain outside this package.
#![allow(non_snake_case)]
use cc_base::math_util::MathUtil;
use gfx::geometry::{Rect, RectF};
use viz::{
    adapter::{AggregatedRenderPass, SharedQuadState, VizOutput},
    common::quads::aggregated_render_pass::DrawQuad,
};
use viz_common::draw_quad::QuadMaterial;

// Source: components/viz/common/viz_utils.cc:136-159.
pub(crate) fn QuadRoundedCornersBoundsIntersects(shared: &SharedQuadState, target: RectF) -> bool {
    let info = &shared.mask_filter_info;
    if !info.HasRoundedCorners() {
        return false;
    }
    let rounded = &info.rounded_corner_bounds;
    for (corner, radius) in rounded.corner_radii.iter().enumerate() {
        // Source dependency: ui/gfx/geometry/rrect_f.cc:130-149.
        let x = if corner == 1 || corner == 2 {
            rounded.rect.right() - radius.x()
        } else {
            rounded.rect.x()
        };
        let y = if corner >= 2 {
            rounded.rect.bottom() - radius.y()
        } else {
            rounded.rect.y()
        };
        if RectF::FromXYWH(x, y, radius.x(), radius.y()).Intersects(&target) {
            return true;
        }
    }
    false
}

// Source: components/viz/service/display/direct_renderer.cc:1279-1285.
// C++ static geometry helper; no access to the manager or backend storage.
pub fn ShouldApplyRoundedCorner(quad: &DrawQuad, shared: &SharedQuadState) -> bool {
    let target = MathUtil::MapClippedRect(
        &shared.quad_to_target_transform,
        RectF::from(quad.geometry.visible_rect),
    );
    QuadRoundedCornersBoundsIntersects(shared, target)
}
#[inline]
pub fn shared<'a>(pass: &'a AggregatedRenderPass, quad: &DrawQuad) -> &'a SharedQuadState {
    pass.TrySharedQuadState(
        quad.geometry
            .shared_quad_state
            .expect("validated shared state"),
    )
    .expect("validated shared state")
}
pub fn expanded_rect(input: &VizOutput, quad: &DrawQuad) -> Rect {
    let QuadMaterial::CompositorRenderPass {
        render_pass_id,
        filters_scale,
        filters_origin,
        ..
    } = &quad.material
    else {
        return quad.geometry.visible_rect;
    };
    let Some(pass) = input
        .Frame()
        .RenderPasses()
        .iter()
        .find(|p| p.RenderPassId() == *render_pass_id)
    else {
        return quad.geometry.visible_rect;
    };
    if !pass.filters.HasFilterThatMovesPixels() {
        return quad.geometry.visible_rect;
    }
    let r = quad.geometry.visible_rect;
    let r = pass.filters.MapRectWithScaleAndOrigin(
        gfx::Rect::new(
            gfx::Point::new(r.x(), r.y()),
            gfx::Size::new(r.width(), r.height()),
        ),
        gfx::Vector2dF::new(filters_scale.x(), filters_scale.y()),
        gfx::PointF::new(filters_origin.x(), filters_origin.y()),
    );
    Rect::FromXYWH(r.x(), r.y(), r.width(), r.height())
}
