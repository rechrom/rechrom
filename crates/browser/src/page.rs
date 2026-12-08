#![allow(non_snake_case)]
//! Persistent Page lifecycle. All frames and measurements consume the original
//! parser arena. Module loading and the remaining DOM host continuations are
//! tracked separately; this service is not evidence of complete browser parity.
//! Page connects DOM mutation notifications and the style/layout/paint lifecycle;
//! each engine owns its state and invalidation, like LocalFrameView lifecycle wiring.
pub(crate) mod canvas_2d;
use paint::artifact::DocumentImageContainerRecords as _;
use dom::DOMLayoutMutations as _;
use crate::interaction_services::PageInteraction;
mod main_compositor_effect;
pub(crate) mod lifecycle;
mod frame_document;
mod frame_api;
mod frame_client;
pub(crate) use frame_client::FrameClient;
mod frame_dom_host;
mod frame_events;
mod frame_loader;
pub(crate) use frame_document::FrameDocument;
use frame_document::CommittedDocumentOwner;
mod document_images;
mod tasks;
mod loading;
mod compositor_host;
mod script_host;
mod animations;
mod construction;
mod routing;
mod input;
mod host;
pub use host::PageHostInput;
pub use main_compositor_effect::{CompositorMainThreadEffect, PresentationUnavailableReason};
use viz_common::ResourceId;
use compositor_tree::geometry::{
    PointF as CompositorPointF, Rect as CompositorRect, RectF as CompositorRectF,
    Size as CompositorSize, Vector2dF,
};
use compositor_values::begin_frame::BeginFrameId;
#[cfg(any(test, feature = "synchronous_presenter"))]
use compositor_values::begin_frame::{BeginFrameArgs, BeginFrameArgsType};
use compositor_values::color4f::Color4f as CompositorColor4f;
use compositor_values::input_to_impl::{InputToImpl, ScrollPhase};
use scroll_animation::{TimeDelta as CompositorTimeDelta, TimeTicks as CompositorTimeTicks};
use document::{DocumentEngine, ResourceRequest};
use loader::document_loader::DocumentLoadBudget;
use document_resources::{
    DocumentResourceFetcher, DocumentResourceFetcherClient, DocumentResourceHost,
};
use dom::{
    dom_mutation::DOMMutationType, persistent_document::DOMNodeType, Document,
    UserInteractionState, DOM,
};
use weborigin::content_security_policy::CSPRequestPolicy;
use foundation::LifecycleInvalidation;
use image_decoders::image_decoder::ImageDecoder;
use image_resource::DocumentImageDecoder;
pub use interaction::output::Cursor;
use interaction::{events::EventListenerInvocation, embedder::events::EventType};
pub use interaction::input_events::DispatchedFrameInput;
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptHostRuntime, JavaScriptRealm, JavaScriptResult,
    JavaScriptRuntime,
};
use javascript::script_engine::ScriptEngine;
use layout::result::LayoutResultHandle;
use layout::lifecycle::LayoutUpdateKind;
use layout::result::{LayoutPaintOutput, PaintFragmentCursor};
use layout::{
    values::{DocumentSelection, ConstraintSpace, Offset, Color},
    result::{FragmentKind, PaintResources},
};
pub use loader::LoaderStatus;
use loader::LoaderEffect;
use loader::LoaderEngine;
use script_runner::{script_scheduler::ScriptLoadClient, LoaderScriptHost};
pub use paint::artifact::{CaretGeometry, PaintArtifact, PaintRect as CaretRect};
use raster::RasterEngine;
use renderer::RenderUpdate;
use renderer_skia::PixelFormat;
#[cfg(any(test, feature = "synchronous_presenter"))]
use renderer_skia::RendererSkiaBackend;
use loader::fetch::ResourceFetcher;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    rc::{Rc, Weak},
    sync::Arc,
};
pub use style::{media_queries::forced_colors::ForcedColors, PreferredColorScheme};
use loader::network::{URLLoader, URLRequest, URLWakeCallback};
use webapi::{
    dom_bindings::{
        DOMBindingsHost, DOMJavaScriptBindings, ViewportScrollBehavior, ViewportScrollState,
    },
    web_api_engine::{WebApiEffect, WebApiEngine, WebApiMutation},
    realm_global::WindowJavaScriptBindings,
};

/// FrameFetchContext's security sources for one Document's fetcher: images
/// read the document's current security context, fonts read the requesting
/// document's. Root and child documents install the same pair.
fn InstallFrameFetchSecurity(
    resources: &document_resources::DocumentResourceFetcher,
    document: Rc<RefCell<DOM>>,
) {
    resources.SetHTMLImageFetchSecurity(Rc::new(move || {
        FrameFetchSecurity(document.borrow().GetDocument())
    }));
    resources.SetFontFetchSecuritySource(Rc::new(FrameFetchSecurity));
}

fn FrameFetchSecurity(document: &Document) -> Arc<loader::document_loader::RawFetchSecurityContext> {
    let security = document.SecurityContext();
    let client_security = loader::document_loader::DeriveRawLocalNetworkClientSecurityState(
        security.AddressSpace(),
        security.IsSecureContext(),
        false,
        false,
        false,
    );
    let frame = loader::document_loader::RawFetchFrameSecurity {
        origin: security.Origin().ProtectedOriginForRequest(),
        settings: loader::document_loader::RawFetchFrameSettings {
            strict_mixed_content_checking: false,
            strictly_block_blockable_mixed_content: false,
            allow_running_insecure_content: false,
        },
        block_all_mixed_content: document
            .ContentSecurityPolicy()
            .PrepareRequestURL(document.BaseURL().AsStr())
            .block_all_mixed_content,
    };
    Arc::new(loader::document_loader::RawFetchSecurityContext {
        current_frame: Some(frame.clone()),
        top_frame: Some(frame),
        current_frame_is_top: true,
        content_settings_client: None,
        mixed_content_autoupgrade: true,
        local_network_access_checks: false,
        target_address_space: security.AddressSpace(),
        local_network_access_client_security_state: Some(client_security),
        block_local_request: false,
        local_network_access_policy: None,
        keepalive_redirect_frame: None,
        address_space_overrides: None,
    })
}
struct PageCompositorExecutor {
    executor: Arc<dyn executor::Executor>,
    origin: std::time::Instant,
    sequence: std::thread::ThreadId,
}
impl PageCompositorExecutor {
    fn new(executor: Arc<dyn executor::Executor>) -> Self {
        Self {
            executor,
            origin: std::time::Instant::now(),
            sequence: std::thread::current().id(),
        }
    }

    /// base::TimeTicks::Now() in this Page's compositor clock domain.
    fn Now(&self) -> CompositorTimeTicks {
        self.TimeTicks(std::time::Instant::now())
    }

    /// Posts `task` to the sequence this executor runs.
    fn Execute(&self, task: Box<dyn FnOnce() + Send>) {
        let _ = self.executor.execute(task);
    }

