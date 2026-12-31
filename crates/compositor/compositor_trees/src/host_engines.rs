//! Sequence-local components moved into a host for its lifetime. Shutdown
//! returns the same boxes to the compositor for subsequent attachment.
use crate::cc::trees::{
    image_animation_controller::IImageAnimationEngine,
    layer_tree_settings::{LayerTreeSettings, ScrollbarAnimator},
};
use compositor_input::{
    browser_controls_offset_manager::IBrowserControlsEngine,
    input_types::ElementId,
    page_scale_animation::{PageScaleRequest, PageScaleSample},
    page_scale_engine::IPageScaleAnimationEngine,
    scrollbar_animation_controller::{
        IScrollbarAnimationController, IScrollbarAnimationEngine,
        ScrollbarAnimationControllerClient, ScrollbarInit, ScrollbarStyle,
    },
    scrollbar_controller_boundary::ScrollbarInitializationClient,
    viewport::IViewportEngine,
};
use std::collections::HashMap;

pub struct HostEngines {
    pub draw: std::rc::Rc<crate::cc::trees::draw_property_utils::engines::TreeDrawEngines>,
    pub viewport: Box<dyn IViewportEngine>,
    pub page_scale: Option<Box<dyn IPageScaleAnimationEngine>>,
    pub images: Option<Box<dyn IImageAnimationEngine>>,
    pub controls: Option<Box<dyn IBrowserControlsEngine>>,
    pub scrollbars: Option<Box<dyn IScrollbarAnimationEngine>>,
}

/// Both activation and pinch-end enqueue a zoom. A direct zoom waits for
/// the same safe frame boundary, without keeping a curve or requesting ticks
/// after the endpoint has been applied.
pub enum PageScalePlayback {
    Animated(Box<dyn IPageScaleAnimationEngine>),
    Direct(Option<PageScaleSample>),
}

impl PageScalePlayback {
    pub(crate) fn new(engine: Option<Box<dyn IPageScaleAnimationEngine>>) -> Self {
        match engine {
            Some(engine) => Self::Animated(engine),
            None => Self::Direct(None),
        }
    }

    pub(crate) fn start(&mut self, request: &PageScaleRequest) {
        match self {
            Self::Animated(engine) => engine.Start(request),
            Self::Direct(pending) => *pending = Some(request.Endpoint()),
        }
    }

    pub(crate) fn active(&self) -> bool {
        match self {
            Self::Animated(engine) => engine.IsActive(),
            Self::Direct(pending) => pending.is_some(),
        }
    }

    pub(crate) fn tick(
        &mut self,
        time: compositor_scheduler::TimeTicks,
    ) -> Option<PageScaleSample> {
        match self {
            Self::Animated(engine) => engine.Tick(time),
            Self::Direct(pending) => pending.take(),
        }
    }

    pub(crate) fn detach(self) -> Option<Box<dyn IPageScaleAnimationEngine>> {
        match self {
            Self::Animated(mut engine) => {
                engine.Detach();
                Some(engine)
            }
            Self::Direct(_) => None,
        }
    }
}

/// One controller per scroll element. A disabled engine registers nothing.
pub struct ScrollbarAnimations {
    engine: Option<Box<dyn IScrollbarAnimationEngine>>,
    pub(crate) by_element: HashMap<ElementId, Box<dyn IScrollbarAnimationController>>,
}
impl ScrollbarAnimations {
    pub(crate) fn new(engine: Option<Box<dyn IScrollbarAnimationEngine>>) -> Self {
        Self {
            engine,
            by_element: HashMap::new(),
        }
    }
    pub(crate) fn register(
        &mut self,
        settings: &LayerTreeSettings,
        element: ElementId,
        opacity: f32,
        client: &mut dyn ScrollbarInitializationClient,
    ) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let style = match settings.scrollbar_animator() {
            ScrollbarAnimator::NO_ANIMATOR => return,
            ScrollbarAnimator::ANDROID_OVERLAY => ScrollbarStyle::Android,
            ScrollbarAnimator::AURA_OVERLAY => ScrollbarStyle::Aura {
                thinning: settings.scrollbar_thinning_duration(),
                idle_scale: settings.idle_thickness_scale(),
            },
        };
        let controller = engine.CreateController(
            ScrollbarInit {
                element,
                opacity,
                style,
                delay: settings.scrollbar_fade_delay(),
                duration: settings.scrollbar_fade_duration(),
            },
            client,
        );
        self.by_element.insert(element, controller);
    }
    pub(crate) fn animate(
        &mut self,
        client: &mut dyn ScrollbarAnimationControllerClient,
        time: compositor_scheduler::TimeTicks,
    ) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return false;
        };
        engine.Animate(
            &mut self.by_element.values_mut().map(Box::as_mut),
            client,
            time,
        )
    }
    pub(crate) fn detach(&mut self) -> Option<Box<dyn IScrollbarAnimationEngine>> {
        self.by_element.clear();
        let mut engine = self.engine.take()?;
        engine.Detach();
        Some(engine)
    }
}
