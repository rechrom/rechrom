//! The doors of the main compositor half: `Apply(LayerizeMutation)` for every
//! outside input, `Update` for Blink's LocalFrameView::
//! PushPaintArtifactToCompositor and the borrowed `Query` read view. The
//! owner methods behind them stay crate-private; ProxyMain (the boundary-6
//! host, `layerize::host`) drives the rest of the engine during
//! BeginMainFrame.
use super::LayerizeEngine;
use crate::{
    commit::{layerize_error::LayerizeError, layerize_family::LayerizeFamily, skia_region::SkRegion},
    mutation::{LayerizeMutation, LayerizeUpdateInput, LayerizeUpdateResult},
    queries::LayerizeQuery,
};
use foundation::LifecycleInvalidation;

impl<F: LayerizeFamily> LayerizeEngine<F> {
    /// The single input door. Each variant calls the owner method Blink calls
    /// on the main LayerTreeHost, AnimationHost or PAC (see
    /// `LayerizeMutation`). The owners request their commit through ProxyMain
    /// themselves; the result names only the document phases left dirty.
    pub fn Apply(&mut self, mutation: LayerizeMutation<'_>) -> LifecycleInvalidation {
        let paint_if_rejected = |accepted: bool| {
            if accepted {
                LifecycleInvalidation::NONE
            } else {
                LifecycleInvalidation::PAINT
            }
        };
        match mutation {
            // cc/trees/layer_tree_host.cc:1477-1532.
            LayerizeMutation::SetViewportRectAndScale {
                device_viewport_rect,
                device_scale_factor,
                local_surface_id_from_parent,
            } => {
                self.MainMut().SetViewportRectAndScale(
                    device_viewport_rect,
                    device_scale_factor,
                    local_surface_id_from_parent,
                );
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:5362-5368 -> layer_tree_host.cc:1592-1625.
            LayerizeMutation::SetPageScaleFactorAndLimits {
                page_scale_factor,
                min_page_scale_factor,
                max_page_scale_factor,
            } => {
                self.MainMut().SetPageScaleFactorAndLimits(
                    page_scale_factor,
                    min_page_scale_factor,
                    max_page_scale_factor,
                );
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:1738-1744 -> layer_tree_host.cc:1627-1636.
            LayerizeMutation::StartPageScaleAnimation {
                target_offset,
                use_anchor,
                scale,
                duration,
            } => {
                self.MainMut()
                    .StartPageScaleAnimation(target_offset, use_anchor, scale, duration);
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:2220-2222 -> layer_tree_host.cc:1459-1465.
            LayerizeMutation::SetHaveScrollEventHandlers(value) => {
                self.MainMut().SetHaveScrollEventHandlers(value);
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:2224-2233 -> layer_tree_host.cc:1467-1475.
            LayerizeMutation::SetEventListenerProperties { class, properties } => {
                self.MainMut().SetEventListenerProperties(class, properties);
                LifecycleInvalidation::NONE
            }
            // cc::Animation::AddKeyframeModel / RemoveKeyframeModel, then
            // SetMutatorsNeedCommit (animation_host.cc:485-518).
            LayerizeMutation::PropertyAnimation(mutation) => {
                self.ApplySourcePropertyAnimation(mutation);
                LifecycleInvalidation::NONE
            }
            // paint_artifact_compositor.cc:1458-1469,1479-1495.
            LayerizeMutation::CompositedAnimationProperties(update) => {
                paint_if_rejected(self.ApplyCompositedAnimationProperties(update))
            }
            // painted_scrollbar_layer.cc:185-283.
            LayerizeMutation::ScrollbarPaint {
                element,
                opacity,
                thumb_width,
                needs_repaint,
            } => paint_if_rejected(self.ApplyScrollbarPaintMutation(
                element,
                opacity,
                thumb_width,
                needs_repaint,
            )),
        }
    }

    /// The read door: a borrowed view over this live owner.
    pub fn Query(&self) -> LayerizeQuery<'_, F> {
        LayerizeQuery::new(self)
    }
}

/// The canvas-child publication of `Update` is the CPU SkRegion recording
/// (see `UpdatePaintArtifact`).
impl<F: LayerizeFamily<Skia = SkRegion>> LayerizeEngine<F> {
    /// The lifecycle door: Blink's LocalFrameView::
    /// PushPaintArtifactToCompositor (local_frame_view.cc:3253-3348), run at
    /// the end of every lifecycle update that reached Paint
    /// (local_frame_view.cc:2965-2975), including the one ProxyMain::
    /// BeginMainFrame runs. Validates the producer metadata once, then
    /// PaintArtifactCompositor::Update against the previously pushed
    /// artifact and the publication of PAC's canvas-child recordings for
    /// this source frame. The artifact becomes the resident one.
    pub fn Update(
        &mut self,
        input: LayerizeUpdateInput<'_>,
    ) -> Result<LayerizeUpdateResult, LayerizeError> {
        let prepared = self.PrepareInput(input.artifact.clone())?;
        let canvas_child_records = self.UpdatePaintArtifact(input.artifact, prepared, input.sequence)?;
        Ok(LayerizeUpdateResult {
            canvas_child_records,
        })
    }
}

// The main LayerTreeHost is lent to the impl thread inside the protected
// commit sequence (moved from the Page's main_compositor).
#[allow(dead_code)]
const _: () = {
    fn assert_send_ref<T: Send + ?Sized>(_: &T) {}
    fn assertions(engine: &LayerizeEngine<crate::commit::MainFamily>) {
        assert_send_ref(engine.Main());
    }
};
