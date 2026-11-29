//! ◆ ScrollingUnit (`crates/interaction/README.md`, "Units").
//!
//! Step C7a: each frame's ProgrammaticScrollAnimators (Blink keeps one per
//! ScrollableArea of the frame's view). The unit builds a frame's registry
//! when its document installs; scroll requests and the animation tick reach
//! it here, and its offsets and frame requests leave as the frame's
//! synchronous ScrollEffects.
//!
//! Step C7b (in progress): each frame's scroll owners (Blink's EventHandler
//! ScrollManager over the frame's LayoutObjects, with the user ScrollAnimator
//! of each ScrollableArea), assembled for the frame's layout viewport, the
//! blocking wheel-listener regions the root frame
//! last committed (EventHandlerRegistry's listener membership projected onto
//! ObjectPainter's recorded hit-test rectangles) and the wheel DOM
//! acknowledgement value the Page posts back to the compositor.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use dom::Document;
use interaction_scrolling::core::scroll::programmatic_scroll_animator::ProgrammaticScrollAnimatorRegistry;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
use interaction_scrolling::core::frame::local_frame_scroll::{
    LocalFrameScrollHost, LocalFrameScrollOwners, ProgrammaticScrollFrameHost,
};
use interaction_scrolling::core::input::event_handler::EventHandlerMouseScrollState;
use interaction_scrolling::core::input::scroll_manager::{ScrollEffectEmitter, ScrollNodeRef};
use interaction_scrolling::core::scroll::scroll_animator::UserScrollAnimatorRegistry;
use paint::paint_engine::PaintArtifact;

use crate::InteractionFrameId;

pub mod blocking_wheel_event_regions;
pub mod wheel_event_regions;
pub mod wheel_dom_acknowledgement;
/// The frame's native scrollbar and resizer pointer controls (formerly
/// `adapter::page_pointer_scroll_controls`).
pub mod pointer_scroll_controls;

use blocking_wheel_event_regions::{BlockingWheelEventRegions, WheelEventRegionResolver};

// Chromium retains wheel event regions in the committed layer tree; the unit
// keeps the root-scroll equivalent until either listener identity or committed
// fragment geometry changes.
#[derive(Default)]
pub struct ScrollingUnit {
    root_animators: RefCell<Option<Rc<ProgrammaticScrollAnimatorRegistry>>>,
    frame_animators: RefCell<HashMap<InteractionFrameId, Rc<ProgrammaticScrollAnimatorRegistry>>>,
    root_scroll: RefCell<Option<Rc<LocalFrameScrollOwners>>>,
    frame_scroll: RefCell<HashMap<InteractionFrameId, Rc<LocalFrameScrollOwners>>>,
    blocking_wheel_event_regions: RefCell<WheelEventRegionResolver>,
}

impl ScrollingUnit {
    /// The root frame view's ProgrammaticScrollAnimators. Their offsets and
    /// frame requests leave through `effects` as the frame's ScrollEffects,
    /// synchronously; `host` answers ScheduleAnimation's acceptance.
    pub fn InstallRootAnimators(
        &self,
        host: Rc<dyn ProgrammaticScrollFrameHost>,
        effects: ScrollEffectEmitter,
    ) {
        let animators = LocalFrameScrollOwners::ProgrammaticScrollAnimators(host, effects);
        let previous = self.root_animators.replace(Some(Rc::new(animators)));
        assert!(previous.is_none(), "root ProgrammaticScrollAnimators installed once");
    }

