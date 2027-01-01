// Rechrom glue, not a Chromium class. Blink's LocalFrame owns its
// EventHandler, whose ScrollManager and MouseWheelEventManager reach the
// frame's LayoutObjects and ScrollableAreas (each with its ScrollAnimator)
// directly. Here one owner per LocalFrame holds those translated managers and
// resolves their Node / LayoutBox / ScrollableArea members against the
// frame's live LayoutEngine: read through the frame's borrowed FrameView, and
// lent mutably by the frame's FrameHost only for the scroll sources that
// change a ScrollableArea (`FrameHost::WithLayoutMut`). No containing-block
// tree, offset or animator state is copied; each method enters the native
// Layout scope once.
//
// What the managers produce is applied where Blink applies it, through the
// frame's own doors: committed offsets go to ScrollableArea::SetScrollOffset
// (`FrameHost::SetScrollOffset`), a ScrollAnimator's animation-frame request
// to ScrollAnimatorBase::RegisterAndScheduleAnimation
// (`FrameScheduler::RequestAnimationFrame`), a snap position to the frame
// view's ProgrammaticScrollAnimator (`SetProgrammaticScrollOffset`) and the
// hover-state invalidation after a scroll ends to the local root's
// EventHandler (ScrollableArea::OnScrollFinished →
// EventHandler::MarkHoverStateDirty).
//
// Source: third_party/blink/renderer/core/input/scroll_manager.cc:201-342
// Source: third_party/blink/renderer/core/input/event_handler.cc:284-289

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::Arc,
};

use gfx::PointF;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use layout::{
    queries::{NativeAutoscrollLayout, NativeLogicalScrollArea, NativeLogicalScrollingArea, NativeWheelScrollableArea},
    values::{NativeLayoutSnapPlan, NativeLogicalScrollBoxFacts, NativeLogicalScrollNodeFacts, NativeScrollCompletionMode, NativeScrollFinishedPlan, NativeSnapAnimationState, NativeUserScrollAnimationRequest, NativeUserScrollAnimationState, NativeUserScrollAreaFacts, NativeUserScrollGranularity, NativeUserScrollPlan},
};
use interaction_hit_testing::frame::{FrameHost, FrameScheduler, InteractionFrameId};
/// base::TimeTicks in the compositor clock domain the user ScrollAnimators
/// tick in (scroll_animation::TimeTicks).
pub use scroll_animation::TimeTicks;

use crate::cc::trees::scroll_source_type::ScrollSourceType;
use crate::core::input::{
    event_handler::{EventHandlerMouseScrollState, EventHandlerScrollRouting},
    mouse_wheel_event_manager::{MouseWheelEventManagerContext, MouseWheelFeatures},
    root_frame_viewport::RootFrameViewport,
    scroll_manager::{
        ScrollAutoscrollController, ScrollCompletion, ScrollCompletionMode, ScrollDirection,
        ScrollDirectionPhysical, ScrollFrameFacts, ScrollGranularity, ScrollKeyboardEventManager,
        ScrollLayoutBoxFacts, ScrollLayoutBoxRef, ScrollManager, ScrollNode, ScrollNodeFacts,
        ScrollNodeRef, ScrollOffsetMutation, ScrollableArea, ScrollableAreaFacts,
        ScrollableAreaRef, SnapScrollKind, UserScrollRequest,
    },
};
use crate::core::scroll::programmatic_scroll_animator::{
    ProgrammaticCompositorAnimation, ProgrammaticScrollAnimationToken,
    ProgrammaticScrollAnimatorRegistry, ProgrammaticScrollAnimatorSink, ProgrammaticScrollOffset,
    ProgrammaticScrollRequest,
};
use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use crate::core::scroll::scroll_animator::{
    UserScrollAnimatedOffset, UserScrollAnimationRequest, UserScrollAnimationRoute,
    UserScrollAnimationStart, UserScrollAnimationToken, UserScrollAnimatorRegistry,
};
use crate::core::scroll::scroll_types::ScrollConsumption;

/// The frame's own doors its scroll owners use: its identity, the frame
/// tree's FrameHost (FrameView reads, the lent LayoutEngine,
/// ScrollableArea::SetScrollOffset) and its FrameScheduler (the compositor
/// clock and animation-frame requests). Blink's ScrollableAreas reach them as
/// LocalFrame / LocalFrameView / ChromeClient members.
#[derive(Clone)]
pub struct FrameScrollDoors {
    pub frame: InteractionFrameId,
    pub host: Rc<dyn FrameHost>,
    pub scheduler: Rc<dyn FrameScheduler>,
}

