//! Widget ingress leaves. Chromium widget_event_handler.cc:20-54 and
//! web_frame_widget_impl.cc:3507-3509. Retained services contain no Page loan.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;
use interaction::input_events::{ConvertedWebInputEvent, InputEvent, WebGestureEvent};
use interaction::{output::InteractionError, embedder::event_handler::InteractionHost};
use interaction::embedder::event_handler::{
    LocalFrameView,
    web_input_event_conversion::{self as conversion},
};
use interaction::{
    events::TimeTicks,
    input_events::web::{
        WebInputEventPayload, WebKeyboardEvent, WebMouseEvent, WebMouseWheelEvent, WebPointerEvent,
    },
};

/// LocalFrameView's mandatory LayoutShiftTracker. The concrete source owner
/// consumes the full payload because hovering pointerdown has distinct policy.
pub(super) trait LayoutShiftInputTracker {
    fn CurrentDocumentMatches(&self) -> bool;
    fn NotifyInput(&self, event: &dyn WebInputEventPayload);
}
/// ExistingAXObjectCache is optional in Chromium. Keeping the cache optional
/// preserves that gate without replacing a missing cache with another owner.
pub(super) trait TouchAccessibilityCache {
    fn OnTouchAccessibilityHover(&self, point: gfx::Point);
}
/// Nullable ChromeClientImpl services. These are absent unless an embedding
/// installs the corresponding real client; a notification is never fabricated.
pub(super) trait AutofillInputClient {
    fn WillDispatchPointerDown(&self, frame: u64, node: u64);
    fn DidDispatchMouseDown(&self, frame: u64, node: u64);
}
pub(super) trait RecordReplayInputClient {
    fn DidDispatchMouseDown(&self, frame: u64, node: u64);
}
pub(super) trait PrescientNetworking {
    fn IsDNSPrefetchEnabled(&self, frame: u64) -> bool;
    fn PrefetchDNS(&self, url: Option<&str>);
}
#[derive(Default)]
pub(super) struct NativeEventHandlerHostState {
    pub plugins: crate::plugin_registry::PagePluginRegistry,
    pub layout_shift_trackers: RefCell<HashMap<u64, Rc<dyn LayoutShiftInputTracker>>>,
    pub accessibility_caches: RefCell<HashMap<u64, Rc<dyn TouchAccessibilityCache>>>,
    pub system_cursor_size_dip: Cell<Option<interaction::output::SizeF>>,
    pub autofill_clients: RefCell<HashMap<u64, Rc<dyn AutofillInputClient>>>,
    pub record_replay_clients: RefCell<HashMap<u64, Rc<dyn RecordReplayInputClient>>>,
    pub prescient_networking: RefCell<HashMap<u64, Rc<dyn PrescientNetworking>>>,
}

/// The ChromeClient effects now come from the engine's OutputUnit; the name
/// stays for the embedder's PageClient.
pub use interaction::output::ChromeEffect as EventHandlerChromeEffect;

