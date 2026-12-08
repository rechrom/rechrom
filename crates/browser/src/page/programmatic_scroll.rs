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
        self.FrameTree().root
    }
    pub(super) fn InstallProgrammaticScroll(self: &Rc<Self>) {
        let owner = InteractionScrollOwner::Main(self);
        let effects = owner.ScrollEffects();
        let main = self.FrameTree().main_frame.clone();
        // ScheduleAnimation is accepted from the main frame's view while it
        // holds this Document.
        let host = super::frame_view_host::FrameViewHost::Binding(&main)
            .expect("main frame installs its scroll animators in its frame tree");
        let document = self.MainDocument().document.borrow().GetDocument().RootHandle();
        self.interaction_engine
            .Scrolling()
            .InstallFrameAnimators(host, document, effects);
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
        // The main frame's current Document, through the same frame path as
        // a child frame's.
        self.FrameTree().main_frame.SetProgrammaticScrollOffsetInDocument(
            &self.MainDocument(),
            node,
            offset,
            behavior,
            source_type,
        );
    }
    pub(super) fn TickProgrammaticScroll(&self, frame_time: std::time::Instant) {
        let now = self.compositor_executor.TimeTicks(frame_time);
        if self.ProgrammaticAnimations().TickAnimations(now) {
            self.animation_begin_frame_requested.set(true);
        }
        self.FrameTree().TickProgrammaticScroll(now);
    }
}
impl FrameDocument {
    pub(super) fn InstallProgrammaticScroll(self: &Rc<Self>, frame: &Rc<local_frame::LocalFrame>) {
        let page = frame
            .Page()
            .expect("child Frame installs its scroll animators in a live Page");
        // The owner names this document's runtime: once the frame navigates,
        // ScheduleAnimation refuses (the frame's view holds another Document)
        // and offsets are dropped, as the previous document's ScrollableAreas no
        // longer have a ChromeClient.
        let owner = InteractionScrollOwner::new(frame, self);
        let effects = owner.ScrollEffects();
        let host = super::frame_view_host::FrameViewHost::Binding(frame)
            .expect("child Frame installs its scroll animators in its frame tree");
        page.interaction_engine.Scrolling().InstallFrameAnimators(
            host,
            self.document.borrow().GetDocument().RootHandle(),
            effects,
        );
    }
}
impl local_frame::LocalFrame {
    /// This frame's scroll animators, owned by the engine's ScrollingUnit.
    pub(super) fn ProgrammaticAnimations(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        self.Page()?
            .interaction_engine
            .Scrolling()
            .FrameAnimators(self.state.Identity())
    }
    /// A child frame's programmatic scroll, dropped once `runtime` is no
    /// longer the frame's current Document.
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
        runtime: &Rc<FrameDocument>,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        self.SetProgrammaticScrollOffsetInDocument(runtime, node, offset, behavior, source_type);
    }
    /// ScrollableArea::SetScrollOffset(kProgrammaticScroll) on `runtime`, a
    /// Document the caller knows is this frame's current one (the main
    /// frame's included): the frame's ProgrammaticScrollAnimator takes the
    /// request (scrollable_area.cc ProgrammaticScrollHelper).
    pub(super) fn SetProgrammaticScrollOffsetInDocument(
        &self,
        runtime: &FrameDocument,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        let element = runtime
            .layout
            .borrow_mut()
            .ScrollMut()
            .NativeScrollSource(node)
            .and_then(|mut source| source.ScrollElementIdentity());
        let Some(element) = element else {
            return;
        };
        if runtime.document.borrow().GetDocument().FindNodeById(node).is_none() {
            return;
        }
        // The resident PaintLayerScrollableArea, the offset's only owner.
        let current = runtime
            .layout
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
            .expect("Frame installed ProgrammaticScrollAnimator")
            .GetOrCreate(element);
        if behavior == ViewportScrollBehavior::Smooth {
            animator.AnimateToOffset(request, None);
        } else {
            animator.ScrollToOffsetWithoutAnimation(request);
        }
    }
}
impl local_frame::FrameTree {
    fn TickProgrammaticScroll(&self, now: scroll_animation::TimeTicks) {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            if frame.runtime.borrow().is_none() {
                continue;
            }
            if let Some(animators) = frame.ProgrammaticAnimations() {
                if animators.TickAnimations(now) {
                    if let Some(page) = frame.Page() {
                        page.animation_begin_frame_requested.set(true);
                    }
                }
            }
        }
    }
}