impl FrameScrollDoors {
    /// A read of the frame's LayoutView through its FrameView. None while
    /// the frame has no view to lend.
    fn Layout<T>(&self, query: impl FnOnce(&dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        (*self.host).ReadFrameView(self.frame, |view| query(view.layout)).ok()
    }

    /// The frame's LayoutEngine lent mutably (scroll sources).
    fn LayoutMut<T>(&self, query: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        (*self.host).MutateLayout(self.frame, query)
    }

    /// ScrollableArea::SetScrollOffset with PaintLayerScrollableArea::
    /// UpdateScrollOffset's scroll event (scrollable_area.cc,
    /// paint_layer_scrollable_area.cc).
    fn SetScrollOffset(&self, mutation: ScrollOffsetMutation) {
        self.host.SetScrollOffset(self.frame, mutation);
    }

    /// ScrollAnimatorBase::RegisterAndScheduleAnimation's
    /// ChromeClient::ScheduleAnimation: the next BeginFrame ticks the
    /// frame's animators.
    fn RequestAnimationFrame(&self) {
        self.scheduler.RequestAnimationFrame(self.frame);
    }
}

/// ScrollableArea::SetScrollOffset(offset, kProgrammaticScroll, behavior)
/// (scrollable_area.cc:283-330 ProgrammaticScrollHelper): the frame view's
/// ProgrammaticScrollAnimator for the node's ScrollableArea takes the
/// request, animated for a smooth behavior. The resident
/// PaintLayerScrollableArea, the offset's only owner, supplies the current
/// offset and element; a node without a scrollable area takes nothing.
pub fn SetProgrammaticScrollOffset(
    doors: &FrameScrollDoors,
    animators: &ProgrammaticScrollAnimatorRegistry,
    node_id: u64,
    offset: gfx::Vector2dF,
    smooth: bool,
    source_type: ScrollSourceType,
    completion: crate::core::scroll::scrollable_area::ScrollCallback,
) {
    // A node no longer in the frame's Document has no ScrollableArea to
    // scroll (its animator died with it).
    let connected = (*doors.host)
        .ReadFrameView(doors.frame, |view| view.dom.GetDocument().FindNodeById(node_id).is_some())
        .unwrap_or(false);
    if !connected {
        return;
    }
    let resident = doors.LayoutMut(|engine| {
        let element = engine
            .ScrollMut()
            .NativeScrollSource(node_id)
            .and_then(|mut source| source.ScrollElementIdentity())?;
        let current = engine.Scroll().ScrollOffset(node_id).unwrap_or_default();
        Some((element, gfx::Vector2dF::new(current.x as f32, current.y as f32)))
    });
    let Some((element, current_offset)) = resident.flatten() else {
        return;
    };
    // ScrollableArea::InitiateScrollAnimation (scrollable_area.cc:526-531).
    // A no-op cancels the previous animation. Scheduling a curve here could
    // restore the old position after a compositor scroll has started.
    if current_offset == offset {
        animators.Cancel(element);
        return;
    }
    let request = ProgrammaticScrollRequest {
        node_id,
        element,
        current_offset,
        target_offset: offset,
        source_type,
    };
    // The lent LayoutEngine is released before the animator applies an
    // offset through FrameHost::SetScrollOffset.
    // ScrollableArea::InitiateScrollAnimation (scrollable_area.cc:533-571):
    // the completion callback (OnScrollFinished) runs when the animation
    // ends, or at once after a scroll without animation.
    let animator = animators.GetOrCreate(element);
    if smooth {
        animator.AnimateToOffset(request, Some(completion));
    } else {
        animator.ScrollToOffsetWithoutAnimation(request);
        completion(crate::core::scroll::scrollable_area::ScrollCompletionMode::kFinished);
    }
}

/// The frame facts and Interaction-owned owners ScrollManager reads through
/// LocalFrame / Page (scroll_manager.cc:47-65,204,216,262-266,294-311;
/// ScrollAnimatorBase enablement): computed by the Interaction facade from
/// the frame's own units, its FrameView and its frame tree, never by the
/// embedder.
// Kept: Blink LocalFrame / EventHandler managers ScrollManager reaches (scroll_manager.cc), impl in interaction (scrolling_unit).
pub trait LocalFrameScrollFrame {
    /// ScrollAnimatorBase is enabled when the frame's widget has a BeginFrame
    /// source (Settings::ScrollAnimatorEnabled in a composited frame).
    fn ScrollAnimatorEnabled(&self) -> bool;
    /// The frame view's ProgrammaticScrollAnimators (ScrollingUnit, C7a).
    fn ProgrammaticScrollAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>>;
    /// EventHandler::MousePressed (scroll_manager.cc:216).
    fn MousePressed(&self) -> bool;
    /// Page::GetAutoscrollController (scroll_manager.cc:47-65).
    fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>>;
    /// EventHandler's KeyboardEventManager (scroll_manager.cc:294-311).
    fn KeyboardEventManager(&self) -> Option<Rc<dyn ScrollKeyboardEventManager>>;
    /// Document::FocusedElement (scroll_manager.cc:204).
    fn FocusedNodeId(&self) -> Option<u64>;
    /// LocalFrame::BubbleLogicalScrollInParentFrame (scroll_manager.cc:262-266,
    /// local_frame.cc): the parent frame's EventHandler::BubblingScroll from
    /// the frame's owner element. False for the main frame.
    fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: ScrollDirection,
        granularity: ScrollGranularity,
    ) -> bool;
    /// ScrollableArea::OnScrollFinished (scrollable_area.cc:1001-1043):
    /// `GetLayoutBox()->GetFrame()->LocalFrameRoot().GetEventHandler().
    /// MarkHoverStateDirty()`.
    fn MarkHoverStateDirty(&self);
}

/// One LocalFrame's scroll owners: the translated ScrollManager, the
/// RootFrameViewport over its layout viewport and the user ScrollAnimators of
/// its ScrollableAreas.
pub struct LocalFrameScrollOwners {
    manager: Rc<ScrollManager>,
    owner: Rc<FrameScrollOwner>,
    root_frame_viewport: Rc<RootFrameViewport>,
}

/// One attachment to a LocalFrame document, independent of its reusable
/// frame id. A frame without a LayoutView has no native input yet.
// Kept: embedder service returned by IScrollingEngine::Attach, native impl in interaction (FrameScrollState).
pub trait IFrameScrollInput: 'static {
    fn Bind(&self) -> Option<Rc<FrameScrollInput>>;

    /// EventHandler's wheel latch belongs to the current viewport. A
    /// document query must respect the same binding as wheel dispatch.
    fn HasRetainedWheelTarget(&self) -> bool {
        self.Bind()
            .is_some_and(|input| input.Routing().GetMouseWheelEventManager().HasWheelTarget())
    }

    /// EventHandler::Clear (event_handler.cc:342). Keep the pair alive
    /// across any callbacks triggered by fading the old target's scrollbars.
    fn ClearRetainedWheelTarget(&self) {
        if let Some(input) = self.Bind() {
            input.Routing().GetMouseWheelEventManager().Clear();
        }
    }
}

/// EventHandler's scroll members for one viewport (event_handler.cc:284).
/// The latch always uses the same ScrollManager as keyboard and mouse. A
/// turn keeps this pair alive across reentry without retaining a layout view.
pub struct FrameScrollInput {
    owners: Rc<LocalFrameScrollOwners>,
    routing: Rc<EventHandlerScrollRouting>,
}

impl FrameScrollInput {
    pub fn new(
        owners: Rc<LocalFrameScrollOwners>,
        mouse: Rc<dyn EventHandlerMouseScrollState>,
        features: MouseWheelFeatures,
    ) -> Self {
        let routing = owners.LocalRootWheelEventHandler(mouse, features);
        Self { owners, routing }
    }

    pub fn Routing(&self) -> &Rc<EventHandlerScrollRouting> {
        &self.routing
    }

    pub fn ScrollManager(&self) -> Rc<ScrollManager> {
        self.owners.ScrollManager()
    }

    pub fn KeyboardScrollNode(&self, node_id: u64) -> ScrollNodeRef {
        self.owners.KeyboardScrollNode(node_id)
    }

    pub fn LayoutViewportIdentity(&self) -> usize {
        self.owners.LayoutViewportIdentity()
    }