    pub fn RootAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        self.root_animators.borrow().clone()
    }

    /// A child frame's new document installed its scroll animators; the
    /// previous document's are dropped with it.
    pub fn InstallFrameAnimators(
        &self,
        frame: InteractionFrameId,
        host: Rc<dyn ProgrammaticScrollFrameHost>,
        effects: ScrollEffectEmitter,
    ) {
        let animators = LocalFrameScrollOwners::ProgrammaticScrollAnimators(host, effects);
        self.frame_animators
            .borrow_mut()
            .insert(frame, Rc::new(animators));
    }

    pub fn FrameAnimators(
        &self,
        frame: InteractionFrameId,
    ) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        self.frame_animators.borrow().get(&frame).cloned()
    }

    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId) {
        self.frame_animators.borrow_mut().remove(&frame);
        self.frame_scroll.borrow_mut().remove(&frame);
    }

    /// EventHandler construction for the frame's current layout viewport
    /// (event_handler.cc:284): a new ScrollManager whose ScrollableAreas start
    /// with fresh ScrollAnimators, replacing the previous view's. `None`
    /// names the root frame. Everything the owners produce leaves through
    /// `effects`, synchronously.
    pub fn AssembleFrameScroll(
        &self,
        frame: Option<InteractionFrameId>,
        host: Rc<dyn LocalFrameScrollHost>,
        effects: ScrollEffectEmitter,
    ) -> Rc<LocalFrameScrollOwners> {
        let animators = Rc::new(LocalFrameScrollOwners::UserScrollAnimators(effects.clone()));
        let owners = Rc::new(LocalFrameScrollOwners::new(host, effects, animators));
        match frame {
            None => {
                self.root_scroll.replace(Some(owners.clone()));
            }
            Some(frame) => {
                self.frame_scroll
                    .borrow_mut()
                    .insert(frame, owners.clone());
            }
        }
        owners
    }

    /// The frame's scroll owners, if its EventHandler has been assembled.
    pub fn FrameScroll(&self, frame: Option<InteractionFrameId>) -> Option<Rc<LocalFrameScrollOwners>> {
        match frame {
            None => self.root_scroll.borrow().clone(),
            Some(frame) => self.frame_scroll.borrow().get(&frame).cloned(),
        }
    }

    /// The frame's user ScrollAnimators (ScrollableArea::GetScrollAnimator).
    pub fn UserScrollAnimators(
        &self,
        frame: Option<InteractionFrameId>,
    ) -> Option<Rc<UserScrollAnimatorRegistry>> {
        self.FrameScroll(frame).map(|owners| owners.Animators().clone())
    }

    /// The root frame's blocking wheel regions for the compositor's
    /// main-thread wheel decision (LocalFrameView::UpdateAllLifecyclePhases →
    /// PaintArtifactCompositor wheel hit-test regions). `listener_targets` and
    /// `local_frame_targets` are the EventHandlerRegistry's blocking members of
    /// the root and each child frame; `registry_dirty` says a registration
    /// changed after `artifact` was painted, so the cached result is stale.
    pub fn BlockingWheelEventRegions(
        &self,
        frame_sequence: u64,
        listener_targets: Vec<u64>,
        local_frame_targets: Vec<(u64, Vec<u64>)>,
        registry_dirty: bool,
        document: &Document,
        artifact: Option<&PaintArtifact>,
    ) -> BlockingWheelEventRegions {
        let mut resolver = self.blocking_wheel_event_regions.borrow_mut();
        if registry_dirty {
            resolver.Invalidate();
        }
        resolver.ResolvePlatformWithLocalFrameTargets(
            frame_sequence,
            listener_targets,
            local_frame_targets,
            document,
            artifact.filter(|_| !registry_dirty),
        )
    }

    /// ◇ DidBindDocument (InteractionEngine fan-out; EventHandler::Clear's
    /// scroll_manager_->Clear(), event_handler.cc:339): the frame's previous
    /// ScrollManager goes and the next input reassembles it for the new
    /// Document's layout viewport. For the main frame the previous
    /// Document's listener membership and committed wheel regions go too.
    pub(crate) fn DidBindDocument(&self, frame: InteractionFrameId, main_frame: bool) {
        if main_frame {
            *self.blocking_wheel_event_regions.borrow_mut() = Default::default();
            self.root_scroll.replace(None);
        } else {
            self.frame_scroll.borrow_mut().remove(&frame);
        }
    }
}

/// EventHandler's MouseEventManager facts the scroll slice reads
/// (event_handler.cc:366-368,465,468-475), with the press node resolved to
/// its live LayoutObject through the frame's scroll owners.
pub(crate) struct FrameMouseScrollState {
    owners: Rc<LocalFrameScrollOwners>,
    targets: Rc<DomEventTargets>,
    mouse: Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
}

impl FrameMouseScrollState {
    pub(crate) fn new(
        owners: Rc<LocalFrameScrollOwners>,
        targets: Rc<DomEventTargets>,
        mouse: Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
    ) -> Rc<dyn EventHandlerMouseScrollState> {
        Rc::new(Self {
            owners,
            targets,
            mouse,
        })
    }
}

impl EventHandlerMouseScrollState for FrameMouseScrollState {
    fn MousePressNode(&self) -> Option<ScrollNodeRef> {
        let target: EventTargetRef = self.mouse.MousePressNode()?;
        let node_id = self.targets.TargetNodeId(&target)?;
        self.owners.LayoutScrollNode(node_id)
    }

    fn LastKnownMousePositionInViewport(&self) -> foundation::gfx::PointF {
        self.mouse.LastKnownMousePositionInViewport()
    }

    fn LastKnownMouseScreenPosition(&self) -> foundation::gfx::PointF {
        self.mouse.LastKnownMouseScreenPosition()
    }

    fn InvalidateClick(&self) {
        self.mouse.InvalidateClick()
    }
}
