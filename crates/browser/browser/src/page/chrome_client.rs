//! ChromeClientImpl (core/page/chrome_client_impl.cc): the Page's one
//! ChromeClient, which every frame's Interaction reaches as
//! Page::GetChromeClient(). It answers only synchronous questions (system
//! drag, focus handoff, keyboard modifiers, the clipboard, localized select
//! text, accessibility and plugin facts, directory enumeration); the
//! notifications leave Interaction as `InteractionOutput`. A frame-scoped
//! request carries its frame, so a child frame reaches the same services as
//! the main frame.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/page/chrome_client.h,
//! core/page/chrome_client_impl.cc.
use super::*;
use interaction::embedder::frame::doors::{
    ClipboardAccessPolicy, ClipboardHostError, FocusType, InteractionTextSettings,
    PrimaryClipboardSnapshot, SystemDragRequest, SystemDragSupport,
};
use interaction::embedder::frame::InteractionFrameId;
use interaction::embedder::event_handler::AutoscrollHostEffect;
use interaction::output::ChromeEffect;

/// The Page's ChromeClient (ChromeClientImpl over the WebView client).
pub(crate) struct ChromeClientImpl {
    page: Weak<PageState>,
    /// The Page's popup and host task queue behind each frame's
    /// FrameScheduler (PagePopup / ChromeClient::ScheduleAnimation's task
    /// side; `popup_tasks.rs`).
    pub(super) popup_tasks: super::popup_tasks::PagePopupTasks,
    /// The platform kill ring the embedder installs (WebViewImpl's
    /// editing platform service).
    pub(super) kill_ring: RefCell<Option<Rc<dyn interaction::embedder::editing::KillRingPlatform>>>,
    /// The host file reader native File controls read through
    /// (ChromeClient::OpenFileChooser's reader).
    pub(super) native_file_reader: RefCell<Option<Arc<dyn fileapi::NativeFileReader>>>,
    /// The widget's screen geometry for context menus
    /// (ChromeClient::ShowContextMenu's screen info).
    pub(super) context_menu_widget_geometry:
        Cell<Option<interaction::embedder::event_handler::NativeContextMenuWidgetGeometry>>,
}

#[allow(non_snake_case)]
impl ChromeClientImpl {
    pub(crate) fn new(page: Weak<PageState>) -> Rc<Self> {
        Rc::new(Self {
            page,
            popup_tasks: Default::default(),
            kill_ring: RefCell::new(None),
            native_file_reader: RefCell::new(None),
            context_menu_widget_geometry: Cell::new(None),
        })
    }
    fn Page(&self) -> Option<Rc<PageState>> {
        self.page.upgrade()
    }
    /// The outermost frame's WebLocalFrameClient (the host's client), which
    /// carries the platform clipboard and keyboard state.
    fn MainWebClient(&self) -> Option<Rc<RefCell<dyn WebLocalFrameClient>>> {
        Some(self.Page()?.FrameTree().main_frame.WebClient())
    }
}

