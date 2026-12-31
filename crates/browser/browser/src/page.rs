#![allow(non_snake_case)]
//! Persistent Page lifecycle. All frames and measurements consume the original
//! parser arena. Module loading and the remaining DOM host continuations are
//! tracked separately; this service is not evidence of complete browser parity.
//! Page connects DOM mutation notifications and the style/layout/paint lifecycle;
//! each engine owns its state and invalidation, like LocalFrameView lifecycle wiring.
pub(crate) mod canvas_2d;
use foundation::StableSort;
use paint::artifact::DocumentImageContainerRecords as _;
use dom::DOMLayoutMutations as _;
pub(crate) mod lifecycle;
mod frame_document;
pub use document_engines::{DocumentEngines, PageLayout, PageStyle};
mod frame_api;
mod chrome_client;
mod image_downloader;
pub use image_downloader::{IconURL, ImageDownload};
mod file_chooser;
pub use file_chooser::SetFileInputFilesOutcome;
mod color_chooser;
mod anchor_navigation;
mod frame_dom_host;
#[cfg(feature = "inspector")]
pub mod inspector;
pub use frame_dom_host::InitializeLocalStorage;
/// The tab's session storage namespace (SessionStorageNamespaceImpl).
pub use webapi::dom_storage::SessionStorageNamespace;
mod code_cache_host;
pub use code_cache_host::{GeneratedCodeCache, InitializeCodeCache};
mod frame_events;
mod frame_resources;
pub(crate) use frame_document::{FrameDocument, LocalDOMWindow};
mod document_images;
mod tasks;
mod loading;
mod construction;
mod config;
mod interaction_module;
pub use interaction_module::InteractionModule;
pub use widget::{
    CompositorHost, FrameTarget, MainCompositor, ICompositorEngine, SnapshotCompositor, SnapshotFrame,
    SnapshotFrameBuilder, WebFrameWidget,
};
use lifecycle::rendering;
pub use rendering::PagePaint;
mod page_rendering;
pub use page_rendering::{default_page_paint, BrowserLoader, PageLoader, PageRendering};
pub use lifecycle::assembly::parse_html;
pub(crate) use local_frame_window::WindowBindings;
/// A script runtime or agent travels with the Window operations selected by
/// its caller. A scriptless Page never registers those operations.
pub(crate) type Scripted<T> = (T, &'static WindowBindings);
pub use config::{PageConfig, PagePreferences, ScriptConfig};
mod routing;
mod input;
mod host;
pub use host::{PageHostInput, ViewportInsets};
use viz_common::ResourceId;
use compositor_tree::geometry::{
    PointF as CompositorPointF,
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
    values::{DocumentSelection, Offset, Color},
    result::{FragmentKind, PaintResources},
};
pub use loader::LoaderStatus;
use script_runner::script_scheduler::ScriptLoadClient;
pub use paint::artifact::{CaretGeometry, PaintArtifact, PaintRect as CaretRect};
use crate::IRasterEngine;
use renderer::RenderUpdate;
pub use renderer_skia::PixelFormat;
use loader::fetch::IResourceFetchEngine;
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

struct PageCompositorExecutor {
    executor: Arc<dyn executor::Executor>,
    clock: PageCompositorClockMapping,
    sequence: std::thread::ThreadId,
    /// Delayed tasks of an inline sequence (a Page without compositor
    /// threads), with their due time. A delayed post never blocks the poster
    /// (base::TaskRunner::PostDelayedTask); the task runs on the first
    /// sequence turn at or after its due time (`RunDueDelayedTasks`).
    delayed: Option<std::sync::Mutex<Vec<(std::time::Instant, Box<dyn FnOnce() + Send>)>>>,
}
impl PageCompositorExecutor {
    fn new(executor: Arc<dyn executor::Executor>) -> Self {
        let delayed = executor.is_inline().then(Default::default);
        Self {
            executor,
            clock: PageCompositorClockMapping::Monotonic(),
            sequence: std::thread::current().id(),
            delayed,
        }
    }

    /// base::TimeTicks::Now() in this Page's compositor clock domain.
    fn Now(&self) -> CompositorTimeTicks {
        self.TimeTicks(std::time::Instant::now())
    }

    /// Posts `task` to the sequence this executor runs.
    fn Execute(&self, task: Box<dyn FnOnce() + Send>) {
        self.RunDueDelayedTasks();
        let _ = self.executor.execute(task);
    }

    /// Posts `task` to run on this sequence after `delay`.
    fn PostDelayed(&self, delay: std::time::Duration, task: Box<dyn FnOnce() + Send>) {
        // A synchronous (inline) impl sequence stands in for the compositor
        // thread within one frame: work due before the next vsync (the
        // BeginFrame deadline, raster completion checks) runs in this turn,
        // as the threaded impl thread would run it before the frame ends.
        // Longer delays (ResourcePool's 5 s expiration eviction) never block
        // the poster; they wait for a later sequence turn.
        const FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_micros(16_667);
        match &self.delayed {
            Some(_) if delay <= FRAME_INTERVAL => {
                let _ = self.executor.execute_after(delay, task);
            }
            Some(delayed) => delayed
                .lock()
                .unwrap()
                .push((std::time::Instant::now() + delay, task)),
            None => {
                let _ = self.executor.execute_after(delay, task);
            }
        }
    }

    /// One turn of an inline sequence: runs, in due order, the delayed tasks
    /// whose time has come. Tasks they post wait for the next turn.
    fn RunDueDelayedTasks(&self) {
        let Some(delayed) = &self.delayed else {
            return;
        };
        let now = std::time::Instant::now();
        let mut due = {
            let mut pending = delayed.lock().unwrap();
            let (due, waiting): (Vec<_>, Vec<_>) =
                std::mem::take(&mut *pending).into_iter().partition(|(at, _)| *at <= now);
            *pending = waiting;
            due
        };
        due.stable_sort_by_key(|(at, _)| *at);
        for (_, task) in due {
            let _ = self.executor.execute(task);
        }
    }

    fn TimeTicks(&self, instant: std::time::Instant) -> CompositorTimeTicks {
        self.clock.TimeTicks(instant)
    }
}
impl interaction::input_events::HostInputClock for PageCompositorExecutor {
    fn TimeForInstant(
        &self,
        instant: std::time::Instant,
    ) -> interaction::events::TimeTicks {
        self.clock.InputTime(instant)
    }
}
impl interaction::events::EventClock for PageCompositorClockMapping {
    fn Now(&self) -> interaction::events::TimeTicks {
        self.InputTime(std::time::Instant::now())
    }
}
#[derive(Clone, Copy, Debug)]
pub struct PageCompositorClockMapping {
    origin: std::time::Instant,
}
impl PageCompositorClockMapping {
    // base/time/time_apple.mm:82-87,166-188. Chromium samples a single
    // monotonic clock for input, BeginFrames and presentation. Gestures cross
    // the document/impl boundary as raw TimeTicks, so the epoch must be
    // independent of when either executor starts.
    fn Monotonic() -> Self {
        Self { origin: CompositorTimeTicks::MonotonicOrigin() }
    }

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
        ticks.ToInstant(self.origin)
    }

    pub fn TimeTicks(self, instant: std::time::Instant) -> CompositorTimeTicks {
        let value = if instant >= self.origin {
            CompositorTimeTicks::ORIGIN_OFFSET_US.saturating_add(
                instant
                    .duration_since(self.origin)
                    .as_micros()
                    .min(i64::MAX as u128) as i64,
            )
        } else {
            CompositorTimeTicks::ORIGIN_OFFSET_US.saturating_sub(
                self.origin
                    .duration_since(instant)
                    .as_micros()
                    .min(i64::MAX as u128) as i64,
            )
        };
        CompositorTimeTicks::FromMicroseconds(value.max(1))
    }
}
pub use platform::host::output::{
    PresentationOutcome as PagePresentationOutcome,
    PresentationUnavailableReason as PagePresentationUnavailableReason,
};
#[derive(Clone, Copy, Debug)]
pub struct PageFramePresentationFeedback {
    pub surface_id: u64,
    pub viz_submission: u64,
    pub frame_token: u32,
    pub frame_id: BeginFrameId,
    pub outcome: PagePresentationOutcome,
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
    /// DidHandleInputEventSentToMain of a blocking touch;
    /// the compositor thread runs the browser's DispatchEventCallback
    /// (CallCallback, widget_input_handler_manager.cc:1209-1218).
    TouchEventAck(interaction::input_events::TouchDisposition),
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
            let _ = runner.PostTask(CompositorThreadTask::TouchEventAck(disposition));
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
/// FileChooser::OpenFileChooser's mojom request (file_chooser.cc:76-93,
/// blink.mojom.FileChooser.OpenFileChooser) as the browser's FileChooserImpl
/// receives it and hands to WebContentsDelegate::RunFileChooser: the
/// ChromeClient's queued chooser `request_id`, the file input's frame,
/// Document and node, and the params. Completion returns through
/// `Page::FileChooserCompleted` with the same `request_id`.
#[derive(Clone, Debug)]
pub struct RunFileChooserRequest {
    pub request_id: u64,
    pub frame: u64,
    pub document_identity: u128,
    pub input: u64,
    pub params: interaction::embedder::file_chooser::FileChooserParams,
}
/// FileChooser::DidChooseFiles's reply (file_chooser.cc:113-124): the
/// chosen files, or None when the user dismissed the dialog.
#[derive(Clone, Debug)]
pub struct FileChooserCompletion {
    pub request_id: u64,
    pub result: Option<interaction::embedder::file_chooser::FileChooserResult>,
}
/// ColorChooserFactory::OpenColorChooser's mojom request (color_chooser.mojom:
/// 18-21; ColorChooserUIController::OpenColorChooser, color_chooser_ui_
/// controller.cc:92-105) as WebContentsImpl::OpenColorChooser receives it
/// and hands to WebContentsDelegate::OpenColorChooser (web_contents_impl.cc:
/// 9061-9086): the ChromeClient's open chooser `chooser_id`, the color
/// input's frame, Document and node, its current color (an opaque SkColor,
/// 0xAARRGGBB) and its datalist suggestions. The chooser's replies return
/// through `Page::ColorChooserReplied` with the same `chooser_id`.
#[derive(Clone, Debug)]
pub struct RunColorChooserRequest {
    pub chooser_id: u64,
    pub frame: u64,
    /// `frame` is the Page's main frame (IdentifiersFactory::FrameId of
    /// the root).
    pub is_main_frame: bool,
    pub document_identity: u128,
    pub input: u64,
    pub color: u32,
    pub suggestions: Vec<interaction::embedder::color_chooser::ColorSuggestion>,
}
/// One reply of the browser's color chooser `chooser_id`: the
/// ColorChooserClient::DidChooseColor message (WebContentsImpl::
/// DidChooseColorInColorChooser, web_contents_impl.cc:7557-7564), or the
/// end of the chooser (WebContentsImpl::DidEndColorChooser, cc:7566-7569,
/// whose holder reset disconnects the client: ColorChooserUIController::
/// EndChooser).
#[derive(Clone, Copy, Debug)]
pub struct ColorChooserCompletion {
    pub chooser_id: u64,
    pub reply: interaction::embedder::color_chooser::ColorChooserReply,
}
/// probe::FileChooserOpened's arguments (file_input_type.cc:200-201) as the
/// Page's DevTools agent receives them (InspectorPageAgent::
/// FileChooserOpened, inspector_page_agent.cc:1902-1916).
#[derive(Clone, Copy, Debug)]
pub struct FileChooserOpenedProbe {
    pub frame: u64,
    /// `frame` is the Page's main frame (IdentifiersFactory::FrameId of
    /// the root).
    pub is_main_frame: bool,
    pub document_identity: u128,
    pub input: u64,
    pub multiple: bool,
}
/// One Page.addScriptToEvaluateOnNewDocument script as the Page runs it
/// (InspectorPageAgent's scripts_to_evaluate_on_load_ and
/// worlds_to_evaluate_on_load_ entries).
#[derive(Clone, Debug, Default)]
pub struct ScriptToEvaluateOnNewDocument {
    pub identifier: String,
    pub source: String,
    /// Empty for the main world. Rechrom has no isolated worlds
    /// (DOMWrapperWorld::EnsureIsolatedWorld): a named world's script runs
    /// in the main world.
    pub world_name: String,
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
    /// One-way shutdown signal for the Page's script agent. Hiding a Page
    /// or suspending its frames must not set this flag.
    fn ScriptTerminationSignal(&self) -> Option<Arc<std::sync::atomic::AtomicBool>> { None }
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
    /// probe::FileChooserOpened → InspectorPageAgent::FileChooserOpened
    /// (inspector_page_agent.cc:1902-1916): the embedder's DevTools agent
    /// reports Page.fileChooserOpened and intercepts the dialog while
    /// Page.setInterceptFileChooserDialog is enabled.
    fn FileChooserOpened(
        &self,
        _probe: FileChooserOpenedProbe,
    ) -> interaction::embedder::file_chooser::FileChooserProbe {
        Default::default()
    }
    /// probe::DidClearDocumentOfWindowObject → InspectorPageAgent::
    /// DidClearDocumentOfWindowObject (inspector_page_agent.cc): the
    /// scripts the embedder's DevTools agent stored with
    /// Page.addScriptToEvaluateOnNewDocument, in identifier order, for the
    /// committed Document of `frame` (`is_main_frame` for the Page's main
    /// frame). The Page runs them in the new Window before any page script.
    fn ScriptsToEvaluateOnNewDocument(
        &self,
        _frame: u64,
        _is_main_frame: bool,
    ) -> Vec<ScriptToEvaluateOnNewDocument> {
        Vec::new()
    }
    /// FileChooser::OpenFileChooser (file_chooser.cc:76-93) → the browser's
    /// FileChooserImpl::OpenFileChooser → WebContentsDelegate::
    /// RunFileChooser: the host shows its file dialog off the document
    /// sequence and replies with `Page::FileChooserCompleted`. False when the
    /// host has no dialog (the chooser is then dropped as Blink drops a
    /// chooser whose frame is gone).
    fn RunFileChooser(&self, _request: RunFileChooserRequest) -> bool {
        false
    }
    /// ColorChooserFactory::OpenColorChooser → WebContentsImpl::
    /// OpenColorChooser → WebContentsDelegate::OpenColorChooser
    /// (web_contents_impl.cc:9061-9086): the host shows its color chooser
    /// off the document sequence and reports each picked color and the
    /// chooser's end with `Page::ColorChooserReplied`. False when the
    /// host opened no chooser (the delegate returned null; the input keeps
    /// no ColorChooser).
    fn RunColorChooser(&self, _request: RunColorChooserRequest) -> bool {
        false
    }

