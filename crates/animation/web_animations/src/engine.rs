//! Blink core/animation/document_animations.cc:189-207, pending_animations.cc:62-90.
use crate::{
    script_animation::{ScriptAnimationNotification, ScriptAnimations},
    WEB_ANIMATIONS_ENABLED,
};
use animation_data::AnimationStyleSample;

/// Script callbacks borrow the retained objects only for this operation.
// Kept: DocumentAnimations script service, impl in web_animations.
pub trait IWebAnimationEngine {
    fn for_document(&self) -> Box<dyn IWebAnimationEngine>;
    fn Enable(&mut self);
    fn Objects(&self) -> Option<&ScriptAnimations>;
    fn Run(&mut self, now: f64, operation: &mut dyn FnMut(&mut ScriptAnimations));
    fn UpdateAnimationTimingForAnimationFrame(&mut self, time: f64);
    fn UpdateAnimationTimingOnDemand(&mut self, time: f64);
    fn UpdatePendingAnimations(&mut self);
    fn Notify(&mut self, notification: ScriptAnimationNotification);
    fn NeedsAnimationFrame(&self) -> bool;
    fn TakeSamples(&mut self) -> Vec<AnimationStyleSample>;
}

#[derive(Default)]
pub struct WebAnimationEngine {
    objects: Option<Box<ScriptAnimations>>,
}

impl WebAnimationEngine {
    fn objects(&mut self) -> &mut ScriptAnimations {
        self.objects
            .as_deref_mut()
            .expect("Window enabled Web Animations")
    }
}
impl IWebAnimationEngine for WebAnimationEngine {
    fn for_document(&self) -> Box<dyn IWebAnimationEngine> {
        Box::new(Self::default())
    }
    fn Enable(&mut self) {
        self.objects.get_or_insert_with(Box::default);
    }
    fn Objects(&self) -> Option<&ScriptAnimations> {
        self.objects.as_deref()
    }
    fn Run(&mut self, now: f64, operation: &mut dyn FnMut(&mut ScriptAnimations)) {
        let objects = self.objects();
        if now.is_finite() {
            objects.UpdateTime(now);
        }
        operation(objects);
    }
    fn UpdateAnimationTimingForAnimationFrame(&mut self, time: f64) {
        let objects = self.objects();
        objects.UpdateTime(time);
        objects.UpdateAnimationTimingForAnimationFrame();
    }
    fn UpdateAnimationTimingOnDemand(&mut self, time: f64) {
        // animation.cc:3269-3295. Sample without running finished-state
        // processing or committing pending play/pause tasks.
        let objects = self.objects();
        objects.UpdateTime(time);
        objects.Sample();
    }
    fn UpdatePendingAnimations(&mut self) {
        self.objects().UpdatePendingAnimations();
    }
    fn Notify(&mut self, notification: ScriptAnimationNotification) {
        self.objects().Notify(notification);
    }
    fn NeedsAnimationFrame(&self) -> bool {
        self.Objects()
            .is_some_and(ScriptAnimations::NeedsAnimationFrame)
    }
    fn TakeSamples(&mut self) -> Vec<AnimationStyleSample> {
        self.objects().TakeSamples()
    }
}

/// One queue for script, CSS animation and transition playback events.
/// Builds with no Web Animations store no script instance or drop glue.
pub struct ScriptAnimationSlot {
    state: [Option<Box<dyn IWebAnimationEngine>>; WEB_ANIMATIONS_ENABLED as usize],
}
impl ScriptAnimationSlot {
    pub fn new(mut selected: Option<Box<dyn IWebAnimationEngine>>) -> Self {
        Self {
            state: std::array::from_fn(|_| selected.take()),
        }
    }
    pub fn for_document(&self) -> Option<Box<dyn IWebAnimationEngine>> {
        self.state.first()?.as_ref().map(|web| web.for_document())
    }
    pub fn Enable(&mut self) {
        if let Some(Some(web)) = self.state.first_mut() {
            web.Enable();
        }
    }
    pub fn Get(&self) -> Option<&ScriptAnimations> {
        self.state.first()?.as_ref()?.Objects()
    }
    pub fn GetMut(&mut self) -> Option<&mut (dyn IWebAnimationEngine + 'static)> {
        self.state
            .first_mut()?
            .as_deref_mut()
            .filter(|web| web.Objects().is_some())
    }
    pub fn Notify(&mut self, notification: ScriptAnimationNotification) {
        if let Some(web) = self.GetMut() {
            web.Notify(notification);
        }
    }
}