impl interaction::embedder::frame::doors::ChromeClient for ChromeClientImpl {
    /// ChromeClient::StartDragging → WebFrameWidgetImpl::StartDragging: the
    /// WebView client runs the platform drag session.
    fn StartDragging(
        &self,
        _frame: InteractionFrameId,
        request: SystemDragRequest,
    ) -> SystemDragSupport {
        let Some(page) = self.Page() else {
            return SystemDragSupport::Unsupported;
        };
        let result = page.view_client.borrow().StartSystemDrag(request);
        // WebFrameWidgetImpl::StartDragging (web_frame_widget_impl.cc:
        // 1476-1486) marks the widget as dragging; a host without a drag
        // session ends it at once (DragSourceSystemDragEnded), which the
        // DragController sees as Unsupported.
        page.widget
            .SetDoingDragAndDrop(result == SystemDragSupport::Supported);
        result
    }
    /// ChromeClientImpl::CanTakeFocus (chrome_client_impl.cc:343-349): outside
    /// web tests the browser can always take focus, so sequential navigation
    /// past either end of the Page clears focus and hands it to the browser
    /// (FocusController::AdvanceFocusInDocumentOrder, focus_controller.cc:
    /// 2150-2159) instead of wrapping.
    fn CanTakeFocus(&self, _direction: FocusType) -> bool {
        true
    }
    /// ChromeClientImpl::TakeFocus (chrome_client_impl.cc:351-354) →
    /// WebViewImpl::TakeFocus(type == kBackward).
    fn TakeFocus(&self, direction: FocusType) {
        let Some(page) = self.Page() else {
            return;
        };
        page.view_client
            .borrow()
            .TakeFocus(direction == FocusType::kBackward);
    }
    /// WebViewImpl's current keyboard modifiers (the platform's).
    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<interaction::embedder::event_handler::NativeKeyboardModifiers, &'static str> {
        let page = self.Page().ok_or("keyboard modifiers on a detached Page")?;
        let result = page.view_client.borrow().CurrentKeyboardModifiers();
        result
    }
    /// LocalFrame::GetContentSettingsClient of `frame`: its
    /// WebLocalFrameClient (a child's SubframeWebClient asks the host).
    fn ClipboardAccessPolicy(&self, frame: InteractionFrameId) -> ClipboardAccessPolicy {
        let Some(client) = self
            .Page()
            .and_then(|page| page.FrameTree().FrameOrMain(frame))
            .map(|frame| frame.WebClient())
        else {
            return Default::default();
        };
        let policy = client.borrow().ClipboardAccessPolicy();
        policy
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        let client = self.MainWebClient().ok_or(ClipboardHostError::Unavailable)?;
        let result = client.borrow().ReadClipboard();
        result
    }
    fn WriteClipboard(&self, snapshot: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError> {
        let client = self.MainWebClient().ok_or(ClipboardHostError::Unavailable)?;
        let result = client.borrow().WriteClipboard(snapshot);
        result
    }
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        let client = self.MainWebClient().ok_or(ClipboardHostError::Unavailable)?;
        let result = client.borrow().ReadPrimarySelection();
        result
    }
    /// Platform::QueryLocalizedString(IDS_FORM_SELECT_MENU_LIST_TEXT, count)
    /// through the WebView's locale.
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        let page = self.Page().expect("live select locale owner");
        let text = page.view_client.borrow().MultipleOptionsSelectedText(count);
        text
    }
    /// No embedder AXObjectCache is attached: Document::
    /// ExistingAXObjectCache() is null.
    fn HasExistingAXObjectCache(&self) -> bool {
        false
    }
    /// WebPluginContainerImpl::SupportsKeyboardFocus of the plugin `owner`
    /// hosts, when the Page knows one.
    fn PluginSupportsKeyboardFocus(&self, owner: dom::Node) -> Option<bool> {
        let page = self.Page()?;
        match page.plugins.LookupPlugin(owner) {
            crate::plugin_registry::PluginInstanceLookup::Unsupported => None,
        }
    }
    /// FileInputType's directory enumeration through the WebView client
    /// (the browser's FileSystem chooser): the request id is kept on the
    /// dropping frame's Document until the reply (`DirectoryFilesChosen`).
    fn EnumerateDroppedDirectory(
        &self,
        frame: InteractionFrameId,
        target: u64,
        directory: std::sync::Arc<fileapi::File>,
    ) -> bool {
        let Some(page) = self.Page() else {
            return false;
        };
        let Some(doc) = page
            .FrameTree()
            .FrameOrMain(frame)
            .and_then(|frame| frame.CurrentDocument())
        else {
            return false;
        };
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request_id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let document_identity = doc
            .document
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        doc.directory_drop_requests
            .borrow_mut()
            .insert(target, request_id);
        let accepted = page
            .view_client
            .borrow()
            .EnumerateDroppedDirectory(DirectoryEnumerationRequest {
                request_id,
                document_identity,
                target,
                directory,
            });
        if !accepted {
            doc.directory_drop_requests.borrow_mut().remove(&target);
        }
        accepted
    }
    /// Page::GetSettings's editing behavior and the platform UI locale, as
    /// the embedder installed them (`Page::SetInteractionTextSettings`).
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings> {
        let page = self.Page()?;
        let settings = page.settings.interaction_text_settings.borrow().clone();
        settings
    }
}

