//! Raster scale selection for cc::PictureLayerImpl. The selection borrows
//! live layer values and lazily queries the transform animation cache.
use super::{context::PictureLayerImplTree, PictureLayerImpl};
use layerize_commit::geometry::{cpp_max, AxisTransform2d, Size, Vector2dF};

// Source: cc/layers/picture_layer_impl.cc:51-53.
const kMaxScaleRatioDuringPinch: f32 = 2.0;
// Source: cc/layers/picture_layer_impl.cc:55-57.
const kSnapToExistingTilingRatio: f32 = 1.2;
// Source: cc/layers/picture_layer_impl.cc:67-70.
const kMinScaleRatioForWillChangeTransform: f32 = 0.25;
// Source: cc/layers/picture_layer_impl.cc:72-79.
const kRatioToAdjustRasterScaleForTransformAnimation: f32 = 1.5;

#[derive(Clone, Copy, Default)]
pub struct RasterScales {
    pub page: f32,
    pub device: f32,
    pub source: Vector2dF,
    pub contents: Vector2dF,
}

pub enum RasterScaleSelection {
    /// Keep an already initialized resolution, including its image state.
    Reuse,
    /// Use a positive uniform scale for a directly composited image.
    DirectImage(f32),
    /// Install the new scales and leave direct image mode, if active.
    Raster(RasterScales),
}

// Kept: cc::PictureLayerImpl::ShouldAdjustRasterScale and RecalculateRasterScales (cc/layers/picture_layer_impl.cc:1234-1491).
pub trait IRasterScaleEngine {
    fn SelectRasterScale(&self, context: RasterScaleContext<'_>) -> RasterScaleSelection;
}

pub struct RasterScaleEngine;

impl IRasterScaleEngine for RasterScaleEngine {
    fn SelectRasterScale(&self, mut context: RasterScaleContext<'_>) -> RasterScaleSelection {
        if context.ShouldAdjustRasterScale() {
            context.RecalculateRasterScales()
        } else {
            RasterScaleSelection::Reuse
        }
    }
}

pub struct RasterScaleContext<'a> {
    pub(super) layer: &'a PictureLayerImpl,
    pub(super) tree: &'a mut dyn PictureLayerImplTree,
}

