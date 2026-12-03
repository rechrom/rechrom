// Translation status: complete
// Copyright 2012 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/solid_color_layer.h:1-17,22-23,38-40;
//         cc/layers/solid_color_layer.cc:1-12,48.
use crate::commit::skia_region::SkRegion;
use crate::commit::paint::Picture;
use super::layer::{Layer, LayerContext, LayerObject, LayerRef};
use crate::{
    runtime::paint_services::CpuMainPaintServices,
};
use compositor_values::color4f::Color4f;
use std::sync::Arc;
// Source: cc/layers/solid_color_layer.h:18-37. Native empty derived resident owner.
pub struct SolidColorLayer {
    base_: Layer,
}
impl SolidColorLayer {
    // Source: cc/layers/solid_color_layer.h:20; cc/layers/solid_color_layer.cc:19-21.
    pub fn Create(services: &CpuMainPaintServices) -> LayerRef {
        LayerRef::FromObject(Self::new(services))
    }
    // Source: cc/layers/solid_color_layer.h:33; cc/layers/solid_color_layer.cc:23.
    pub fn new(services: &CpuMainPaintServices) -> Self {
        Self {
            base_: Layer::new(services),
        }
    }
    pub fn base(&self) -> &Layer {
        &self.base_
    }
    // Source: cc/layers/solid_color_layer.h:25-26; cc/layers/solid_color_layer.cc:14-17.
    pub(crate) fn CreateLayerImpl<L>(
        &self,
        tree: &mut dyn crate::commit::layer_impl_factory::LayerImplFactory<L>,
    ) -> Box<L> {
        tree.CreateSolidColorLayer(self.base_.id())
    }
}
impl LayerObject for SolidColorLayer {
    fn base(&self) -> &Layer {
        &self.base_
    }
    fn DerivedLayer(&self) -> super::layer::DerivedLayerRef<'_> {
        super::layer::DerivedLayerRef::SolidColor(self)
    }
    // Source: cc/layers/solid_color_layer.h:28; cc/layers/solid_color_layer.cc:27-31.
    fn SetBackgroundColor(&self, color: Color4f, c: &mut LayerContext<'_>) {
        self.base_.SetContentsOpaque(color.alpha == 1., c);
        self.base_.SetBackgroundColor(color, c);
        self.base_.UpdateDrawsContent(self, c);
    }
    // Source: cc/layers/solid_color_layer.h:29; cc/layers/solid_color_layer.cc:33-42.
    fn GetPicture(&self, c: &mut LayerContext<'_>) -> Option<Arc<Picture>> {
        if !self.base_.draws_content(c) || self.base_.bounds(c).IsEmpty() {
            return None;
        }
        let mut recorder = c.Services().CreatePictureRecorder();
        let bounds = self.base_.bounds(c);
        recorder.BeginRecording(bounds.width(), bounds.height());
        recorder.DrawColor(self.base_.background_color(c));
        Some(recorder.FinishRecordingAsPicture())
    }
    // Source: cc/layers/solid_color_layer.h:30; cc/layers/solid_color_layer.cc:44-46.
    fn IsSolidColorLayerForTesting(&self) -> bool {
        true
    }
}
// Source: cc/layers/solid_color_layer.h:36; cc/layers/solid_color_layer.cc:25.
// Native defaulted derived destructor has no payload; LayerObject's default
// ShutdownLayer invokes the unique canonical base destructor synchronously.
