//! ◆ ScrollingUnit (`crates/interaction/README.md`, "Units").
//!
//! Each frame's scroll owners, reached only through the frame's upward
//! doors (`FrameScrollDoors`: its FrameHost and FrameScheduler):
//! - the frame view's ProgrammaticScrollAnimators (Blink keeps one per
//!   ScrollableArea of the frame's view), installed when the frame's
//!   Document attaches (`InteractionEngine::Attach`);
//! - the frame's EventHandler ScrollManager over its LayoutObjects, with the
//!   user ScrollAnimator of each ScrollableArea, assembled lazily for the
//!   frame's current layout viewport (EventHandler construction,
//!   event_handler.cc:284) and reassembled when that viewport changes;
//! - one animation tick for every frame's programmatic and user animators
//!   (LocalFrameView::UpdateAnimations / PageAnimator::
//!   ServiceScriptedAnimations).
//!
//! Offsets go to ScrollableArea::SetScrollOffset (`FrameHost::
//! SetScrollOffset`) and animation-frame requests to the frame's
//! FrameScheduler, at the point Blink makes them.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/input/event_handler.cc:284,339,
//! core/scroll/scrollable_area.cc:283-330,1001-1043,
//! core/scroll/programmatic_scroll_animator.cc,
//! core/scroll/scroll_animator.cc, core/page/page_animator.cc.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_scrolling::cc::trees::scroll_source_type::ScrollSourceType;
use interaction_scrolling::core::frame::local_frame_scroll::{
    self, FrameScrollDoors, FrameScrollInput, IFrameScrollInput, LocalFrameScrollFrame,
    LocalFrameScrollOwners, TimeTicks,
};
use interaction_scrolling::core::input::event_handler::EventHandlerMouseScrollState;
use interaction_scrolling::core::input::mouse_wheel_event_manager::MouseWheelFeatures;
use interaction_scrolling::core::input::scroll_manager::{
    ScrollAutoscrollController, ScrollKeyboardEventManager, ScrollNodeRef,
};
use interaction_scrolling::core::scroll::programmatic_scroll_animator::{
    ProgrammaticScrollAnimatorRegistry, ScrollAnimationCompletion,
};
use interaction_scrolling::core::scroll::scroll_animator::UserScrollAnimatorRegistry;

use crate::InteractionFrameId;

pub mod wheel_dom_acknowledgement;
/// The frame's native scrollbar and resizer pointer controls.
pub mod pointer_scroll_controls;

use crate::core::frame::local_frame_view::FrameScrollControls;
use interaction_scrolling::core::scroll::frame_scrollbars::IFrameScrollbars;
use pointer_scroll_controls::{FrameScrollbarServices, PagePointerScrollControlOwners};

/// The document retains its injected source, never a second copy of its
/// current viewport. Scrollbars and resizers live for the widget attachment.
#[derive(Default)]
pub(crate) struct FrameScrolling {
    source: OnceCell<Rc<dyn IFrameScrollInput>>,
    controls: OnceCell<WidgetScrollControls>,
}

// A widget owns one registry. Only pointer handlers share its identity
// with hit testing and the EventHandler's capture managers.
enum WidgetScrollControls {
    Wheel(Box<dyn IFrameScrollbars>),
    Pointer(Rc<dyn FrameScrollControls>),
}

impl FrameScrolling {
    pub(crate) fn Attach(&self, source: Rc<dyn IFrameScrollInput>) {
        assert!(
            self.source.set(source).is_ok(),
            "duplicate scroll attachment"
        );
    }

    pub(crate) fn Source(&self) -> Option<&dyn IFrameScrollInput> {
        self.source.get().map(Rc::as_ref)
    }

    pub(crate) fn Input(&self) -> Option<Rc<FrameScrollInput>> {
        self.Source()?.Bind()
    }

    pub(crate) fn BindScrollbars(&self, units: Weak<crate::frame::FrameUnits>) {
        if self.source.get().is_some() {
            self.controls.get_or_init(|| {
                let frame = FrameScrollbarServices::new(units);
                WidgetScrollControls::Wheel(Box::new(PagePointerScrollControlOwners::new(frame)))
            });
        }
    }

    pub(crate) fn Scrollbars(&self) -> Option<&dyn IFrameScrollbars> {
        match self.controls.get()? {
            WidgetScrollControls::Wheel(owner) => Some(owner.as_ref()),
            WidgetScrollControls::Pointer(owner) => Some(owner.as_ref()),
        }
    }