thread_local! {
    /// CurrentInputEvent is widget-thread state, including synchronous reentry.
    static CURRENT_INPUT: RefCell<Option<ConvertedWebInputEvent>> = const { RefCell::new(None) };
}
struct CurrentInputScope(Option<ConvertedWebInputEvent>);
pub(super) fn CurrentInputStartTime() -> Option<TimeTicks> {
    CURRENT_INPUT.with(|current| {
        let current = current.borrow();
        Some(match current.as_ref()? {
            ConvertedWebInputEvent::Mouse(e) => e.TimeStamp(),
            ConvertedWebInputEvent::Pointer(e) => e.TimeStamp(),
            ConvertedWebInputEvent::Touch(e) => e.TimeStamp(),
            ConvertedWebInputEvent::Gesture(e) => e.TimeStamp(),
            ConvertedWebInputEvent::Wheel(e) => e.TimeStamp(),
            ConvertedWebInputEvent::Keyboard(e) => e.TimeStamp(),
        })
    })
}
pub(super) fn CurrentInputNavigationModifiers(
) -> Option<interaction::embedder::navigation::NavigationEventModifiers> {
    use interaction::embedder::navigation::CurrentInputNavigationModifiers;
    CURRENT_INPUT.with(|current| {
        let event = current.borrow();
        match event.as_ref()? {
            ConvertedWebInputEvent::Mouse(event) => CurrentInputNavigationModifiers(event),
            ConvertedWebInputEvent::Pointer(event) => CurrentInputNavigationModifiers(event),
            ConvertedWebInputEvent::Touch(event) => CurrentInputNavigationModifiers(event),
            ConvertedWebInputEvent::Gesture(event) => CurrentInputNavigationModifiers(event),
            ConvertedWebInputEvent::Wheel(event) => CurrentInputNavigationModifiers(event),
            ConvertedWebInputEvent::Keyboard(event) => CurrentInputNavigationModifiers(event),
        }
    })
}
impl Drop for CurrentInputScope {
    fn drop(&mut self) {
        CURRENT_INPUT.with(|current| *current.borrow_mut() = self.0.take());
    }
}

use super::local_frame_event_handler::EventHandlerFrameAt;

