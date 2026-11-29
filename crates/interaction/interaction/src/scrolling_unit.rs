//! ◆ ScrollingUnit (`crates/interaction/README.md`, "Units").
//!
//! Step C7a: each frame's ProgrammaticScrollAnimators (Blink keeps one per
//! ScrollableArea of the frame's view). Page installs a frame's registry when
//! its document installs; scroll requests and the animation tick reach it here.
//!
//! Step C7b (in progress): each frame's user ScrollAnimators (Blink's
//! ScrollableArea::GetScrollAnimator, one per ScrollableArea of the frame,
//! installed when the frame's ScrollManager is assembled), the blocking
//! wheel-listener regions the root frame
//! last committed (EventHandlerRegistry's listener membership projected onto
//! ObjectPainter's recorded hit-test rectangles) and the wheel DOM
//! acknowledgement value the Page posts back to the compositor.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use dom::Document;
use interaction_scrolling::core::scroll::programmatic_scroll_animator::ProgrammaticScrollAnimatorRegistry;
use interaction_scrolling::core::scroll::scroll_animator::UserScrollAnimatorRegistry;
use paint::paint_engine::PaintArtifact;

use crate::InteractionFrameId;

pub mod blocking_wheel_event_regions;
pub mod wheel_event_regions;
pub mod wheel_dom_acknowledgement;

use blocking_wheel_event_regions::{BlockingWheelEventRegions, WheelEventRegionResolver};

// Chromium retains wheel event regions in the committed layer tree; the unit
// keeps the root-scroll equivalent until either listener identity or committed
// fragment geometry changes.
#[derive(Default)]
pub struct ScrollingUnit {
    root_animators: RefCell<Option<Rc<ProgrammaticScrollAnimatorRegistry>>>,
    frame_animators: RefCell<HashMap<InteractionFrameId, Rc<ProgrammaticScrollAnimatorRegistry>>>,
    root_user_animators: RefCell<Option<Rc<UserScrollAnimatorRegistry>>>,
    frame_user_animators: RefCell<HashMap<InteractionFrameId, Rc<UserScrollAnimatorRegistry>>>,
    blocking_wheel_event_regions: RefCell<WheelEventRegionResolver>,
}

impl ScrollingUnit {
    pub fn InstallRootAnimators(&self, animators: ProgrammaticScrollAnimatorRegistry) {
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
        animators: ProgrammaticScrollAnimatorRegistry,
    ) {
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
        self.frame_user_animators.borrow_mut().remove(&frame);
    }

    /// The frame's ScrollManager was (re)assembled for its current layout
    /// viewport: its user ScrollAnimators start empty and replace the previous
    /// view's. `None` names the root frame.
    pub fn InstallUserScrollAnimators(
        &self,
        frame: Option<InteractionFrameId>,
        animators: UserScrollAnimatorRegistry,
    ) -> Rc<UserScrollAnimatorRegistry> {
        let animators = Rc::new(animators);
        match frame {
            None => {
                self.root_user_animators.replace(Some(animators.clone()));
            }
            Some(frame) => {
                self.frame_user_animators
                    .borrow_mut()
                    .insert(frame, animators.clone());
            }
        }
        animators
    }

    pub fn UserScrollAnimators(
        &self,
        frame: Option<InteractionFrameId>,
    ) -> Option<Rc<UserScrollAnimatorRegistry>> {
        match frame {
            None => self.root_user_animators.borrow().clone(),
            Some(frame) => self.frame_user_animators.borrow().get(&frame).cloned(),
        }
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

    /// DocumentLoader::InstallNewDocument: the previous document's listener
    /// membership and committed regions no longer describe the root frame.
    pub fn DidInstallNewDocument(&self) {
        *self.blocking_wheel_event_regions.borrow_mut() = Default::default();
    }
}