    pub(crate) fn BindPointerControls(&self, units: &Rc<crate::frame::FrameUnits>) {
        if self.source.get().is_some() {
            self.controls.get_or_init(|| {
                let frame = FrameScrollbarServices::new(Rc::downgrade(units));
                WidgetScrollControls::Pointer(Rc::new(PagePointerScrollControlOwners::new(frame)))
            });
        }
        // GestureManager::HandleGestureTapDown cancels animations in this
        // LocalFrameView, including when the target is a child frame.
        let Some(input) = units.Input() else { return };
        let view = &input.source_input.frame_view;
        *view.scrollable_areas.borrow_mut() = Some(Rc::new(FrameViewScrollableAreas {
            units: Rc::downgrade(units),
        }));
    }

    pub(crate) fn Controls(&self) -> Option<&Rc<dyn FrameScrollControls>> {
        match self.controls.get()? {
            WidgetScrollControls::Pointer(owner) => Some(owner),
            WidgetScrollControls::Wheel(_) => None,
        }
    }
}

/// One frame's scroll owners: its doors, the frame view's
/// ProgrammaticScrollAnimators and, once assembled, its EventHandler's
/// ScrollManager with the user ScrollAnimators.
struct FrameScrollState {
    units: Weak<crate::frame::FrameUnits>,
    doors: FrameScrollDoors,
    animators: Rc<ProgrammaticScrollAnimatorRegistry>,
    input: RefCell<Option<Rc<FrameScrollInput>>>,
}

impl IFrameScrollInput for FrameScrollState {
    fn Bind(&self) -> Option<Rc<FrameScrollInput>> {
        self.input.borrow().clone()
    }
}

/// Every attached frame's scroll owners, shared weakly with each frame's
/// ScrollManager facts (LocalFrame::BubbleLogicalScrollInParentFrame reaches
/// the parent frame's ScrollManager).
type FrameScrolls = RefCell<Rc<HashMap<InteractionFrameId, Rc<FrameScrollState>>>>;

#[derive(Default)]
pub(crate) struct ScrollingUnit {
    frames: Rc<FrameScrolls>,
}

impl ScrollingUnit {
    /// LocalFrame::DidAttachDocument for the frame's view: the frame's new
    /// Document (the main frame's included) installs its
    /// ProgrammaticScrollAnimators over the frame's doors; the previous
    /// Document's animators and ScrollManager go with it
    /// (EventHandler::Clear's scroll_manager_->Clear(), event_handler.cc:339).
    /// ScheduleAnimation is accepted from the frame's view while the frame
    /// holds `document` (the Document's root node).
    pub(crate) fn InstallFrame(
        &self,
        units: Weak<crate::frame::FrameUnits>,
        doors: FrameScrollDoors,
        document: dom::Node,
    ) -> Rc<dyn IFrameScrollInput> {
        let frame = doors.frame;
        let animators = Rc::new(LocalFrameScrollOwners::ProgrammaticScrollAnimators(
            doors.clone(),
            document,
        ));
        let state = Rc::new(FrameScrollState {
            units,
            doors,
            animators,
            input: RefCell::new(None),
        });
        let previous = Rc::make_mut(&mut self.frames.borrow_mut()).insert(frame, state.clone());
        if let Some(previous) = previous {
            previous.input.take();
        }
        state
    }