/// The widget's frame tree; WebFrameWidgetImpl reaches its local root
/// (Page::MainFrame) and its Page through it (LocalFrame::GetPage).
fn WidgetTree(client: &FrameClient) -> Result<Rc<FrameTree>, InteractionError> {
    client.Tree().ok_or(InteractionError::DetachedFrame)
}
/// The widget's local root (Page::MainFrame).
fn LocalRoot(client: &FrameClient) -> Result<Rc<LocalFrame>, InteractionError> {
    Ok(WidgetTree(client)?.main_frame.clone())
}
fn RootViewExists(client: &FrameClient) -> bool {
    client
        .Tree()
        .is_some_and(|domain| EventHandlerFrameAt::new(&domain, domain.root).View().is_some())
}
fn RootConversionView(client: &FrameClient) -> Result<InputConversionView, InteractionError> {
    if !RootViewExists(client) {
        return Err(InteractionError::DetachedFrame);
    }
    Ok(InputConversionView)
}
/// The current local root has no active VisualViewport or elastic overscroll.
/// This is the same source state used by the frame scroll host. CSS zoom is not
/// LocalFrameView::InputEventsScaleFactor (local_frame_view.cc:2082-2085).
struct InputConversionView;
impl LocalFrameView for InputConversionView {
    fn LocalFrameRootView(&self) -> Option<&dyn LocalFrameView> {
        Some(self)
    }
    fn InputEventsScaleFactor(&self) -> f32 {
        1.0
    }
    fn VisualViewportVisibleRectOrigin(&self) -> gfx::PointF {
        Default::default()
    }
    fn ElasticOverscroll(&self) -> conversion::Vector2dF {
        Default::default()
    }
}
/// The widget half of the frame's client: every frame's client reaches the
/// local root's widget (WebFrameWidgetImpl), as Blink's frames share their
/// local root's FrameWidget.
impl InteractionHost for FrameClient {
    fn HasLocalRoot(&self) -> bool {
        self.Tree()
            .is_some_and(|domain| EventHandlerFrameAt::new(&domain, domain.root).IsAttached())
    }
    fn HandlePopupKeyEvent(
        &self,
        _event: &WebKeyboardEvent,
    ) -> Result<
        Option<
            interaction::output::WebInputEventResult,
        >,
        InteractionError,
    > {
        // WebFrameWidgetImpl::HandleKeyEvent/HandleCharEvent forward to a
        // co-located PagePopup when ChromeClient owns one. Rechrom presents
        // popups as independent Page domains: BrowserHost selects the active
        // popup Page before dispatch, so this widget has no local PagePopup.
        Ok(None)
    }
    fn PagePopupCopyPasteEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::PagePopupCopyPasteEnabled()
    }
    fn FocusedPluginKeyboardState(
        &self,
    ) -> Result<
        interaction::embedder::event_handler::FocusedPluginKeyboardState,
        InteractionError,
    > {
        use interaction::embedder::event_handler::FocusedPluginKeyboardState;
        let domain = WidgetTree(self)?;
        let root = EventHandlerFrameAt::new(&domain, domain.root);
        let Some(token) = root
            .FocusedLocalFrameInWidgetIdentity()
            .and_then(|identity| domain.EventHandlerFrameToken(&identity))
        else {
            return Ok(FocusedPluginKeyboardState::NotEmbeddedObject);
        };
        let Some(focused) = domain
            .FocusInteraction(token)
            .and_then(|interaction| interaction.Query().DocumentActiveElementNode())
        else {
            return Ok(FocusedPluginKeyboardState::NotEmbeddedObject);
        };
        let embedded = domain
            .WithLayout(token, |layout| {
                layout
                    .EventRegistry()
                    .EventRegistryLayout(Some(focused))
                    .is_some_and(|layout| layout.IsEmbeddedObject())
            })
            .unwrap_or(false);
        if !embedded {
            return Ok(FocusedPluginKeyboardState::NotEmbeddedObject);
        }
        let document = domain
            .Document(token)
            .ok_or(InteractionError::DetachedFrame)?;
        let owner = {
            let document = document.borrow();
            let document = document.GetDocument();
            let node = document
                .FindNodeById(focused)
                .ok_or(InteractionError::DetachedFrame)?;
            document.NodeHandle(node)
        };
        let page = LocalRoot(self)?.Page().ok_or(InteractionError::DetachedFrame)?;
        let supports_keyboard_focus =
            match page.native_event_handler_host.plugins.LookupPlugin(owner) {
                crate::plugin_registry::PluginInstanceLookup::Unsupported => None,
            };
        Ok(FocusedPluginKeyboardState::EmbeddedObject {
            supports_keyboard_focus,
        })
    }
    fn HasRootView(&self) -> bool {
        RootViewExists(self)
    }
    fn EnterCurrentInputEvent(
        &self,
        event: &ConvertedWebInputEvent,
    ) -> Result<Box<dyn std::any::Any>, InteractionError> {
        let previous = CURRENT_INPUT.with(|current| current.replace(Some(event.clone())));
        Ok(Box::new(CurrentInputScope(previous)))
    }
    fn InputTimestamp(&self, input: &InputEvent) -> Result<TimeTicks, InteractionError> {
        let page = LocalRoot(self)?.Page().ok_or(InteractionError::DetachedFrame)?;
        let instant = match input {
            InputEvent::Touch(event) => event.timestamp,
            InputEvent::Key(event) => event.timestamp,
            InputEvent::Wheel(event) => event.timestamp,
            InputEvent::Gesture(event) => return Ok(event.TimeStamp()),
            _ => None,
        }
        .unwrap_or_else(std::time::Instant::now);
        use interaction::input_events::HostInputClock;
        let timestamp = page.compositor_executor.TimeForInstant(instant);
        Ok(timestamp)
    }
    fn NotifyInput(&self, event: &dyn WebInputEventPayload) -> Result<(), InteractionError> {
        let domain = WidgetTree(self)?;
        let page = LocalRoot(self)?.Page().ok_or(InteractionError::DetachedFrame)?;
        if RootViewExists(self) {
            let replace_tracker = page
                .native_event_handler_host
                .layout_shift_trackers
                .borrow()
                .get(&domain.root)
                .is_none_or(|tracker| !tracker.CurrentDocumentMatches());
            if replace_tracker {
                page.native_event_handler_host
                    .layout_shift_trackers
                    .borrow_mut()
                    .insert(
                        domain.root,
                        super::layout_shift_input::PageLayoutShiftInputTracker::new(
                            &domain,
                            domain.root,
                        ),
                    );
            }
            let tracker = page
                .native_event_handler_host
                .layout_shift_trackers
                .borrow()
                .get(&domain.root)
                .cloned()
                .ok_or_else(|| {
                    InteractionError::SourceInput(
                        "LocalFrameView::LayoutShiftTracker is not bound".into(),
                    )
                })?;
            tracker.NotifyInput(event);
        }
        page.MainWindowPerformanceTiming()
            .EventTimingSource()
            .ResponsivenessMetrics()
            .borrow_mut()
            .SetCurrentInteractionEventQueuedTimestamp(event.Event().QueuedTimeStamp());
        Ok(())
    }
    fn TouchAccessibilityHover(&self, event: &WebMouseEvent) -> Result<(), InteractionError> {
        let domain = WidgetTree(self)?;
        let page = LocalRoot(self)?.Page().ok_or(InteractionError::DetachedFrame)?;
        let transformed = InteractionHost::TransformMouseEvent(self, event)?;
        let point = transformed.PositionInRootFrame();
        let location =
            interaction::embedder::hit_test::HitTestLocation::FromPoint(
                gfx::Point::new(point.x().floor() as i32, point.y().floor() as i32),
            );
        use interaction::embedder::hit_test::PagePointerGeometry;
        let mut hit = super::pointer_geometry::PagePointerGeometryProvider(Rc::downgrade(&page))
            .HitTest(
                location,
                interaction::embedder::hit_test::RequestType::kReadOnly
                    as u32
                    | interaction::embedder::hit_test::RequestType::kActive
                        as u32,
            )
            .map_err(|error| {
                InteractionError::SourceInput(format!("accessibility hover: {error:?}"))
            })?
            .result;
        hit.SetToShadowHostIfInUAShadowRoot();
        if hit.InnerNodeFrame().is_some() {
            let token = hit.InnerNode().and_then(|node| {
                let id = node.Id();
                let identity = node.Identity();
                std::iter::once(domain.root)
                    .chain(domain.frames.borrow().keys().copied())
                    .find(|token| {
                        domain.Document(*token).is_some_and(|document| {
                            let owner = document.borrow();
                            let document = owner.GetDocument();
                            document.FindNodeById(id).is_some_and(|index| {
                                document.NodeHandle(index).Identity() == identity
                            })
                        })
                    })
            });
            if let Some(cache) = token.and_then(|token| {
                page.native_event_handler_host
                    .accessibility_caches
                    .borrow()
                    .get(&token)
                    .cloned()
            }) {
                cache.OnTouchAccessibilityHover(hit.RoundedPointInInnerNodeFrame());
            }
        }
        Ok(())
    }
    fn TransformMouseEvent(
        &self,
        event: &WebMouseEvent,
    ) -> Result<WebMouseEvent, InteractionError> {
        Ok(conversion::TransformWebMouseEvent(
            Some(&RootConversionView(self)?),
            event,
        ))
    }
    fn TransformPointerEvent(
        &self,
        event: &WebPointerEvent,
    ) -> Result<WebPointerEvent, InteractionError> {
        Ok(conversion::TransformWebPointerEvent(
            Some(&RootConversionView(self)?),
            event,
        ))
    }
    fn TransformWheelEvent(
        &self,
        event: &WebMouseWheelEvent,
    ) -> Result<WebMouseWheelEvent, InteractionError> {
        Ok(conversion::TransformWebMouseWheelEvent(
            Some(&RootConversionView(self)?),
            event,
        ))
    }
    fn TransformGestureEvent(
        &self,
        event: &WebGestureEvent,
    ) -> Result<WebGestureEvent, InteractionError> {
        let view = RootConversionView(self)?;
        let mut event = event.clone();
        event.SetFrameScale(view.InputEventsScaleFactor());
        event.SetFrameTranslate(
            view.VisualViewportVisibleRectOrigin().OffsetFromOrigin() + view.ElasticOverscroll(),
        );
        Ok(event)
    }
}

