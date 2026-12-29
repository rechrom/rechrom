//! EventHandler's LocalFrame over live frame owners, constructed once per
//! frame Document (`FrameEventHandling::LocalFrame`).
//! Source: core/input/event_handler.h:77-101,282-288; event_handler.cc:
//! 899-930,960-967,1002-1068,1102-1133,1208-1245,1278-1286,1319-1339,
//! 1563-1640,2184-2223,2615-2631,2680-2690; core/frame/frame.cc:306-344;
//! core/page/chrome_client.cc:158-240; core/dom/element.cc DefaultToolTip.
//!
//! The frame tree, the other frames' EventHandlers, user activation, the
//! tooltip and the cursor are Interaction's: the frame reaches its Page's
//! other LocalFrames through the frame tree (its FrameHost) and the Page's attached frames (`PageInputControllers`), as
//! Blink's LocalFrame reaches FrameTree and Page. What leaves the renderer
//! goes through the frame's upward doors (the Page's ChromeClient, the
//! frame's LocalFrameClient and FrameScheduler) or out as a ChromeEffect /
//! InteractionEffect output; the screen's cursor metrics and the visual
//! viewport's extent are Page facts its view lends. The frame holds no input state:
//! other frames, the frame's dispatcher and its Document's hover state are
//! reached through the input's turn (`EventHandlerTurn`), which every method
//! that needs them takes.
//!
//! LocalFrameView's lifecycle facts, coordinate conversions, stability
//! history and the frame's attachment are read from the frame's borrowed
//! `FrameView` (local_frame_view.cc, visual_viewport.cc,
//! event_handling_util.cc), one view per query, never held across dispatch.
//!
//! EventHandler's nodes and results are interaction_hit_testing's concrete
//! Node and HitTestResult; `PageEventHandlerNodes` only names the dispatch
//! EventTarget of a node of this frame's Document, and back.
use crate::event_handling_unit::PageInputControllers;
use crate::frame_host::FrameHostBinding;
use crate::native_interaction::InteractionError;
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    event_dispatch_unit::dom_event::DomEventTargets,
    hit_testing_unit::pointer_hit_test::{FramePointerGeometry, PointerGeometryError, PointerHitResult},
};
use crate::{
    core::input::event_handler::{
        EventHandler, EventHandlerFrame, EventHandlerHitTest, Scrollbar,
        EventHandlerTurn, HitTestResult, },
    ownership::InteractionDocument,
};
use foundation::{PhysicalOffset, PhysicalRect};
use interaction_default::core::page::autoscroll_controller::{
    AutoscrollController, AutoscrollControllerState, AutoscrollFrame, AutoscrollStopServices,
    PanningCursor,
};
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef, events::ui_event::InputDeviceCapabilitiesRef,
};
use interaction_event_dispatch::core::input::event_handling_util::{
    self, FrameDiscardInput,
};
use interaction_event_handling::core::frame::web_frame_widget_impl::FocusedPluginKeyboardState;
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
    hit_test_result::HitTestResultRequest,
};
use interaction_hit_testing::frame::{ChromeClient, FrameRef, FrameView, InteractionFrameId};
use interaction_output::ChromeEffect;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_input_event::WebInputEvent,
    web_mouse_event::WebMouseEvent, web_pointer_properties::PointF,
};
use std::rc::{Rc, Weak};

/// A child-frame query preserves the distinction between no embedded view and
/// a remote view. A remote frame is not treated as a missing local frame.
pub enum PageEventHandlerSubframe {
    None,
    Local(Rc<()>),
    Remote,
}


/// The frame's place in its Page's frame tree: its FrameHost (FrameTree,
/// the frames' views) and the Page's attached frames' EventHandlers
/// (LocalFrame::Tree, Page::MainFrame, FocusController::FocusedFrame,
/// Node::GetDocument().GetFrame()). Built per call, never retained.
#[derive(Clone)]
pub struct PageEventHandlerFrameDomain {
    host: FrameHostBinding,
    page: Rc<PageInputControllers>,
}

