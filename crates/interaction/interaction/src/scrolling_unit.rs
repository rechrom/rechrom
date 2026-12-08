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
    LocalFrameScrollFrame, LocalFrameScrollHost, LocalFrameScrollOwners,
};
use interaction_scrolling::core::input::event_handler::EventHandlerMouseScrollState;
use interaction_scrolling::core::input::scroll_manager::{
    ScrollAutoscrollController, ScrollEffectEmitter, ScrollKeyboardEventManager, ScrollNodeRef,
};
use std::rc::Weak;

use crate::frame_host::FrameHostBinding;
use interaction_scrolling::core::scroll::scroll_animator::UserScrollAnimatorRegistry;
use paint::artifact::PaintArtifact;

use crate::InteractionFrameId;

pub mod blocking_wheel_event_regions;
pub mod wheel_event_regions;
pub mod wheel_dom_acknowledgement;
/// The frame's native scrollbar and resizer pointer controls.
pub mod pointer_scroll_controls;

use blocking_wheel_event_regions::{BlockingWheelEventRegions, WheelEventRegionResolver};

// Chromium retains wheel event regions in the committed layer tree; the unit
// keeps the root-scroll equivalent until either listener identity or committed
// fragment geometry changes.
/// Each frame's ProgrammaticScrollAnimators, shared with the frames' scroll
/// owners (LocalFrameView's ScrollableAreas reach the frame view's
/// animators).
type FrameAnimators = Rc<RefCell<HashMap<InteractionFrameId, Rc<ProgrammaticScrollAnimatorRegistry>>>>;
/// Each frame's scroll owners (its EventHandler's ScrollManager), shared with
/// the frames' scroll owners for LocalFrame::BubbleLogicalScrollInParentFrame.
type FrameScrolls = Rc<RefCell<HashMap<InteractionFrameId, Rc<LocalFrameScrollOwners>>>>;

#[derive(Default)]
pub struct ScrollingUnit {
    frame_animators: FrameAnimators,
    frame_scroll: FrameScrolls,
    blocking_wheel_event_regions: RefCell<WheelEventRegionResolver>,
}

impl ScrollingUnit {
    /// A frame's new document (the main frame's included) installed its
    /// ProgrammaticScrollAnimators; the previous document's are dropped with
    /// it. Their offsets and frame requests leave through `effects` as the
    /// frame's ScrollEffects; ScheduleAnimation is accepted from the frame's
    /// view (through `host`) while the frame holds the Document of
    /// `document`.
    pub fn InstallFrameAnimators(
        &self,
        host: FrameHostBinding,
        document: dom::Node,
        effects: ScrollEffectEmitter,
    ) {
        let frame = host.frame;
        let animators = LocalFrameScrollOwners::ProgrammaticScrollAnimators(
            frame, host.host, document, effects,
        );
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
    /// with fresh ScrollAnimators, replacing the previous view's. Every
    /// frame, the main frame included, is keyed by its identity. Everything the owners produce leaves through
    /// `effects`, synchronously. `host` lends the frame's LayoutEngine;
    /// the frame facts and Interaction's own owners the ScrollManager reads
    /// (EventHandler managers, the Page's AutoscrollController, the frame
    /// view's ProgrammaticScrollAnimators) come from `interaction`, the
    /// frame's Interaction.
    pub fn AssembleFrameScroll(
        &self,
        frame: InteractionFrameId,
        host: Rc<dyn LocalFrameScrollHost>,
        interaction: &crate::Interaction<'_>,
        effects: ScrollEffectEmitter,
    ) -> Rc<LocalFrameScrollOwners> {
        let animators = Rc::new(LocalFrameScrollOwners::UserScrollAnimators(effects.clone()));
        let scroll_frame = Rc::new(FrameScrollFrame {
            frame,
            units: Rc::downgrade(&interaction.units),
            animators: self.frame_animators.clone(),
            scrolls: Rc::downgrade(&self.frame_scroll),
        });
        let owners = Rc::new(LocalFrameScrollOwners::new(host, scroll_frame, effects, animators));
        self.frame_scroll.borrow_mut().insert(frame, owners.clone());
        owners
    }

    /// The frame's scroll owners, if its EventHandler has been assembled.
    pub fn FrameScroll(&self, frame: InteractionFrameId) -> Option<Rc<LocalFrameScrollOwners>> {
        self.frame_scroll.borrow().get(&frame).cloned()
    }

    /// The frame's user ScrollAnimators (ScrollableArea::GetScrollAnimator).
    pub fn UserScrollAnimators(
        &self,
        frame: InteractionFrameId,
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
        }
        self.frame_scroll.borrow_mut().remove(&frame);
    }
}