    /// Convert an Instant into cc's one absolute TimeTicks domain without
    /// advancing that domain's clock. In particular, converting a future
    /// BeginFrame deadline must not make Now() equal that deadline.
    fn TimeTicks(&self, instant: std::time::Instant) -> CompositorTimeTicks {
        // Leave an hour before the origin so a physical frame sampled just
        // before Page construction remains ordered and all normal ticks stay
        // non-null, matching base::TimeTicks' absolute conversion semantics.
        const ORIGIN_OFFSET_US: i64 = 60 * 60 * 1_000_000;
        let value = if instant >= self.origin {
            let delta = instant
                .duration_since(self.origin)
                .as_micros()
                .min(i64::MAX as u128) as i64;
            ORIGIN_OFFSET_US.saturating_add(delta)
        } else {
            let delta = self
                .origin
                .duration_since(instant)
                .as_micros()
                .min(i64::MAX as u128) as i64;
            ORIGIN_OFFSET_US.saturating_sub(delta)
        };
        CompositorTimeTicks::FromMicroseconds(value.max(1))
    }
}
struct PageInteractionEventClock(Arc<PageCompositorExecutor>);
impl interaction::input_events::HostInputClock for PageCompositorExecutor {
    fn TimeForInstant(
        &self,
        instant: std::time::Instant,
    ) -> interaction::events::TimeTicks {
        interaction::events::TimeTicks::FromInternalValue(
            self.TimeTicks(instant).since_origin().InMicroseconds(),
        )
    }
}
impl interaction::events::EventClock for PageInteractionEventClock {
    fn Now(&self) -> interaction::events::TimeTicks {
        let micros = self
            .0
            .TimeTicks(std::time::Instant::now())
            .since_origin()
            .InMicroseconds();
        interaction::events::TimeTicks::FromInternalValue(micros)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct PageCompositorClockMapping {
    origin: std::time::Instant,
}
impl PageCompositorClockMapping {
    /// The input-event TimeTicks of `instant` in this compositor clock.
    pub fn InputTime(
        self,
        instant: std::time::Instant,
    ) -> interaction::events::TimeTicks {
        interaction::events::TimeTicks::FromInternalValue(
            self.TimeTicks(instant).since_origin().InMicroseconds(),
        )
    }
    pub fn Instant(self, ticks: CompositorTimeTicks) -> Option<std::time::Instant> {
        const ORIGIN_OFFSET_US: i64 = 60 * 60 * 1_000_000;
        let delta = ticks
            .since_origin()
            .InMicroseconds()
            .checked_sub(ORIGIN_OFFSET_US)?;
        let duration = std::time::Duration::from_micros(delta.unsigned_abs());
        if delta >= 0 {
            self.origin.checked_add(duration)
        } else {
            self.origin.checked_sub(duration)
        }
    }

    pub fn TimeTicks(self, instant: std::time::Instant) -> CompositorTimeTicks {
        const ORIGIN_OFFSET_US: i64 = 60 * 60 * 1_000_000;
        let value = if instant >= self.origin {
            ORIGIN_OFFSET_US.saturating_add(
                instant
                    .duration_since(self.origin)
                    .as_micros()
                    .min(i64::MAX as u128) as i64,
            )
        } else {
            ORIGIN_OFFSET_US.saturating_sub(
                self.origin
                    .duration_since(instant)
                    .as_micros()
                    .min(i64::MAX as u128) as i64,
            )
        };
        CompositorTimeTicks::FromMicroseconds(value.max(1))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagePresentationUnavailableReason {
    BackendHasNoTimestamp,
    OffscreenTarget,
    DiscardedBeforePresentation,
}
#[derive(Clone, Copy, Debug)]
pub enum PagePresentationOutcome {
    Presented {
        timestamp: std::time::Instant,
        interval: std::time::Duration,
        flags: u32,
    },
    Unavailable(PagePresentationUnavailableReason),
}
#[derive(Clone, Copy, Debug)]
pub struct PageFramePresentationFeedback {
    pub surface_id: u64,
    pub viz_submission: u64,
    pub frame_token: u32,
    pub frame_id: BeginFrameId,
    pub outcome: PagePresentationOutcome,
}
struct VideoSurfaceEntry {
    surface_id: viz::adapter::SurfaceId,
    frame_size: (u32, u32),
    layer: Arc<dyn paint::artifact::ForeignLayer>,
}
/// A task the document thread posts to the compositor thread (Blink's
/// WidgetInputHandlerManager::InputThreadTaskRunner(), the compositor
/// thread's default task runner in threaded mode,
/// third_party/blink/renderer/platform/widget/input/
/// widget_input_handler_manager.cc:1250-1260). Each is posted at the point
/// Blink posts it and runs in posting order with the ProxyMain -> ProxyImpl
/// tasks, which Blink posts to the same runner (WidgetBase::
/// InitializeCompositing passes `DefaultTaskRunner()` as the impl task
/// runner, platform/widget/widget_base.cc:239-245). The one exception is
/// the main-thread hit-test reply, which Blink posts to the compositor
/// thread's input-blocking runner (`CompositorInputBlockingTaskRunner`).
pub enum CompositorThreadTask {
    /// The document input target was replaced (the input router retires
    /// its target-bound gesture state).
    DocumentDetached { generation: u64 },
    /// A document-thread request for the impl input handler.
    ImplInput(InputToImpl),
    /// A browser-dispatched scroll or pinch gesture for the impl input
    /// handler (WidgetInputHandlerManager::DispatchScrollGestureToCompositor,
    /// widget_input_handler_manager.cc:626-638); the input router converts
    /// it to its InputHandlerProxy call.
    GestureScroll(interaction::input_events::WebGestureEvent),
    /// A Page-generated gesture for the input router.
    Gesture(interaction::input_events::WebGestureEvent),
    /// DidHandleInputEventSentToMain of a queued wheel
    /// (widget_input_handler_manager.cc:1171-1230).
    WheelEventAck {
        document_generation: u64,
        result: interaction::input_events::web::InputEventResultState,
    },
    /// DidHandleInputEventSentToMain of a browser-dispatched gesture.
    GestureEventAck { dispatch_id: u64, consumed: bool },
    /// DidHandleInputEventSentToMain of a touch start or first touch move;
    /// the compositor thread runs the browser's DispatchEventCallback
    /// (CallCallback, widget_input_handler_manager.cc:1209-1218).
    TouchEventAck {
        unique_touch_event_id: u32,
        consumed: bool,
    },
}
/// The compositor thread's task runner as the Page holds it. The embedding
/// injects the posting form over the same ordered queue its ProxyMain tasks
/// use; without one (single-thread compositing) it is the in-process form,
/// which the Page runs as its own main-thread tasks, as Blink's
/// InputThreadTaskRunner() falls back to the main-thread task runner
/// (widget_input_handler_manager.cc:1257-1258).
pub type CompositorTaskRunner = layerize::commit::proxy::ProxyTaskQueue<CompositorThreadTask>;
/// The compositor thread's input-blocking task runner: Blink's
/// CompositorThreadScheduler::InputTaskRunner(), whose queue runs at
/// TaskPriority::kHighestPriority, so the compositor thread's sequence
/// manager selects its tasks before those of the normal-priority default
/// queue (scheduler/worker/non_main_thread_scheduler_helper.cc:27-33,51-52;
/// compositor_thread_scheduler_impl.cc:81-84;
/// widget_input_handler_manager.cc:303-306,1250-1258). Only
/// FindScrollTargetOnMainThread posts to it (cc:504-520).
pub type CompositorInputBlockingTaskRunner = CompositorTaskRunner;
fn PostMainThreadEventAck(
    runner: &CompositorTaskRunner,
    ack: interaction::input_events::MainThreadEventAck,
) {
    use interaction::input_events::MainThreadEventAck;
    use interaction::input_events::web::InputEventResultState;
    // A stopped compositor thread drops the posted task, as a deleted
    // task runner does.
    match ack {
        MainThreadEventAck::Wheel(disposition) => {
            let _ = runner.PostTask(CompositorThreadTask::WheelEventAck {
                document_generation: disposition.document_generation,
                result: disposition.result,
            });
            for request in disposition.requests {
                let _ = runner.PostTask(CompositorThreadTask::ImplInput(
                    InputToImpl::WheelDOMAcknowledgement {
                        request,
                        default_prevented: disposition.result == InputEventResultState::kConsumed,
                    },
                ));
            }
        }
        MainThreadEventAck::BrowserGesture(disposition) => {
            let _ = runner.PostTask(CompositorThreadTask::GestureEventAck {
                dispatch_id: disposition.dispatch_id,
                consumed: disposition.consumed,
            });
        }
        MainThreadEventAck::Touch(disposition) => {
            let _ = runner.PostTask(CompositorThreadTask::TouchEventAck {
                unique_touch_event_id: disposition.unique_touch_event_id,
                consumed: disposition.consumed,
            });
        }
    }
}
/// A delegated video child surface submission. The Page producer allocates
/// the stable public surface identity referenced by its SurfaceDrawQuad; the
/// window-owned Viz service consumes this frame before the parent frame.
pub struct PageChildCompositorFrame {
    pub surface_id: viz::adapter::SurfaceId,
    pub frame: viz_common::CompositorFrame,
}
pub type PageReturnedResource = viz_common::returned_resource::RasterReturnedResource;
/// The main LayerTreeHost's main-thread task runner (copy-output results,
/// view-transition callbacks) over this Page's document executor.
struct PageMainTaskRunner(Arc<PageCompositorExecutor>);
impl layerize::commit::main_callbacks::ResultTaskRunner for PageMainTaskRunner {
    fn PostTask(&self, task: Box<dyn FnOnce() + Send>) {
        self.0.Execute(task)
    }
}
// cpp: browser/browser.h:47-51
pub struct PageFrame {
    pub sequence: u64,
    /// Last compositor scroll delta reflected by this committed snapshot.
    pub compositor_scroll_sequence: u64,
    pub fragments: LayoutResultHandle,
    // The PaintArtifact is not a frame field: PaintEngine's persistent
    // PaintController data is its only document-side owner, as Chromium's
    // PaintControllerPersistentData is (paint_controller.h:85-99). Page reads
    // it through `Page::CurrentPaintArtifact` (LocalFrameView::GetPaintArtifact,
    // local_frame_view.cc:4399-4406).
    /// Rechrom-specific certification for its immutable document-image record
    /// catalog. Blink's SVGImage instead sizes its isolated document and asks
    /// the view for a PaintRecord at draw time.
    ///
    /// Certified once when a newly committed artifact enters the frame. Retained
    /// scroll-property updates do not change display items or their catalog.
    pub document_image_records_complete: bool,
}

/// External drop navigation has Chromium's separate foreground/background tab
/// policy; its request carries the opaque external initiator origin.
#[derive(Clone)]
pub struct DirectoryEnumerationRequest {
    pub request_id: u64,
    pub document_identity: u128,
    pub target: u64,
    pub directory: Arc<fileapi::File>,
}
pub struct DirectoryEnumerationResult {
    pub request: DirectoryEnumerationRequest,
    pub files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
}
#[derive(Clone, Debug)]
pub struct DropNavigationRequest {
    pub request: URLRequest,
    pub foreground: bool,
}
pub use interaction::embedder::navigation::FrameNavigationTarget as NavigationTarget;
/// Local document navigation request; tab/window policy belongs to the host.
#[derive(Clone, Debug)]
pub struct NavigationRequest {
    pub request: URLRequest,
    pub target: NavigationTarget,
    /// Replace the current session-history entry (Location.replace).
    pub replace_history: bool,
    /// Immutable loader/ChromeClient facts for the host's target and download
    /// routing. No Frame, Window, request owner or script value crosses here.
    pub host: Option<NavigationHostMetadata>,
}
#[derive(Clone, Debug)]
pub struct NavigationHostMetadata {
    pub policy: interaction::embedder::navigation::NavigationPolicy,
    pub auxiliary_target: Option<u64>,
    pub noopener: bool,
    pub explicit_opener: bool,
    pub never_send_referrer: bool,
    pub href_translate: Option<String>,
    pub suggested_filename: Option<String>,
    pub triggering_event_info:
        interaction::embedder::navigation::TriggeringEventInfo,
    pub input_start_time: interaction::events::TimeTicks,
    pub client_navigation_reason:
        interaction::embedder::navigation::ClientNavigationReason,
    pub initiator:
        Option<interaction::embedder::navigation::NavigationInitiator>,
    pub blob_url_token:
        Option<Arc<interaction::embedder::events::BlobURLToken>>,
}
#[derive(Clone, Debug)]
pub struct AuxiliaryNavigationTargetRequest {
    pub request_id: u64,
    pub request: NavigationRequest,
}
mod chrome_state;
pub use chrome_state::{PageChromeMouseOver, PageChromeState};

// cpp: browser/browser.h:53-67
/// The host's page-level up-interface, Blink's public WebViewClient: the
/// Page's ChromeClient calls (third_party/blink/renderer/core/page/
/// chrome_client.h), forwarded as ChromeClientImpl does. One per Page, for
/// widget, window, cursor, drag, popup-window, form-control chrome and
/// presentation notifications that belong to the Page rather than to one frame.
pub trait WebViewClient {
    /// Completion of the source trusted primary click, after cancellation and
    /// default handlers. This is a semantic notification, never raw input.
    /// Rechrom host notification; Blink's nearest page-level hook is
    /// chrome_client.h `ChromeClient::OnMouseDown(Node&)`.
    fn DidDispatchClick(&mut self, _document: u128, _target_node_id: u64) {}
    /// EventHandler's synchronous ChromeClient notifications. Every embedding
    /// must consume the typed effect or retain it in a per-document state.
    /// chrome_client.h: the ChromeClient effects ChromeClientImpl forwards
    /// (`SetToolTip`, `OpenPopupMenu`, `ShowPopup`, ...).
    fn DidEventHandlerChromeEffect(&mut self, effect: EventHandlerChromeEffect);

    /// The widget's current keyboard modifier state (Blink reads it from the
    /// widget's input events; chrome_client.h is the page-level widget host).
    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<
        interaction::embedder::event_handler::NativeKeyboardModifiers,
        &'static str,
    > {
        Err("native keyboard modifiers")
    }
    /// Host FileChooser enumeration. Completion returns to this document's
    /// ordinary task queue; the request retains the admitted File authority.
    /// chrome_client.h `ChromeClient::OpenFileChooser` / the FileChooser's
    /// `EnumerateChosenDirectory`.
    fn EnumerateDroppedDirectory(&self, _request: DirectoryEnumerationRequest) -> bool {
        false
    }

    /// chrome_client.h `ChromeClient::AcceptsLoadDrops()`.
    fn AcceptsLoadDrops(&self) -> bool {
        false
    }
    /// Native source-drag capability. The host receives immutable data only;
    /// completion returns to this Page's document task queue.
    /// chrome_client.h `ChromeClient::StartDragging`.
    fn StartSystemDrag(
        &self,
        _request: interaction::embedder::drag::SystemDragRequest,
    ) -> interaction::embedder::drag::SystemDragSupport {
        interaction::embedder::drag::SystemDragSupport::Unsupported
    }
    /// ChromeClient input-host notifications. Standalone Pages have no remote
    /// widget; the application implementation routes the value with its
    /// original Document generation. chrome_client.h
    /// `ChromeClient::AutoscrollStart` / `AutoscrollFling` / `AutoscrollEnd`
    /// (and the selection-autoscroll state they bracket).
    fn DidAutoscroll(
        &mut self,
        _effect: interaction::embedder::event_handler::AutoscrollHostEffect,
    ) {
    }
    /// Create/admit the actual target before returning acceptance through
    /// Page::CompleteAuxiliaryNavigationTarget. Navigation follows separately
    /// with the accepted request_id in NavigationHostMetadata::auxiliary_target.
    /// chrome_client.h `ChromeClient::CreateWindow`.
    fn DidRequestAuxiliaryNavigationTarget(&mut self, _request: &AuxiliaryNavigationTargetRequest) {
    }
    /// Host notification independent of frame painting; map this to the window cursor.
    /// chrome_client.h `ChromeClient::SetCursor`.
    fn DidChangeCursor(&mut self, _cursor: Cursor) {}
    /// ValidationMessageClient's browser-owned overlay state. Coordinates are
    /// CSS pixels in this Page's content viewport, independent of author DOM.
    /// Page-level: core/page/validation_message_client.h, owned by the Page
    /// (`Page::GetValidationMessageClient`), drawn through ChromeClient.
    fn DidChangeValidationMessage(&mut self, _update: ValidationMessageUpdate) {}
    /// AXObjectCache::HandleValidationMessageVisibilityChanged notification.
    /// Embeddings with an accessibility cache announce the text on show.
    /// Page-level with the ValidationMessageClient above.
    fn DidChangeValidationMessageVisibility(&mut self, _event: ValidationMessageVisibility) {}
    /// chrome_client.h `ChromeClient::FormElementReset(HTMLFormElement&)`.
    fn DidResetFormElement(&mut self, _document: u128, _form: u64) {}
    /// chrome_client.h `ChromeClient::DidChangeSelectionInSelectControl`;
    /// document identity is preserved for child frames instead of projecting
    /// their node ids upward.
    fn DidChangeSelectionInSelectControl(&mut self, _document: u128, _select: u64) {}
    /// WebLocalizedString::kSelectMenuListText, default en-US catalog entry.
    /// A page-level platform string (Platform::QueryLocalizedString), not a
    /// frame fact.
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        format!("{count} selected")
            .encode_utf16()
            .collect::<Vec<_>>()
            .into()
    }
    /// `artifact` is borrowed from PaintEngine's persistent PaintController
    /// data for the duration of the call; the client does not retain it.
    /// chrome_client.h `ChromeClient::NotifyPresentationTime` (the widget's
    /// presented frame).
    fn DidPresentFrame(
        &mut self,
        _frame: &PageFrame,
        _artifact: &paint::artifact::PaintArtifact,
    ) {
    }
}

/// The host's per-frame up-interface, Blink's public WebLocalFrameClient: the
/// frame's LocalFrameClient calls (third_party/blink/renderer/core/frame/
/// local_frame_client.h), forwarded as LocalFrameClientImpl does: navigation,
/// commit, history, load progress, focus, clipboard and console reports of
/// one frame. The Page holds the main frame's; child frames route theirs
/// through it.
pub trait WebLocalFrameClient {
    /// Clipboard and content-setting facts are per frame in Blink
    /// (`LocalFrame::GetSystemClipboard`, `LocalFrame::GetContentSettingsClient`
    /// `AllowReadFromClipboard` / `AllowWriteToClipboard`).
    fn ClipboardAccessPolicy(
        &self,
    ) -> interaction::embedder::editing::ClipboardAccessPolicy
    {
        Default::default()
    }
    /// This capability is advertised only by a host that routes the complete
    /// foreground/background navigation request after the Page task returns.
    /// DragController::PerformDrag navigates the main frame:
    /// local_frame_client.h `LocalFrameClient::BeginNavigation`.
    fn DidRequestDropNavigation(&mut self, _request: &DropNavigationRequest) {}

    /// local_frame_client.h `LocalFrameClient::SetMouseCapture` (EventHandler::
    /// CaptureMouseEventsToWidget on the local root).
    fn CaptureMouseEventsToWidget(&mut self, _capture: bool) {}
    /// The embedding reads the actual platform primary selection during the
    /// current editing transaction. A standalone Page has no clipboard host.
    /// Per-frame SystemClipboard (`LocalFrame::GetSystemClipboard`).
    fn ReadPrimarySelection(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        Err(interaction::embedder::editing::ClipboardHostError::Unavailable)
    }
    /// Per-frame SystemClipboard (`LocalFrame::GetSystemClipboard`).
    fn ReadClipboard(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        Err(interaction::embedder::editing::ClipboardHostError::Unavailable)
    }
    /// Per-frame SystemClipboard (`LocalFrame::GetSystemClipboard`).
    fn WriteClipboard(
        &self,
        _snapshot: &interaction::embedder::editing::PrimaryClipboardSnapshot,
    ) -> Result<
        (),
        interaction::embedder::editing::ClipboardHostError,
    > {
        Err(interaction::embedder::editing::ClipboardHostError::Unavailable)
    }
    /// The embedding host schedules navigation after the active Page call returns.
    /// local_frame_client.h `LocalFrameClient::BeginNavigation`.
    fn DidRequestNavigation(&mut self, _request: &NavigationRequest) {}
    /// RendererContentSettingsClient popup content-setting exception. Ordinary
    /// user activation remains a separate source LocalFrame navigation fact.
    /// Per frame: `LocalFrame::GetContentSettingsClient()->
    /// AllowPopupsAndRedirects`.
    fn AllowsPopupNavigation(&self) -> bool {
        false
    }
    /// Session traversal is browser policy; the originating Page never reads
    /// another document's retained HistoryItem snapshots.
    /// local_frame_client.h `LocalFrameClient::NavigateBackForward`.
    fn DidRequestHistoryNavigation(&mut self, _delta: i32) {}

    /// local_frame_client.h `LocalFrameClient::DidCommitNavigation`.
    fn DidCommit(&mut self, _url: &str) {}
    /// Immutable session-history state leaves the document sequence only after
    /// its loader has installed the committed HistoryItem owner.
    /// local_frame_client.h `LocalFrameClient::DidCommitNavigation` (its
    /// HistoryItem and WebHistoryCommitType).
    fn DidCommitHistory(
        &mut self,
        _item: Arc<navigation_history::HistoryItemSnapshot>,
        _load_type: navigation_history::FrameLoadType,
    ) {
    }
    /// A subframe commit changes one FrameNavigationEntry within the current
    /// joint entry. The browser decides append, replacement and traversal.
    /// The child frame's local_frame_client.h
    /// `LocalFrameClient::DidCommitNavigation`.
    fn DidCommitChildHistory(
        &mut self,
        _item: Arc<navigation_history::HistoryItemSnapshot>,
        _load_type: navigation_history::FrameLoadType,
    ) {
    }
    /// Refresh an existing entry without changing the committed history index
    /// or acknowledging a pending navigation.
    /// local_frame_client.h `LocalFrameClient::DidUpdateCurrentHistoryItem`.
    fn DidUpdateHistoryState(&mut self, _item: Arc<navigation_history::HistoryItemSnapshot>) {}
    /// LocalFrameClient::FocusedElementChanged projection. DOM remains the
    /// focused-element owner; the host receives identities only.
    /// local_frame_client.h `LocalFrameClient::FocusedElementChanged`.
    fn DidChangeFocusedElement(
        &mut self,
        _old_node_id: Option<u64>,
        _new_node_id: Option<u64>,
        _focus_type: interaction::embedder::focus::FocusType,
    ) {
    }
    /// local_frame_client.h `LocalFrameClient::DispatchDidFinishLoad`.
    fn DidFinishLoad(&mut self) {}
    /// local_frame_client.h `LocalFrameClient::DispatchDidFailLoad`.
    fn DidFail(&mut self, _message: &str) {}
    /// A failed subresource's console report: FrameConsole reaches
    /// chrome_client.h `ChromeClient::AddMessageToConsole`, which
    /// ChromeClientImpl hands to the frame's own client
    /// (WebLocalFrameClient::DidAddMessageToConsole).
    fn DidFailResource(&mut self, _url: &str, _message: &str) {}
    /// An uncaught script error's console report, routed as DidFailResource
    /// (`ChromeClient::AddMessageToConsole` → the frame's
    /// WebLocalFrameClient::DidAddMessageToConsole).
    fn DidReportScriptError(&mut self, _error: &JavaScriptException) {}
}

/// The one host object an embedding supplies today: it implements both the
/// Page's WebViewClient and the main frame's WebLocalFrameClient (as content's
/// RenderFrameImpl/WebViewImpl pair serves both in Chromium). The Page splits
/// it into its two up-interfaces at construction.
pub trait PageClient: WebViewClient + WebLocalFrameClient {}
impl<T: WebViewClient + WebLocalFrameClient + ?Sized> PageClient for T {}
/// One main Document's parser client: after a navigation replaced that
/// Document it no longer drives the Page's lifecycle.
struct ScriptClient(Rc<RefCell<dyn WebLocalFrameClient>>, MainDocumentPage);
impl ScriptLoadClient for ScriptClient {
    fn DidPumpParser(&mut self) {
        if let Some(state) = self.1.upgrade() {
            state.InvalidateLayoutOutput();
            state.InvalidateStyle();
            // The parser has returned the same Document arena and released
            // its borrow. Complete allocation/attribute lifecycle effects
            // before the scheduler admits queued parser or async scripts.
            dom::attribute_lifecycle::DrainAttributeLifecycle(&state.main.Current().document.Handle());
            state.DrainPopupLifecycleWithoutScript();
        }
    }
    fn DidPumpParserWithRuntime(
        &mut self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) {
        self.DidPumpParser();
        if let Some(state) = self.1.upgrade() {
            runtime
                .WithHostRuntime(realm, &mut |runtime| {
                    state.DrainPopupLifecycleWithRuntime(runtime)
                })
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
    }
    fn DidApplyStyleSheet(&mut self, _: &str) {
        if let Some(state) = self.1.upgrade() {
            // A stylesheet first invalidates computed style. Whether it also
            // invalidates geometry is decided by the computed-style diff in
            // ResolveStyles, matching Blink's style/layout lifecycle split.
            state.InvalidateStylePreservingGeometry();
        }
    }
    fn DidReportScriptError(&mut self, e: &JavaScriptException) {
        self.0.borrow_mut().DidReportScriptError(e);
    }
    fn DidFailResource(&mut self, url: &str, message: &str) {
        self.0.borrow_mut().DidFailResource(url, message);
    }
}

#[cfg(test)]
mod layout_output_tests;

#[derive(Clone, Copy, Default)]
struct ResourceReferenceDirty(u8);

/// Document-wide resource reference walks a mutation can require. Web fonts
/// have no category: FontFaceSetDocument/CSSFontSelector demand is admitted by
/// every resource poll pass (DocumentResourceFetcher::PollPendingFontsWithBudget runs
/// StartPendingFonts), so no mutation needs a separate font rediscovery.
impl ResourceReferenceDirty {
    const STYLE_SHEETS: u8 = 1 << 0;
    const IMAGES: u8 = 1 << 1;
    const ALL: Self = Self(Self::STYLE_SHEETS | Self::IMAGES);
    /// Element::InvalidateStyleAttribute (core/dom/element.cc:13195-13203)
    /// and animation style samples only SetNeedsStyleRecalc on their element.
    /// They never connect a link/style owner or change an image request;
    /// images the new style references are admitted through the Document's
    /// style-image reference revision after that element's recalc.
    const STYLE_ONLY: Self = Self(0);

    fn Contains(self, flag: u8) -> bool {
        self.0 & flag != 0
    }

    fn IsEmpty(self) -> bool {
        self.0 == 0
    }

    fn Insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// CSSFontSelector inputs belong to one Document. ConstraintSpace also holds
/// the surviving Frame viewport, so installation publishes only these small
/// font aliases; preparing a replacement cannot mutate the old selector.
pub(super) struct PageDocumentFontInputs {
    engine: font_engine::FontEngineHandle,
    queries: Option<font_engine::system::FontQueryCollector>,
    faces: font_engine::description::FontFaceCatalog,
    pending: Cell<bool>,
}
impl PageDocumentFontInputs {
    pub(super) fn Initial(constraints: &ConstraintSpace) -> Self {
        Self {
            engine: constraints
                .font_engine
                .clone()
                .expect("initial Document font owner"),
            queries: constraints.font_queries.clone(),
            faces: constraints.fonts.clone(),
            pending: Cell::new(false),
        }
    }
}

struct PagePaintLifecycle(Rc<dom::document_lifecycle::DocumentLifecycle>);
/// Lease `document` to Layout for a synchronous read outside the Layout and
/// Paint doors (hit testing, geometry, scroll and selection queries over
/// `LayoutEngine::Query` / `GetLayoutResult`), so LayoutObject::GetNode
/// reads the live node as Blink's LayoutObject::GetNode does on the
/// document's sequence. None while a caller up the stack is changing the DOM.
/// Keep the returned lease for the read only: the DOM stays borrowed.
pub(crate) fn LeaseLayoutDocument(
    document: &DocumentEngine,
) -> Option<layout::lifecycle::HeldDocumentLease<'_>> {
    layout::lifecycle::HeldDocumentLease::TryNew(document.Cell())
}

impl paint::PaintLifecycleObserver for PagePaintLifecycle {
    fn SetIntersectionObservationState(
        &self,
        _: dom_values::intersection_observation_state::IntersectionObservationState,
    ) {
    }
    fn AdvanceTo(&self, phase: paint::PaintLifecyclePhase) {
        use dom::document_lifecycle::LifecycleState as State;
        use paint::PaintLifecyclePhase as Phase;
        self.0.AdvanceTo(match phase {
            Phase::InPrePaint => State::InPrePaint,
            Phase::PrePaintClean => State::PrePaintClean,
            Phase::InPaint => State::InPaint,
            Phase::PaintClean => State::PaintClean,
        });
    }
}

/// The Page: what lives for the Page's lifetime (Blink Page, ChromeClient,
/// the root LocalFrameView's paint and cc owners, page-level engines). A
/// main-frame navigation replaces `main`, the main frame's FrameDocument,
/// with the per-Document state it carries; the Page itself survives.
///
/// The stable local-root embedding owners come first: a Document replacement
/// keeps the Frame, widget, rendering service and host policy. They drop
/// before the per-Document owners below, after the impl and main compositor
/// halves are shut down (`Drop for PageState`).
struct PageState {
    web_view_zoom: RefCell<interaction::embedder::timing::WebViewZoom>,
    native_event_handler_host: native_event_handler_host::NativeEventHandlerHostState,
    native_file_reader: RefCell<Option<Arc<dyn fileapi::NativeFileReader>>>,
    kill_ring: RefCell<Option<Rc<dyn interaction::embedder::editing::KillRingPlatform>>>,
    context_menu_widget_geometry: Cell<Option<interaction::embedder::event_handler::NativeContextMenuWidgetGeometry>>,
    frame_owner_loading_client: std::cell::OnceCell<Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient>>,
    local_frames: Rc<local_frame::FrameTree>,
    /// The main frame's LocalFrameView; it survives Document swaps, as a
    /// child frame's view does.
    main_frame_view: Rc<local_frame::LocalFrameView>,
    // The Page's compositor clock and task runners (cc's injected
    // executors), and the RasterEngine of the document sequence (drag
    // images, VideoFrameSubmitter resources; the internal presenter's impl
    // half is given the same engine).
    compositor_executor: Arc<PageCompositorExecutor>,
    compositor_raster_executor: Arc<PageCompositorExecutor>,
    raster_engine: RasterEngine,
    // The embedding presents this Page's CompositorFrames (the impl half
    // runs on its compositor thread); otherwise the synchronous internal
    // presenter owns the impl half (`synchronous_presenter`).
    external_presentation: Cell<bool>,
    // The cc main half on this thread (S1b-7, `main_compositor`): ProxyMain
    // (stopped before the LayerTreeHost shuts down), its Send + Sync request
    // endpoint, the LayerizeEngine and its PropertyTreeFeatures.
    proxy_main: std::cell::OnceCell<RefCell<main_compositor::MainProxy>>,
    proxy_main_state: std::cell::OnceCell<
        Arc<layerize::host::ProxyMainState>,
    >,
    layerize: std::cell::OnceCell<RefCell<main_compositor::MainLayerize>>,
    main_property_tree_features:
        std::cell::OnceCell<layerize::commit::property_tree_services::PropertyTreeFeatureValues>,
    main_compositor_shut_down: Cell<bool>,
    // A visibility change made inside ProxyMain::BeginMainFrame (the Page
    // lifecycle), applied when it returns.
    pending_main_compositor_visible: Cell<Option<bool>>,
    // A main-half call made outside the Page's own tasks (composited
    // scrollbar layer updates from scrollbar animation callbacks) whose
    // in-process Proxy tasks and effects the internal presenter runs at the
    // next lifecycle.
    main_compositor_mutated_outside_lifecycle: Cell<bool>,
    // ProxyMain::BeginMainFrame is running (PaintArtifactCompositor::Update
    // is only admitted inside it).
    in_main_compositor_frame: Cell<bool>,
    main_compositor_effects: RefCell<Vec<CompositorMainThreadEffect>>,
    // The compositor thread's task runner (input-queue posts).
    compositor_task_runner: RefCell<CompositorTaskRunner>,
    // Its input-blocking runner. Absent (single-thread compositing), the
    // hit-test reply runs in place where the main-thread runner would run it
    // (InputThreadTaskRunner(kInputBlocking) falls back to the main-thread
    // runner, widget_input_handler_manager.cc:1250-1258).
    compositor_input_blocking_task_runner: RefCell<Option<CompositorInputBlockingTaskRunner>>,
    // Blink's ParentLocalSurfaceIdAllocator: the parent sequence advances
    // whenever the surface parameters change
    // (components/viz/common/surfaces/parent_local_surface_id_allocator.cc:
    // 74-96; cc/trees/unbounded_frame_sink_handler.cc:56-77).
    compositor_local_surface_id: Cell<Option<compositor_values::surface_id::LocalSurfaceId>>,
    compositor_surface_parameters: Cell<Option<(CompositorSize, u32)>>,
    // LayerTreeHost page scale limits (WebViewImpl -> LayerTreeHost).
    compositor_page_scale: Cell<(f32, f32, f32)>,
    // The last artifact pushed to PAC and its viewport
    // (LocalFrameView::PushPaintArtifactToCompositor), so an unchanged Page
    // frame does not run PaintArtifactCompositor::Update again.
    pushed_paint_artifact:
        RefCell<Option<(std::sync::Weak<paint::artifact::PaintArtifact>, u64, (u32, u32, u64))>>,
    // The layout zoom of the pushed artifact (InputRouter's widget scale).
    compositor_input_scale: Cell<f64>,
    // VideoFrameSubmitter state: the video SurfaceLayers, their frame
    // tokens and the child frames queued for the external runtime.
    video_surfaces: RefCell<HashMap<u64, VideoSurfaceEntry>>,
    video_frame_token: Cell<u32>,
    outbound_child_frames: RefCell<std::collections::VecDeque<PageChildCompositorFrame>>,
    synchronous_presenter: RefCell<Option<synchronous_presenter::SynchronousPresenter>>,
    constraints: Rc<RefCell<ConstraintSpace>>,
    platform_fonts: font_engine::description::FontFaceCatalog,
    visual_viewport_identity: u64,
    /// The main frame's LocalFrameClient (local_frame_client.h); child
    /// frames route their frame-client calls through it, as before.
    client: Rc<RefCell<dyn WebLocalFrameClient>>,
    /// The Page's ChromeClient (chrome_client.h, `Page::GetChromeClient`).
    view_client: Rc<RefCell<dyn WebViewClient>>,
    should_paint_base_background_color: Rc<Cell<bool>>,
    base_background_color: Rc<Cell<Color>>,
    should_clear_document_background: Rc<Cell<bool>>,
    event_timing_widget: Rc<event_timing::PageEventTimingWidget>,
    external_compositor_clock: RefCell<Option<PageCompositorClockMapping>>,
    performance_visible: Cell<bool>,
    performance_visibility_changed_at: Cell<Option<std::time::Instant>>,
    has_begin_frame_source: Rc<Cell<bool>>,
    begin_frame_source: RefCell<Option<Arc<dyn foundation::begin_frame::BeginFrameSource>>>,
    preferred_color_scheme: Rc<Cell<PreferredColorScheme>>,
    forced_colors: Rc<Cell<ForcedColors>>,
    /// Host view activation is independent of Document's focused element.
    page_focused: Cell<bool>,
    /// ValidationMessageClient (ChromeClient): the visible validation bubble.
    validation_message: RefCell<Option<validation_message::VisibleValidationMessage>>,
    validation_message_visibility: RefCell<Option<ValidationMessageVisibility>>,
    popup_tasks: popup_tasks::PagePopupTasks,
    /// The Page's one interaction engine; frames attach as their documents
    /// install (crates/interaction/README.md, step B2). A main-frame commit
    /// replaces it with the engine of the widget's next Document
    /// (InteractionEngine::ForNextDocument).
    interaction_engine: CommittedDocumentOwner<interaction::InteractionEngine>,
    /// The main frame's current Document and per-document engines and state.
    main: CommittedDocumentOwner<FrameDocument>,
    /// The root LocalFrameView's PaintController and PaintArtifactCompositor
    /// inputs; a main-frame commit starts a new one.
    paint_engine: RefCell<paint::PaintEngine>,
    system_fonts: RefCell<crate::page::lifecycle::font_step::SystemFontSession>,
    interaction_text_settings:
        RefCell<Option<interaction::embedder::hit_test::InteractionTextSettings>>,
    /// Page::GetAutoscrollController's mouse autoscroll.
    mouse_autoscroll:
        RefCell<Weak<interaction::embedder::event_handler::PageMouseAutoscroll>>,
    autoscroll_cursor_overridden: Cell<bool>,
    scroll_finished_hover_dirty: Cell<bool>,
    /// The widget needs a frame (ChromeClient::ScheduleAnimation).
    dirty: Cell<bool>,
    // Only offsets have changed since the last completed presentation.
    scroll_only: Cell<bool>,
    // A stable image resource id published a new immutable content snapshot.
    // This never means DOM, layout geometry or display-item recording changed.
    paint_resources_dirty: Cell<bool>,
    /// LayerTreeHost::SetNeedsAnimate for the next BeginFrame.
    animation_begin_frame_requested: Cell<bool>,
}
#[derive(Clone, Copy)]
struct CompositorAnimationInstallation {
    identity: u64,
    generation: u64,
    element_id: u64,
}

const COMPOSITOR_TRANSFORM_ANIMATION_SALT: u64 = 0x5452_414e_5346_4f52;
const COMPOSITOR_OPACITY_ANIMATION_SALT: u64 = 0x4f50_4143_4954_5900;

/// The typed compositor target property of a Page-installed KeyframeModel,
/// ordered like cc's TargetProperty::Type (cc/trees/target_property.h) so it
/// can key Page's installation map. Blink keys these by the typed
/// CompositorTargetProperty / CSSPropertyID, never by a property string
/// (compositor_animations.cc). `paint::artifact::CompositedAnimationProperty` derives
/// no ordering, so this wrapper supplies cc's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CompositedPropertyKey(paint::artifact::CompositedAnimationProperty);

impl CompositedPropertyKey {
    fn TargetProperty(self) -> i32 {
        match self.0 {
            paint::artifact::CompositedAnimationProperty::Transform => {
                layerize::commit::animation::AnimationTargetProperty::TRANSFORM as i32
            }
            paint::artifact::CompositedAnimationProperty::Opacity => {
                layerize::commit::animation::AnimationTargetProperty::OPACITY as i32
            }
        }
    }
    /// The animation engine's compositor-driven property list is keyed by
    /// CSS property name; convert once at that crate boundary.
    fn CSSPropertyName(self) -> &'static str {
        match self.0 {
            paint::artifact::CompositedAnimationProperty::Transform => "transform",
            paint::artifact::CompositedAnimationProperty::Opacity => "opacity",
        }
    }
    fn FromCurve(curve: &animation::CompositorPropertyCurve) -> Self {
        Self(match curve {
            animation::CompositorPropertyCurve::Transform(_) => {
                paint::artifact::CompositedAnimationProperty::Transform
            }
            animation::CompositorPropertyCurve::Opacity(_) => {
                paint::artifact::CompositedAnimationProperty::Opacity
            }
        })
    }
}

impl PartialOrd for CompositedPropertyKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CompositedPropertyKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.TargetProperty().cmp(&other.TargetProperty())
    }
}

fn CompositorAnimationIdentity(effect_id: u64, property: CompositedPropertyKey) -> u64 {
    effect_id
        ^ match property.0 {
            paint::artifact::CompositedAnimationProperty::Transform => COMPOSITOR_TRANSFORM_ANIMATION_SALT,
            paint::artifact::CompositedAnimationProperty::Opacity => COMPOSITOR_OPACITY_ANIMATION_SALT,
        }
}

fn CompositorAnimationTimingFunction(
    easing: &animation::CSSTimingFunction,
) -> layerize::commit::animation::AnimationTimingFunction {
    match easing {
        animation::CSSTimingFunction::Linear => layerize::commit::animation::AnimationTimingFunction::Linear,
        animation::CSSTimingFunction::CubicBezier([x1, y1, x2, y2]) => {
            layerize::commit::animation::AnimationTimingFunction::CubicBezier(
                scroll_animation::cubic_bezier::CubicBezier::new(*x1, *y1, *x2, *y2),
            )
        }
        animation::CSSTimingFunction::Steps {
            count,
            jump_at_start,
        } => layerize::commit::animation::AnimationTimingFunction::Steps {
            count: *count,
            jump_at_start: *jump_at_start,
        },
    }
}

fn CompositorPropertyAnimationMutation(
    candidate: &animation::CompositorAnimationCandidate,
    binding: &paint::artifact::CompositedAnimationPropertyBinding,
    start_time: Option<scroll_animation::TimeTicks>,
) -> Option<(CompositedPropertyKey, layerize::commit::animation::PropertyAnimationMutation)> {
    let property = CompositedPropertyKey(binding.property);
    let target_property = property.TargetProperty();
    let curve = match binding.property {
        paint::artifact::CompositedAnimationProperty::Transform => {
            let animation::CompositorPropertyCurve::Transform(keyframes) = candidate
                .curves
                .iter()
                .find(|curve| matches!(curve, animation::CompositorPropertyCurve::Transform(_)))?
            else {
                unreachable!()
            };
            let mut curve = layerize::commit::animation::KeyframedTransformAnimationCurve::default();
            for (offset, value) in keyframes {
                curve.AddKeyframe(
                    scroll_animation::TimeDelta::Microseconds(
                        (candidate.timing.duration.max(0.0) * offset * 1_000_000.0) as i64,
                    ),
                    value.clone(),
                    CompositorAnimationTimingFunction(&candidate.timing.easing),
                );
            }
            layerize::commit::animation::CompositorAnimationCurve::Transform(curve)
        }
        paint::artifact::CompositedAnimationProperty::Opacity => {
            let animation::CompositorPropertyCurve::Opacity(keyframes) = candidate
                .curves
                .iter()
                .find(|curve| matches!(curve, animation::CompositorPropertyCurve::Opacity(_)))?
            else {
                unreachable!()
            };
            let mut curve = layerize::commit::animation::KeyframedFloatAnimationCurve::default();
            for (offset, value) in keyframes {
                curve.AddKeyframe(
                    scroll_animation::TimeDelta::Microseconds(
                        (candidate.timing.duration.max(0.0) * offset * 1_000_000.0) as i64,
                    ),
                    *value,
                    CompositorAnimationTimingFunction(&candidate.timing.easing),
                );
            }
            layerize::commit::animation::CompositorAnimationCurve::Float(curve)
        }
    };
    let identity = CompositorAnimationIdentity(candidate.effect_id, property);
    let direction = match candidate.timing.direction {
        animation::CSSPlaybackDirection::Normal => layerize::commit::animation::AnimationDirection::NORMAL,
        animation::CSSPlaybackDirection::Reverse => layerize::commit::animation::AnimationDirection::REVERSE,
        animation::CSSPlaybackDirection::Alternate => {
            layerize::commit::animation::AnimationDirection::ALTERNATE_NORMAL
        }
        animation::CSSPlaybackDirection::AlternateReverse => {
            layerize::commit::animation::AnimationDirection::ALTERNATE_REVERSE
        }
    };
    let fill_mode = match candidate.timing.fill {
        animation::CSSFillMode::None => layerize::commit::animation::AnimationFillMode::NONE,
        animation::CSSFillMode::Forwards => layerize::commit::animation::AnimationFillMode::FORWARDS,
        animation::CSSFillMode::Backwards => layerize::commit::animation::AnimationFillMode::BACKWARDS,
        animation::CSSFillMode::Both => layerize::commit::animation::AnimationFillMode::BOTH,
    };
    Some((
        property,
        layerize::commit::animation::PropertyAnimationMutation::Install {
            identity,
            element: compositor_values::input_types::ElementId::new(
                binding.element_id.GetInternalValue(),
            ),
            curve,
            target_property,
            iterations: candidate.timing.iterations,
            iteration_start: 0.0,
            start_delay: scroll_animation::TimeDelta::Microseconds(
                (candidate.timing.delay * 1_000_000.0) as i64,
            ),
            direction,
            playback_rate: 1.0,
            fill_mode,
            start_time,
            hold_time: (candidate.timing.play_state == animation::CSSPlayState::Paused).then(
                || {
                    scroll_animation::TimeDelta::Microseconds(
                        (candidate.local_time * 1_000_000.0) as i64,
                    )
                },
            ),
        },
    ))
}

/// The Page as one main-frame Document sees it: `upgrade` yields the Page
/// only while that Document is still the main frame's. Holders bound to a
/// main Document (its lifecycle's frame view, its Window's scroll and
/// navigation hosts, its resource clients) keep acting on that Document
/// alone after a navigation replaced it, as they did when each Document had
/// its own PageState.
#[derive(Clone)]
pub(super) struct MainDocumentPage {
    page: Weak<PageState>,
    document: Weak<FrameDocument>,
}

impl MainDocumentPage {
    /// The Page for its current main Document.
    pub(super) fn new(page: &Rc<PageState>) -> Self {
        Self {
            page: Rc::downgrade(page),
            document: page.main.Downgrade(),
        }
    }
    /// The Page for its current main Document, if the Page is alive.
    pub(super) fn FromWeak(page: &Weak<PageState>) -> Self {
        match page.upgrade() {
            Some(page) => Self::new(&page),
            None => Self {
                page: page.clone(),
                document: Weak::new(),
            },
        }
    }
    pub(super) fn upgrade(&self) -> Option<Rc<PageState>> {
        let page = self.page.upgrade()?;
        let document = self.document.upgrade()?;
        page.main.Is(&document).then_some(page)
    }
    /// 1 while the Document is still the Page's main Document, else 0.
    pub(super) fn strong_count(&self) -> usize {
        usize::from(self.upgrade().is_some())
    }
    /// The Page's address (the main frame's identity).
    pub(super) fn as_ptr(&self) -> *const PageState {
        self.page.as_ptr()
    }
}

/// The main frame's current DOM selection, as drag images and the
/// lifecycle read it. The main frame's MouseFrameGeometry is its
/// `FrameClient`.
struct PageMouseFrameGeometry;
impl PageMouseFrameGeometry {
    fn CurrentSelection(
        state: &PageState,
    ) -> Option<layout::values::DOMSelection> {
        let current_main = state.main.Current();
        let owner = current_main.document.borrow();
        interaction::embedder::editing::CurrentDOMSelectionForFocus(
            owner.GetDocument(),
            &state.main.Current().editing.selections,
        )
    }
}

impl PageState {
    /// ChromeClient::GetScreenInfo and the preferred color scheme, as cursor
    /// selection reads them. None until the native widget installs its
    /// cursor metrics.
    fn CursorScreenInfo(&self) -> Option<interaction::embedder::hit_test::CursorScreenInfo> {
        Some(interaction::embedder::hit_test::CursorScreenInfo {
            host_metrics: interaction::embedder::hit_test::ResidentCursorHostMetrics {
                device_scale_factor: self.constraints.borrow().device_pixel_ratio as f32,
                system_cursor_size_dip: self.native_event_handler_host.system_cursor_size_dip.get()?,
            },
            preferred_color_scheme: match self.preferred_color_scheme.get() {
                PreferredColorScheme::kDark => {
                    interaction::output::ColorScheme::kDark
                }
                PreferredColorScheme::kLight => {
                    interaction::output::ColorScheme::kLight
                }
            },
        })
    }
    /// The root frame's Interaction, as the engine's frame registry holds it.
    fn RootInteraction(&self) -> Option<interaction::Interaction<'static>> {
        let root = self.FrameTree().root;
        self.interaction_engine.Current().Frame(&root)
    }
    /// The main frame's LocalDOMWindow WindowPerformance clock. The main
    /// LocalFrame holds it as each child LocalFrame holds its own; a reused
    /// Window keeps it across the Documents it serves.
    fn MainWindowPerformanceTiming(&self) -> Rc<webapi::realm_global::WindowPerformanceTiming> {
        self.FrameTree().main_frame.window_performance_timing.borrow().clone()
    }
    /// Document::Shutdown releases the resident Layout/Style graph of the
    /// main frame's Document `main` before the Document lifecycle and Window
    /// execution context are retired. Root navigation keeps the Page alive,
    /// so relying on the FrameDocument's eventual Rc destruction leaves
    /// resolver-owned cycles from the old document detached from every live
    /// root but still allocated.
    fn ShutdownDocumentEngines(main: &FrameDocument) {
        if main.style.borrow().Query().IsDetached() {
            return;
        }
        // Each destroyed LayoutObject stops the Page's AutoscrollController
        // if it holds it (LayoutObject::WillBeDestroyed, layout_object.cc:
        // 4086-4091), through the controller installed on the engine.
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            {
                let document = main.document.borrow();
                let mut layout = main.layout.borrow_mut();
                crate::page::lifecycle::layout_step::DetachDocumentLayoutTreeWithEngine(
                    &mut layout,
                    &document,
                );
            }
            // cpp: core/dom/document.cc:3315-3478 Document::Shutdown -> StyleEngine
            // ::DidDetach (core/css/style_engine.cc:1058-1081). The Document is retired; no lifecycle follows.
            let _ = main.style.borrow_mut().Apply(
                &mut main.document.borrow_mut(),
                style::mutation::StyleMutation::Detach,
            );
        }
        // Dropping Persistent roots records heap activity but deliberately
        // does not use allocation pressure to request a collection. Retiring
        // a whole Document is the explicit cppgc scheduling point: enqueue a
        // low-priority owner turn after the non-nestable detach scope exits.
        foundation::RequestLayoutHeapCollection();
    }

    fn InteractionEventClock(
        &self,
    ) -> Rc<dyn interaction::events::EventClock> {
        Rc::new(PageInteractionEventClock(
            self.compositor_executor.clone(),
        ))
    }

    pub(super) fn PublishPreparedDocumentInputs(&self) {
        if self.main.Current().DocumentFontInputs().pending.replace(false) {
            let mut constraints = self.constraints.borrow_mut();
            constraints.images = Default::default();
            constraints.canvases = Default::default();
            constraints.fullscreen_element_blocks_layout_view_scroll = false;
            constraints.font_engine = Some(self.main.Current().DocumentFontInputs().engine.clone());
            constraints.font_queries = self.main.Current().DocumentFontInputs().queries.clone();
            constraints.fonts = self.main.Current().DocumentFontInputs().faces.clone();
        }
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.main.Current().document.borrow().GetDocument().Lifecycle().clone()
    }
    fn CommitRetainedPaintLifecycle(&self) {
        use dom::document_lifecycle::LifecycleState::*;
        let lifecycle = self.DocumentLifecycle();
        match lifecycle.GetState() {
            PaintClean => return,
            StyleClean => lifecycle.AdvanceTo(LayoutClean),
            LayoutClean | CompositingInputsClean | PrePaintClean => {}
            state => panic!("retained paint requires a completed lifecycle phase: {state:?}"),
        }
        if lifecycle.GetState() != PrePaintClean {
            lifecycle.AdvanceTo(InPrePaint);
            lifecycle.AdvanceTo(PrePaintClean);
        }
        lifecycle.AdvanceTo(InPaint);
        lifecycle.AdvanceTo(PaintClean);
    }
    pub(super) fn InstallDocumentLoaderOwners(&self, owners: loader::LoaderDocumentOwners) {
        *self.main.Current().document_loader_owners.borrow_mut() = Some(owners);
    }

    pub(super) fn DocumentLoaderOwners(&self) -> loader::LoaderDocumentOwners {
        self.main.Current().document_loader_owners
            .borrow()
            .clone()
            .expect("Page installs its current DocumentLoader owners before interaction assembly")
    }

    pub(super) fn DocumentLoaderLifecycle(&self) -> Rc<loader::LoaderDocumentLifecycleState> {
        self.DocumentLoaderOwners().lifecycle
    }

    pub(super) fn DocumentLoaderNavigation(
        &self,
    ) -> Rc<loader::document_loader::DocumentLoaderNavigationState> {
        self.DocumentLoaderOwners().navigation
    }

    /// LayoutImage::Paint owns the observation point while UseCounter remains
    /// document state. Paint publishes the exact LayoutImage resource ids it
    /// visited; Page joins that immutable fact with the live resource-client
    /// relation after a successful paint commit.
    ///
    /// cpp: core/layout/layout_image.cc:302-314
    fn CountPaintUseCounters(&self, artifact: &paint::artifact::PaintArtifact) {
        let current_main = self.main.Current();
        let mut owner = current_main.document.borrow_mut();
        let document = owner.GetDocumentMut();
        for image_id in artifact.PaintedLayoutImageResourceIds() {
            if document.ImageResourceMaybeAnimated(image_id)
                && document.ImageResourceUsedByMultipleReplacedImages(image_id)
            {
                document.CountUse(dom::WebFeature::kAnimatedImageUsedMoreThanOnce);
            }
        }
    }

    /// Route Layout's source ScrollRectToVisible result back through the Page
    /// owners. Layout has already moved its resident ScrollableAreas, the
    /// offsets' only owners; each moved scroller's event is enqueued
    /// (EnqueueScrollEventIfNeeded) and smooth requests retain the existing
    /// programmatic animator owner.
    fn ApplyNativeScrollResult(
        &self,
        result: layout::values::NativeScrollResult,
    ) {
        let did_scroll = result.did_scroll;
        for update in result.offsets {
            self.main.Current().document.EnqueueScrollEventForScroller(update.node_id);
        }
        for request in result.programmatic_requests {
            let behavior = if request.behavior
                == layout_style::style::scroll_enums::mojom::blink::ScrollBehavior::kSmooth
            {
                ViewportScrollBehavior::Smooth
            } else {
                ViewportScrollBehavior::Instant
            };
            self.SetProgrammaticScrollOffset(
                request.node_id,
                Offset {
                    x: request.offset.x() as f64,
                    y: request.offset.y() as f64,
                },
                behavior,
                request.source_type,
            );
        }
        if did_scroll {
            self.main.Current().document.borrow_mut().InvalidatePaint();
            self.ScheduleFrame();
        }
    }

    /// SelectionEditor posts this invalidation to the internal-default task
    /// runner so the synchronous selection/hit-test transaction has fully
    /// unwound before LayoutNG is dirtied. Page owns only task routing; the
    /// source invalidation walk remains in Layout.
    fn RunTextOverflowLayoutInvalidationTasks(&self) {
        let pending =
            std::mem::take(&mut *self.main.Current().pending_text_overflow_layout_invalidations.borrow_mut());
        if pending.is_empty() {
            return;
        }
        let invalidated = {
            let current_main = self.main.Current();
            let mut layout = current_main.layout.borrow_mut();
            let current_main = self.main.Current();
            let owner = current_main.document.borrow();
            pending.into_iter().fold(false, |changed, node_id| {
                layout
                    .Apply(owner.GetDocument(), layout::mutation::LayoutMutation::Selection(
                        layout::queries::selection::SelectionMutation::InvalidateTextOverflowLayoutForNode {
                            node_id,
                        },
                    ))
                    .layout
                    || changed
            })
        };
        if invalidated {
            self.InvalidateLayoutOutput();
            self.ScheduleVisualUpdate();
        }
    }

    fn InvalidateStyle(&self) {
        self.InvalidateLayoutOutput();
        self.InvalidateStylePreservingGeometry();
    }
    fn InvalidateStylePreservingGeometry(&self) {
        self.InvalidateStylePreservingGeometryWithResources(ResourceReferenceDirty::ALL);
    }
    fn InvalidateStylePreservingGeometryWithResources(&self, resources: ResourceReferenceDirty) {
        self.DocumentLifecycle().ScheduleVisualUpdate();
        self.main.Current().styles_resolved.set(false);
        self.MarkResourceReferencesDirty(resources);
        self.ScheduleVisualUpdate();
    }
    fn MarkResourceReferencesDirty(&self, resources: ResourceReferenceDirty) {
        let mut dirty = self.main.Current().resource_references_dirty.get();
        dirty.Insert(resources);
        self.main.Current().resource_references_dirty.set(dirty);
    }
    /// Element::RecalcOwnStyle still installs a visually identical computed
    /// style on its LayoutObject. Chromium performs that owner update during
    /// UpdateStyleAndLayoutTree without scheduling Layout/PrePaint/Paint. Keep
    /// the same identity/lifecycle here before a retained scroll or frame can
    /// observe the canonical Element style.
    fn SynchronizeNonVisualStyleOwners(&self) {
        let (geometry_can_remain_current, owner_updates, geometry_revision) = {
            let current_main = self.main.Current();
            let owner = current_main.document.borrow();
            let state = owner.GetDocument().StyleState();
            (
                self.main.Current().styles_resolved.get()
                    && state.impact.IsEmpty()
                    && state.paint_style_nodes.is_empty()
                    && !state.layout_inputs_require_tree
                    && state.layout_tree_roots.is_empty()
                    && state.layout_reattach_nodes.is_empty()
                    && state.geometry_input_nodes.is_empty()
                    && state.editing_input_nodes.is_empty(),
                !state.layout_style_nodes.is_empty(),
                state.measurement_geometry_revision,
            )
        };
        let revision_needs_certification = self.main.Current().layout_revision.get() != Some(geometry_revision);
        if !geometry_can_remain_current || (!owner_updates && !revision_needs_certification) {
            return;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.SynchronizeNonVisualStyleOwners");
        if owner_updates {
            crate::page::lifecycle::layout_step::SynchronizeLayoutTreeWithEngine(
                &mut self.main.Current().layout.borrow_mut(),
                &mut self.main.Current().document.borrow_mut(),
                &self.main.Current().interaction_state.borrow(),
                &self.constraints.borrow(),
            );
        }
        let geometry_current = self.main.Current().layout.borrow().Query().Output().is_some();
        if geometry_current {
            // Style recalc may have conservatively revoked Page's revision
            // before the native SetStyle diff proved that no LayoutObject needs
            // layout. Re-certify the same resident result; never do this when
            // the owning LayoutEngine reports a dirty root.
            self.MarkLayoutCurrent();
        }
        trace.set("owner_updates", owner_updates as u8 as f64);
        trace.set("geometry_current", geometry_current as u8 as f64);
        trace.set(
            "remaining",
            self.main.Current().document
                .borrow()
                .GetDocument()
                .StyleState()
                .layout_style_nodes
                .len() as f64,
        );
    }
    /// Rechrom-only, no Blink counterpart: the animation engine's targeted
    /// paint batch proves that only Element.animate() samples changed since
    /// the last committed lifecycle (one BeginFrame can deliver several). Any
    /// other external input revokes that proof, so each input entry below
    /// except `TickAnimations` calls this first, as do the compositor scroll
    /// reflection (`Page::ApplyCompositorScrollOffset`) and a local SVG
    /// resource change during style resolution. This is the only place that
    /// ends the batch.
    fn EndAnimationPaintBatch(&self) {
        self.ApplyAnimationMutation(animation::AnimationMutation::InvalidatePaintBatch);
    }

    /// A DOM mutation outside any script turn: no-JS Page mutations and
    /// interaction control-value/checked actions. JavaScript DOM mutations
    /// and the public `Page::ApplyDOMMutation` use the runtime scope
    /// (`PageScripts::ApplyDOMMutation`).
    fn ApplyDOMMutationWithoutScript(&self, m: &dom::dom_mutation::DOMMutation) {
        self.EndAnimationPaintBatch();
        self.ApplyDOMMutation(m, &mut |_, _| {
            assert!(
                self.main.Current().bindings.borrow().upgrade().is_none(),
                "cached image event requires the Page runtime scope"
            );
        });
    }

    // Document::SetFocusedElement / SetHoverElement / SetActiveElement: the
    // Document records selector and paint invalidation; the geometry stays a
    // stale-paint candidate.
    fn SetUserInteractionState(&self, m: dom::InteractionStateMutation) {
        self.EndAnimationPaintBatch();
        let invalidation = {
            let current_main = self.main.Current();
            let layout = current_main.layout.borrow();
            self.main.Current().document.borrow_mut().SetUserInteractionState(
                &mut self.main.Current().interaction_state.borrow_mut(),
                m.state,
                &|id| layout.Query().HasEffectiveAppearance(id),
            )
        };
        if !invalidation.is_empty() {
            if let Some(bindings) = self.main.Current().bindings.borrow().upgrade() {
                bindings
                    .borrow_mut()
                    .SetFocusedNode(m.state.focused_element.map(dom::Element::Id));
            }
        }
        self.ApplyInvalidation(invalidation);
    }

    fn AddParsedStyleSheet(&self, m: document_resources::CSSOMMutation) {
        self.EndAnimationPaintBatch();
        let invalidation = self
            .main.Current().resources
            .borrow()
            .as_ref()
            .expect("stylesheet before navigation")
            .AddParsedStyleSheet(m.style_sheet, &m.base_url)
            .unwrap_or_else(|e| std::panic::panic_any(e));
        self.ApplyInvalidation(invalidation);
    }

    fn ResizeLayoutViewport(&self, m: document::ViewportMutation) {
        self.EndAnimationPaintBatch();
        let invalidation = self
            .main.Current().document
            .ResizeViewport(&mut self.constraints.borrow_mut(), m.size);
        // LocalFrameView::SetLayoutSizeInternal -> Document::
        // LayoutViewportWasResized / MediaQueryAffectingValueChanged(
        // kViewport) (core/frame/local_frame_view.cc:4075-4085;
        // core/dom/document.cc:5717-5745, 1204-1211):
        // the new size reaches StyleEngine's MediaValues now.
        self.MediaQueryAffectingValueChanged();
        self.ApplyInvalidation(invalidation);
    }

    // ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc): the
    // resident PaintLayerScrollableArea, the offset's only owner (the
    // LayoutView's for the document element), takes the offset now, so the
    // caller's next read sees it; the Document enqueues the scroll event and
    // keeps the paint-property update for the next lifecycle.
    fn SetScrollOffset(&self, m: document::ScrollMutation) {
        self.EndAnimationPaintBatch();
        let invalidation = self.main.Current().SetScrollOffset(m);
        self.ApplyInvalidation(invalidation);
    }

    fn TickAnimations(&self, m: animation::AnimationTick) {
        self.ApplyAnimationMutation(animation::AnimationMutation::Tick(m));
    }
}

