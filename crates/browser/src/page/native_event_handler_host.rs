//! Widget ingress leaves. Chromium widget_event_handler.cc:20-54 and
//! web_frame_widget_impl.cc:3507-3509. Retained services contain no Page loan.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;
use interaction::embedder::event_handler::WithCurrentInputEvent;
use interaction::input_events::{ConvertedWebInputEvent, InputEvent};
use interaction::{output::InteractionError, embedder::event_handler::InteractionHost};
use interaction::{
    events::TimeTicks,
    input_events::web::{WebInputEventPayload, WebKeyboardEvent},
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

/// WebFrameWidgetImpl::CurrentInputEvent's start time (Interaction owns the
/// widget's current input).
pub(super) fn CurrentInputStartTime() -> Option<TimeTicks> {
    WithCurrentInputEvent(|current| {
        Some(match current? {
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
    WithCurrentInputEvent(|event| match event? {
        ConvertedWebInputEvent::Mouse(event) => CurrentInputNavigationModifiers(event),
        ConvertedWebInputEvent::Pointer(event) => CurrentInputNavigationModifiers(event),
        ConvertedWebInputEvent::Touch(event) => CurrentInputNavigationModifiers(event),
        ConvertedWebInputEvent::Gesture(event) => CurrentInputNavigationModifiers(event),
        ConvertedWebInputEvent::Wheel(event) => CurrentInputNavigationModifiers(event),
        ConvertedWebInputEvent::Keyboard(event) => CurrentInputNavigationModifiers(event),
    })
}


/// The widget's frame tree; WebFrameWidgetImpl reaches its local root
/// (Page::MainFrame) and its Page through it (LocalFrame::GetPage).
fn WidgetTree(client: &FrameClient) -> Result<Rc<FrameTree>, InteractionError> {
    client.Tree().ok_or(InteractionError::DetachedFrame)
}
/// The widget's local root (Page::MainFrame).
fn LocalRoot(client: &FrameClient) -> Result<Rc<LocalFrame>, InteractionError> {
    Ok(WidgetTree(client)?.main_frame.clone())
}
/// The local root has a LocalFrameView (its current Document).
fn RootViewExists(client: &FrameClient) -> bool {
    client
        .Tree()
        .is_some_and(|domain| domain.FrameDocument(domain.root).is_some())
}
/// The widget half of the frame's client: every frame's client reaches the
/// local root's widget (WebFrameWidgetImpl), as Blink's frames share their
/// local root's FrameWidget. Only the outward services are here: the root
/// view's presence, the input transforms, CurrentInputEvent, the focused
/// plugin's element and the accessibility hit test are Interaction's.
impl InteractionHost for FrameClient {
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
    fn PluginSupportsKeyboardFocus(&self, owner: dom::Node) -> Option<bool> {
        let page = self.Page()?;
        match page.native_event_handler_host.plugins.LookupPlugin(owner) {
            crate::plugin_registry::PluginInstanceLookup::Unsupported => None,
        }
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
    fn TouchAccessibilityHover(
        &self,
        frame: interaction::embedder::frame::InteractionFrameId,
        point: gfx::Point,
    ) -> Result<(), InteractionError> {
        let page = LocalRoot(self)?.Page().ok_or(InteractionError::DetachedFrame)?;
        // ExistingAXObjectCache of the hit frame's Document.
        let cache = page
            .native_event_handler_host
            .accessibility_caches
            .borrow()
            .get(&frame)
            .cloned();
        if let Some(cache) = cache {
            cache.OnTouchAccessibilityHover(point);
        }
        Ok(())
    }
}

use interaction::embedder::event_handler::{
    PageEventHandlerChromeClient, PageEventHandlerEmbedding,
};
use interaction::embedder::event_handler::EventHandlerTaskRunner;

/// Stable frame connections only: the frame's client (its ChromeClient /
/// LocalFrameClient and the widget host) and its task runner. The frame
/// tree, the frames' EventHandlers and the frame's view are Interaction's.
pub(super) struct NativeEventHandlerEmbedding {
    client: Rc<FrameClient>,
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
        // The frame's client, bound to its current Document.
        let client = FrameClient::For(&frame);
        Rc::new(Self {
            client,
            timers: super::popup_tasks::NativeEventHandlerTimerServices::new(domain, token),
        })
    }
}
impl PageEventHandlerEmbedding for NativeEventHandlerEmbedding {
    fn ChromeClient(&self) -> Rc<dyn PageEventHandlerChromeClient> {
        self.client.clone()
    }
    fn Host(&self) -> Rc<dyn InteractionHost> {
        self.client.clone()
    }
    fn Timers(&self) -> Rc<dyn EventHandlerTaskRunner> {
        self.timers.clone()
    }
}

/// ChromeClientImpl / LocalFrameClient for the frame's EventHandler and the
/// Page's middle-click AutoscrollController: the embedder's nullable
/// autofill, record-replay and prescient-networking clients, the widget's
/// mouse capture and screen info, the browser's autoscroll and the FrameCaret
/// the frame Document still owns.
impl PageEventHandlerChromeClient for FrameClient {
    fn SetMouseCapture(&self, capture: bool) {
        self.Page()
            .expect("attached capture client")
            .client
            .borrow_mut()
            .CaptureMouseEventsToWidget(capture);
    }
    fn SetCaretBlinkingSuspended(&self, suspended: bool) {
        self.Document()
            .expect("attached caret owner")
            .editing
            .caret
            .borrow_mut()
            .SetCaretBlinkingSuspended(suspended);
    }
    fn WillDispatchPointerDown(&self, node: u64) {
        let Some((page, frame)) = self.PageAndToken() else {
            return;
        };
        let client = page
            .native_event_handler_host
            .autofill_clients
            .borrow()
            .get(&frame)
            .cloned();
        if let Some(client) = client {
            client.WillDispatchPointerDown(frame, node);
            page.interaction_engine
                .Output()
                .EmitChromeEffect(EventHandlerChromeEffect::WillDispatchPointerDown { frame, node });
        }
    }
    fn DidDispatchMouseDown(&self, node: u64) {
        let Some((page, frame)) = self.PageAndToken() else {
            return;
        };
        let autofill = page
            .native_event_handler_host
            .autofill_clients
            .borrow()
            .get(&frame)
            .cloned();
        let replay = page
            .native_event_handler_host
            .record_replay_clients
            .borrow()
            .get(&frame)
            .cloned();
        if let Some(client) = &autofill {
            client.DidDispatchMouseDown(frame, node);
        }
        if let Some(client) = &replay {
            client.DidDispatchMouseDown(frame, node);
        }
        if autofill.is_some() || replay.is_some() {
            page.interaction_engine
                .Output()
                .EmitChromeEffect(EventHandlerChromeEffect::DidDispatchMouseDown { frame, node });
        }
    }
    fn PrefetchDNSForMouseOver(&self, url: Option<&str>) {
        let Some((page, frame)) = self.PageAndToken() else {
            return;
        };
        let networking = page
            .native_event_handler_host
            .prescient_networking
            .borrow()
            .get(&frame)
            .cloned();
        if let Some(networking) = networking {
            if networking.IsDNSPrefetchEnabled(frame) {
                networking.PrefetchDNS(url);
            }
        }
    }
    fn CursorScreenInfo(&self) -> Option<interaction::embedder::hit_test::CursorScreenInfo> {
        self.Page()?.CursorScreenInfo()
    }
    fn VisualViewportMaximumScrollOffset(&self) -> (f64, f64) {
        self.PageVisualViewportMaximumScrollOffset()
    }
    fn AutoscrollStart(&self, position: interaction::input_events::web::PointF) {
        self.PageDidAutoscroll(
            interaction::embedder::event_handler::AutoscrollHostEffect::AutoscrollStart {
                position: (position.x(), position.y()),
            },
        );
    }
    fn AutoscrollFling(&self, velocity: (f32, f32)) {
        self.PageDidAutoscroll(
            interaction::embedder::event_handler::AutoscrollHostEffect::AutoscrollFling { velocity },
        );
    }
    fn AutoscrollEnd(&self) {
        use interaction::embedder::event_handler::AutoscrollStopServices;
        super::mouse_autoscroll::PageAutoscrollStop(self.PageWeak()).SystemAutoscrollEnd();
    }
    fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool) {
        use interaction::embedder::event_handler::AutoscrollStopServices;
        super::mouse_autoscroll::PageAutoscrollStop(self.PageWeak())
            .NotifyAutoscrollForSelectionInMainFrame(active);
    }
    fn ScheduleCursorUpdate(&self) {
        use interaction::embedder::event_handler::AutoscrollStopServices;
        super::mouse_autoscroll::PageAutoscrollStop(self.PageWeak()).UpdateCursor();
    }
}

