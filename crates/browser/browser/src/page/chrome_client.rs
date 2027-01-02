//! ChromeClientImpl (core/page/chrome_client_impl.cc): the Page's one
//! ChromeClient, which every frame's Interaction reaches as
//! Page::GetChromeClient(). It answers only synchronous questions (system
//! drag, focus handoff, keyboard modifiers, the clipboard, localized select
//! text, accessibility and plugin facts, directory enumeration, the file
//! chooser queue, the open color chooser); the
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
    page: super::frame_api::WeakPage,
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
    /// WebViewImpl::page_popup_: the select popup the embedder shows for
    /// this Page now (one at a time, WebViewImpl::HasOpenedPopup).
    page_popup: RefCell<Option<Rc<ShownSelectPopup>>>,
    /// ChromeClientImpl::file_chooser_queue_ (chrome_client_impl.h): the
    /// FileChoosers OpenFileChooser queued; the front one is shown.
    pub(super) file_chooser_queue: RefCell<std::collections::VecDeque<RunFileChooserRequest>>,
    /// The color chooser the browser shows for this Page now
    /// (WebContentsImpl::color_chooser_holder_, web_contents_impl.cc:
    /// 9061-9086; one per WebContents).
    pub(super) color_chooser: RefCell<Option<RunColorChooserRequest>>,
}

/// chrome_client_impl.cc:855 kMaximumPendingFileChooseRequests.
#[allow(non_upper_case_globals)]
const kMaximumPendingFileChooseRequests: usize = 4;

/// The PagePopup WebViewImpl holds for an InternalPopupMenu: the frame and
/// select whose PagePopupClient hears its close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OpenPagePopup {
    pub(super) frame: InteractionFrameId,
    pub(super) document: u128,
    pub(super) select: u64,
}

/// Retain the request that was actually shown. The popup document is owned
/// by the embedder. No frame, layout view or DOM borrow survives the call.
struct ShownSelectPopup {
    owner: OpenPagePopup,
    request: interaction::embedder::popup::PopupMenuRequest,
    version: Cell<Option<(u64, u64)>>,
}

#[allow(non_snake_case)]
impl ChromeClientImpl {
    pub(super) fn PopupOwner(&self) -> Option<OpenPagePopup> {
        self.page_popup.borrow().as_ref().map(|shown| shown.owner)
    }