    pub fn Animators(&self) -> &Rc<UserScrollAnimatorRegistry> {
        self.owners.Animators()
    }

    pub fn TickAnimations(&self, now: TimeTicks) -> bool {
        self.owners.TickAnimations(now)
    }

    pub fn ProgrammaticScrollFinished(&self) {
        self.owners.ProgrammaticScrollFinished();
    }
}

struct FrameScrollOwner {
    doors: FrameScrollDoors,
    frame: Rc<dyn LocalFrameScrollFrame>,
    animators: Rc<UserScrollAnimatorRegistry>,
    // The frame owns the root viewport. Its layout area points back here.
    root_frame_viewport: OnceCell<Weak<RootFrameViewport>>,
    areas: RefCell<HashMap<usize, Weak<FrameScrollableArea>>>,
    wheel_areas: RefCell<HashMap<usize, Rc<FrameWheelScrollableArea>>>,
}

impl FrameScrollOwner {
    fn Layout<T>(&self, query: impl FnOnce(&dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        self.doors.Layout(query)
    }

    fn LayoutMut<T>(&self, query: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        self.doors.LayoutMut(query)
    }

    fn WithAutoscroll<T>(
        &self,
        layout: &NativeAutoscrollLayout,
        query: impl FnOnce(&layout::queries::NativeAutoscrollSource<'_>) -> T,
    ) -> Option<T> {
        self.LayoutMut(|engine| {
            let source = engine
                .ScrollMut()
                .NativeAutoscrollSource(layout, Default::default())?;
            Some(query(&source))
        })?
    }

    fn WithUserScroll<T>(
        &self,
        area: &NativeLogicalScrollArea,
        query: impl FnOnce(&mut layout::queries::NativeUserScrollSource<'_>) -> T,
    ) -> Option<T> {
        self.LayoutMut(|engine| {
            let mut source = engine.ScrollMut().NativeUserScrollSource(area)?;
            Some(query(&mut source))
        })?
    }

    fn LayoutForNode(&self, node_id: u64) -> Option<NativeAutoscrollLayout> {
        self.Layout(|engine| engine.Scroll().LogicalScrollLayoutFor(node_id))?
    }

    fn Node(self: &Rc<Self>, layout: NativeAutoscrollLayout) -> ScrollNodeRef {
        Rc::new(FrameScrollNode {
            owner: self.clone(),
            layout,
        })
    }

    fn Box(self: &Rc<Self>, layout: NativeAutoscrollLayout) -> ScrollLayoutBoxRef {
        Rc::new(ScrollLayoutBox {
            owner: self.clone(),
            layout,
        })
    }

    fn NativeArea(self: &Rc<Self>, area: NativeLogicalScrollArea) -> Rc<FrameScrollableArea> {
        let identity = area.Identity();
        if let Some(existing) = self.areas.borrow().get(&identity).and_then(Weak::upgrade) {
            return existing;
        }
        let wrapper = Rc::new(FrameScrollableArea {
            owner: self.clone(),
            area,
        });
        self.areas
            .borrow_mut()
            .insert(identity, Rc::downgrade(&wrapper));
        wrapper
    }

    fn Area(self: &Rc<Self>, area: NativeLogicalScrollArea) -> ScrollableAreaRef {
        self.NativeArea(area)
    }

    fn WheelArea(self: &Rc<Self>, area: NativeWheelScrollableArea) -> Rc<FrameWheelScrollableArea> {
        let identity = area.Identity();
        if let Some(existing) = self.wheel_areas.borrow().get(&identity) {
            return existing.clone();
        }
        let wrapper = Rc::new(FrameWheelScrollableArea { area });
        // Strong retention is intentional: MouseWheelEventManager stores
        // deferred fade owners as Weak across the complete wheel sequence.
        self.wheel_areas
            .borrow_mut()
            .insert(identity, wrapper.clone());
        wrapper
    }

    fn WheelScrollableAreas(
        &self,
        target_node_id: u64,
    ) -> Box<dyn Iterator<Item = NativeWheelScrollableArea>> {
        self.Layout(|engine| {
            Box::new(engine.Query().WheelScrollableAreaTraversal(target_node_id))
                as Box<dyn Iterator<Item = NativeWheelScrollableArea>>
        })
        .unwrap_or_else(|| Box::new(std::iter::empty()))
    }

    // Source: scroll_animator.cc:68-82 (ScrollAnimator state the snap and
    // user-scroll planning reads).
    fn UserAnimationState(&self, area: &NativeLogicalScrollArea) -> NativeUserScrollAnimationState {
        let snapshot = self
            .animators
            .GetOrCreate(area.Identity(), self.frame.ScrollAnimatorEnabled())
            .Snapshot();
        NativeUserScrollAnimationState {
            enabled: snapshot.enabled,
            has_running_animation: snapshot.has_running_animation,
            desired_target_offset: snapshot.desired_target_offset,
        }
    }

    fn SnapAnimationState(&self, area: &NativeLogicalScrollArea) -> NativeSnapAnimationState {
        let user = self.UserAnimationState(area);
        let scroll_element_id = area.GetScrollElementId();
        let programmatic_target = self
            .frame
            .ProgrammaticScrollAnimators()
            .and_then(|animators| animators.TargetForElement(scroll_element_id));
        NativeSnapAnimationState {
            scroll_element_id,
            has_running_animation: user.has_running_animation,
            programmatic_target,
        }
    }

    fn CancelProgrammaticAnimation(&self, area: &NativeLogicalScrollArea) {
        if let Some(animators) = self.frame.ProgrammaticScrollAnimators() {
            animators.Cancel(area.GetScrollElementId());
        }
    }

    // Source: scrollable_area.cc:283-330 (SnapForDirection → the snap
    // position is scrolled to with the area's scroll-behavior, through the
    // frame view's ProgrammaticScrollAnimator).
    fn ApplySnapPlan(&self, area: &NativeLogicalScrollArea, plan: NativeLayoutSnapPlan) {
        if plan.cancel_user_animation {
            self.animators.Cancel(area.Identity());
        }
        if plan.cancel_programmatic_animation {
            self.CancelProgrammaticAnimation(area);
        }
        if let Some(request) = plan.request {
            if let Some(animators) = self.frame.ProgrammaticScrollAnimators() {
                // OnScrollFinished's MarkHoverStateDirty (scrollable_area.cc:
                // 533-541,1183-1187).
                let frame = self.frame.clone();
                let completion: crate::core::scroll::scrollable_area::ScrollCallback =
                    Box::new(move |_mode| frame.MarkHoverStateDirty());
                SetProgrammaticScrollOffset(
                    &self.doors,
                    &animators,
                    request.node_id,
                    request.offset,
                    request.behavior
                        == layout_style::style::scroll_enums::mojom::blink::ScrollBehavior::kSmooth,
                    request.source_type,
                    completion,
                );
            }
        }
    }

    fn ApplyImmediateUserScrollActions(
        &self,
        area: &NativeLogicalScrollArea,
        cancel_programmatic_animation: bool,
        finish_previous_animation: bool,
    ) {
        if cancel_programmatic_animation {
            self.CancelProgrammaticAnimation(area);
        }
        if finish_previous_animation {
            self.animators.Cancel(area.Identity());
        }
    }

    // Source: scroll_animator.cc:93-160 (ScrollAnimator::UserScroll's
    // animated branch).
    fn StartUserScrollAnimation(
        &self,
        area: &NativeLogicalScrollArea,
        request: NativeUserScrollAnimationRequest,
        completion: ScrollCompletion,
    ) -> Result<(), ScrollCompletion> {
        let animator = self
            .animators
            .GetOrCreate(area.Identity(), self.frame.ScrollAnimatorEnabled());
        let Some(current_offset) = self.WithUserScroll(area, |source| source.GetScrollOffset())
        else {
            return Err(completion);
        };
        let granularity = match request.granularity {
            NativeUserScrollGranularity::PrecisePixel => ScrollGranularity::kScrollByPrecisePixel,
            NativeUserScrollGranularity::Pixel => ScrollGranularity::kScrollByPixel,
            NativeUserScrollGranularity::Line => ScrollGranularity::kScrollByLine,
            NativeUserScrollGranularity::Page => ScrollGranularity::kScrollByPage,
            NativeUserScrollGranularity::Document => ScrollGranularity::kScrollByDocument,
        };
        // The frame's FrameScheduler clock in the compositor time domain.
        let Some(now) = self.doors.scheduler.AnimationTime() else {
            return Err(completion);
        };
        animator
            .StartOrUpdate(
                UserScrollAnimationRequest {
                    node_id: request.node_id,
                    scroll_element_id: request.scroll_element_id,
                    source_type: request.source_type,
                    granularity,
                    current_offset,
                    target_offset: request.target_offset,
                },
                now,
                completion,
            )
            .map(|_| ())
    }

    // Source: scrollable_area.cc:1001-1043 (ScrollableArea::OnScrollFinished
    // marks the local root's hover state dirty).
    fn ApplyScrollFinished(&self, plan: &NativeScrollFinishedPlan) {
        // A finished scroll of a node's area leaves the hover state to
        // recompute (the hovered node may have moved under the pointer).
        if plan.mark_hover_state_dirty || plan.node_id.is_some() {
            self.frame.MarkHoverStateDirty();
        }
    }
}

/// The ScrollAnimators' ScrollableArea / animation-host edge: offsets go to
/// the frame's ScrollableArea::SetScrollOffset and frame requests to its
/// FrameScheduler.
pub struct UserScrollAnimatorSink {
    doors: FrameScrollDoors,
}

impl UserScrollAnimatorSink {
    // Source: scroll_animator.cc:303-315. This embedding samples user scroll
    // animations on the document sequence: the animation is registered there
    // and a frame is requested.
    pub fn StartOrUpdate(
        &self,
        _request: UserScrollAnimationStart,
    ) -> Option<UserScrollAnimationRoute> {
        self.doors.RequestAnimationFrame();
        Some(UserScrollAnimationRoute::MainThread)
    }

    pub fn Cancel(&self, _area_identity: usize, _token: UserScrollAnimationToken) {}

    // Source: scroll_animator.cc:248-277 (TickAnimation → ScrollOffsetChanged).
    pub fn ApplyOffset(&self, mutation: UserScrollAnimatedOffset) {
        let Some(node_id) = mutation.node_id else {
            return;
        };
        self.doors.SetScrollOffset(ScrollOffsetMutation {
            node_id,
            offset: mutation.offset,
            scroll_type: ScrollType::kUser,
        });
    }

    pub fn RequestAnimationFrame(&self, _area_identity: usize) {
        self.doors.RequestAnimationFrame();
    }
}

/// The ProgrammaticScrollAnimators' ScrollableArea / animation-host edge:
/// offsets go to the frame's ScrollableArea::SetScrollOffset and frame
/// requests to its FrameScheduler, synchronously at the point the animator
/// calls them.
struct FrameProgrammaticScrollAnimatorSink {
    /// The frame view the animators belong to and the Document (its root
    /// node) they were installed for.
    doors: FrameScrollDoors,
    document: dom::Node,
}

impl FrameProgrammaticScrollAnimatorSink {
    /// PaintLayerScrollableArea::ScheduleAnimation's acceptance
    /// (`if (ChromeClient* client = GetChromeClient()) {
    /// client->ScheduleAnimation(...); return true; } return false;`): true
    /// while the animators' Document is still the frame's current one in a
    /// widget that has a BeginFrame source; false selects the animator's
    /// immediate-scroll fallback (the previous Document's ScrollableAreas no
    /// longer have a ChromeClient).
    fn CanScheduleAnimation(&self) -> bool {
        (*self.doors.host)
            .ReadFrameView(self.doors.frame, |view| {
                view.dom.GetDocument().RootHandle() == self.document && view.page.has_begin_frame_source
            })
            .unwrap_or(false)
    }
}

impl ProgrammaticScrollAnimatorSink for FrameProgrammaticScrollAnimatorSink {
    // Source: ScrollableArea::RegisterForAnimation + ScheduleAnimation
    // (programmatic_scroll_animator.cc AnimateToOffset / TickAnimation).
    fn ScheduleAnimation(&self) -> bool {
        if !self.CanScheduleAnimation() {
            return false;
        }
        self.doors.RequestAnimationFrame();
        true
    }

    // ProgrammaticScrollAnimator::UpdateCompositorAnimations and
    // ScrollAnimatorCompositorCoordinator::AddAnimation. Only cc samples
    // an admitted curve. It picks the active scroll position at activation.
    fn AddCompositorAnimation(&self, mut animation: ProgrammaticCompositorAnimation) -> bool {
        use scroll_animation::compositor_mutation::ScrollAnimationMutation as M;
        let request = animation.request;
        let host = &self.doors.host;
        let Some(timeline) = host.ScrollAnimationTimeline(request.element) else {
            return false;
        };
        let origin = self.doors.LayoutMut(|engine| {
            let mut source = engine.ScrollMut().NativeScrollSource(request.node_id)?;
            if source.ScrollElementIdentity()? != request.element {
                return None;
            }
            source.ScrollOffsetToPosition(gfx::Vector2dF::default())
        });
        let Some(Some(origin)) = origin else { return false };
        animation.curve.ApplyAdjustment(scroll_animation::Vector2dF::new(origin.x(), origin.y()));
        let token = animation.token;
        let element = scroll_snap::ElementId::new(request.element.GetInternalValue());
        host.ApplyScrollAnimation(M::Create { animation: token.animation });
        host.ApplyScrollAnimation(M::Attach { animation: token.animation, timeline, element });
        host.ApplyScrollAnimation(M::AddKeyframeModel {
            animation: token.animation,
            model: token.model,
            group: token.group,
            curve: animation.curve,
            start: scroll_animation::TimeTicks::default(),
        });
        true
    }

    fn MainThreadTakeoverOffset(&self, request: ProgrammaticScrollRequest) -> Option<gfx::Vector2dF> {
        if self.doors.host.ScrollAnimationTimeline(request.element).is_some() {
            return None;
        }
        let offset = self.doors.Layout(|engine| engine.Scroll().ScrollOffset(request.node_id))??;
        Some(gfx::Vector2dF::new(offset.x as f32, offset.y as f32))
    }

    fn RemoveCompositorAnimation(
        &self,
        element: foundation::CompositorElementId,
        token: ProgrammaticScrollAnimationToken,
    ) {
        use scroll_animation::compositor_mutation::ScrollAnimationMutation as M;
        self.doors.host.ApplyScrollAnimation(M::RemoveKeyframeModel {
            animation: token.animation,
            model: token.model,
            element: scroll_snap::ElementId::new(element.GetInternalValue()),
            drop_scroll_delta_if_interrupted: true,
        });
        self.doors.host.ApplyScrollAnimation(M::Dispose { animation: token.animation });
    }

    // Source: ProgrammaticScrollAnimator::TickAnimation /
    // ScrollToOffsetWithoutAnimation → ScrollOffsetChanged(kProgrammatic).
    fn ApplyOffset(&self, offset: ProgrammaticScrollOffset) {
        self.doors.SetScrollOffset(ScrollOffsetMutation {
            node_id: offset.node_id,
            offset: offset.offset,
            scroll_type: ScrollType::kProgrammatic,
        });
    }
}

struct FrameScrollNode {
    owner: Rc<FrameScrollOwner>,
    layout: NativeAutoscrollLayout,
}

/// DOM nodes without a LayoutObject still participate in ScrollManager's
/// focused-node ordering. The source manager sees the Node first, observes the
/// absent LayoutObject, then falls back to the layout viewport; it must not be
/// handed the viewport as though that were the focused node.
// Source: scroll_manager.cc:204-218.
struct NonLayoutScrollNode {
    node_id: u64,
}

impl ScrollNode for NonLayoutScrollNode {
    fn Facts(&self) -> ScrollNodeFacts {
        ScrollNodeFacts {
            dom_node_id: self.node_id,
            has_layout_object: false,
            is_element: false,
            is_effective_root_scroller: false,
            document_is_in_main_frame: true,
        }
    }

    fn EnclosingBox(&self) -> Option<ScrollLayoutBoxRef> {
        None
    }

    fn LayoutBox(&self) -> Option<ScrollLayoutBoxRef> {
        None
    }

    fn LayoutBoxForScrolling(&self) -> Option<ScrollLayoutBoxRef> {
        None
    }
}

impl ScrollNode for FrameScrollNode {
    fn Facts(&self) -> ScrollNodeFacts {
        let facts = self
            .owner
            .WithAutoscroll(&self.layout, |source| source.LogicalScrollNodeFacts())
            .flatten()
            .expect("retained logical-scroll node remains attached");
        NodeFacts(facts)
    }

    fn EnclosingBox(&self) -> Option<ScrollLayoutBoxRef> {
        self.owner
            .WithAutoscroll(&self.layout, |source| source.EnclosingBox())
            .flatten()
            .map(|layout| self.owner.Box(layout))
    }

    fn LayoutBox(&self) -> Option<ScrollLayoutBoxRef> {
        self.owner
            .WithAutoscroll(&self.layout, |source| source.LogicalLayoutBox())
            .flatten()
            .map(|layout| self.owner.Box(layout))
    }

    fn LayoutBoxForScrolling(&self) -> Option<ScrollLayoutBoxRef> {
        self.owner
            .WithAutoscroll(&self.layout, |source| source.LayoutBoxForScrolling())
            .flatten()
            .map(|layout| self.owner.Box(layout))
    }
}

fn NodeFacts(facts: NativeLogicalScrollNodeFacts) -> ScrollNodeFacts {
    ScrollNodeFacts {
        dom_node_id: facts.node_id,
        has_layout_object: true,
        is_element: facts.is_element,
        is_effective_root_scroller: facts.is_effective_root_scroller,
        document_is_in_main_frame: facts.document_is_in_main_frame,
    }
}

/// ScrollManager's LayoutBox member (scroll_manager.cc:109-198,241): the
/// frame's live LayoutBox, resolved against the lent LayoutEngine per call.
pub struct ScrollLayoutBox {
    owner: Rc<FrameScrollOwner>,
    layout: NativeAutoscrollLayout,
}

impl ScrollLayoutBox {
    pub fn Facts(&self) -> ScrollLayoutBoxFacts {
        let facts = self
            .owner
            .WithAutoscroll(&self.layout, |source| source.LogicalScrollBoxFacts())
            .expect("retained logical-scroll layout remains attached");
        BoxFacts(facts)
    }

    pub fn Node(&self) -> Option<ScrollNodeRef> {
        self.owner
            .WithAutoscroll(&self.layout, |source| source.LogicalNode())
            .flatten()
            .map(|layout| self.owner.Node(layout))
    }

    pub fn ContainingBlock(&self) -> Option<ScrollLayoutBoxRef> {
        self.owner
            .WithAutoscroll(&self.layout, |source| source.ContainingBlock())
            .flatten()
            .map(|layout| self.owner.Box(layout))
    }

    pub fn ScrollableArea(&self) -> Option<ScrollableAreaRef> {
        self.owner
            .WithAutoscroll(&self.layout, |source| source.LogicalScrollableArea())
            .flatten()
            .map(|area| self.owner.Area(area))
    }

    // Source: scroll_manager.cc:241 (ScrollableArea::GetForScrolling).
    pub fn AreaForScrolling(&self) -> Option<ScrollableAreaRef> {
        match self
            .owner
            .WithAutoscroll(&self.layout, |source| source.LogicalAreaForScrolling())
            .flatten()?
        {
            NativeLogicalScrollingArea::Area(area) => Some(self.owner.Area(area)),
            NativeLogicalScrollingArea::RootFrame => {
                Some(self.owner.root_frame_viewport.get()?.upgrade()?.AsScrollableArea())
            }
        }
    }
}

fn BoxFacts(facts: NativeLogicalScrollBoxFacts) -> ScrollLayoutBoxFacts {
    ScrollLayoutBoxFacts {
        is_horizontal_writing_mode: facts.is_horizontal_writing_mode,
        is_flipped_blocks_writing_mode: facts.is_flipped_blocks_writing_mode,
        is_global_root_scroller: facts.is_global_root_scroller,
        is_layout_view: facts.is_layout_view,
        overscroll_behavior_x: facts.overscroll_behavior_x,
        overscroll_behavior_y: facts.overscroll_behavior_y,
    }
}

pub struct FrameScrollableArea {
    owner: Rc<FrameScrollOwner>,
    area: NativeLogicalScrollArea,
}

impl FrameScrollableArea {
    fn NativeFacts(&self) -> NativeUserScrollAreaFacts {
        self.owner
            .WithUserScroll(&self.area, |source| source.Facts())
            .expect("retained logical ScrollableArea remains attached")
    }
}

impl ScrollableArea for FrameScrollableArea {
    fn Facts(&self) -> ScrollableAreaFacts {
        let facts = self.NativeFacts();
        ScrollableAreaFacts {
            node_id: facts
                .node_id
                .expect("logical ScrollableArea in the DOM scroll chain owns a node"),
            scroll_element_id: facts.scroll_element_id,
            user_input_scrollable_horizontal: facts.user_input_scrollable_horizontal,
            user_input_scrollable_vertical: facts.user_input_scrollable_vertical,
            scrollable_horizontal: facts.scrollable_horizontal,
            scrollable_vertical: facts.scrollable_vertical,
            is_root_frame_viewport: facts.is_root_frame_viewport,
            scroll_affects_layout_viewport: facts.scroll_affects_layout_viewport,
            scroll_animator_enabled: self.owner.UserAnimationState(&self.area).enabled,
        }
    }

    fn SnapScroll(
        &self,
        kind: SnapScrollKind,
        direction: ScrollDirectionPhysical,
    ) -> bool {
        use layout::values::NativeUserSnapScrollKind;
        let kind = match kind {
            SnapScrollKind::Direction => NativeUserSnapScrollKind::Direction,
            SnapScrollKind::Page => NativeUserSnapScrollKind::Page,
            SnapScrollKind::Document => NativeUserSnapScrollKind::Document,
        };
        let direction = match direction {
            ScrollDirectionPhysical::kScrollUp => foundation::PhysicalDirection::kUp,
            ScrollDirectionPhysical::kScrollDown => foundation::PhysicalDirection::kDown,
            ScrollDirectionPhysical::kScrollLeft => foundation::PhysicalDirection::kLeft,
            ScrollDirectionPhysical::kScrollRight => foundation::PhysicalDirection::kRight,
        };
        let line_step = crate::cc::input::scroll_utils::kPixelsPerLineStep as f32;
        let animation = self.owner.SnapAnimationState(&self.area);
        let Some((handled, plan)) = self.owner.WithUserScroll(&self.area, |source| {
            source.PlanSnapForUserScroll(kind, direction, line_step, animation)
        }) else {
            return false;
        };
        self.owner.ApplySnapPlan(&self.area, plan);
        handled
    }

    fn UserScroll(
        &self,
        request: UserScrollRequest,
        completion: ScrollCompletion,
    ) -> ScrollConsumption {
        let granularity = NativeGranularity(request.granularity);
        let animation = self.owner.UserAnimationState(&self.area);
        let Some(plan) = self.owner.WithUserScroll(&self.area, |source| {
            source.UserScroll(granularity, request.delta, request.source_type, animation)
        }) else {
            completion(ScrollCompletionMode::kInterruptedByScroll);
            return ScrollConsumption::new(false, false, request.delta.x(), request.delta.y());
        };
        match plan {
            NativeUserScrollPlan::Completed {
                consumption,
                completion: mode,
                committed_offset,
                cancel_programmatic_animation,
                finish_previous_animation,
            } => {
                self.owner.ApplyImmediateUserScrollActions(
                    &self.area,
                    cancel_programmatic_animation,
                    finish_previous_animation,
                );
                if let (Some(node_id), Some(offset)) =
                    (self.NativeFacts().node_id, committed_offset)
                {
                    // ScrollableArea::SetScrollOffset(kUserScroll).
                    self.owner.doors.SetScrollOffset(ScrollOffsetMutation {
                        node_id,
                        offset,
                        scroll_type: ScrollType::kUser,
                    });
                }
                completion(CompletionMode(mode));
                Consumption(consumption)
            }
            NativeUserScrollPlan::Animate(request) => {
                let accepted = request.accepted_consumption;
                let rejected = request.rejected_consumption;
                let rejected_mode = request.rejected_completion;
                match self
                    .owner
                    .StartUserScrollAnimation(&self.area, request, completion)
                {
                    Ok(()) => Consumption(accepted),
                    Err(completion) => {
                        completion(CompletionMode(rejected_mode));
                        Consumption(rejected)
                    }
                }
            }
        }
    }

    fn OnScrollFinished(&self, enqueue_scrollend: bool) {
        let Some(plan) = self
            .owner
            .WithUserScroll(&self.area, |source| source.OnScrollFinished(enqueue_scrollend))
            .flatten()
        else {
            return;
        };
        self.owner.ApplyScrollFinished(&plan);
    }
}

// The layout-viewport half RootFrameViewport reads (root_frame_viewport.cc:
// 547-653).
impl FrameScrollableArea {
    pub fn HasRunningUserScrollAnimation(&self) -> bool {
        self.owner
            .UserAnimationState(&self.area)
            .has_running_animation
    }

    /// ScrollAnimator::ComputeDeltaToConsume admission
    /// (root_frame_viewport.cc:561-583): true only for a non-zero layout
    /// consumption, so the root sequence flag is visible before a synchronous
    /// completion callback runs.
    pub fn WillConsumeUserScroll(&self, request: &UserScrollRequest) -> bool {
        let granularity = NativeGranularity(request.granularity);
        let animation = self.owner.UserAnimationState(&self.area);
        self.owner
            .WithUserScroll(&self.area, |source| {
                source.WillConsumeUserScroll(granularity, request.delta, animation)
            })
            .unwrap_or(false)
    }
}

fn NativeGranularity(value: ScrollGranularity) -> NativeUserScrollGranularity {
    match value {
        ScrollGranularity::kScrollByPrecisePixel => NativeUserScrollGranularity::PrecisePixel,
        ScrollGranularity::kScrollByPixel => NativeUserScrollGranularity::Pixel,
        ScrollGranularity::kScrollByLine => NativeUserScrollGranularity::Line,
        ScrollGranularity::kScrollByPage => NativeUserScrollGranularity::Page,
        ScrollGranularity::kScrollByDocument => NativeUserScrollGranularity::Document,
    }
}

fn CompletionMode(value: NativeScrollCompletionMode) -> ScrollCompletionMode {
    match value {
        NativeScrollCompletionMode::Finished => ScrollCompletionMode::kFinished,
        NativeScrollCompletionMode::ZeroDelta => ScrollCompletionMode::kZeroDelta,
        NativeScrollCompletionMode::InterruptedByScroll => {
            ScrollCompletionMode::kInterruptedByScroll
        }
    }
}

fn Consumption(value: layout::values::NativeScrollConsumption) -> ScrollConsumption {
    ScrollConsumption::new(
        value.did_scroll_x,
        value.did_scroll_y,
        value.unused_scroll_delta_x,
        value.unused_scroll_delta_y,
    )
}

/// ScrollManager's LocalFrame member (scroll_manager.cc:204-218,262-266).
pub struct ScrollFrame {
    owner: Rc<FrameScrollOwner>,
}

impl ScrollFrame {
    pub fn Facts(&self) -> ScrollFrameFacts {
        ScrollFrameFacts {
            focused_node: self
                .owner
                .frame
                .FocusedNodeId()
                .and_then(|id| self.owner.LayoutForNode(id))
                .map(|layout| self.owner.Node(layout)),
            layout_view_node: self
                .owner
                .Layout(|engine| engine.Scroll().LogicalScrollLayoutView())
                .flatten()
                .map(|layout| self.owner.Node(layout)),
            // The frame has no resident VisualViewport ScrollableArea.
            visual_viewport_is_active: false,
            mouse_pressed: self.owner.frame.MousePressed(),
        }
    }

    pub fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: ScrollDirection,
        granularity: ScrollGranularity,
    ) -> bool {
        self.owner
            .frame
            .BubbleLogicalScrollInParentFrame(direction, granularity)
    }
}

/// The frame and Page services ScrollManager reads
/// (scroll_manager.cc:47-65,225,294-311,330-333).
pub struct FrameScrollServices {
    owner: Rc<FrameScrollOwner>,
}

impl FrameScrollServices {
    pub fn NodeForId(&self, id: u64) -> Option<ScrollNodeRef> {
        self.owner
            .LayoutForNode(id)
            .map(|layout| self.owner.Node(layout))
    }

    pub fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>> {
        self.owner.frame.AutoscrollController()
    }

    pub fn KeyboardEventManager(&self) -> Option<Rc<dyn ScrollKeyboardEventManager>> {
        self.owner.frame.KeyboardEventManager()
    }

    pub fn RespectOverscrollBehaviorForScrollBubbling(&self) -> bool {
        foundation::RuntimeEnabledFeatures::RespectOverscrollBehaviorForScrollBubblingEnabled()
    }

    // Source: scroll_manager.cc:225,330-333. Page prepares the existing live
    // layout before entering this transaction. This is a readiness assertion,
    // not a callback that can trigger rendering lifecycle from this package.
    pub fn AssertScrollLayoutPrepared(&self, node: Option<&ScrollNodeRef>) {
        let node_id = node.map(|node| node.Facts().dom_node_id);
        let read = self.owner
            .Layout(|engine| {
                debug_assert!(engine.Query().Output().is_some());
                if let Some(node_id) = node_id {
                    debug_assert!(engine
                        .EventRegistry()
                        .EventRegistryLayout(Some(node_id))
                        .is_some());
                }
            })
            .is_some();
        // The frame's view is lent while the logical-scroll owner lives.
        debug_assert!(read, "logical-scroll Frame owner remains alive");
    }
}

impl LocalFrameScrollOwners {
    /// The frame's user ScrollAnimators: offsets go to the frame's
    /// ScrollableArea::SetScrollOffset and frame requests to its
    /// FrameScheduler. The ScrollingUnit keeps the registry and passes it
    /// back to `new`.
    pub fn UserScrollAnimators(doors: FrameScrollDoors) -> UserScrollAnimatorRegistry {
        UserScrollAnimatorRegistry::new(
            Rc::new(UserScrollAnimatorSink { doors }),
            Arc::new(Default::default()),
        )
    }

    /// The frame view's ProgrammaticScrollAnimators: offsets go to the
    /// frame's ScrollableArea::SetScrollOffset (kProgrammatic) and frame
    /// requests to its FrameScheduler; ScheduleAnimation is accepted from the
    /// frame's view while the frame still holds `document`.
    pub fn ProgrammaticScrollAnimators(
        doors: FrameScrollDoors,
        document: dom::Node,
    ) -> ProgrammaticScrollAnimatorRegistry {
        ProgrammaticScrollAnimatorRegistry::new(Rc::new(FrameProgrammaticScrollAnimatorSink {
            doors,
            document,
        }))
    }

    /// EventHandler construction (event_handler.cc:284): the ScrollManager
    /// and the RootFrameViewport over the frame's prepared layout viewport;
    /// None while the frame has no layout viewport ScrollableArea.
    pub fn new(
        doors: FrameScrollDoors,
        frame: Rc<dyn LocalFrameScrollFrame>,
        animators: Rc<UserScrollAnimatorRegistry>,
    ) -> Option<Self> {
        let owner = Rc::new(FrameScrollOwner {
            doors,
            frame,
            animators,
            root_frame_viewport: OnceCell::new(),
            areas: RefCell::new(HashMap::new()),
            wheel_areas: RefCell::new(HashMap::new()),
        });
        let layout_viewport = owner
            .Layout(|engine| engine.Query().LayoutViewportLogicalScrollArea())
            .flatten()
            .map(|area| owner.NativeArea(area))?;
        let root_frame_viewport = RootFrameViewport::new(layout_viewport);
        owner.root_frame_viewport.set(Rc::downgrade(&root_frame_viewport)).unwrap();
        let scroll_frame = Rc::new(ScrollFrame {
            owner: owner.clone(),
        });
        let services = Rc::new(FrameScrollServices {
            owner: owner.clone(),
        });
        Some(Self {
            manager: Rc::new(ScrollManager::new(scroll_frame, services)),
            owner,
            root_frame_viewport,
        })
    }

    /// HitTestResult::GetScrollableContainer (hit_test_result.cc:304-314).
    pub fn ScrollableContainerForNode(
        &self,
        node_id: u64,
    ) -> Option<foundation::CompositorElementId> {
        self.owner
            .WheelScrollableAreas(node_id)
            .next()
            .map(|area| area.GetScrollElementId())
    }

    pub fn LayoutViewportIdentity(&self) -> usize {
        self.root_frame_viewport.LayoutViewport().area.Identity()
    }

    /// ScrollableArea::OnScrollFinished (scrollable_area.cc:1183-1187) for
    /// a programmatic scroll's completion callback: the local root's
    /// EventHandler::MarkHoverStateDirty.
    pub fn ProgrammaticScrollFinished(&self) {
        self.owner.frame.MarkHoverStateDirty();
    }

    /// This exact Rc must be passed to every EventHandler manager factory.
    pub fn ScrollManager(&self) -> Rc<ScrollManager> {
        self.manager.clone()
    }


    /// The frame's user ScrollAnimators (ScrollableArea::GetScrollAnimator).
    pub fn Animators(&self) -> &Rc<UserScrollAnimatorRegistry> {
        &self.owner.animators
    }

    /// ScrollAnimator::TickAnimation for every running user animation of the
    /// frame; true while any still runs.
    pub fn TickAnimations(&self, now: TimeTicks) -> bool {
        self.owner.animators.TickAnimations(now)
    }

    /// The live LayoutObject of a node, as ScrollManager's Node member.
    pub fn LayoutScrollNode(&self, node_id: u64) -> Option<ScrollNodeRef> {
        self.owner
            .LayoutForNode(node_id)
            .map(|layout| self.owner.Node(layout))
    }

    /// Resolves the current live LayoutObject for a canonical DOM node. The
    /// no-layout wrapper preserves the Node identity needed by keyboard source
    /// ordering without fabricating a LayoutObject or copied layout tree.
    pub fn KeyboardScrollNode(&self, node_id: u64) -> ScrollNodeRef {
        self.LayoutScrollNode(node_id)
            .unwrap_or_else(|| Rc::new(NonLayoutScrollNode { node_id }))
    }

    pub fn WheelScrollableTraversal(&self) -> Rc<FrameWheelScrollableTraversal> {
        Rc::new(FrameWheelScrollableTraversal {
            owner: self.owner.clone(),
        })
    }

    /// Assembles the source EventHandler-owned wheel manager for the frame.
    /// Target hit testing/dispatch remains call-scoped; only target identity,
    /// phase latching and scrollbar fade state are retained.
    fn LocalRootWheelEventHandler(
        &self,
        mouse: Rc<dyn EventHandlerMouseScrollState>,
        features: MouseWheelFeatures,
    ) -> Rc<EventHandlerScrollRouting> {
        let context =
            MouseWheelEventManagerContext::new(self.WheelScrollableTraversal(), features);
        Rc::new(EventHandlerScrollRouting::new(
            self.ScrollManager(),
            LocalRootWheelFrame,
            context,
            mouse,
            LocalRootViewportCoordinates,
        ))
    }
}

/// The wheel manager's LocalFrame member (mouse_wheel_event_manager.cc:60-62).
pub struct LocalRootWheelFrame;

impl LocalRootWheelFrame {
    pub fn PointerLockedElement(&self) -> Option<EventTargetRef> {
        // The embedding has no PointerLockController owner.
        None
    }
}

/// EventHandler's VisualViewport conversion (event_handler.cc:468-470). The
/// local root has no resident VisualViewport, so the transform is identity.
pub struct LocalRootViewportCoordinates;

impl LocalRootViewportCoordinates {
    pub fn ViewportToRootFrame(&self, point: PointF) -> PointF {
        point
    }
}

/// A ScrollableArea the wheel manager fades scrollbars on
/// (mouse_wheel_event_manager.cc:207-209,238-240,245-249).
pub struct FrameWheelScrollableArea {
    area: NativeWheelScrollableArea,
}

impl FrameWheelScrollableArea {
    // Shared source ScrollableArea identity used by HitTestResult as well as
    // wheel traversal; keep it on the same resident area owner.
    pub fn GetScrollElementId(&self) -> foundation::CompositorElementId {
        self.area.GetScrollElementId()
    }
    pub fn ScrollOffset(&self) -> (f64, f64) {
        self.area.ScrollOffset()
    }
    pub fn MinimumScrollOffset(&self) -> (f64, f64) {
        self.area.MinimumScrollOffset()
    }
    pub fn MaximumScrollOffset(&self) -> (f64, f64) {
        self.area.MaximumScrollOffset()
    }
    pub fn FadeInScrollbarIfExists(&self, horizontal: bool, vertical: bool) -> bool {
        self.area.FadeInScrollbarIfExists(horizontal, vertical)
    }
    pub fn FadeOutScrollbarIfNeeded(&self) {
        self.area.FadeOutScrollbarIfNeeded()
    }
}

/// The frame's ScrollableAreaTraversal cursor (mouse_wheel_event_manager.cc:202,
/// scrollable_area.cc:1526-1551). No layer/fragment or scrollable list is
/// materialized at the interaction boundary.
pub struct FrameWheelScrollableTraversal {
    owner: Rc<FrameScrollOwner>,
}

impl FrameWheelScrollableTraversal {
    pub fn ScrollableAreas<'a>(
        &'a self,
        target: Option<&EventTargetRef>,
    ) -> Box<dyn Iterator<Item = Rc<FrameWheelScrollableArea>> + 'a> {
        let Some(node_id) = target.and_then(|target| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target)) else {
            return Box::new(std::iter::empty());
        };
        let owner = self.owner.clone();
        Box::new(
            self.owner
                .WheelScrollableAreas(node_id)
                .map(move |area| owner.WheelArea(area)),
        )
    }
}
