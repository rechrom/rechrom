//! cc/trees/mutator_host.h and cc/animation/animation_host.h. The injected
//! engine stays on the compositor across attachments. Host services share
//! only its attached instance. Trees and animation events are call borrows.
use super::*;
use crate::{
    animation_host::{AnimationHostOwner, CompositorAnimationInit},
    commit_state::MainPropertyTrees,
    property_tree_services::PropertyTreeMutatorHost,
};
use compositor_values::layer_tree_mutator::LayerTreeMutator;
use std::sync::Arc;

/// The main host is only valid inside the protected commit. Neither
/// the owner handle nor the property trees can escape through this value.
pub struct AnimationCommit<'a> {
    source: &'a AnimationHostOwner,
    trees: &'a MainPropertyTrees,
}

impl AnimationCommit<'_> {
    pub fn PushTo(self, target: &AnimationHostOwner) {
        self.source.PushMutatorPropertiesTo(target, self.trees);
    }
}

#[derive(Default)]
pub struct CompositorAnimationEngine {
    owner: Option<AnimationHostOwner>,
}

impl CompositorAnimationEngine {
    fn owner(&self) -> &AnimationHostOwner {
        self.owner.as_ref().expect("attached impl AnimationHost")
    }
}

/// The host slot is empty for static rendering. Cloning this handle shares
/// one engine allocation across services without cloning the animation graph.
#[derive(Clone, Default)]
pub struct MutatorHost(Option<Arc<dyn ICompositorAnimationEngine>>);

impl MutatorHost {
    pub fn new(engine: Option<Box<dyn ICompositorAnimationEngine>>) -> Self {
        Self(engine.map(Arc::from))
    }

    pub fn IsBound(&self) -> bool {
        self.0.is_some()
    }

    pub fn Attach(&mut self, init: CompositorAnimationInit) {
        if let Some(engine) = &mut self.0 {
            Arc::get_mut(engine)
                .expect("prior host released its animation services")
                .Attach(init);
        }
    }

    pub fn Detach(&mut self) {
        if let Some(engine) = &mut self.0 {
            Arc::get_mut(engine)
                .expect("host released its animation services")
                .Detach();
        }
    }