    /// WebViewImpl::TakeFocus (web_view_impl.cc:3275-3283): sequential focus
    /// navigation left the Page (`reverse` for Shift+Tab) and the browser
    /// (LocalMainFrameHost::TakeFocus, WebContentsDelegate::TakeFocus) may
    /// move focus to its own UI. The Page has already cleared its focused
    /// element; a host without focusable UI leaves focus there.
    fn TakeFocus(&self, _reverse: bool) {}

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
    /// Embedding extension for the top obscured inset (WebKit FixedContainerEdges).
    fn DidChangeTopFixedColor(&mut self, _color: Option<foundation::Color>) {}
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
    /// WebViewImpl::OpenPagePopup for the InternalPopupMenu ChromeClient::
    /// OpenPopupMenu created (chrome_client_impl.cc:1018-1033): the browser
    /// shows a popup Page built from `request` and reports its close through
    /// `Page::PopupMenuDidClose`. False when the embedding shows no popup
    /// (MenuListSelectType::ShowPopup then clears its visible state).
    fn OpenPopupMenu(&mut self, _request: &interaction::embedder::popup::PopupMenuRequest) -> bool {
        false
    }
    /// WebViewImpl::ClosePagePopup / CancelPagePopup: the content Page closed
    /// the popup of `document`'s select `select`.
    fn ClosePopupMenu(&mut self, _document: u128, _select: u64) {}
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
/// one frame. The host supplies the main frame's; each child frame's
/// LocalFrameClientImpl binds a SubframeWebClient, which forwards to it
/// (page/local_frame_client.rs).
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
    /// The browser's PermissionService answer for the async Clipboard API
    /// (ClipboardPromise::ValidatePreconditions after content settings, for
    /// the frame's `origin`): clipboard-read, or clipboard-write
    /// (CLIPBOARD_SANITIZED_WRITE) with the descriptor's has_user_gesture.
    /// Without an embedder answer Chrome's ClipboardPermissionContext grants a
    /// sanitized write made with a user gesture and has no prompt to grant
    /// anything else.
    fn ClipboardPermissionGranted(&self, _origin: &str, write: bool, has_user_gesture: bool) -> bool {
        write && has_user_gesture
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
    fn DidCommitSameDocument(&mut self, url: &str) { self.DidCommit(url); }
    #[cfg(feature = "inspector")]
    fn DidInstallFrame(&mut self, _id: u64, _parent: Option<u64>, _url: &str, _name: &[u16], _mime: String, _navigation: Option<std::time::Instant>) {}
    #[cfg(feature = "inspector")]
    fn DidRemoveFrame(&mut self, _id: u64) {}
    #[cfg(feature = "inspector")]
    fn DidDOMContentLoaded(&mut self) {}
    fn DocumentGeneration(&self) -> Option<u64> { None }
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
    /// (WebLocalFrameClient::DidAddMessageToConsole): a network-source error
    /// console message (frame_console.cc:102-155), not a page failure.
    fn DidFailResource(&mut self, _url: &str, _message: &str) {}
    /// Optional document probes. The default host has no inspection state.
    #[cfg(feature = "inspector")]
    fn DidChangeDOM(&self, _document: &dom::Document, _mutation: &dom::dom_mutation::DOMMutation) {}
    fn ResourceObserver(&self) -> Option<Rc<dyn crate::browser_context::ResourceObserver>> { None }
    /// Optional console delegate installed when the document agent is created.
    fn ConsoleSink(&self) -> Option<javascript::javascript_runtime::ConsoleSink> { None }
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

#[cfg(test)]
mod form_history_tests;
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

struct PagePaintLifecycle(Rc<dom::document_lifecycle::DocumentLifecycle>);
/// Lease `document` to Layout for a synchronous read outside the Layout and
/// Paint doors (hit testing, geometry, scroll and selection queries over
/// `LayoutEngine::Query` / `GetLayoutResult`), so LayoutObject::GetNode
/// reads the live node as Blink's LayoutObject::GetNode does on the
/// document's sequence. None while a caller up the stack is changing the DOM.
/// Keep the returned lease for the read only: the DOM stays borrowed.
pub(crate) fn LeaseLayoutDocument(
    document: &Rc<dyn document::engine::IDocumentEngine>,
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
    /// The Page's plugin registry (WebPluginContainer lookups).
    plugins: crate::plugin_registry::PagePluginRegistry,
    /// The platform cursor size (WebFrameWidgetImpl cursor metrics).
    system_cursor_size_dip: Cell<Option<interaction::output::SizeF>>,
    /// Page::MainFrame and its descendants. Every frame, the main frame
    /// included, holds its own FrameLoader, LocalFrameClient, Document and
    /// Window.
    local_frames: Rc<local_frame::FrameTree>,
    /// The Agent every Window of the Page runs in (WindowAgent with the
    /// Agent's ScriptController); None for a scriptless Page.
    window_agent: Option<Scripted<Rc<script_runner::window_agent::WindowAgent>>>,
    /// The Page's CodeCacheHost over the process's script code cache,
    /// partitioned by the main frame's site; None for a scriptless Page.
    code_cache_host: Option<Arc<code_cache_host::PageCodeCacheHost>>,
    // The Page's compositor clock and task runners (cc's injected executors).
    compositor_executor: Arc<PageCompositorExecutor>,
    compositor_raster_executor: Arc<PageCompositorExecutor>,
    /// The local root's WebFrameWidget (WebFrameWidgetImpl / WidgetBase) and
    /// its LayerTreeView.
    widget: widget::WebFrameWidget,
    /// Page::GetVisualViewport.
    visual_viewport: visual_viewport::VisualViewport,
    /// The Page's FrameEnvironment (ChromeClient ScreenInfo, Settings and the
    /// outermost Document's FontCache), one `Arc` every frame's Layout holds
    /// (`PageState::SetFrameEnvironment`).
    frame_environment: RefCell<Arc<layout::values::FrameEnvironment>>,
    platform_fonts: font_engine::description::FontFaceCatalog,
    font_data_factory: Option<Arc<font_engine::embedder::FontDataFactory>>,
    font_settings: font_engine::system::SystemFontSettings,
    font_render: raster::FontRenderSettings,
    media: platform::MediaServices,
    /// The Page's ChromeClient (chrome_client.h, `Page::GetChromeClient`).
    view_client: Rc<RefCell<dyn WebViewClient>>,
    should_paint_base_background_color: Rc<Cell<bool>>,
    base_background_color: Rc<Cell<Color>>,
    should_clear_document_background: Rc<Cell<bool>>,
    dom_allocator: crate::MemoryAllocator,
    frame_attachment: Box<dyn loader::IFrameAttachmentEngine>,
    layout_allocator: crate::MemoryAllocator,
    paint: Option<Rc<dyn PagePaint>>,
    event_timing_widget: Rc<event_timing::PageEventTimingWidget, crate::MemoryAllocator>,
    page_visible: Cell<bool>,
    performance_visibility_changed_at: Cell<Option<std::time::Instant>>,
    has_begin_frame_source: Rc<Cell<bool>>,
    begin_frame_source: RefCell<Option<Arc<dyn foundation::begin_frame::BeginFrameSource>>>,
    /// Page::GetSettings and WebViewImpl's renderer preferences.
    settings: PageSettings,
    /// The Page's one interaction engine; frames attach as their documents
    /// install (crates/interaction/README.md, step B2) and detach as they
    /// leave. It lives for the Page, as Blink's Page-level FocusController,
    /// DragController, AutoscrollController and ChromeClient do; the main
    /// frame's current Document is `FrameTree().main_frame`'s
    /// (`LocalFrame::CurrentDocument`).
    interaction: Option<Box<InteractionModule>>,
    /// The root LocalFrameView's PaintController and PaintArtifactCompositor
    /// inputs; a main-frame commit starts a new one.
    link_highlight: std::cell::Cell<Option<lifecycle::link_highlight::LinkHighlight>>,
    /// The Page's platform font service (FontCache's platform half), lent to
    /// a Document's FontEngine when its recorded system-font misses are
    /// completed (FontEngine::CompleteSystemQueries).
    system_fonts: RefCell<Box<dyn font_engine::system::SystemFontProvider>>,
    /// An owner reported a Paint-visible change that left no Document
    /// impact (a resource's content, a canvas frame, a paint-only
    /// invalidation): the next update runs Paint rather than returning
    /// early with every frame at kPaintClean (Blink runs PrePaint and
    /// Paint at every BeginMainFrame; this is their dirty bit for that
    /// early return).
    paint_resources_dirty: Cell<bool>,
    /// LayerTreeHost::SetNeedsAnimate for the next BeginFrame.
    animation_begin_frame_requested: Cell<bool>,
    /// Page::GetChromeClient: the Page's one ChromeClientImpl, which every
    /// frame's Interaction reaches.
    chrome_client: Rc<chrome_client::ChromeClientImpl>,
}
/// The Page's settings (Page::GetSettings, core/frame/settings.h) and the
/// renderer preferences WebViewImpl applies to them: the Page-wide media
/// preferences every frame's StyleEngine reads (Settings::
/// GetPreferredColorScheme, WebThemeEngine forced colors) and the editing
/// behavior and UI locale (Settings::GetEditingBehaviorType,
/// Platform::DefaultLocale). A navigation keeps them.
pub(super) struct PageSettings {
    pub(super) input: platform::InputPreferences,
    pub(super) compositor: platform::CompositorPreferences,
    pub(super) preferred_color_scheme: Cell<PreferredColorScheme>,
    pub(super) forced_colors: Cell<ForcedColors>,
    pub(super) collation: Option<std::sync::Arc<dyn icu::intl::CollationProvider>>,
    pub(super) word_break: std::sync::Arc<dyn icu::intl::WordBreakProvider>,
    pub(super) interaction_text_settings:
        RefCell<Option<interaction::embedder::hit_test::InteractionTextSettings>>,
    /// The platform Locale's date/time format data (Locale::DefaultLocale),
    /// which every frame's DateTimeEdit owner lays its fields out with.
    pub(super) temporal_input_locale:
        RefCell<Option<Rc<interaction::embedder::forms::TemporalInputLocaleData>>>,
    /// Settings::GetScrollAnimatorEnabled (settings.json5
    /// scrollAnimatorEnabled, initial true), which
    /// PaintLayerScrollableArea::ScrollAnimatorEnabled reads
    /// (paint_layer_scrollable_area.cc:751-757).
    pub(super) scroll_animator_enabled: Cell<bool>,
    pub(super) main_frame_clips_content: Cell<bool>,
    /// Settings::GetPrimaryPointerType / GetAvailablePointerTypes /
    /// GetPrimaryHoverType / GetAvailableHoverTypes / GetMaxTouchPoints,
    /// which WebViewImpl::ApplyWebPreferences copies from the host's
    /// WebPreferences (SlowWebPreferenceCache, slow_web_preference_cache.cc:
    /// 179-186). MediaValues and NavigatorEvents::maxTouchPoints read them.
    pub(super) pointer_device: Cell<style::media_queries::web_preferences::PointerDeviceSettings>,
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
            let size = candidate.DependentBoxSize(
                animation::compositor_animations::CompositorTargetProperty::Transform,
                binding.reference_box,
            )?;
            for (offset, value) in keyframes.Resolve(size) {
                curve.AddKeyframe(
                    scroll_animation::TimeDelta::Microseconds(
                        (candidate.timing.duration.max(0.0) * offset * 1_000_000.0) as i64,
                    ),
                    value,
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

impl PageState {
    /// ChromeClient::GetScreenInfo and the preferred color scheme, as cursor
    /// selection reads them. None until the native widget installs its
    /// cursor metrics.
    fn CursorScreenInfo(&self) -> Option<interaction::embedder::hit_test::CursorScreenInfo> {
        Some(interaction::embedder::hit_test::CursorScreenInfo {
            host_metrics: interaction::embedder::hit_test::ResidentCursorHostMetrics {
                device_scale_factor: self.FrameEnvironment().device_pixel_ratio as f32,
                system_cursor_size_dip: self.system_cursor_size_dip.get()?,
            },
            preferred_color_scheme: match self.settings.preferred_color_scheme.get() {
                PreferredColorScheme::kDark => {
                    interaction::output::ColorScheme::kDark
                }
                PreferredColorScheme::kLight => {
                    interaction::output::ColorScheme::kLight
                }
            },
        })
    }
    /// The main frame's Interaction, held by its current FrameDocument as
    /// every frame's is.
    fn RootInteraction(&self) -> Option<interaction::Interaction<'static>> {
        let tree = self.FrameTree();
        tree.FocusInteraction(tree.root)
    }
    /// The main frame's LocalDOMWindow WindowPerformance clock. The main
    /// LocalFrame holds it as each child LocalFrame holds its own; a reused
    /// Window keeps it across the Documents it serves.
    fn MainWindowPerformanceTiming(&self) -> Rc<webapi::realm_global::WindowPerformanceTiming> {
        self.FrameTree().main_frame.window_performance_timing.borrow().clone()
    }
    /// FocusController::IsActive (focus_controller.h:121), the Page's
    /// activation as the host last applied it. Until the host applies one
    /// (`Page::SetActive`), a standalone Page counts as active.
    pub(super) fn IsPageActive(&self) -> bool {
        self.InteractionEngine().is_some_and(|engine| {
            !self.widget.FocusPublished() || engine.Query().IsActive()
        })
    }
    /// FocusController::IsFocused (focus_controller.h:125), the Page's focus
    /// as the host last applied it. Until the host applies one, a standalone
    /// Page counts as focused, so it paints its caret.
    pub(super) fn IsPageFocused(&self) -> bool {
        self.InteractionEngine().is_some_and(|engine| {
            !self.widget.FocusPublished() || engine.Query().IsFocused()
        })
    }
    /// The Page compositor clock (the injected executor's TimeTicks domain).
    pub(super) fn CompositorClock(&self) -> PageCompositorClockMapping {
        self.compositor_executor.clock
    }
    fn InteractionEventClock(
        &self,
    ) -> Rc<dyn interaction::events::EventClock> {
        Rc::new(self.CompositorClock())
    }

    /// The local root's DocumentLifecycle (Page::MainFrame()->GetDocument()->
    /// Lifecycle()): the root LocalFrameView's lifecycle state.
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        let main = self.MainFrame().CurrentDocument().expect("the main frame has a current Document");
        let lifecycle = main.engines.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle
    }
    /// LayoutImage::Paint owns the observation point while UseCounter remains
    /// document state. Paint publishes the exact LayoutImage resource ids it
    /// visited; Page joins that immutable fact with the live resource-client
    /// relation after a successful paint commit.
    ///
    /// cpp: core/layout/layout_image.cc:302-314
    fn CountPaintUseCounters(&self, artifact: &paint::artifact::PaintArtifact) {
        // The local root's artifact is the main frame's LayoutView paint.
        let Some(current_main) = self.MainFrame().CurrentDocument() else {
            return;
        };
        let mut owner = current_main.engines.document.borrow_mut();
        let document = owner.GetDocumentMut();
        for image_id in artifact.PaintedLayoutImageResourceIds() {
            if document.ImageResourceMaybeAnimated(image_id)
                && document.ImageResourceUsedByMultipleReplacedImages(image_id)
            {
                document.CountUse(dom::WebFeature::kAnimatedImageUsedMoreThanOnce);
            }
        }
    }

    /// SelectionEditor posts this invalidation to the internal-default task
    /// runner so the synchronous selection/hit-test transaction has fully
    /// unwound before LayoutNG is dirtied. Page owns only task routing; the
    /// source invalidation walk remains in Layout. Each local frame's
    /// SelectionEditor posts to its own Document's runner; one task turn
    /// runs them for every frame, the main frame's included.
    fn RunTextOverflowLayoutInvalidationTasks(&self) {
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if self.ApplyFrameTextOverflowLayoutInvalidations(&doc) {
                // LayoutObject::SetNeedsLayout: the frame's resident result
                // is no longer current for its next layout.
                frame.ScheduleVisualUpdate();
            }
        }
    }

    fn ResizeLayoutViewport(&self, m: document::ViewportMutation) {
        let main = self.MainFrame();
        main.EndAnimationPaintBatch();
        let Some(doc) = main.CurrentDocument() else {
            return;
        };
        let invalidation = doc.ResizeLayoutViewport(m.size);
        // LocalFrameView::SetLayoutSizeInternal -> Document::
        // LayoutViewportWasResized / MediaQueryAffectingValueChanged(
        // kViewport) (core/frame/local_frame_view.cc:4075-4085;
        // core/dom/document.cc:5717-5745, 1204-1211):
        // the new size reaches StyleEngine's MediaValues now, for the local
        // root's Document: the host viewport is the main frame's size (an
        // iframe's comes from its owner's layout, PageState::
        // UpdateFrameViewSize).
        doc.MediaQueryAffectingValueChanged(&self.FrameStyleEnvironment());
        main.ApplyInvalidation(invalidation);
    }
}

// The frame environment's change points into each Document's StyleEngine
// (StyleMutation::{ThemeChanged, MediaChanged}). Each
// writer of an underlying fact (LocalFrameView size, device scale and zoom,
// preferred color scheme, forced colors) calls the matching method right
// after its write, as Blink's writers call StyleEngine::
// MediaQueryAffectingValueChanged / PlatformColorsChanged. A Page-wide fact
// reaches every local frame's Document, the main frame's included, in one
// walk; each frame whose style changed schedules its own update.
impl PageState {
    /// LocalFrame::MediaQueryAffectingValueChangedForLocalSubtree
    /// (core/frame/local_frame.cc:1824-1833): a Page-wide media fact (preferred color
    /// scheme, forced colors) reaches every local frame's Document.
    pub(super) fn MediaQueryAffectingValueChangedForLocalSubtree(&self) {
        let environment = self.FrameStyleEnvironment();
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            doc.MediaQueryAffectingValueChanged(&environment);
            if !self.FrameStyleAndImpactClean(&doc) {
                frame.ScheduleVisualUpdate();
            }
        }
    }
    /// LayoutTheme platform change -> StyleEngine::PlatformColorsChanged
    /// (core/css/style_engine.cc:1388-1402) for every local frame's Document
    /// (Page::PlatformColorsChanged walks every frame).
    fn NativeThemeChanged(&self) {
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            // The frame's media facts carry LayoutTheme's platform inputs;
            // StyleEngine restyles only on a real change.
            let Some(style) = &doc.engines.style else { continue };
            let facts = doc.MediaFacts(self);
            let invalidation = style.MediaChanged(&doc.engines.document, &facts);
            if invalidation.style {
                doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleVisualUpdate();
            }
            if invalidation.needs_lifecycle() {
                frame.ScheduleVisualUpdate();
            }
        }
    }
    /// A Page-wide text-measurement input changed (FontCache::Invalidate
    /// notifies every Document's FontSelector, font_cache.cc
    /// FontCache::Invalidate; Page::SetDeviceScaleFactor and the layout
    /// zoom reach every local frame): each frame's layout geometry is
    /// stale, its LayoutObject attachment is kept.
    fn InvalidateLayoutGeometryForLocalSubtree(&self) {
        for frame in self.FrameTree().FramesInTreeOrder() {
            frame.InvalidateLayoutGeometry();
            frame.ScheduleVisualUpdate();
        }
    }
}

// Lifecycle invalidation merge for the main frame's owners: the frame's
// LocalFrame::ApplyInvalidation, as for every frame.
impl PageState {
    #[cfg(test)]
    fn ApplyInvalidation(&self, invalidation: foundation::LifecycleInvalidation) {
        self.MainFrame().ApplyInvalidation(invalidation);
    }
    /// A DOM mutation of the main frame's Document outside any script turn
    /// (no-JS Page mutations, interaction control-value actions and test
    /// fixtures), applied as every frame's is (DOMWindowFrame::
    /// ApplyDOMMutation). Image events queue on the Document.
    pub(super) fn ApplyDOMMutation(
        &self,
        m: &dom::dom_mutation::DOMMutation,
        _dispatch_image: &mut dyn FnMut(u64, bool),
    ) {
        script_runner::local_dom_window::DOMWindowFrame::ApplyDOMMutation(
            &**self.MainFrame(),
            m,
            None,
        )
        .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    /// The main frame Document's DocumentAnimations (routing.rs, the same
    /// for every frame).
    pub(super) fn ApplyAnimationMutation(&self, mutation: animation::AnimationMutation) {
        self.MainFrame().ApplyAnimationMutation(mutation);
    }
    /// The Page's one InteractionOutput sink (`InteractionEngine::
    /// SetOutput`): each output reaches the frame that produced it.
    pub(super) fn ApplyInteractionOutput(
        &self,
        frame: interaction::embedder::frame::InteractionFrameId,
        output: interaction::output::InteractionOutput,
    ) {
        if let Some(local) = self.FrameTree().FrameOrMain(frame) {
            local.ApplyInteractionOutput(output);
        }
    }
    /// One turn of `frame`'s Interaction started from outside script
    /// (LocalFrame::WithFrameTurn).
    pub(super) fn WithFrameTurn<R>(
        &self,
        frame: interaction::embedder::frame::InteractionFrameId,
        run: impl FnOnce(
            &dyn interaction::embedder::IInteractionEngine,
            &interaction::mutation::InteractionDocument,
            Option<&dyn interaction::mutation::ScriptInvocation>,
        ) -> R,
    ) -> Option<R> {
        self.FrameTree().FrameOrMain(frame)?.WithFrameTurn(run)
    }
    /// VideoFrameCompositor / WebMediaPlayerImpl for `document`'s video
    /// element `node_id`: the local root's compositor publishes the frame's
    /// child Surface and hands the new cc layer to the element's paint owner
    /// (HTMLVideoElement::SetCcLayer -> LayoutVideo paint invalidation);
    /// Paint updates its foreign layer in place. Returns the paint
    /// invalidation for the Document's frame.
    pub(super) fn PresentVideoFrame(
        &self,
        document: &FrameDocument,
        node_id: u64,
        resource: image_resource::VideoFrameResource,
    ) -> foundation::LifecycleInvalidation {
        // A frame the compositor cannot take yet (no Page compositor, the
        // widget closing) is dropped; the next frame publishes again
        // (VideoFrameSubmitter drops frames while it has no sink).
        let foreign_layer = match self.widget.PublishVideoFrame(node_id, &resource) {
            Ok(layer) => layer,
            Err(_) => return foundation::LifecycleInvalidation::NONE,
        };
        let invalidation = self.ApplyPaintMutation(paint::PaintMutation::SetCcLayer {
            node_id,
            layer: Some(foreign_layer),
        });
        document
            .video_frame_resources
            .borrow_mut()
            .insert(node_id, resource);
        invalidation
    }
}

// ValidationMessageClientImpl's overlay values (the Page's client lives in
// Interaction).
pub use interaction::embedder::focus::{
    ValidationMessageRect, ValidationMessageUpdate, ValidationMessageVisibility,
};

mod begin_frame;
mod drag_image;
mod event_timing;
mod paint_timing;
mod frame_caret;
mod frame_owner_loading;
mod frame_scheduler;
mod frame_selection_host;
mod frame_view_host;
pub(crate) mod local_frame;
mod local_frame_focus;
mod local_frame_input;
mod local_frame_client;
mod local_frame_intersection;
mod local_frame_scroll;
mod local_frame_window;
mod javascript_url;
mod native_drag;
pub use interaction::output::ChromeEffect as EventHandlerChromeEffect;
pub use script_runner::navigation_window::RestoreHistoryRequest;
mod page_scale_constraints;
mod visual_viewport;
mod popup_tasks;
mod programmatic_scroll;
mod scroll;
mod widget;
mod session_history;
mod web_animations;
pub use widget::{ImplToMainQueue, MainFrameResult, MainToImplQueue};
pub(crate) mod synchronous_presenter;
pub(crate) mod compositor_input;
pub use compositor_input::{
    CanonicalFlingWheelInput, CompositorWheelResult, GestureCompositorInput,
    GestureCompositorInputWithDispatchId, InputWidgetScale, ScaleGestureForRenderer,
    NewPageRasterEngine, CompositorServices, NewCompositorServices, NewCompositorServicesIn, NewWindowFrameSink, NewWindowFrameSinkIn, PageCompositorFrame,
    ImplInput, PresentationFeedbackDetails, WheelCompositorInput, FindScrollTargetRequest,
};

/// Optional execution services. None disables scripting without constructing
/// a runtime, realm, Window bindings or DOM bindings.
pub struct ScriptEnvironment {
    pub runtime: Box<dyn JavaScriptRuntime>,
    pub xhr: Box<dyn loader::fetch::xhr_transport::XMLHttpRequestTransport>,
    pub user_agent: String,
    /// The embedder's User-Agent Client Hints metadata (ContentRenderer
    /// Client / Platform::UserAgentMetadata), which every Window's
    /// NavigatorUA::userAgentData reads (navigator_ua.cc:14-38).
    pub user_agent_metadata: weborigin::user_agent_metadata::UserAgentMetadata,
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
    /// The dedicated workers' backing threads (Platform::CreateThread for
    /// core/workers' WorkerThread), with each worker's runtime and network
    /// transport. None: `new Worker()` throws NotSupportedError.
    pub workers: Option<std::sync::Arc<dyn WorkerThreadHost>>,
}

/// The embedding's worker thread service (PageThreads::workers).
pub use webapi::{WorkerCanvasServices, WorkerThreadHost};
/// A worker thread's canvas services (WorkerThreadHost::
/// CreateWorkerCanvasServices): the raster backend and a worker FontCache.
pub use canvas_2d::{CreateWorkerCanvasServices, CreateWorkerCanvasServicesWithFonts};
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
            workers: None,
        }
    }
}

