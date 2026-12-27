//! navigator.clipboard's read / readText / write / writeText (clipboard.idl,
//! host members of the generated Clipboard): Clipboard::read / readText /
//! write / writeText and ClipboardPromise::HandleRead / HandleReadText /
//! HandleWrite / HandleWriteText (modules/clipboard/clipboard.cc,
//! clipboard_promise.cc, clipboard_writer.cc at 6c1d401f) over the frame's
//! SystemClipboard (`DOMBindingsHost::system_clipboard`). The ClipboardItems
//! read and write take are the fetch area's (`webapi_fetch::clipboard_item`,
//! beside Blob).
//!
//! The call returns the promise of a ClipboardPromise:
//! ValidatePreconditions (clipboard_promise.cc:672-783) rejects with
//! NotAllowedError "Document is not focused." when the Window's Document has
//! no focus, then asks the frame for the read or write permission
//! (ContentSettingsClient::AllowReadFromClipboard / AllowWriteToClipboard,
//! else the permission service with the frame's transient user activation);
//! a denied permission rejects with "Read permission denied." / "Write
//! permission denied." (clipboard_promise.cc:297-307, 460-469, 601-611,
//! 638-647). A granted readText resolves with SystemClipboard::
//! ReadPlainText(kStandard); a granted writeText runs WritePlainText +
//! CommitWrite and resolves with undefined.
//!
//! write (HandleWrite, clipboard_promise.cc:248-285): more than one item
//! rejects, none resolves; a granted write checks every type
//! (ClipboardItem::supports), waits for all of the item's representation
//! promises (PromiseAll::WaitForAll, rejecting with the first rejection),
//! checks each Blob's type against its representation type
//! (WriteClipboardItemData, 567-599) and writes each representation
//! (WriteNextRepresentation / ClipboardWriter, 149-181) before resolving.
//! read (HandleRead, 198-237; ResolveRead, 337-372, with the stable
//! ReadClipboardDataOnClipboardItemGetType feature) resolves with one lazy
//! ClipboardItem of the clipboard's available formats, which getType reads.
//!
//! Gaps: Chromium settles the promise from the permission callback, a task
//! on the Window's kClipboard task runner (clipboard_promise.cc:721, 753),
//! and runs WriteClipboardItemData as a kClipboard task (562-564); the Window
//! has no kClipboard task source here, so the promise is settled before the
//! call returns or in the representation promises' reactions (its reactions
//! still run as microtasks). The frame's SystemClipboardHost writes and
//! reads plain text only: text/html (ClipboardHtmlWriter), image/svg+xml
//! (ClipboardSvgWriter), image/png (ClipboardImageWriter) and web custom
//! formats (ClipboardCustomFormatWriter) are accepted and their data read,
//! but not written; a written item without text/plain leaves the clipboard
//! unchanged instead of committing only its other formats; read reports
//! text/plain as the only available format (ReadAvailableCustomAndStandard-
//! Formats) when the clipboard holds text. read's ClipboardReadOptions
//! (`unsanitized`, and `types` behind SelectiveClipboardFormatRead, a test
//! feature) only select HTML sanitization and formats Rechrom cannot read,
//! and are not read. The permissions policy check (kClipboardRead /
//! kClipboardWrite, 693-709) has no policy source here and passes.
use super::*;
use javascript::javascript_runtime::JavaScriptNativeFunction;
use webapi_fetch::blob::Blob;
use webapi_fetch::clipboard_item::{self, ClipboardFormatReader, ClipboardItem};
use webapi_fetch::window_fetch::WindowFetchStore;
use webapi_fetch::wrapper_store::{NativeFromValue, NativeWrapperStore};

