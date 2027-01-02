//! [`ChromeClient`]: Blink's ChromeClient (chrome_client.h) as a frame's
//! Interaction asks it, Page-level and synchronous: each method answers a
//! question or starts an embedder operation whose answer the caller needs
//! now. Notifications (tooltips, mouse-over, cursor, autoscroll, focus and
//! validation changes) are not here: they leave as `ChromeEffect` outputs.
//! Every Interaction package can name it (it sits next to [`FrameView`]);
//! the values it carries live in `interaction_output`.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/page/chrome_client.h (StartDragging,
//! CanTakeFocus, TakeFocus), core/editing/commands/clipboard_commands.cc
//! (SystemClipboard reads and writes, the clipboard access policy),
//! core/html/forms/menu_list_select_type.cc (the localized "%d selected"),
//! core/dom/document.cc ExistingAXObjectCache, core/page/focus_controller.cc
//! (plugin keyboard focus), core/html/forms/file_input_type.cc (directory
//! enumeration, OpenPopupView), core/page/chrome_client_impl.cc
//! (OpenFileChooser, OpenColorChooser), core/html/forms/color_input_type.cc
//! (OpenPopupView), core/inspector/inspector_page_agent.cc
//! (FileChooserOpened), ui/events keyboard modifiers.
//!
//! [`FrameView`]: super::FrameView
use std::{rc::Rc, sync::Arc};

use interaction_input::ui::events::keyboard_modifiers::NativeKeyboardModifiers;
use interaction_output::core::editing::clipboard_values::{
    ClipboardAccessPolicy, ClipboardHostError, PrimaryClipboardSnapshot,
};
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use interaction_output::core::page::color_chooser::ColorChooserRequest;
use interaction_output::core::page::file_chooser::{FileChooserProbe, FileChooserRequest};
use interaction_output::core::page::popup_menu::PopupMenuRequest;
use interaction_output::core::page::system_drag::{SystemDragRequest, SystemDragSupport};

use super::InteractionFrameId;

/// mojom::blink::FocusType: the direction ChromeClient::CanTakeFocus /
/// TakeFocus moves focus out of the Page in.
pub use dom_values::FocusType;