// cpp: browser/browser.h:69-95
/// A host read of the main frame's current Document (`Page::Document`,
/// `GetLayoutEngine`, `LeaseLayoutDocument`): the borrow and the
/// FrameDocument it borrows from, read from the main LocalFrame per call
/// and held together, so the borrow never outlives its owner. Derefs to the
/// borrowed value.
pub struct MainFrameRef<'a, T> {
    // Declared first, so it drops before the FrameDocument it borrows.
    value: T,
    document: Rc<FrameDocument>,
    page: std::marker::PhantomData<&'a Page>,
}

impl<'a, T> MainFrameRef<'a, T> {
    fn New(page: &'a Page, borrow: impl FnOnce(&'a FrameDocument) -> T) -> Self {
        let document = page.MainDocument();
        // SAFETY: `borrow` reads the FrameDocument `document` keeps alive.
        // The guard owns that Rc, never exposes `value` by move, and drops
        // `value` first; moving the guard moves the Rc, not the
        // FrameDocument, so the borrowed address stays valid.
        let main: &'a FrameDocument = unsafe { &*Rc::as_ptr(&document) };
        Self {
            value: borrow(main),
            document,
            page: std::marker::PhantomData,
        }
    }
}

impl<'a, T> MainFrameRef<'a, Option<T>> {
    fn Transpose(self) -> Option<MainFrameRef<'a, T>> {
        let MainFrameRef {
            value,
            document,
            page,
        } = self;
        Some(MainFrameRef {
            value: value?,
            document,
            page,
        })
    }
}