impl DOMJavaScriptBindings {
    /// Clipboard::read / readText / write / writeText (`member`) with the
    /// generated call's converted `arguments` (writeText's DOMString data,
    /// write's ClipboardItem elements, read's overload index).
    pub(super) fn PrepareClipboard(&self, member: &str, arguments: &[HostValue]) -> HostContinuation {
        match member {
            "write" => return self.PrepareClipboardWrite(arguments),
            "read" => return self.PrepareClipboardRead(),
            _ => {}
        }
        let write = member == "writeText";
        let context = format!("Failed to execute '{member}' on 'Clipboard': ");
        let data = match arguments.first() {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        let (has_focus, has_transient_user_activation) = self.ClipboardPreconditionState();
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
                // The resolver's exception context prefixes the message
                // (ScriptPromiseResolverBase::RejectWithDOMException).
                let message = format!("{context}{message}");
                let error = WindowFetchStore::Exception(&*store, "NotAllowedError", &message);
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

    /// ValidatePreconditions' facts, read in the caller's invocation:
    /// window.document()->hasFocus() and LocalFrame::
    /// HasTransientUserActivation(GetLocalFrame()).
    fn ClipboardPreconditionState(&self) -> (bool, bool) {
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
        let has_transient_user_activation = self
            .native_store
            .FrameInteraction()
            .is_some_and(|frame| frame.engine.Query().HasTransientUserActivation());
        (has_focus, has_transient_user_activation)
    }

    /// The ClipboardItem a write element wraps (the sequence<ClipboardItem>
    /// conversion's V8ClipboardItem::ToWrappable), in this bindings' store
    /// or the Window's.
    fn ClipboardItemOf(&self, value: &HostValue) -> Option<Rc<ClipboardItem>> {
        let id = self.LocalHostObject(value)?;
        let local = HostValue::Object(HostObjectRef { id });
        NativeFromValue::<ClipboardItem>(&*self.native_store, &local)
            .or_else(|| NativeFromValue::<ClipboardItem>(&*self.window_store, &local))
    }

    /// Clipboard::write -> ClipboardPromise::CreateForWrite / HandleWrite
    /// (clipboard.cc:122-128, clipboard_promise.cc:98-113, 248-285) and
    /// HandleWriteWithPermission (601-636).
    fn PrepareClipboardWrite(&self, arguments: &[HostValue]) -> HostContinuation {
        let items: Option<Vec<Rc<ClipboardItem>>> =
            arguments.iter().map(|value| self.ClipboardItemOf(value)).collect();
        let (has_focus, has_transient_user_activation) = self.ClipboardPreconditionState();
        let clipboard = self.services.host.system_clipboard.clone();
        let store = self.window_store.clone();
        let native_store = self.native_store.clone();
        Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            // The bindings' sequence<ClipboardItem> conversion threw; the
            // promise-returning operation rejects with it.
            let Some(items) = items else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "Failed to execute 'write' on 'Clipboard': Failed to convert value to 'ClipboardItem'.",
                );
            };
            let capability = match runtime.NewPromiseCapability() {
                Ok(capability) => capability,
                Err(exception) => {
                    return HostResult {
                        exception: Some(exception),
                        ..Default::default()
                    };
                }
            };
            let promise = capability.promise.clone();
            // clipboard_item_data_with_promises_ = GetRepresentations() of
            // the first item; write_clipboard_item_types_ their types.
            let (types, promises): (Vec<String>, Vec<HostValue>) = items
                .first()
                .map(|item| item.Representations())
                .unwrap_or_default()
                .into_iter()
                .unzip();
            let write = Rc::new(ClipboardWrite {
                resolve: capability.resolve,
                reject: capability.reject,
                values: RefCell::new(vec![None; types.len()]),
                remaining: Cell::new(types.len()),
                types,
                settled: Cell::new(false),
                clipboard: clipboard.clone(),
                store: store.clone(),
                native_store: native_store.clone(),
            });
            if items.len() > 1 {
                write.RejectWithDOMException(
                    runtime,
                    "NotAllowedError",
                    "Support for multiple ClipboardItems is not implemented.",
                );
                return webapi_bindings::host_result::value(promise);
            }
            // For now, we only process the first ClipboardItem.
            let Some(item) = items.first() else {
                // Do nothing if there are no ClipboardItems.
                write.Resolve(runtime);
                return webapi_bindings::host_result::value(promise);
            };
            if item.CustomFormats().len() > clipboard_item::MAX_REGISTERED_CLIPBOARD_FORMATS {
                write.RejectWithDOMException(
                    runtime,
                    "NotAllowedError",
                    "Number of custom formats exceeds the max limit which is set to 100.",
                );
            } else if !has_focus {
                write.RejectWithDOMException(runtime, "NotAllowedError", "Document is not focused.");
            } else if !clipboard
                .as_ref()
                .is_some_and(|clipboard| clipboard.PermissionGranted(true, has_transient_user_activation))
            {
                write.RejectWithDOMException(runtime, "NotAllowedError", "Write permission denied.");
            } else if let Some(kind) = write
                .types
                .iter()
                .find(|kind| !clipboard_item::Supports(kind, kind.encode_utf16().count()))
            {
                // Check that all types are valid.
                write.RejectWithDOMException(
                    runtime,
                    "NotAllowedError",
                    &format!("Type {kind} not supported on write."),
                );
            } else {
                ClipboardWrite::WaitForAll(&write, runtime, &promises);
            }
            webapi_bindings::host_result::value(promise)
        })
    }

    /// Clipboard::read -> ClipboardPromise::CreateForRead / HandleRead
    /// (clipboard.cc:40-46, clipboard_promise.cc:62-78, 198-237),
    /// HandleReadWithPermission (297-335), OnReadAvailableFormatNames
    /// (374-416) and ResolveRead (337-372): one lazy ClipboardItem of the
    /// supported available formats.
    fn PrepareClipboardRead(&self) -> HostContinuation {
        let (has_focus, has_transient_user_activation) = self.ClipboardPreconditionState();
        let context = "Failed to execute 'read' on 'Clipboard': ";
        let clipboard = self.services.host.system_clipboard.clone();
        let store = self.window_store.clone();
        let native_store = self.native_store.clone();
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
            let reject = |runtime: &mut dyn JavaScriptHostRuntime, message: &str| {
                // The resolver's exception context prefixes the message
                // (ScriptPromiseResolverBase::RejectWithDOMException).
                let message = format!("{context}{message}");
                let error = WindowFetchStore::Exception(&*store, "NotAllowedError", &message);
                runtime.CallValue(
                    &HostValue::JavaScriptFunction(capability.reject.clone()),
                    &HostValue::default(),
                    &[error],
                );
            };
            if !has_focus {
                reject(runtime, "Document is not focused.");
            } else if !clipboard
                .as_ref()
                .is_some_and(|clipboard| clipboard.PermissionGranted(false, has_transient_user_activation))
            {
                reject(runtime, "Read permission denied.");
            } else {
                // GetSystemClipboardOrReject, then
                // ReadAvailableCustomAndStandardFormats.
                let representations =
                    clipboard.as_ref().and_then(|clipboard| clipboard.ReadRepresentations());
                match (clipboard.clone(), representations) {
                    (Some(clipboard), Some(representations)) => {
                        // SystemClipboard::ReadAvailableTypes: the standard
                        // formats present on the clipboard.
                        let mut format_names: Vec<String> = Vec::new();
                        if !representations.plain_text.is_empty() {
                            format_names.push(clipboard_item::MIME_TYPE_PLAIN_TEXT.to_owned());
                        }
                        if representations.html.as_ref().is_some_and(|html| !html.0.is_empty()) {
                            format_names.push(clipboard_item::MIME_TYPE_HTML.to_owned());
                        }
                        if representations.svg.as_ref().is_some_and(|svg| !svg.is_empty()) {
                            format_names.push(clipboard_item::MIME_TYPE_SVG.to_owned());
                        }
                        let item_mime_types: Vec<String> = format_names
                            .into_iter()
                            .filter(|format_name| {
                                clipboard_item::Supports(format_name, format_name.encode_utf16().count())
                            })
                            .collect();
                        // ClipboardItem::ReadRepresentationFromClipboardReader:
                        // ClipboardTextReader (the plain text's UTF-8 bytes),
                        // ClipboardHtmlReader (the HTML strictly processed
                        // with its fragment and source URL) and
                        // ClipboardSvgReader (the SVG strictly processed with
                        // an empty URL), clipboard_reader.cc.
                        let reader: ClipboardFormatReader = Rc::new(move |format: &str| {
                            let current = clipboard.ReadRepresentations()?;
                            match format {
                                clipboard_item::MIME_TYPE_PLAIN_TEXT => {
                                    Some(current.plain_text.into_bytes())
                                }
                                clipboard_item::MIME_TYPE_HTML => {
                                    let (markup, url, start, end) = current.html?;
                                    if markup.is_empty() {
                                        return Some(Vec::new());
                                    }
                                    Some(
                                        clipboard
                                            .CreateStrictlyProcessedMarkup(&markup, start, end, &url)
                                            .unwrap_or_default()
                                            .into_bytes(),
                                    )
                                }
                                clipboard_item::MIME_TYPE_SVG => {
                                    let svg = current.svg?;
                                    let length = svg.encode_utf16().count();
                                    Some(
                                        clipboard
                                            .CreateStrictlyProcessedMarkup(&svg, 0, length, "")
                                            .unwrap_or_default()
                                            .into_bytes(),
                                    )
                                }
                                _ => None,
                            }
                        });
                        let item = Rc::new(ClipboardItem::Lazy(item_mime_types, reader));
                        let id = NativeWrapperStore::Allocate(&*native_store);
                        NativeWrapperStore::StoreAt(&*native_store, id, item);
                        let item = NativeWrapperStore::NativeValue(&*native_store, id);
                        runtime.CallValue(
                            &HostValue::JavaScriptFunction(capability.resolve.clone()),
                            &HostValue::default(),
                            &[HostValue::Array(vec![item])],
                        );
                    }
                    _ => reject(runtime, "Document detached."),
                }
            }
            webapi_bindings::host_result::value(capability.promise.clone())
        })
    }
}

