//! ChromeClient/LocalFrame leaves for the source middle-click controller,
//! implemented on the frame's `FrameClient`.
//! Source autoscroll_controller.cc:357-456,539-613; no controller state lives here.
use super::*;
use interaction::embedder::event_handler::AutoscrollHostEffect;
use interaction::embedder::event_handler::{AutoscrollFrame, AutoscrollStopServices, PanningCursor};

/// Frame::GetPage, through the tree's main frame (the Page outlives
/// every child frame).
fn MiddleClickPage(client: &FrameClient) -> Rc<PageState> {
    client
        .Tree()
        .and_then(|domain| domain.main_frame.Page())
        .expect("live middle-click Page")
}
fn Stop(client: &FrameClient) -> super::mouse_autoscroll::PageAutoscrollStop {
    super::mouse_autoscroll::PageAutoscrollStop(Rc::downgrade(&MiddleClickPage(client)))
}
impl AutoscrollStopServices for FrameClient {
    fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool) {
        Stop(self).NotifyAutoscrollForSelectionInMainFrame(active);
    }
    fn SystemAutoscrollEnd(&self) {
        Stop(self).SystemAutoscrollEnd();
    }
    fn SetCursorOverridden(&self, value: bool) {
        Stop(self).SetCursorOverridden(value);
    }
    fn UpdateCursor(&self) {
        Stop(self).UpdateCursor();
    }
}
impl AutoscrollFrame for FrameClient {
    fn VisualViewportMaximumScrollOffset(&self) -> (f64, f64) {
        let page = MiddleClickPage(self);
        let Some(facts) = page.PageScaleViewportFacts() else {
            return (0.0, 0.0);
        };
        let maximum = page.web_view_zoom.borrow().MaximumScrollOffset(&facts);
        (maximum.x() as f64, maximum.y() as f64)
    }
    fn DevicePixelRatio(&self) -> f32 {
        // The frame's ConstraintSpace (the main frame's Document shares the
        // Page's).
        let frame = self
            .EventHandlerFrameAt()
            .expect("attached Frame");
        let runtime = frame
            .domain
            .FrameDocument(frame.token)
            .expect("Frame Document");
        let dpr = runtime.constraints.borrow().device_pixel_ratio as f32;
        dpr
    }
    fn IsLocalRoot(&self) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.IsMainFrame())
    }
    fn HasView(&self) -> bool {
        self.EventHandlerFrameAt().is_some_and(|frame| {
            if !frame.IsMainFrame() && frame.domain.Frame(frame.token).is_none() {
                return false;
            }
            frame.View().is_some()
        })
    }
    fn SetPanningCursor(&self, cursor: PanningCursor) {
        use interaction::output::CursorType as C;
        let kind = match cursor {
            PanningCursor::NorthEast => C::kNorthEastPanning,
            PanningCursor::NorthWest => C::kNorthWestPanning,
            PanningCursor::North => C::kNorthPanning,
            PanningCursor::SouthEast => C::kSouthEastPanning,
            PanningCursor::SouthWest => C::kSouthWestPanning,
            PanningCursor::South => C::kSouthPanning,
            PanningCursor::East => C::kEastPanning,
            PanningCursor::West => C::kWestPanning,
            PanningCursor::Vertical => C::kMiddlePanningVertical,
            PanningCursor::Horizontal => C::kMiddlePanningHorizontal,
            PanningCursor::Middle => C::kMiddlePanning,
        };
        let page = MiddleClickPage(self);
        let cursor = interaction::output::Cursor::Standard(kind);
        page.interaction_engine.Current().HitTesting().ForceCursor(cursor);
    }
    fn SystemAutoscrollStart(
        &self,
        position: interaction::input_events::web::PointF,
    ) {
        MiddleClickPage(self)
            .client
            .borrow_mut()
            .DidAutoscroll(AutoscrollHostEffect::AutoscrollStart {
                position: (position.x(), position.y()),
            });
    }
    fn SystemAutoscrollFling(&self, velocity: (f32, f32)) {
        MiddleClickPage(self)
            .client
            .borrow_mut()
            .DidAutoscroll(AutoscrollHostEffect::AutoscrollFling { velocity });
    }
}
