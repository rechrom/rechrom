//! LocalFrame/View leaves for the synchronous source EventHandler binding,
//! implemented once on the frame's `FrameClient`.
//! Chromium: local_frame_view.cc:735-741,4594-4673; event_handler.cc:412-442.
//! FrameTree and Layout retain ownership; the client holds identity only and
//! resolves its frame in the tree for each call.
use super::local_frame::{FrameTree, LocalFrameView};
use super::*;
use foundation::{ LayoutUnit, PhysicalRect, PhysicalSize};
use interaction::embedder::event_handler::{
    PageEventHandlerFrameDomain, PageEventHandlerFrameInputClient, PageEventHandlerSubframe,
};
use interaction::embedder::event_handler::{
    PageEventHandlerCoordinates, PageEventHandlerHitTestLifecycle,
};
use interaction::events::EventTargetRef;
use interaction::embedder::event_handler::{
    FrameDiscardInput,
    FrameStability,
    event_handling_util::{self},
};
use interaction::embedder::hit_test::HitTestLocation;
use interaction::{
    events::TimeTicks,
    input_events::web::{WebGestureEvent, WebInputEvent, WebMouseEvent},
};

/// One call's view of a frame: the live tree and the frame's identity in it.
/// Built per call and never retained, so no binding outlives the input
/// transaction that resolved it (event_handler_binding.rs).
pub(super) struct EventHandlerFrameAt {
    pub domain: Rc<FrameTree>,
    pub token: u64,
}

#[allow(non_snake_case)]
impl FrameClient {
    /// The frame this client serves, resolved in its live tree for one call;
    /// None once the frame or its tree is gone.
    pub(super) fn EventHandlerFrameAt(&self) -> Option<EventHandlerFrameAt> {
        let frame = self.Frame()?;
        Some(EventHandlerFrameAt {
            domain: frame.Tree()?,
            token: frame.state.Identity(),
        })
    }
    pub(super) fn EventHandlerFrame(&self) -> EventHandlerFrameAt {
        self.EventHandlerFrameAt()
            .expect("live EventHandler Frame domain")
    }
}