impl PageEventHandlerFrameDomain {
    pub(crate) fn new(host: FrameHostBinding, page: Rc<PageInputControllers>) -> Self {
        Self { host, page }
    }
    /// Page::MainFrame (the local root).
    fn Root(&self) -> InteractionFrameId {
        self.host.host.Root()
    }
    /// The EventHandler identity of the frame's current Document.
    pub(crate) fn Identity(&self) -> Option<Rc<()>> {
        self.page.Identity(self.host.frame)
    }
    /// LocalFrame::LocalFrameRoot's EventHandler identity.
    pub(crate) fn LocalFrameRootIdentity(&self) -> Rc<()> {
        self.page
            .Identity(self.Root())
            .expect("the local root's EventHandler is attached")
    }
    /// The bound EventHandler source of the frame with `identity`.
    pub(crate) fn SourceOf(
        &self,
        identity: &Rc<()>,
    ) -> Option<Rc<crate::event_handling_unit::event_handler_binding::PageEventHandlerSource>> {
        self.page.Source(self.page.FrameOf(identity)?)
    }
    /// FrameTree::Parent's EventHandler identity.
    pub(crate) fn ParentLocalFrameIdentity(&self) -> Option<Rc<()>> {
        self.page.Identity(self.host.host.Parent(self.host.frame)?)
    }
    /// Frame::Tree().IsDescendantOf: an ancestor of this frame has
    /// `identity`.
    pub(crate) fn IsDescendantOf(&self, identity: &Rc<()>) -> bool {
        let mut frame = self.host.frame;
        while let Some(parent) = self.host.host.Parent(frame) {
            if self
                .page
                .Identity(parent)
                .is_some_and(|parent| Rc::ptr_eq(&parent, identity))
            {
                return true;
            }
            frame = parent;
        }
        false
    }
    /// Frame::DeprecatedLocalOwner: the frame's owner element in its
    /// parent's Document.
    pub(crate) fn OwnerElement(&self) -> Option<dom::Node> {
        self.host.host.OwnerElement(self.host.frame)
    }
    /// Node::GetDocument().GetFrame()'s EventHandler identity.
    pub(crate) fn NodeFrameIdentity(&self, node: &dom::Node) -> Option<Rc<()>> {
        self.page.Identity(self.page.FrameOfNode(node)?)
    }
    /// EventHandlingUtil::SubframeForTargetNode's content frame
    /// (event_handling_util.cc:47-63): the node's LayoutObject must be a
    /// LayoutEmbeddedContent, then HTMLFrameOwnerElement::ContentFrame.
    pub(crate) fn SubframeForNode(&self, node: &dom::Node) -> PageEventHandlerSubframe {
        let Some(frame) = self.page.FrameOfNode(node) else {
            return PageEventHandlerSubframe::None;
        };
        let id = node.Id();
        let content = (*self.host.host).ReadFrameView(frame, |view| {
            let embedded = view
                .LayoutOutput()
                .and_then(|output| output.Node(id))
                .and_then(|node| node.EmbeddedChildFrameSize())
                .is_some();
            if !embedded {
                return None;
            }
            let document = view.dom.GetDocument();
            let content = document
                .FindNodeById(id)
                .and_then(|index| document.ContentFrame(index))?;
            Some((content.IsRemoteFrame(), content.Identity()))
        });
        match content.ok().flatten() {
            None => PageEventHandlerSubframe::None,
            Some((true, _)) => PageEventHandlerSubframe::Remote,
            Some((false, child)) => self
                .page
                .Identity(child)
                .map_or(PageEventHandlerSubframe::None, PageEventHandlerSubframe::Local),
        }
    }
    /// FocusController::FocusedOrMainFrame within this local root.
    pub(crate) fn FocusedCoreFrameIdentity(&self) -> Option<Rc<()>> {
        self.FocusFrameIdentity(true)
    }
    /// WebFrameWidgetImpl::FocusedLocalFrameInWidget.
    pub(crate) fn FocusedLocalFrameInWidgetIdentity(&self) -> Option<Rc<()>> {
        self.FocusFrameIdentity(false)
    }
    fn FocusFrameIdentity(&self, main_frame_fallback: bool) -> Option<Rc<()>> {
        let root = self.Root();
        // Page::GetFocusController: the local root's focus navigation built
        // the Page's one controller.
        let controller = self
            .page
            .Source(root)
            .and_then(|source| source.interaction.FocusControllerOwner());
        let frame = match controller {
            Some(controller) if main_frame_fallback => controller.FocusedOrMainFrame()?,
            Some(controller) => controller.FocusedFrame()?,
            None if main_frame_fallback => return self.page.Identity(root),
            None => return None,
        };
        if !frame.IsLocalFrame() || !frame.LocalFrameRoot().IsOutermostMainFrame() {
            return None;
        }
        let focused = if frame.IsOutermostMainFrame() {
            root
        } else {
            // HTMLFrameOwnerElement::ContentFrame of the focused frame's
            // owner, in its parent's Document.
            let owner = dom::Node::from(frame.Owner()?);
            let parent = self.page.FrameOfNode(&owner)?;
            match self.host.host.ContentFrame(parent, &owner) {
                FrameRef::Local(frame) => frame,
                FrameRef::Remote | FrameRef::None => return None,
            }
        };
        self.page.Identity(focused)
    }
    /// The Page's focus (Page::IsFocused / FocusController::IsActive), read
    /// from the frame's view.
    pub(crate) fn PageActive(&self) -> bool {
        self.host
            .ReadView(|view| view.page.page_focused)
            .unwrap_or(false)
    }
    /// The widget's input scale: the local root's layout zoom.
    pub(crate) fn InputWidgetScale(&self) -> f32 {
        (*self.host.host)
            .ReadFrameView(self.Root(), |view| view.LayoutZoomFactor())
            .unwrap_or(1.0)
    }
    /// WebFrameWidgetImpl::HandleKeyEvent's focused-plugin check
    /// (web_frame_widget_impl.cc): the focused frame's active element is a
    /// LayoutEmbeddedObject; only the plugin's keyboard-focus support is
    /// the embedder's (its plugin registry).
    pub(crate) fn FocusedPluginKeyboardState(
        &self,
        chrome: &dyn ChromeClient,
    ) -> Result<FocusedPluginKeyboardState, InteractionError> {
        let Some(frame) = self
            .FocusedLocalFrameInWidgetIdentity()
            .and_then(|identity| self.page.FrameOf(&identity))
        else {
            return Ok(FocusedPluginKeyboardState::NotEmbeddedObject);
        };
        let Some(focused) = self
            .page
            .Source(frame)
            .and_then(|source| source.interaction.DocumentActiveElementNode())
        else {
            return Ok(FocusedPluginKeyboardState::NotEmbeddedObject);
        };
        let owner = (*self.host.host)
            .ReadFrameView(frame, |view| {
                let embedded = view
                    .layout
                    .EventRegistry()
                    .EventRegistryLayout(Some(focused))
                    .is_some_and(|layout| layout.IsEmbeddedObject());
                if !embedded {
                    return None;
                }
                let document = view.dom.GetDocument();
                document
                    .FindNodeById(focused)
                    .map(|index| document.NodeHandle(index))
            })
            .map_err(|_| InteractionError::DetachedFrame)?;
        let Some(owner) = owner else {
            return Ok(FocusedPluginKeyboardState::NotEmbeddedObject);
        };
        Ok(FocusedPluginKeyboardState::EmbeddedObject {
            supports_keyboard_focus: chrome.PluginSupportsKeyboardFocus(owner),
        })
    }
    /// WidgetEventHandler's accessibility hover target
    /// (widget_event_handler.cc, web_frame_widget_impl.cc
    /// HandleInputEvent's touch-accessibility branch): the local root's
    /// read-only active hit test at the event's root-frame point, retargeted
    /// to a UA shadow host, as the hit frame and its frame point.
    pub(crate) fn TouchAccessibilityHoverTarget(
        &self,
        event: &WebMouseEvent,
    ) -> Result<Option<(InteractionFrameId, gfx::Point)>, InteractionError> {
        let point = event.PositionInRootFrame();
        let location = HitTestLocation::FromPoint(gfx::Point::new(
            point.x().floor() as i32,
            point.y().floor() as i32,
        ));
        let root = FrameHostBinding {
            frame: self.Root(),
            host: self.host.host.clone(),
        };
        let mut hit = FramePointerGeometry::new(root, None)
            .HitTest(
                location,
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
            )
            .map_err(|error| {
                InteractionError::SourceInput(format!("accessibility hover: {error:?}"))
            })?
            .result;
        hit.SetToShadowHostIfInUAShadowRoot();
        if hit.InnerNodeFrame().is_none() {
            return Ok(None);
        }
        let Some(frame) = hit.InnerNode().and_then(|node| self.page.FrameOfNode(node)) else {
            return Ok(None);
        };
        Ok(Some((frame, hit.RoundedPointInInnerNodeFrame())))
    }
}