/// Blink ChromeClient (chrome_client.h) and the WebFrameWidget / WebView
/// client calls it forwards, as the frame's Interaction reaches them. One per
/// Page; a call that concerns one frame names it.
// Kept: Chromium virtual (ChromeClient, chrome_client.h; ChromeClientImpl in
// browser).
pub trait ChromeClient {
    /// ChromeClientImpl::SetTouchAction forwards the local root's action
    /// to its widget before the page's pointerdown listener can run.
    fn SetTouchAction(&self, frame: InteractionFrameId, action: foundation::TouchAction);
    /// ChromeClient::StartDragging (chrome_client.h; DragController::
    /// DoSystemDrag, drag_controller.cc): the OS drag of `frame`'s drag
    /// source. Any frame of the Page may start one.
    fn StartDragging(&self, frame: InteractionFrameId, request: SystemDragRequest)
        -> SystemDragSupport;
    /// ChromeClient::CanTakeFocus (focus_controller.cc AdvanceFocus): focus
    /// can leave the Page in `direction` (to the browser UI).
    fn CanTakeFocus(&self, direction: FocusType) -> bool;
    /// ChromeClient::TakeFocus: focus leaves the Page in `direction`.
    fn TakeFocus(&self, direction: FocusType);
    /// The keyboard modifiers held now (ui/events, as Editor and
    /// EventHandler read the current modifier state).
    fn CurrentKeyboardModifiers(&self) -> Result<NativeKeyboardModifiers, &'static str>;
    /// Settings::GetJavaScriptCanAccessClipboard / GetDOMPasteAllowed and
    /// the ContentSettingsClient clipboard permissions for `frame`
    /// (clipboard_commands.cc CanReadClipboard / CanWriteClipboard).
    fn ClipboardAccessPolicy(&self, frame: InteractionFrameId) -> ClipboardAccessPolicy;
    /// SystemClipboard::Read* (mojom::blink::ClipboardBuffer::kStandard).
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError>;
    /// SystemClipboard::Write* + CommitWrite (kStandard).
    fn WriteClipboard(&self, snapshot: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError>;
    /// SystemClipboard::Read* of the selection buffer
    /// (mojom::blink::ClipboardBuffer::kSelection, middle-click paste).
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError>;
    /// Platform::QueryLocalizedString(IDS_FORM_SELECT_MENU_LIST_TEXT, count)
    /// through the WebView's locale (menu_list_select_type.cc).
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
    /// Document::ExistingAXObjectCache() is not null: an accessibility
    /// client is attached to the Page.
    fn HasExistingAXObjectCache(&self) -> bool;
    /// WebPluginContainerImpl::SupportsKeyboardFocus of the plugin `owner`
    /// hosts (HTMLPlugInElement::SupportsFocus); None when no plugin is
    /// loaded for it.
    fn PluginSupportsKeyboardFocus(&self, owner: dom::Node) -> Option<bool>;
    /// FileInputType's webkitdirectory drop: ChromeClient's
    /// EnumerateChosenDirectory for `directory`, dropped on the file input
    /// `target` of `frame`. The files come back as
    /// `InteractionMutation::DirectoryFilesChosen`; false when the embedder
    /// cannot enumerate.
    fn EnumerateDroppedDirectory(
        &self,
        frame: InteractionFrameId,
        target: u64,
        directory: Arc<fileapi::File>,
    ) -> bool;
    /// Deprecated (R9 P0): `PageViewState::text_settings` replaces it. Kept
    /// only so the facade's older ChromeClient, bridged over this one for a
    /// frame attached through `InteractionEngine::Attach`, answers
    /// Settings::GetEditingBehaviorType without opening a nested view.
    /// Removed with that older trait.
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings> {
        None
    }
    /// ChromeClient::HasOpenedPopup (chrome_client_impl.cc:1013-1016 →
    /// WebViewImpl::HasOpenedPopup): the Page shows a PagePopup now.
    fn HasOpenedPopup(&self) -> bool {
        false
    }
    /// ChromeClient::OpenPopupMenu (chrome_client_impl.cc:1018-1028), then
    /// InternalPopupMenu::Show → ChromeClient::OpenPagePopup
    /// (internal_popup_menu.cc:711-714, chrome_client_impl.cc:1030-1033):
    /// the WebView opens a PagePopup for `frame`'s menu-list select, built
    /// from `request`. False when the embedder opens no popup (a null
    /// PopupMenu: MenuListSelectType::ShowPopup clears the visible state,
    /// select_type.cc:845-848). The popup's close comes back as
    /// `InteractionMutation::PopupMenuDidClose`.
    fn OpenPopupMenu(&self, _frame: InteractionFrameId, _request: PopupMenuRequest) -> bool {
        false
    }
    /// InternalPopupMenu::Hide → CancelPopup → ChromeClient::ClosePagePopup
    /// (internal_popup_menu.cc:699-704,716-718; chrome_client_impl.cc:
    /// 1035-1038) for the popup of `document`'s select `select`; the caller
    /// runs the PagePopupClient's DidClosePopup / PopupDidCancel itself.
    fn ClosePopupMenu(&self, _frame: InteractionFrameId, _document: u128, _select: u64) {}
    /// probe::FileChooserOpened(frame, input, multiple, &suppressed,
    /// &canceled) (file_input_type.cc:198-207): the Page's DevTools agent
    /// (InspectorPageAgent::FileChooserOpened, inspector_page_agent.cc:
    /// 1902-1916) reports Page.fileChooserOpened and may intercept the
    /// dialog. Not intercepted when no agent is attached.
    fn FileChooserOpened(
        &self,
        _frame: InteractionFrameId,
        _document: u128,
        _input: u64,
        _multiple: bool,
    ) -> FileChooserProbe {
        FileChooserProbe::default()
    }
    /// ChromeClient::OpenFileChooser(frame, file_chooser)
    /// (chrome_client_impl.cc:850-875): the Page queues the request and
    /// FileChooser::OpenFileChooser (file_chooser.cc:76-93) asks the browser
    /// to show the dialog. The result comes back as
    /// `InteractionMutation::FilesChosen`; false when the request was not
    /// queued (too many pending choosers, no embedder dialog).
    fn OpenFileChooser(&self, _frame: InteractionFrameId, _request: FileChooserRequest) -> bool {
        false
    }
    /// ChromeClientImpl::OpenColorChooser(frame, chooser_client, color)
    /// (chrome_client_impl.cc:802-822) for ColorInputType::OpenPopupView
    /// (color_input_type.cc:280-290): the browser shows its color chooser
    /// (ColorChooserFactory::OpenColorChooser with the client's
    /// CurrentColor() and Suggestions(), color_chooser_ui_controller.cc:
    /// 92-105). The chooser reports back as
    /// `InteractionMutation::ColorChooserReply` (DidChooseColor per pick,
    /// DidEndChooser once when it closes); false when no chooser opened, so
    /// the input keeps no ColorChooser (`chooser_` stays null).
    fn OpenColorChooser(&self, _frame: InteractionFrameId, _request: ColorChooserRequest) -> bool {
        false
    }
}
