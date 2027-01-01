//! The frame's door for the Web Animations API (`webapi::AnimationHost`,
//! the animation area's `doors::AnimationHost`): script operations run on
//! the frame's Document's AnimationEngine (its script animations) at the
//! frame Window's current DOMHighResTimeStamp, and the samples they produce
//! reach that Document as animation style (Element::
//! SetNeedsAnimationStyleRecalc), with the frame's next animation frame
//! requested while an animation needs one. The main frame's door is an
//! iframe's.

use super::FrameDocument;
use std::io;
use std::rc::{Rc, Weak};

pub(super) struct FrameAnimationHost {
    /// The Document this door serves: a replaced Document's door does
    /// nothing.
    document: Weak<FrameDocument>,
}

impl webapi::AnimationHost for FrameAnimationHost {
    fn Run(
        &self,
        operation: &mut dyn FnMut(&mut animation::script_animation::ScriptAnimations),
    ) {
        let Some(doc) = self.document.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        // AnimationClock::CurrentTime's dynamic update reads the Window's
        // clock (the DOMHighResTimeStamp of now).
        let now = frame.window_performance_timing.borrow().Now();
        let output = doc
            .engines.animation
            .borrow_mut()
            .RunScriptAnimations(now, operation);
        page.ApplyFrameAnimationOutput(&frame, &doc, output);
    }

    /// CSSAnimation / CSSTransition operations on the frame's Document's
    /// AnimationEngine: the output reaches the Document like a CSS
    /// animation update's, and a changed compositor animation is cancelled
    /// or restarted (Animation::UpdateCompositorAnimation...) in the next
    /// lifecycle, as after CSSAnimations::MaybeApplyPendingUpdate.
    fn RunCSS(
        &self,
        operation: &mut dyn FnMut(&mut animation::CSSAnimationObjects<'_>),
    ) {
        if !animation::CSS_ANIMATIONS_ENABLED {
            return;
        }
        let Some(doc) = self.document.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        // A retained Animation.currentTime can be read without a prior
        // getAnimations() or computed style flush in this task.
        page.UpdateAnimationTimingIfNeeded(&frame, &doc);
        let output = {
            let mut animations = doc.engines.animation.borrow_mut();
            let output = animations.RunCSSAnimationObjects(operation);
            animations.UpdateCompositorAnimations(&|time| page.compositor_executor.TimeTicks(time));
            output
        };
        page.ApplyFrameAnimationOutput(&frame, &doc, output);
    }

    /// Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954)
    /// for `node` (the CSS area's `update_style` door): the frame's style
    /// update, then the element's ensured style when it is outside the flat
    /// tree (Element::EnsureComputedStyle).
    fn UpdateStyle(&self, node: u64) {
        let Some(doc) = self.document.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        page.UpdateFrameStyle(&frame, &doc);
        let mut document = doc.engines.document.borrow_mut();
        let element = {
            let owner = document.GetDocument();
            owner
                .FindNodeById(node)
                .and_then(|index| owner.NodeHandle(index).AsElement(owner))
        };
        let Some(element) = element else {
            return;
        };
        let mut heap_scope = foundation::LayoutHeapScope::new();
        doc.Style()
            .borrow_mut()
            .UpdateForElement(&mut document, element)
            .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
        heap_scope.DeferCollection();
    }
}

/// The Web Animations door of `document`'s frame (bound into the frame's
/// DOMBindingsHost when its Window installs).
pub(super) fn CreateFrameAnimationHost(
    document: &Rc<FrameDocument>,
) -> Option<Rc<dyn webapi::AnimationHost>> {
    let mut engine = document.engines.animation.borrow_mut();
    engine.EnableScriptAnimations();
    if !engine.HasScriptAnimations() {
        return None;
    }
    Some(Rc::new(FrameAnimationHost {
        document: Rc::downgrade(document),
    }))
}

/// The compositor half of each local Document's animations
/// (CompositorAnimations), run in the rendering update: cancellations and
/// restarts before the lifecycle, starts after Paint commits the property
/// nodes they bind to.
impl super::lifecycle::PageLifecycle<'_> {
    /// Animation::CancelAnimationOnCompositor and the restarts of changed
    /// compositor animations (CSSAnimations::MaybeApplyPendingUpdate), on
    /// the main AnimationHost in this lifecycle. A replaced Document's
    /// KeyframeModels are cancelled with them.
    pub(super) fn ApplyPendingCompositorAnimationUpdates(&mut self) -> io::Result<()> {
        if !animation::CSS_ANIMATIONS_ENABLED {
            return Ok(());
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyPendingPropertyAnimations");
        let mut mutated = false;
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let (replacements, mut removals) = {
                let mut animations = doc.engines.animation.borrow_mut();
                (
                    animations.TakeCompositorAnimationReplacements(),
                    animations.TakeCompositorAnimationRemovals(),
                )
            };
            removals.extend(
                std::mem::take(&mut *doc.pending_property_animation_removals.borrow_mut())
                    .into_iter()
                    .map(|identity| animation::compositor_animations::PropertyAnimationMutation::Remove {
                        identity,
                    }),
            );
            for mutation in replacements.into_iter().chain(removals) {
                mutated |= self.state.widget.ApplySourcePropertyAnimation(mutation)?;
            }
        }
        if mutated {
            self.state.widget.DidMutateMainCompositor()?;
        }
        Ok(())
    }
}