use interaction::embedder::event_handler::{
    PageEventHandlerEmbedding, PageEventHandlerSource, PageEventHandlerCoordinates,
    PageEventHandlerFrameDomain, PageEventHandlerFrameInputClient, PageEventHandlerChromeClient,
    PageEventHandlerCursorClient, PageEventHandlerHitTestLifecycle,
};
use interaction::embedder::{event_handler::EventHandlerTaskRunner, hit_test::PagePointerGeometry};
use interaction::events::EventTargetRef;
use interaction::embedder::hit_test::HitTestLocation;

/// Stable frame connections only. The native binder lends listener/manager
/// projections synchronously and retains neither Page nor its mutable engines.
/// Every frame leaf is the frame's one `FrameClient`, which resolves its
/// frame per call and retains no scoped binding.
pub(super) struct NativeEventHandlerEmbedding {
    client: Rc<FrameClient>,
    geometry: Rc<dyn PagePointerGeometry>,
    timers: Rc<dyn EventHandlerTaskRunner>,
}
impl NativeEventHandlerEmbedding {
    pub(super) fn new(domain: &Rc<FrameTree>, token: u64) -> Rc<Self> {
        let page = domain.main_frame.Page().expect("live native frame Page");
        let replace_tracker = page
            .native_event_handler_host
            .layout_shift_trackers
            .borrow()
            .get(&token)
            .is_none_or(|tracker| !tracker.CurrentDocumentMatches());
        if replace_tracker {
            page.native_event_handler_host
                .layout_shift_trackers
                .borrow_mut()
                .insert(
                    token,
                    super::layout_shift_input::PageLayoutShiftInputTracker::new(domain, token),
                );
        }
        let frame = domain.FrameOrMain(token).expect("attached native Frame");
        let geometry: Rc<dyn PagePointerGeometry> = if frame.IsMainFrame() {
            Rc::new(super::pointer_geometry::PagePointerGeometryProvider(
                Rc::downgrade(&page),
            ))
        } else {
            let runtime = frame
                .runtime
                .borrow()
                .clone()
                .expect("native child Document");
            super::local_frame_input::ChildInputGeometry::new(&frame, &runtime)
        };
        Rc::new(Self {
            client: FrameClient::For(&frame),
            geometry,
            timers: super::popup_tasks::NativeEventHandlerTimerServices::new(domain, token),
        })
    }
    fn Domain(&self) -> Rc<FrameTree> {
        self.client.Tree().expect("live EventHandler domain")
    }
}
impl PageEventHandlerEmbedding for NativeEventHandlerEmbedding {
    fn HitTestLifecycle(&self) -> Rc<dyn PageEventHandlerHitTestLifecycle> {
        self.client.clone()
    }
    fn Coordinates(&self) -> Rc<dyn PageEventHandlerCoordinates> {
        self.client.clone()
    }
    fn FrameDomain(&self) -> Rc<dyn PageEventHandlerFrameDomain> {
        self.client.clone()
    }
    fn FrameInputClient(&self) -> Rc<dyn PageEventHandlerFrameInputClient> {
        self.client.clone()
    }
    fn ChromeClient(&self) -> Rc<dyn PageEventHandlerChromeClient> {
        self.client.clone()
    }
    fn CursorClient(&self) -> Rc<dyn PageEventHandlerCursorClient> {
        self.client.clone()
    }
    fn MiddleClickAutoscrollFrame(
        &self,
    ) -> Option<Rc<dyn interaction::embedder::event_handler::AutoscrollFrame>>
    {
        Some(self.client.clone())
    }
    fn Host(&self) -> Rc<dyn InteractionHost> {
        self.client.clone()
    }
    fn Timers(&self) -> Rc<dyn EventHandlerTaskRunner> {
        self.timers.clone()
    }
    fn InputWidgetScale(&self) -> f32 {
        let domain = self.Domain();
        let page = domain.main_frame.Page().expect("live native Page");
        let scale = page.constraints.borrow().layout_zoom_factor as f32;
        scale
    }
    fn PageActive(&self) -> bool {
        self.client
            .Page()
            .is_some_and(|page| page.page_focused.get())
    }
    fn CursorVisible(&self) -> Option<bool> {
        // Current software widgets expose no OS cursor hiding mode. The
        // autoscroll controller's override is the canonical cursor gate.
        Some(true)
    }
    fn NativeFrameSource(&self, identity: &Rc<()>) -> Option<Rc<PageEventHandlerSource>> {
        self.client.EventHandlerFrameAt()?.NativeFrameSource(identity)
    }
}

