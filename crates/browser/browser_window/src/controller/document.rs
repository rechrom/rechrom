//! The window's document client. Commands and callbacks are executed
//! on the owning Page's document sequence.
use browser::page::PageHostInput;
use super::{
    page::{ErrorReporter, Event, EventSink, FrameDemand, Params, Patch},
    widget::{CompositorThreadCommand, CompositorThreadTaskOf, ImplCommand},
};
use crate::controller::begin_frame_source::BeginFrame;
use crate::controller::chrome::web_contents;
#[cfg(feature = "cdp")]
use crate::controller::devtools_host::document::DocumentTools;
use crate::controller::viewport::{PageInsets, ResizeRequest, Viewport};
use crate::controller::page_dom::{control_id, find_id};
use crate::controller::page_presentation::{ContentFrameProvenance, Document, ResizeProvenance};
use ::web_contents::{HistoryEntry, PageStatus};
use browser::page::{FindScrollTargetRequest, Page, WebLocalFrameClient, WebViewClient};
use browser_renderer::{DocumentCommand, DocumentScheduler, DocumentTask, Next, TaskRunner};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use foundation::begin_frame::BeginFrameSource;
use interaction::input_events::web::{InputEventResultState, WebMouseWheelEvent};
use interaction::input_events::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Only the selected services cross to the document. The renderer and
/// frame routes stay with the window.
#[derive(Clone)]
pub(super) struct Window {
    pub assembly: browser::PageAssembly,
    pub preferences: browser::PagePreferences,
    pub context: Arc<browser::BrowserContext>,
    pub services: Arc<platform::host::WindowServices>,
    pub events: EventSink,
}

impl Window {
    fn scripting(&self, params: &Params) -> bool {
        (!params.controls || params.document.0 == crate::mount::MOUNTED) && self.context.script.is_some()
    }
}