// The frame environment's change points into the Document's StyleEngine
// (StyleMutation::{FontMetricsChanged, ThemeChanged, MediaChanged}). Each
// writer of an underlying fact (ConstraintSpace size, device scale and zoom,
// preferred color scheme, forced colors) calls the matching method right
// after its write, as Blink's writers call StyleEngine::
// MediaQueryAffectingValueChanged / PlatformColorsChanged. The returned
// invalidation is dropped: every writer already dirties style through its
// own path (InvalidateStyle / ApplyInvalidation), and StyleEngine records
// its own dirty state.
impl PageState {
    fn FrameMediaValues(
        &self,
    ) -> style::media_queries::media_values_cached::MediaValuesCachedData {
        crate::page::lifecycle::style_step::MediaValuesForLayout(
            &self.constraints.borrow(),
            self.preferred_color_scheme.get(),
            self.forced_colors.get(),
        )
    }
    /// StyleEngine::StyleEngine (core/css/style_engine.cc:251-286): a new Document's
    /// StyleEngine binds its CSSFontSelector, LayoutTheme and MediaValues.
    fn AttachStyleEnvironment(&self) {
        let media = self.FrameMediaValues();
        let _ = crate::page::lifecycle::style_step::AttachStyleEnvironment(
            &mut self.main.Current().style.borrow_mut(),
            &mut self.main.Current().document.borrow_mut(),
            &self.constraints.borrow(),
            media,
            self.main.Current().StyleFontMetrics(),
        );
    }
    /// Document::MediaQueryAffectingValueChanged (core/dom/document.cc:1204-1211).
    pub(super) fn MediaQueryAffectingValueChanged(&self) {
        let media = self.FrameMediaValues();
        let _ = crate::page::lifecycle::style_step::MediaQueryAffectingValueChanged(
            &mut self.main.Current().style.borrow_mut(),
            &mut self.main.Current().document.borrow_mut(),
            media,
        );
    }
    /// LocalFrame::MediaQueryAffectingValueChangedForLocalSubtree
    /// (core/frame/local_frame.cc:1824-1833): a Page-wide media fact (preferred color
    /// scheme, forced colors) reaches the root Document and every local child
    /// frame's Document.
    pub(super) fn MediaQueryAffectingValueChangedForLocalSubtree(&self) {
        self.MediaQueryAffectingValueChanged();
        self.FrameTree().ChildFramesMediaQueryAffectingValueChanged();
    }
    /// LayoutTheme platform change -> StyleEngine::PlatformColorsChanged
    /// (core/css/style_engine.cc:1388-1402).
    fn NativeThemeChanged(&self) {
        let _ = crate::page::lifecycle::style_step::NativeThemeChanged(
            &mut self.main.Current().style.borrow_mut(),
            &mut self.main.Current().document.borrow_mut(),
            &self.constraints.borrow(),
        );
    }
}

