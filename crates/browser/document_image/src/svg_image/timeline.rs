// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! SVGImage::ServiceAnimations (svg_image.cc:733-773). Each isolated
//! document has a scriptless timeline. Style owns the animation list,
//! including cascade, matching, media queries and keyframe selection.

use super::IsolatedSVGDocument;
use animation::{
    AnimationCascadeOrigin, AnimationEffect, IAnimationEngine, AnimationMutation, AnimationOutput,
    DocumentMutation,
};
use dom::DOM;
use std::io;
use std::time::{Duration, Instant};

pub(super) struct ImageTimeline {
    engine: Box<dyn IAnimationEngine>,
    origin: Instant,
    needs_frame: bool,
}

impl IsolatedSVGDocument {
    /// PostStyleUpdateScope::ApplyAnimations (post_style_update_scope.cc:44-82).
    /// New samples go through the animation cascade before layout. A static
    /// image need not allocate a timeline or consult the clock.
    pub(super) fn UpdateStyle(&mut self) -> io::Result<()> {
        loop {
            let changes = self.style_engine.RecalcStyle()
                .map_err(|error| io::Error::other(error.to_string()))?;
            if changes.font_pending {
                return Err(io::Error::other(style::DocumentStyleError::FontPending.to_string()));
            }
            let update = changes.animation;
            if update.IsEmpty() {
                return Ok(());
            }
            let timeline = match &mut self.timeline {
                Some(timeline) => timeline,
                None => {
                    let mut timeline = Box::new(ImageTimeline {
                        engine: self.animation.for_document(),
                        origin: Instant::now(),
                        needs_frame: false,
                    });
                    timeline.Advance(&mut self.document.borrow_mut(), Duration::ZERO, 0)?;
                    self.timeline.insert(timeline)
                }
            };
            let output = timeline.engine.ApplyImageAnimationUpdate(update);
            if !timeline.ApplyToDocument(&mut self.document.borrow_mut(), output) {
                return Ok(());
            }
        }
    }
}

impl ImageTimeline {
    pub(super) fn Sample(&self) -> Option<Box<animation::ImageAnimationSample>> {
        self.needs_frame
            .then(|| Box::new(self.engine.ImageSample()))
    }

    fn Apply(&mut self, mutation: AnimationMutation) -> io::Result<AnimationOutput> {
        self.engine
            .ApplyMutation(mutation)
            .map_err(|error| io::Error::other(format!("SVG animation: {error:?}")))
    }

    /// The loader already measured time from the resource's first frame.
    /// Only that elapsed time advances this clock, including on a retry.
    pub(super) fn Advance(
        &mut self,
        document: &mut DOM,
        elapsed: Duration,
        begin_frame_sequence: u64,
    ) -> io::Result<bool> {
        let frame_time = self.origin.checked_add(elapsed).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "SVG timeline time overflow")
        })?;
        let output = self.Apply(AnimationMutation::BeginFrame {
            source_id: 0,
            begin_frame_sequence,
            frame_time,
        })?;
        Ok(self.ApplyToDocument(document, output))
    }

    pub(super) fn FinishFrame(&mut self) -> io::Result<()> {
        self.Apply(AnimationMutation::RenderingUpdateFinished)?;
        Ok(())
    }

    fn ApplyToDocument(&mut self, document: &mut DOM, output: AnimationOutput) -> bool {
        // The image has no timer of its own. Keep asking its owner for
        // frames while a delayed animation has a scheduled service.
        self.needs_frame = self.engine.NextServiceDeadline().is_some()
            || output.effects.contains(&AnimationEffect::RequestBeginFrame);
        let mut changed = false;
        for mutation in output.document {
            match mutation {
                DocumentMutation::ApplyStyleBatch(samples) => {
                    for sample in samples {
                        changed = true;
                        match sample.cascade_origin {
                            AnimationCascadeOrigin::Animation => document.SetAnimationStyle(
                                sample.node_id,
                                sample.effect_id,
                                sample.declarations,
                            ),
                            AnimationCascadeOrigin::Transition => document.SetTransitionStyle(
                                sample.node_id,
                                sample.effect_id,
                                sample.declarations,
                            ),
                        }
                    }
                }
                DocumentMutation::SetPropertyFlags(flags) => {
                    changed |= document.GetDocumentMut().SetAnimationPropertyFlags(
                        flags
                            .into_iter()
                            .map(|f| (f.node_id, f.transform, f.opacity)),
                    );
                }
            }
        }
        changed
    }
}