/// The owners one frame's LocalFrame is constructed over; a frame whose
/// owners change (a new Document, ChromeClient, EventHandler or resident
/// geometry) constructs a new one.
pub struct PageEventHandlerFrameOwners {
    /// Page::GetChromeClient().
    pub chrome: Rc<dyn ChromeClient>,
    pub document: InteractionDocument,
    pub targets: Rc<DomEventTargets>,
    /// The frame and its tree's FrameHost: the frame's view, lifecycle and
    /// hit-test geometry.
    pub host: FrameHostBinding,
    pub controls: Rc<PagePointerScrollControlOwners>,
    pub handler: Rc<EventHandler>,
    /// LocalFrame::GetEventHandlerRegistry: the registry the frame's owner
    /// attached it with (`FrameAttachment::event_handler_registry`).
    pub event_handler_registry: Rc<crate::events::EventHandlerRegistryTargets>,
    /// The Page's AutoscrollController state (the local root's).
    pub autoscroll: Rc<AutoscrollControllerState>,
    pub mouse: Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
    /// The Page's input controllers: its attached frames, widget cursor and
    /// cursor override.
    pub page: Rc<PageInputControllers>,
    /// The frame's handle on the engine's OutputUnit (ChromeClient's
    /// tooltip and mouse-over outputs), once attached.
    pub output: Option<interaction_output::OutputEmitter>,
}
impl PageEventHandlerFrameOwners {
    fn Same(&self, other: &Self) -> bool {
        Rc::as_ptr(&self.chrome) as *const () == Rc::as_ptr(&other.chrome) as *const ()
            && Rc::ptr_eq(&self.document, &other.document)
            && Rc::ptr_eq(&self.targets, &other.targets)
            && self.host.frame == other.host.frame
            && Rc::as_ptr(&self.host.host) as *const () == Rc::as_ptr(&other.host.host) as *const ()
            && Rc::ptr_eq(&self.controls, &other.controls)
            && Rc::ptr_eq(&self.handler, &other.handler)
            && Rc::ptr_eq(&self.event_handler_registry, &other.event_handler_registry)
            && Rc::ptr_eq(&self.autoscroll, &other.autoscroll)
            && Rc::ptr_eq(&self.mouse, &other.mouse)
            && Rc::ptr_eq(&self.page, &other.page)
            && self.output.is_some() == other.output.is_some()
    }
}

/// The Page's middle-click AutoscrollController frame (autoscroll_controller.cc
/// :357-456,539-613): the frame's view, the Page's widget cursor and cursor
/// override; the ChromeClient's autoscroll calls leave as ChromeEffects.
struct MiddleClickAutoscrollFrame {
    host: FrameHostBinding,
    // PageInputControllers owns the autoscroll service and its stop host.
    page: Weak<PageInputControllers>,
    output: Option<interaction_output::OutputEmitter>,
}
impl MiddleClickAutoscrollFrame {
    fn Emit(&self, effect: ChromeEffect) {
        if let Some(output) = &self.output {
            output.Emit(effect);
        }
    }
}
/// Page::GetAutoscrollController()'s host (autoscroll_controller.cc:
/// 60-120,357-456): the local root's WebFrameWidget and the Page's
/// ChromeClient, whose autoscroll notifications leave as ChromeEffects of
/// `root`, and the local root's EventHandler cursor update. The Page's one
/// AutoscrollController (`PageMouseAutoscroll`) stops through it.
pub(crate) fn PageAutoscrollHost(
    root: FrameHostBinding,
    page: &Rc<PageInputControllers>,
    output: Option<interaction_output::OutputEmitter>,
) -> Rc<dyn AutoscrollStopServices> {
    Rc::new(MiddleClickAutoscrollFrame {
        host: root,
        page: Rc::downgrade(page),
        output,
    })
}
impl AutoscrollStopServices for MiddleClickAutoscrollFrame {
    /// WebFrameWidgetImpl::NotifyAutoscrollForSelectionInMainFrame
    /// (web_frame_widget_impl.cc:4549-4566): the widget host hears it, and an
    /// ended autoscroll resets the local root Window's EventTiming autoscroll
    /// state.
    fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool) {
        let root = self.host.host.Root();
        self.Emit(ChromeEffect::AutoscrollForSelectionInMainFrame {
            frame: root,
            active,
        });
        if !active {
            let Some(page) = self.page.upgrade() else {
                return;
            };
            let performance = page.Source(root).and_then(|source| {
                source.interaction.units.event_dispatch.event_timing.borrow().clone()
            });
            if let Some(performance) = performance {
                performance.ResetAutoscroll();
            }
        }
    }
    /// ChromeClient::AutoscrollEnd (chrome_client.h).
    fn SystemAutoscrollEnd(&self) {
        self.Emit(ChromeEffect::AutoscrollEnd {
            frame: self.host.frame,
        });
    }
    fn SetCursorOverridden(&self, overridden: bool) {
        if let Some(page) = self.page.upgrade() {
            page.SetCursorOverridden(overridden);
        }
    }
    /// frame->LocalFrameRoot().GetEventHandler().ScheduleCursorUpdate()
    /// (autoscroll_controller.cc StopMiddleClickAutoscroll;
    /// event_handler.cc:2391-2399): the local root's cursor-update timer.
    fn UpdateCursor(&self) {
        let timers = self
            .page
            .upgrade()
            .and_then(|page| page.Frame(self.host.host.Root()))
            .and_then(|handling| handling.Timers());
        if let Some(timers) = timers {
            if !timers.cursor_update.IsActive() {
                timers.cursor_update.StartOneShotMilliseconds(20);
            }
        }
    }
}
impl AutoscrollFrame for MiddleClickAutoscrollFrame {
    /// VisualViewport::MaximumScrollOffset of the Page's visual viewport
    /// (visual_viewport.cc), a Page fact the frame's view lends.
    fn VisualViewportMaximumScrollOffset(&self) -> (f64, f64) {
        self.host
            .ReadView(|view| {
                let maximum = view.page.visual_viewport_max_scroll_offset;
                (maximum.x() as f64, maximum.y() as f64)
            })
            .unwrap_or((0.0, 0.0))
    }
    /// The frame's device scale (LocalFrame::DevicePixelRatio, from Layout's
    /// FrameEnvironment).
    fn DevicePixelRatio(&self) -> f32 {
        self.host
            .ReadView(|view| view.DeviceScaleFactor())
            .expect("attached Frame")
    }
    fn IsLocalRoot(&self) -> bool {
        self.host.frame == self.host.host.Root()
    }
    /// LocalFrame::View of the frame's current Document.
    fn HasView(&self) -> bool {
        self.host.ReadView(|_| ()).is_ok()
    }
    /// The panning cursor, re-asserted on every direction update
    /// (WebFrameWidgetImpl::SetCursor through the local root's widget).
    fn SetPanningCursor(&self, cursor: PanningCursor) {
        use crate::output::CursorType as C;
        let kind = match cursor {
            PanningCursor::NorthEast => C::kNorthEastPanning,
            PanningCursor::NorthWest => C::kNorthWestPanning,
            PanningCursor::North => C::kNorthPanning,
            PanningCursor::SouthEast => C::kSouthEastPanning,
            PanningCursor::SouthWest => C::kSouthWestPanning,
            PanningCursor::South => C::kSouthPanning,
            PanningCursor::East => C::kEastPanning,
            PanningCursor::West => C::kWestPanning,
            PanningCursor::Vertical => C::kMiddlePanningVertical,
            PanningCursor::Horizontal => C::kMiddlePanningHorizontal,
            PanningCursor::Middle => C::kMiddlePanning,
        };
        if let Some(page) = self.page.upgrade() {
            page.hit_testing.ForceCursor(crate::output::Cursor::Standard(kind));
        }
    }
    /// ChromeClient::AutoscrollStart (chrome_client.h).
    fn SystemAutoscrollStart(&self, position: PointF) {
        self.Emit(ChromeEffect::AutoscrollStart {
            frame: self.host.frame,
            position: (position.x(), position.y()),
        });
    }
    /// ChromeClient::AutoscrollFling.
    fn SystemAutoscrollFling(&self, velocity: (f32, f32)) {
        self.Emit(ChromeEffect::AutoscrollFling {
            frame: self.host.frame,
            velocity,
        });
    }
}