// Lifecycle invalidation merge: the one value an owner returns after
// changing its objects in place (crates/browser/README.md, "Page flags and
// LifecycleInvalidation"). Page only maps it onto its lifecycle flags; the
// owner already marked its own dirty state.
impl PageState {
    fn ApplyInvalidation(&self, invalidation: foundation::LifecycleInvalidation) {
        // Merging flags never re-borrows the Document: an owner may report
        // while it still holds it (the parser's stylesheet receiver lends the
        // Document under its mutable arena borrow). That owner already
        // scheduled its own lifecycle (Document::ScheduleLayoutTreeUpdate);
        // otherwise schedule it here (LocalFrameView::ScheduleRelayout,
        // ScheduleVisualUpdate), as before the owners returned this value.
        let lifecycle = self
            .main.Current().document
            .Handle()
            .try_borrow()
            .ok()
            .map(|owner| owner.GetDocument().Lifecycle().clone());
        // A scroll offset moved Layout's resident ScrollableArea in place; the
        // geometry that depends on it (sticky offsets, anchoring) settles at
        // the next layout update, so it drops the published revision too.
        if invalidation.layout || invalidation.scroll_offset {
            self.main.Current().layout_revision.set(None);
            if let Some(lifecycle) = &lifecycle {
                lifecycle.ScheduleLayout();
            }
        }
        let mut references = ResourceReferenceDirty::STYLE_ONLY;
        if invalidation.active_style_sheets {
            references.Insert(ResourceReferenceDirty(ResourceReferenceDirty::STYLE_SHEETS));
        }
        if invalidation.image_sources {
            references.Insert(ResourceReferenceDirty(ResourceReferenceDirty::IMAGES));
        }
        if invalidation.style {
            if let Some(lifecycle) = &lifecycle {
                lifecycle.ScheduleVisualUpdate();
            }
            self.main.Current().styles_resolved.set(false);
        }
        if invalidation.style || !references.IsEmpty() {
            self.MarkResourceReferencesDirty(references);
        }
        if invalidation.paint_resources {
            self.paint_resources_dirty.set(true);
        }
        if invalidation.animation_frame {
            self.animation_begin_frame_requested.set(true);
        }
        if invalidation.invalidates_retained_paint() {
            self.scroll_only.set(false);
        } else if invalidation.scroll_offset && !self.dirty.get() {
            // Keep the proof across coalesced offset writes, but never admit
            // a scroll that follows another pending mutation.
            self.scroll_only.set(true);
        }
        if invalidation.needs_lifecycle() {
            self.ScheduleFrame();
        }
    }
}