impl<T: std::ops::Deref> std::ops::Deref for MainFrameRef<'_, T> {
    type Target = T::Target;
    fn deref(&self) -> &T::Target {
        &self.value
    }
}

/// One persistent Page lifecycle, independent of whether scripts are enabled.
pub struct Page {
    state: Rc<PageState, crate::MemoryAllocator>,
    begin_frame: widget::PageBeginFrame,
    presentation: lifecycle::FramePresentation,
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
    /// The live allocator used for this Page's state and module children.
    pub fn memory_allocator(&self) -> &crate::MemoryAllocator {
        Rc::allocator(&self.state)
    }

    pub fn JavaScriptGarbageCollectionRequested(&self) -> bool {
        self.state
            .WindowAgent()
            .is_some_and(|agent| agent.GarbageCollectionRequested())
    }

    pub fn CollectJavaScriptGarbage(&mut self) {
        if let Some(agent) = self.state.WindowAgent() {
            agent.CollectGarbage();
        }
    }

    /// Does not advance lifecycle, execute JS, load resources or collect heaps.
    pub fn MemoryDiagnostics(&self) -> PageMemoryDiagnostics {
        let main = self.MainDocument();
        let (javascript, host) = self
            .state
            .WindowAgent()
            .and_then(|agent| agent.MemoryDiagnostics())
            .map_or((None, None), |(js, host)| (js, Some(host)));
        let images = main
            .Resources()
            .expect("the main frame's Document has its fetcher")
            .Images();
        let mut seen = std::collections::HashSet::new();
        let unique_bitmap_capacity = images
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
        let diagnostics = PageMemoryDiagnostics {
            loading: self.IsLoading(),
            dirty: self.state.widget.NeedsBeginMainFrame(),
            styles_resolved: main.engines.style.is_some() && self.state.FrameStyleAndImpactClean(&main),
            pending_scroll_updates: main.engines.document.PendingScrollUpdateCount(),
            frame_sequence: self.presentation.CurrentSequence(),
            recording_revision: self
                .CurrentPaintArtifact()
                .map(|artifact| artifact.recording_revision),
            dom: main.engines.document
                .borrow()
                .GetDocument()
                .MemoryDiagnostics(),
            custom_properties: main.engines.style.as_ref()
                .map(|style| style.style().borrow().Query().CustomPropertyMemoryDiagnostics())
                .unwrap_or_default(),
            javascript,
            host,
            resources: main
                .Resources()
                .expect("the main frame's Document has its fetcher")
                .MemoryDiagnostics(),
            catalog_images: images.len(),
            unique_bitmap_capacity,
        };
        diagnostics
    }

