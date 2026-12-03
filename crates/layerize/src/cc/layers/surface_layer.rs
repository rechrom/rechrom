// Translation status: partial (resident range/property push complete;
// submission-state callback and host SurfaceRange registration remain host
// capabilities).
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/surface_layer.h:35-90,97-100,116-125;
//         cc/layers/surface_layer.cc:19-35,52-84,109-116,134-146,155-157,184-214.
use super::layer::{Layer, LayerContext, LayerObject, LayerRef};
use crate::{
    commit::{
        push_properties::MainLayerImpl, skia_region::SkRegion, surface_range::SurfaceRangeTypes,
        MainFamily,
    },
    runtime::paint_services::CpuMainPaintServices,
};
use std::sync::RwLock;

/// The SurfaceLayerImpl setters SurfaceLayer::PushPropertiesTo calls
/// (cc/layers/surface_layer.cc PushPropertiesTo).
// Kept: push target the compositor's LayerImpl implements.
pub trait SurfaceLayerImplTarget: MainLayerImpl<MainFamily> {
    fn SurfaceSetRange(
        &mut self,
        range: compositor_values::surface_id::SurfaceRange,
        deadline: Option<u32>,
        tree: &mut Self::ImplContext<'_>,
    );
    fn SurfaceSetStretchContentToFillBounds(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
    fn SurfaceSetIsReflection(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
}

/// Main-thread resident SurfaceLayer. It owns only the embed range and flags;
/// the child CompositorFrame remains wholly owned by Viz.
pub struct SurfaceLayer {
    base_: Layer,
    surface_range_: RwLock<compositor_values::surface_id::SurfaceRange>,
    deadline_in_frames_: RwLock<Option<u32>>,
    stretch_content_to_fill_bounds_: RwLock<bool>,
    is_reflection_: RwLock<bool>,
}

impl SurfaceLayer {
    pub fn Create(services: &CpuMainPaintServices) -> LayerRef {
        LayerRef::FromObject(Self::new(services))
    }
    pub fn new(services: &CpuMainPaintServices) -> Self {
        Self {
            base_: Layer::new(services),
            surface_range_: RwLock::new(MainFamily::DefaultSurfaceRange()),
            deadline_in_frames_: RwLock::new(Some(0)),
            stretch_content_to_fill_bounds_: RwLock::new(false),
            is_reflection_: RwLock::new(false),
        }
    }
    pub fn base(&self) -> &Layer {
        &self.base_
    }
    pub fn SetRange(
        &self,
        range: compositor_values::surface_id::SurfaceRange,
        deadline: Option<u32>,
        c: &mut LayerContext<'_>,
    ) {
        let mut current = self
            .surface_range_
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if MainFamily::SurfaceRangesEqual(&current, &range)
            && *self
                .deadline_in_frames_
                .read()
                .unwrap_or_else(|error| error.into_inner())
                == deadline
        {
            return;
        }
        *current = range;
        *self
            .deadline_in_frames_
            .write()
            .unwrap_or_else(|error| error.into_inner()) = deadline;
        drop(current);
        self.base_.UpdateDrawsContent(self, c);
        self.base_.SetNeedsCommit(c);
    }
    pub fn SetStretch(&self, value: bool, c: &mut LayerContext<'_>) {
        let mut current = self
            .stretch_content_to_fill_bounds_
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if *current == value {
            return;
        }
        *current = value;
        drop(current);
        self.base_
            .SetNeedsPushProperties(Layer::kChangedGeneralProperty, c);
    }
}

impl LayerObject for SurfaceLayer {
    fn base(&self) -> &Layer {
        &self.base_
    }
    fn AsSurfaceLayer(&self) -> Option<&SurfaceLayer> {
        Some(self)
    }
    fn HasDrawableContent(&self, c: &LayerContext<'_>) -> bool {
        let valid = {
            let range = self
                .surface_range_
                .read()
                .unwrap_or_else(|error| error.into_inner());
            MainFamily::SurfaceRangeIsValid(&range)
        };
        valid && self.base_.HasDrawableContent(c)
    }
    fn DerivedLayer(&self) -> super::layer::DerivedLayerRef<'_> {
        super::layer::DerivedLayerRef::Surface(self)
    }
}
impl SurfaceLayer {
    // Source: cc/layers/surface_layer.cc SurfaceLayer::CreateLayerImpl.
    pub(crate) fn CreateLayerImpl<L>(
        &self,
        tree: &mut dyn crate::commit::layer_impl_factory::LayerImplFactory<L>,
    ) -> Box<L> {
        tree.CreateSurfaceLayer(self.base_.id())
    }
    // Source: cc/layers/surface_layer.cc SurfaceLayer::PushPropertiesTo.
    pub(crate) fn PushDirtyPropertiesTo<T: SurfaceLayerImplTarget>(
        &self,
        target: &mut T,
        dirty: u8,
        commit: &mut crate::cc::trees::commit_state::CommitState<MainFamily>,
        c: &mut LayerContext<'_>,
        impl_tree: &mut T::ImplContext<'_>,
    ) {
        self.base_
            .PushDirtyPropertiesTo(target, dirty, commit, c, impl_tree);
        if dirty & Layer::kChangedGeneralProperty != 0 {
            let range = self
                .surface_range_
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            let deadline = self
                .deadline_in_frames_
                .write()
                .unwrap_or_else(|error| error.into_inner())
                .take();
            target.SurfaceSetRange(range, deadline, impl_tree);
            target.SurfaceSetStretchContentToFillBounds(
                *self
                    .stretch_content_to_fill_bounds_
                    .read()
                    .unwrap_or_else(|error| error.into_inner()),
                impl_tree,
            );
            target.SurfaceSetIsReflection(
                *self
                    .is_reflection_
                    .read()
                    .unwrap_or_else(|error| error.into_inner()),
                impl_tree,
            );
        }
    }
}