impl super::PageState {
    /// CompositorAnimations::CheckCanStartAnimationOnCompositor and
    /// Animation::StartAnimationOnCompositor for the composited property
    /// bindings this Paint committed: the owning Document's AnimationEngine
    /// plans the cc KeyframeModels; they reach the main AnimationHost in
    /// this lifecycle task, so the same commit carries the property values
    /// and the models (animation_host.cc:485-518).
    pub(super) fn StartCompositorAnimations(
        &self,
        doc: &FrameDocument,
        bindings: &[paint::artifact::CompositedAnimationPropertyBinding],
    ) -> io::Result<()> {
        if !animation::CSS_ANIMATIONS_ENABLED || bindings.is_empty() {
            return Ok(());
        }
        use animation::compositor_animations::{
            CompositorAnimationBinding, CompositorAnimationStart, CompositorTargetProperty,
        };
        let bindings = bindings
            .iter()
            .map(|binding| CompositorAnimationBinding {
                node_id: binding.node_id,
                property: match binding.property {
                    paint::artifact::CompositedAnimationProperty::Transform => {
                        CompositorTargetProperty::Transform
                    }
                    paint::artifact::CompositedAnimationProperty::Opacity => {
                        CompositorTargetProperty::Opacity
                    }
                },
                element_id: binding.element_id.GetInternalValue(),
                composited: self.widget.LayerTree()
                    .is_some_and(|tree| tree.HasComposited(binding.element_id)),
                reference_box: binding.reference_box,
            })
            .collect::<Vec<_>>();
        let executor = self.compositor_executor.clone();
        let (starts, removals) = {
            let mut animations = doc.engines.animation.borrow_mut();
            let starts = animations.PlanCompositorAnimationStarts(
                &bindings,
                &|time| executor.TimeTicks(time),
            );
            (starts, animations.TakeCompositorAnimationRemovals())
        };
        for removal in removals {
            self.widget.ApplySourcePropertyAnimation(removal)?;
        }
        let mut started = Vec::with_capacity(starts.len());
        for CompositorAnimationStart {
            key,
            property,
            installation,
            mutation,
        } in starts
        {
            if self.widget.ApplySourcePropertyAnimation(mutation)? {
                started.push((key, property, installation));
            }
        }
        if started.is_empty() {
            return Ok(());
        }
        let mut animations = doc.engines.animation.borrow_mut();
        for (key, property, installation) in started {
            animations.DidStartAnimationOnCompositor(key, property, installation);
        }
        Ok(())
    }
}