/// The local root's resource host: its fetcher's owners already changed in
/// place (crates/browser/document_resources); Page merges the invalidation
/// and routes the frames its compositor and paint engine hold.
impl document_resources::DocumentResourceHost for PageState {
    fn InvalidateLifecycle(&self, invalidation: foundation::LifecycleInvalidation) {
        self.ApplyInvalidation(invalidation);
    }
    fn PresentVideoFrame(&self, node_id: u64, resource: image_resource::VideoFrameResource) {
        let foreign_layer = self
            .PublishVideoFrame(node_id, &resource)
            .unwrap_or_else(|error| panic!("video child Surface publication failed: {error}"));
        // VideoFrameCompositor / WebMediaPlayerImpl hand the new cc layer to
        // the element's paint owner (HTMLVideoElement::SetCcLayer ->
        // LayoutVideo paint invalidation); Paint updates its foreign layer in
        // place.
        let invalidation = self.ApplyPaintMutation(paint::PaintMutation::SetCcLayer {
            node_id,
            layer: Some(foreign_layer),
        });
        self.ApplyInvalidation(invalidation);
        self.main.Current().video_frame_resources
            .borrow_mut()
            .insert(node_id, resource);
    }
    fn DocumentImageFrameChanged(&self, frame: Arc<image_resource::DocumentImageFrame>) {
        // LayoutObject::ImageChanged (layout_object.cc:4662-4674,
        // layout_image.cc:139-196) marks the observers' paint invalidation
        // synchronously; nothing is queued for a later lifecycle.
        let invalidation = self.ApplyPaintMutation(paint::PaintMutation::ImageChanged {
            image_id: frame.resource_id,
            revision: frame.revision,
            frame,
        });
        self.ApplyInvalidation(invalidation);
    }
    fn DidFailResource(&self, url: &str, error: &str) {
        self.client.borrow_mut().DidFailResource(url, error)
    }
}