    /// EventHandler is created after the first prepared LayoutView, matching
    /// Blink's frame lifecycle: every frame's Interaction assembles its
    /// ScrollManager for its current layout viewport before the input turn
    /// borrows the frames' fragments.
    fn EnsureInteractionScrollOwners(&mut self) {
        if let Some(engine) = self.state.InteractionEngine() {
            engine.EnsureScrollOwners();
        }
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
        // The base background belongs to the local root's LocalFrameView.
        self.state.MainFrame().InvalidatePaint();
        self.state.paint_resources_dirty.set(true);
        self.state.ScheduleVisualUpdate();
        self.state
            .widget.InvalidatePreparedArtifact();
        self.Lifecycle().RequestBeginFrameIfNeeded();
    }
    /// An embedder write of one main-frame element's compositor metadata
    /// (region-capture crop id, tracked-element sub-rect): the element
    /// changes in place on its Document and, when it changed, the next
    /// update repaints and republishes the artifact.
    fn SetMainFrameElementPaintMetadata(
        &mut self,
        write: impl FnOnce(&mut DOM) -> bool,
    ) -> bool {
        let changed = write(&mut self.MainDocument().engines.document.borrow_mut());
        if changed {
            self.state.paint_resources_dirty.set(true);
            self.state.ScheduleVisualUpdate();
            self.state
                .widget.InvalidatePreparedArtifact();
            self.Lifecycle().RequestBeginFrameIfNeeded();
        }
        changed
    }
    /// Install the one-shot token backing a CropTarget and schedule the full
    /// paint update required to publish its region-capture bounds.
    pub fn SetRegionCaptureCropId(&mut self, node_id: u64, crop_id: [u64; 2]) -> bool {
        self.SetMainFrameElementPaintMetadata(|document| {
            document.SetRegionCaptureCropId(node_id, crop_id)
        })
    }
    /// Install one embedding-owned tracked-element descriptor. Feature keys
    /// are unique per element, matching Element::SetTrackedElementSubRect.
    pub fn SetTrackedElementSubRect(
        &mut self,
        node_id: u64,
        tracked: layout::values::TrackedElementSubRect,
    ) -> bool {
        self.SetMainFrameElementPaintMetadata(|document| {
            document.SetTrackedElementSubRect(node_id, tracked)
        })
    }
    /// Remove one tracked-element feature and republish the fragment without
    /// its compositor metadata.
    pub fn ClearTrackedElementSubRect(&mut self, node_id: u64, feature: i32) -> bool {
        self.SetMainFrameElementPaintMetadata(|document| {
            document.ClearTrackedElementSubRect(node_id, feature)
        })
    }
    /// Inject an embedding-owned platform font service. Discovery/opening run
    /// at the host boundary, never inside FontEngine or Layout computation.
    pub(crate) fn SetSystemFontProvider(&mut self, mut provider: Box<dyn font_engine::system::SystemFontProvider>) {
        // FontCache::Invalidate: the Document's FontEngine and the new
        // provider advance to the next context together.
        // Layout reads the new resolved faces at its next pass
        // (LayoutMutation::FontCatalogChanged).
        let engine = self.state.FrameEnvironment().font_engine.clone();
        if let Some(engine) = engine {
            engine
                .with_mut(|engine| engine.SystemFontEnvironmentChanged(&mut *provider))
                .expect("font environment mutation");
        }
        *self.state.system_fonts.borrow_mut() = provider;
        self.state.InvalidateLayoutOutput();
        // A different platform font catalog invalidates text measurement, not
        // the DOM-to-LayoutObject attachment tree, in every frame.
        self.state.InvalidateLayoutGeometryForLocalSubtree();
        self.state.ScheduleVisualUpdate();
        self.Lifecycle().RequestBeginFrameIfNeeded();
    }
    /// Called by the embedding after installed fonts or platform font settings
    /// change. Existing frames retain their immutable bytes; the next lifecycle
    /// re-resolves only the fonts actually requested by the document.
    pub fn SystemFontsChanged(&mut self) {
        // FontCache::Invalidate for the Document's FontEngine and the
        // Page's provider.
        let engine = self.state.FrameEnvironment().font_engine.clone();
        if let Some(engine) = engine {
            engine
                .with_mut(|engine| {
                    engine.SystemFontEnvironmentChanged(&mut **self.state.system_fonts.borrow_mut())
                })
                .expect("font environment mutation");
        }
        self.state.InvalidateLayoutOutput();
        self.state.InvalidateLayoutGeometryForLocalSubtree();
        self.state.ScheduleVisualUpdate();
        self.Lifecycle().RequestBeginFrameIfNeeded();
    }
    /// Recover from a compositor-side retained recording rejection by asking
    /// Paint for one new artifact. The active compositor tree remains valid
    /// until that replacement reaches raster.
    pub(crate) fn RecoverRetainedRaster(&mut self) {
        // The rejected recording is the local root's artifact.
        self.state.MainFrame().InvalidatePaint();
        self.state.ScheduleVisualUpdate();
        self.state
            .widget.InvalidatePreparedArtifact();
        self.Lifecycle().RequestBeginFrameIfNeeded();
    }
    // WebFrameWidgetImpl::UpdateScreenInfo and WebViewImpl::SetScreenInfos.
    // A monitor transition need not change the viewport or invalidate layout.
    pub(crate) fn SetScreenInfo(&mut self, info: platform::display::ScreenInfo) -> io::Result<()> {
        if !info.valid() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid screen information"));
        }
        if self.state.FrameEnvironment().screen_info == Some(info) {
            return Ok(());
        }
        if let Some(input) = self.MainThreadEventQueue() {
            input.SetGestureDisplaySize(info.rect.width, info.rect.height);
        }
        self.state.UpdateFrameEnvironment(|environment| environment.screen_info = Some(info));
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(window) = frame.DomWindow() {
                window.SetScreenInfo(info);
            }
        }
        self.state.MediaQueryAffectingValueChangedForLocalSubtree();
        self.Lifecycle().RequestBeginFrameIfNeeded();
        Ok(())
    }

    pub(crate) fn SetSafeAreaInsets(&mut self, insets: platform::display::SafeAreaInsets) {
        let root = self.state.MainFrame();
        if root.View().safe_area.replace(Some(insets)) != Some(insets) {
            self.state.MediaQueryAffectingValueChangedForLocalSubtree();
            root.InvalidateStyle();
            self.Lifecycle().RequestBeginFrameIfNeeded();
        }
    }

    pub(crate) fn SetPreferredColorScheme(&mut self, preference: PreferredColorScheme) {
        // Page::SetPreferredColorScheme reaches every local frame's Window.
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(window) = frame.DomWindow() {
                window.SetPreferredColorScheme(preference);
            }
        }
        if self.state.settings.preferred_color_scheme.replace(preference) != preference {
            // Every local frame's SVG images follow the Page's preferred
            // color scheme (SVGImage's Page settings mirror the embedder's).
            for frame in self.state.FrameTree().FramesInTreeOrder() {
                let Some(doc) = frame.CurrentDocument() else {
                    continue;
                };
                let images = doc
                    .Resources()
                    .map(|resources| resources.Images())
                    .unwrap_or_else(|| Arc::from(Vec::new()));
                let Some(layout) = &doc.engines.layout else { continue };
                let invalidated = layout.layout()
                    .borrow_mut()
                    .Resources()
                    .NotifyDocumentImageEnvironmentChanged(&images);
                if invalidated != 0 {
                    frame.ApplyInvalidation(foundation::LifecycleInvalidation::PAINT);
                }
            }
            self.state.UpdateFrameEnvironment(|environment| {
                environment.preferred_color_scheme =
                    u8::from(preference == PreferredColorScheme::kDark);
            });
            // Page::SetPreferredColorScheme -> LocalFrame::
            // MediaQueryAffectingValueChangedForLocalSubtree.
            self.state.MediaQueryAffectingValueChangedForLocalSubtree();
            self.state.MainFrame().InvalidateStyle();
        }
    }
    pub(crate) fn SetForcedColors(&mut self, forced_colors: ForcedColors) {
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(window) = frame.DomWindow() {
                window.SetForcedColors(forced_colors);
            }
        }
        if self.state.settings.forced_colors.replace(forced_colors) != forced_colors {
            // Page::ForcedColorsChanged / PlatformColorsChanged -> LocalFrame::
            // MediaQueryAffectingValueChangedForLocalSubtree.
            self.state.MediaQueryAffectingValueChangedForLocalSubtree();
            self.state.MainFrame().InvalidateStyle();
        }
    }
    // cpp: browser/browser.cc:740-799
    /// Start navigation without waiting for headers, body or parser completion.
    /// The host event loop drives `RunTask`; later failures reach DidFail and
    /// that task's result. IsLoading includes pending document resources/scripts.
    pub fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        self.state.MainFrameLoader().EnableDiagnosticReadAhead(scripting);
    }
    /// Document::SetFocusedElement / SetHoverElement / SetActiveElement.
    pub(crate) fn SetUserInteractionState(
        &mut self,
        mutation: dom::InteractionStateMutation,
    ) -> io::Result<()> {
        if !self.HasRendering() { return Err(rendering::NoRendering()); }
        self.state.MainFrame().ApplyUserInteractionState(mutation);
        self.FinishInputTask()
    }
    /// A parsed sheet added to the document (Document.adoptedStyleSheets).
    pub fn AddParsedStyleSheet(
        &mut self,
        mutation: document_resources::CSSOMMutation,
    ) -> io::Result<()> {
        self.RequireStyle()?;
        self.state.MainFrame().AddParsedStyleSheet(mutation);
        self.FinishInputTask()
    }
    /// ScrollableArea::SetScrollOffset for `mutation.target_node_id`.
    pub(crate) fn SetScrollOffset(&mut self, mutation: document::ScrollMutation) -> io::Result<()> {
        if !self.HasRendering() { return Err(rendering::NoRendering()); }
        self.state.MainFrame().SetScrollOffset(mutation);
        self.FinishInputTask()
    }
    /// One animation-clock tick of the document's AnimationEngine.
    pub fn TickAnimations(&mut self, tick: animation::AnimationTick) -> io::Result<()> {
        self.state.MainFrame().ApplyAnimationTick(tick);
        self.FinishInputTask()
    }
    /// The end of an input task: custom-element reactions and the tasks it
    /// queued run, then the lifecycle updates if the input dirtied it.
    fn FinishInputTask(&mut self) -> io::Result<()> {
        if let Some(window) = self.state.MainFrame().DomWindow() {
            window.FinishInputTask();
        }
        self.Lifecycle().UpdateFrameIfNeeded()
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
        let environment = self.state.FrameEnvironment();
        let (old_device_scale, old_layout_zoom) =
            (environment.device_pixel_ratio, environment.layout_zoom_factor);
        let page_zoom = old_layout_zoom / old_device_scale.max(f64::MIN_POSITIVE);
        let layout_zoom = device_scale * page_zoom;
        let unchanged = {
            let size = self.state.WidgetSize();
            size.width.to_bits() == width.to_bits()
                && size.height.to_bits() == height.to_bits()
                && old_device_scale.to_bits() == device_scale.to_bits()
                && old_layout_zoom.to_bits() == layout_zoom.to_bits()
        };
        if unchanged {
            return Ok(());
        }
        let device_scale_changed = old_device_scale.to_bits() != device_scale.to_bits();
        let layout_zoom_changed = old_layout_zoom.to_bits() != layout_zoom.to_bits();
        if device_scale_changed || layout_zoom_changed {
            self.state.InvalidateLayoutGeometryForLocalSubtree();
            // Page::SetDeviceScaleFactor / LocalFrame::SetLayoutZoomFactor:
            // every frame's Layout takes the Page's new environment.
            self.state.UpdateFrameEnvironment(|environment| {
                environment.device_pixel_ratio = device_scale;
                environment.layout_zoom_factor = layout_zoom;
            });
            let metric_scale = device_scale / layout_zoom.max(f64::MIN_POSITIVE);
            if let Some(engine) = &environment.font_engine {
                engine.with_mut(|engine| {
                    engine
                        .Apply(font_engine::mutation::FontMutation::DeviceScaleFactorChanged(
                            metric_scale as f32,
                        ))
                        .expect("device scale factor mutation")
                });
            }
            // ChromeClientImpl::WindowToViewportScalar follows the device
            // scale: LayoutTheme's menu-list metrics change with it
            // (layout_theme_default.cc:91-121). The device-pixel-ratio and
            // zoom media values reach StyleEngine through the layout-size
            // update below (MediaQueryAffectingValueChanged).
            self.state.NativeThemeChanged();
            self.state.MainFrame().InvalidateStyle();
        }
        if self.state.visual_viewport.constraints.borrow().widget.is_some() {
            self.state.visual_viewport.constraints.borrow_mut().Resize(layout::values::Size { width, height });
        }
        if let Some(window) = self.state.MainFrame().DomWindow() {
            window.ResizeViewport(width, height, device_scale);
        }
        self.state.ResizeLayoutViewport(document::ViewportMutation {
            size: layout::values::Size { width, height },
        });
        self.FinishInputTask()
    }
    /// Page::MainFrame()->GetDocument(): the host doors' one read of the
    /// outermost Document (WebViewImpl::MainFrameImpl()->GetDocument()).
    /// The main frame always has one once the Page is constructed.
    pub(crate) fn MainDocument(&self) -> Rc<FrameDocument> {
        self.state
            .MainFrame()
            .CurrentDocument()
            .expect("the main frame has a current Document")
    }
    /// The main frame's current DocumentLoader URL.
    pub fn URL(&self) -> String {
        self.state.MainFrameLoader().Query().CurrentURL().to_owned()
    }
    /// The main frame's current Document (LocalFrame::GetDocument).
    pub fn Document(&self) -> MainFrameRef<'_, std::cell::Ref<'_, DOM>> {
        MainFrameRef::New(self, |main| main.engines.document.borrow())
    }
    /// The main frame's title as Document::DispatchDidReceiveTitle reports it
    /// to the browser: the canonical document title, shortened to
    /// mojom::blink::kMaxTitleChars.
    pub fn Title(&self) -> String {
        const kMaxTitleChars: usize = 4 * 1024;
        let title = self.Document().GetDocument().Title();
        title.chars().take(kMaxTitleChars).collect()
    }
    #[cfg(test)]
    pub(crate) fn WindowOwnersForTesting(
        &self,
    ) -> (
        Rc<dyn document::engine::IDocumentEngine>,
        Rc<RefCell<WindowJavaScriptBindings>>,
        Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) {
        (
            self.MainDocument().engines.document.clone(),
            self.state
                .MainFrame()
                .DomWindow()
                .expect("scripted Window fixture")
                .web_api
                .WindowBindings()
                .clone(),
            self.state.MainWindowPerformanceTiming(),
        )
    }
    /// Read-only access to resident layout state when rendering is installed.
    pub fn TryGetLayoutEngine(&self) -> Option<MainFrameRef<'_, std::cell::Ref<'_, dyn layout::lifecycle::ILayoutEngine>>> {
        MainFrameRef::New(self, |main| main.engines.layout.as_ref().map(|engine| engine.layout().borrow())).Transpose()
    }

    /// For diagnostics with layout installed. Use TryGetLayoutEngine for optional layout.
    #[doc(hidden)]
    pub fn GetLayoutEngine(&self) -> MainFrameRef<'_, std::cell::Ref<'_, dyn layout::lifecycle::ILayoutEngine>> {
        self.TryGetLayoutEngine().expect("Page has no layout engine")
    }
    /// The Document lease a host read over [`Self::GetLayoutEngine`] holds
    /// so the LayoutObjects it reads resolve their nodes
    /// (LayoutObject::GetNode); see [`LeaseLayoutDocument`].
    pub fn LeaseLayoutDocument(
        &self,
    ) -> Option<MainFrameRef<'_, layout::lifecycle::HeldDocumentLease<'_>>> {
        self.MainDocument().engines.layout.as_ref()?;
        MainFrameRef::New(self, |main| LeaseLayoutDocument(&main.engines.document)).Transpose()
    }
    /// The presented frame (`PresentedFrame`), built from the lifecycle's
    /// owners when read.
    pub fn CurrentFrame(&self) -> Option<PageFrame> {
        self.presentation.PresentedFrame(&self.state)
    }

    /// LocalFrameView::GetPaintArtifact (local_frame_view.cc:4399-4406): the
    /// artifact of the committed frame, borrowed from PaintEngine's
    /// persistent PaintController data, its only document-side owner. None
    /// before the first frame commits or after a new document is installed.
    /// Do not hold the borrow across calls that run Paint.
    pub fn CurrentPaintArtifact(
        &self,
    ) -> Option<std::cell::Ref<'_, Arc<paint::artifact::PaintArtifact>>> {
        self.presentation.CurrentSequence()?;
        self.state.CurrentPaintArtifact()
    }

    #[cfg(test)]
    pub(crate) fn FullLayoutLifecycleCount(&self) -> usize {
        self.MainDocument().full_layout_lifecycles.get()
    }

    // Explicit complete-source mutation/fixture callers retain their synchronous
    // resource-completion contract. Network navigation never enters this adapter.
    fn FinishSuppliedDocumentResources(&mut self) -> io::Result<()> {
        if !self.HasStyle() { return Ok(()) }
        let main = self.MainDocument();
        let resources = main
            .Resources()
            .expect("the main frame's Document has its fetcher");
        self.state.UpdateStyleAndLayoutTree(self.state.FrameTree().root);
        resources.QueueReferencedStyleSheets()?;
        resources.QueueReferencedImages()?;
        resources.PrepareFontFaces();
        let _ = self.state.UpdateStyleAndLayoutForFrame(self.state.FrameTree().root);
        resources.StartPendingFonts();
        let mut client = main.ResourceClient();
        resources.LoadPendingStyleSheets(&mut client);
        resources.LoadPendingImages(&mut client);
        resources.LoadPendingFonts(&mut client);
        self.state.UpdateStyleAndLayoutTree(self.state.FrameTree().root);
        Ok(())
    }

}
impl Drop for Page {
    fn drop(&mut self) {
        self.state.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::HideValidationMessageImmediately);
        self.state.FrameTree().DetachChildren();
        // The main frame's loads stop (FrameLoader::StopAllLoaders) and its
        // Document shuts down (Document::Shutdown), as a detached child's.
        self.state.MainFrameLoader().StopAllLoaders();
        if let Some(main) = self.state.MainFrame().CurrentDocument() {
            main.Shutdown();
            main.engines.document
                .borrow()
                .GetDocument()
                .SetLifecycleActive(false);
            main.connected_resources.SetScriptPreparer(None);
        }
    }
}
impl Drop for PageState {
    fn drop(&mut self) {
        // The main Window's DOM host holds this FrameDocument; the Document
        // leaves its Window with the PageState that owns it.
        if let Some(main) = self.MainFrame().CurrentDocument() {
            main.TakeWindow();
        }
        // The impl half is destroyed before the main half (ProxyMain::Stop,
        // proxy_main.cc:916-946).
        self.widget.Shutdown();
    }
}


