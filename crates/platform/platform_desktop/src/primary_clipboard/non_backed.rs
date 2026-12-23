//! ui/base/clipboard/clipboard_non_backed.cc: the in-process clipboard a
//! headless browser installs (components/headless/clipboard/
//! headless_clipboard.cc). The copy/paste buffer holds the last committed
//! write; nothing reaches the platform clipboard, so headless runs are
//! deterministic and independent of the machine's clipboard.
use super::PrimaryClipboardSnapshot;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct ClipboardNonBacked {
    /// ClipboardNonBacked's ClipboardInternal for ClipboardBuffer::kCopyPaste.
    /// Its sequence number is the store's identity of each committed write;
    /// readers here take one consistent value under the lock instead.
    copy_paste: Mutex<PrimaryClipboardSnapshot>,
}

impl ClipboardNonBacked {
    /// ClipboardNonBacked::ReadText / ReadHTML / ReadPng / ...: an empty
    /// buffer reads as empty data, never as an error.
    pub(super) fn Read(&self) -> PrimaryClipboardSnapshot {
        self.copy_paste
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// ClipboardNonBacked::WritePortableAndPlatformRepresentations: the
    /// ScopedClipboardWriter's committed data replaces the buffer whole.
    pub(super) fn Write(&self, snapshot: &PrimaryClipboardSnapshot) {
        *self
            .copy_paste
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = snapshot.clone();
    }
}