/// One LocalFrame as EventHandler names it (`EventHandlerFrame`).
pub struct PageEventHandlerFrame {
    owners: PageEventHandlerFrameOwners,
    domain: PageEventHandlerFrameDomain,
    middle_click_frame: Rc<MiddleClickAutoscrollFrame>,
    hit: PageEventHandlerHitTest,
    nodes: Rc<PageEventHandlerNodes>,
}
impl PageEventHandlerFrame {
    /// The frame's LocalFrame over its owners; every leaf is required.
    pub fn new(owners: PageEventHandlerFrameOwners) -> Result<Rc<Self>, RequiredEventHandlerPort> {
        let nodes = PageEventHandlerNodes::new(owners.targets.clone());
        assert!(Rc::ptr_eq(&owners.document, &nodes.Targets().DocumentOwner()));
        // EventHandler's own hit tests read no Settings (only touch
        // adjustment's context-menu candidates do, through the managers).
        let hit = PageEventHandlerHitTest {
            host: owners.host.clone(),
            geometry: FramePointerGeometry::new(owners.host.clone(), None),
            controls: owners.controls.clone(),
        };
        let middle_click_frame = Rc::new(MiddleClickAutoscrollFrame {
            host: owners.host.clone(),
            page: Rc::downgrade(&owners.page),
            output: owners.output.clone(),
        });
        Ok(Rc::new(Self {
            domain: PageEventHandlerFrameDomain::new(owners.host.clone(), owners.page.clone()),
            middle_click_frame,
            hit,
            nodes,
            owners,
        }))
    }
    /// Whether this frame was constructed over these owners.
    pub fn IsConstructedWith(&self, owners: &PageEventHandlerFrameOwners) -> bool {
        self.owners.Same(owners)
    }
    /// A ChromeClient notification of this frame, through the Page's
    /// OutputUnit.
    fn Emit(&self, effect: ChromeEffect) {
        if let Some(output) = &self.owners.output {
            output.Emit(effect);
        }
    }
    /// The EventTarget of a node of any local frame, named by the node's
    /// own frame (binding it to the input first).
    fn NodeTarget<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &dom::Node,
    ) -> Option<EventTargetRef> {
        if self.nodes.OwnsNode(node) {
            return self.nodes.EventTarget(node);
        }
        let identity = self.domain.NodeFrameIdentity(node)?;
        turn.TryFrame(&identity)?.EventTarget(node)
    }
    fn Subframe<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: Option<&dom::Node>,
    ) -> PageEventHandlerSubframe {
        let Some(node) = node else {
            return PageEventHandlerSubframe::None;
        };
        // The node is admitted to its own frame's Document first.
        if self.NodeTarget(turn, node).is_none() {
            return PageEventHandlerSubframe::None;
        }
        self.domain.SubframeForNode(node)
    }
    /// The frame's view for one read.
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        self.owners.host.ReadView(read).ok()
    }
    /// EventHandlingUtil::ShouldDiscardEventTargetingFrame for this frame
    /// (event_handling_util.cc:115-156): the frame's origin against the
    /// outermost main frame's, then its view's rect-in-parent stability.
    /// features::kDiscardInputEventsToRecentlyMovedFrames defaults off.
    fn ShouldDiscard(&self, event: &WebInputEvent) -> bool {
        let host = &self.owners.host;
        let root = host.host.Root();
        let root_origin = (*host.host)
            .ReadFrameView(root, |root| root.dom.GetDocument().SecurityContext().Origin().clone())
            .expect("attached local root Document");
        host.ReadView(|view| {
            let cross_origin = !view
                .dom
                .GetDocument()
                .SecurityContext()
                .Origin()
                .CanAccess(root_origin.as_ref());
            let stable_for_iov2 =
                |timestamp: TimeTicks| view.RectInParentIsStable(timestamp.ToInternalValue(), true);
            let stable =
                |timestamp: TimeTicks| view.RectInParentIsStable(timestamp.ToInternalValue(), false);
            event_handling_util::ShouldDiscardEventTargetingFrame(
                event,
                &FrameDiscardInput {
                    is_cross_origin_to_outermost_main_frame: cross_origin,
                    needs_occlusion_tracking: view.view.needs_occlusion_tracking,
                    rect_in_parent_is_stable_for_iov2: &stable_for_iov2,
                    rect_in_parent_is_stable: &stable,
                },
                false,
            )
        })
        .expect("attached Frame Document")
    }
    fn MiddleClickController(&self) -> AutoscrollController<'_, dyn AutoscrollFrame> {
        let frame: &dyn AutoscrollFrame = self.middle_click_frame.as_ref();
        AutoscrollController::WithState(frame, &self.owners.autoscroll)
    }
    /// Element::DefaultToolTip and the form-control overrides
    /// (html_form_control_element.cc, file_input_type.cc,
    /// listed_element.cc): a control's validation message unless the
    /// control or its form is novalidate; a file input lists its files.
    fn DefaultToolTip(&self, result: &HitTestResult) -> Option<String> {
        let node = result.InnerNode()?;
        let id = node.Id();
        let frame = self.owners.page.FrameOfNode(node)?;
        let source = self.owners.page.Source(frame)?;
        let control = {
            let owner = source.document.borrow();
            let tree = owner.GetDocument();
            let mut index = tree.FindNodeById(id)?;
            if tree.Node(index).IsHTMLElement("option")
                || tree.Node(index).IsHTMLElement("optgroup")
            {
                loop {
                    index = tree.Node(index).Parent()?;
                    if tree.Node(index).IsHTMLElement("select") {
                        break;
                    }
                }
            }
            let node = tree.Node(index);
            if !(node.IsHTMLElement("input")
                || node.IsHTMLElement("textarea")
                || node.IsHTMLElement("select"))
            {
                return None;
            }
            if tree.InputType(index) == Some(dom::DOMInputType::kFile) {
                let files = tree
                    .InputFiles(index)
                    .expect("file input retains canonical FileList");
                return Some(if files.IsEmpty() {
                    tree.InputFileNoFileLabel(index)
                        .unwrap_or_else(|| tree.FileInputStatusText(index))
                        .to_owned()
                } else {
                    (0..files.length())
                        .map(|index| files.item(index).expect("admitted file").name().to_owned())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
            }
            if (node.IsHTMLElement("textarea") && node.FindAttribute("novalidate").is_some())
                || tree
                    .FormOwner(index)
                    .is_some_and(|form| tree.Node(form).FindAttribute("novalidate").is_some())
            {
                return None;
            }
            tree.Node(index).Id()
        };
        let validation = interaction_default::default_actions_unit::form_validation::ControlValidity(
            &source.document,
            &source.interaction.FormControlState(),
            control,
        )
        .unwrap_or_else(|error| {
            std::panic::panic_any(InteractionError::SourceInput(format!(
                "default tooltip: {error:?}"
            )))
        });
        Some(String::from_utf16_lossy(&validation.message))
    }
    /// EventHandler::SelectCursor then WebFrameWidgetImpl::SetCursor for the
    /// hit EventHandler already made (event_handler.cc:525-854), in the frame
    /// of the hit node.
    fn SelectCursor(&self, location: &HitTestLocation, result: &HitTestResult) {
        let page = &self.owners.page;
        let Some(frame) = result.InnerNode().and_then(|node| page.FrameOfNode(node)) else {
            return;
        };
        let source = page
            .Source(frame)
            .expect("cursor target source Interaction");
        // ChromeClient::GetScreenInfo's cursor metrics: a Page fact the
        // frame's view lends.
        let screen = self
            .ReadView(|view| view.page.cursor_screen_info)
            .flatten()
            .expect("native widget installs immutable cursor metrics before input");
        let mut failures = Vec::new();
        let cursor = page.hit_testing.SelectAndSetCursorForHitTestResult(
            &source.interaction,
            location,
            result,
            screen,
            &mut failures,
        );
        for failure in failures {
            eprintln!("rechrom-cursor-image-error\t{:?}", failure);
        }
        if let Err(error) = cursor {
            std::panic::panic_any(InteractionError::SourceInput(format!(
                "source cursor: {error:?}"
            )));
        }
    }
}
impl<'scope> EventHandlerFrame<'scope> for PageEventHandlerFrame {
    fn Document(&self) -> crate::core::input::event_handler::NodeDocument {
        self.owners.document.clone()
    }
    fn Identity(&self) -> Rc<()> {
        self.domain
            .Identity()
            .expect("live EventHandler frame identity")
    }
    fn IsLocalRoot(&self) -> bool {
        let host = &self.owners.host;
        host.frame == host.host.Root()
    }
    fn LocalFrameRoot(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        turn.TryFrame(&self.domain.LocalFrameRootIdentity())
            .expect("the input binds the source LocalFrameRoot")
    }
    fn Handler(&self) -> Rc<EventHandler> {
        self.owners.handler.clone()
    }
    fn GetEventHandlerRegistry(&self) -> &Rc<crate::events::EventHandlerRegistryTargets> {
        &self.owners.event_handler_registry
    }
    fn HitTesting(&self) -> &dyn EventHandlerHitTest {
        &self.hit
    }
    /// LocalFrame::GetPage: the frame is still in its Page's frame tree.
    fn HasPage(&self) -> bool {
        let host = &self.owners.host;
        host.host.Generation(host.frame).is_some()
    }
    fn IsAttached(&self) -> bool {
        self.ReadView(|view| view.IsAttached()).unwrap_or(false)
    }
    /// Frame::IsOutermostMainFrame: the frame is its tree's root.
    fn IsOutermostMainFrame(&self) -> bool {
        let host = &self.owners.host;
        host.frame == host.host.Root()
    }
    fn IsDescendantOf(
        &self,
        frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
    ) -> bool {
        self.domain.IsDescendantOf(&frame.Identity())
    }
    fn NodeFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &dom::Node,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.NodeTarget(turn, node)?;
        let identity = self.domain.NodeFrameIdentity(node)?;
        turn.TryFrame(&identity)
    }
    fn ParentLocalFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.TryFrame(&self.domain.ParentLocalFrameIdentity()?)
    }
    fn OwnerElement(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<dom::Node> {
        // The owner element is a live node of the parent frame's Document,
        // which the input binds first.
        let owner = self.domain.OwnerElement()?;
        let parent = turn.TryFrame(&self.domain.ParentLocalFrameIdentity()?)?;
        parent.EventTarget(&owner)?;
        Some(owner)
    }
    fn ContentFrameForOwner(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &dom::Node,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(turn, Some(node)) {
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
            PageEventHandlerSubframe::Local(identity) => turn.TryFrame(&identity),
        }
    }
    /// Touch adjustment's device scale, emulation scale and page scale
    /// (pointer_event_manager.cc AdjustTouchPointerEvent).
    fn TouchAdjustmentScales(&self) -> (f32, f32, f32) {
        self.ReadView(|view| (view.DeviceScaleFactor(), 1.0, view.PageScaleFactor()))
            .expect("attached frame scales")
    }
    /// LocalFrame::Client() is not null while the frame is attached to its
    /// Page.
    fn HasClient(&self) -> bool {
        self.ReadView(|view| view.IsAttached()).unwrap_or(false)
    }
    /// LocalFrameClient::SetMouseCapture (event_handler.cc SetMouseCapture):
    /// the widget captures mouse input, the frame's output.
    fn SetMouseCapture(&self, capture: bool) {
        if let Some(source) = self.owners.page.Source(self.owners.host.frame) {
            (source.interaction.units.emit)(crate::interaction_contract::InteractionOutput::Effect(
                crate::interaction_contract::InteractionEffect::CaptureMouseEventsToWidget(capture),
            ));
        }
    }
    fn EventTarget(&self, node: &dom::Node) -> Option<EventTargetRef> {
        self.nodes.EventTarget(node)
    }
    fn SetSequentialFocusNavigationStartingPoint(&self, node: dom::Node) {
        let target = self
            .nodes
            .EventTarget(&node)
            .expect("focus starting point belongs to the bound DOM owner");
        let starting_point = target.ToNode().expect("focus starting point is a Node");
        let mut owner = self.owners.document.borrow_mut();
        let document = owner.GetDocumentMut();
        let node = starting_point.Index(document);
        document.SetSequentialFocusNavigationStartingPoint(node);
    }
    fn ShouldDiscardEventTargetingFrame(&self, event: &WebMouseEvent) -> bool {
        self.ShouldDiscard(event)
    }
    fn ShouldDiscardGestureEventTargetingFrame(&self, event: &WebGestureEvent) -> bool {
        self.ShouldDiscard(event)
    }
    /// Frame::NotifyUserActivationInFrameTree (frame.cc:306-344): first the
    /// frame and its ancestors, then every same-origin local frame of the
    /// Page.
    fn NotifyUserActivation(&self) {
        use interaction_input::public::common::frame::user_activation_state::UserActivationNotificationType;
        let page = &self.owners.page;
        let host = &self.owners.host;
        let Some(source) = page.Source(host.frame) else {
            return;
        };
        let now = source.interaction.EventClock().Now();
        interaction_default::core::frame::user_activation::NotifyUserActivationInFrameTree(
            &*host.host,
            host.frame,
            &mut |frame| {
                if let Some(handling) = page.Frame(frame) {
                    handling
                        .source_input
                        .pointer_frame
                        .activation
                        .borrow_mut()
                        .Activate(UserActivationNotificationType::kInteraction, now);
                }
            },
        );
    }
    fn MiddleClickAutoscrollEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::MiddleClickAutoscrollEnabled()
    }
    fn HandleMouseMoveForMiddleClickAutoscroll(&self, _event: &WebMouseEvent) {
        self.MiddleClickController()
            .HandleMouseMoveForMiddleClickAutoscroll(self.owners.mouse.LastKnownMouseScreenPosition());
    }
    fn HandleMouseReleaseForMiddleClickAutoscroll(&self, middle_button: bool) {
        self.MiddleClickController()
            .HandleMouseReleaseForMiddleClickAutoscroll(middle_button);
    }
    // Blink's middle-click controller belongs to Page, including events
    // entering a child Frame: this is the local root's retained state.
    fn StartMiddleClickAutoscroll(
        &self,
        scrollable: Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>,
        position: interaction_input::public::common::input::web_pointer_properties::PointF,
        screen_position: interaction_input::public::common::input::web_pointer_properties::PointF,
    ) {
        self.MiddleClickController()
            .StartMiddleClickAutoscroll(scrollable, position, screen_position);
    }
    /// FrameSelection::SetCaretBlinkingSuspended (event_handler.cc:1650):
    /// the frame's FrameCaret in the editing state Paint reads.
    fn SetCaretBlinkingSuspended(&self, suspended: bool) {
        let editing = self
            .owners
            .page
            .Frame(self.owners.host.frame)
            .and_then(|handling| handling.EditingState());
        if let Some(editing) = editing {
            editing.caret.borrow_mut().SetCaretBlinkingSuspended(suspended);
        }
    }
    fn FiresTouchEvents(&self, from_touch: bool) -> InputDeviceCapabilitiesRef {
        self.nodes.Targets().InputDeviceCapabilities(from_touch)
    }
    fn WillDispatchPointerDown(&self, node: dom::Node) {
        assert!(
            self.nodes.OwnsNode(&node),
            "pointer-down node belongs to the bound DOM owner"
        );
        // ChromeClientImpl::WillDispatchPointerDown (chrome_client_impl.cc):
        // the embedder's AutofillAgent hears it.
        self.Emit(ChromeEffect::WillDispatchPointerDown {
            frame: self.owners.host.frame,
            node: node.Id(),
        });
    }
    fn DidDispatchMouseDown(&self, node: dom::Node) {
        assert!(
            self.nodes.OwnsNode(&node),
            "mouse-down node belongs to the bound DOM owner"
        );
        // ChromeClientImpl::DidDispatchMouseDown: the embedder's AutofillAgent
        // and RecordReplay clients hear it.
        self.Emit(ChromeEffect::DidDispatchMouseDown {
            frame: self.owners.host.frame,
            node: node.Id(),
        });
    }
    fn TargetSubframe(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &HitTestResult,
    ) -> (
        Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>,
        bool,
    ) {
        match self.Subframe(turn, result.InnerNode()) {
            PageEventHandlerSubframe::None => (None, false),
            PageEventHandlerSubframe::Remote => (None, true),
            // event_handler.cc SubframeForTargetNode: a local child frame
            // without a LocalFrameView (still loading, not bound to this
            // input turn) is no subframe target.
            PageEventHandlerSubframe::Local(identity) => (turn.TryFrame(&identity), false),
        }
    }
    fn SubframeForTargetNode(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: Option<&dom::Node>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(turn, node) {
            PageEventHandlerSubframe::Local(identity) => turn.TryFrame(&identity),
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
        }
    }
    /// ChromeClient::MouseDidMoveOverElement (chrome_client.cc:158-176;
    /// chrome_client_impl.cc): the hovered link's DNS prefetch, then the
    /// status URL and tooltip, whose text is the hit's title or the
    /// element's DefaultToolTip.
    fn MouseDidMoveOverElement(
        &self,
        location: &HitTestLocation,
        result: &HitTestResult,
    ) {
        use crate::input_event::ConvertedWebInputEvent;
        let url = result
            .AbsoluteLinkURL()
            .map(|url| url.GetString().to_owned());
        // ChromeClientImpl::MouseDidMoveOverElement's
        // WebPrescientNetworking::PrefetchDNS of the hovered link, through the
        // frame's LocalFrameClient.
        if result.GetScrollbar().is_none() && result.InnerNode().is_some() {
            if let Some(url) = url.as_deref() {
                if let Some(frame) = self
                    .owners
                    .page
                    .Frame(self.owners.host.frame)
                    .and_then(|handling| handling.mouse_frame_geometry.borrow().clone())
                {
                    frame.client.PrefetchDNS(url);
                }
            }
        }
        let mut direction = foundation::TextDirection::kLtr;
        let mut title = result.Title(&mut direction);
        if title.is_none() {
            title = self.DefaultToolTip(result);
            direction = foundation::TextDirection::kLtr;
        }
        let modifiers = crate::native_interaction::WithCurrentInputEvent(|current| {
            current.map_or(0, |event| match event {
                ConvertedWebInputEvent::Mouse(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Pointer(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Touch(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Gesture(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Wheel(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Keyboard(event) => event.GetModifiers(),
            })
        });
        let Some(output) = &self.owners.output else {
            return;
        };
        output.MouseDidMoveOverElement(
            self.owners.host.frame,
            interaction_output::MouseOverFacts {
                point: *location.Point(),
                has_scrollbar: result.GetScrollbar().is_some(),
                inner_node: result.InnerNode().map(|node| node.Id()),
                inner_node_or_image_map_image: result
                    .InnerNodeOrImageMapImage()
                    .map(|node| node.Identity()),
                absolute_link_url: url,
                tool_tip: title,
                tool_tip_direction: direction,
                modifiers,
            },
        );
    }
    /// ChromeClient::ClearToolTip (chrome_client.cc:235-240).
    fn ClearToolTip(&self) {
        if let Some(output) = &self.owners.output {
            output.ClearToolTip(self.owners.host.frame);
        }
    }
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &HitTestResult) {
        self.SelectCursor(location, result);
    }
    /// EventHandler::CursorUpdateTimerFired → UpdateCursor
    /// (event_handler.cc:2184-2223): unless the autoscroll overrides the
    /// cursor, the local root re-hit-tests the last known mouse position and
    /// selects the cursor again.
    fn CursorUpdateTimerFired(&self) {
        let page = &self.owners.page;
        if page.CursorOverridden() {
            return;
        }
        let host = &self.owners.host;
        let root = host.host.Root();
        // The local root has a view with a completed layout to hit-test.
        let ready = (*host.host)
            .ReadFrameView(root, |view| view.layout.Query().HasCompletedLayoutForHitTest())
            .unwrap_or(false);
        if !ready {
            return;
        }
        let handling = page.Frame(root).expect("root cursor source Interaction");
        let point = handling.source_input.mouse.LastKnownMousePositionInViewport();
        let point = (*host.host)
            .ReadFrameView(root, |view| view.ViewportToRootFrame(point))
            .expect("live root frame view");
        let location = HitTestLocation::FromPointF(point);
        let root_binding = FrameHostBinding {
            frame: root,
            host: host.host.clone(),
        };
        let result = FramePointerGeometry::new(root_binding, None)
            .HitTest(
                location.clone(),
                RequestType::kReadOnly as u32 | RequestType::kAllowChildFrameContent as u32,
            )
            .unwrap_or_else(|error| {
                std::panic::panic_any(InteractionError::SourceInput(format!(
                    "cursor timer: {error:?}"
                )))
            });
        self.SelectCursor(&location, &result.result);
    }
    fn UpdateStyleAndLayoutForContextMenu(&self) {
        self.hit.PrepareLifecycleExceptPaint();
    }
}

/// Missing capabilities are rejected while constructing the frame, before an
/// input can alter retained manager state. There are deliberately no defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequiredEventHandlerPort {
    MiddleClickAutoscroll,
}

/// The EventTarget that dispatch names for a Node of this frame's Document,
/// and the Node (with its native LayoutObject owner) for an EventTarget.
/// Nothing is cached: both directions read the live owners.
pub struct PageEventHandlerNodes {
    targets: Rc<DomEventTargets>,
}
impl PageEventHandlerNodes {
    pub fn new(targets: Rc<DomEventTargets>) -> Rc<Self> {
        Rc::new(Self { targets })
    }
    pub fn Targets(&self) -> &Rc<DomEventTargets> {
        &self.targets
    }
    /// Whether the node belongs to this frame's Document.
    pub fn OwnsNode(&self, node: &dom::Node) -> bool {
        node.ArenaId() == self.targets.DocumentOwner().borrow().GetDocument().ArenaId()
    }
    pub fn EventTarget(&self, node: &dom::Node) -> Option<EventTargetRef> {
        if !self.OwnsNode(node) {
            return None;
        }
        self.targets.LiveTarget(*node)
    }
}

/// A located point or quad mapped point by point (LocalFrameView's
/// ConvertToRootFrame / ConvertFromRootFrame of a HitTestLocation).
fn MapLocation(
    location: &HitTestLocation,
    map: impl Fn(gfx::PointF) -> gfx::PointF,
) -> HitTestLocation {
    let point = map(*location.TransformedPoint());
    if location.IsRectBasedTest() {
        let rect = location.TransformedRect();
        HitTestLocation::FromPointAndQuad(
            point,
            gfx::QuadF::new(
                map(*rect.p1()),
                map(*rect.p2()),
                map(*rect.p3()),
                map(*rect.p4()),
            ),
        )
    } else {
        HitTestLocation::FromPointF(point)
    }
}

/// EventHandler hit testing over the frame's call-scoped `FrameView`.
/// Source: core/input/event_handler.h:282-288; event_handler.cc:
/// 371-451,888-891,2633-2674; core/input/event_handling_util.cc:25-45,
/// 92-100. Document::PerformMouseEventHitTest and its hover update are
/// EventHandler's (`EventHandler::PerformMouseEventHitTest`). Readiness is
/// read from the live LocalFrameView at each source call; in particular
/// DidFirstLayout is not inferred from an empty/nonempty fragment.
pub struct PageEventHandlerHitTest {
    host: FrameHostBinding,
    geometry: FramePointerGeometry,
    controls: Rc<PagePointerScrollControlOwners>,
}
impl PageEventHandlerHitTest {
    /// The frame's view for one read; the frame's EventHandler exists only
    /// while its view does.
    fn View<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> T {
        self.host
            .ReadView(read)
            .unwrap_or_else(|error| panic!("live EventHandler frame view: {error:?}"))
    }
    /// LocalFrameView::ConvertFromRootFrame(gfx::PointF).
    fn ConvertPointFromRootFrame(&self, point: gfx::PointF) -> gfx::PointF {
        self.View(|view| {
            view.ConvertFromRootFrame(point)
                .expect("resident FrameView coordinate mapping")
        })
    }
    pub(crate) fn PrepareLifecycleExceptPaint(&self) {
        if let Err(error) = self.geometry.PrepareLifecycleExceptPaint() {
            panic!("pointer hit-test lifecycle: {error:?}");
        }
    }
    fn NewResult(&self, hit_type: u32, location: &HitTestLocation) -> HitTestResult {
        PointerHitResult::new(&HitTestResultRequest::new(hit_type, None), location)
    }
    fn Query(
        &self,
        location: &HitTestLocation,
        bits: u32,
        no_lifecycle_update: bool,
    ) -> HitTestResult {
        if !no_lifecycle_update {
            self.PrepareLifecycleExceptPaint();
        }
        match self
            .geometry
            .EventHandlerHitTestNoLifecycleUpdate(location.clone(), bits)
        {
            Ok(hit) => hit.result,
            // EventHandler::HitTestResultAtLocation (event_handler.cc:383-386):
            // a frame without its ContentLayoutObject or first layout (an
            // iframe still loading, a detached frame) hits nothing.
            Err(PointerGeometryError::NoLayout | PointerGeometryError::Detached) => {
                self.NewResult(bits, location)
            }
            Err(error) => panic!("pointer hit-test geometry: {error:?}"),
        }
    }
}
impl EventHandlerHitTest for PageEventHandlerHitTest {
    /// LocalFrame::ContentLayoutObject is not null.
    fn HasContentLayoutObject(&self) -> bool {
        self.host
            .ReadView(|view| view.layout.Pointer().HasLayoutView())
            .unwrap_or(false)
    }
    /// LocalFrame::View is not null on an attached frame.
    fn HasView(&self) -> bool {
        self.host.ReadView(|view| view.IsAttached()).unwrap_or(false)
    }
    fn DidFirstLayout(&self) -> bool {
        self.host
            .ReadView(|view| view.view.did_first_layout)
            .unwrap_or(false)
    }
    fn LifecycleUpdatesActive(&self) -> bool {
        self.host
            .ReadView(|view| view.view.lifecycle_updates_active)
            .unwrap_or(false)
    }
    fn HitTest(
        &self,
        location: &HitTestLocation,
        result: &mut HitTestResult,
        no_lifecycle_update: bool,
    ) {
        *result = self.Query(
            location,
            result.GetHitTestRequest().GetType(),
            no_lifecycle_update,
        );
    }
    // event_handler.cc:2654-2657: a target without a LayoutObject keeps the
    // document point (the query's own fallback).
    fn AbsoluteToLocalPoint(&self, node: &dom::Node, location: &HitTestLocation) -> HitTestLocation {
        let Some(id) = Some(node.Id()) else {
            return location.clone();
        };
        match self.geometry.EventHandlerAbsoluteToLocalPoint(id, location) {
            Ok(point) => point,
            Err(error) => std::panic::panic_any(error),
        }
    }
    fn HitNode(
        &self,
        node: dom::Node,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::HitTestNode> {
        match self.geometry.EventHandlerHitTestNode(node.Id()) {
            Ok(hit) => hit,
            Err(error) => std::panic::panic_any(error),
        }
    }
    fn Scrollbar(&self, result: &HitTestResult) -> Option<Rc<dyn Scrollbar>> {
        Some(
            self.controls.EventHandlerScrollbar(
                result
                    .GetScrollbar()?
                    .NativeScrollbarOwner()
                    .expect("resident hit testing returns the native scrollbar owner")
                    .clone(),
            ),
        )
    }
    fn HitTestScrollbar(
        &self,
        scrollbar: &Rc<dyn Scrollbar>,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::ScrollbarRef> {
        self.controls.HitTestScrollbar(scrollbar)
    }
    fn EnclosingLayerResizer(
        &self,
        node: &dom::Node,
    ) -> Option<Rc<dyn crate::core::input::pointer_event_manager::PointerResizeArea>> {
        self.controls.EnclosingLayerScrollableArea(node.Id())
    }
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> gfx::Point {
        let converted =
            self.ConvertPointFromRootFrame(gfx::PointF::new(point.x() as f32, point.y() as f32));
        gfx::Point::new(converted.x().round() as i32, converted.y().round() as i32)
    }
    /// LocalFrameView::ConvertToRootFrame of a location (event_handler.cc
    /// HitTestResultAtLocation): a rect test without visual overflow moves
    /// its origin only; with it, the enclosing rect of the mapped rect.
    fn ConvertLocationToRoot(
        &self,
        location: &HitTestLocation,
        visual_overflow: bool,
    ) -> HitTestLocation {
        self.View(|view| {
            if location.IsRectBasedTest() && !visual_overflow {
                let rect = location.BoundingBox();
                let point = view.ConvertToRootFrame(gfx::PointF::new(
                    rect.offset.left.ToFloat(),
                    rect.offset.top.ToFloat(),
                ));
                return HitTestLocation::FromPhysicalRect(PhysicalRect::new(
                    PhysicalOffset::FromPointFFloor(&point),
                    rect.size,
                ));
            }
            if location.IsRectBasedTest() {
                let rect = view.ConvertToRootFrameRect(gfx::RectF::from(*location.BoundingBox()));
                return HitTestLocation::FromPhysicalRect(PhysicalRect::EnclosingRect(&rect));
            }
            MapLocation(location, |point| view.ConvertToRootFrame(point))
        })
    }
    /// LocalFrameView::ConvertFromRootFrame of a location.
    fn ConvertLocationFromRoot(&self, location: &HitTestLocation) -> HitTestLocation {
        self.View(|view| {
            MapLocation(location, |point| {
                view.ConvertFromRootFrame(point)
                    .expect("resident FrameView coordinate mapping")
            })
        })
    }
    /// LocalFrameView::ViewportToFrame of a location (VisualViewport to the
    /// root frame, then ConvertFromRootFrame).
    fn ViewportToFrame(&self, location: &HitTestLocation) -> HitTestLocation {
        self.View(|view| {
            MapLocation(location, |point| {
                view.ViewportToFrame(point)
                    .expect("resident FrameView coordinate mapping")
            })
        })
    }
    fn ContentPointFromRootFrame(&self, event: &WebMouseEvent) -> HitTestLocation {
        let point = event.PositionInRootFrame();
        let point = gfx::PointF::new(point.x(), point.y());
        let point = if self.HasView() {
            self.ConvertPointFromRootFrame(point)
        } else {
            point
        };
        HitTestLocation::FromPhysicalOffset(PhysicalOffset::FromPointFRound(&point))
    }
    fn DocumentPointForMousePress(&self, event: &WebMouseEvent) -> HitTestLocation {
        let point = event.PositionInRootFrame();
        self.ConvertLocationFromRoot(&HitTestLocation::FromPoint(gfx::Point::new(
            point.x().floor() as i32,
            point.y().floor() as i32,
        )))
    }
    fn HitTestResultInFrame(&self, hit_type: u32, location: &HitTestLocation) -> HitTestResult {
        debug_assert!(!location.IsRectBasedTest());
        let result = self.NewResult(hit_type, location);
        if !self.HasContentLayoutObject() {
            return result;
        }
        // No unbounded activation producer exists; the source feature is
        // disabled, so LocalFrameView never reports active unbounded
        // elements.
        let unbounded_enabled = foundation::RuntimeEnabledFeatures::UnboundedElementEnabled();
        assert!(
            !unbounded_enabled,
            "unbounded FrameView owner is required when enabled"
        );
        if self.HasView()
            && !location.Intersects(&PhysicalRect::new(
                PhysicalOffset::default(),
                self.View(|view| view.view.physical_size),
            ))
        {
            return result;
        }
        self.Query(location, hit_type, false)
    }
}