impl super::SVGDocumentAnimation {
    fn MatchesPublishedSample(&self) -> bool {
        let Some(timeline) = &self.isolated.timeline else {
            return false;
        };
        // A finished animation still has to publish static metadata.
        timeline.needs_frame
            && self
                .frames
                .get(&self.container)
                .and_then(|old| old.sample.as_deref())
                .is_some_and(|previous| timeline.engine.MatchesImageSample(previous))
    }

    /// SVGImage::ServiceAnimations services a single document clock.
    /// PaintRecordForCurrentFrame then applies each caller's view before
    /// painting (svg_image.cc:457-498,732-773). The last view's sample
    /// alone cannot decide whether other published views changed.
    pub(super) fn AdvanceTimeline(
        &mut self,
        frame_time: Duration,
        begin_frame_sequence: u64,
    ) -> io::Result<Vec<image_resource::DocumentImageEffect>> {
        use super::{ContainerFrame, DocumentImageEffect, MutationCause};

        let mut animated = self
            .containers
            .iter()
            .filter(|key| self.ContainerIsAnimated(key));
        if let Some(first) = animated.next() {
            // A one-off cursor draw or static use may have installed its
            // media values last. Restore a published animation first.
            let multiple = animated.next().is_some();
            if !self.ContainerIsAnimated(&self.container)
                || !self.containers.contains(&self.container)
            {
                self.container = first.clone();
                self.UpdateContainerEnvironment();
                self.UpdateContainerStyle()?;
            }
            self.pending_repaint |= multiple && self.sample_time != frame_time;
        }

        let was_animated = self.ContainerIsAnimated(&self.container);
        if let Some(timeline) = &mut self.isolated.timeline {
            self.pending_repaint |= timeline.Advance(
                &mut self.isolated.document.borrow_mut(),
                frame_time,
                begin_frame_sequence,
            )? || (was_animated && !timeline.needs_frame);
        }

        if self.async_load_task_pending {
            // AsyncLoadCompleted notifies observers even if no sample changed.
            if self.load_state == super::IsolatedSVGLoadState::WaitingForAsyncLoadCompletion {
                self.load_state.AsyncLoadCompleted();
            }
            self.pending_repaint = true;
        }

        // Stage records until the last use succeeds. An error in a later
        // style update must leave earlier uses eligible for the retry.
        let mut pending = Vec::new();
        if self.pending_repaint {
            for key in self.containers.clone() {
                if !self.async_load_task_pending && !self.ContainerIsAnimated(&key) {
                    continue;
                }
                if self.container != key {
                    self.container = key;
                    self.UpdateContainerEnvironment();
                }
                self.UpdateContainerStyle()?;
                if !self.async_load_task_pending && self.MatchesPublishedSample() {
                    continue;
                }
                let sample = self.CurrentSample();
                pending.push(ContainerFrame {
                    frame: self.PaintContainer(sample.is_some())?,
                    sample,
                    time: frame_time,
                });
            }
        }
        self.FinishFrame()?;
        self.pending_repaint = false;
        self.async_load_task_pending = false;
        self.sample_time = frame_time;
        let mut effects = Vec::new();
        for cached in pending {
            let frame = cached.frame.clone();
            self.frames.insert(frame.container_key.clone(), cached);
            effects.push(DocumentImageEffect::FrameChanged {
                frame,
                cause: MutationCause {
                    begin_frame_sequence,
                },
            });
        }
        if image_resource::DocumentImage::has_active_animation(self) {
            effects.push(DocumentImageEffect::RequestBeginFrame);
        }
        Ok(effects)
    }
}