    pub fn SameInstance(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    pub fn PushFromMain(&self, source: &AnimationHostOwner, trees: &MainPropertyTrees) {
        if let Some(engine) = &self.0 {
            engine.PushProperties(AnimationCommit { source, trees });
        }
    }

    pub fn CreateEvents(&self) -> MutatorEvents {
        MutatorEvents(AnimationEvents::new())
    }
}

// Each call has one native implementation. Only the optional host boundary
// dispatches dynamically. A missing handler contributes no work or mutations.
macro_rules! animation_interface {
    ($(fn $name:ident(&self $(, $arg:ident: $ty:ty)* $(,)?) $(-> $ret:ty)?;)*) => {
        // Kept: cc::MutatorHost on the impl sequence, implemented by
        // CompositorAnimationEngine over cc::AnimationHost.
        pub trait ICompositorAnimationEngine: Send + Sync {
            fn Attach(&mut self, init: CompositorAnimationInit);
            fn Detach(&mut self);
            fn PushProperties(&self, commit: AnimationCommit<'_>);
            $(fn $name(&self $(, $arg: $ty)*) $(-> $ret)?;)*
        }

        impl ICompositorAnimationEngine for CompositorAnimationEngine {
            fn Attach(&mut self, init: CompositorAnimationInit) {
                assert!(self.owner.is_none(), "one impl AnimationHost per attachment");
                self.owner = Some(init.CreateImplInstance());
            }

            fn Detach(&mut self) {
                self.owner = None;
            }

            fn PushProperties(&self, commit: AnimationCommit<'_>) {
                commit.PushTo(self.owner());
            }

            $(fn $name(&self $(, $arg: $ty)*) $(-> $ret)? {
                self.owner().$name($($arg),*)
            })*
        }

        impl MutatorHost {
            $(pub fn $name(&self $(, $arg: $ty)*) $(-> $ret)? {
                match &self.0 {
                    Some(engine) => engine.$name($($arg),*),
                    None => Default::default(),
                }
            })*
        }
    };
}

animation_interface! {
    fn SetDelegate(&self, delegate: Option<LayerTreeHostId>);
    fn Clear(&self);
    fn SetLayerTreeMutator(&self, mutator: Option<Box<LayerTreeMutator>>);
    fn PromoteScrollTimelinesPendingToActive(&self);
    fn ActivateAnimations(
        &self,
        events: Option<&mut MutatorEvents>,
        target: &mut dyn AnimationMutationTarget,
    ) -> bool;
    fn TickAnimations(
        &self,
        time: TimeTicks,
        is_active: bool,
        events: Option<&mut MutatorEvents>,
        target: &mut dyn AnimationMutationTarget,
    ) -> HostAnimationTickResult;
    fn UpdateAnimationState(
        &self,
        start_ready: bool,
        events: Option<&mut MutatorEvents>,
        target: &mut dyn AnimationMutationTarget,
    ) -> bool;
    fn TakeTimeUpdatedEvents(&self, events: Option<&mut MutatorEvents>);
    fn TickWorkletAnimations(&self);
    fn TickMutator(&self, time: TimeTicks, is_active: bool);

    fn HandleRemovedScrollAnimatingElements(
        &self,
        commits_to_active: bool,
        target: &mut dyn AnimationMutationTarget,
    );
    fn CreateAutoScrollAnimation(
        &self,
        element: ElementId,
        target: PointF,
        current: PointF,
        velocity: f32,
        start: TimeDelta,
    );
    fn CreateMouseWheelScrollAnimation(
        &self,
        element: ElementId,
        target: PointF,
        current: PointF,
        delayed: TimeDelta,
        start: TimeDelta,
    );
    fn AbortScrollAnimation(&self, element: ElementId, needs_completion: bool);
    fn UpdateScrollAnimationTarget(
        &self,
        delta: Vector2dF,
        max: PointF,
        time: TimeTicks,
        delayed: TimeDelta,
        element: ElementId,
    ) -> Option<PointF>;
    fn ElementHasImplOnlyScrollAnimation(&self, element: ElementId) -> bool;
    fn HasImplOnlyScrollAnimatingElement(&self) -> bool;
    fn HasImplOnlyAutoScrollAnimatingElement(&self) -> bool;
    fn HasScrollLinkedAnimation(&self, scroller: ElementId) -> bool;

    fn HasAnyAnimationTargetingProperty(
        &self,
        element: ElementId,
        property: TargetProperty,
    ) -> bool;
    fn HasPotentiallyRunningAnimationForProperty(
        &self,
        element: ElementId,
        list: ElementListType,
        property: TargetProperty,
    ) -> bool;
    fn MaximumScale(&self, element: ElementId, list: ElementListType) -> f32;
    fn ScrollOffsetAnimationWasInterrupted(&self, element: ElementId) -> bool;
    fn HasInvalidationAnimation(&self) -> bool;
    fn HasNativePropertyAnimation(&self) -> bool;

    fn HasViewTransition(&self) -> bool;
    fn CurrentFrameHadRAF(&self) -> bool;
    fn NextFrameHasPendingRAF(&self) -> bool;
    fn HasCanvasInvalidation(&self) -> bool;
    fn HasJSAnimation(&self) -> bool;
    fn MainThreadAnimationsCount(&self) -> usize;
    fn HasSmilAnimation(&self) -> bool;
    fn TakePendingCompositorMetricsTrackerInfos(&self) -> Vec<TrackedAnimationSequenceInfo>;
}

impl LayerTreeMutatorHost for MutatorHost {
    fn HasAnyAnimationTargetingProperty(
        &self,
        element: ElementId,
        property: TargetProperty,
    ) -> bool {
        MutatorHost::HasAnyAnimationTargetingProperty(self, element, property)
    }
    fn HasPotentiallyRunningAnimationForProperty(
        &self,
        element: ElementId,
        list: ElementListType,
        property: TargetProperty,
    ) -> bool {
        MutatorHost::HasPotentiallyRunningAnimationForProperty(self, element, list, property)
    }
    fn MaximumScale(&self, element: ElementId, list: ElementListType) -> f32 {
        MutatorHost::MaximumScale(self, element, list)
    }
}

impl PropertyTreeMutatorHost for MutatorHost {
    fn ScrollOffsetAnimationWasInterrupted(&self, element: ElementId) -> bool {
        MutatorHost::ScrollOffsetAnimationWasInterrupted(self, element)
    }
}
