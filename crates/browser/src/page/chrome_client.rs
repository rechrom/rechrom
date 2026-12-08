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

/// The Page's ChromeClient (ChromeClientImpl over the WebView client).
pub(crate) struct ChromeClientImpl {
    page: Weak<PageState>,
}

#[allow(non_snake_case)]
impl ChromeClientImpl {
    pub(crate) fn new(page: Weak<PageState>) -> Rc<Self> {
        Rc::new(Self { page })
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
        result
    }
    /// ChromeClient::CanTakeFocus: browser chrome does not participate in
    /// this Page's focus traversal.
    fn CanTakeFocus(&self, _direction: FocusType) -> bool {
        false
    }
    fn TakeFocus(&self, _direction: FocusType) {
        debug_assert!(false, "TakeFocus requires CanTakeFocus");
    }
    /// WebViewImpl's current keyboard modifiers (the platform's).
    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<interaction::embedder::event_handler::NativeKeyboardModifiers, &'static str> {
        let page = self.Page().ok_or("keyboard modifiers on a detached Page")?;
        let result = page.view_client.borrow().CurrentKeyboardModifiers();
        result
    }
    fn ClipboardAccessPolicy(&self, _frame: InteractionFrameId) -> ClipboardAccessPolicy {
        let Some(client) = self.MainWebClient() else {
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
        let settings = page.interaction_text_settings.borrow().clone();
        settings
    }
}

#[allow(non_snake_case)]
impl PageState {
    /// Page::GetChromeClient: the Page's one ChromeClientImpl.
    pub(crate) fn ChromeClient(self: &Rc<Self>) -> Rc<ChromeClientImpl> {
        self.chrome_client
            .get_or_init(|| ChromeClientImpl::new(Rc::downgrade(self)))
            .clone()
    }
}
