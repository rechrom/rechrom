//! Native leaves for WebFrameWidgetImpl::ComputeBlockBound and WebViewImpl's
//! document/viewport geometry. No zoom algorithm or retained tree is owned here.
#[derive(Clone, Copy, Debug)]
pub struct NativePageScaleGeometry {
    pub document_size: gfx::Size,
    pub layout_viewport_size: gfx::Size,
    pub layout_scroll_offset: gfx::Vector2dF,
    pub minimum_scroll_offset: gfx::Vector2d,
    pub maximum_scroll_offset: gfx::Vector2d,
}
