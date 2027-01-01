//! Blink core/animation/document_animations.cc:189-207. One document owns
//! the frame order, CSS and script service order and the pending paint batch.
use crate::{embedder::*, *};
use script_animation::ScriptAnimations;
use std::time::Instant;

/// The frame transfers its selected engine to the initial Document.
/// A replacement or child inherits choices and starts with fresh state.
// Kept: DocumentAnimations embedder service, impl in animation.
pub trait IAnimationEngine {
    fn for_document(&self) -> Box<dyn IAnimationEngine>;
    fn ApplyMutation(
        &mut self,
        mutation: AnimationMutation,
    ) -> Result<AnimationOutput, AnimationError>;
    fn ScrollTimelineSources(&self) -> &[ScrollTimelineSource];
    fn ShouldScheduleScrollTimelineService(
        &self,
        snapshots: &[Option<ScrollTimelineSnapshot>],
    ) -> bool;
    fn LastTime(&self) -> f64;
    fn NextServiceDeadline(&self) -> Option<Instant>;
    fn TakeDueService(&mut self, now: Instant) -> bool;
    fn EnableScriptAnimations(&mut self);
    fn HasScriptAnimations(&self) -> bool;
    fn ScriptAnimations(&self) -> &ScriptAnimations;
    /// DocumentAnimations::UpdateAnimationTimingIfNeeded before style reads.
    fn UpdateAnimationTimingIfNeeded(&mut self, now: &dyn Fn() -> f64) -> AnimationOutput;
    fn RunScriptAnimations(
        &mut self,
        now: f64,
        operation: &mut dyn FnMut(&mut ScriptAnimations),
    ) -> AnimationOutput;
    fn RunCSSAnimationObjects(
        &mut self,
        operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>),
    ) -> AnimationOutput;
    fn CompositorCandidates(&self) -> Vec<CompositorAnimationCandidate>;
    fn PlanCompositorAnimationStarts(
        &mut self,
        bindings: &[CompositorAnimationBinding],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) -> Vec<CompositorAnimationStart>;
    fn DidStartAnimationOnCompositor(
        &mut self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
        installation: CompositorAnimationInstallation,
    );
    fn UpdateCompositorAnimations(&mut self, time_ticks: &dyn Fn(Instant) -> TimeTicks);
    fn HasCompositorAnimation(&self, node: u64, property: CompositorTargetProperty) -> bool;
    fn CancelAllCompositorAnimations(&mut self) -> Vec<u64>;
    fn TakeCompositorAnimationRemovals(&mut self) -> Vec<PropertyAnimationMutation>;
    fn TakeCompositorAnimationReplacements(&mut self) -> Vec<PropertyAnimationMutation>;
    fn ApplyImageAnimationUpdate(&mut self, update: CSSAnimationUpdate) -> AnimationOutput;
    fn MatchesImageSample(&self, previous: &ImageAnimationSample) -> bool;
    fn ImageSample(&self) -> ImageAnimationSample;
}

pub struct AnimationEngine {
    timeline: Box<dyn IAnimationTimelineEngine>,
    css: style_values::css_module_storage!(Animations, Option<Box<dyn ICSSAnimationEngine>>),
    script: ScriptAnimationSlot,
    paint: PaintBatch,
    // AnimationTimeline::last_current_time_ is the time serviced by the
    // effects, which may lag a read of document.timeline.currentTime.
    last_current_time: Option<f64>,
}

impl Default for AnimationEngine {
    fn default() -> Self {
        let mut engine = Self::WithoutScript();
        engine.EnableScriptAnimations();
        engine
    }
}
impl AnimationEngine {
    /// The Window activates the supplied Web Animations instance at attachment.
    /// Pass None to omit a service entirely, e.g. script in isolated images.
    pub fn new(
        timeline: Box<dyn IAnimationTimelineEngine>,
        mut css: Option<Box<dyn ICSSAnimationEngine>>,
        web: Option<Box<dyn IWebAnimationEngine>>,
    ) -> Self {
        Self {
            timeline,
            css: std::array::from_fn(|_| css.take()),
            script: ScriptAnimationSlot::new(web),
            paint: PaintBatch::default(),
            last_current_time: None,
        }
    }