/// A representation's resolved ClipboardItemData (V8UnionBlobOrString).
enum ClipboardItemData {
    Blob(Rc<Blob>),
    Text(String),
}

/// ClipboardPromise's write state from HandleWriteWithPermission's
/// PromiseAll::WaitForAll to the committed write (clipboard_promise.cc:
/// 142-181, 555-636): the resolver, `write_clipboard_item_types_` and the
/// fulfilled representation values.
struct ClipboardWrite {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    types: Vec<String>,
    values: RefCell<Vec<Option<HostValue>>>,
    remaining: Cell<usize>,
    settled: Cell<bool>,
    clipboard: Option<Rc<dyn SystemClipboardHost>>,
    /// The Window's store (its DOMException factory) and this bindings'
    /// store (the Blobs script created).
    store: Rc<window_store::WindowWrapperStore>,
    native_store: Rc<window_store::WindowWrapperStore>,
}

impl ClipboardWrite {
    fn Settle(&self, runtime: &mut dyn JavaScriptHostRuntime, function: &JavaScriptFunction, value: HostValue) {
        if self.settled.replace(true) {
            return;
        }
        let result = runtime.CallValue(&HostValue::JavaScriptFunction(function.clone()), &HostValue::default(), &[value]);
        if let Some(thrown) = result.thrown {
            runtime.ReportException(&thrown);
        }
    }