#[allow(non_snake_case)]
impl EventHandlerFrameAt {
    pub(super) fn new(domain: &Rc<FrameTree>, token: u64) -> Self {
        Self {
            domain: domain.clone(),
            token,
        }
    }
    pub(super) fn IsMainFrame(&self) -> bool {
        self.token == self.domain.root
    }
    pub(super) fn View(&self) -> Option<Rc<LocalFrameView>> {
        Some(self.domain.FrameDocument(self.token)?.view.clone())
    }
    pub(super) fn Identity(&self) -> Option<Rc<()>> {
        Some(
            self.domain
                .FocusInteraction(self.token)?
                .SourceInputOwners()
                .pointer_frame
                .identity
                .clone(),
        )
    }
    pub(super) fn IsAttached(&self) -> bool {
        let domain = &self.domain;
        if self.IsMainFrame() {
            // The main frame's current Document (LocalFrame::GetDocument).
            domain.main_frame.Page().is_some()
                && domain.main_frame.CurrentDocument().is_some_and(|current| {
                    current.document.borrow().GetDocument().IsActive()
                })
        } else {
            domain.Frame(self.token).is_some_and(|frame| {
                frame.state.Lifecycle().GetState()
                    == dom::frame_lifecycle::FrameLifecycleState::Attached
            })
        }
    }
    fn IsDescendantOf(&self, identity: &Rc<()>) -> bool {
        let domain = &self.domain;
        let mut token = self.token;
        while let Some(frame) = domain.Frame(token) {
            token = frame.parent;
            if domain.FocusInteraction(token).is_some_and(|owner| {
                Rc::ptr_eq(identity, &owner.SourceInputOwners().pointer_frame.identity)
            }) {
                return true;
            }
        }
        false
    }
    fn ParentLocalFrameIdentity(&self) -> Option<Rc<()>> {
        let domain = &self.domain;
        let parent = domain.Frame(self.token)?.parent;
        Some(
            domain
                .FocusInteraction(parent)?
                .SourceInputOwners()
                .pointer_frame
                .identity
                .clone(),
        )
    }
    pub(super) fn FocusedCoreFrameIdentity(&self) -> Option<Rc<()>> {
        self.FocusFrameIdentity(true)
    }
    pub(super) fn FocusedLocalFrameInWidgetIdentity(&self) -> Option<Rc<()>> {
        self.FocusFrameIdentity(false)
    }
    fn FocusFrameIdentity(&self, main_frame_fallback: bool) -> Option<Rc<()>> {
        let domain = &self.domain;
        let controller = domain.FocusControllerOwner();
        let frame = match controller {
            Some(controller) if main_frame_fallback => controller.FocusedOrMainFrame()?,
            Some(controller) => controller.FocusedFrame()?,
            None if main_frame_fallback => domain.FocusFrame(domain.root)?,
            None => return None,
        };
        if !frame.IsLocalFrame()
            || !Rc::ptr_eq(&frame.LocalFrameRoot(), &domain.FocusFrame(domain.root)?)
        {
            return None;
        }
        let token = domain
            .focus_frames
            .borrow()
            .iter()
            .find_map(|(token, owner)| {
                let owner: interaction::embedder::focus::FocusFrameRef =
                    owner.clone();
                Rc::ptr_eq(&owner, &frame).then_some(*token)
            })?;
        Some(
            domain
                .FocusInteraction(token)?
                .SourceInputOwners()
                .pointer_frame
                .identity
                .clone(),
        )
    }
    fn OwnerElement(&self) -> Option<EventTargetRef> {
        let domain = &self.domain;
        let frame = domain.Frame(self.token)?;
        let document = domain.Document(frame.parent)?.Handle();
        let owner = frame.state.Owner()?;
        let targets = domain.FocusInteraction(frame.parent)?.Query().DOMEventTargets(&document);
        // The owner element is a live node of the parent Document; the
        // element is its own EventTarget.
        targets.ReadDocument(|document| owner.Index(document))?;
        Some(targets.Target(owner))
    }
    fn NodeFrameIdentity(&self, target: &EventTargetRef) -> Option<Rc<()>> {
        let domain = &self.domain;
        let tokens = std::iter::once(domain.root)
            .chain(domain.frames.borrow().keys().copied().collect::<Vec<_>>())
            .collect::<Vec<_>>();
        for token in tokens {
            let Some(document) = domain.Document(token) else {
                continue;
            };
            let Some(engine) = domain.FocusInteraction(token) else {
                continue;
            };
            let targets = engine.Query().DOMEventTargets(&document.Handle());
            if targets.DocumentArenaId(target)
                == Some(targets.ReadDocument(|document| document.ArenaId()))
            {
                return Some(engine.SourceInputOwners().pointer_frame.identity.clone());
            }
        }
        None
    }
    pub(super) fn HitNodeFrameIdentity(
        &self,
        node: &dom::Node,
    ) -> Option<Rc<()>> {
        let id = node.Id();
        let identity = node.Identity();
        let domain = &self.domain;
        let tokens = std::iter::once(domain.root)
            .chain(domain.frames.borrow().keys().copied().collect::<Vec<_>>())
            .collect::<Vec<_>>();
        for token in tokens {
            let Some(document) = domain.Document(token) else {
                continue;
            };
            let matches = {
                let document = document.borrow();
                let document = document.GetDocument();
                document
                    .FindNodeById(id)
                    .is_some_and(|index| document.NodeHandle(index).Identity() == identity)
            };
            if matches {
                return Some(
                    domain
                        .FocusInteraction(token)?
                        .SourceInputOwners()
                        .pointer_frame
                        .identity
                        .clone(),
                );
            }
        }
        None
    }
    fn AdjustmentScales(&self) -> (f32, f32, f32) {
        let page = self.domain.main_frame.Page().expect("attached frame scales");
        let device = page.constraints.borrow().device_pixel_ratio as f32;
        let page_scale = page.web_view_zoom.borrow().Scale();
        (device, 1.0, page_scale)
    }
    pub(super) fn NativeFrameSource(
        &self,
        identity: &Rc<()>,
    ) -> Option<Rc<interaction::embedder::event_handler::PageEventHandlerSource>> {
        let domain = &self.domain;
        domain
            .FocusInteraction(domain.EventHandlerFrameToken(identity)?)?
            .NativeFrameSource()
    }
    fn PointToRoot(&self, point: gfx::PointF) -> gfx::PointF {
        let domain = &self.domain;
        if self.IsMainFrame() {
            return point;
        }
        domain.MapChildPoint(
            &domain.Frame(self.token).expect("attached child Frame"),
            point,
        )
    }
    fn PointFromRoot(&self, point: gfx::PointF) -> gfx::PointF {
        self.domain
            .RootPointToFrameFloat(self.token, point)
            .expect("resident FrameView coordinate mapping")
    }
    // LocalFrameView::RectInParentIsStableForIOv2 (local_frame_view.cc):
    // stable for 500 ms here and in every ancestor frame.
    fn RectInParentIsStableForIOv2(&self, timestamp: TimeTicks) -> bool {
        let Some(view) = self.View() else {
            return false;
        };
        if timestamp
            .ToInternalValue()
            .saturating_sub(view.rect_in_parent_stable_since_for_iov2.get())
            < 500_000
        {
            return false;
        }
        self.domain.Frame(self.token).is_none_or(|frame| {
            EventHandlerFrameAt::new(&self.domain, frame.parent)
                .RectInParentIsStableForIOv2(timestamp)
        })
    }
    fn RectInParentIsStable(&self, timestamp: TimeTicks) -> bool {
        let Some(view) = self.View() else {
            return false;
        };
        if timestamp.ToInternalValue() < view.rect_in_parent_stable_since.get() {
            return false;
        }
        self.domain.Frame(self.token).is_none_or(|frame| {
            EventHandlerFrameAt::new(&self.domain, frame.parent).RectInParentIsStable(timestamp)
        })
    }
    fn ShouldDiscard(&self, stability: &dyn FrameStability, event: &WebInputEvent) -> bool {
        let domain = &self.domain;
        let document = domain
            .Document(self.token)
            .expect("attached Frame Document");
        let root = domain
            .Document(domain.root)
            .expect("attached local root Document");
        let cross_origin = !document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .CanAccess(
                root.borrow()
                    .GetDocument()
                    .SecurityContext()
                    .Origin()
                    .as_ref(),
            );
        event_handling_util::ShouldDiscardEventTargetingFrame(
            event,
            &FrameDiscardInput {
                is_cross_origin_to_outermost_main_frame: cross_origin,
                needs_occlusion_tracking: self
                    .View()
                    .is_some_and(|view| view.needs_occlusion_tracking.get()),
                view: stability,
            },
            false,
        ) // features::kDiscardInputEventsToRecentlyMovedFrames defaults off.
    }
    fn MapLocation(
        &self,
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
}
impl FrameStability for FrameClient {
    fn RectInParentIsStableForIOv2(&self, timestamp: TimeTicks) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.RectInParentIsStableForIOv2(timestamp))
    }
    fn RectInParentIsStable(&self, timestamp: TimeTicks) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.RectInParentIsStable(timestamp))
    }
}
impl PageEventHandlerFrameInputClient for FrameClient {
    fn HasClient(&self) -> bool {
        self.EventHandlerFrameAt().is_some_and(|frame| {
            frame.IsAttached() && frame.domain.main_frame.Page().is_some()
        })
    }
    fn SetMouseCapture(&self, capture: bool) {
        self.EventHandlerFrame()
            .domain
            .main_frame
            .Page()
            .expect("attached capture client")
            .client
            .borrow_mut()
            .CaptureMouseEventsToWidget(capture);
    }
    fn ShouldDiscardEventTargetingFrame(&self, event: &WebMouseEvent) -> bool {
        self.EventHandlerFrame().ShouldDiscard(self, event)
    }
    fn ShouldDiscardGestureEventTargetingFrame(&self, event: &WebGestureEvent) -> bool {
        self.EventHandlerFrame().ShouldDiscard(self, event)
    }
    fn NotifyUserActivation(&self) {
        use interaction::input_events::web::UserActivationNotificationType;
        let frame = self.EventHandlerFrame();
        let domain = &frame.domain;
        let now = domain
            .main_frame
            .Page()
            .expect("attached activation client")
            .InteractionEventClock()
            .Now();
        let activate = |token| {
            if let Some(engine) = domain.FocusInteraction(token) {
                engine
                    .SourceInputOwners()
                    .pointer_frame
                    .activation
                    .borrow_mut()
                    .Activate(UserActivationNotificationType::kInteraction, now);
            }
        };
        // Frame::NotifyUserActivationInFrameTree, frame.cc:306-344: first
        // ancestors, then all same-origin local frames in the same Page.
        let mut token = frame.token;
        loop {
            activate(token);
            let Some(frame) = domain.Frame(token) else {
                break;
            };
            token = frame.parent;
        }
        let document = domain.Document(frame.token).expect("activation Document");
        let origin = document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone();
        let tokens = std::iter::once(domain.root)
            .chain(domain.frames.borrow().keys().copied().collect::<Vec<_>>())
            .collect::<Vec<_>>();
        for token in tokens {
            if domain.Document(token).is_some_and(|document| {
                origin.CanAccess(
                    document
                        .borrow()
                        .GetDocument()
                        .SecurityContext()
                        .Origin()
                        .as_ref(),
                )
            }) {
                activate(token);
            }
        }
    }
    fn SetCaretBlinkingSuspended(&self, suspended: bool) {
        let frame = self.EventHandlerFrame();
        frame
            .domain
            .FrameDocument(frame.token)
            .expect("attached caret owner")
            .editing
            .caret
            .borrow_mut()
            .SetCaretBlinkingSuspended(suspended);
    }
}
impl PageEventHandlerHitTestLifecycle for FrameClient {
    fn HasContentLayoutObject(&self) -> bool {
        self.EventHandlerFrameAt()
            .and_then(|frame| {
                frame
                    .domain
                    .WithLayout(frame.token, |layout| layout.Pointer().HasLayoutView())
            })
            .unwrap_or(false)
    }
    fn HasView(&self) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.IsAttached() && frame.View().is_some())
    }
    fn DidFirstLayout(&self) -> bool {
        self.EventHandlerFrameAt()
            .and_then(|frame| frame.View())
            .is_some_and(|view| view.DidFirstLayout())
    }
    fn LifecycleUpdatesActive(&self) -> bool {
        self.EventHandlerFrameAt()
            .and_then(|frame| frame.View())
            .is_some_and(|view| view.LifecycleUpdatesActive())
    }
    fn FrameViewSize(&self) -> PhysicalSize {
        let frame = self.EventHandlerFrame();
        // The main frame's view is sized by the Page's available size; a
        // child's view carries its own size.
        if frame.IsMainFrame() {
            let page = frame.domain.main_frame.Page().expect("live local root");
            let constraints = page.constraints.borrow();
            PhysicalSize::new(
                LayoutUnit::from_f64(constraints.available_size.width),
                LayoutUnit::from_f64(constraints.available_size.height),
            )
        } else {
            let size = frame.View().expect("attached child view").size.get();
            PhysicalSize::new(
                LayoutUnit::from_f64(size.width() as f64),
                LayoutUnit::from_f64(size.height() as f64),
            )
        }
    }
    fn UnboundedElementEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::UnboundedElementEnabled()
    }
    fn HasActiveUnboundedElements(&self) -> bool {
        assert!(
            !foundation::RuntimeEnabledFeatures::UnboundedElementEnabled(),
            "unbounded FrameView owner is required when enabled"
        );
        false
    }
}
impl PageEventHandlerCoordinates for FrameClient {
    fn ConvertLocationToRoot(
        &self,
        location: &HitTestLocation,
        visual_overflow: bool,
    ) -> HitTestLocation {
        let frame = self.EventHandlerFrame();
        if location.IsRectBasedTest() && !visual_overflow {
            let rect = location.BoundingBox();
            let point = frame.PointToRoot(gfx::PointF::new(
                rect.offset.left.ToFloat(),
                rect.offset.top.ToFloat(),
            ));
            return HitTestLocation::FromPhysicalRect(PhysicalRect::new(
                foundation::PhysicalOffset::FromPointFFloor(&point),
                rect.size,
            ));
        }
        if location.IsRectBasedTest() {
            let domain = &frame.domain;
            let rect = gfx::RectF::from(*location.BoundingBox());
            let rect = if frame.IsMainFrame() {
                rect
            } else {
                domain.MapChildRect(
                    &domain.Frame(frame.token).expect("attached child Frame"),
                    rect,
                )
            };
            return HitTestLocation::FromPhysicalRect(PhysicalRect::EnclosingRect(&rect));
        }
        frame.MapLocation(location, |point| frame.PointToRoot(point))
    }
    fn ConvertLocationFromRoot(&self, location: &HitTestLocation) -> HitTestLocation {
        let frame = self.EventHandlerFrame();
        frame.MapLocation(location, |point| frame.PointFromRoot(point))
    }
    fn ViewportToFrame(&self, location: &HitTestLocation) -> HitTestLocation {
        let frame = self.EventHandlerFrame();
        let page = frame.domain.main_frame.Page().expect("live local root");
        frame.MapLocation(location, |point| {
            frame.PointFromRoot(page.web_view_zoom.borrow().ViewportToRootFrame(point))
        })
    }
    fn ConvertPointFromRootFrame(&self, point: gfx::PointF) -> gfx::PointF {
        self.EventHandlerFrame().PointFromRoot(point)
    }
}

