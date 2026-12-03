// Translation status: complete
// Copyright 2019 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/scrollbar_layer_base.h:1-14,56-59; cc/layers/scrollbar_layer_base.cc:1-16,102.
use super::layer::{Layer, LayerBorrow, LayerObject, LayerRef};
use super::layer::LayerContext;
use crate::{
    adapter::input_types::ElementId,
    cc::{
        base::protected_sequence_synchronizer::ProtectedSequenceReadable,
        input::scrollbar::{Scrollbar as _, ScrollbarOrientation},
        trees::commit_state::CommitState,
    },
    commit::{push_properties::MainLayerImpl, skia_region::SkRegion, MainFamily},
    runtime::paint_services::CpuMainPaintServices,
};
use std::sync::Arc;

/// Typed external capability failure, surfaced by the Page command boundary.
/// This is not a compositor fallback or a fabricated derived layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbarConstructorUnavailable {
    Painted,
    NinePatchThumb,
}

/// The ScrollbarLayerImplBase setters ScrollbarLayerBase::PushPropertiesTo
/// calls (cc/layers/scrollbar_layer_base.cc:82-96) on the resident push target.
// Kept: push target the compositor's LayerImpl implements.
pub trait ScrollbarLayerImplTarget: MainLayerImpl<MainFamily> {
    fn scrollbar_orientation(&self) -> ScrollbarOrientation;
    fn scrollbar_is_left_side_vertical(&self) -> bool;
    fn scrollbar_SetHasFindInPageTickmarks(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
    fn scrollbar_SetScrollElementId(&mut self, value: ElementId, tree: &mut Self::ImplContext<'_>);
}
// Source: cc/layers/scrollbar_layer_base.h:32-37.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbarLayerType {
    kSolidColor,
    kPainted,
    kNinePatchThumb,
}
// Source: cc/layers/scrollbar_layer_base.h:14-55. Source abstract derived owner.
pub struct ScrollbarLayerBase {
    base_: Layer,
    orientation_: ScrollbarOrientation,
    is_left_side_vertical_scrollbar_: bool,
    scroll_element_id_: ProtectedSequenceReadable<ElementId>,
    has_find_in_page_tickmarks_: ProtectedSequenceReadable<bool>,
}
/// Native virtual scrollbar-class identity and actual resident base projection.
pub trait ScrollbarLayerObject: LayerObject {
    fn scrollbar_base(&self) -> &ScrollbarLayerBase;
    fn GetScrollbarLayerType(&self) -> ScrollbarLayerType;
    fn AsSolidColorScrollbarLayer(&self) -> Option<&super::solid_color_scrollbar_layer::SolidColorScrollbarLayer> {
        None
    }
}
impl ScrollbarLayerBase {
    // Source: cc/layers/scrollbar_layer_base.h:40-41; cc/layers/scrollbar_layer_base.cc:18-21.
    pub fn new(
        orientation: ScrollbarOrientation,
        is_left_side_vertical_scrollbar: bool,
        services: &CpuMainPaintServices,
    ) -> Self {
        Self {
            base_: Layer::new(services),
            orientation_: orientation,
            is_left_side_vertical_scrollbar_: is_left_side_vertical_scrollbar,
            scroll_element_id_: ProtectedSequenceReadable::new(Default::default()),
            has_find_in_page_tickmarks_: ProtectedSequenceReadable::new(false),
        }
    }
    pub fn base(&self) -> &Layer {
        &self.base_
    }
    // Source: cc/layers/scrollbar_layer_base.h:21.
    pub fn scroll_element_id(&self, c: &LayerContext<'_>) -> ElementId {
        *self.scroll_element_id_.Read(&self.base_.Synchronization(c))
    }
    // Source: cc/layers/scrollbar_layer_base.h:23.
    pub fn orientation(&self) -> ScrollbarOrientation {
        self.orientation_
    }
    // Source: cc/layers/scrollbar_layer_base.h:24-26.
    pub fn is_left_side_vertical_scrollbar(&self) -> bool {
        self.is_left_side_vertical_scrollbar_
    }
    // Source: cc/layers/scrollbar_layer_base.h:27-29.
    pub fn has_find_in_page_tickmarks(&self, c: &LayerContext<'_>) -> bool {
        *self
            .has_find_in_page_tickmarks_
            .Read(&self.base_.Synchronization(c))
    }
    // Source: cc/layers/scrollbar_layer_base.h:20; cc/layers/scrollbar_layer_base.cc:64-70.
    pub fn SetScrollElementId(&self, element_id: ElementId, c: &mut LayerContext<'_>) {
        if element_id == *self.scroll_element_id_.Read(&self.base_.Synchronization(c)) {
            return;
        }
        *self
            .scroll_element_id_
            .Write(&self.base_.Synchronization(c)) = element_id;
        self.base_.SetNeedsCommit(c);
    }
    // Source: cc/layers/scrollbar_layer_base.h:30; cc/layers/scrollbar_layer_base.cc:72-80.
    pub fn SetHasFindInPageTickmarks(&self, value: bool, c: &mut LayerContext<'_>) -> bool {
        if *self
            .has_find_in_page_tickmarks_
            .Read(&self.base_.Synchronization(c))
            == value
        {
            return false;
        }
        *self
            .has_find_in_page_tickmarks_
            .Write(&self.base_.Synchronization(c)) = value;
        self.base_
            .SetNeedsPushProperties(Layer::kChangedGeneralProperty, c);
        true
    }
    // Source: cc/layers/scrollbar_layer_base.h:49; cc/layers/scrollbar_layer_base.cc:98-100.
    pub fn IsScrollbarLayerForTesting(&self) -> bool {
        true
    }
}
impl ScrollbarLayerBase {
    // Source: cc/layers/scrollbar_layer_base.h:44-46; cc/layers/scrollbar_layer_base.cc:82-96.
    pub fn PushDirtyPropertiesTo<T: ScrollbarLayerImplTarget>(
        &self,
        target: &mut T,
        dirty: u8,
        commit: &mut CommitState<MainFamily>,
        c: &mut LayerContext<'_>,
        tree: &mut T::ImplContext<'_>,
    ) {
        self.base_
            .PushDirtyPropertiesTo(target, dirty, commit, c, tree);
        if dirty & Layer::kChangedGeneralProperty != 0 {
            debug_assert_eq!(target.scrollbar_orientation(), self.orientation_);
            debug_assert_eq!(
                target.scrollbar_is_left_side_vertical(),
                self.is_left_side_vertical_scrollbar_
            );
            target.scrollbar_SetHasFindInPageTickmarks(
                *self
                    .has_find_in_page_tickmarks_
                    .Read(&self.base_.Synchronization(c)),
                tree,
            );
            target.scrollbar_SetScrollElementId(
                *self.scroll_element_id_.Read(&self.base_.Synchronization(c)),
                tree,
            );
        }
    }
    // Source: cc/layers/scrollbar_layer_base.h:42; cc/layers/scrollbar_layer_base.cc:23.
    // Native defaulted derived destructor owns no extra payload. Protected fields
    // contain only scalar values; the canonical Layer shutdown remains unique.
}
impl ScrollbarLayerBase {
    // Source: cc/layers/scrollbar_layer_base.h:16-18; cc/layers/scrollbar_layer_base.cc:25-62.
    pub fn CreateOrReuse(
        scrollbar: Arc<crate::runtime::paint::Scrollbar>,
        mut existing: Option<LayerBorrow>,
        c: &mut LayerContext<'_>,
    ) -> Result<LayerRef, ScrollbarConstructorUnavailable> {
        let mut needed = ScrollbarLayerType::kPainted;
        if scrollbar.IsSolidColor() {
            needed = ScrollbarLayerType::kSolidColor;
        } else if scrollbar.UsesNinePatchThumbResource() {
            debug_assert!(scrollbar.IsOverlay());
            needed = ScrollbarLayerType::kNinePatchThumb;
        }
        if existing.as_ref().is_some_and(|layer| {
            layer.WithSourceRef(c, |object, _| {
                let layer = object
                    .AsScrollbarLayer()
                    .expect("native scrollbar static_cast requires its actual resident subtype");
                layer.GetScrollbarLayerType() != needed
                    || layer.scrollbar_base().orientation() != scrollbar.Orientation()
                    || layer.scrollbar_base().is_left_side_vertical_scrollbar()
                        != scrollbar.IsLeftSideVerticalScrollbar()
            })
        }) {
            existing = None;
        }
        match needed {
            ScrollbarLayerType::kSolidColor => Ok(
                super::solid_color_scrollbar_layer::SolidColorScrollbarLayer::CreateOrReuse(
                    scrollbar, existing, c,
                ),
            ),
            ScrollbarLayerType::kPainted => Ok(
                super::painted_scrollbar_layer::PaintedScrollbarLayer::CreateOrReuse(
                    scrollbar, existing, c,
                ),
            ),
            // Rust external capability error only: NinePatchThumbScrollbarLayer
            // is not translated. Native selection/reuse above is unchanged;
            // a missing owner never becomes a stand-in layer.
            ScrollbarLayerType::kNinePatchThumb => {
                Err(ScrollbarConstructorUnavailable::NinePatchThumb)
            }
        }
        // The exhaustive native enum match makes source NOTREACHED unreachable.
    }
}
