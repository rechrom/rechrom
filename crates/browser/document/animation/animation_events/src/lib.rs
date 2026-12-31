//! CSSAnimations event delegates (css_animations.cc:3493-3517, 3688-3702).
#![allow(non_snake_case)]
use animation_data::{CSSAnimationEvent, CSSAnimationEventDetail};
use dom::persistent_document::{AnimationFrameEvent, AnimationFrameEventDetail};

// Kept: embedders select CSS event construction independently of style sampling.
pub trait ICSSAnimationEventEngine {
    /// Build the event for the live target selected by the document.
    fn CreateEvent(&self, event: CSSAnimationEvent) -> AnimationFrameEvent;
}

#[derive(Default)]
pub struct CSSAnimationEventEngine;

impl ICSSAnimationEventEngine for CSSAnimationEventEngine {
    fn CreateEvent(&self, event: CSSAnimationEvent) -> AnimationFrameEvent {
        let detail = match event.detail {
            CSSAnimationEventDetail::Transition {
                property_name,
                elapsed_time,
            } => AnimationFrameEventDetail::Transition {
                property_name,
                elapsed_time,
                pseudo_element: String::new(),
            },
            CSSAnimationEventDetail::Animation {
                animation_name,
                elapsed_time,
            } => AnimationFrameEventDetail::Animation {
                animation_name,
                elapsed_time,
                pseudo_element: String::new(),
            },
        };
        AnimationFrameEvent {
            node_id: event.node_id,
            event_type: event.event_type,
            detail,
        }
    }
}