    pub(crate) fn new(page: super::frame_api::WeakPage) -> Rc<Self> {
        Rc::new(Self {
            page,
            popup_tasks: Default::default(),
            kill_ring: RefCell::new(None),
            native_file_reader: RefCell::new(None),
            context_menu_widget_geometry: Cell::new(None),
            page_popup: RefCell::new(None),
            file_chooser_queue: RefCell::new(Default::default()),
            color_chooser: RefCell::new(None),
        })
    }
    /// The open color chooser `chooser_id`, while it is the one shown.
    pub(super) fn ShownColorChooser(&self, chooser_id: u64) -> Option<RunColorChooserRequest> {
        self.color_chooser
            .borrow()
            .as_ref()
            .filter(|open| open.chooser_id == chooser_id)
            .cloned()
    }
    /// WebContentsImpl::DidEndColorChooser (web_contents_impl.cc:7566-7569):
    /// the chooser `chooser_id` closed; its holder is released.
    pub(super) fn DidEndColorChooser(&self, chooser_id: u64) {
        let mut open = self.color_chooser.borrow_mut();
        if open.as_ref().is_some_and(|open| open.chooser_id == chooser_id) {
            *open = None;
        }
    }
    /// FileChooser::OpenFileChooser (file_chooser.cc:76-93): the chooser's
    /// frame must still exist; the browser (WebView client) shows the
    /// dialog.
    fn ShowFileChooser(&self, request: &RunFileChooserRequest) -> bool {
        let Some(page) = self.Page() else {
            return false;
        };
        if page.FindFrame(request.frame).is_none() {
            return false;
        }
        let Ok(client) = page.view_client.try_borrow() else {
            return false;
        };
        client.RunFileChooser(request.clone())
    }
    /// ChromeClientImpl::DidCompleteFileChooser (chrome_client_impl.cc:
    /// 877-892): the front chooser `request_id` finished; show the next
    /// queued one, skipping those that cannot open.
    pub(super) fn DidCompleteFileChooser(&self, request_id: u64) {
        {
            let mut queue = self.file_chooser_queue.borrow_mut();
            if queue.front().is_some_and(|front| front.request_id != request_id) {
                return;
            }
            if queue.pop_front().is_none() {
                return;
            }
        }
        loop {
            let Some(next) = self.file_chooser_queue.borrow().front().cloned() else {
                return;
            };
            if self.ShowFileChooser(&next) {
                return;
            }
            self.file_chooser_queue.borrow_mut().pop_front();
        }
    }
    /// The queued chooser `request_id` while it is the shown (front) one.
    pub(super) fn ShownFileChooser(&self, request_id: u64) -> Option<RunFileChooserRequest> {
        self.file_chooser_queue
            .borrow()
            .front()
            .filter(|front| front.request_id == request_id)
            .cloned()
    }
    fn Page(&self) -> Option<Rc<PageState, crate::MemoryAllocator>> {
        self.page.upgrade()
    }
    /// probe::DidClearDocumentOfWindowObject (FrameLoader::
    /// DispatchDidClearDocumentOfWindowObject) reaches the Page's DevTools
    /// agent (InspectorPageAgent::DidClearDocumentOfWindowObject), which the
    /// embedder hosts: the new-document scripts for `frame`'s committed
    /// Document.
    pub(crate) fn ScriptsToEvaluateOnNewDocument(
        &self,
        frame: InteractionFrameId,
    ) -> Vec<super::ScriptToEvaluateOnNewDocument> {
        let Some(page) = self.Page() else {
            return Vec::new();
        };
        let is_main_frame = page.MainFrame().state.Identity() == frame;
        let Ok(client) = page.view_client.try_borrow() else {
            return Vec::new();
        };
        client.ScriptsToEvaluateOnNewDocument(frame, is_main_frame)
    }
    /// The outermost frame's WebLocalFrameClient (the host's client), which
    /// carries the platform clipboard and keyboard state.
    fn MainWebClient(&self) -> Option<Rc<RefCell<dyn WebLocalFrameClient>>> {
        Some(self.Page()?.MainFrame().WebClient())
    }
}

