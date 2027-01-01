//! Canonical EventHandler autoscroll owner, shared by mouse and ScrollManager.
use interaction_autoscroll::{
    IAutoscrollEngine, AutoscrollLayout, AutoscrollStopServices,
    SelectionAutoscrollFrame,
};
use interaction_scrolling::core::input::scroll_manager::{ScrollAutoscrollController, ScrollFrame};
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub enum AutoscrollHostEffect {
    AutoscrollSelectionActive(bool),
    AutoscrollStart { position: (f32, f32) },
    AutoscrollFling { velocity: (f32, f32) },
    AutoscrollEnd,
}
pub struct PageMouseAutoscroll {
    engine: Rc<dyn IAutoscrollEngine>,
    stop: Rc<dyn AutoscrollStopServices>,
}
impl PageMouseAutoscroll {
    pub fn new(
        engine: Rc<dyn IAutoscrollEngine>,
        stop: Rc<dyn AutoscrollStopServices>,
    ) -> Rc<Self> {
        Rc::new(Self { engine, stop })
    }
    pub fn Engine(&self) -> &dyn IAutoscrollEngine {
        self.engine.as_ref()
    }
    pub fn StopAutoscrollWithNodeRelease(&self, release: &dyn Fn(u64)) {
        struct Stop<'a> {
            host: &'a dyn AutoscrollStopServices,
            release: &'a dyn Fn(u64),
        }
        impl AutoscrollStopServices for Stop<'_> {
            fn StopNodeAutoscroll(&self, layout: &dyn AutoscrollLayout) {
                if let Some(node) = layout.NodeId() {
                    (self.release)(node);
                }
            }
            fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool) {
                self.host.NotifyAutoscrollForSelectionInMainFrame(active);
            }
            fn SystemAutoscrollEnd(&self) {
                self.host.SystemAutoscrollEnd();
            }
            fn SetCursorOverridden(&self, value: bool) {
                self.host.SetCursorOverridden(value);
            }
            fn UpdateCursor(&self) {
                self.host.UpdateCursor();
            }
        }
        self.engine.StopAutoscroll(&Stop {
            host: self.stop.as_ref(),
            release,
        });
    }
    pub fn NeedsAnimation(&self) -> bool {
        self.engine.NeedsAnimation()
    }
    /// Page::Animate asks the controller once for the frame of its active
    /// LayoutObject. Middle-click scrolling runs on the compositor.
    pub fn AnimationFrame(&self) -> Option<u64> {
        if !self.NeedsAnimation() {
            return None;
        }
        self.engine.AutoscrollFrameIdentity()
    }
    pub fn StopServices(&self) -> &dyn AutoscrollStopServices {
        self.stop.as_ref()
    }
    pub fn SelectionAutoscrollInProgress(&self) -> bool {
        self.engine.SelectionAutoscrollInProgress()
    }
    pub fn StopSelectionAutoscrollIfNeeded(&self) {
        if self.engine.SelectionAutoscrollInProgress() {
            self.engine.StopAutoscroll(self.stop.as_ref());
        }
    }
    pub fn StartAutoscrollForSelection(
        &self,
        frame: &dyn SelectionAutoscrollFrame,
        layout: Rc<dyn AutoscrollLayout>,
    ) {
        self.engine.StartAutoscrollForSelection(frame, layout);
    }
    pub fn Animate(
        &self,
        frame: &dyn SelectionAutoscrollFrame,
        now: interaction_input::base::time::time::TimeTicks,
    ) {
        self.engine.Animate(frame, now);
    }
}
/// Page::GetAutoscrollController() as each frame's Layout reaches it from
/// LayoutObject::WillBeDestroyed (layout_object.cc:4086-4091): the embedding
/// installs this Page's controller on every frame's LayoutEngine
/// (`ScrollMutation::SetAutoscrollController`).
impl layout::queries::LayoutAutoscrollController for PageMouseAutoscroll {
    fn StopAutoscrollIfNeeded(&self, layout_object: usize) {
        self.engine
            .StopAutoscrollIfNeeded(layout_object, self.stop.as_ref());
    }
}
impl ScrollAutoscrollController for PageMouseAutoscroll {
    fn StopAutoscroll(&self) {
        self.engine.StopAutoscroll(self.stop.as_ref());
    }
    fn StopAutoscrollWithNodeRelease(&self, release: &dyn Fn(u64)) {
        PageMouseAutoscroll::StopAutoscrollWithNodeRelease(self, release);
    }
    fn StopMiddleClickAutoscroll(&self, _: &Rc<ScrollFrame>) {
        self.engine.StopMiddleClickAutoscroll(self.stop.as_ref());
    }
    fn MiddleClickAutoscrollInProgress(&self) -> bool {
        self.engine.MiddleClickAutoscrollInProgress()
    }
}

