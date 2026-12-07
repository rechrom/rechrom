//! Frame assembly for the source ProgrammaticScrollAnimator. Every Frame has
//! its own retained animator registry, owned by the engine's ScrollingUnit;
//! its offsets and frame requests reach the Page as the frame's synchronous
//! ScrollEffects (`InteractionScrollOwner::ScrollEffects`).
use super::local_frame_scroll::InteractionScrollOwner;
use super::*;
use interaction::embedder::scroll::{ProgrammaticScrollAnimatorRegistry, ProgrammaticScrollRequest};
impl PageState {
    /// The main frame's identity in the frame tree (its InteractionFrameId).
    pub(super) fn MainFrameIdentity(&self) -> u64 {
        self.local_frames.get().expect("main frame tree").root
    }
    pub(super) fn InstallProgrammaticScroll(self: &Rc<Self>) {
        let owner = InteractionScrollOwner::Root(Rc::downgrade(self));
        let effects = owner.ScrollEffects();
        self.interaction_engine
            .Scrolling()
            .InstallFrameAnimators(self.MainFrameIdentity(), Rc::new(owner), effects);
    }
    pub(super) fn ProgrammaticAnimations(&self) -> Rc<ProgrammaticScrollAnimatorRegistry> {
        self.interaction_engine
            .Scrolling()
            .FrameAnimators(self.MainFrameIdentity())
            .expect("Frame installed ProgrammaticScrollAnimator")
    }
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        let element = self
            .main.layout
            .borrow_mut()
            .ScrollMut()
            .NativeScrollSource(node)
            .and_then(|mut source| source.ScrollElementIdentity());
        let Some(element) = element else {
            return;
        };
        if self.main.document.borrow().GetDocument().FindNodeById(node).is_none() {
            return;
        }
        // The resident PaintLayerScrollableArea, the offset's only owner.
        let current = self
            .main.layout
            .borrow()
            .Scroll()
            .ScrollOffset(node)
            .unwrap_or_default();
        let request = ProgrammaticScrollRequest {
            node_id: node,
            element,
            current_offset: gfx::Vector2dF::new(current.x as f32, current.y as f32),
            target_offset: gfx::Vector2dF::new(offset.x as f32, offset.y as f32),
            source_type,
        };
        let animator = self.ProgrammaticAnimations().GetOrCreate(element);
        if behavior == ViewportScrollBehavior::Smooth {
            animator.AnimateToOffset(request, None);
        } else {
            animator.ScrollToOffsetWithoutAnimation(request);
        }
    }
    pub(super) fn TickProgrammaticScroll(&self, frame_time: std::time::Instant) {
        let now = self.compositor_executor.TimeTicks(frame_time);
        if self.ProgrammaticAnimations().TickAnimations(now) {
            self.animation_begin_frame_requested.set(true);
        }
        if let Some(domain) = self.local_frames.get() {
            domain.TickProgrammaticScroll(now);
        }
    }
}
impl local_frame::LocalFrameRuntime {
    pub(super) fn InstallProgrammaticScroll(self: &Rc<Self>, frame: &Rc<local_frame::LocalFrame>) {
        let page = frame
            .domain
            .upgrade()
            .and_then(|domain| domain.page.upgrade())
            .expect("child Frame installs its scroll animators in a live Page");
        // The owner names this document's runtime: once the frame navigates,
        // ScheduleAnimation refuses and offsets are dropped, as the previous
        // document's ScrollableAreas no longer have a ChromeClient.
        let owner = InteractionScrollOwner::Child {
            frame: Rc::downgrade(frame),
            runtime: Rc::downgrade(self),
        };
        let effects = owner.ScrollEffects();
        page.interaction_engine.Scrolling().InstallFrameAnimators(
            frame.state.Identity(),
            Rc::new(owner),
            effects,
        );
    }
}
impl local_frame::LocalFrame {
    /// This frame's scroll animators, owned by the engine's ScrollingUnit.
    pub(super) fn ProgrammaticAnimations(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        self.domain
            .upgrade()?
            .page
            .upgrade()?
            .interaction_engine
            .Scrolling()
            .FrameAnimators(self.state.Identity())
    }
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
        runtime: &Rc<local_frame::LocalFrameRuntime>,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        let element = runtime
            .doc.layout
            .borrow_mut()
            .ScrollMut()
            .NativeScrollSource(node)
            .and_then(|mut source| source.ScrollElementIdentity());
        let Some(element) = element else {
            return;
        };
        if runtime.doc.document.borrow().GetDocument().FindNodeById(node).is_none() {
            return;
        }
        // The resident PaintLayerScrollableArea, the offset's only owner.
        let current = runtime
            .doc.layout
            .borrow()
            .Scroll()
            .ScrollOffset(node)
            .unwrap_or_default();
        let request = ProgrammaticScrollRequest {
            node_id: node,
            element,
            current_offset: gfx::Vector2dF::new(current.x as f32, current.y as f32),
            target_offset: gfx::Vector2dF::new(offset.x as f32, offset.y as f32),
            source_type,
        };
        let animator = self
            .ProgrammaticAnimations()
            .expect("child Frame animator owner")
            .GetOrCreate(element);
        if behavior == ViewportScrollBehavior::Smooth {
            animator.AnimateToOffset(request, None);
        } else {
            animator.ScrollToOffsetWithoutAnimation(request);
        }
    }
}
impl local_frame::LocalFrameDomain {
    fn TickProgrammaticScroll(&self, now: scroll_animation::TimeTicks) {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            if frame.runtime.borrow().is_none() {
                continue;
            }
            if let Some(animators) = frame.ProgrammaticAnimations() {
                if animators.TickAnimations(now) {
                    if let Some(page) = self.page.upgrade() {
                        page.animation_begin_frame_requested.set(true);
                    }
                }
            }
        }
    }
}