    /// A document without a Window can already be running CSS effects.
    pub fn WithoutScript() -> Self {
        Self::new(
            Box::new(AnimationTimelineEngine::default()),
            CSS_ANIMATIONS_ENABLED
                .then(|| Box::new(CSSAnimationEngine::default()) as Box<dyn ICSSAnimationEngine>),
            WEB_ANIMATIONS_ENABLED
                .then(|| Box::new(WebAnimationEngine::default()) as Box<dyn IWebAnimationEngine>),
        )
    }

    fn css(&self) -> Option<&dyn ICSSAnimationEngine> {
        self.css.first()?.as_deref()
    }

    fn css_update(
        &mut self,
    ) -> Option<(
        &mut (dyn ICSSAnimationEngine + 'static),
        CSSAnimationContext<'_>,
    )> {
        let css = self.css.first_mut()?.as_deref_mut()?;
        Some((
            css,
            CSSAnimationContext {
                timeline: self.timeline.as_mut(),
                script: &mut self.script,
                paint: &mut self.paint,
            },
        ))
    }

    fn ApplyCSSAnimationUpdate(
        &mut self,
        update: CSSAnimationUpdate,
        start: Option<f64>,
    ) -> AnimationOutput {
        let Some((css, mut context)) = self.css_update() else {
            return AnimationOutput::default();
        };
        css.ApplyUpdate(&mut context, update, start)
    }

    fn SampleOutput(
        &mut self,
        samples: Vec<AnimationStyleSample>,
        active: bool,
    ) -> AnimationOutput {
        let mut output = AnimationOutput::default();
        if !samples.is_empty() {
            output
                .document
                .push(DocumentMutation::ApplyStyleBatch(samples));
            self.paint.RecordDocumentSamples(&mut output);
        }
        if active {
            output.effects.push(AnimationEffect::RequestBeginFrame);
        }
        output
    }

    fn ScriptOutput(&mut self) -> AnimationOutput {
        let script = self.script.GetMut().expect("script animations enabled");
        let active = script.NeedsAnimationFrame();
        let samples = script.TakeSamples();
        self.SampleOutput(samples, active)
    }
}

impl IAnimationEngine for AnimationEngine {
    fn for_document(&self) -> Box<dyn IAnimationEngine> {
        Box::new(Self::new(
            self.timeline.for_document(),
            self.css().map(|css| css.for_document()),
            self.script.for_document(),
        ))
    }
    fn EnableScriptAnimations(&mut self) {
        self.script.Enable();
    }
    fn HasScriptAnimations(&self) -> bool {
        self.script.Get().is_some()
    }
    fn ScriptAnimations(&self) -> &ScriptAnimations {
        self.script.Get().expect("script animations enabled")
    }
    fn ScrollTimelineSources(&self) -> &[ScrollTimelineSource] {
        self.css().map_or(&[], |css| css.ScrollTimelineSources())
    }
    fn ShouldScheduleScrollTimelineService(
        &self,
        snapshots: &[Option<ScrollTimelineSnapshot>],
    ) -> bool {
        self.css()
            .is_some_and(|css| css.ShouldScheduleScrollTimelineService(snapshots))
    }
    fn LastTime(&self) -> f64 {
        self.timeline.LastTime()
    }
    fn NextServiceDeadline(&self) -> Option<Instant> {
        self.timeline.NextServiceDeadline()
    }
    fn TakeDueService(&mut self, now: Instant) -> bool {
        self.timeline.TakeDueService(now)
    }