impl FrameTree {
    pub(super) fn BindChildEventHandler(self: &Rc<Self>, token: u64) {
        assert_ne!(token, self.root);
        let Some(engine) = self.FocusInteraction(token) else {
            return;
        };
        engine.Bind(interaction::mutation::InteractionBinding::AnchorNavigationHost(
            self.AnchorNavigationHost(token)
                .map(|host| host as Rc<dyn interaction::mutation::AnchorNavigationHost>),
        ));
        if engine.NativeFrameSource().is_some() {
            return;
        }
        let document = self
            .Document(token)
            .expect("current child input Document")
            .Handle();
        engine.SetEventHandlerEmbedding(
            &document,
            super::native_event_handler_host::NativeEventHandlerEmbedding::new(self, token),
        );
    }
    pub(super) fn EventHandlerFrameToken(&self, identity: &Rc<()>) -> Option<u64> {
        if self.FocusInteraction(self.root).is_some_and(|engine| {
            Rc::ptr_eq(identity, &engine.SourceInputOwners().pointer_frame.identity)
        }) {
            return Some(self.root);
        }
        self.frames.borrow().keys().copied().find(|token| {
            self.FocusInteraction(*token).is_some_and(|engine| {
                Rc::ptr_eq(identity, &engine.SourceInputOwners().pointer_frame.identity)
            })
        })
    }
}
impl PageEventHandlerFrameDomain for FrameClient {
    fn FocusedCoreFrameIdentity(&self) -> Option<Rc<()>> {
        self.EventHandlerFrameAt()?.FocusedCoreFrameIdentity()
    }
    fn FocusedLocalFrameInWidgetIdentity(&self) -> Option<Rc<()>> {
        self.EventHandlerFrameAt()?.FocusedLocalFrameInWidgetIdentity()
    }
    fn ParentLocalFrameIdentity(&self) -> Option<Rc<()>> {
        self.EventHandlerFrameAt()?.ParentLocalFrameIdentity()
    }
    fn OwnerElement(&self) -> Option<EventTargetRef> {
        self.EventHandlerFrameAt()?.OwnerElement()
    }
    fn NodeFrameIdentity(&self, target: &EventTargetRef) -> Option<Rc<()>> {
        self.EventHandlerFrameAt()?.NodeFrameIdentity(target)
    }
    fn HitNodeFrameIdentity(
        &self,
        node: &dom::Node,
    ) -> Option<Rc<()>> {
        self.EventHandlerFrameAt()?.HitNodeFrameIdentity(node)
    }
    fn AdjustmentScales(&self) -> (f32, f32, f32) {
        self.EventHandlerFrame().AdjustmentScales()
    }
    fn Identity(&self) -> Rc<()> {
        self.EventHandlerFrameAt()
            .and_then(|frame| frame.Identity())
            .expect("live EventHandler frame identity")
    }
    fn LocalFrameRootIdentity(&self) -> Rc<()> {
        let frame = self.EventHandlerFrame();
        let domain = &frame.domain;
        domain
            .FocusInteraction(domain.root)
            .expect("local root input owner")
            .SourceInputOwners()
            .pointer_frame
            .identity
            .clone()
    }
    fn HasPage(&self) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.domain.main_frame.Page().is_some())
    }
    fn IsAttached(&self) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.IsAttached())
    }
    fn IsOutermostMainFrame(&self) -> bool {
        self.EventHandlerFrameAt()
            .is_some_and(|frame| frame.IsMainFrame())
    }
    fn IsDescendantOf(&self, identity: &Rc<()>) -> bool {
        self.EventHandlerFrame().IsDescendantOf(identity)
    }
    fn SubframeForTarget(&self, target: &EventTargetRef) -> PageEventHandlerSubframe {
        // EventTarget::ToNode; layout output still names nodes by id.
        let Some(id) = target.ToNode().map(|node| node.Id()) else {
            return PageEventHandlerSubframe::None;
        };
        let frame = self.EventHandlerFrame();
        let domain = &frame.domain;
        let Some(token) = frame
            .NodeFrameIdentity(target)
            .and_then(|identity| domain.EventHandlerFrameToken(&identity))
        else {
            return PageEventHandlerSubframe::None;
        };
        // EventHandler's canonical node registry has already admitted target
        // to this Document. Match event_handling_util.cc's LayoutEmbeddedContent
        // gate before asking the DOM-owned content-frame relation.
        let embedded = domain
            .WithLayout(token, |layout| {
                layout
                    .Query().Output()
                    .and_then(|output| output.Node(id))
                    .and_then(|node| node.EmbeddedChildFrameSize())
                    .is_some()
            })
            .unwrap_or(false);
        if !embedded {
            return PageEventHandlerSubframe::None;
        }
        let Some(document) = domain.Document(token) else {
            return PageEventHandlerSubframe::None;
        };
        let frame = {
            let document = document.borrow();
            let document = document.GetDocument();
            document
                .FindNodeById(id)
                .and_then(|node| document.ContentFrame(node))
        };
        let Some(frame) = frame else {
            return PageEventHandlerSubframe::None;
        };
        if frame.IsRemoteFrame() {
            return PageEventHandlerSubframe::Remote;
        }
        let Some(owner) = domain.FocusInteraction(frame.Identity()) else {
            return PageEventHandlerSubframe::None;
        };
        PageEventHandlerSubframe::Local(owner.SourceInputOwners().pointer_frame.identity.clone())
    }
}