    /// ScriptPromiseResolver<IDLUndefined>::Resolve().
    fn Resolve(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let resolve = self.resolve.clone();
        self.Settle(runtime, &resolve, HostValue::default());
    }

    /// ScriptPromiseResolver::Reject(exception) (RejectClipboardItemPromise).
    fn Reject(&self, runtime: &mut dyn JavaScriptHostRuntime, reason: HostValue) {
        let reject = self.reject.clone();
        self.Settle(runtime, &reject, reason);
    }

    /// ScriptPromiseResolver::RejectWithDOMException.
    fn RejectWithDOMException(&self, runtime: &mut dyn JavaScriptHostRuntime, name: &str, message: &str) {
        let message = format!("Failed to execute 'write' on 'Clipboard': {message}");
        let error = WindowFetchStore::Exception(&*self.store, name, &message);
        self.Reject(runtime, error);
    }

    /// PromiseAll<V8UnionBlobOrString>::WaitForAll over the item's
    /// representation promises (clipboard_promise.cc:613-635): each
    /// fulfillment is kept at its index, the last one runs
    /// HandlePromiseWrite, the first rejection rejects.
    fn WaitForAll(write: &Rc<Self>, runtime: &mut dyn JavaScriptHostRuntime, promises: &[HostValue]) {
        if promises.is_empty() {
            write.WriteClipboardItemData(runtime);
            return;
        }
        for (index, promise) in promises.iter().enumerate() {
            let reaction = |index: Option<usize>, runtime: &mut dyn JavaScriptHostRuntime| {
                let function = runtime.CreateNativeFunction(Rc::new(ClipboardWriteReaction {
                    write: write.clone(),
                    index,
                }));
                runtime.CallableFunction(&function.value)
            };
            let (Some(fulfilled), Some(rejected)) = (reaction(Some(index), runtime), reaction(None, runtime)) else {
                write.RejectWithDOMException(runtime, "NotAllowedError", "Document detached.");
                return;
            };
            let _ = runtime.PerformPromiseThen(promise, &fulfilled, &rejected);
        }
    }

