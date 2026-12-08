// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/commands/
// clipboard_commands.cc:226-663,819-900 (the SystemClipboard snapshot a
// Paste reads and the clipboard access policy from Settings and the
// ContentSettingsClient).
//
// The values the upward ChromeClient's clipboard calls carry, defined in the
// output leaf so every Interaction package can name them;
// `interaction_editing::core::editing::commands::clipboard_commands`
// re-exports them.

use std::sync::Arc;

use fileapi::file::File;

/// A snapshot is scoped to one Paste invocation.
#[derive(Clone, Default)]
pub struct PrimaryClipboardSnapshot {
    pub plain_text: String,
    pub html: Option<ClipboardHtml>,
    pub smart_replace: bool,
    pub rtf: Option<String>,
    pub svg: Option<String>,
    pub uri_list: Option<String>,
    /// Canonical immutable File owners survive paste/beforeinput reentry.
    pub png: Option<Arc<File>>,
    pub files: Vec<Arc<File>>,
    /// Chromium's DataTransfer custom-data map contains UTF-16 strings, not
    /// arbitrary native clipboard flavors. Preserve unpaired surrogate units.
    pub custom_data: Vec<(String, Vec<u16>)>,
}
#[derive(Clone)]
pub struct ClipboardHtml {
    pub markup: String,
    pub source_url: String,
    pub fragment_start: u32,
    pub fragment_end: u32,
}
#[derive(Clone, Copy, Debug)]
pub enum ClipboardHostError {
    Unavailable,
    ReadFailed,
    WriteFailed,
}
/// Settings::GetJavaScriptCanAccessClipboard / GetDOMPasteAllowed and the
/// embedder's clipboard read/write permission.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClipboardAccessPolicy {
    pub javascript_can_access_clipboard: bool,
    pub dom_paste_allowed: bool,
    pub allow_read: bool,
    pub allow_write: bool,
}