mod validation_message;
pub use validation_message::{
    ValidationMessageRect, ValidationMessageUpdate, ValidationMessageVisibility,
};

mod begin_frame;
mod drag_image;
mod event_timing;
mod frame_owner_loading;
mod frame_selection_host;
mod layout_shift_input;
pub(crate) mod local_frame;
mod local_frame_event_handler;
mod local_frame_focus;
mod local_frame_history;
mod local_frame_input;
mod local_frame_intersection;
mod local_frame_navigation;
mod local_frame_scroll;
mod local_frame_window;
mod middle_click_autoscroll;
mod mouse_autoscroll;
mod native_drag;
mod native_event_handler_host;
pub use native_event_handler_host::EventHandlerChromeEffect;
mod navigation_api;
mod select_control_host;
pub use navigation_api::RestoreHistoryRequest;
mod opening;
mod page_scale;
mod pointer_geometry;
mod pointer_scroll_controls;
mod popup_tasks;
mod programmatic_scroll;
mod scripting;
mod scroll;
mod web_animations;
pub(crate) mod main_compositor;
pub use main_compositor::{ImplToMainQueue, MainFrameResult, MainToImplQueue};
pub(crate) mod synchronous_presenter;
pub(crate) mod compositor_input;
pub use compositor_input::{
    CanonicalFlingWheelInput, CompositorWheelResult, GestureCompositorInput,
    EmbedderCompositorConfig, GestureCompositorInputWithDispatchId, InputWidgetScale,
    NewCompositorServices, PageCompositorFrame,
    ImplInput, PresentationFeedbackDetails, WheelCompositorInput,
};
use frame_loader::{AdvanceLoader, RecordLoadFailure, RouteLoaderEffects};
use opening::PageLoaderHost;
use scripting::PageScripts;

/// Optional execution services. None disables scripting without constructing
/// a runtime, realm, Window bindings or DOM bindings.
pub struct ScriptEnvironment {
    pub runtime: Box<dyn JavaScriptRuntime>,
    pub xhr: Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>,
    pub user_agent: String,
}

/// Per-Page worker policy. Actor/event-loop placement belongs to the embedder.
#[allow(non_snake_case)]
#[derive(Clone)]
pub struct PageThreads {
    pub raster: bool,
    pub decode: bool,
    pub scriptCompile: bool,
    /// Background document work such as image decode.
    pub executor: std::sync::Arc<dyn executor::Executor>,
    /// Chromium's script-streaming worker-pool boundary. Script compilation
    /// must not queue behind image decode for the same document.
    pub script_compile_executor: std::sync::Arc<dyn executor::Executor>,
    /// Chromium's compositor sequence. It must remain runnable while raster
    /// workers are saturated so impl input and frame scheduling keep moving.
    pub compositor_executor: std::sync::Arc<dyn executor::Executor>,
    /// Chromium's raster worker pool, independent from the compositor sequence.
    pub raster_executor: std::sync::Arc<dyn executor::Executor>,
}
impl Default for PageThreads {
    fn default() -> Self {
        let executor = executor::inline();
        Self {
            raster: false,
            decode: false,
            scriptCompile: false,
            executor: executor.clone(),
            script_compile_executor: executor.clone(),
            compositor_executor: executor.clone(),
            raster_executor: executor,
        }
    }
}

// cpp: browser/browser.h:69-95
/// One persistent Page lifecycle, independent of whether scripts are enabled.
pub struct Page {
    previous_document_frame_sequence: u64,
    form_controller: Option<Rc<interaction::embedder::forms::PageFormController>>,
    threads: PageThreads,
    begin_frame: begin_frame::PageBeginFrame,
    state: Rc<PageState>,
    /// The main frame's FrameDocument and Interaction engine as of the
    /// Page's last completed commit (`DidInstallNewDocument`). The Page's
    /// `&self` reads that lend borrows to the host (`Document`,
    /// `GetLayoutEngine`, `LeaseLayoutDocument`, `MainThreadEventQueue`)
    /// borrow these: they change only through `&mut self`, so no borrow
    /// they lend outlives them. A commit runs inside a `&mut self` call and
    /// refreshes them before it returns, so they are the current owners
    /// whenever such a read can run; holding the replaced ones until then
    /// keeps them alive for the rest of that call.
    committed_main: Rc<FrameDocument>,
    committed_interaction_engine: Rc<interaction::InteractionEngine>,
    interaction: ::interaction::Interaction<'static>,
    loader_engine: LoaderEngine,
    resources: Rc<DocumentResourceFetcher>,
    scripts: Option<Box<PageScripts>>,
    script_client: Rc<RefCell<dyn ScriptLoadClient>>,
    frame: Option<PageFrame>,
    cursor_position: Option<Offset>,
    // Blink's MouseEventManager marks hover dirty after layout and resolves it
    // from the last native mouse position at the next BeginMainFrame.
    hover_state_dirty: bool,
    // ScrollableArea::OnScrollFinished marks hover dirty once per completed
    // gesture, after compositor scrolling has stopped moving content beneath
    // a stationary pointer.
    wheel_scroll_active: bool,
    // Impl-thread offsets are reflected to DOM immediately for CSSOM/events,
    // then folded into one main-thread property update when the gesture ends.
    // Native Page runtimes place the compositor on their impl executor. Direct
    // embedders keep the inline pipeline used by PaintInto.
    external_compositor: bool,
    processed_compositor_scroll_sequence: u64,
    /// ChromeClient screen-info input, supplied by the host independently of
    /// CSS/viewport size. Absence is an integration error, never a guessed size.
    // HitTestCache's point/DOM version proof, restricted to one clean committed
    // frame. No fragment Rc is retained; scroll/layout changes advance sequence.
    cursor_hit_test: Option<(
        u64,
        Option<Offset>,
        dom::Node,
        u64,
    )>,
    #[cfg(test)]
    cursor_hit_test_queries: usize,

    active: bool,
    active_state_published: bool,
    selection_revision: u64,
    document_selection: Option<DocumentSelection>,
    // The focused element FrameCaret last resolved its appearance against.
    // With `selection_revision`, it identifies a caret input change made by
    // an ordinary task, which must schedule the caret's visual update.
    caret_focused_node: Option<dom::Element>,
    editing_paint_dirty: bool,
    // ImageResourceObserver::ImageChanged can invalidate native display-item
    // clients without producing a DOM style impact. Keep that lifecycle proof
    // separate from resource-catalog publication and editing invalidation.
    document_image_environment_dirty: bool,
}
/// Read-only copied owner statistics. Requested capacities overlap across
/// shared owners and cannot be summed into process RSS.
#[derive(Clone, Debug)]
pub struct PageMemoryDiagnostics {
    pub loading: bool,
    pub dirty: bool,
    pub styles_resolved: bool,
    pub pending_scroll_updates: usize,
    pub frame_sequence: Option<u64>,
    pub recording_revision: Option<u64>,
    pub dom: dom::persistent_document::DOMMemoryDiagnostics,
    pub custom_properties: style::document_style_engine::CustomPropertyMemoryDiagnostics,
    pub javascript: Option<javascript::javascript_runtime::JavaScriptMemoryDiagnostics>,
    pub host: Option<webapi::dom_bindings::DOMHostMemoryDiagnostics>,
    pub resources: loader::fetch::ResourceMemoryDiagnostics,
    pub catalog_images: usize,
    pub unique_bitmap_capacity: usize,
}
impl Page {
    pub fn JavaScriptGarbageCollectionRequested(&self) -> bool {
        self.scripts
            .as_ref()
            .is_some_and(|scripts| scripts.GarbageCollectionRequested())
    }

    pub fn CollectJavaScriptGarbage(&mut self) {
        if let Some(scripts) = &mut self.scripts {
            scripts.CollectGarbage();
        }
    }

    /// Does not advance lifecycle, execute JS, load resources or collect heaps.
    pub fn MemoryDiagnostics(&self) -> PageMemoryDiagnostics {
        let (javascript, host) = self.scripts.as_ref().map_or((None, None), |scripts| {
            let (js, host) = scripts.MemoryDiagnostics();
            (js, Some(host))
        });
        let constraints = self.state.constraints.borrow();
        let mut seen = std::collections::HashSet::new();
        let unique_bitmap_capacity = constraints
            .images
            .iter()
            .filter_map(|image| {
                if let image_resource::PaintImageContent::Bitmap(pixels) = &image.content {
                    seen.insert(Arc::as_ptr(&pixels))
                        .then_some(pixels.capacity())
                } else {
                    None
                }
            })
            .sum();
        PageMemoryDiagnostics {
            loading: self.IsLoading(),
            dirty: self.state.dirty.get(),
            styles_resolved: self.state.main.Current().styles_resolved.get(),
            pending_scroll_updates: self.state.main.Current().document.PendingScrollUpdateCount(),
            frame_sequence: self.frame.as_ref().map(|f| f.sequence),
            recording_revision: self
                .CurrentPaintArtifact()
                .map(|artifact| artifact.recording_revision),
            dom: self
                .state
                .main.Current().document
                .borrow()
                .GetDocument()
                .MemoryDiagnostics(),
            custom_properties: self
                .state
                .main.Current().style
                .borrow()
                .Query()
                .CustomPropertyMemoryDiagnostics(),
            javascript,
            host,
            resources: self.resources.MemoryDiagnostics(),
            catalog_images: constraints.images.len(),
            unique_bitmap_capacity,
        }
    }
    pub(crate) fn HasBlockingWheelListener(&self) -> bool {
        self.scripts
            .as_ref()
            .is_some_and(|scripts| scripts.HasBlockingWheelListener())
            || self
                .state
                .FrameTree()
                .HasBlockingWheelListener()
    }

    /// Resolve cancelable wheel listener targets against the current immutable
    /// Fragment tree. A document/window target covers the viewport; element
    /// targets include painted descendants because wheel events bubble through
    /// their DOM ancestors.
    pub(crate) fn BlockingWheelEventRegions(&self) -> ::interaction::output::BlockingWheelEventRegions {
        let frame_sequence = self.frame.as_ref().map_or(0, |frame| frame.sequence);
        let (child_targets, child_pending) = self.state.FrameTree().BlockingWheelListenerTargets();
        let registry_dirty = child_pending || self.state.main.Current().blocking_wheel_registry_dirty.get();
        let artifact = self.CurrentPaintArtifact();
        let current_main = self.state.main.Current();
        let owner = current_main.document.borrow();
        self.state.interaction_engine.Current().Scrolling().BlockingWheelEventRegions(
            frame_sequence,
            self.scripts
                .as_ref()
                .map_or_else(Vec::new, |scripts| scripts.BlockingWheelListenerTargets()),
            child_targets,
            registry_dirty,
            owner.GetDocument(),
            artifact.as_deref().map(|artifact| &**artifact),
        )
    }

    pub(crate) fn ResourceFetcher(&self) -> Rc<ResourceFetcher> {
        self.loader_engine.Query().Resources()
    }

