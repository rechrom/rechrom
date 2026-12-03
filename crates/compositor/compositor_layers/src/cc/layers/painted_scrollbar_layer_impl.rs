#[allow(unused_imports)]
use crate::traits::*;
// Copyright 2014 The Chromium Authors
// Source: cc/layers/painted_scrollbar_layer_impl.{h,cc}.
use super::{
    append_quads_context::AppendQuadsContext,
    append_quads_data::AppendQuadsData,
    layer_impl::LayerImpl,
    scrollbar_layer_impl_base::{ScrollbarLayerImplBase, ScrollbarLayerImplVirtual},
};
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use crate::cc::layers::layer_impl::context::LayerImplContext;
use crate::cc::layers::layer_impl::context::LayerType;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeId;
use crate::cc::layers::layer_impl::layer_tree_impl::UIResourceId;
use crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryRead;
use crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle;
use crate::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass;
use crate::cc::{
    input::scrollbar::ScrollbarOrientation, trees::layer_tree_settings::ScrollbarAnimator,
};

pub struct PaintedScrollbarLayerImpl {
    base_: ScrollbarLayerImplBase,
    internal_contents_scale_: f32,
    internal_content_bounds_: Size,
    thumb_ui_resource_id_: UIResourceId,
    painted_opacity_: f32,
    track_rect_: Rect,
    minimum_thumb_length_: i32,
    thumb_thickness_: i32,
}

impl PaintedScrollbarLayerImpl {
    pub fn Create(
        tree: LayerTreeId,
        id: i32,
        orientation: ScrollbarOrientation,
        left: bool,
        c: &mut LayerImplContext<'_>,
    ) -> Box<crate::runtime::layer::CompositorLayer> {
        Box::new(crate::runtime::layer::CompositorLayer::PaintedScrollbar(Self::new(
            tree,
            id,
            orientation,
            left,
            c,
        )))
    }
    pub fn new(
        tree: LayerTreeId,
        id: i32,
        orientation: ScrollbarOrientation,
        left: bool,
        c: &mut LayerImplContext<'_>,
    ) -> Self {
        Self {
            base_: ScrollbarLayerImplBase::new(tree, id, orientation, left, true, c),
            internal_contents_scale_: 1.0,
            internal_content_bounds_: Size::default(),
            thumb_ui_resource_id_: UIResourceId::default(),
            painted_opacity_: 0.0,
            track_rect_: Rect::default(),
            minimum_thumb_length_: 0,
            thumb_thickness_: 0,
        }
    }
    pub fn base(&self) -> &LayerImpl {
        self.base_.base()
    }
    pub fn base_mut(&mut self) -> &mut LayerImpl {
        self.base_.base_mut()
    }
    pub fn scrollbar_base(&self) -> &ScrollbarLayerImplBase {
        &self.base_
    }
    pub fn scrollbar_base_mut(&mut self) -> &mut ScrollbarLayerImplBase {
        &mut self.base_
    }
    pub fn GetLayerType(&self) -> LayerType {
        LayerType::kPaintedScrollbar
    }
    pub fn SetInternalContentsScaleAndBounds(&mut self, scale: f32, bounds: Size) {
        self.internal_contents_scale_ = scale;
        self.internal_content_bounds_ = bounds;
    }
    pub fn SetThumbUIResourceId(&mut self, id: UIResourceId) {
        self.thumb_ui_resource_id_ = id;
    }
    pub fn SetScrollbarPaintedOpacity(&mut self, opacity: f32) {
        self.painted_opacity_ = opacity;
    }
    pub fn SetTrackRect(&mut self, rect: Rect) {
        self.track_rect_ = rect;
    }
    pub fn SetMinimumThumbLength(&mut self, value: i32) {
        self.minimum_thumb_length_ = value;
    }
    pub fn SetThumbThickness(&mut self, value: i32) {
        self.thumb_thickness_ = value;
    }
    pub fn CreateLayerImpl(
        &self,
        tree: LayerTreeId,
        c: &mut LayerImplContext<'_>,
    ) -> Box<crate::runtime::layer::CompositorLayer> {
        Self::Create(
            tree,
            self.base().id(),
            self.base_.orientation(),
            self.base_.is_left_side_vertical_scrollbar(),
            c,
        )
    }
    pub fn CopyPropertiesTo(
        &self,
        target: &mut Self,
        source: &crate::cc::layers::layer_impl::context::LayerImplReadContext<'_>,
        c: &mut crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarLayerImplContext<'_>,
    ) {
        self.base_.CopyPropertiesTo(&mut target.base_, source, c);
        target.internal_contents_scale_ = self.internal_contents_scale_;
        target.internal_content_bounds_ = self.internal_content_bounds_;
        target.thumb_ui_resource_id_ = self.thumb_ui_resource_id_;
        target.painted_opacity_ = self.painted_opacity_;
        target.track_rect_ = self.track_rect_;
        target.minimum_thumb_length_ = self.minimum_thumb_length_;
        target.thumb_thickness_ = self.thumb_thickness_;
    }
    pub fn AppendQuads(
        &mut self,
        _append: &AppendQuadsContext,
        pass: &mut crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>,
        data: &mut AppendQuadsData<compositor_draw::surface_id::SurfaceId>,
        c: &mut LayerImplContext<'_>,
    ) {
        let thumb = self.base_.ComputeThumbQuadRect(self, c);
        let visible = self
            .base()
            .draw_properties()
            .occlusion_in_content_space
            .GetUnoccludedContentRect(thumb);
        if visible.IsEmpty() {
            return;
        }
        let resource = c.tree.ResourceIdForUIResource(self.thumb_ui_resource_id_);
        if resource == Default::default() {
            return;
        }
        let scaled =
            layerize_commit::geometry::ScaleToEnclosingRect(thumb, self.internal_contents_scale_);
        let scaled_visible =
            layerize_commit::geometry::ScaleToEnclosingRect(visible, self.internal_contents_scale_);
        let state = pass.CreateAndAppendSharedQuadState();
        self.base().PopulateScaledSharedQuadState(
            pass.SharedQuadStateMutable(state),
            self.internal_contents_scale_,
            false,
            c,
        );
        use crate::cc::layers::layer_impl::context::LayerImplSharedQuadState as _;
        pass.SharedQuadStateMutable(state)
            .MultiplyOpacity(self.painted_opacity_);
        let resource_size = c.tree.GetUIResourceSize(self.thumb_ui_resource_id_);
        pass.AppendScrollbarTextureQuad(
            state,
            scaled,
            scaled_visible,
            resource,
            RectF::new(
                0.0,
                0.0,
                resource_size.width() as f32,
                resource_size.height() as f32,
            ),
            Color4f::default(),
        );
        let _ = data;
    }
}