    fn State(&self, frame: InteractionFrameId) -> Option<Rc<FrameScrollState>> {
        self.frames.borrow().get(&frame).cloned()
    }

    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId) {
        let state = Rc::make_mut(&mut self.frames.borrow_mut()).remove(&frame);
        if let Some(state) = state {
            // An in-flight input keeps its pair, but no new turn may bind it.
            state.input.take();
        }
    }

    /// ScrollableArea::SetScrollOffset(offset, kProgrammaticScroll, behavior)
    /// on the ScrollableArea of `node` in `frame` (scrollable_area.cc:283-330
    /// ProgrammaticScrollHelper): the frame view's ProgrammaticScrollAnimator
    /// takes the request, animated for a smooth behavior.
    pub fn SetProgrammaticScrollOffset(
        &self,
        frame: InteractionFrameId,
        node: u64,
        offset: gfx::Vector2dF,
        smooth: bool,
        source_type: ScrollSourceType,
    ) {
        let Some(state) = self.State(frame) else {
            return;
        };
        // The completion callback's OnScrollFinished (scrollable_area.cc:
        // 533-541) marks hover dirty through the frame's EventHandler; a
        // frame whose EventHandler is not assembled has seen no mouse yet.
        // A reused frame id must not deliver this completion to a new document.
        let document = Rc::downgrade(&state);
        let completion = Box::new(move |_mode| {
            if let Some(input) = document.upgrade().and_then(|state| state.Bind()) {
                input.ProgrammaticScrollFinished();
            }
        });
        local_frame_scroll::SetProgrammaticScrollOffset(
            &state.doors,
            &state.animators,
            node,
            offset,
            smooth,
            source_type,
            completion,
        );
    }

    /// ProgrammaticScrollAnimator::CancelAnimation for every area of the
    /// frame's view (a user scroll interrupts them).
    pub fn CancelProgrammaticScrolls(&self, frame: InteractionFrameId) {
        if let Some(state) = self.State(frame) {
            state.animators.CancelAll();
        }
    }

    /// EventHandler construction for the frame's current layout viewport
    /// (event_handler.cc:284): a new ScrollManager whose ScrollableAreas
    /// start with fresh ScrollAnimators, replacing the previous view's, and
    /// the wheel manager over it (EventHandler's MouseWheelEventManager).
    /// Retain this pair only while the same layout viewport exists.
    /// `autoscroll` is the Page's AutoscrollController, which
    /// the frame's LayoutObjects reach from LayoutObject::WillBeDestroyed
    /// (layout_object.cc:4086-4091).
    pub(crate) fn EnsureFrameScroll(
        &self,
        frame: InteractionFrameId,
        interaction: &crate::Interaction<'_>,
        autoscroll: Option<&Rc<dyn layout::queries::LayoutAutoscrollController>>,
    ) {
        let Some(state) = self.State(frame) else {
            return;
        };
        if state.units.as_ptr() != Rc::as_ptr(&interaction.units) {
            return;
        }
        let Some(identity) = (*state.doors.host)
            .ReadFrameView(frame, |view| {
                view.layout
                    .Query()
                    .LayoutViewportLogicalScrollArea()
                    .map(|area| area.Identity())
            })
            .ok()
            .flatten()
        else {
            state.input.take();
            return;
        };
        if let Some(current) = state.Bind() {
            if current.LayoutViewportIdentity() == identity {
                return;
            }
            state.input.take();
        }
        // Page::GetAutoscrollController() for the frame's LayoutObjects.
        if let Some(autoscroll) = autoscroll {
            state.doors.host.ApplyLayout(
                frame,
                layout::mutation::LayoutMutation::Scroll(
                    layout::mutation::ScrollMutation::SetAutoscrollController(autoscroll.clone()),
                ),
            );
        }
        let animators = Rc::new(LocalFrameScrollOwners::UserScrollAnimators(
            state.doors.clone(),
        ));
        let scroll_frame = Rc::new(FrameScrollFrame {
            frame,
            units: state.units.clone(),
            scrolls: Rc::downgrade(&self.frames),
            doors: state.doors.clone(),
        });
        let Some(owners) = LocalFrameScrollOwners::new(state.doors.clone(), scroll_frame, animators)
        else {
            return;
        };
        let owners = Rc::new(owners);
        // Layout access can detach or replace this document synchronously.
        if !self
            .State(frame)
            .is_some_and(|live| Rc::ptr_eq(&live, &state))
            || interaction
                .units
                .event_dispatch
                .dispatch_state
                .borrow()
                .is_none()
        {
            return;
        }
        let Some(handling) = interaction.units.Input() else { return };
        let mouse = FrameMouseScrollState::new(owners.clone(), handling.source_input.mouse.clone());
        let features = MouseWheelFeatures {
            fade_in_scrollbar_when_mouse_wheel_may_begin: handling
                .Page()
                .preferences
                .fade_scrollbar_on_wheel_may_begin,
            defer_fade_out_scrollbar_until_mouse_wheel_ended: true,
        };
        let input = Rc::new(FrameScrollInput::new(owners, mouse, features));
        state.input.replace(Some(input));
    }

    /// The frame's user ScrollAnimators (ScrollableArea::GetScrollAnimator).
    pub(crate) fn UserScrollAnimators(
        &self,
        frame: InteractionFrameId,
    ) -> Option<Rc<UserScrollAnimatorRegistry>> {
        Some(self.State(frame)?.Bind()?.Animators().clone())
    }

    /// LocalFrameView::UpdateCompositorScrollAnimations, after PaintClean.
    pub fn UpdateCompositorScrollAnimations(&self) {
        let frames = Rc::clone(&self.frames.borrow());
        for frame in frames.values() {
            frame.animators.UpdateCompositorAnimations();
        }
    }

    pub fn NotifyScrollAnimationFinished(&self, completion: ScrollAnimationCompletion) {
        // The delegate may detach its frame during the completion callback.
        let frames = Rc::clone(&self.frames.borrow());
        for frame in frames.values() {
            if frame.animators.NotifyCompositorAnimation(completion) {
                break;
            }
        }
    }

    /// LocalFrameView::UpdateAnimations for every attached frame:
    /// ProgrammaticScrollAnimator::TickAnimation, then ScrollAnimator::
    /// TickAnimation of the user scrolls (programmatic_scroll_animator.cc,
    /// scroll_animator.cc:248-277). True while any animation still runs and
    /// asks for the next frame.
    pub(crate) fn TickAnimations(&self, now: TimeTicks) -> bool {
        // Pin the same membership for both passes without holding a RefCell
        // borrow across callbacks. A reentrant detach copies only the map.
        let frames = Rc::clone(&self.frames.borrow());
        let mut running = false;
        for state in frames.values() {
            running |= state.animators.TickAnimations(now);
        }
        for state in frames.values() {
            let owners = state.Bind();
            if let Some(owners) = owners {
                running |= owners.TickAnimations(now);
            }
        }
        running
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
    /// Every frame's scroll owners (the unit owns them; held weakly).
    scrolls: Weak<FrameScrolls>,
    doors: FrameScrollDoors,
}