impl interaction::embedder::frame::doors::ChromeClient for ChromeClientImpl {
    // ChromeClientImpl::SetTouchAction -> WebFrameWidgetImpl::ProcessTouchAction
    // -> WidgetBase::ProcessTouchAction -> SetTouchActionFromMain
    // (chrome_client_impl.cc:1260-1268, widget_base.cc:1424-1428,
    // widget_input_handler_manager.cc:539-549). One widget owns the queue.
    fn SetTouchAction(&self, _frame: InteractionFrameId, action: foundation::TouchAction) {
        let Some(page) = self.Page() else { return };
        if let Some(engine) = page.InteractionEngine() {
            engine.WidgetInput().SetTouchAction(interaction::queries::TouchAction(action.bits() as u8));
        }
    }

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
        if !page.settings.input.keyboard.read_native_modifiers {
            return Ok(Default::default());
        }
        let result = page.view_client.borrow().CurrentKeyboardModifiers();
        result
    }
    /// LocalFrame::GetContentSettingsClient of `frame`: its
    /// WebLocalFrameClient (a child's SubframeWebClient asks the host).
    fn ClipboardAccessPolicy(&self, frame: InteractionFrameId) -> ClipboardAccessPolicy {
        let Some(client) = self
            .Page()
            .and_then(|page| page.FindFrame(frame))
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
            .MainFrame()
            .FindFrame(frame)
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
    /// ChromeClientImpl::HasOpenedPopup → WebViewImpl::HasOpenedPopup
    /// (chrome_client_impl.cc:1013-1016).
    fn HasOpenedPopup(&self) -> bool {
        self.page_popup.borrow().is_some()
    }
    /// ChromeClientImpl::OpenPopupMenu (chrome_client_impl.cc:1018-1028)
    /// creates the InternalPopupMenu; its Show → ChromeClientImpl::
    /// OpenPagePopup → WebViewImpl::OpenPagePopup (chrome_client_impl.cc:
    /// 1030-1033), whose popup widget the WebView client (the browser)
    /// creates and shows.
    fn OpenPopupMenu(
        &self,
        frame: InteractionFrameId,
        request: interaction::embedder::popup::PopupMenuRequest,
    ) -> bool {
        if self.page_popup.borrow().is_some() {
            return false;
        }
        let Some(page) = self.Page() else {
            return false;
        };
        let popup = OpenPagePopup {
            frame,
            document: request.document,
            select: request.select,
        };
        let Ok(mut client) = page.view_client.try_borrow_mut() else {
            return false;
        };
        if !client.OpenPopupMenu(&request) {
            return false;
        }
        drop(client);
        *self.page_popup.borrow_mut() = Some(Rc::new(ShownSelectPopup {
            owner: popup,
            request,
            version: Cell::new(None),
        }));
        true
    }
    /// probe::FileChooserOpened (file_input_type.cc:200-201) reaches the
    /// Page's DevTools agent (InspectorPageAgent::FileChooserOpened,
    /// inspector_page_agent.cc:1902-1916), which the embedder hosts.
    fn FileChooserOpened(
        &self,
        frame: InteractionFrameId,
        document: u128,
        input: u64,
        multiple: bool,
    ) -> interaction::embedder::file_chooser::FileChooserProbe {
        let Some(page) = self.Page() else {
            return Default::default();
        };
        let is_main_frame = page.MainFrame().state.Identity() == frame;
        let Ok(client) = page.view_client.try_borrow() else {
            return Default::default();
        };
        client.FileChooserOpened(FileChooserOpenedProbe {
            frame,
            is_main_frame,
            document_identity: document,
            input,
            multiple,
        })
    }
    /// ChromeClientImpl::OpenColorChooser (chrome_client_impl.cc:802-822)
    /// over the ColorChooserUIController branch (cc:816-817; color_chooser_
    /// ui_controller.cc:92-105): the browser's ColorChooserFactory::
    /// OpenColorChooser (WebContentsImpl::OpenColorChooser, web_contents_
    /// impl.cc:9061-9086) asks the WebContentsDelegate to show its color
    /// chooser with the input's color and suggestions; the chooser replies
    /// through `Page::ColorChooserReplied`.
    ///
    /// Rechrom follows the Android/iOS ColorChooserUIController path on
    /// every platform: the desktop branch (cc:809-811,
    /// ColorChooserPopupUIController's color_picker.js PagePopup) is not
    /// translated, so the embedder shows its own chooser. Gaps:
    /// NotifyPopupOpeningObservers (cc:806); a request while a chooser is
    /// open is refused, where WebContentsImpl::OpenColorChooser ends the
    /// open chooser and shows the new one.
    fn OpenColorChooser(
        &self,
        frame: InteractionFrameId,
        request: interaction::embedder::color_chooser::ColorChooserRequest,
    ) -> bool {
        let Some(page) = self.Page() else {
            return false;
        };
        if self.color_chooser.borrow().is_some()
            || page.FindFrame(frame).is_none()
        {
            return false;
        }
        static NEXT_CHOOSER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let chooser = RunColorChooserRequest {
            chooser_id: NEXT_CHOOSER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            frame,
            is_main_frame: page.MainFrame().state.Identity() == frame,
            document_identity: request.document,
            input: request.input,
            color: request.color,
            suggestions: request.suggestions,
        };
        // "Create color_chooser_holder_ before calling OpenColorChooser
        // since OpenColorChooser may callback with results."
        *self.color_chooser.borrow_mut() = Some(chooser.clone());
        let opened = page
            .view_client
            .try_borrow()
            .is_ok_and(|client| client.RunColorChooser(chooser.clone()));
        if !opened {
            self.DidEndColorChooser(chooser.chooser_id);
        }
        opened
    }
    /// ChromeClientImpl::OpenFileChooser (chrome_client_impl.cc:850-875):
    /// at most kMaximumPendingFileChooseRequests queued; the first is shown
    /// at once, a later one when the earlier completes
    /// (DidCompleteFileChooser). Gap: NotifyPopupOpeningObservers
    /// (cc:853) and the FileChooser's popup-opening observer registration
    /// (file_chooser.cc:91) are not translated.
    fn OpenFileChooser(
        &self,
        frame: InteractionFrameId,
        request: interaction::embedder::file_chooser::FileChooserRequest,
    ) -> bool {
        if self.file_chooser_queue.borrow().len() > kMaximumPendingFileChooseRequests {
            return false;
        }
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request_id = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let chooser = RunFileChooserRequest {
            request_id,
            frame,
            document_identity: request.document,
            input: request.input,
            params: request.params,
        };
        self.file_chooser_queue.borrow_mut().push_back(chooser.clone());
        if self.file_chooser_queue.borrow().len() == 1 {
            // Actually show the browse dialog when this is the first request.
            if self.ShowFileChooser(&chooser) {
                return true;
            }
            // Choosing failed, so try the next chooser.
            self.DidCompleteFileChooser(request_id);
            return false;
        }
        true
    }
    /// InternalPopupMenu::CancelPopup → ChromeClientImpl::ClosePagePopup →
    /// WebViewImpl::ClosePagePopup (chrome_client_impl.cc:1035-1038).
    fn ClosePopupMenu(&self, _frame: InteractionFrameId, document: u128, select: u64) {
        let open = self
            .PopupOwner()
            .is_some_and(|popup| popup.document == document && popup.select == select);
        if !open {
            return;
        }
        self.page_popup.borrow_mut().take();
        let Some(page) = self.Page() else {
            return;
        };
        if let Ok(mut client) = page.view_client.try_borrow_mut() {
            client.ClosePopupMenu(document, select);
        };
    }
}

