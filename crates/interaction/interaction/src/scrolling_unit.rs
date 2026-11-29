//! ◆ ScrollingUnit (`crates/interaction/README.md`, "Units"), step C7a: each
//! frame's ProgrammaticScrollAnimators (Blink keeps one per ScrollableArea of
//! the frame's view). Page installs a frame's registry when its document
//! installs; scroll requests and the animation tick reach it here.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use interaction_scrolling::core::scroll::programmatic_scroll_animator::ProgrammaticScrollAnimatorRegistry;

use crate::InteractionFrameId;

#[derive(Default)]
pub struct ScrollingUnit {
    root_animators: RefCell<Option<Rc<ProgrammaticScrollAnimatorRegistry>>>,
    frame_animators: RefCell<HashMap<InteractionFrameId, Rc<ProgrammaticScrollAnimatorRegistry>>>,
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
    }
}