    fn ApplyMutation(
        &mut self,
        mutation: AnimationMutation,
    ) -> Result<AnimationOutput, AnimationError> {
        match mutation {
            AnimationMutation::BeginFrame {
                source_id,
                begin_frame_sequence,
                frame_time,
            } => {
                self.timeline
                    .BeginFrame(source_id, begin_frame_sequence, frame_time)?;
                let Some((css, mut context)) = self.css_update() else {
                    return Ok(AnimationOutput::default());
                };
                Ok(css.BeginFrame(&mut context))
            }
            AnimationMutation::Tick(tick) => {
                self.timeline.Tick(
                    tick.begin_frame_source_id,
                    tick.begin_frame_sequence,
                    tick.monotonic_time,
                )?;
                Ok(self.SampleOutput(tick.samples, tick.has_active_animations))
            }
            AnimationMutation::ApplyCSSAnimationUpdate(update) => {
                let time = self.timeline.Time();
                let start = time.in_rendering_update.then_some(time.css_time);
                Ok(self.ApplyCSSAnimationUpdate(update, start))
            }
            AnimationMutation::UpdateScrollTimelines(snapshots) => {
                let Some((css, mut context)) = self.css_update() else {
                    return Ok(AnimationOutput::default());
                };
                Ok(css.UpdateScrollTimelines(&mut context, snapshots))
            }
            AnimationMutation::InvalidatePaintBatch => {
                self.paint.Invalidate();
                Ok(AnimationOutput {
                    paint: vec![PaintMutation::SetTargetedProperties {
                        node_ids: Vec::new(),
                    }],
                    ..Default::default()
                })
            }
            AnimationMutation::CommitPaint => {
                self.paint.Commit();
                Ok(AnimationOutput {
                    paint: vec![PaintMutation::Commit],
                    ..Default::default()
                })
            }
            AnimationMutation::UpdatePendingAnimations if !WEB_ANIMATIONS_ENABLED => {
                Ok(AnimationOutput::default())
            }
            AnimationMutation::UpdateAnimationTimingForAnimationFrame { timeline_time } => {
                if !timeline_time.is_finite() {
                    return Err(AnimationError::InvalidTime);
                }
                let _trace = browser_tracing::span(
                    "animation",
                    "Animation.UpdateAnimationTimingForAnimationFrame",
                );
                let timeline_time = self.timeline.SetTimelineTime(timeline_time);
                self.last_current_time = Some(timeline_time);
                let Some(script) = self.script.GetMut() else {
                    return Ok(AnimationOutput::default());
                };
                script.UpdateAnimationTimingForAnimationFrame(timeline_time);
                Ok(self.ScriptOutput())
            }
            AnimationMutation::PostAnimate {
                next_frame_has_pending_raf,
            } => {
                self.timeline.PostAnimate(next_frame_has_pending_raf);
                Ok(AnimationOutput::default())
            }
            AnimationMutation::UpdatePendingAnimations => {
                let Some(script) = self.script.GetMut() else {
                    return Ok(AnimationOutput::default());
                };
                script.UpdatePendingAnimations();
                Ok(self.ScriptOutput())
            }
            AnimationMutation::RenderingUpdateFinished => {
                self.timeline.RenderingUpdateFinished();
                Ok(AnimationOutput::default())
            }
        }
    }

    // document_animations.cc:209-222 and animation_timeline.cc:100-131.
    // Service a changed document timeline before the clean-style shortcut.
    // Pending starts, playback notifications and scheduling stay on the
    // rendering path. A mere time read must not mark effects as serviced.
    fn UpdateAnimationTimingIfNeeded(&mut self, now: &dyn Fn() -> f64) -> AnimationOutput {
        let mut output = AnimationOutput::default();
        if self.timeline.Time().in_rendering_update || self.last_current_time.is_none() {
            return output;
        }
        let css = self.css().is_some_and(|css| css.HasDocumentAnimations());
        let web = self
            .script
            .Get()
            .is_some_and(ScriptAnimations::HasAnimations);
        if !css && !web {
            return output;
        }
        let time = self.timeline.CurrentTime(now);
        if self.last_current_time == Some(time) {
            return output;
        }
        self.last_current_time = Some(time);
        if css {
            let (css, mut context) = self.css_update().unwrap();
            output.Merge(css.UpdateAnimationTimingOnDemand(&mut context));
        }
        if web {
            let script = self.script.GetMut().unwrap();
            script.UpdateAnimationTimingOnDemand(time);
            let samples = script.TakeSamples();
            output.Merge(self.SampleOutput(samples, false));
        }
        output
    }