/// WebViewImpl's PagePopup lifetime for the select popup the browser shows.
#[allow(non_snake_case)]
impl Page {
    /// The browser closed the select popup it showed for `document`'s
    /// `select` (WebPagePopupImpl's PagePopupClient: PagePopupController::
    /// setValueAndClosePopup → InternalPopupMenu::SetValueAndClosePopup, or
    /// closePopup → CancelPopup; then DidClosePopup). A popup this Page no
    /// longer holds (already cancelled by the Page) is ignored.
    pub(super) fn PopupMenuDidClose(
        &mut self,
        document: u128,
        select: u64,
        close: interaction::embedder::popup::PopupMenuClose,
    ) -> io::Result<()> {
        let popup = self.state.chrome_client.PopupOwner();
        let Some(popup) =
            popup.filter(|popup| popup.document == document && popup.select == select)
        else {
            return Ok(());
        };
        self.state.chrome_client.page_popup.borrow_mut().take();
        self.Lifecycle().Input()?.ApplyPopupMenuClose(popup, close)?;
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()
    }

}

impl super::lifecycle::PageLifecycle<'_> {
    /// InternalPopupMenu::UpdateFromElement. Coalesce notifications until
    /// layout settles, including DOM edits that did not dispatch input.
    pub(super) fn UpdateSelectPopup(&mut self) -> io::Result<()> {
        use interaction::mutation::{InteractionMutation, TurnScope};
        use interaction::output::InteractionError;

        let slot = &self.state.chrome_client.page_popup;
        let Some(shown) = slot.borrow().clone() else {
            return Ok(());
        };
        let owner = shown.owner;
        let document = self.state.FindFrame(owner.frame)
            .and_then(|local| local.CurrentDocument())
            .map(|doc| doc.document.Handle());
        let version = document.as_ref().and_then(|handle| {
            let dom = handle.borrow();
            let doc = dom.GetDocument();
            (doc.RootHandle().Identity() == owner.document)
                .then(|| (doc.DomTreeVersion(), doc.StyleVersion()))
        });
        let result = Cell::new(None);
        if let (Some(version), Some(document), Some(engine)) =
            (version, document, self.state.InteractionEngine())
        {
            if shown.version.get() == Some(version) {
                return Ok(());
            }
            let mutation = InteractionMutation::UpdateSelectPopup {
                previous: &shown.request,
                result: &result,
            };
            match engine.Apply(owner.frame, mutation, TurnScope::Document(&document)) {
                Ok(_) => shown.version.set(Some(version)),
                Err(InteractionError::DetachedFrame) => {}
                Err(error) => return Err(io::Error::other(error.to_string())),
            }
        }
        if !slot.borrow().as_ref().is_some_and(|current| Rc::ptr_eq(current, &shown)) {
            return Ok(());
        }
        let Some(request) = result.take() else {
            slot.borrow_mut().take();
            self.state.view_client.borrow_mut().ClosePopupMenu(owner.document, owner.select);
            return Ok(());
        };
        if request == shown.request {
            return Ok(());
        }
        let updated = self.state.view_client.borrow_mut().UpdatePopupMenu(&request);
        if updated {
            *slot.borrow_mut() = Some(Rc::new(ShownSelectPopup {
                owner,
                request,
                version: Cell::new(version),
            }));
            Ok(())
        } else {
            slot.borrow_mut().take();
            self.Input()?.ApplyPopupMenuClose(owner, interaction::embedder::popup::PopupMenuClose::Cancel)
        }
    }
}