    /// The Blob a fulfilled value wraps, in this bindings' store or the
    /// Window's.
    fn BlobOf(&self, value: &HostValue) -> Option<Rc<Blob>> {
        webapi_fetch::blob::FromValue(&*self.native_store, value)
            .or_else(|| webapi_fetch::blob::FromValue(&*self.store, value))
    }

    /// ClipboardPromise::WriteClipboardItemData (clipboard_promise.cc:
    /// 567-599), then WriteNextRepresentation for each representation
    /// (149-181) with its ClipboardWriter (clipboard_writer.cc:240-310), and
    /// the CommitWrite and resolution once all are written.
    fn WriteClipboardItemData(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let values: Vec<HostValue> = self
            .values
            .borrow_mut()
            .drain(..)
            .map(Option::unwrap_or_default)
            .collect();
        let mut clipboard_item_data: Vec<(String, ClipboardItemData)> = Vec::with_capacity(values.len());
        for (kind, value) in self.types.iter().zip(values) {
            // The (DOMString or Blob) conversion of the fulfilled value.
            let data = match self.BlobOf(&value) {
                Some(blob) => {
                    let type_with_args = blob.Type().to_owned();
                    // For web custom types, extract the MIME type after
                    // removing the "web " prefix. For normal (not-custom)
                    // write, blobs may have a full MIME type with args (ex.
                    // 'text/plain;charset=utf-8'), whereas the type must not
                    // have args (ex. 'text/plain' only), so ensure that
                    // Blob->type is contained in type.
                    let web_custom_format = clipboard_item::ParseWebCustomFormat(kind);
                    if (!type_with_args.contains(&kind.to_ascii_lowercase()) && web_custom_format.is_empty())
                        || (!web_custom_format.is_empty() && !type_with_args.contains(&web_custom_format))
                    {
                        self.RejectWithDOMException(
                            runtime,
                            "NotAllowedError",
                            &format!("Type {kind} does not match the blob's type {type_with_args}"),
                        );
                        return;
                    }
                    ClipboardItemData::Blob(blob)
                }
                None => match clipboard_item::StringValue(runtime, &value) {
                    Ok(text) => ClipboardItemData::Text(text),
                    Err(thrown) => {
                        self.Reject(runtime, thrown);
                        return;
                    }
                },
            };
            clipboard_item_data.push((kind.clone(), data));
        }
        // The representations ClipboardWriter::WriteToSystem writes into the
        // SystemClipboard before CommitWrite.
        let mut representations = super::ClipboardRepresentations::default();
        for (kind, data) in &clipboard_item_data {
            // ClipboardWriter::WriteToSystem: a Blob is read in full
            // (FileReaderLoader); a failed read rejects
            // (RejectFromReadOrDecodeFailure).
            let bytes = match data {
                ClipboardItemData::Blob(blob) => match blob.Bytes() {
                    Ok(bytes) => Some(bytes),
                    Err(_) => {
                        self.RejectFromReadOrDecodeFailure(runtime, kind);
                        return;
                    }
                },
                ClipboardItemData::Text(_) => None,
            };
            if !clipboard_item::ParseWebCustomFormat(kind).is_empty() {
                // ClipboardCustomFormatWriter: WriteUnsanitizedCustomFormat
                // (gap: no custom-format write on the SystemClipboardHost).
                continue;
            }
            match kind.as_str() {
                clipboard_item::MIME_TYPE_PLAIN_TEXT => {
                    // ClipboardTextWriter: the Blob's contents as UTF-8 text
                    // (FileReaderData::AsText("UTF-8")), or the string.
                    let text = match (data, bytes) {
                        (_, Some(bytes)) => webapi_fetch::promise::UTF8Decode(&bytes),
                        (ClipboardItemData::Text(text), None) => text.clone(),
                        (ClipboardItemData::Blob(_), None) => String::new(),
                    };
                    representations.plain_text = Some(text);
                }
                clipboard_item::MIME_TYPE_HTML | clipboard_item::MIME_TYPE_SVG => {
                    // ClipboardHtmlWriter / ClipboardSvgWriter::WriteString
                    // (clipboard_writer.cc): the string (a Blob as UTF-8
                    // text) parsed by DOMParser, serialized by CreateMarkup
                    // with ResolveUrls::kAll; HTML is written with the
                    // frame Document's URL.
                    let text = match (data, bytes) {
                        (_, Some(bytes)) => webapi_fetch::promise::UTF8Decode(&bytes),
                        (ClipboardItemData::Text(text), None) => text.clone(),
                        (ClipboardItemData::Blob(_), None) => String::new(),
                    };
                    let url = self
                        .clipboard
                        .as_ref()
                        .map(|clipboard| clipboard.DocumentURL())
                        .unwrap_or_default();
                    let svg = kind == clipboard_item::MIME_TYPE_SVG;
                    if let Some(markup) =
                        interaction::clipboard::CreateClipboardWriterMarkup(&text, &url, svg)
                    {
                        if svg {
                            representations.svg = Some(markup);
                        } else {
                            representations.html = Some((markup, url));
                        }
                    }
                }
                clipboard_item::MIME_TYPE_PNG => {
                    // ClipboardImageWriter has no WriteString: a string
                    // rejects (ClipboardWriter::WriteString). Its decoded
                    // image is not written (gap: no WriteImage).
                    if matches!(data, ClipboardItemData::Text(_)) {
                        self.RejectFromReadOrDecodeFailure(runtime, kind);
                        return;
                    }
                }
                _ => {}
            }
        }
        // ClipboardPromise::CommitWriteAndResolveIfDone: CommitWrite once
        // every representation is written.
        if let Some(clipboard) = &self.clipboard {
            clipboard.WriteRepresentations(&representations);
        }
        self.Resolve(runtime);
    }

