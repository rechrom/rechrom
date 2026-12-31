//! Overlay animation only. Scrollbar layers, hit testing and scrolling
//! remain owned by the tree and input handler.
use super::*;

pub enum ScrollbarStyle {
    Android,
    Aura {
        thinning: TimeDelta,
        idle_scale: f32,
    },
}

pub struct ScrollbarInit {
    pub element: ElementId,
    pub opacity: f32,
    pub delay: TimeDelta,
    pub duration: TimeDelta,
    pub style: ScrollbarStyle,
}

// Kept: cc::ScrollbarAnimationController (cc/input/scrollbar_animation_controller.h).
pub trait IScrollbarAnimationController: 'static {
    fn Scrollbars(&self, client: &mut dyn ScrollbarAnimationControllerClient) -> Vec<InputLayerId>;
    fn Animate(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        now: TimeTicks,
    ) -> bool;
    fn DidScrollUpdate(&mut self, client: &mut dyn ScrollbarAnimationControllerClient);
    fn WillUpdateScroll(&mut self, client: &mut dyn ScrollbarAnimationControllerClient);
    fn DidRequestShow(&mut self, client: &mut dyn ScrollbarAnimationControllerClient);
    fn UpdateTickmarksVisibility(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        show: bool,
    );
    fn DidMouseDown(&mut self, client: &mut dyn ScrollbarAnimationControllerClient);
    fn DidMouseUp(&mut self, client: &mut dyn ScrollbarAnimationControllerClient);
    fn DidMouseLeave(&mut self, client: &mut dyn ScrollbarAnimationControllerClient);
    fn DidMouseMove(&mut self, client: &mut dyn ScrollbarAnimationControllerClient, point: PointF);
    fn ScrollbarsHidden(&self) -> bool;
    fn visibility_changed(&self) -> bool;
    fn ClearVisibilityChanged(&mut self);
    fn RunDelayedAnimationTask(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        task: ScrollbarAnimationTask,
    );
}

// Kept: cc::LayerTreeImpl::CreateScrollbarAnimationController and
// cc::LayerTreeHostImpl::AnimateScrollbars. The host lends live controllers
// for a tick and drops each one when its last scrollbar unregisters.
pub trait IScrollbarAnimationEngine {
    fn CreateController(
        &mut self,
        init: ScrollbarInit,
        client: &mut dyn ScrollbarInitializationClient,
    ) -> Box<dyn IScrollbarAnimationController>;
    fn Animate(
        &mut self,
        controllers: &mut dyn Iterator<Item = &mut dyn IScrollbarAnimationController>,
        client: &mut dyn ScrollbarAnimationControllerClient,
        time: TimeTicks,
    ) -> bool;
    fn Detach(&mut self) {}
}

pub struct ScrollbarAnimationEngine;
impl IScrollbarAnimationEngine for ScrollbarAnimationEngine {
    // Source: cc/trees/layer_tree_impl.cc:2212-2237.
    fn CreateController(
        &mut self,
        init: ScrollbarInit,
        client: &mut dyn ScrollbarInitializationClient,
    ) -> Box<dyn IScrollbarAnimationController> {
        let ScrollbarInit {
            element,
            opacity,
            delay,
            duration,
            style,
        } = init;
        match style {
            ScrollbarStyle::Android => {
                ScrollbarAnimationController::CreateScrollbarAnimationControllerAndroid(
                    element, client, delay, duration, opacity,
                )
            }
            ScrollbarStyle::Aura {
                thinning,
                idle_scale,
            } => ScrollbarAnimationController::CreateScrollbarAnimationControllerAuraOverlay(
                element, client, delay, duration, thinning, opacity, idle_scale,
            ),
        }
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5307-5313.
    fn Animate(
        &mut self,
        controllers: &mut dyn Iterator<Item = &mut dyn IScrollbarAnimationController>,
        client: &mut dyn ScrollbarAnimationControllerClient,
        time: TimeTicks,
    ) -> bool {
        let mut animated = false;
        for controller in controllers {
            animated |= controller.Animate(client, time);
        }
        animated
    }
}

impl IScrollbarAnimationController for ScrollbarAnimationController {
    fn Scrollbars(&self, client: &mut dyn ScrollbarAnimationControllerClient) -> Vec<InputLayerId> {
        ScrollbarAnimationController::Scrollbars(self, client)
    }
    fn Animate(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        now: TimeTicks,
    ) -> bool {
        ScrollbarAnimationController::Animate(self, client, now)
    }
    fn DidScrollUpdate(&mut self, client: &mut dyn ScrollbarAnimationControllerClient) {
        ScrollbarAnimationController::DidScrollUpdate(self, client)
    }
    fn WillUpdateScroll(&mut self, client: &mut dyn ScrollbarAnimationControllerClient) {
        ScrollbarAnimationController::WillUpdateScroll(self, client)
    }
    fn DidRequestShow(&mut self, client: &mut dyn ScrollbarAnimationControllerClient) {
        ScrollbarAnimationController::DidRequestShow(self, client)
    }
    fn UpdateTickmarksVisibility(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        show: bool,
    ) {
        ScrollbarAnimationController::UpdateTickmarksVisibility(self, client, show)
    }
    fn DidMouseDown(&mut self, client: &mut dyn ScrollbarAnimationControllerClient) {
        ScrollbarAnimationController::DidMouseDown(self, client)
    }
    fn DidMouseUp(&mut self, client: &mut dyn ScrollbarAnimationControllerClient) {
        ScrollbarAnimationController::DidMouseUp(self, client)
    }
    fn DidMouseLeave(&mut self, client: &mut dyn ScrollbarAnimationControllerClient) {
        ScrollbarAnimationController::DidMouseLeave(self, client)
    }
    fn DidMouseMove(&mut self, client: &mut dyn ScrollbarAnimationControllerClient, point: PointF) {
        ScrollbarAnimationController::DidMouseMove(self, client, point)
    }
    fn ScrollbarsHidden(&self) -> bool {
        ScrollbarAnimationController::ScrollbarsHidden(self)
    }
    fn visibility_changed(&self) -> bool {
        ScrollbarAnimationController::visibility_changed(self)
    }
    fn ClearVisibilityChanged(&mut self) {
        ScrollbarAnimationController::ClearVisibilityChanged(self)
    }
    fn RunDelayedAnimationTask(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        task: ScrollbarAnimationTask,
    ) {
        ScrollbarAnimationController::RunDelayedAnimationTask(self, client, task)
    }
}