    /// EventHandler is created after the first prepared LayoutView, matching
    /// Blink's frame lifecycle. The resulting owner is retained for the Page
    /// domain and reused by every later wheel transaction.
    fn EnsureInteractionScrollOwners(&mut self) {
        let layout_viewport_identity = {
            let lease_main = self.state.main.Current();
            let _document_lease = LeaseLayoutDocument(&lease_main.document);
            let identity = self
                .state
                .main.Current().layout
                .borrow()
                .Query().LayoutViewportLogicalScrollArea()
                .expect("prepared local root owns a layout viewport ScrollableArea")
                .Identity();
            identity
        };
        if self
            .state
            .interaction_engine.Current()
            .Scrolling()
            .FrameScroll(self.state.MainFrameIdentity())
            .is_some_and(|owners| owners.LayoutViewportIdentity() == layout_viewport_identity)
        {
            return;
        }
        debug_assert!(self.state.main.Current().layout.borrow().Query().Output().is_some());
        let input = self.interaction.PageInputControllers();
        let autoscroll = {
            let mut slot = input.autoscroll_services.borrow_mut();
            slot.get_or_insert_with(|| {
                interaction::embedder::event_handler::PageMouseAutoscroll::new(
                    input.autoscroll_controller.clone(),
                    Rc::new(mouse_autoscroll::PageAutoscrollStop(Rc::downgrade(
                        &self.state,
                    ))),
                )
            })
            .clone()
        };
        // Page::GetAutoscrollController() for LayoutObject::WillBeDestroyed
        // (layout_object.cc:4086-4091) on this frame's LayoutObjects.
        self.state.main.Current().layout.borrow_mut().Apply(
            self.state.main.Current().document.borrow().GetDocument(),
            layout::mutation::LayoutMutation::Scroll(
                layout::mutation::ScrollMutation::SetAutoscrollController(autoscroll.clone()),
            ),
        );
        *self.state.mouse_autoscroll.borrow_mut() = Rc::downgrade(&autoscroll);
        local_frame_scroll::InteractionScrollOwner::Main(&self.state)
            .Assemble(&self.interaction);
    }
    /// Select whether ViewPainter records the main-frame base background.
    ///
    /// This is the embedding form of LocalFrameView::
    /// ShouldPaintBaseBackgroundColor/BaseBackgroundColor. Ordinary Pages keep
    /// the default opaque white root group. Browser-owned Views can disable it
    /// when their parent compositor supplies the exact backdrop.
    pub(crate) fn SetShouldPaintBaseBackgroundColor(&mut self, should_paint: bool) {
        if self
            .state
            .should_paint_base_background_color
            .replace(should_paint)
            == should_paint
        {
            return;
        }
        self.InvalidateBaseBackgroundColor();
    }
    /// Set LocalFrameView's embedder-provided base background color.
    pub(crate) fn SetBaseBackgroundColor(&mut self, color: Color) {
        if self.state.base_background_color.replace(color) == color {
            return;
        }
        self.InvalidateBaseBackgroundColor();
    }
    /// Set Settings::GetShouldClearDocumentBackground for ViewPainter.
    pub(crate) fn SetShouldClearDocumentBackground(&mut self, should_clear: bool) {
        if self
            .state
            .should_clear_document_background
            .replace(should_clear)
            == should_clear
        {
            return;
        }
        self.InvalidateBaseBackgroundColor();
    }
    fn InvalidateBaseBackgroundColor(&mut self) {
        // LocalFrameView::SetBaseBackgroundColor invalidates the complete
        // background and schedules a visual update. The root backdrop is a
        // display item, so this cannot be a resource-only retained update.
        self.state.main.Current().document.borrow_mut().InvalidatePaint();
        self.state.paint_resources_dirty.set(true);
        self.state.ScheduleVisualUpdate();
        self.state
            .InvalidatePreparedArtifact();
        self.RequestBeginFrameIfNeeded();
    }
    /// Install the one-shot token backing a CropTarget and schedule the full
    /// paint update required to publish its region-capture bounds.
    pub fn SetRegionCaptureCropId(&mut self, node_id: u64, crop_id: [u64; 2]) -> bool {
        let changed = self
            .state
            .main.Current().document
            .borrow_mut()
            .SetRegionCaptureCropId(node_id, crop_id);
        if changed {
            self.state.paint_resources_dirty.set(true);
            self.state.ScheduleVisualUpdate();
            self.state
                .InvalidatePreparedArtifact();
            self.RequestBeginFrameIfNeeded();
        }
        changed
    }
    /// Install one embedding-owned tracked-element descriptor. Feature keys
    /// are unique per element, matching Element::SetTrackedElementSubRect.
    pub fn SetTrackedElementSubRect(
        &mut self,
        node_id: u64,
        tracked: layout::values::TrackedElementSubRect,
    ) -> bool {
        let changed = self
            .state
            .main.Current().document
            .borrow_mut()
            .SetTrackedElementSubRect(node_id, tracked);
        if changed {
            self.state.paint_resources_dirty.set(true);
            self.state.ScheduleVisualUpdate();
            self.state
                .InvalidatePreparedArtifact();
            self.RequestBeginFrameIfNeeded();
        }
        changed
    }
    /// Remove one tracked-element feature and republish the fragment without
    /// its compositor metadata.
    pub fn ClearTrackedElementSubRect(&mut self, node_id: u64, feature: i32) -> bool {
        let changed = self
            .state
            .main.Current().document
            .borrow_mut()
            .ClearTrackedElementSubRect(node_id, feature);
        if changed {
            self.state.paint_resources_dirty.set(true);
            self.state.ScheduleVisualUpdate();
            self.state
                .InvalidatePreparedArtifact();
            self.RequestBeginFrameIfNeeded();
        }
        changed
    }
    /// Inject an embedding-owned platform font service. Discovery/opening run
    /// at the host boundary, never inside FontEngine or Layout computation.
    pub(crate) fn SetSystemFontProvider(&mut self, provider: Box<dyn font_engine::system::SystemFontProvider>) {
        self.state
            .system_fonts
            .borrow_mut()
            .SetProvider(provider, &mut self.state.constraints.borrow_mut());
        self.state.InvalidateLayoutOutput();
        // A different platform font catalog invalidates text measurement, not
        // the DOM-to-LayoutObject attachment tree.
        self.state.main.Current().document.borrow_mut().InvalidateLayoutGeometry();
        self.state.ScheduleVisualUpdate();
        self.RequestBeginFrameIfNeeded();
    }
    /// Called by the embedding after installed fonts or platform font settings
    /// change. Existing frames retain their immutable bytes; the next lifecycle
    /// re-resolves only the fonts actually requested by the document.
    pub fn SystemFontsChanged(&mut self) {
        self.state
            .system_fonts
            .borrow_mut()
            .EnvironmentChanged(&mut self.state.constraints.borrow_mut());
        self.state.InvalidateLayoutOutput();
        self.state.main.Current().document.borrow_mut().InvalidateLayoutGeometry();
        self.state.ScheduleVisualUpdate();
        self.RequestBeginFrameIfNeeded();
    }
    /// Recover from a compositor-side retained recording rejection by asking
    /// Paint for one new artifact. The active compositor tree remains valid
    /// until that replacement reaches raster.
    pub(crate) fn RecoverRetainedRaster(&mut self) {
        self.state.main.Current().document.borrow_mut().InvalidatePaint();
        self.state.ScheduleVisualUpdate();
        self.state
            .InvalidatePreparedArtifact();
        self.RequestBeginFrameIfNeeded();
    }
    pub(crate) fn SetPreferredColorScheme(&mut self, preference: PreferredColorScheme) {
        if let Some(scripts) = &self.scripts {
            scripts.SetPreferredColorScheme(preference);
        }
        if self.state.preferred_color_scheme.replace(preference) != preference {
            {
                let mut constraints = self.state.constraints.borrow_mut();
                constraints.preferred_color_scheme =
                    u8::from(preference == PreferredColorScheme::kDark);
                let invalidated = self
                    .state
                    .main.Current().layout
                    .borrow_mut()
                    .Resources()
                    .NotifyDocumentImageEnvironmentChanged(&constraints.images);
                self.document_image_environment_dirty |= invalidated != 0;
            }
            // Page::SetPreferredColorScheme -> LocalFrame::
            // MediaQueryAffectingValueChangedForLocalSubtree.
            self.state.MediaQueryAffectingValueChangedForLocalSubtree();
            self.state.InvalidateLayoutOutput();
            self.state.InvalidateStyle();
        }
    }
    pub(crate) fn SetForcedColors(&mut self, forced_colors: ForcedColors) {
        if let Some(scripts) = &self.scripts {
            scripts.SetForcedColors(forced_colors);
        }
        if self.state.forced_colors.replace(forced_colors) != forced_colors {
            // Page::ForcedColorsChanged / PlatformColorsChanged -> LocalFrame::
            // MediaQueryAffectingValueChangedForLocalSubtree.
            self.state.MediaQueryAffectingValueChangedForLocalSubtree();
            self.state.InvalidateLayoutOutput();
            self.state.InvalidateStyle();
        }
    }
    // cpp: browser/browser.cc:740-799
    /// Start navigation without waiting for headers, body or parser completion.
    /// The host event loop drives `RunTask`; later failures reach DidFail and
    /// that task's result. IsLoading includes pending document resources/scripts.
    pub fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.loader_engine.Apply(loader::LoaderMutation::EnableDiagnosticReadAhead { scripting: scripting }).expect("loader input cannot fail");
    }
    /// Document::SetFocusedElement / SetHoverElement / SetActiveElement.
    pub(crate) fn SetUserInteractionState(
        &mut self,
        mutation: dom::InteractionStateMutation,
    ) -> io::Result<()> {
        self.state.SetUserInteractionState(mutation);
        self.FinishInputTask()
    }
    /// A parsed sheet added to the document (Document.adoptedStyleSheets).
    pub fn AddParsedStyleSheet(
        &mut self,
        mutation: document_resources::CSSOMMutation,
    ) -> io::Result<()> {
        self.state.AddParsedStyleSheet(mutation);
        self.FinishInputTask()
    }
    /// ScrollableArea::SetScrollOffset for `mutation.target_node_id`.
    pub(crate) fn SetScrollOffset(&mut self, mutation: document::ScrollMutation) -> io::Result<()> {
        self.state.SetScrollOffset(mutation);
        self.FinishInputTask()
    }
    /// One animation-clock tick of the document's AnimationEngine.
    pub fn TickAnimations(&mut self, tick: animation::AnimationTick) -> io::Result<()> {
        self.state.TickAnimations(tick);
        self.FinishInputTask()
    }
    /// The end of an input task: custom-element reactions and the tasks it
    /// queued run, then the lifecycle updates if the input dirtied it.
    fn FinishInputTask(&mut self) -> io::Result<()> {
        if let Some(scripts) = &self.scripts {
            scripts.FinishInputTask();
        }
        self.UpdateFrameIfNeeded()
    }
    pub fn ResizeViewport(&mut self, width: f64, height: f64, device_scale: f64) -> io::Result<()> {
        if !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
            || !device_scale.is_finite()
            || device_scale <= 0.0
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid host viewport",
            ));
        }
        // Source: third_party/blink/renderer/core/frame/web_frame_widget_impl.cc
        // SetVisualProperties. Identical visual properties do not schedule a
        // style/layout lifecycle; the browser host may resend an acknowledged
        // child viewport while only a sibling or the root size changes.
        // Source: WebViewImpl::SetZoomFactorForDeviceScaleFactor and
        // WebFrameWidgetImpl::SetZoomInternal. Preserve the browser/CSS zoom
        // component while replacing the hardware DSF component.
        let (old_device_scale, old_layout_zoom) = {
            let constraints = self.state.constraints.borrow();
            (
                constraints.device_pixel_ratio,
                constraints.layout_zoom_factor,
            )
        };
        let page_zoom = old_layout_zoom / old_device_scale.max(f64::MIN_POSITIVE);
        let layout_zoom = device_scale * page_zoom;
        let unchanged = {
            let constraints = self.state.constraints.borrow();
            constraints.available_size.width.to_bits() == width.to_bits()
                && constraints.available_size.height.to_bits() == height.to_bits()
                && constraints.device_pixel_ratio.to_bits() == device_scale.to_bits()
                && constraints.layout_zoom_factor.to_bits() == layout_zoom.to_bits()
        };
        if unchanged {
            return Ok(());
        }
        let device_scale_changed = old_device_scale.to_bits() != device_scale.to_bits();
        let layout_zoom_changed = old_layout_zoom.to_bits() != layout_zoom.to_bits();
        if device_scale_changed || layout_zoom_changed {
            self.state.main.Current().document.borrow_mut().InvalidateLayoutGeometry();
        }
        {
            let mut constraints = self.state.constraints.borrow_mut();
            constraints.device_pixel_ratio = device_scale;
            constraints.layout_zoom_factor = layout_zoom;
        }
        if device_scale_changed || layout_zoom_changed {
            let constraints = self.state.constraints.borrow();
            let metric_scale = constraints.device_pixel_ratio
                / constraints.layout_zoom_factor.max(f64::MIN_POSITIVE);
            if let Some(engine) = &constraints.font_engine {
                engine.with_mut(|engine| {
                    engine
                        .Apply(font_engine::mutation::FontMutation::DeviceScaleFactorChanged(
                            metric_scale as f32,
                        ))
                        .expect("device scale factor mutation")
                });
            }
            drop(constraints);
            // ChromeClientImpl::WindowToViewportScalar follows the device
            // scale: LayoutTheme's menu-list metrics change with it
            // (layout_theme_default.cc:91-121). The device-pixel-ratio and
            // zoom media values reach StyleEngine through the layout-size
            // update below (MediaQueryAffectingValueChanged).
            self.state.NativeThemeChanged();
            self.state.InvalidateStyle();
        }
        if let Some(scripts) = &self.scripts {
            scripts.ResizeViewport(width, height, device_scale);
        }
        self.state.ResizeLayoutViewport(document::ViewportMutation {
            size: layout::values::Size { width, height },
        });
        self.FinishInputTask()
    }
    pub fn URL(&self) -> &str {
        self.loader_engine.Query().CurrentURL()
    }
    pub fn Document(&self) -> std::cell::Ref<'_, DOM> {
        self.CommittedMain().document.borrow()
    }
    /// The main frame's title as Document::DispatchDidReceiveTitle reports it
    /// to the browser: the canonical document title, shortened to
    /// mojom::blink::kMaxTitleChars.
    pub fn Title(&self) -> String {
        const kMaxTitleChars: usize = 4 * 1024;
        let title = self.state.main.Current().document.borrow().GetDocument().Title();
        title.chars().take(kMaxTitleChars).collect()
    }
    #[cfg(test)]
    pub(crate) fn WindowOwnersForTesting(
        &self,
    ) -> (
        Rc<DocumentEngine>,
        Rc<RefCell<WindowJavaScriptBindings>>,
        Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) {
        (
            self.state.main.Current().document.clone(),
            self.scripts
                .as_ref()
                .expect("scripted Window fixture")
                .InteractionEnvironment()
                .window,
            self.state.MainWindowPerformanceTiming(),
        )
    }
    /// Read-only access to resident native state for diagnostics.
    #[doc(hidden)]
    pub fn GetLayoutEngine(
        &self,
    ) -> std::cell::Ref<'_, layout::LayoutEngine> {
        self.CommittedMain().layout.borrow()
    }
    /// The Document lease a host read over [`Self::GetLayoutEngine`] holds
    /// so the LayoutObjects it reads resolve their nodes
    /// (LayoutObject::GetNode); see [`LeaseLayoutDocument`].
    pub fn LeaseLayoutDocument(&self) -> Option<layout::lifecycle::HeldDocumentLease<'_>> {
        LeaseLayoutDocument(&self.CommittedMain().document)
    }
    /// The main frame's FrameDocument the Page's `&self` reads borrow
    /// (`committed_main`).
    fn CommittedMain(&self) -> &FrameDocument {
        debug_assert!(self.state.main.Is(&self.committed_main));
        &self.committed_main
    }
    /// The Interaction engine the Page's `&self` reads borrow
    /// (`committed_interaction_engine`).
    pub(super) fn CommittedInteractionEngine(&self) -> &interaction::InteractionEngine {
        debug_assert!(self.state.interaction_engine.Is(&self.committed_interaction_engine));
        &self.committed_interaction_engine
    }
    /// Last semantic alert/visibility event, shared by native and headless hosts.
    pub(crate) fn ValidationMessageVisibility(&self) -> Option<ValidationMessageVisibility> {
        self.state.validation_message_visibility.borrow().clone()
    }
    /// Current browser-owned validation overlay state for headless diagnostics.
    pub(crate) fn ValidationMessage(&self) -> Option<ValidationMessageUpdate> {
        self.state
            .validation_message
            .borrow()
            .as_ref()
            .map(|visible| ValidationMessageUpdate::Show {
                control: visible.control,
                anchor: visible.anchor,
                message: visible.message.clone(),
            })
    }
    pub fn CurrentFrame(&self) -> Option<&PageFrame> {
        self.frame.as_ref()
    }

    /// LocalFrameView::GetPaintArtifact (local_frame_view.cc:4399-4406): the
    /// artifact of the committed frame, borrowed from PaintEngine's
    /// persistent PaintController data, its only document-side owner. None
    /// before the first frame commits or after a new document is installed.
    /// Do not hold the borrow across calls that run Paint.
    pub fn CurrentPaintArtifact(
        &self,
    ) -> Option<std::cell::Ref<'_, Arc<paint::artifact::PaintArtifact>>> {
        self.frame.as_ref()?;
        self.state.CurrentPaintArtifact()
    }

    /// Admit or prioritize image requests from current client geometry.
    /// ClientRects is evaluated after pending scroll offsets reach Layout, so
    /// this covers both programmatic and compositor-owned viewport scrolling
    /// without asking script to rediscover the same DOM state. CSS images are
    /// included with replaced images: a late mask/background in a long page
    /// must not remain behind earlier offscreen image transfers once its owner
    /// becomes visible.
    fn StartVisibleDeferredImages(&self) -> io::Result<usize> {
        // Source: third_party/blink/renderer/core/frame/settings.json5 and
        // LazyLoadImageObserver. Before load, Chromium uses a zero margin so
        // near-viewport images do not compete with render-blocking resources;
        // after load it expands to the effective-connection-type margin.
        // Rechrom does not expose an ECT estimate yet, so use kUnknown.
        const LAZY_IMAGE_LOADING_MARGIN_PX_UNKNOWN: f64 = 3000.0;
        let lazy_image_margin = if matches!(self.loader_engine.Query().Status(), LoaderStatus::Finished) {
            LAZY_IMAGE_LOADING_MARGIN_PX_UNKNOWN
        } else {
            0.0
        };
        let (viewport_width, viewport_height) = {
            let constraints = self.state.constraints.borrow();
            (
                constraints.available_size.width,
                constraints.available_size.height,
            )
        };
        if !self.resources.HasViewportImageWork() {
            return Ok(0);
        }
        let lazy_image_nodes = self
            .state
            .main.Current().lazy_image_nodes
            .borrow()
            .iter()
            .copied()
            .collect::<Vec<_>>();
        let (sources, visible_images) = {
            let current_main = self.state.main.Current();
            let owner = current_main.document.borrow();
            let document = owner.GetDocument();
            let _document_lease = layout::lifecycle::DocumentLease::new(document);
            let current_main = self.state.main.Current();
            let layout = current_main.layout.borrow();
            let Some(output) = layout.Query().Output() else {
                return Ok(0);
            };
            // ClientRects map through the LayoutView's PaintLayerScrollableArea,
            // which holds the page's current scroll offset (script and
            // impl-thread scrolls move it in place), so they are already in
            // the viewport's coordinate space.
            let viewport_origin = Offset::default();
            let mut sources = HashSet::new();
            let mut visible_images = Vec::new();
            let mut visibility = HashMap::new();
            let mut is_visible = |index: usize| {
                if !document.IsConnectedToDocument(index) {
                    return false;
                }
                // LayoutInline and generated-content owners may not publish a
                // standalone LayoutOutput node. Use the nearest flat-tree
                // ancestor which does own geometry; do not continue to a
                // visible body/root after finding an offscreen local owner.
                let mut geometry_owner = Some(index);
                loop {
                    let Some(owner) = geometry_owner else {
                        return false;
                    };
                    if let Some(visible) = visibility.get(&owner) {
                        return *visible;
                    }
                    if let Some(layout_node) = output.Node(document.Node(owner).Id()) {
                        let rects = layout_node.ClientRects();
                        let intersects = rects.iter().any(|rect| {
                            rect.width > 0.0
                                && rect.height > 0.0
                                && rect.x < viewport_origin.x + viewport_width + lazy_image_margin
                                && rect.y < viewport_origin.y + viewport_height + lazy_image_margin
                                && rect.x + rect.width > viewport_origin.x - lazy_image_margin
                                && rect.y + rect.height > viewport_origin.y - lazy_image_margin
                        });
                        visibility.insert(owner, intersects);
                        return intersects;
                    }
                    geometry_owner = document.FlatTreeParentElement(owner);
                }
            };
            // ComputedStyle already owns this sparse consumer index. Keep
            // source order and query geometry only for actual image owners.
            for (index, referenced) in document.ReferencedStyleImageConsumers() {
                if !is_visible(index) {
                    continue;
                }
                sources.extend(
                    referenced
                        .iter()
                        .filter(|source| !source.is_empty())
                        .cloned(),
                );
            }
            // HTMLImageLoader registers only lazy candidates with the source
            // observer. Resolve ids against the live arena so detach/adoption
            // cannot retain an obsolete geometry owner.
            for node_id in lazy_image_nodes {
                let Some(index) = document.FindNodeById(node_id) else {
                    continue;
                };
                if is_visible(index) {
                    visible_images.push(node_id);
                }
            }
            (sources, visible_images)
        };
        let (started, prioritized) = self.resources.StartVisibleImageSources(&sources)?;
        let (html_started, html_prioritized) =
            self.resources.StartVisibleHTMLImages(&visible_images);
        let (started, prioritized) = (started + html_started, prioritized + html_prioritized);
        if started != 0 || prioritized != 0 {
            browser_tracing::instant(
                "input",
                "VisibleLazyImageAdmission",
                &[
                    ("visible_sources", sources.len() as f64),
                    ("started", started as f64),
                    ("prioritized", prioritized as f64),
                ],
            );
        }
        Ok(started + prioritized)
    }
    #[cfg(test)]
    pub(crate) fn FullLayoutLifecycleCount(&self) -> usize {
        self.state.main.Current().full_layout_lifecycles.get()
    }

    // Explicit complete-source mutation/fixture callers retain their synchronous
    // resource-completion contract. Network navigation never enters this adapter.
    fn FinishSuppliedDocumentResources(&mut self) -> io::Result<()> {
        self.state.ResolveStyles();
        self.resources.QueueReferencedStyleSheets()?;
        self.resources.QueueReferencedImages()?;
        self.resources.PrepareFontFaces();
        self.state.EnsureLayoutOutput();
        self.resources.StartPendingFonts();
        let mut client = ResourceClient {
            state: self.state.clone(),
            scripts: self.scripts.as_deref_mut(),
        };
        self.resources.LoadPendingStyleSheets(&mut client);
        self.resources.LoadPendingImages(&mut client);
        self.resources.LoadPendingFonts(&mut client);
        self.state.ResolveStyles();
        Ok(())
    }

    // cpp: browser/browser.cc:1761-1771
    fn ResolveStylesAndLoadResources(&mut self, completion_allowance: usize) -> io::Result<()> {
        opening::ResolvePageStylesAndLoadResources(
            &self.state,
            &self.resources,
            &mut self.scripts,
            completion_allowance,
            true,
            false,
        )
        .map(|_| ())
    }
}
#[cfg(test)]
#[test]
fn cursor_hit_test_same_point_reuses_clean_frame_and_scroll_invalidates() {
    crate::test_thread::run(|| {
        struct NoNetwork;
        impl URLLoader for NoNetwork {
            fn Load(
                &mut self,
                _: &URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Err(io::Error::other("unexpected fixture network request"))
            }
        }
        let registry = crate::CreateLayoutRegistry();
        let mut page = Page::Create(
            Rc::new(RefCell::new(NoNetwork)),
            Rc::new(RefCell::new(
                image_decoders::skia_image_decoder::SkiaImageDecoder,
            )),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
            crate::CreateBrowserConstraints(320, 200),
            None,
            None,
        );
        *page.state.main.Current().document.borrow_mut() = html_parser::html_parser::ParseHTML(
            "<!doctype html><body style='margin:0'><div id=s style='width:100px;height:40px;overflow:hidden;cursor:crosshair'><div style='height:200px'>scrolling</div></div></body>",
        );
        page.loader_engine.Apply(loader::LoaderMutation::AdoptDocument).unwrap();
        page.cursor_position = Some(Offset { x: 10.0, y: 10.0 });
        page.UpdateFrameIfNeeded().unwrap();
        assert!(page.cursor_hit_test.is_some());
        let queries = page.cursor_hit_test_queries;
        page.UpdateCursor();
        assert_eq!(
            page.cursor_hit_test_queries, queries,
            "the lifecycle tail must reuse its clean hit"
        );
        let scroller = {
            let current_main = page.state.main.Current();
            let owner = current_main.document.borrow();
            let document = owner.GetDocument();
            (0..document.NodeCount())
                .find_map(|i| {
                    document
                        .Node(i)
                        .FindAttribute("id")
                        .filter(|attribute| attribute.value == "s")
                        .map(|_| document.Node(i).Id())
                })
                .unwrap()
        };
        let before = page.CurrentFrame().unwrap().sequence;
        page.state.SetScrollOffset(document::ScrollMutation {
            target_node_id: scroller,
            offset: Offset { x: 0.0, y: 20.0 },
            scroll_type:
                layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        });
        page.UpdateFrameIfNeeded().unwrap();
        assert!(page.CurrentFrame().unwrap().sequence > before);
        fn scroll_offset(fragment: PaintFragmentCursor<'_>, id: u64) -> Option<Offset> {
            if fragment.ViewNodeId() == id {
                return Some(fragment.paint.ScrollOffset());
            }
            fragment
                .Children()
                .find_map(|child| scroll_offset(child, id))
        }
        assert_eq!(
            scroll_offset(
                PaintFragmentCursor::FromHandle(&page.CurrentFrame().unwrap().fragments),
                scroller,
            ),
            Some(Offset { x: 0.0, y: 20.0 })
        );
        assert_eq!(
            page.cursor_hit_test_queries,
            queries + 1,
            "same point after real scroll needs a fresh hit"
        );
        page.UpdateCursor();
        assert_eq!(page.cursor_hit_test_queries, queries + 1);
        page.UpdateCursorFeedback(true);
        assert_eq!(
            page.cursor_hit_test_queries,
            queries + 2,
            "immediate mouse feedback remains forced"
        );
    });
}
// Font completion during a layout transaction cannot dispatch DOM listeners.
struct LayoutFontResourceClient<'a> {
    state: &'a PageState,
}
impl DocumentResourceFetcherClient for LayoutFontResourceClient<'_> {
    fn HasJavaScript(&self) -> bool {
        false
    }
    fn Host(&self) -> &dyn DocumentResourceHost {
        &*self.state
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        unreachable!("font completion cannot dispatch an image event");
    }
    fn DispatchStyleSheetEvent(&mut self, _: u64, _: String, _: bool) {
        unreachable!("font completion cannot dispatch a stylesheet event");
    }
}
struct ResourceClient<'a> {
    state: Rc<PageState>,
    scripts: Option<&'a mut PageScripts>,
}
impl DocumentResourceFetcherClient for ResourceClient<'_> {
    fn HasJavaScript(&self) -> bool {
        self.scripts.is_some()
    }
    fn Host(&self) -> &dyn DocumentResourceHost {
        &*self.state
    }
    fn DispatchImageEvent(&mut self, id: u64, loaded: bool) {
        self.scripts
            .as_deref_mut()
            .expect("image listeners require scripting")
            .DispatchImageEvent(id, loaded);
    }
    fn DispatchStyleSheetEvent(&mut self, id: u64, signature: String, loaded: bool) {
        self.scripts
            .as_deref_mut()
            .expect("stylesheet listeners require scripting")
            .DispatchStyleSheetEvent(id, signature, loaded);
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        self.state.HideValidationMessage();
        self.state.FrameTree().DetachChildren();
        PageState::ShutdownDocumentEngines(&self.state.main.Current());
        self.state
            .main.Current().document
            .borrow()
            .GetDocument()
            .SetLifecycleActive(false);
        self.state.main.Current().CancelImageEvents();
        self.state.main.Current().CancelStyleSheetEvents();
        self.state.main.Current().connected_resources.SetScriptPreparer(None);
    }
}
impl Drop for PageState {
    fn drop(&mut self) {
        // The main Window's DOM host holds this FrameDocument; the Document
        // leaves its Window with the PageState that owns it.
        self.main.Current().TakeWindow();
        // The impl half is destroyed before the main half (ProxyMain::Stop,
        // proxy_main.cc:916-946).
        if let Some(mut presenter) = self.synchronous_presenter.get_mut().take() {
            presenter.Shutdown();
        }
        self.ShutdownMainCompositor();
    }
}