pub(crate) enum Command {
    SelectionHandle(interaction::mutation::SelectionEdit),
    PrepareNavigation {
        token: u64,
    },
    CompleteAuxiliaryNavigationTarget {
        request_id: u64,
        accepted: bool,
    },
    DirectoryFilesChosen(browser::page::DirectoryEnumerationResult),
    /// FileChooser::DidChooseFiles: the host's file dialog for the shown
    /// FileChooser closed (`crate::controller::file_chooser::run`).
    FileChooserCompleted(browser::page::FileChooserCompletion),
    /// The host's color chooser picked a color or closed
    /// (WebContentsImpl::DidChooseColorInColorChooser / DidEndColorChooser;
    /// `crate::controller::color_chooser::run`).
    ColorChooserReplied(browser::page::ColorChooserCompletion),
    /// DevTools DOM.setFileInputFiles (InspectorDOMAgent::setFileInputFiles).
    #[cfg(feature = "cdp")]
    SetFileInputFiles {
        request: crate::inspection::FileInputFiles,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// FileChooser::EnumerateChosenDirectory's reply for a webkitdirectory
    /// input DOM.setFileInputFiles named.
    FileInputDirectoryFiles {
        frame: Option<u64>,
        input: u64,
        result: Option<interaction::embedder::file_chooser::FileChooserResult>,
    },
    /// The host's select popup Page closed (WebPagePopupImpl's
    /// PagePopupClient: InternalPopupMenu::SetValueAndClosePopup or
    /// CancelPopup).
    PopupMenuDidClose {
        document: u128,
        select: u64,
        close: interaction::embedder::popup::PopupMenuClose,
    },
    SystemDragTarget {
        target: platform::host::drag::Target,
        action: interaction::mutation::DragTargetAction,
    },
    SystemDragEnded(platform::host::drag::Completion),
    BindCompositorPresentationClock(browser::page::PageCompositorClockMapping),
    EventTimingDidSwap {
        requests: Vec<u64>,
        frame_token: u32,
        swap_time: Instant,
    },
    EventTimingDidNotSwap {
        requests: Vec<u64>,
        swap_time: Instant,
    },
    EventTimingDidPresent(browser::page::PageFramePresentationFeedback),
    RestoreEvictedSurface,
    Visibility {
        visible: bool,
        changed_at: Instant,
    },
    Input {
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    },
    ExternalWheel {
        document_generation: u64,
        wheel: WheelEvent,
        queued_at: Instant,
        samples: usize,
        effects: Vec<FindScrollTargetRequest>,
    },
    ExternalCanonicalWheel {
        document_generation: u64,
        event: WebMouseWheelEvent,
        wheel: WheelEvent,
        queued_at: Instant,
        effects: Vec<FindScrollTargetRequest>,
    },
    ExternalTouch {
        touch: TouchEvent,
        packet: OwnedInputPacket,
        ack: TouchDisposition,
        queued_at: Instant,
        samples: usize,
    },
    ExternalGesture {
        document_generation: u64,
        dispatch_id: u64,
        gesture: WebGestureEvent,
    },
    CompositorEffects {
        effects: Vec<FindScrollTargetRequest>,
    },
    /// ProxyImpl posted ProxyMain::BeginMainFrame (proxy_impl.cc:801-848):
    /// the document's rendering opportunity, with the physical frame that
    /// produced it. The document event loop may prioritize it over
    /// already-posted tasks.
    BeginMainFrame {
        frame: BeginFrame,
        state: Box<compositor::BeginMainFrameState>,
    },
    /// A ProxyImpl -> ProxyMain task other than BeginMainFrame.
    ProxyMain(compositor::ImplToMainTask),
    Resize(ResizeRequest),
    ScreenInfo(platform::display::ScreenInfo),
    SystemCursorSize(platform::host::SystemCursorSize),
    ContextMenuWidgetGeometry(interaction::embedder::event_handler::NativeContextMenuWidgetGeometry),
    InteractionTextSettings(platform::host::InteractionTextSettings),
    ResizeTask,
    Active(bool),
    Patch(Vec<(Option<u64>, Patch)>),
    BrowserHost(crate::controller::chrome::browser_host::Input),
    MountedHostReady(u128),
    #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
    HostMessage(String),
    StopLoading,
    TraverseHistory(HistoryEntry),
    SessionHistoryState(HistoryEntry),
    #[cfg(feature = "cdp")]
    Inspect {
        command: crate::inspection::DocumentCommand,
        reply: mpsc::Sender<Result<crate::controller::devtools_host::DocumentReply, String>>,
    },
    /// Page.addScriptToEvaluateOnNewDocument's runImmediately: `source` in
    /// every frame's main world now.
    EvaluateInAllFrames {
        source: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Document-sequence half of an offscreen CopyOutput ordering fence. The
    /// impl input owner posts this only after it has consumed all preceding
    /// compositor input, so reaching it also follows preceding direct Page
    /// input in the document queue.
    CopyOutputFence,
    Wake,
    ClickActivated {
        source_document: u128,
        target_node_id: u64,
    },
    #[cfg(test)]
    TestTask(Box<dyn FnOnce() + Send>),
    Task,
    CollectLayoutHeap,
    CollectJavaScriptHeap,
    Stop,
}

impl Command {
    /// Complete every request that expects a reply even when the document
    /// cannot receive it. Fire-and-forget notifications need no response.
    pub(super) fn reject(self, error: String) {
        match self {
            #[cfg(feature = "cdp")]
            Self::Inspect { reply, .. } => {
                let _ = reply.send(Err(error));
            }
            #[cfg(feature = "cdp")]
            Self::SetFileInputFiles { reply, .. } => {
                let _ = reply.send(Err(error));
            }
            Self::EvaluateInAllFrames { reply, .. } => {
                let _ = reply.send(Err(error));
            }
            _ => {}
        }
    }
}

impl DocumentCommand for Command {
    const ORDINARY: Self = Self::Task;
    const LAYOUT_COLLECTION: Self = Self::CollectLayoutHeap;
    const SCRIPT_COLLECTION: Self = Self::CollectJavaScriptHeap;

    fn kind(&self) -> DocumentTask {
        match self {
            Self::BeginMainFrame { .. } => DocumentTask::Frame,
            Self::Task => DocumentTask::Ordinary,
            Self::Wake => DocumentTask::Resource,
            Self::CollectLayoutHeap => DocumentTask::LayoutCollection,
            Self::CollectJavaScriptHeap => DocumentTask::ScriptCollection,
            _ => DocumentTask::UserBlocking,
        }
    }
}

// Only the window understands viewport merging and toolbar patch batches.
struct DocumentQueue {
    scheduler: DocumentScheduler<Command>,
    pending_resize: Option<ResizeRequest>,
    pending_patches: Option<Vec<(Option<u64>, Patch)>>,
}

impl DocumentQueue {
    #[cfg(test)]
    fn new() -> Self {
        Self::new_in(Default::default())
    }

    fn new_in(owner: crate::MemoryAllocator) -> Self {
        Self {
            scheduler: DocumentScheduler::new_in(owner),
            pending_resize: None,
            pending_patches: None,
        }
    }

    fn post(&mut self, command: Command) {
        let command = match command {
            Command::Resize(resize) => {
                if let Some(pending) = &mut self.pending_resize {
                    pending.merge(resize);
                    return;
                }
                self.pending_resize = Some(resize);
                Command::ResizeTask
            }
            Command::Patch(mut patches) => {
                if let Some(pending) = &mut self.pending_patches {
                    pending.append(&mut patches);
                    return;
                }
                self.pending_patches = Some(patches);
                Command::Patch(Vec::new())
            }
            command => command,
        };
        self.scheduler.post(command);
    }

    /// Select one complete task without parking the renderer thread.
    /// Only the thread dispatcher waits, across all registered Pages.
    fn next(
        &mut self,
        receiver: &mpsc::Receiver<Command>,
        task_deadline: Option<Instant>,
    ) -> Result<Command, Next> {
        // Admit pending input before selecting ordinary work. A resource
        // completion is a distinct task, even when a Task is already queued.
        loop {
            match receiver.try_recv() {
                Ok(Command::Stop) | Err(mpsc::TryRecvError::Disconnected) => return Err(Next::Stop),
                Ok(command) => self.post(command),
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        Ok(match self.scheduler.next(task_deadline)? {
            Command::ResizeTask => Command::Resize(self.pending_resize.take().unwrap()),
            Command::Patch(_) => Command::Patch(self.pending_patches.take().unwrap()),
            command => command,
        })
    }
}

struct Client {
    #[cfg(feature = "cdp")]
    agents: Rc<DocumentTools>,
    #[cfg(feature = "cdp")]
    inspector: Arc<crate::inspection::Inspector>,
    document_sender: TaskRunner<Command>,
    controls: bool,
    accepts_load_drops: bool,
    services: Arc<platform::host::WindowServices>,
    document: Document,
    events: EventSink,
    reporter: ErrorReporter,
    /// DevTools' drag interception state shared with the document loop.
    #[cfg(feature = "cdp")]
    devtools_drag: Rc<RefCell<crate::controller::devtools_drag::DevToolsDragShared>>,
}

fn loading_wake_callback(wake: TaskRunner<Command>) -> loader::network::URLWakeCallback {
    Arc::new(move || {
        // Resource and compilation completions are distinct networking/
        // worker tasks in Chromium. Page intentionally admits one loading
        // completion per task, so coalescing callbacks here can strand every
        // ready operation except the one that bounded turn happens to poll.
        let _ = wake.send(Command::Wake);
    })
}

impl WebViewClient for Client {
    fn ScriptTerminationSignal(&self) -> Option<Arc<AtomicBool>> {
        Some(self.reporter.terminate_script.clone())
    }
    fn DidDispatchClick(&mut self, source_document: u128, target_node_id: u64) {
        if self.controls {
            let _ = self.document_sender.send(Command::ClickActivated { source_document, target_node_id });
        }
    }
    fn DidEventHandlerChromeEffect(&mut self, effect: browser::page::EventHandlerChromeEffect) {
        (self.events)(self.document, Event::EventHandlerChrome(effect));
    }

    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<interaction::embedder::event_handler::NativeKeyboardModifiers, &'static str> {
        self.services.input.modifiers()
    }
    fn DidChangeValidationMessageVisibility(&mut self, event: browser::page::ValidationMessageVisibility) {
        (self.events)(self.document, Event::ValidationMessageVisibility(event));
    }
    fn DidChangeValidationMessage(&mut self, update: browser::page::ValidationMessageUpdate) {
        (self.events)(self.document, Event::ValidationMessage(update));
    }
    /// WebViewImpl::OpenPagePopup (web_view_impl.cc): the browser creates
    /// the popup widget for the content Page's InternalPopupMenu. Browser UI
    /// Pages (controls) own no select popups.
    fn OpenPopupMenu(&mut self, request: &interaction::embedder::popup::PopupMenuRequest) -> bool {
        if self.controls {
            return false;
        }
        (self.events)(self.document, Event::OpenPopupMenu(Arc::new(request.clone())));
        true
    }
    fn ClosePopupMenu(&mut self, document: u128, select: u64) {
        (self.events)(self.document, Event::ClosePopupMenu { document, select });
    }

    fn EnumerateDroppedDirectory(&self, request: browser::page::DirectoryEnumerationRequest) -> bool {
        let sender = self.document_sender.clone();
        let directory = request.directory.clone();
        directory.EnumerateDirectory(Box::new(move |files| {
            let _ = sender.send(Command::DirectoryFilesChosen(browser::page::DirectoryEnumerationResult {
                request,
                files,
            }));
        }));
        true
    }
    /// InspectorPageAgent::FileChooserOpened (inspector_page_agent.cc:
    /// 1902-1916): while DevTools intercepts the chooser,
    /// Page.fileChooserOpened is reported and the dialog suppressed (and
    /// cancelled when asked). Browser UI Pages are not inspected.
    #[cfg(feature = "cdp")]
    fn FileChooserOpened(
        &self,
        probe: browser::page::FileChooserOpenedProbe,
    ) -> interaction::embedder::file_chooser::FileChooserProbe {
        if self.controls {
            return Default::default();
        }
        // IdentifiersFactory::FrameId: "1" is the main frame, the frame
        // token names a child frame (Page.navigate's frameId).
        let frame_id = if probe.is_main_frame { "1".to_owned() } else { probe.frame.to_string() };
        let interception =
            self.inspector.report_file_chooser_opened(&frame_id, probe.multiple, Some(probe.input));
        interaction::embedder::file_chooser::FileChooserProbe {
            suppressed: interception.enabled,
            canceled: interception.cancel,
        }
    }
    /// InspectorPageAgent::DidClearDocumentOfWindowObject
    /// (inspector_page_agent.cc): the Page.addScriptToEvaluateOnNewDocument
    /// scripts, for the main frame and child frames alike. Browser UI Pages
    /// are not inspected.
    #[cfg(feature = "cdp")]
    fn ScriptsToEvaluateOnNewDocument(
        &self,
        _frame: u64,
        _is_main_frame: bool,
    ) -> Vec<browser::page::ScriptToEvaluateOnNewDocument> {
        if self.controls {
            return Vec::new();
        }
        self.inspector
            .scripts_to_evaluate_on_new_document()
            .into_iter()
            .map(|script| browser::page::ScriptToEvaluateOnNewDocument {
                identifier: script.identifier,
                source: script.source,
                world_name: script.world_name,
            })
            .collect()
    }
    /// WebContentsDelegate::RunFileChooser → FileSelectHelper: the platform
    /// dialog runs off the document sequence (`crate::controller::file_chooser`).
    /// Browser UI Pages own no file inputs that open choosers.
    fn RunFileChooser(&self, request: browser::page::RunFileChooserRequest) -> bool {
        if self.controls {
            return false;
        }
        crate::controller::file_chooser::run(request, &self.services, self.document_sender.clone());
        true
    }
    /// WebContentsDelegate::OpenColorChooser: the host's color chooser runs
    /// off the document sequence (`crate::controller::color_chooser`), or DevTools
    /// holds it. Browser UI Pages own no color inputs that open choosers.
    fn RunColorChooser(&self, request: browser::page::RunColorChooserRequest) -> bool {
        if self.controls {
            return false;
        }
        crate::controller::color_chooser::run(
            request,
            &self.services,
            self.document_sender.clone(),
            #[cfg(feature = "cdp")]
            &self.inspector,
        );
        true
    }
    fn StartSystemDrag(
        &self,
        request: interaction::embedder::drag::SystemDragRequest,
    ) -> interaction::embedder::drag::SystemDragSupport {
        use interaction::embedder::drag::SystemDragSupport;
        let support = self
            .services
            .drag_support
            .as_ref()
            .map_or(SystemDragSupport::Unsupported, |support| support(&request));
        if support == SystemDragSupport::Supported {
            (self.events)(
                self.document,
                Event::StartSystemDrag(platform::host::drag::Start {
                    document: self.document,
                    request: Arc::new(request),
                    origin: (0., 0.),
                    reply: {
                        let sender = self.document_sender.clone();
                        Arc::new(move |result| {
                            let _ = sender.send(Command::SystemDragEnded(result));
                        })
                    },
                }),
            );
            return support;
        }
        // Without a native drag window every mouse press reaches this Page
        // through the DevTools protocol: InputHandler::StartDragging
        // intercepts a drag its mouse press started (input_handler.cc:
        // 1583-1590) and emulates it (crate::controller::devtools_drag).
        #[cfg(feature = "cdp")]
        if self.services.drag_support.is_none() && self.devtools_drag.borrow_mut().Intercept(request) {
            return SystemDragSupport::Supported;
        }
        SystemDragSupport::Unsupported
    }
    fn DidAutoscroll(&mut self, effect: interaction::embedder::event_handler::AutoscrollHostEffect) {
        (self.events)(self.document, Event::Autoscroll(effect));
    }
    fn DidChangeTopFixedColor(&mut self, color: Option<foundation::Color>) {
        (self.events)(self.document, Event::TopFixedColor(color.map(|c| c.Rgb())));
    }
    fn DidChangeCursor(&mut self, cursor: interaction::output::Cursor) {
        (self.events)(self.document, Event::CursorChanged(cursor));
    }
    fn AcceptsLoadDrops(&self) -> bool {
        self.accepts_load_drops
    }
    fn DidRequestAuxiliaryNavigationTarget(
        &mut self,
        request: &browser::page::AuxiliaryNavigationTargetRequest,
    ) {
        (self.events)(self.document, Event::AuxiliaryNavigationTarget(request.clone()));
    }
    fn DidPresentFrame(&mut self, frame: &browser::page::PageFrame, artifact: &browser::page::PaintArtifact) {
        browser_tracing::instant(
            "paint",
            "DocumentPaintArtifact",
            &[
                ("tab_id", self.document.0 as f64),
                ("document_generation", self.document.1 as f64),
                ("content_sequence", frame.sequence as f64),
                ("content_recording_revision", frame.recording_revision as f64),
                ("display_items", artifact.items.len() as f64),
            ],
        );
    }
}
impl WebLocalFrameClient for Client {
    /// PermissionControllerImpl: a DevTools permission override for the
    /// origin decides; otherwise ClipboardPermissionContext grants a
    /// sanitized write made with a user gesture.
    #[cfg(feature = "cdp")]
    fn ClipboardPermissionGranted(&self, origin: &str, write: bool, has_user_gesture: bool) -> bool {
        let read_write = self.inspector.permission_override(origin, "clipboardReadWrite");
        if !write {
            return read_write == Some(true);
        }
        match self.inspector.permission_override(origin, "clipboardSanitizedWrite") {
            Some(granted) => granted || read_write == Some(true),
            None => read_write == Some(true) || has_user_gesture,
        }
    }
    fn CaptureMouseEventsToWidget(&mut self, capture: bool) {
        (self.events)(self.document, Event::CaptureMouseEventsToWidget(capture));
    }
    fn ReadPrimarySelection(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.services.clipboard.ReadPrimarySelection()
    }
    fn ReadClipboard(
        &self,
    ) -> Result<
        interaction::embedder::editing::PrimaryClipboardSnapshot,
        interaction::embedder::editing::ClipboardHostError,
    > {
        self.services.clipboard.ReadClipboard()
    }
    fn WriteClipboard(
        &self,
        snapshot: &interaction::embedder::editing::PrimaryClipboardSnapshot,
    ) -> Result<(), interaction::embedder::editing::ClipboardHostError> {
        self.services.clipboard.WriteClipboard(snapshot)
    }
    fn DidRequestDropNavigation(&mut self, request: &browser::page::DropNavigationRequest) {
        (self.events)(self.document, Event::DropNavigate(request.clone()));
    }
    fn DidRequestNavigation(&mut self, request: &browser::page::NavigationRequest) {
        (self.events)(self.document, Event::Navigate(request.clone()));
    }
    fn DidRequestHistoryNavigation(&mut self, delta: i32) {
        (self.events)(self.document, Event::HistoryNavigation(delta));
    }
    fn DidCommit(&mut self, url: &str) {
        if !url.starts_with("data:") {
            *self.reporter.url.lock().unwrap() = url.into();
        }
    }
    #[cfg(feature = "cdp")]
    fn DidInstallFrame(
        &mut self,
        id: u64,
        parent: Option<u64>,
        url: &str,
        name: &[u16],
        mime: String,
        navigation: Option<std::time::Instant>,
    ) {
        // DidCreateNewDocument also runs for a JavaScript URL replacement
        // (render_frame_impl.cc:4201–4219). Retire the old document's node
        // and Runtime handles before publishing the new execution context.
        if parent.is_none() {
            self.agents.document_updated(&self.inspector);
        }
        if self.controls || self.document.0 == crate::mount::MOUNTED {
            return;
        }
        self.inspector.frame_committed(crate::inspection::FrameInfo {
            id,
            parent,
            url: url.into(),
            name: String::from_utf16_lossy(name),
            mime,
            loader: navigation.map(|at| browser_tracing::timeline::navigation_id(id, at)).unwrap_or_default(),
            origin: url::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default(),
        });
    }
    #[cfg(feature = "cdp")]
    fn DidRemoveFrame(&mut self, id: u64) {
        self.inspector.frame_removed(id);
    }
    #[cfg(feature = "cdp")]
    fn DidDOMContentLoaded(&mut self) {
        self.inspector.dom_content_loaded();
    }
    fn DocumentGeneration(&self) -> Option<u64> {
        Some(self.document.1)
    }
    fn DidCommitSameDocument(&mut self, url: &str) {
        if !url.starts_with("data:") {
            *self.reporter.url.lock().unwrap() = url.into();
        }
        #[cfg(feature = "cdp")]
        self.inspector.within_document(url);
    }
    fn DidCommitHistory(
        &mut self,
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    ) {
        (self.events)(self.document, Event::HistoryCommitted { item, load_type });
    }
    fn DidUpdateHistoryState(&mut self, item: Arc<navigation_history::HistoryItemSnapshot>) {
        (self.events)(self.document, Event::HistoryStateUpdated(item));
    }
    fn DidCommitChildHistory(
        &mut self,
        item: Arc<navigation_history::HistoryItemSnapshot>,
        load_type: navigation_history::FrameLoadType,
    ) {
        (self.events)(self.document, Event::ChildHistoryCommitted { item, load_type });
    }
    fn DidFinishLoad(&mut self) {
        #[cfg(feature = "cdp")]
        self.inspector.load_event_fired();
    }
    fn DidFail(&mut self, message: &str) {
        // A script interrupted during document loading can unwind here too.
        if self.reporter.terminate_script.load(Ordering::Acquire) {
            return;
        }
        self.reporter.emit(self.reporter.event("navigation", "error", message.into(), None));
    }
    fn DidFailResource(&mut self, url: &str, message: &str) {
        // A failed subresource is reported only as a network-source error
        // ConsoleMessage: FrameConsole::ReportResourceResponseReceived
        // (frame_console.cc:102-119) for an HTTP status >= 400, whose text
        // the ResourceLoader already carries, and FrameConsole::DidFailLoading
        // (frame_console.cc:121-155) otherwise: "Failed to load resource"
        // plus the error's description, never for a cancellation.
        if message == "resource load cancelled" {
            return;
        }
        let text = if message.starts_with("Failed to load resource") {
            message.to_owned()
        } else if message.is_empty() {
            "Failed to load resource".to_owned()
        } else {
            format!("Failed to load resource: {message}")
        };
        #[cfg(feature = "cdp")]
        self.inspector.report_log("network", &text, url);
        self.reporter.console_message("network", "error", text, Some(url.into()));
    }
    #[cfg(feature = "cdp")]
    fn DidChangeDOM(&self, document: browser::page::inspector::InspectorTree<'_>, mutation: &dom::dom_mutation::DOMMutation) {
        if self.inspector.enabled(crate::inspection::Domain::Dom) {
            crate::controller::devtools_host::document::mutation(
                &self.agents,
                &self.inspector,
                document,
                mutation,
            );
        }
    }
    #[cfg(feature = "cdp")]
    fn ResourceObserver(&self) -> Option<Rc<dyn browser::browser_context::ResourceObserver>> {
        if self.controls || self.document.0 == crate::mount::MOUNTED {
            return None;
        }
        Some(Rc::new(crate::controller::devtools_host::network::Observer(self.inspector.clone())))
    }
    #[cfg(feature = "cdp")]
    fn ConsoleSink(&self) -> Option<javascript::javascript_runtime::ConsoleSink> {
        if self.controls || self.document.0 == crate::mount::MOUNTED {
            return None;
        }
        Some(crate::controller::devtools_host::runtime::console(&self.inspector))
    }
    fn DidReportScriptError(&mut self, error: &javascript::javascript_runtime::JavaScriptException) {
        // An interrupt while unwinding a closed Page is not a script error
        // for the next document or its inspector.
        if self.reporter.terminate_script.load(Ordering::Acquire) {
            return;
        }
        #[cfg(feature = "cdp")]
        self.inspector.report_exception(
            &error.message,
            &error.source_name,
            error.line.saturating_sub(1),
            error.column.saturating_sub(1),
            &error.stack,
        );
        let mut event = self.reporter.event(
            "script",
            "exception",
            error.message.clone(),
            Some(error.source_name.clone()),
        );
        event.stack = (!error.stack.is_empty()).then(|| error.stack.clone());
        self.reporter.emit(event);
    }
}
/// InspectorDOMAgent::setFileInputFiles (inspector_dom_agent.cc:1789-1811)
/// on this Page: the node is a DOM node id of the frame's current Document
/// or, as a Rechrom extension, the `id` attribute of a main-frame element.
/// A webkitdirectory input's directory is enumerated off this sequence and
/// applied when the enumeration returns.
#[cfg(feature = "cdp")]
fn set_file_input_files(
    services: &platform::host::WindowServices,
    page: &mut Page,
    request: crate::inspection::FileInputFiles,
    wake: &TaskRunner<Command>,
) -> Result<(), String> {
    let (frame, input) = match (request.backend_node_id, &request.element_id) {
        (Some(node), _) => (request.frame_id, node),
        (None, Some(id)) => {
            (None, crate::controller::page_dom::find_id(page, id).ok_or("Could not find node with given id")?)
        }
        (None, None) => return Err("Either backendNodeId or elementId must be specified".into()),
    };
    match page.SetFileInputFiles(frame, input, request.files).map_err(|error| error.to_string())? {
        browser::page::SetFileInputFilesOutcome::Done => Ok(()),
        browser::page::SetFileInputFilesOutcome::NotFileInput => {
            Err("Node is not a file input element".into())
        }
        browser::page::SetFileInputFilesOutcome::EnumerateDirectory { directory } => {
            crate::controller::file_chooser::enumerate_for_input(
                services,
                frame,
                input,
                directory,
                wake.clone(),
            );
            Ok(())
        }
    }
}

fn apply_patch(
    page: &mut Page,
    controls: &mut crate::controller::chrome::controls::Controls,
    window: &Window,
    params: &Params,
    patch: &Patch,
    wake: &TaskRunner<Command>,
) -> io::Result<bool> {
    let id: &str = match patch {
        Patch::SubtreeRetired => return Ok(true),
        Patch::InstallHost(host) => {
            // This capability comes exclusively from the mount request. A
            // matching HTML tag in a tab or subframe cannot acquire it.
            if params.document.0 != crate::mount::MOUNTED || !window.scripting(params) {
                return Err(io::Error::other("mounted host requires scripting"));
            }
            // Never register against the initial empty document.
            if !page.HasCommittedDocument() {
                return Ok(false);
            }
            let host = host.clone();
            let wake = wake.clone();
            let document = page.Query().DocumentVersion().0;
            page.Apply(PageHostInput::RegisterNativeScript("rechrom-host", move |window| {
                let port = window
                    .document()
                    .get_element_by_id("rechrom-message")
                    .ok_or_else(|| io::Error::other("missing mounted page message port"))?;
                let input = port.clone();
                port.add_event_listener("rechrom-message", move |_| {
                    if let Some(message) = input.value() {
                        host(&message);
                    }
                })?;
                wake.send(Command::MountedHostReady(document))
                    .map_err(|_| io::Error::other("mounted document stopped"))
            }))?;
            return Ok(true);
        }
        Patch::Panel(model) => {
            // Installation belongs to the trusted WebContents patch below.
            // Keep the script's DOM writes in this single root revision.
            let Some(changes) = controls.contents.as_ref().and_then(|c| c.panel_changed(model.clone())) else {
                return Ok(false);
            };
            for change in changes {
                if !apply_patch(page, controls, window, params, &change, wake)? {
                    return Err(io::Error::other("missing browser panel element"));
                }
            }
            return Ok(true);
        }
        Patch::WebContents { target, binding } => {
            if !params.controls || params.document != crate::controller::TOOLBAR {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "not the browser Page"));
            }
            if controls.contents.is_none() {
                let Some(element) = crate::controller::page_dom::find_web_contents(page, "content") else {
                    return Ok(false);
                };
                controls.contents = Some(web_contents::WebContentsElement::install(
                    page, element, *target, window.events.clone(),
                )?);
            }
            return controls.contents.as_ref().unwrap().update(page, *target, *binding);
        }
        Patch::MountedSurface { element, page_id, surface } => {
            // An old surface publication can race a rebind. Only the root
            // document may resolve page attributes against this window.
            if params.document == crate::controller::TOOLBAR && params.controls {
                if let Some(node) = crate::controller::page_dom::find_web_contents(page, element) {
                    if web_contents::WebContentsElement::page_id(page, node) == Some(*page_id) {
                        page.Apply(PageHostInput::EmbeddedSurface(node, *surface))?;
                    }
                }
            }
            return Ok(true);
        }
        Patch::Embed { id, surface } => {
            let Some(element) = crate::controller::page_dom::find_web_contents(page, id) else {
                return Ok(false);
            };
            page.Apply(PageHostInput::EmbeddedSurface(element, *surface))?;
            return Ok(true);
        }
        Patch::Image { id, .. }
        | Patch::Attribute { id, .. }
        | Patch::AppendHtml { id, .. }
        | Patch::AppendChild { id, .. }
        | Patch::Html { id, .. }
        | Patch::Text { id, .. }
        | Patch::Focus { id } => id,
        Patch::Omnibox(_) | Patch::FocusAddress | Patch::BlurAddress => "address",
    };
    let Some(target) = find_id(page, id) else {
        return Ok(false);
    };
    // The initial document can already contain #address before the first
    // paint. Dispatch would suppress its focus event until that paint.
    if matches!(patch, Patch::Omnibox(_) | Patch::FocusAddress | Patch::BlurAddress)
        && !page.HasPresentedFrame()
    {
        return Ok(false);
    }
    if let Patch::Attribute { name, value, .. } = patch {
        if page.Query().Node(target, |node| node.Attribute(name) == value.as_deref()) == Some(true) {
            return Ok(true);
        }
    }
    let (mutation_type, name, value) = match patch {
        Patch::Attribute { name, value, .. } => (
            if value.is_some() { DOMMutationType::kSetAttribute } else { DOMMutationType::kRemoveAttribute },
            name.clone(),
            value.clone().unwrap_or_default(),
        ),
        Patch::SubtreeRetired
        | Patch::InstallHost(_)
        | Patch::Panel(_)
        | Patch::WebContents { .. }
        | Patch::Embed { .. }
        | Patch::MountedSurface { .. } => unreachable!(),
        Patch::Image { source, bitmap, .. } => {
            page.Apply(PageHostInput::EmbeddedImage(source, bitmap))?;
            return Ok(true);
        }
        Patch::AppendHtml { value, .. } => {
            page.Apply(PageHostInput::DocumentMutation(DOMMutation {
                mutation_type: DOMMutationType::kInsertAdjacentHTML,
                target_node_id: target,
                source_node_id: target,
                value: value.clone(),
                ..Default::default()
            }))?;
            return Ok(true);
        }
        Patch::AppendChild { child, .. } => {
            let Some(child_node_id) = find_id(page, child) else {
                return Ok(false);
            };
            page.Apply(PageHostInput::DocumentMutation(DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: target,
                child_node_id,
                ..Default::default()
            }))?;
            return Ok(true);
        }
        Patch::Html { value, .. } => (DOMMutationType::kSetInnerHTML, String::new(), value.clone()),
        Patch::Text { value, .. } => (DOMMutationType::kSetTextContent, String::new(), value.clone()),
        Patch::Omnibox(state) => {
            controls.omnibox.show(page, target, state)?;
            return Ok(true);
        }
        Patch::FocusAddress => {
            controls.omnibox.focus_all(page, target)?;
            return Ok(true);
        }
        Patch::BlurAddress => {
            controls.omnibox.blur(page, target)?;
            return Ok(true);
        }
        Patch::Focus { .. } => {
            if page.CurrentFrame().is_none() {
                return Ok(false);
            }
            page.Dispatch(&InputEvent::Focus(FocusEvent { target_node_id: target, ..Default::default() }))?;
            return Ok(true);
        }
    };
    // A plain label can update its Text node directly. Setting textContent
    // on the parent would detach and allocate a new child on each change.
    let target = if matches!(patch, Patch::Text { .. }) {
        page.Query().TextMutationTarget(target)
    } else {
        target
    };
    page.Apply(PageHostInput::DocumentMutation(DOMMutation {
        mutation_type,
        target_node_id: target,
        name,
        value,
        ..Default::default()
    }))?;
    Ok(true)
}

