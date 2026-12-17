//! navigator.clipboard's readText / writeText (clipboard.idl, host members
//! of the generated Clipboard): Clipboard::readText / writeText and
//! ClipboardPromise::HandleReadText / HandleWriteText
//! (modules/clipboard/clipboard.cc, clipboard_promise.cc at 6c1d401f) over
//! the frame's SystemClipboard (`DOMBindingsHost::system_clipboard`).
//!
//! The call returns the promise of a ClipboardPromise:
//! ValidatePreconditions (clipboard_promise.cc:672-783) rejects with
//! NotAllowedError "Document is not focused." when the Window's Document has
//! no focus, then asks the frame for the read or write permission
//! (ContentSettingsClient::AllowReadFromClipboard / AllowWriteToClipboard,
//! else the permission service with the frame's transient user activation);
//! a denied permission rejects with "Read permission denied." / "Write
//! permission denied." (clipboard_promise.cc:460-469, 638-647). A granted
//! read resolves with SystemClipboard::ReadPlainText(kStandard); a granted
//! write runs WritePlainText + CommitWrite and resolves with undefined.
//!
//! Gap: Chromium settles the promise from the permission callback, a task
//! on the Window's kClipboard task runner (clipboard_promise.cc:721, 753);
//! the Window has no kClipboard task source here, so the promise is settled
//! before the call returns (its reactions still run as microtasks).
use super::*;
use webapi_fetch::window_fetch::WindowFetchStore;

impl DOMJavaScriptBindings {
    /// Clipboard::readText / writeText (`member`) with the generated
    /// call's converted `arguments` (writeText's DOMString data).
    pub(super) fn PrepareClipboard(&self, member: &str, arguments: &[HostValue]) -> HostContinuation {
        let write = member == "writeText";
        let data = match arguments.first() {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        // ValidatePreconditions: window.document()->hasFocus().
        let has_focus = {
            let owner = self.document.borrow();
            let root = owner.GetDocument().RootHandle();
            drop(owner);
            self.services
                .host
                .read_document_focus
                .as_ref()
                .and_then(|read| read(root))
                .is_some_and(|focus| focus.has_focus)
        };
        // LocalFrame::HasTransientUserActivation(GetLocalFrame()).
        let has_transient_user_activation = self
            .native_store
            .FrameInteraction()
            .is_some_and(|frame| frame.engine.Query().HasTransientUserActivation());
        let clipboard = self.services.host.system_clipboard.clone();
        let store = self.window_store.clone();
        Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let capability = match runtime.NewPromiseCapability() {
                Ok(capability) => capability,
                Err(exception) => {
                    return HostResult {
                        exception: Some(exception),
                        ..Default::default()
                    };
                }
            };
            // ScriptPromiseResolver::RejectWithDOMException(kNotAllowedError).
            let reject = |runtime: &mut dyn JavaScriptHostRuntime, message: &str| {
                let error = WindowFetchStore::Exception(&*store, "NotAllowedError", message);
                runtime.CallValue(
                    &HostValue::JavaScriptFunction(capability.reject.clone()),
                    &HostValue::default(),
                    &[error],
                );
            };
            let resolve = |runtime: &mut dyn JavaScriptHostRuntime, value: HostValue| {
                runtime.CallValue(
                    &HostValue::JavaScriptFunction(capability.resolve.clone()),
                    &HostValue::default(),
                    &[value],
                );
            };
            if !has_focus {
                reject(runtime, "Document is not focused.");
            } else if !clipboard.as_ref().is_some_and(|clipboard| {
                clipboard.PermissionGranted(write, has_transient_user_activation)
            }) {
                reject(
                    runtime,
                    if write {
                        "Write permission denied."
                    } else {
                        "Read permission denied."
                    },
                );
            } else if let Some(clipboard) = &clipboard {
                if write {
                    // HandleWriteTextWithPermission: WritePlainText,
                    // CommitWrite, resolve.
                    clipboard.WritePlainText(&data);
                    resolve(runtime, HostValue::default());
                } else {
                    // HandleReadTextWithPermission -> OnReadPlainText; no
                    // SystemClipboard: GetSystemClipboardOrReject.
                    match clipboard.ReadPlainText() {
                        Some(text) => resolve(runtime, HostValue::String(text)),
                        None => reject(runtime, "Document detached."),
                    }
                }
            }
            webapi_bindings::host_result::value(capability.promise.clone())
        })
    }
}