#[allow(non_snake_case)]
impl PageState {
    /// Page::GetChromeClient: the Page's one ChromeClientImpl.
    pub(crate) fn ChromeClient(&self) -> Rc<ChromeClientImpl> {
        self.chrome_client.clone()
    }
}

// The Page's ChromeClient output routing (ChromeClientImpl): the engine's
// ChromeClient effects reach the embedder's WebViewClient, and the form
// controls' validation requests reach the Page's ValidationMessageClient in
// Interaction.
#[allow(non_snake_case)]
impl PageState {
    /// The embedder side of the OutputUnit (ChromeClientImpl,
    /// LocalFrameClientImpl and the AXObjectCache owner). The default
    /// actions' outputs reach the host ChromeClient's form, popup and
    /// accessibility clients; every other ChromeClient effect goes to the
    /// host ChromeClient as it is.
    pub(super) fn ApplyChromeOutput(&self, effect: ChromeEffect) {
        match effect {
            ChromeEffect::DidChangeSelectionInSelectControl { document, select } => {
                self.view_client
                    .borrow_mut()
                    .DidChangeSelectionInSelectControl(document, select);
            }
            // No native popup menu, AXObjectCache or script form tool is
            // attached to this embedding, so these notifications have no
            // receiver (the source's null-client branches).
            ChromeEffect::UpdatePopupFromElement { .. }
            | ChromeEffect::ControlAccessibility { .. }
            | ChromeEffect::CancelActiveScriptTool { .. } => {}
            ChromeEffect::DidResetFormElement { document, form } => {
                self.view_client.borrow_mut().DidResetFormElement(document, form);
            }
            // LocalFrameClient::DidUpdateCurrentHistoryItem: the joint entry
            // is the main frame's item tree.
            ChromeEffect::DidUpdateCurrentHistoryItem { .. } => {
                use loader::LocalFrameClient as _;
                self.MainFrame().Client().DidUpdateCurrentHistoryItem();
            }
            // ListedElement's report: ValidationMessageClientImpl::
            // ShowValidationMessage / HideValidationMessage on the Page's
            // client, for the control's frame (any frame of the Page).
            ChromeEffect::ShowValidationMessage {
                document,
                anchor,
                message,
                sub_message,
            } => self
                .interaction_engine
                .Focus()
                .ValidationMessageClient()
                .ShowValidationMessage(document, anchor, &message, &sub_message),
            ChromeEffect::HideValidationMessage { document, anchor } => self
                .interaction_engine
                .Focus()
                .ValidationMessageClient()
                .HideValidationMessage(document, anchor),
            // ChromeClientImpl::AutoscrollStart / AutoscrollFling /
            // AutoscrollEnd and WebFrameWidgetImpl::
            // NotifyAutoscrollForSelectionInMainFrame: the widget host runs
            // the middle-click autoscroll UI.
            ChromeEffect::AutoscrollStart { position, .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollStart { position }),
            ChromeEffect::AutoscrollFling { velocity, .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollFling { velocity }),
            ChromeEffect::AutoscrollEnd { .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollEnd),
            ChromeEffect::AutoscrollForSelectionInMainFrame { active, .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollSelectionActive(active)),
            effect => self.view_client.borrow_mut().DidEventHandlerChromeEffect(effect),
        }
    }

    /// The Page's ValidationMessageClient overlay reaches the embedder's
    /// validation bubble and AXObjectCache notification (ChromeClient's
    /// validation-message popup).
    pub(super) fn InstallValidationMessageSink(self: &Rc<Self>) {
        let state = Rc::downgrade(self);
        self.interaction_engine
            .Focus()
            .ValidationMessageClient()
            .SetSink(Rc::new(move |output: interaction::embedder::focus::ValidationMessageOutput| {
                let Some(state) = state.upgrade() else {
                    return;
                };
                match output {
                    interaction::embedder::focus::ValidationMessageOutput::Update(update) => {
                        state.view_client.borrow_mut().DidChangeValidationMessage(update)
                    }
                    interaction::embedder::focus::ValidationMessageOutput::Visibility(event) => {
                        state
                            .view_client
                            .borrow_mut()
                            .DidChangeValidationMessageVisibility(event)
                    }
                }
            }));
    }
}
