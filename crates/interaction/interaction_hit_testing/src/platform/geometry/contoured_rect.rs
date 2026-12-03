// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/platform/geometry/contoured_rect.h:262
// Source: third_party/blink/renderer/core/layout/hit_test_location.cc:246-248
// The ContouredRect owner supplies its existing geometry query directly: the
// paint_artifact ContouredRect with the path factory that answers
// ContouredRect::IntersectsQuad for its curved corners.
pub struct ContouredRectHitTest<'a> {
    pub contour: paint_artifact::contoured_rect::ContouredRect,
    pub paths: &'a dyn paint_shape::path_hit_test::PaintPathHitTestFactory,
}
impl ContouredRectHitTest<'_> {
    // Source: contoured_rect.h:262 (ContouredRect::IntersectsQuad).
    pub fn IntersectsQuad(&self, quad: &foundation::gfx::QuadF) -> bool {
        paint_shape::path_hit_test::ContouredRectPathHitTest::IntersectsQuad(
            &self.contour,
            quad,
            self.paths,
        )
    }
}