// All thread-affine dependencies are constructed and destroyed here on
// the selected main thread. Page::new remains independent of placement.
pub(super) fn run(
    page_allocator: browser::MemoryAllocator,
    window: Window,
    page_services: platform::host::PageServices,
    params: Params,
    receiver: mpsc::Receiver<Command>,
    wake: TaskRunner<Command>,
    source: Arc<FrameDemand>,
    reporter: ErrorReporter,
    impl_sender: TaskRunner<ImplCommand>,
) -> io::Result<impl FnMut() -> io::Result<Next>> {
    let mut viewport = params.viewport;
    let mut insets = params.insets;
    let layout_size = |viewport: Viewport, insets: PageInsets| layout::values::Size {
        width: viewport.logical_width(),
        height: f64::from(insets.viewport.layout_height(viewport.height)) / viewport.scale,
    };
    let mut text_settings = page_services.text.clone();
    let cursor_wake = wake.clone();
    let cursor_metrics_subscription = window.services.input.subscribe_cursor(
        Box::new(move |size| cursor_wake.send(Command::SystemCursorSize(size)).is_ok()),
        page_services.cursor_size,
    );
    #[cfg(feature = "cdp")]
    let devtools_drag_shared =
        Rc::new(RefCell::new(crate::controller::devtools_drag::DevToolsDragShared::default()));
    #[cfg(feature = "cdp")]
    let mut devtools_drag =
        crate::controller::devtools_drag::DevToolsDragController::new(devtools_drag_shared.clone());
    #[cfg(feature = "cdp")]
    let agents = Rc::new(DocumentTools::default());
    let client = Rc::new(RefCell::new(Client {
        document_sender: wake.clone(),
        controls: params.controls,
        accepts_load_drops: window.services.drag_support.is_some() && !params.controls,
        services: window.services.clone(),
        document: params.document,
        events: window.events.clone(),
        reporter,
        #[cfg(feature = "cdp")]
        inspector: params.inspector.clone(),
        #[cfg(feature = "cdp")]
        agents: agents.clone(),
        #[cfg(feature = "cdp")]
        devtools_drag: devtools_drag_shared,
    }));
    // Workers and loading completions post to the same document sequence.
    let document_wake = loading_wake_callback(wake.clone());
    let scripting = window.scripting(&params);
    let scripts = if scripting {
        browser::ScriptConfig::WithStackSize(browser_renderer::stack::VM)
    } else {
        browser::ScriptConfig::Disabled
    };
    let event_loop_owner = page_allocator.child("EventLoop");
    let config = browser::PageConfig {
        rendering: window.assembly.rendering(window.context.options.fonts.render, &page_allocator),
        allocator: Some(page_allocator),
        context: &window.context,
        platform: Some(&page_services),
        size: layout_size(viewport, insets),
        scale: viewport.scale,
        display: Some(platform::display::DisplayProperties {
            screen: params.screen,
            safe_area: insets.safe_area,
        }),
        preferences: browser::PagePreferences {
            // The trusted UI never inherits the tab's pinch or mobile layout policy.
            touch_zoom: window.preferences.touch_zoom && !params.controls,
            viewport_enabled: window.preferences.viewport_enabled && !params.controls,
            viewport_meta_enabled: window.preferences.viewport_meta_enabled && !params.controls,
            main_frame_clips_content: params.controls || window.preferences.main_frame_clips_content,
            ..window.preferences
        },
        scripts,
        client: Some(client),
        session_storage: params.session_storage.clone(),
        wake: Some(document_wake),
    };
    let mut page = Page::new(config)?;
    let _initial_frame = page.TraceFrameScope();
    // A top-level navigation may allocate a new document sequence after
    // Tracing.start enumerated the previous renderer.
    browser_tracing::timeline::instant(
        "__metadata",
        "thread_name",
        &|| browser_tracing::timeline::json!({"name":"CrRendererMain"}),
    );
    page.Apply(PageHostInput::ViewportInsets(insets.viewport))?;
    if scripting && std::env::var("RECHROM_DIAGNOSTIC_READ_AHEAD").as_deref() == Ok("1") {
        page.EnableDiagnosticReadAhead(true);
    }
    // The navigation's network request starts as soon as the Page's loader
    // exists, before the compositor and frame-source setup below: the
    // browser's NavigationRequest starts its fetch independently of renderer
    // setup (NavigationRequest::BeginNavigation -> NavigationURLLoader::
    // Start, content/browser/renderer_host/navigation_request.cc), and the
    // response only commits in a later task turn of this loop.
    page.NavigateRequest(&params.request)?;
    // LocalFrameView::BaseBackgroundColor is an embedding choice independent
    // of CSS. BrowserView paints the toolbar backdrop in its root Viz frame;
    // ordinary WebContents keep Page's default opaque white base.
    page.Apply(PageHostInput::ShouldPaintBaseBackgroundColor(!params.transparent))
        .expect("page host input");
    page.Apply(PageHostInput::ExternalCompositor(true)).expect("page host input");
    if let Some((router, filter)) = page.TouchInput() {
        impl_sender
            .send(ImplCommand::BindTouchInput(router, filter))
            .map_err(|_| io::Error::other("Page input executor stopped"))?;
    }
    // The main compositor half lives on this thread; ProxyMain posts its
    // tasks to the compositor thread and Start waits for ProxyImpl
    // (proxy_main.cc:898-914). Never wait here while holding a lock the
    // compositor thread needs.
    let to_impl = {
        let sender = Mutex::new(impl_sender.clone());
        browser::page::MainToImplQueue::Posting(Arc::new(move |task| {
            sender.lock().unwrap().send(ImplCommand::Proxy(task)).map_err(|mpsc::SendError(command)| {
                match command {
                    ImplCommand::Proxy(task) => task,
                    _ => unreachable!("posted Proxy task"),
                }
            })
        }))
    };
    // The document thread posts to this Page's compositor sequence. The
    // input-queue tasks enter the same ordered queue as ProxyMain's, at the
    // point Blink posts them (WidgetInputHandlerManager posting to the
    // compositor thread's default task runner, which LayerTreeHost was
    // created with: widget_base.cc:239-245, widget_input_handler_manager.cc:
    // 1250-1260).
    let compositor_task_runner = {
        let sender = Mutex::new(impl_sender.clone());
        browser::page::CompositorTaskRunner::Posting(Arc::new(move |task| {
            sender
                .lock()
                .unwrap()
                .send(CompositorThreadCommand(task))
                .map_err(|mpsc::SendError(command)| CompositorThreadTaskOf(command))
        }))
    };
    // The compositor thread's input-blocking runner
    // (CompositorThreadScheduler::InputTaskRunner(), kHighestPriority:
    // non_main_thread_scheduler_helper.cc:27-33). Its tasks cross the same
    // channel and enter the impl runner's input-blocking queue, which the
    // runner selects before its default queue.
    let compositor_input_blocking_task_runner = {
        let sender = Mutex::new(impl_sender.clone());
        browser::page::CompositorInputBlockingTaskRunner::Posting(Arc::new(move |task| {
            sender.lock().unwrap().send(ImplCommand::InputBlocking(task)).map_err(
                |mpsc::SendError(command)| match command {
                    ImplCommand::InputBlocking(task) => task,
                    _ => unreachable!("posted input-blocking task"),
                },
            )
        }))
    };
    page.StartExternalCompositor(
        viewport.width,
        viewport.height,
        viewport.scale,
        to_impl,
        compositor_task_runner,
        compositor_input_blocking_task_runner,
    )?;
    *source.animate.lock().unwrap() = page.CompositorAnimateRequests();
    page.Apply(PageHostInput::BeginFrameSource(Some(source.clone())))
        .expect("page host input");
    // LayerTreeHost's first commit request.
    page.Apply(PageHostInput::NeedsCompositorAnimate)?;
    let mut patches = VecDeque::new();
    let mut completed_patch_revisions = std::collections::BTreeSet::new();
    let mut ready_embedder_revision = 0u64;
    let mut applied_embedder_revision = 0u64;
    let mut retire_revision = None;
    let mut validation_bubble_size = None;
    // ProxyMain::BeginMainFrame count, the main-frame identity of
    // ContentFrameProvenance (Display waits for a fresh main frame).
    let mut main_frame_count = 0u64;
    // WebContents::begin_navigation already published the initial load.
    let mut status = PageStatus { loading: true, load_progress: 10, ..Default::default() };
    // (Document identity, DOM tree version) of the last reported title.
    let mut status_title_key: Option<(u128, u64)> = None;
    // Only tab WebContents install ContentFaviconDriver.
    let mut favicon = (!params.controls).then(crate::controller::favicon::FaviconHandler::default);
    let mut caret_feedback = None;
    let mut text_input_feedback = None;
    let mut last_memory_report: Option<Instant> = None;
    let mut controls = crate::controller::chrome::controls::Controls::default();
    let mut host_inputs = Vec::new();
    let mut press_discarded = false;
    let mut pending_resize_provenance: Option<ResizeProvenance> = None;
    let mut layout_resize = None;
    let mut reported_content_geometry = None;
    let mut reported_mounts = Vec::new();
    let mut copy_output_fence_pending = false;
    let mut queue = DocumentQueue::new_in(event_loop_owner);
    Ok(move || {
        // Keep the input subscription until this sequence is dropped.
        let _subscription = &cursor_metrics_subscription;
        let params = &params;
        let command = match queue.next(&receiver, page.NextTaskDeadline(Instant::now())) {
            Ok(command) => command,
            Err(next) => return Ok(next),
        };
        // Blink controller/blink_initializer.cc:104-110, WillProcessTask.
        browser::document_animation::NotifyAnimationTaskStart();
        // A drag DevTools intercepted during the previous turn starts once
        // that turn has returned (the StartDragging message arrives after the
        // renderer's input turn), before any later protocol input.
        #[cfg(feature = "cdp")]
        devtools_drag.StartInterceptedDrag(&mut page)?;
        let processing_main_frame = matches!(&command, Command::BeginMainFrame { .. });
        let frame_context = match &command {
            Command::BeginMainFrame { frame, .. } => browser_tracing::Context {
                source_id: frame.source_id,
                frame_id: frame.sequence_number,
                task_id: pending_resize_provenance.map_or(0, |resize| resize.id),
                ..Default::default()
            },
            Command::Resize(resize) => {
                browser_tracing::Context { task_id: resize.trace_id(), ..Default::default() }
            }
            _ => Default::default(),
        };
        let _scope = browser_tracing::scope(frame_context);
        let mut committed = false;
        let _frame = page.TraceFrameScope();
        let _run_task = browser_tracing::timeline::task();
        match command {
            Command::Stop => return Ok(Next::Stop),
            Command::PrepareNavigation { token } => {
                page.SaveHistoryState();
                (window.events)(params.document, Event::NavigationPrepared { token });
            }
            Command::CompleteAuxiliaryNavigationTarget { request_id, accepted } => {
                page.CompleteAuxiliaryNavigationTarget(request_id, accepted)
            }
            Command::TraverseHistory(entry) => {
                page.TraverseSessionHistory(entry.item, entry.state);
            }
            Command::SessionHistoryState(entry) => {
                page.Apply(PageHostInput::SessionHistoryState {
                    acknowledged: entry.item,
                    state: entry.state,
                })?;
            }
            Command::DirectoryFilesChosen(result) => {
                page.Apply(PageHostInput::DirectoryFilesChosen(result))?;
            }
            Command::FileChooserCompleted(completion) => {
                page.Apply(PageHostInput::FileChooserCompleted(completion))?;
            }
            Command::ColorChooserReplied(completion) => {
                page.Apply(PageHostInput::ColorChooserReplied(completion))?;
            }
            #[cfg(feature = "cdp")]
            Command::SetFileInputFiles { request, reply } => {
                let _task = browser_tracing::span("owner_task", "Page.SetFileInputFiles");
                let result = set_file_input_files(&window.services, &mut page, request, &wake);
                let _ = reply.send(result);
            }
            Command::FileInputDirectoryFiles { frame, input, result } => {
                page.Apply(PageHostInput::SetFileInputDirectoryFiles(frame, input, result))?;
            }
            Command::PopupMenuDidClose { document, select, close } => {
                page.Apply(PageHostInput::PopupMenuDidClose(document, select, close))?;
            }
            Command::SystemDragTarget { target, action } => {
                let result = page.TargetSystemDrag(
                    action,
                    target.position,
                    target.screen_position,
                    target.modifiers,
                    target.observed_at,
                );
                match result {
                    Ok(operation) => {
                        if target.feedback_generation.load(Ordering::Acquire) == target.request_token {
                            target.operation.store(operation.operation as u32, Ordering::Release);
                        }
                    }
                    Err(error) => {
                        if target.feedback_generation.load(Ordering::Acquire) == target.request_token {
                            target.operation.store(0, Ordering::Release);
                        }
                        return Err(error);
                    }
                }
            }
            Command::SystemDragEnded(completion) => {
                if completion.document == params.document {
                    let operation = match completion.outcome {
                        platform::host::drag::Outcome::Ended(operation) => operation,
                        platform::host::drag::Outcome::Cancelled
                        | platform::host::drag::Outcome::Failed(_) => {
                            interaction::mutation::DragOperation::None
                        }
                    };
                    if let platform::host::drag::Outcome::Failed(failure) = completion.outcome {
                        eprintln!(
                            "rechrom-native-drag-failed document={:?} reason={failure:?}",
                            completion.document
                        );
                    }
                    page.EndSystemDrag(
                        completion.pointer_id,
                        completion.position,
                        completion.screen_position,
                        completion.completed_at,
                        operation,
                    )?;
                }
            }
            Command::Wake => {
                page.RunTask()?;
            }
            #[cfg(test)]
            Command::TestTask(task) => task(),
            Command::Task => {
                page.RunTask()?;
            }
            Command::CollectLayoutHeap => {
                // cppgc::Sweeper::IncrementalSweepTask uses a 5 ms foreground
                // budget. User-blocking input/rendering is selected first;
                // native pointers and finalizers stay on this heap's owner.
                foundation::CollectLayoutHeapIncrementally(Duration::from_millis(5));
            }
            Command::CollectJavaScriptHeap => page.CollectJavaScriptGarbage(),
            Command::CopyOutputFence => {
                copy_output_fence_pending = true;
                source.request_begin_frame();
            }
            // ProxyMain::BeginMainFrame as one synchronous document task
            // (proxy_main.cc:174-580): compositor deltas, the Page lifecycle,
            // PaintArtifactCompositor::Update, UpdateLayers and WillCommit;
            // the commit or abort is posted to ProxyImpl. The artifact is
            // painted after this main frame's ApplyCompositorChanges, so it
            // cannot roll back a newer impl scroll.
            Command::BeginMainFrame { frame, state } => {
                let started = Instant::now();
                main_frame_count += 1;
                // WebFrameWidgetImpl finishes Blink's lifecycle inside the
                // BeginMainFrame; the browser-owned patch revision belongs to
                // the first lifecycle that consumed the mutation.
                let embedder_revision_changed = applied_embedder_revision != ready_embedder_revision;
                applied_embedder_revision = ready_embedder_revision;
                let result = page.RunExternalBeginMainFrame(
                    state,
                    frame.args,
                    viewport.width,
                    viewport.height,
                    viewport.scale,
                    &mut |_| {},
                )?;
                committed = matches!(result, browser::page::MainFrameResult::ReadyToCommit { .. });
                // The tab's document teardown collects on a different owner.
                // Wait for this document to drop the retired layout roots, then
                // let the existing low-priority queue service the request.
                if committed && retire_revision.is_some_and(|r| r <= applied_embedder_revision) {
                    retire_revision = None;
                    foundation::RequestLayoutHeapCollection();
                }
                let _finish_trace = browser_tracing::span("frame", "MainFrameCycle.Finish");
                if let Some(current) = page.CurrentFrame() {
                    let content = ContentFrameProvenance {
                        sequence: current.sequence,
                        recording_revision: current.recording_revision,
                        main_frame_epoch: main_frame_count,
                        compositor_scroll_sequence: current.compositor_scroll_sequence,
                        embedder_revision: applied_embedder_revision,
                        resize: pending_resize_provenance.take(),
                    };
                    let child_frames = page.TakeChildCompositorFrames();
                    // A new video Surface frame needs a parent frame to carry
                    // it into the window's Viz even when the main frame
                    // committed nothing (Chromium's Viz redraws on the child
                    // Surface's damage).
                    let has_child_frames = !child_frames.is_empty();
                    impl_sender
                        .send(ImplCommand::MainFrameFinished {
                            content,
                            child_frames,
                            input_scale: page.CompositorInputScale(),
                            redraw: !committed
                                && (embedder_revision_changed
                                    || has_child_frames
                                    || std::mem::take(&mut copy_output_fence_pending)),
                        })
                        .map_err(|_| io::Error::other("Page compositor executor stopped"))?;
                    copy_output_fence_pending = false;
                    // Layout can produce the first usable embedding box even
                    // when cc has no new layers to commit. Do not gate child
                    // creation or resizing on ReadyToCommit.
                    if params.document == crate::controller::TOOLBAR {
                        let content = web_contents::WebContentsElement::geometry(&page, viewport.scale);
                        let mounts = web_contents::WebContentsElement::mounts(&page, viewport.scale);
                        // A no-op patch can advance the toolbar frame's revision
                        // without changing geometry. Publish the matching scene
                        // too, or Display will keep waiting on the old revision.
                        if committed
                            || embedder_revision_changed
                            || content != reported_content_geometry
                            || mounts != reported_mounts
                            || layout_resize.is_some()
                        {
                            reported_content_geometry = content;
                            reported_mounts.clone_from(&mounts);
                            (window.events)(
                                params.document,
                                Event::BrowserLayout {
                                    viewport,
                                    content,
                                    mounts,
                                    regions: crate::controller::chrome::controls::input_regions(
                                        &page,
                                        viewport.scale,
                                        controls.contents.as_ref().and_then(|c| c.input_binding()),
                                    ),
                                    resize: layout_resize.take(),
                                },
                            );
                        }
                    }
                }
                if browser_tracing::enabled() {
                    browser_tracing::interval(
                        "frame",
                        "MainFrameCycle",
                        started,
                        Instant::now(),
                        &[
                            ("view_id", params.document.0 as f64),
                            ("main_frame_epoch", main_frame_count as f64),
                            ("committed", committed as u8 as f64),
                        ],
                    );
                }
            }
            Command::BindCompositorPresentationClock(clock) => {
                page.Apply(PageHostInput::PresentationClock(clock))?
            }
            Command::EventTimingDidSwap { requests, frame_token, swap_time } => {
                page.EventTimingDidSwap(requests, frame_token, swap_time)
            }
            Command::EventTimingDidNotSwap { requests, swap_time } => {
                page.EventTimingDidNotSwap(requests, swap_time)
            }
            Command::EventTimingDidPresent(feedback) => page.EventTimingDidPresent(feedback),
            Command::RestoreEvictedSurface => page.RestoreEvictedSurface()?,
            Command::Visibility { visible, changed_at } => {
                page.Apply(PageHostInput::Visibility(visible, changed_at))?;
            }
            Command::ClickActivated { source_document, target_node_id } => {
                if params.controls && page.Query().DocumentVersion().0 == source_document
                {
                    (window.events)(
                        params.document,
                        Event::ControlActivated { target: control_id(&page, target_node_id) },
                    );
                }
            }
            Command::Input { input, queued_at, samples } => {
                // InputHandler::DispatchMouseEvent hands a protocol mouse event
                // to its DragController first: during an intercepted drag the
                // moves and the release drive the drag instead of the page
                // (input_handler.cc:912-981).
                #[cfg(feature = "cdp")]
                if window.services.drag_support.is_none() {
                    if let InputEvent::Mouse(event) = &input {
                        if devtools_drag.HandleMouseEvent(&mut page, event, queued_at)? {
                            return Ok(Next::Again);
                        }
                    }
                }
                // WidgetInputHandlerManager::HandleInputEvent
                // (widget_input_handler_manager.cc:686-695) suppresses input
                // only while the widget defers its main frame / commits, i.e.
                // before the Document's first frame. CurrentFrame() is also
                // None while a DOM or style change has invalidated the
                // resident layout result; dropping input then lost the
                // keypress following a keydown (contenteditable Enter) and the
                // keyup following an edit. Page::Dispatch completes the
                // lifecycle before hit testing, as Blink's EventHandler runs
                // UpdateStyleAndLayout on demand.
                if !page.HasPresentedFrame() {
                    if matches!(&input,InputEvent::Mouse(e) if e.r#type==MouseEventType::kDown) {
                        press_discarded = true;
                    }
                    return Ok(Next::Again);
                }
                if press_discarded
                    && matches!(&input,InputEvent::Mouse(e) if matches!(e.r#type,MouseEventType::kUp|MouseEventType::kContextMenu))
                {
                    // Retain the discarded sequence through any platform
                    // context-menu notification; the next down starts a new one.
                    return Ok(Next::Again);
                }
                if matches!(&input,InputEvent::Mouse(e) if e.r#type==MouseEventType::kDown) {
                    press_discarded = false;
                }
                // WebInputEvent::IsWebInteractionEvent: the discrete events
                // whose response frame the scheduler waits for.
                let discrete_input = matches!(&input, InputEvent::Key(_))
                    || matches!(&input, InputEvent::Mouse(e)
                        if matches!(e.r#type, MouseEventType::kDown | MouseEventType::kUp));
                if !params.controls {
                    // Page owns Chromium's MainThreadEventQueue ordering. In
                    // particular, a non-coalescible mouse-up must flush the
                    // frame-aligned mouse-move that precedes it before the up
                    // is dispatched. Calling Dispatch here bypasses that
                    // barrier and collapses fast native drags to their press.
                    page.Apply(PageHostInput::FrameInput(input, queued_at, samples))?;
                } else {
                    let started = Instant::now();
                    if let Some(action) = controls.dispatch(&mut page, &input)? {
                        (window.events)(params.document, Event::Chrome(action));
                    }
                    browser_tracing::interval(
                        "input",
                        "InputQueue",
                        queued_at,
                        started,
                        &[("samples", samples as f64), ("frame_aligned", 0.0)],
                    );
                    if browser_tracing::enabled() {
                        browser_tracing::interval(
                            "input",
                            "InputDispatch",
                            started,
                            Instant::now(),
                            &[("samples", samples as f64), ("frame_aligned", 0.0)],
                        );
                    }
                }
                // MainThreadSchedulerImpl::DidHandleInputEventOnMainThread
                // (is_frame_expected) and OnTaskCompleted for the input task:
                // the deferrable task queues wait for the response frame
                // (main_thread_scheduler_impl.cc:1489-1495,2840-2846;
                // user_model.h kDiscreteInputResponseDeadline).
                if discrete_input && page.RequestedMainFramePending() {
                    queue.scheduler.wait_for_input_response(Instant::now());
                }
            }
            Command::ExternalWheel { document_generation, wheel, queued_at, samples, effects } => {
                if document_generation != page.InputDocumentGeneration() {
                    page.DiscardWheelForDetachedDocument(&wheel)?;
                } else {
                    page.FindScrollTargetsOnMainThread(effects)?;
                    page.Apply(PageHostInput::FrameInput(InputEvent::Wheel(wheel), queued_at, samples))?;
                }
            }
            Command::ExternalCanonicalWheel { document_generation, event, wheel, queued_at, effects } => {
                if document_generation != page.InputDocumentGeneration() {
                    page.DiscardWheelForDetachedDocument(&wheel)?;
                } else {
                    page.FindScrollTargetsOnMainThread(effects)?;
                    let packet = interaction::input_events::OwnedInputPacket::FromCanonical(
                        ConvertedWebInputEvent::Wheel(event),
                    );
                    page.Apply(PageHostInput::CanonicalFrameInput(InputEvent::Wheel(wheel), packet, queued_at, 1))?;
                }
            }
            Command::ExternalTouch { touch, packet, mut ack, queued_at, samples } => {
                browser_tracing::instant(
                    "input",
                    "Touch.Document",
                    &[("id", ack.unique_touch_event_id as f64)],
                );
                if ack.document_generation == page.InputDocumentGeneration() {
                    if page.HasPresentedFrame() {
                        if let (Some(request), TouchEventType::kStart, [point]) =
                            (touch.text_input_request, touch.r#type, touch.points.as_slice())
                        {
                            if let Some(target) = page.TextInputTargetAt(point.position) {
                                (window.events)(params.document, Event::TouchTextInput { request, target });
                            }
                        }
                        page.Apply(PageHostInput::CanonicalFrameInput(InputEvent::Touch(touch), packet, queued_at, samples))?;
                    } else if !touch.compositor_nonblocking {
                        // Suppressed input must still retire its gesture packet.
                        ack.consumed = true;
                        let _ = impl_sender.send(ImplCommand::TouchAck(ack));
                    }
                }
            }
            Command::ExternalGesture { document_generation, dispatch_id, gesture } => {
                if document_generation == page.InputDocumentGeneration() {
                    page.Apply(PageHostInput::BrowserGesture(gesture, dispatch_id, Instant::now()))?;
                } else {
                    let _ = impl_sender.send(ImplCommand::GestureAck {
                        dispatch_id,
                        result: InputEventResultState::kNoConsumerExists,
                    });
                }
            }
            Command::CompositorEffects { effects } => {
                page.FindScrollTargetsOnMainThread(effects)?;
            }
            // ProxyImpl -> ProxyMain (DidCompleteCommit, view-transition
            // results, ...).
            Command::ProxyMain(task) => page.RunCompositorImplTask(task)?,
            Command::Resize(resize) => {
                let started = Instant::now();
                let next = resize.viewport;
                // WebFrameWidgetImpl::ApplyVisualPropertiesSizing. Publish the
                // local safe area, visual viewport and layout size in one task.
                let resized = next != viewport
                    || resize.insets.viewport.layout_height(next.height)
                        != insets.viewport.layout_height(viewport.height);
                if insets.safe_area != resize.insets.safe_area {
                    page.Apply(PageHostInput::SafeAreaInsets(
                        resize.insets.safe_area.unwrap_or_default(),
                    ))?;
                }
                if insets.viewport != resize.insets.viewport {
                    page.Apply(PageHostInput::ViewportInsets(resize.insets.viewport))?;
                }
                insets = resize.insets;
                if resized {
                    layout_resize = Some(resize);
                    browser_tracing::interval(
                        "resize",
                        "ResizeDocumentQueue",
                        resize.queued_at,
                        started,
                        &[("samples", resize.samples as f64)],
                    );
                    let mut trace = browser_tracing::span("resize", "Page.ResizeViewport");
                    trace.set("samples", resize.samples as f64);
                    trace.set("width", next.width as f64);
                    trace.set("height", next.height as f64);
                    trace.set("device_scale", next.scale);
                    viewport = next;
                    let size = layout_size(viewport, insets);
                    page.Apply(PageHostInput::ResizeViewport(size.width, size.height, viewport.scale))?;
                    let provenance = ResizeProvenance {
                        id: resize.trace_id(),
                        queued_at: resize.queued_at,
                        samples: resize.samples,
                    };
                    if let Some(pending) = &mut pending_resize_provenance {
                        pending.merge(provenance);
                    } else {
                        pending_resize_provenance = Some(provenance);
                    }
                }
            }
            Command::InteractionTextSettings(settings) => {
                if settings != text_settings {
                    text_settings = settings.clone();
                    page.Apply(PageHostInput::TextPreferences(settings))?;
                }
            }
            Command::ContextMenuWidgetGeometry(geometry) => {
                page.Apply(PageHostInput::ContextMenuWidgetGeometry(geometry))?;
            }
            Command::ScreenInfo(screen) => {
                page.Apply(PageHostInput::ScreenInfo(screen))?;
            }
            Command::SystemCursorSize(size) => page.Apply(size.into())?,
            Command::ResizeTask => unreachable!("DocumentQueue resolves resize tasks"),
            Command::SelectionHandle(edit) => {
                page.Apply(PageHostInput::SelectionHandle(edit))?;
            }
            Command::Active(active) => {
                page.Apply(PageHostInput::Active(active))?;
                // TextInputManager switches its active widget even if the new
                // widget's cached state (including None) has not changed.
                if active {
                    text_input_feedback = None;
                }
            }
            Command::Patch(batch) => patches.extend(batch),
            Command::MountedHostReady(document) => {
                // An intervening navigation must not expose the previous host.
                if page.Query().DocumentVersion().0 == document {
                    let owner = page.memory_allocator().id().map(|id| id.to_string()).unwrap_or_default();
                    page.Evaluate(&format!("globalThis.RechromHost.ready({owner})"), "browser:host-ready")?;
                }
            }
            Command::BrowserHost(input) => {
                if params.controls && params.document == crate::controller::TOOLBAR {
                    host_inputs.push(input);
                }
            }
            #[cfg(any(feature = "devtools-panel", feature = "memory-panel"))]
            Command::HostMessage(message) => {
                if params.document.0 == crate::mount::MOUNTED {
                    // Pass a string literal, never evaluate protocol data as code.
                    let encoded = serde_json::to_string(&message)?;
                    page.Evaluate(
                        &format!("globalThis.RechromHost.receive({encoded})"),
                        "browser:host-message",
                    )?;
                }
            }
            Command::StopLoading => page.StopLoading(),
            #[cfg(feature = "cdp")]
            Command::Inspect { command, reply } => {
                #[cfg(not(target_arch = "wasm32"))]
                let _ = reply.send(agents.dispatch_cdp_document(&mut page, &params.inspector, command));
                #[cfg(target_arch = "wasm32")]
                if reply.send(Ok(())).is_ok() {
                    agents.serve(&mut page, command);
                }
            }
            Command::EvaluateInAllFrames { source, reply } => {
                let _task = browser_tracing::span("owner_task", "Page.EvaluateInAllFrames");
                let result = page.EvaluateInAllFramesForInspector(&source).map_err(|e| e.to_string());
                let _ = reply.send(result);
            }
        }
        #[cfg(feature = "cdp")]
        agents.after_task(
            &mut page,
            &params.inspector,
            !params.controls && params.document.0 != crate::mount::MOUNTED,
        );
        let count = patches.len();
        let mut visual_change = false;
        for _ in 0..count {
            let (revision, patch) = patches.pop_front().unwrap();
            if apply_patch(&mut page, &mut controls, &window, params, &patch, &wake)? {
                if let Some(revision) = revision {
                    if matches!(patch, Patch::SubtreeRetired) {
                        retire_revision = retire_revision.max(Some(revision));
                    }
                    completed_patch_revisions.insert(revision);
                } else {
                    visual_change = true;
                }
            } else {
                patches.push_back((revision, patch));
            }
        }
        // A host can post as soon as the window attaches, before the parser
        // reaches the controls script. Deliver in order without forcing paint.
        if let Some(contents) = &controls.contents {
            contents.dispatch_pending(&mut host_inputs);
        }
        let previous_ready_embedder_revision = ready_embedder_revision;
        while completed_patch_revisions.remove(&(ready_embedder_revision + 1)) {
            ready_embedder_revision += 1;
        }
        if visual_change || ready_embedder_revision != previous_ready_embedder_revision {
            // Browser UI state and the root scene are fenced by this revision.
            // A patch may be a semantic no-op (for example, clicking content
            // while the omnibox is already unfocused), so DOM invalidation is
            // not guaranteed to request a lifecycle update. Still run a main
            // frame: it publishes the resident artifact with the newly
            // consumed embedder revision and lets Display complete the root
            // commit. This is the Page-backed equivalent of Chromium's
            // browser-UI commit acknowledgement.
            source.request_begin_frame();
        }
        for event in page.TakeDispatchedFrameInputs() {
            let _scope = browser_tracing::scope(browser_tracing::Context {
                input_id: browser_tracing::instant_id(event.queued_at),
                ..Default::default()
            });
            let (kind, compositor_owned, compositor_nonblocking) = match &event.input {
                InputEvent::Wheel(wheel) => {
                    (1.0, wheel.compositor_owned as u8 as f64, wheel.compositor_nonblocking as u8 as f64)
                }
                _ => (0.0, 0.0, 0.0),
            };
            browser_tracing::interval(
                "input",
                "InputQueue",
                event.queued_at,
                event.dispatch_started,
                &[
                    ("samples", event.samples as f64),
                    ("frame_aligned", 1.0),
                    ("kind", kind),
                    ("compositor_owned", compositor_owned),
                    ("compositor_nonblocking", compositor_nonblocking),
                ],
            );
            browser_tracing::interval(
                "input",
                "InputDispatch",
                event.dispatch_started,
                event.dispatch_finished,
                &[
                    ("samples", event.samples as f64),
                    ("frame_aligned", 1.0),
                    ("kind", kind),
                    ("compositor_owned", compositor_owned),
                    ("compositor_nonblocking", compositor_nonblocking),
                ],
            );
        }
        if params.document.0 == super::overlays::VALIDATION {
            // Browser UI reads only its own resident Layout result. The
            // embedding routes this small immutable size back to the overlay
            // owner; neither document reaches into the other's engine.
            if let Some(control) = find_id(&page, "container") {
                let size = page.Query().FirstClientSize(control);
                if let Some((width, height)) =
                    size.filter(|size| Some(*size) != validation_bubble_size && size.0 > 0.0 && size.1 > 0.0)
                {
                    validation_bubble_size = Some((width, height));
                    (window.events)(params.document, Event::ValidationBubbleSize { width, height });
                }
            }
        }
        // Drain every document turn, including input that makes no paint
        // changes. Requests precede the matching artifact on the impl queue.
        // Every independent Page uses its own route; root and embedded Page
        // domains never borrow another Page's mutable timing state.
        // A request from an ordinary task asks for its own main frame
        // (ProxyMain::SetNeedsAnimate); a rendering turn already answered one.
        send_event_timing_requests(&mut page, &impl_sender, !processing_main_frame)?;
        // ProgressTracker::ProgressCompleted (progress_tracker.cc:100-108)
        // reports the stop on the loading turn, even if the widget has never
        // committed a frame. Include the current title and URL on that edge.
        let loading = page.IsLoading();
        if !params.controls && status.load_progress < 90 && loading {
            let progress = page.EstimatedLoadProgress();
            if progress >= status.load_progress + 2 || progress == 90 {
                status.load_progress = progress;
                (window.events)(params.document, Event::LoadProgress(progress));
            }
        }
        let loading_changed = loading != status.loading;
        if committed || loading_changed {
            let url = page.URL();
            let title_key = page.Query().DocumentVersion();
            // Document::UpdateTitle (document.cc:2140-2200). Avoid a title
            // walk on unchanged frames and only publish changed metadata.
            let mut changed = loading_changed || url != status.location;
            if loading || changed || status_title_key != Some(title_key) {
                status_title_key = Some(title_key);
                let title = title(&page);
                if title != status.title {
                    // Publish the Page's own title on the document sequence.
                    // Trusted controls keep their embedder-supplied names.
                    if !params.controls {
                        let label = if title.is_empty() { &params.initial_title } else { &title };
                        page.memory_allocator().set_title(label);
                    }
                    changed = true;
                    status.title = title;
                }
            }
            if changed {
                status.location = url;
                status.loading = loading;
                (window.events)(
                    params.document,
                    Event::Status { url: status.location.clone(), title: status.title.clone(), loading },
                );
            }
        }
        if let Some(icon) = favicon.as_mut().and_then(|driver| driver.update(&page, viewport)) {
            (window.events)(params.document, Event::Favicon(icon));
        }
        // Page's document executor can run many resource and BeginFrame tasks
        // between native input events. Enqueue caret feedback only when its
        // value changes. Cursor updates arrive through PageClient::SetCursor.
        let mut next_text_input = page.TakeTextInputState();
        // Blink widget pixels to window DIPs, before adding the content origin.
        let next_caret = next_text_input.as_ref().and_then(|state| {
            let mut rect = page.TextInputBounds(state)?;
            rect.x /= viewport.scale;
            rect.y /= viewport.scale;
            rect.width /= viewport.scale;
            rect.height /= viewport.scale;
            Some(rect)
        });
        // WidgetBase::UpdateTextInputStateInternal (widget_base.cc:1300).
        // A repeat tap must reach the IME even when the caret didn't move.
        if next_text_input.as_ref().is_some_and(|s| s.show_ime_if_needed)
            || caret_feedback.as_ref() != Some(&next_caret)
            || text_input_feedback.as_ref() != Some(&next_text_input)
        {
            (window.events)(
                params.document,
                Event::Feedback { caret: next_caret, text_input: next_text_input.clone() },
            );
            caret_feedback = Some(next_caret);
            if let Some(state) = &mut next_text_input {
                state.show_ime_if_needed = false;
            }
            text_input_feedback = Some(next_text_input);
        }
        queue.scheduler.request_collections(
            foundation::IsLayoutHeapCollectionRequested(),
            page.JavaScriptGarbageCollectionRequested(),
        );
        // Keep the existing opt-in accounting on this Page's owner thread.
        // The independent host cannot synchronously inspect another Page's heaps.
        if crate::controller::protocol::memory_diagnostics_enabled()
            && last_memory_report.is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
        {
            last_memory_report = Some(Instant::now());
            eprintln!(
                "page-memory time_ns={} tab={} generation={} usage={:?}",
                crate::controller::protocol::diagnostic_time_ns(),
                params.document.0,
                params.document.1,
                page.MemoryDiagnostics()
            );
        }
        Ok(Next::Again)
    })
}
fn send_event_timing_requests(
    page: &mut Page,
    sender: &TaskRunner<ImplCommand>,
    request_main_frame: bool,
) -> io::Result<()> {
    let requests = page.TakeEventTimingPresentationRequests();
    if !requests.is_empty() {
        sender
            .send(ImplCommand::EventTimingRequests { requests })
            .map_err(|_| io::Error::other("Page compositor executor stopped"))?;
        if request_main_frame {
            page.Apply(PageHostInput::NeedsCompositorAnimate)?;
        }
    }
    Ok(())
}
fn title(page: &Page) -> String {
    // The window chrome shows at most 100 characters of the Page's title.
    page.Title().chars().take(100).collect()
}
#[cfg(test)]
mod queue_tests {
    use super::*;

    #[cfg(feature = "cdp")]
    #[test]
    fn rejected_file_input_reports_the_page_error() {
        let (reply, result) = mpsc::channel();
        let command = Command::SetFileInputFiles {
            request: crate::inspection::FileInputFiles {
                files: Vec::new(),
                backend_node_id: Some(1),
                frame_id: None,
                element_id: None,
            },
            reply,
        };
        command.reject("Page document executor disconnected".into());
        assert_eq!(
            result.try_recv().unwrap(),
            Err("Page document executor disconnected".into())
        );
    }

    #[test]
    fn queued_input_precedes_gc_even_behind_transport_wakes() {
        let (sender, receiver) = TaskRunner::test_channel();
        let mut queue = DocumentQueue::new();
        queue.post(Command::CollectLayoutHeap);
        sender.send(Command::Wake).unwrap();
        sender
            .send(Command::Input {
                input: InputEvent::Key(KeyEvent { key: "a".into(), ..Default::default() }),
                queued_at: Instant::now(),
                samples: 1,
            })
            .unwrap();
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Input { .. })));
        // The transport wake is its own ordinary task (it is never folded into
        // the queued Task), so both Normal tasks run before Background GC.
        let normal = [queue.next(&receiver, None).unwrap(), queue.next(&receiver, None).unwrap()];
        assert!(normal.iter().any(|c| matches!(c, Command::Task)));
        assert!(normal.iter().any(|c| matches!(c, Command::Wake)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::CollectLayoutHeap)));
    }

    #[test]
    fn each_resource_wake_retains_its_own_page_task() {
        let (sender, receiver) = TaskRunner::test_channel();
        let mut queue = DocumentQueue::new();
        sender.send(Command::Wake).unwrap();
        sender.send(Command::Wake).unwrap();

        // The initial bootstrap task remains first.  The two completion tasks
        // must both survive the mailbox drain because Page's loading budget
        // consumes at most one completion in each of them.
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Task)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
    }

    #[test]
    fn independent_loading_completions_survive_bootstrap_task() {
        let (sender, receiver) = TaskRunner::test_channel();
        let wake = loading_wake_callback(sender);
        let mut queue = DocumentQueue::new();

        // An image response and a module worker can become ready before the
        // owner selects either. They are independent Chromium tasks: the
        // unrelated bootstrap Task and the first bounded Page turn must not
        // consume the second completion's identity.
        wake();
        wake();
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Task)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
        assert!(matches!(queue.next(&receiver, None), Ok(Command::Wake)));
    }

    #[test]
    fn resize_tasks_coalesce_to_the_latest_viewport() {
        let (sender, receiver) = TaskRunner::test_channel();
        let mut queue = DocumentQueue::new();
        let started = Instant::now();
        for (sample, width) in [900, 901, 902].into_iter().enumerate() {
            sender
                .send(Command::Resize(ResizeRequest::new(
                    Viewport { toolbar_height: 0, toolbar_at_bottom: false, width, height: 700, scale: 1.0 },
                    started + Duration::from_millis(sample as u64),
                )))
                .unwrap();
        }
        let Ok(Command::Resize(resize)) = queue.next(&receiver, None) else {
            panic!("expected a coalesced resize");
        };
        assert_eq!(resize.viewport.width, 902);
        assert_eq!(resize.queued_at, started);
        assert_eq!(resize.samples, 3);
    }
}
