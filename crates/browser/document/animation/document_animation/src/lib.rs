//! Commit sampled styles and CSS events to the caller's document.
#![allow(non_snake_case)]

pub use animation_events::{CSSAnimationEventEngine, ICSSAnimationEventEngine};
use dom::{Document, DOM};

// Kept: embedders select how animation output reaches a document.
pub trait IDocumentAnimationEngine {
    /// Return whether the document needs style recalculation.
    fn Apply(&self, dom: &mut DOM, mutation: animation::DocumentMutation) -> bool;
    /// Return whether any live target received an event for the next frame.
    fn EnqueueEvents(&self, document: &Document, events: Vec<animation::CSSAnimationEvent>)
        -> bool;
}

pub struct DocumentAnimationEngine {
    events: Box<dyn ICSSAnimationEventEngine>,
}

impl DocumentAnimationEngine {
    pub fn new(events: Box<dyn ICSSAnimationEventEngine>) -> Self {
        Self { events }
    }
}

impl Default for DocumentAnimationEngine {
    fn default() -> Self {
        Self::new(Box::new(CSSAnimationEventEngine))
    }
}

impl IDocumentAnimationEngine for DocumentAnimationEngine {
    fn Apply(&self, dom: &mut DOM, mutation: animation::DocumentMutation) -> bool {
        match mutation {
            animation::DocumentMutation::ApplyStyleBatch(samples) => {
                for sample in samples {
                    if dom.GetDocument().FindNodeById(sample.node_id).is_none() {
                        // A CSSTransition whose element left the Document
                        // before Style cancelled it (CSSAnimations::Cancel
                        // runs at the next style update): its sample has no
                        // element to apply to.
                        if sample.cascade_origin == animation::AnimationCascadeOrigin::Transition {
                            dom.SetTransitionStyle(sample.node_id, sample.effect_id, Vec::new());
                            continue;
                        }
                        dom::error::invalid_argument("Animation target missing");
                    }
                    match sample.cascade_origin {
                        animation::AnimationCascadeOrigin::Animation => dom.SetAnimationStyle(
                            sample.node_id,
                            sample.effect_id,
                            sample.declarations,
                        ),
                        animation::AnimationCascadeOrigin::Transition => dom.SetTransitionStyle(
                            sample.node_id,
                            sample.effect_id,
                            sample.declarations,
                        ),
                    }
                }
                // Element::SetNeedsAnimationStyleRecalc: an element style
                // change that connects no style sheet owner and changes no
                // image request.
                true
            }
            animation::DocumentMutation::SetPropertyFlags(flags) => {
                dom.GetDocumentMut().SetAnimationPropertyFlags(
                    flags
                        .into_iter()
                        .map(|flags| (flags.node_id, flags.transform, flags.opacity)),
                )
            }
        }
    }

    /// CSSAnimations' event delegates (css_animations.cc:3493-3517,
    /// 3688-3702): each TransitionEvent / AnimationEvent goes to
    /// Document::EnqueueAnimationFrameEvent, whose
    /// ScriptedAnimationController::EnqueueEvent schedules an animation
    /// frame. Events of a node no longer in the Document are dropped (its
    /// event target is gone).
    fn EnqueueEvents(
        &self,
        document: &Document,
        events: Vec<animation::CSSAnimationEvent>,
    ) -> bool {
        let mut queued = false;
        for event in events {
            if document.FindNodeById(event.node_id).is_none() {
                continue;
            }
            document.EnqueueAnimationFrameEventRecord(self.events.CreateEvent(event));
            queued = true;
        }
        queued
    }
}