impl ScrollbarLayerImplVirtual
    for PaintedScrollbarLayerImpl
{
    fn ThumbThickness(
        &self,
        _base: &ScrollbarLayerImplBase,
        _c: &dyn ScrollbarGeometryRead,
    ) -> i32 {
        self.thumb_thickness_
    }
    fn TrackLength(
        &self,
        base: &ScrollbarLayerImplBase,
        _c: &dyn ScrollbarGeometryRead,
    ) -> f32 {
        if base.orientation() == ScrollbarOrientation::kVertical {
            self.track_rect_.height as f32 + base.vertical_adjust()
        } else {
            self.track_rect_.width as f32
        }
    }
    fn MinimumThumbLength(
        &self,
        _base: &ScrollbarLayerImplBase,
        _c: &dyn ScrollbarGeometryRead,
    ) -> i32 {
        self.minimum_thumb_length_
    }
    fn TrackStart(
        &self,
        _base: &ScrollbarLayerImplBase,
        _c: &dyn ScrollbarGeometryRead,
    ) -> i32 {
        if self.base_.orientation() == ScrollbarOrientation::kVertical {
            self.track_rect_.y
        } else {
            self.track_rect_.x
        }
    }
    fn IsThumbResizable(&self) -> bool {
        false
    }
    fn GetScrollbarAnimator(&self, _c: &dyn ScrollbarGeometryStyle) -> ScrollbarAnimator {
        ScrollbarAnimator::NO_ANIMATOR
    }
}
