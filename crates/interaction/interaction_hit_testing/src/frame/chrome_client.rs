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
//! enumeration), ui/events keyboard modifiers.
//!
//! [`FrameView`]: super::FrameView
use std::{rc::Rc, sync::Arc};

use interaction_input::ui::events::keyboard_modifiers::NativeKeyboardModifiers;
use interaction_output::core::editing::clipboard_values::{
    ClipboardAccessPolicy, ClipboardHostError, PrimaryClipboardSnapshot,
};
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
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
}