// Mutation notification adapter. Image completion only registers a DOM task;
// it must not call listeners recursively inside the emitting host operation.
struct ScopedResourceClient<'a> {
    state: Rc<PageState>,
    runtime: &'a mut dyn JavaScriptHostRuntime,
}
impl DocumentResourceFetcherClient for ScopedResourceClient<'_> {
    fn HasJavaScript(&self) -> bool {
        true
    }
    fn Host(&self) -> &dyn DocumentResourceHost {
        &*self.state
    }
    fn DispatchImageEvent(&mut self, id: u64, _: bool) {
        self.state.main.Current().QueueImageEvent(id);
    }
    fn DispatchStyleSheetEvent(&mut self, id: u64, signature: String, loaded: bool) {
        self.state.main.Current().QueueStyleSheetEvent(id, signature, loaded);
    }
}

// cpp: browser/browser.cc:1859-1877
/// Real network navigation with the translated Rust runtime and Page services.
/// The returned Page owns its original DOM, runtime, resources and latest frame.
pub fn OpenUrl(
    url: &str,
    width: u32,
    height: u32,
    client: Rc<RefCell<dyn PageClient>>,
) -> io::Result<Page> {
    let options = loader::network::DefaultURLLoaderOptions::default();
    let loader = loader::network::DefaultURLLoader::new(options.clone())?;
    OpenUrlWithDefaultLoader(url, width, height, client, options, loader)
}

pub(crate) fn OpenUrlWithDefaultLoader(
    url: &str,
    width: u32,
    height: u32,
    client: Rc<RefCell<dyn PageClient>>,
    options: loader::network::DefaultURLLoaderOptions,
    loader: loader::network::DefaultURLLoader,
) -> io::Result<Page> {
    let loader = Rc::new(RefCell::new(loader));
    let xhr = loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(&options)?;
    let registry = crate::CreateLayoutRegistry();
    let mut page = Page::Create(
        loader,
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
        crate::CreateBrowserConstraints(width, height),
        Some(ScriptEnvironment {
            runtime: Box::new(
                javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime::new(),
            ),
            xhr: xhr,
            user_agent: options.user_agent,
        }),
        Some(client),
    );
    page.Open(url, 16384, 4096)?;
    while page.IsLoading() {
        page.RunFor(std::time::Duration::from_millis(1))?;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(page)
}

#[derive(Default)]
pub(crate) struct NullPageClient(pub PageChromeState);
impl WebViewClient for NullPageClient {
    fn DidEventHandlerChromeEffect(&mut self, effect: EventHandlerChromeEffect) {
        self.0.Apply(effect);
    }
}
impl WebLocalFrameClient for NullPageClient {}
impl Page {
    /// Plan and raster the current Page artifact into the host's borrowed target.
    pub fn PaintInto(
        &self,
        width: u32,
        height: u32,
        scale: f64,
        target: &mut [u32],
        format: PixelFormat,
        stride: usize,
    ) -> io::Result<RenderUpdate> {
        // The render path pushes the artifact to Layerize, which retains the
        // PaintController's Arc (local_frame_view.cc:3348-3351); release the
        // PaintEngine borrow before rendering.
        let artifact = self
            .CurrentPaintArtifact()
            .map(|artifact| Arc::clone(&artifact))
            .ok_or_else(|| io::Error::other("Page has no frame"))?;
        self.PaintArtifactInto(&artifact, width, height, scale, target, format, stride)
    }

    /// The host may append transient chrome content to this Page's recording.
    /// Both paths use the same Page-owned Compositor, Viz and Renderer instances,
    /// so retained identities stay coherent.
    pub fn PaintArtifactInto(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
        target: &mut [u32],
        format: PixelFormat,
        stride: usize,
    ) -> io::Result<RenderUpdate> {
        self.state
            .Render(artifact, width, height, scale, target, format, stride)
    }
}

mod resident_editing_positions;