/// ChromeClient::... through the frame's Page (Frame::GetPage).
fn ChromePage(frame: &EventHandlerFrameAt) -> Rc<PageState> {
    frame
        .domain
        .main_frame
        .Page()
        .expect("live ChromeClient Page")
}
fn ApplyChromeEffect(frame: &EventHandlerFrameAt, effect: EventHandlerChromeEffect) {
    ChromePage(frame)
        .interaction_engine.Current()
        .Output()
        .EmitChromeEffect(effect);
}
// Element::DefaultToolTip and the form-control overrides. Validity and
// FileList remain with their existing owners; this computes no new state.
fn DefaultToolTip(
    frame: &EventHandlerFrameAt,
    result: &interaction::embedder::event_handler::HitTestResult,
) -> Option<String> {
    let id = result.InnerNode()?.Id();
    let domain = &frame.domain;
    let identity = frame.HitNodeFrameIdentity(result.InnerNode()?)?;
    let token = domain.EventHandlerFrameToken(&identity)?;
    let document = domain.Document(token)?;
    let control = {
        let owner = document.borrow();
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
    let engine = domain
        .FocusInteraction(token)
        .expect("tooltip control Interaction");
    let validation = interaction::forms::ControlValidity(
        &document.Handle(),
        &engine.FormControlState(),
        control,
    )
    .unwrap_or_else(|error| {
        std::panic::panic_any(InteractionError::SourceInput(format!(
            "default tooltip: {error:?}"
        )))
    });
    Some(String::from_utf16_lossy(&validation.message))
}
fn SelectNativeCursor(
    frame: &EventHandlerFrameAt,
    location: &HitTestLocation,
    result: &interaction::embedder::hit_test::PointerHitResult,
) {
    let domain = &frame.domain;
    let page = ChromePage(frame);
    let identity = result
        .InnerNode()
        .and_then(|node| frame.HitNodeFrameIdentity(node));
    let Some(token) = identity.and_then(|identity| domain.EventHandlerFrameToken(&identity))
    else {
        return;
    };
    let engine = domain
        .FocusInteraction(token)
        .expect("cursor target source Interaction");
    let mut failures = Vec::new();
    let cursor = page
        .interaction_engine.Current()
        .HitTesting()
        .SelectAndSetCursorForHitTestResult(
            &engine,
            location,
            result,
            page.CursorScreenInfo()
                .expect("native widget installs immutable cursor metrics before input"),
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
impl PageEventHandlerChromeClient for FrameClient {
    fn WillDispatchPointerDown(&self, target: &EventTargetRef) {
        let frame = self.EventHandlerFrame();
        let client = ChromePage(&frame)
            .native_event_handler_host
            .autofill_clients
            .borrow()
            .get(&frame.token)
            .cloned();
        if let Some(client) = client {
            let node = target.ToNode().expect("pointerdown Node").Id();
            client.WillDispatchPointerDown(frame.token, node);
            ApplyChromeEffect(
                &frame,
                EventHandlerChromeEffect::WillDispatchPointerDown {
                    frame: frame.token,
                    node,
                },
            );
        }
    }
    fn DidDispatchMouseDown(&self, target: &EventTargetRef) {
        let frame = self.EventHandlerFrame();
        let page = ChromePage(&frame);
        let autofill = page
            .native_event_handler_host
            .autofill_clients
            .borrow()
            .get(&frame.token)
            .cloned();
        let replay = page
            .native_event_handler_host
            .record_replay_clients
            .borrow()
            .get(&frame.token)
            .cloned();
        let node = target.ToNode().expect("mousedown Node").Id();
        if let Some(client) = &autofill {
            client.DidDispatchMouseDown(frame.token, node);
        }
        if let Some(client) = &replay {
            client.DidDispatchMouseDown(frame.token, node);
        }
        if autofill.is_some() || replay.is_some() {
            ApplyChromeEffect(
                &frame,
                EventHandlerChromeEffect::DidDispatchMouseDown {
                    frame: frame.token,
                    node,
                },
            );
        }
    }
    fn MouseDidMoveOverElement(
        &self,
        location: &HitTestLocation,
        result: &interaction::embedder::event_handler::HitTestResult,
    ) {
        let frame = self.EventHandlerFrame();
        let page = ChromePage(&frame);
        let url = result
            .AbsoluteLinkURL()
            .map(|url| url.GetString().to_owned());
        if result.GetScrollbar().is_none() && result.InnerNode().is_some() {
            let networking = page
                .native_event_handler_host
                .prescient_networking
                .borrow()
                .get(&frame.token)
                .cloned();
            if let Some(networking) = networking {
                if networking.IsDNSPrefetchEnabled(frame.token) {
                    networking.PrefetchDNS(url.as_deref());
                }
            }
        }
        let mut direction = foundation::TextDirection::kLtr;
        let mut title = result.Title(&mut direction);
        if title.is_none() {
            title = DefaultToolTip(&frame, result);
            direction = foundation::TextDirection::kLtr;
        }
        let modifiers = CURRENT_INPUT.with(|current| {
            current.borrow().as_ref().map_or(0, |event| match event {
                ConvertedWebInputEvent::Mouse(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Pointer(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Touch(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Gesture(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Wheel(event) => event.GetModifiers(),
                ConvertedWebInputEvent::Keyboard(event) => event.GetModifiers(),
            })
        });
        page.interaction_engine.Current().Output().MouseDidMoveOverElement(
            frame.token,
            interaction::output::MouseOverFacts {
                point: *location.Point(),
                has_scrollbar: result.GetScrollbar().is_some(),
                inner_node: result
                    .InnerNode()
                    .map(|node| node.Id()),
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
    fn ClearToolTip(&self) {
        let frame = self.EventHandlerFrame();
        ChromePage(&frame)
            .interaction_engine.Current()
            .Output()
            .ClearToolTip(frame.token);
    }
}
impl PageEventHandlerCursorClient for FrameClient {
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &interaction::embedder::event_handler::HitTestResult) {
        SelectNativeCursor(&self.EventHandlerFrame(), location, result);
    }
    fn CursorUpdateTimerFired(&self) {
        let frame = self.EventHandlerFrame();
        let domain = &frame.domain;
        let page = ChromePage(&frame);
        if page.autoscroll_cursor_overridden.get() {
            return;
        }
        let root = EventHandlerFrameAt::new(domain, domain.root);
        if root.View().is_none()
            || !domain.main_frame.CurrentDocument().is_some_and(|current| {
                current.layout.borrow().Query().HasCompletedLayoutForHitTest()
            })
        {
            return;
        }
        let engine = domain
            .FocusInteraction(domain.root)
            .expect("root cursor source Interaction");
        let point = engine
            .SourceInputOwners()
            .mouse
            .LastKnownMousePositionInViewport();
        let point = page.web_view_zoom.borrow().ViewportToRootFrame(point);
        let location = HitTestLocation::FromPointF(point);
        let result = super::pointer_geometry::PagePointerGeometryProvider(Rc::downgrade(&page))
            .HitTest(location.clone(), interaction::embedder::hit_test::RequestType::kReadOnly as u32
                | interaction::embedder::hit_test::RequestType::kAllowChildFrameContent as u32)
            .unwrap_or_else(|error| std::panic::panic_any(InteractionError::SourceInput(format!("cursor timer: {error:?}"))));
        SelectNativeCursor(&frame, &location, &result.result);
    }
}
