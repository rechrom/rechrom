//! Original Scrollbar and PaintLayerScrollableArea input owners.
//! Source scrollbar.cc:386-429; pointer_event_manager.cc:901-954;
//! paint_layer_scrollable_area.cc:900-933,2442-2515.
pub use crate::internal::layout_scrollable_area::NativeResizePlan;
use crate::internal::layout_scrollable_area::PaintLayerScrollableArea;
pub use crate::internal::layout_scrollable_area::{
    NativeOverlayVisibilityUpdate, NativeScrollbarInteraction,
};
use crate::layout_engine::LayoutRead;
use foundation::Persistent;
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
    pub fn new(area: Persistent<PaintLayerScrollableArea>) -> Self {
        assert!(!area.Get().is_null(), "pointer area must be live");
        Self { area }
    }

    /// A detached scrollbar can outlive its layer. Keep the pinned area
    /// private and check disposal again at the time of each command.
    pub fn FadeOverlayScrollbarsTimerFired(&self, pass: LayoutRead<'_>) {
        pass.WithLayoutTables(|| {
            let area = unsafe { &mut *self.area.Get() };
            if !area.HasBeenDisposed() {
                area.FadeOverlayScrollbarsTimerFired();
            }
        });
    }

    pub fn SetInResizeMode(&self, pass: LayoutRead<'_>, value: bool) {
        pass.WithLayoutTables(|| {
            let area = unsafe { &mut *self.area.Get() };
            if !area.HasBeenDisposed() {
                area.SetInResizeMode(value);
            }
        });
    }

    pub fn WithArea<R>(
        &self,
        pass: LayoutRead<'_>,
        query: impl FnOnce(&PaintLayerScrollableArea) -> R,
    ) -> R {
        pass.WithLayoutTables(|| query(unsafe { &*self.area.Get() }))
    }
}
