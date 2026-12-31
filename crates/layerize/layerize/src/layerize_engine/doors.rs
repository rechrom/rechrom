//! The doors of the main compositor half: `Apply(LayerizeMutation)` for every
//! outside input, `Update` for Blink's LocalFrameView::
//! PushPaintArtifactToCompositor and the borrowed `Query` read view. The
//! owner methods behind them stay crate-private; ProxyMain (the boundary-6
//! host, `layerize::host`) drives the rest of the engine during
//! BeginMainFrame.
use super::{LayerizeEngine, MainHostMutation, PaintArtifactMutation, PaintArtifactUpdate};
use crate::{
    commit::layerize_error::LayerizeError,
    mutation::{LayerizeMutation, LayerizeUpdateInput, LayerizeUpdateResult},
    queries::LayerizeQuery,
};
use foundation::LifecycleInvalidation;
use std::sync::Arc;

impl LayerizeEngine {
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
                self.host.Apply(MainHostMutation::SetViewportRectAndScale(
                    device_viewport_rect,
                    device_scale_factor,
                    local_surface_id_from_parent,
                ));
                LifecycleInvalidation::NONE
            }
            // widget_base.cc:564-566 -> layer_tree_host.cc:1543-1551.
            LayerizeMutation::SetVisualDeviceViewportSize(size) => {
                self.host
                    .Apply(MainHostMutation::SetVisualDeviceViewportSize(size));
                LifecycleInvalidation::NONE
            }
            LayerizeMutation::SetTopOverscrollColor(color) => {
                self.host
                    .Apply(MainHostMutation::SetTopOverscrollColor(color));
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:5362-5368 -> layer_tree_host.cc:1592-1625.
            LayerizeMutation::SetPageScaleFactorAndLimits {
                page_scale_factor,
                min_page_scale_factor,
                max_page_scale_factor,
            } => {
                self.host
                    .Apply(MainHostMutation::SetPageScaleFactorAndLimits(
                        page_scale_factor,
                        min_page_scale_factor,
                        max_page_scale_factor,
                    ));
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:1738-1744 -> layer_tree_host.cc:1627-1636.
            LayerizeMutation::StartPageScaleAnimation {
                target_offset,
                use_anchor,
                scale,
                duration,
            } => {
                self.host.Apply(MainHostMutation::StartPageScaleAnimation(
                    target_offset,
                    use_anchor,
                    scale,
                    duration,
                ));
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:2220-2222 -> layer_tree_host.cc:1459-1465.
            LayerizeMutation::SetHaveScrollEventHandlers(value) => {
                self.host
                    .Apply(MainHostMutation::SetHaveScrollEventHandlers(value));
                LifecycleInvalidation::NONE
            }
            // web_frame_widget_impl.cc:2224-2233 -> layer_tree_host.cc:1467-1475.
            LayerizeMutation::SetEventListenerProperties { class, properties } => {
                self.host
                    .Apply(MainHostMutation::SetEventListenerProperties(
                        class, properties,
                    ));
                LifecycleInvalidation::NONE
            }
            // cc::Animation::AddKeyframeModel / RemoveKeyframeModel, then
            // SetMutatorsNeedCommit (animation_host.cc:485-518).
            LayerizeMutation::PropertyAnimation(mutation) => {
                self.ApplySourcePropertyAnimation(mutation);
                LifecycleInvalidation::NONE
            }
            LayerizeMutation::ScrollAnimation(mutation) => {
                self.ApplySourceScrollAnimation(mutation);
                LifecycleInvalidation::NONE
            }
            // paint_artifact_compositor.cc:1458-1469,1479-1495.
            LayerizeMutation::CompositedAnimationProperties(update) => {
                paint_if_rejected(self.ApplyToCompositor(
                    PaintArtifactMutation::CompositedAnimationProperties(update),
                ))
            }
            // painted_scrollbar_layer.cc:185-283.
            LayerizeMutation::ScrollbarPaint {
                element,
                opacity,
                thumb_width,
                needs_repaint,
            } => paint_if_rejected(
                self.ApplyToCompositor(PaintArtifactMutation::ScrollbarPaint {
                    element,
                    opacity,
                    thumb_width,
                    needs_repaint,
                }),
            ),
            // scrolling_coordinator.cc:103-112 -> paint_artifact_compositor.cc:
            // 1520-1533. A rejected offset needs no document phase: the
            // scroll offset change already scheduled the lifecycle whose PAC
            // update carries it.
            LayerizeMutation::DirectlySetScrollOffset { element, offset } => {
                self.ApplyToCompositor(PaintArtifactMutation::DirectlySetScrollOffset(
                    element, &offset,
                ));
                LifecycleInvalidation::NONE
            }
            // layer_tree_host.cc:2068-2083.
            LayerizeMutation::QueueImageDecode {
                image,
                callback,
                speculative,
            } => {
                self.QueueImageDecode(image, callback, speculative);
                LifecycleInvalidation::NONE
            }
            // layer_tree_host.cc:1372-1376.
            LayerizeMutation::RequestPresentationTimeForNextFrame(callback) => {
                self.host
                    .Apply(MainHostMutation::RequestPresentationTimeForNextFrame(
                        callback,
                    ));
                LifecycleInvalidation::NONE
            }
            // layer_tree_host.cc:1378-1382.
            LayerizeMutation::RequestSuccessfulPresentationTimeForNextFrame(callback) => {
                self.host.Apply(
                    MainHostMutation::RequestSuccessfulPresentationTimeForNextFrame(callback),
                );
                LifecycleInvalidation::NONE
            }
        }
    }

    /// The read door: a borrowed view over this live owner.
    pub fn Query(&self) -> LayerizeQuery<'_> {
        LayerizeQuery::new(self)
    }
}

impl LayerizeEngine {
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
        let prepared = self.paint.PrepareInput(input.artifact.clone())?;
        let prepare_trace =
            browser_tracing::span("layerize", "Layerize.UpdatePaintArtifact.Prepare");

        let pac = self.pac.as_mut().expect("active paint artifact compositor");
        // ChromeClient::AttachRootLayer, local_frame_view.cc:3272.
        if !self.host.HasRootLayer() {
            self.host.SetRootLayer(pac.RootLayer().cloned());
        }
        let source_frame = u64::try_from(self.host.SourceFrameNumber())
            .expect("source main-frame number is nonnegative");
        let layer = self.host.Layers();
        drop(prepare_trace);
        let output = pac.Update(
            PaintArtifactUpdate {
                input: prepared,
                previous: self.previous_artifact.as_ref(),
                source_frame,
                lcd_text_preference: input.lcd_text_preference,
            },
            layer,
        )?;
        self.previous_artifact = Some(Arc::clone(input.artifact));
        Ok(output)
    }
}