impl RasterScaleContext<'_> {
    pub fn ideal(&self) -> &RasterScales {
        &self.layer.state_.ideal
    }
    pub fn current(&self) -> &RasterScales {
        &self.layer.state_.raster
    }
    pub fn MinimumContentsScale(&self) -> f32 {
        self.layer.MinimumContentsScale()
    }
    pub fn MaximumContentsScale(&self) -> f32 {
        self.layer.MaximumContentsScaleForTree(self.tree)
    }
    pub fn Pinching(&self) -> bool {
        self.tree.PinchGestureActive()
    }
    pub fn Animating(&self) -> bool {
        self.layer
            .base()
            .draw_properties()
            .screen_space_transform_is_animating
    }
    pub fn WasAnimating(&self) -> bool {
        self.layer.state_.was_screen_space_transform_animating_
    }
    pub fn SourceSizeChanged(&self) -> bool {
        self.layer.state_.raster_source_size_changed_
    }
    pub fn DirectImageScale(&self) -> Option<f32> {
        self.layer.IsDirectlyCompositedImage().then_some(
            self.layer
                .state_
                .directly_composited_image_default_raster_scale_,
        )
    }
    pub fn DirectImageScaleChanged(&self) -> bool {
        self.layer
            .state_
            .directly_composited_image_default_raster_scale_changed_
    }
    pub fn ViewportChanged(&self) -> bool {
        self.tree.device_viewport_rect_changed()
    }
    pub fn ViewportSize(&self) -> Size {
        self.tree.GetDeviceViewport().size()
    }
    pub fn RecordedSize(&self) -> Size {
        self.layer
            .state_
            .raster_source_
            .as_ref()
            .expect("source nonnull raster")
            .recorded_bounds()
            .size()
    }
    pub fn WillChangeTransform(&self) -> bool {
        self.layer.WillChangeTransformForTree(self.tree)
    }
    pub fn MaximumAnimationScale(&mut self) -> f32 {
        self.tree
            .property_trees_mut()
            .MaximumAnimationToScreenScale(self.layer.base().transform_tree_index())
    }
    pub fn AnimationScaleNeedsUpdate(&mut self) -> bool {
        let trees = self.tree.property_trees_mut();
        let id = self.layer.base().transform_tree_index();
        trees.AnimationScaleCacheIsInvalid(id) || !trees.AnimationAffectedByInvalidScale(id)
    }
    pub fn NearestTilingScale(&self, desired: f32, ratio: f32) -> Option<Vector2dF> {
        self.layer
            .picture_layer_tiling_set()
            .FindTilingWithNearestScaleKeyRef(desired, ratio)
            .map(|tiling| *tiling.raster_transform().scale())
    }
    // Source: cc/layers/picture_layer_impl.cc:1024-1046.
    // Source: cc/layers/picture_layer_impl.h:245-245.
    pub fn ShouldDirectlyCompositeImage(&self, scale: f32) -> bool {
        if scale < 0.1 {
            return true;
        }
        let bounds = self.layer.base().bounds_for_tree(self.tree);
        let layer =
            layerize_commit::geometry::SizeF::new(bounds.width() as f32, bounds.height() as f32);
        let scaled = layerize_commit::geometry::RectF::FromXYWH(
            0.,
            0.,
            layer.width() * scale,
            layer.height() * scale,
        );
        let enclosed = layerize_commit::geometry::ToEnclosingRect(scaled);
        let content = layerize_commit::geometry::RectF::FromXYWH(
            enclosed.x() as f32 / scale,
            enclosed.y() as f32 / scale,
            enclosed.width() as f32 / scale,
            enclosed.height() as f32 / scale,
        );
        (layer.width() - content.width()).abs() < 1.
            && (layer.height() - content.height()).abs() < 1.
    }
    // Source: cc/layers/picture_layer_impl.cc:1048-1090.
    // Source: cc/layers/picture_layer_impl.h:252-252.
    fn CalculateDirectlyCompositedImageRasterScale(&self) -> f32 {
        debug_assert!(self.layer.IsDirectlyCompositedImage());
        let mut adjusted = if self.DirectImageScaleChanged() {
            self.layer
                .state_
                .directly_composited_image_default_raster_scale_
        } else {
            self.layer.raster_source_scale_key()
        };
        let max = layerize_commit::geometry::cpp_max(
            self.layer
                .state_
                .directly_composited_image_default_raster_scale_,
            self.MinimumContentsScale(),
        );
        let min = self.MinimumContentsScale();
        let ideal = self.layer.ideal_source_scale_key().clamp(min, max);
        const kFarAwayFactor: f32 = 32.;
        if adjusted < ideal / kFarAwayFactor {
            adjusted = ideal;
        } else if adjusted > ideal * kFarAwayFactor {
            adjusted = ideal;
        } else {
            while adjusted < ideal {
                adjusted *= 2.;
            }
            while adjusted >= 2. * ideal {
                adjusted /= 2.;
            }
        }
        adjusted = adjusted.clamp(min, max);
        adjusted
    }
    // Source: cc/layers/picture_layer_impl.cc:1561-1582.
    // Source: cc/layers/picture_layer_impl.h:237-237.
    fn MinimumRasterContentsScaleForWillChangeTransform(&self) -> f32 {
        debug_assert!(self.WillChangeTransform());
        let combined_scale = self.ideal().device * self.ideal().page;
        let ideal = self.layer.GetIdealContentsScaleKey();
        if ideal < combined_scale * kMinScaleRatioForWillChangeTransform {
            return ideal * kMinScaleRatioForWillChangeTransform;
        }
        combined_scale
    }
    // Source: cc/layers/picture_layer_impl.cc:1234-1363.
    // Source: cc/layers/picture_layer_impl.h:233-233.
    fn ShouldAdjustRasterScale(&mut self) -> bool {
        use layerize_commit::geometry::cpp_min;
        if self.current().contents.x() == 0. || self.current().contents.y() == 0. {
            return true;
        }
        if self.SourceSizeChanged() {
            return true;
        }
        if self.layer.IsDirectlyCompositedImage() {
            if self.DirectImageScaleChanged() {
                return true;
            }
            let max = cpp_max(
                self.layer
                    .state_
                    .directly_composited_image_default_raster_scale_,
                self.MinimumContentsScale(),
            );
            if self.layer.raster_source_scale_key()
                < cpp_min(self.layer.ideal_source_scale_key(), max)
            {
                return true;
            }
            if self.layer.raster_source_scale_key() > 4. * self.layer.ideal_source_scale_key() {
                return true;
            }
            return false;
        }
        if self.WasAnimating() != self.Animating() {
            if self.Animating() {
                let maximum = self.MaximumAnimationScale();
                if maximum != self.current().contents.x() || maximum != self.current().contents.y()
                {
                    return true;
                }
            } else if !self.WillChangeTransform() {
                return true;
            }
        }
        let pinching = self.Pinching();
        if pinching && self.current().page != 0. {
            let ratio = self.ideal().page / self.current().page;
            if self.current().page > self.ideal().page || ratio > kMaxScaleRatioDuringPinch {
                return true;
            }
        }
        if !pinching && self.current().page != self.ideal().page {
            return true;
        }
        if self.current().device != self.ideal().device {
            return true;
        }
        let max = self.MaximumContentsScale();
        if self.current().contents.x() > max || self.current().contents.y() > max {
            return true;
        }
        let min = self.MinimumContentsScale();
        if self.current().contents.x() < min || self.current().contents.y() < min {
            return true;
        }
        if self.Animating() {
            if self.ViewportChanged() {
                return true;
            }
            if self.ideal().contents.x()
                > self.current().contents.x() * kRatioToAdjustRasterScaleForTransformAnimation
                || self.ideal().contents.y()
                    > self.current().contents.y() * kRatioToAdjustRasterScaleForTransformAnimation
            {
                if self.AnimationScaleNeedsUpdate() {
                    return true;
                }
            }
            return false;
        }
        if self.current().source == self.ideal().source {
            return false;
        }
        if self.WillChangeTransform() {
            let min = self.MinimumRasterContentsScaleForWillChangeTransform();
            if self.current().contents.x() >= min && self.current().contents.y() >= min {
                return false;
            }
        }
        true
    }
    // Source: cc/layers/picture_layer_impl.cc:1365-1445.
    // Source: cc/layers/picture_layer_impl.h:234-234.
    fn RecalculateRasterScales(&mut self) -> RasterScaleSelection {
        if self.layer.IsDirectlyCompositedImage() {
            let scale = self.CalculateDirectlyCompositedImageRasterScale();
            if self.ShouldDirectlyCompositeImage(scale) {
                return RasterScaleSelection::DirectImage(scale);
            }
        }
        let old_contents = self.current().contents;
        let old_page = self.current().page;
        let mut preserved = old_contents;
        let mut next = *self.ideal();
        let pinching = self.Pinching();
        if pinching && !old_contents.IsZero() {
            let zooming_out = old_page > self.ideal().page;
            let mut desired = cpp_max(old_contents.x(), old_contents.y());
            let ideal = self.layer.GetIdealContentsScaleKey();
            if zooming_out {
                while desired > ideal {
                    desired /= kMaxScaleRatioDuringPinch;
                }
            } else {
                while desired < ideal {
                    desired *= kMaxScaleRatioDuringPinch;
                }
            }
            if let Some(scale) = self.NearestTilingScale(desired, kSnapToExistingTilingRatio) {
                next.contents = scale;
            } else {
                next.contents = old_contents;
                let factor = desired / cpp_max(old_contents.x(), old_contents.y());
                next.contents.ScaleUniform(factor);
            }
            preserved = next.contents;
            next.page = cpp_max(
                next.contents.x() / next.source.x(),
                next.contents.y() / next.source.y(),
            ) / next.device;
        }
        if self.Animating() {
            self.AdjustRasterScaleForTransformAnimation(&mut next, preserved);
        }
        if self.WillChangeTransform() {
            let min = self.MinimumRasterContentsScaleForWillChangeTransform();
            next.contents.SetToMax(&Vector2dF::new(min, min));
        }
        let min = self.MinimumContentsScale();
        let max = self.MaximumContentsScale();
        next.contents.SetToMax(&Vector2dF::new(min, min));
        next.contents.SetToMin(&Vector2dF::new(max, max));
        debug_assert!(next.contents.x() >= min);
        debug_assert!(next.contents.y() >= min);
        debug_assert!(next.contents.x() <= max);
        debug_assert!(next.contents.y() <= max);
        RasterScaleSelection::Raster(next)
    }
    // Source: cc/layers/picture_layer_impl.cc:1447-1491.
    // Source: cc/layers/picture_layer_impl.h:235-236.
    fn AdjustRasterScaleForTransformAnimation(
        &mut self,
        next: &mut RasterScales,
        preserved: Vector2dF,
    ) {
        use layerize_commit::geometry::SizeF;
        debug_assert!(self.Animating());
        let maximum = self.MaximumAnimationScale();
        next.contents.SetToMax(&Vector2dF::new(maximum, maximum));
        if self.WillChangeTransform() {
            next.contents.SetToMax(&preserved);
        }
        let viewport = self.ViewportSize();
        const kMinViewportDimension: i32 = 500;
        let max_dimension = viewport
            .width()
            .max(viewport.height())
            .max(kMinViewportDimension) as f32;
        debug_assert!(max_dimension != 0.);
        let squared = max_dimension * max_dimension;
        let bounds = self.RecordedSize();
        let visible = SizeF::new(
            layerize_commit::geometry::cpp_min(bounds.width() as f32, max_dimension),
            layerize_commit::geometry::cpp_min(bounds.height() as f32, max_dimension),
        );
        let scaled = SizeF::new(
            visible.width() * next.contents.x(),
            visible.height() * next.contents.y(),
        );
        let area = scaled.width() * scaled.height();
        if area > squared {
            next.contents.ScaleUniform(1. / (area / squared).sqrt());
        }
    }
}