// cpp: browser/browser.cc:1859-1877
/// Standalone navigation with portable, offline defaults. Use OpenUrlWithOptions
/// to supply HTTP transport and other host services.
/// The returned Page owns its original DOM, runtime, resources and latest frame.
pub fn OpenUrl(
    url: &str,
    width: u32,
    height: u32,
    client: Rc<RefCell<dyn PageClient>>,
) -> io::Result<Page> {
    OpenUrlWithOptions(url, width, height, client, &platform::ContextOptions::default())
}

pub fn OpenUrlWithOptions(
    url: &str,
    width: u32,
    height: u32,
    client: Rc<RefCell<dyn PageClient>>,
    context_options: &platform::ContextOptions,
) -> io::Result<Page> {
    let options = loader::network::DefaultURLLoaderOptions {
        backend: context_options.http.clone(),
        ..Default::default()
    };
    let loader = loader::network::DefaultURLLoader::new(options.clone())?;
    let host = crate::CreatePageHostEnvironmentWithOptions(width, height, context_options);
    OpenUrlWithDefaultLoader(url, host, client, options, loader)
}

pub(crate) fn OpenUrlWithDefaultLoader(
    url: &str,
    host: crate::PageHostEnvironment,
    client: Rc<RefCell<dyn PageClient>>,
    options: loader::network::DefaultURLLoaderOptions,
    loader: loader::network::DefaultURLLoader,
) -> io::Result<Page> {
    let images = host.web_api.images.as_ref().and_then(|p| p.create_decoder());
    let loader = loader.with_image_types(images.as_ref().map_or(&[], |d| d.borrow().SupportedTypes()));
    let loader = Rc::new(RefCell::new(loader));
    let xhr = loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(&options)?;
    let mut page = Page::CreateWithThreads(
        loader,
        images,
        crate::document_image_decoder(foundation::SVG_DOCUMENTS, &host),
        host,
        Some(ScriptEnvironment {
            runtime: crate::ScriptRuntimeProvider::create_runtime(
                &crate::QuickJsProvider,
                crate::RuntimeOptions {
                    intl: Some(Default::default()),
                    wasm: Some(Default::default()),
                    ..Default::default()
                },
            ),
            xhr,
            user_agent_metadata: options.user_agent_metadata.clone().unwrap_or_default(),
            user_agent: options.user_agent,
        }),
        Some(client),
        PageThreads::default(),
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
    /// Raster the current Page artifact into the host's borrowed target.
    /// Stride is in pixels. Snapshot output repaints the entire target.
    pub fn PaintInto(
        &self,
        width: u32,
        height: u32,
        scale: f64,
        target: &mut [u32],
        format: PixelFormat,
        stride: usize,
    ) -> io::Result<RenderUpdate> {
        if !self.HasRendering() { return Err(rendering::NoRendering()); }
        // Composited output pushes the artifact to Layerize, which retains the
        // PaintController's Arc (local_frame_view.cc:3348-3351); release the
        // PaintEngine borrow before rendering.
        let artifact = self
            .CurrentPaintArtifact()
            .map(|artifact| Arc::clone(&artifact))
            .ok_or_else(|| io::Error::other("Page has no frame"))?;
        self.PaintArtifactInto(&artifact, width, height, scale, target, format, stride)
    }

    /// The host may append transient chrome content to this Page's recording.
    /// The supplied artifact uses the same output as the Page's own frame.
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
            .widget
            .Render(artifact, width, height, scale, target, format, stride)
    }
}