    /// ClipboardPromise::RejectFromReadOrDecodeFailure (clipboard_promise.cc:
    /// 183-196).
    fn RejectFromReadOrDecodeFailure(&self, runtime: &mut dyn JavaScriptHostRuntime, kind: &str) {
        self.RejectWithDOMException(
            runtime,
            "DataError",
            &format!("Failed to read or decode ClipboardItemData for type {kind}."),
        );
    }
}

/// One reaction of the WaitForAll over the representation promises: a
/// fulfillment at `index`, or (`None`) the rejection.
struct ClipboardWriteReaction {
    write: Rc<ClipboardWrite>,
    index: Option<usize>,
}

impl JavaScriptNativeFunction for ClipboardWriteReaction {
    fn Call(&self, runtime: &mut dyn JavaScriptHostRuntime, _receiver: &HostValue, arguments: &[HostValue]) -> HostResult {
        // The fulfilled (DOMString or Blob) value, a Blob as its wrapper.
        let value = runtime.HostArgument(&arguments.first().cloned().unwrap_or_default());
        let write = &self.write;
        match self.index {
            None => write.Reject(runtime, value),
            Some(index) => {
                if write.settled.get() {
                    return HostResult::default();
                }
                if let Some(slot) = write.values.borrow_mut().get_mut(index) {
                    *slot = Some(value);
                }
                let remaining = write.remaining.get().saturating_sub(1);
                write.remaining.set(remaining);
                if remaining == 0 {
                    // HandlePromiseWrite -> WriteClipboardItemData.
                    write.WriteClipboardItemData(runtime);
                }
            }
        }
        HostResult::default()
    }
}