    fn RunScriptAnimations(
        &mut self,
        now: f64,
        operation: &mut dyn FnMut(&mut ScriptAnimations),
    ) -> AnimationOutput {
        let Some(script) = self.script.GetMut() else {
            return AnimationOutput::default();
        };
        script.Run(self.timeline.CurrentTime(&|| now), operation);
        self.ScriptOutput()
    }
    fn RunCSSAnimationObjects(
        &mut self,
        operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>),
    ) -> AnimationOutput {
        let Some((css, mut context)) = self.css_update() else {
            return AnimationOutput::default();
        };
        css.RunCSSAnimationObjects(&mut context, operation)
    }

    fn CompositorCandidates(&self) -> Vec<CompositorAnimationCandidate> {
        self.css().map_or_else(Vec::new, |css| {
            css.CompositorCandidates(self.timeline.Time())
        })
    }
    fn PlanCompositorAnimationStarts(
        &mut self,
        bindings: &[CompositorAnimationBinding],
        time_ticks: &dyn Fn(Instant) -> TimeTicks,
    ) -> Vec<CompositorAnimationStart> {
        self.css_update().map_or_else(Vec::new, |(css, context)| {
            css.PlanCompositorAnimationStarts(context.timeline.Time(), bindings, time_ticks)
        })
    }
    fn DidStartAnimationOnCompositor(
        &mut self,
        key: CompositorAnimationKey,
        property: CompositorTargetProperty,
        installation: CompositorAnimationInstallation,
    ) {
        if let Some(Some(css)) = self.css.first_mut() {
            css.DidStartAnimationOnCompositor(key, property, installation);
        }
    }
    fn UpdateCompositorAnimations(&mut self, time_ticks: &dyn Fn(Instant) -> TimeTicks) {
        if let Some(Some(css)) = self.css.first_mut() {
            css.UpdateCompositorAnimations(self.timeline.Time(), time_ticks);
        }
    }
    fn HasCompositorAnimation(&self, node: u64, property: CompositorTargetProperty) -> bool {
        self.css().is_some_and(|css| css.HasCompositorAnimation(node, property))
    }
    fn CancelAllCompositorAnimations(&mut self) -> Vec<u64> {
        self.css
            .first_mut()
            .and_then(Option::as_mut)
            .map_or_else(Vec::new, |css| css.CancelAllCompositorAnimations())
    }
    fn TakeCompositorAnimationRemovals(&mut self) -> Vec<PropertyAnimationMutation> {
        self.css
            .first_mut()
            .and_then(Option::as_mut)
            .map_or_else(Vec::new, |css| css.TakeCompositorAnimationRemovals())
    }
    fn TakeCompositorAnimationReplacements(&mut self) -> Vec<PropertyAnimationMutation> {
        self.css
            .first_mut()
            .and_then(Option::as_mut)
            .map_or_else(Vec::new, |css| css.TakeCompositorAnimationReplacements())
    }
    /// An SVG image reuses its isolated document while drawing at different
    /// container sizes (SVGImage::PaintRecordForCurrentFrame). A media rule
    /// can disappear and reappear during one frame. Sample newly selected
    /// effects from the resource's timeline origin so drawing a second use
    /// cannot restart the first one's animation.
    fn ApplyImageAnimationUpdate(&mut self, update: CSSAnimationUpdate) -> AnimationOutput {
        self.ApplyCSSAnimationUpdate(update, Some(0.0))
    }

    fn MatchesImageSample(&self, previous: &ImageAnimationSample) -> bool {
        self.css().map_or_else(
            || previous == &ImageAnimationSample::default(),
            |css| css.MatchesImageSample(previous),
        )
    }
    fn ImageSample(&self) -> ImageAnimationSample {
        self.css()
            .map_or_else(ImageAnimationSample::default, |css| css.ImageSample())
    }
}