impl super::input::WidgetInputHandler<'_, '_> {
    /// WebViewImpl::CancelPagePopup (WebFrameWidgetImpl::HandleMouseDown,
    /// web_frame_widget_impl.cc:1154-1161,1193-1198): the browser closes the
    /// popup, then its PagePopupClient's CancelPopup and DidClosePopup run.
    /// Returns the popup that was open.
    pub(super) fn CancelPagePopup(&mut self) -> io::Result<Option<OpenPagePopup>> {
        let Some(shown) = self.lifecycle.state.chrome_client.page_popup.borrow_mut().take() else {
            return Ok(None);
        };
        let popup = shown.owner;
        if let Ok(mut client) = self.lifecycle.state.view_client.try_borrow_mut() {
            client.ClosePopupMenu(popup.document, popup.select);
        }
        self.ApplyPopupMenuClose(popup, interaction::embedder::popup::PopupMenuClose::Cancel)?;
        Ok(Some(popup))
    }

    /// `popup`'s PagePopupClient hears the close in its frame's turn, while
    /// that frame still shows the select's Document.
    fn ApplyPopupMenuClose(
        &self,
        popup: OpenPagePopup,
        close: interaction::embedder::popup::PopupMenuClose,
    ) -> io::Result<()> {
        let current = self.lifecycle.state
            .MainFrame()
            .FindFrame(popup.frame)
            .and_then(|local| local.CurrentDocument())
            .is_some_and(|doc| {
                doc.document.borrow().GetDocument().RootHandle().Identity() == popup.document
            });
        if !current {
            return Ok(());
        }
        let result = self.lifecycle.state.WithFrameTurn(popup.frame, |engine, document, script| {
            engine.Apply(
                popup.frame,
                interaction::mutation::InteractionMutation::PopupMenuDidClose {
                    select: popup.select,
                    close,
                },
                interaction::mutation::TurnScope::Document(document).WithScript(script),
            )
        });
        match result {
            None | Some(Ok(_)) | Some(Err(interaction::output::InteractionError::DetachedFrame)) => {
                Ok(())
            }
            Some(Err(error)) => Err(io::Error::other(error.to_string())),
        }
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
            ChromeEffect::UpdatePopupFromElement { document, select } => {
                if let Some(shown) = self.chrome_client.page_popup.borrow().as_ref() {
                    if shown.owner.document == document && shown.owner.select == select {
                        shown.version.set(None);
                    }
                }
            }
            // No AXObjectCache or script form tool is attached.
            ChromeEffect::ControlAccessibility { .. }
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
            } => self.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::ShowValidationMessage {
                    document,
                    anchor,
                    message: &message,
                    sub_message: &sub_message,
                }),
            ChromeEffect::HideValidationMessage { document, anchor } => self.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::HideValidationMessage { document, anchor }),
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
    pub(super) fn ApplyValidationMessage(
        &self,
        output: interaction::embedder::validation::ValidationMessageOutput,
    ) {
        use interaction::embedder::validation::ValidationMessageOutput as M;
        match output {
            M::Update(update) => self
                .view_client
                .borrow_mut()
                .DidChangeValidationMessage(update),
            M::Visibility(event) => self
                .view_client
                .borrow_mut()
                .DidChangeValidationMessageVisibility(event),
        }
    }
}