/// The frame facts and Interaction-owned owners a frame's ScrollManager reads
/// through LocalFrame / Page (scroll_manager.cc:47-65,216,294-311): the
/// frame's EventHandler managers, the Page's AutoscrollController, the frame
/// view's ProgrammaticScrollAnimators and, from the borrowed FrameView, the
/// widget's BeginFrame source. Holds the frame's units weakly: they own the
/// scroll owners that hold this.
struct FrameScrollFrame {
    frame: InteractionFrameId,
    units: Weak<crate::frame::FrameUnits>,
    animators: FrameAnimators,
    /// Every frame's scroll owners (the unit owns them; held weakly).
    scrolls: Weak<RefCell<HashMap<InteractionFrameId, Rc<LocalFrameScrollOwners>>>>,
}

impl FrameScrollFrame {
    fn Host(&self) -> Option<FrameHostBinding> {
        self.units.upgrade()?.frame_host.borrow().clone()
    }
}

impl LocalFrameScrollFrame for FrameScrollFrame {
    fn FrameHost(
        &self,
    ) -> Option<(InteractionFrameId, Rc<dyn interaction_hit_testing::frame::FrameHost>)> {
        let host = self.Host()?;
        Some((host.frame, host.host))
    }

    fn AnimationTime(
        &self,
    ) -> Option<interaction_scrolling::core::frame::local_frame_scroll::TimeTicks> {
        // The frame's FrameScheduler clock in the compositor time domain.
        let clients = self.units.upgrade()?.frame_clients.borrow().clone()?;
        clients.scheduler.AnimationTime()
    }

    fn FocusedNodeId(&self) -> Option<u64> {
        // Document::FocusedElement: the frame's interaction state, which
        // this frame's FocusController owns.
        let units = self.units.upgrade()?;
        let state = units.state.try_borrow().ok()?;
        state.focused_element.map(dom::Element::Id)
    }

    fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: interaction_scrolling::core::input::scroll_manager::ScrollDirection,
        granularity: interaction_scrolling::core::input::scroll_manager::ScrollGranularity,
    ) -> bool {
        // Frame::Parent: the main frame has none to bubble into.
        let Some(host) = self.Host() else {
            return false;
        };
        let Some(parent) = host.host.Parent(self.frame) else {
            return false;
        };
        let Some(owners) = self
            .scrolls
            .upgrade()
            .and_then(|scrolls| scrolls.borrow().get(&parent).cloned())
        else {
            return false;
        };
        // EventHandler::BubblingScroll starts in the owner element in the
        // parent frame. The parent's ScrollManager owns further bubbling.
        let starting_node = host
            .host
            .OwnerElement(self.frame)
            .map(|owner| owners.KeyboardScrollNode(owner.Id()));
        owners
            .ScrollManager()
            .BubblingScroll(direction, granularity, starting_node, None, false)
    }

    fn ScrollAnimatorEnabled(&self) -> bool {
        // Settings::ScrollAnimatorEnabled in a composited frame: the frame's
        // widget has a BeginFrame source (ChromeClient can schedule).
        let Some(units) = self.units.upgrade() else {
            return false;
        };
        let host = units.frame_host.borrow().clone();
        host.and_then(|host| host.ReadView(|view| view.page.has_begin_frame_source).ok())
            .unwrap_or(false)
    }

    fn ProgrammaticScrollAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        self.animators.borrow().get(&self.frame).cloned()
    }

    fn MousePressed(&self) -> bool {
        // EventHandler::MousePressed: the frame's MouseEventManager.
        self.units
            .upgrade()
            .is_some_and(|units| units.event_handling.source_input.mouse.MousePressed())
    }

    fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>> {
        // Page::GetAutoscrollController (middle click included), the same
        // owner for every frame of the Page.
        let units = self.units.upgrade()?;
        let page = units.event_handling.Page();
        let owner = page.autoscroll_services.borrow().clone()?;
        Some(owner as Rc<dyn ScrollAutoscrollController>)
    }

    fn KeyboardEventManager(&self) -> Option<Rc<dyn ScrollKeyboardEventManager>> {
        // EventHandler's KeyboardEventManager of the frame.
        let units = self.units.upgrade()?;
        let keyboard: Rc<dyn ScrollKeyboardEventManager> =
            units.event_handling.source_input.keyboard.clone();
        Some(keyboard)
    }
}

/// LocalFrameView::ScrollableAreas (local_frame_view.h scrollable_areas_) for
/// GestureManager's gesture-start animation cancellation
/// (gesture_manager.cc:216-224): the frame view's registered areas, read from
/// the frame's FrameView, with the frame's user ScrollAnimators.
pub(crate) struct FrameViewScrollableAreas {
    pub(crate) units: Weak<crate::frame::FrameUnits>,
}

impl crate::core::frame::local_frame_view::LocalFrameViewScrollableAreas
    for FrameViewScrollableAreas
{
    fn ScrollableAreas(
        &self,
    ) -> Vec<Rc<dyn crate::core::input::gesture_manager::GestureScrollableArea>> {
        let Some(units) = self.units.upgrade() else {
            return Vec::new();
        };
        let Some(host) = units.frame_host.borrow().clone() else {
            return Vec::new();
        };
        let animators = units
            .scrolling
            .native_scroll
            .borrow()
            .as_ref()
            .map(|owners| owners.Animators().clone());
        let areas = host
            .ReadView(|view| view.layout.Pointer().RegisteredScrollableAreas())
            .unwrap_or_default();
        areas
            .into_iter()
            .map(|area| {
                Rc::new(FrameGestureScrollableArea {
                    area,
                    animators: animators.clone(),
                })
                    as Rc<dyn crate::core::input::gesture_manager::GestureScrollableArea>
            })
            .collect()
    }
}

struct FrameGestureScrollableArea {
    area: layout::queries::NativeRegisteredScrollableArea,
    animators: Option<Rc<UserScrollAnimatorRegistry>>,
}

impl crate::core::input::gesture_manager::GestureScrollableArea for FrameGestureScrollableArea {
    fn ScrollsOverflow(&self) -> bool {
        self.area.ScrollsOverflow()
    }
    fn CancelScrollAnimation(&self) {
        // ScrollableArea::CancelScrollAnimation cancels the existing user
        // animator only; programmatic animation has its separate source API.
        if let Some(animators) = &self.animators {
            animators.Cancel(self.area.Identity());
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
        let node_id = crate::event_dispatch_unit::dom_event::HostTargetId(&target)?;
        self.owners.LayoutScrollNode(node_id)
    }

    fn LastKnownMousePositionInViewport(&self) -> gfx::PointF {
        self.mouse.LastKnownMousePositionInViewport()
    }

    fn LastKnownMouseScreenPosition(&self) -> gfx::PointF {
        self.mouse.LastKnownMouseScreenPosition()
    }

    fn InvalidateClick(&self) {
        self.mouse.InvalidateClick()
    }
}