impl FrameScrollFrame {
    fn FrameState(&self, frame: InteractionFrameId) -> Option<Rc<FrameScrollState>> {
        self.scrolls.upgrade()?.borrow().get(&frame).cloned()
    }
}

impl LocalFrameScrollFrame for FrameScrollFrame {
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
        let Some(parent) = self.doors.host.Parent(self.frame) else {
            return false;
        };
        let Some(owners) = self
            .FrameState(parent)
            .and_then(|state| state.Bind())
        else {
            return false;
        };
        // EventHandler::BubblingScroll starts in the owner element in the
        // parent frame. The parent's ScrollManager owns further bubbling.
        let starting_node = self
            .doors
            .host
            .OwnerElement(self.frame)
            .map(|owner| owners.KeyboardScrollNode(owner.Id()));
        owners
            .ScrollManager()
            .BubblingScroll(direction, granularity, starting_node, None, false)
    }

    fn ScrollAnimatorEnabled(&self) -> bool {
        // PaintLayerScrollableArea::ScrollAnimatorEnabled
        // (paint_layer_scrollable_area.cc:751-757): the frame's
        // Settings::GetScrollAnimatorEnabled, in a composited frame whose
        // widget has a BeginFrame source (ChromeClient can schedule).
        (*self.doors.host)
            .ReadFrameView(self.frame, |view| {
                view.page.has_begin_frame_source && view.page.scroll_animator_enabled
            })
            .unwrap_or(false)
    }

    fn ProgrammaticScrollAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        Some(self.FrameState(self.frame)?.animators.clone())
    }

    fn MousePressed(&self) -> bool {
        // EventHandler::MousePressed: the frame's MouseEventManager.
        self.units
            .upgrade()
            .is_some_and(|units| units.Input().is_some_and(|input| input.source_input.mouse.MousePressed()))
    }

    fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>> {
        // Page::GetAutoscrollController (middle click included), the same
        // owner for every frame of the Page.
        let units = self.units.upgrade()?;
        let page = units.Input()?.Page();
        let owner = page.autoscroll_services.borrow().clone()?;
        Some(owner as Rc<dyn ScrollAutoscrollController>)
    }

    fn KeyboardEventManager(&self) -> Option<Rc<dyn ScrollKeyboardEventManager>> {
        // EventHandler's KeyboardEventManager of the frame.
        let units = self.units.upgrade()?;
        let keyboard: Rc<dyn ScrollKeyboardEventManager> =
            units.Input()?.source_input.keyboard.clone();
        Some(keyboard)
    }

    /// ScrollableArea::OnScrollFinished (scrollable_area.cc:1001-1043):
    /// `GetLayoutBox()->GetFrame()->LocalFrameRoot().GetEventHandler().
    /// MarkHoverStateDirty()` (event_handler.cc MarkHoverStateDirty →
    /// MouseEventManager::MarkHoverStateDirty), and the local root's view
    /// schedules the frame that recomputes it
    /// (LocalFrameView::RunPostLifecycleSteps →
    /// EventHandler::RecomputeMouseHoverStateIfNeeded).
    fn MarkHoverStateDirty(&self) {
        let root = self.doors.host.Root();
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let Some(handling) = units.Input().and_then(|input| input.Page().Frame(root)) else {
            return;
        };
        handling.source_input.mouse.MarkHoverStateDirty();
        self.doors.scheduler.ScheduleVisualUpdate(root);
    }
}

/// LocalFrameView::ScrollableAreas (local_frame_view.h scrollable_areas_) for
/// GestureManager's gesture-start animation cancellation
/// (gesture_manager.cc:216-224): the frame view's registered areas, read from
/// the frame's FrameView, with the frame's user ScrollAnimators.
struct FrameViewScrollableAreas {
    units: Weak<crate::frame::FrameUnits>,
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
            .Input()
            .map(|input| input.Animators().clone());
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
    mouse: Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
}

impl FrameMouseScrollState {
    pub(crate) fn new(
        owners: Rc<LocalFrameScrollOwners>,
        mouse: Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
    ) -> Rc<dyn EventHandlerMouseScrollState> {
        Rc::new(Self {
            owners,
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
