//! Original Scrollbar and PaintLayerScrollableArea input owners.
//! Source scrollbar.cc:386-429; pointer_event_manager.cc:901-954;
//! paint_layer_scrollable_area.cc:900-933,2442-2515.
pub use crate::internal::layout_scrollable_area::NativeResizePlan;
pub use crate::internal::layout_scrollable_area::{
    NativeOverlayVisibilityUpdate, NativeScrollbarInteraction,
};
use crate::{
    internal::{
        layout_scrollable_area::{PaintLayerScrollableArea, ResizerHitTestType},
        scrollbar::Scrollbar,
    },
    layout_engine::LayoutEngine,
};
use foundation::{ Persistent};
#[derive(Clone)]
pub struct NativePointerResizeArea {
    area: Persistent<PaintLayerScrollableArea>,
}
#[derive(Clone, Copy, Debug)]
pub struct NativeMacScrollbarAnimationUpdate {
    pub compositor_element_id: foundation::CompositorElementId,
    pub target_node_id: u64,
    pub painted_opacity: f32,
    pub painted_thumb_width: i32,
    pub needs_repaint: bool,
    pub hidden_changed: bool,
}
/// Pointer commands carried by `LayoutMutation::Pointer`. Each runs exactly
/// the source owner call below and bypasses the generic mutation bookkeeping.
pub enum PointerMutation<'a> {
    /// ScrollableArea::FadeOverlayScrollbarsTimerFired.
    ScrollbarFadeTimerFired(&'a NativePointerResizeArea),
    /// PaintLayerScrollableArea::SetInResizeMode.
    SetResizeAreaInResizeMode {
        area: &'a NativePointerResizeArea,
        value: bool,
    },
}
impl NativePointerResizeArea {
    pub fn Identity(&self) -> usize {
        self.area.Get() as usize
    }
    fn area(&self) -> &PaintLayerScrollableArea {
        unsafe { &*self.area.Get() }
    }
}
impl LayoutEngine {
    pub fn PointerScrollbarInteraction(
        &self,
        scrollbar: &Scrollbar,
        interaction: NativeScrollbarInteraction,
        is_popup: bool,
    ) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)> {
        let _scope = self.NativeScrollPassScope();
        let area = unsafe { scrollbar.ScrollableArea().as_mut()? };
        if area.HasBeenDisposed() {
            return None;
        }
        if matches!(
            interaction,
            NativeScrollbarInteraction::Entered | NativeScrollbarInteraction::Exited
        ) {
            area.NotifyMacScrollbarMouseInteraction(
                scrollbar as *const _ as *mut _,
                matches!(interaction, NativeScrollbarInteraction::Entered),
            );
        }
        let update = area.HandleScrollbarInteraction(interaction, is_popup);
        Some((
            NativePointerResizeArea {
                area: Persistent::from_ptr(area),
            },
            update,
        ))
    }
    /// `LayoutMutation::Pointer` dispatch. `apply_mutation` calls this before
    /// any generic mutation bookkeeping, exactly as the former direct calls.
    #[inline]
    pub(crate) fn ApplyPointerMutation(&self, mutation: PointerMutation<'_>) -> bool {
        match mutation {
            PointerMutation::ScrollbarFadeTimerFired(area) => {
                self.PointerScrollbarFadeTimerFired(area)
            }
            PointerMutation::SetResizeAreaInResizeMode { area, value } => {
                self.SetPointerResizeAreaInResizeMode(area, value)
            }
        }
        true
    }
    pub(crate) fn PointerScrollbarFadeTimerFired(&self, area: &NativePointerResizeArea) {
        let _scope = self.NativeScrollPassScope();
        if !area.area().HasBeenDisposed() {
            unsafe { &mut *area.area.Get() }.FadeOverlayScrollbarsTimerFired();
        }
    }
    pub fn PublishPointerMacScrollbarAnimation(
        &self,
        scrollbar: &Scrollbar,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) -> Option<NativeMacScrollbarAnimationUpdate> {
        let _scope = self.NativeScrollPassScope();
        let Some(area) = (unsafe { scrollbar.ScrollableArea().as_mut() }) else {
            return None;
        };
        let orientation = scrollbar.Orientation();
        let hidden_before = area.ScrollbarsHiddenIfOverlay();
        if !area.PublishMacScrollbarAnimation(
            orientation
                == crate::internal::scrollbar_orientation::ScrollbarOrientation::kHorizontalScrollbar,
            thumb,
            track,
            width,
            thumb_dirty,
            track_dirty,
            hidden,
        ) {
            return None;
        }
        let box_ = unsafe { &*area.GetLayoutBox() };
        Some(NativeMacScrollbarAnimationUpdate {
            compositor_element_id: area.GetScrollbarElementId(orientation),
            target_node_id: box_.NearestDOMNodeId()?,
            painted_opacity: area.ScrollbarPaintedOpacity(orientation),
            painted_thumb_width: area.ScrollbarPaintedThumbWidth(scrollbar),
            needs_repaint: thumb_dirty || track_dirty,
            hidden_changed: hidden_before != area.ScrollbarsHiddenIfOverlay(),
        })
    }
    /// scrollbar.cc:226-231,845-855. Geometry is evaluated at the source
    /// ScrollAnimator's DesiredTargetOffset, preserving its native theme.
    pub fn PointerScrollbarTargetThumbGeometry(
        &self,
        scrollbar: &Scrollbar,
        target: gfx::Vector2dF,
    ) -> (i32, i32) {
        let _scope = self.NativeScrollPassScope();
        let state = scrollbar
            .InputScrollState()
            .expect("connected source scrollbar");
        let position = if state.horizontal {
            target.x() - state.minimum_offset.x()
        } else {
            target.y() - state.minimum_offset.y()
        };
        let geometry = scrollbar.ThemeGeometryAt(position);
        (
            geometry.track_position + geometry.thumb_position,
            geometry.thumb_length,
        )
    }
    pub fn PointerResizeAreaForNode(&self, node: u64) -> Option<NativePointerResizeArea> {
        let _scope = self.NativeScrollPassScope();
        let object = self.GetLayoutTree()?.GetLayoutObjectForNode(node)?;
        let layer = unsafe { object.EnclosingLayer().as_ref() }?;
        let area = unsafe { layer.GetLayoutObject().GetScrollableArea().as_ref() }?;
        (!area.HasBeenDisposed()).then(|| NativePointerResizeArea {
            area: Persistent::from_ptr(area as *const _ as *mut _),
        })
    }
    pub fn PointerResizeAreaInResizeMode(&self, area: &NativePointerResizeArea) -> bool {
        let _scope = self.NativeScrollPassScope();
        !area.area().HasBeenDisposed() && area.area().InResizeMode()
    }
    pub(crate) fn SetPointerResizeAreaInResizeMode(
        &self,
        area: &NativePointerResizeArea,
        value: bool,
    ) {
        let _scope = self.NativeScrollPassScope();
        if !area.area().HasBeenDisposed() {
            unsafe { &mut *area.area.Get() }.SetInResizeMode(value);
        }
    }
    pub fn PointerResizeAreaHasLayerAndLayoutBox(&self, area: &NativePointerResizeArea) -> bool {
        let _scope = self.NativeScrollPassScope();
        !area.area().HasBeenDisposed()
            && unsafe { area.area().GetLayoutBox().as_ref() }
                .is_some_and(|box_| !box_.Layer().is_null())
    }
    /// PaintLayerScrollableArea::IsAbsolutePointInResizeControl
    /// (paint_layer_scrollable_area.cc:2311-2322): a mouse press tests the
    /// pointer resizer (event_handler.cc:992-1000), a touch pointer the
    /// expanded touch resizer (pointer_event_manager.cc:901-954).
    pub fn PointerResizeAreaContainsPoint(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        hit_test_type: ResizerHitTestType,
    ) -> bool {
        let _scope = self.NativeScrollPassScope();
        !area.area().HasBeenDisposed()
            && area.area().IsAbsolutePointInResizeControl(&point, hit_test_type)
    }
    pub fn InitializePointerResizeTransform(
        &self,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform {
        let _scope = self.NativeScrollPassScope();
        area.area().InitializeResizeTransform(&point)
    }
    pub fn PlanPointerResize(
        &self,
        area: &NativePointerResizeArea,
        point_in_containing_frame: gfx::Point,
        transform: &gfx::Transform,
    ) -> Option<NativeResizePlan> {
        let _scope = self.NativeScrollPassScope();
        if area.area().HasBeenDisposed() {
            return None;
        }
        area.area()
            .PlanResizeInContainingFrame(point_in_containing_frame, transform)
    }
    pub fn PointerScrollbarPointFromRootFrame(
        &self,
        scrollbar: &Scrollbar,
        point_in_containing_frame: gfx::Point,
    ) -> gfx::Point {
        self.ScrollbarPointFromContainingFrame(scrollbar, point_in_containing_frame)
    }
}
