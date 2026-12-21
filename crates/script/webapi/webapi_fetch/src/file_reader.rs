//! FileReader behind its generated `FileReaderImpl` (idl/file_reader.idl;
//! Chromium core/fileapi/file_reader.cc, file_reader_data.cc and
//! file_error.cc at 6c1d401f).
//!
//! A read snapshots the Blob's bytes (FileReader::ReadInternal keeps the
//! BlobDataHandle, not the Blob) and starts its loader at once
//! (ThrottlingController::PushReader runs a reader immediately while fewer
//! than 100 run; a Window never reaches that limit here, so the controller
//! is not translated). The FileReaderLoader's client callbacks are Window
//! tasks on the file reading task source (TaskType::kFileReading), which
//! the facade's Window glue (`window_fetch::WindowFetch::
//! ScheduleFileRead`) posts per started read: DidStartLoading (loadstart),
//! then DidFinishLoading (progress, load, loadend) or DidFail (error,
//! loadend). Each task names the loader generation it belongs to; abort()
//! and a new read cancel the loader (Terminate), so a stale task does
//! nothing, as FileReaderLoader::Cancel drops the pending mojo callbacks.
//! The result is created in the finishing task (the ArrayBuffer through
//! the realm runtime) and retained as a traced script value, like Blink's
//! `result_` member, so `reader.result` is the same object on each read.

use crate::blob::Blob;
use crate::doors::{XMLHttpRequestEventDispatcher, XMLHttpRequestProgress};
use crate::idl::FileReaderImpl;
use crate::script_value::{host, value};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::events::EventTarget;
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::{HostObjectRef, HostValue, JavaScriptNull};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// FileReader::ReadyState (file_reader.h).
pub const EMPTY: u16 = 0;
pub const LOADING: u16 = 1;
pub const DONE: u16 = 2;

/// FileReadType (file_read_type.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileReadType {
    ArrayBuffer,
    BinaryString,
    Text,
    DataURL,
}

/// FileReader::LoadingState (file_reader.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoadingState {
    None,
    Pending,
    Loading,
    Aborted,
}

/// FileErrorCode (file_error.h) of a failed or aborted read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileErrorCode {
    NotReadable,
    Abort,
}

/// file_error::CreateDOMException (file_error.cc): the DOMException name
/// and message of `code`.
pub fn FileErrorException(code: FileErrorCode) -> (&'static str, &'static str) {
    match code {
        FileErrorCode::NotReadable => (
            "NotReadableError",
            "The requested file could not be read, typically due to permission problems that have occurred after a reference to a file was acquired.",
        ),
        FileErrorCode::Abort => (
            "AbortError",
            "An ongoing operation was aborted, typically with a call to abort().",
        ),
    }
}

/// FileReaderLoader of one read (file_reader_loader.cc): the snapshotted
/// Blob data, its total size and how much was delivered.
struct Loader {
    contents: Option<Result<Arc<[u8]>, FileErrorCode>>,
    total: u64,
    bytes_loaded: u64,
    finished: bool,
}

/// What the finishing task of a read hands the Window glue: the loaded
/// bytes with what converts them (FileReaderData::AsDOMArrayBuffer /
/// AsString), or the error code.
pub enum FileReadOutcome {
    Loaded {
        bytes: Arc<[u8]>,
        read_type: FileReadType,
        encoding: String,
        blob_type: String,
    },
    Failed(FileErrorCode),
}

/// FileReader (file_reader.h): an EventTarget with its read state.
pub struct FileReader {
    target: Rc<EventTarget>,
    state: Cell<u16>,
    loading_state: Cell<LoadingState>,
    /// `still_firing_events_` (an AutoReset in Blink; a depth here, since
    /// a listener may start and abort nested reads).
    still_firing_events: Cell<u32>,
    read_type: Cell<FileReadType>,
    encoding: RefCell<String>,
    blob_type: RefCell<String>,
    /// `blob_data_handle_`: the snapshot taken by ReadInternal.
    snapshot: RefCell<Option<Result<Arc<[u8]>, FileErrorCode>>>,
    loader: RefCell<Option<Loader>>,
    /// The current loader's identity; Terminate starts a new one, so the
    /// tasks of a cancelled loader find a different generation.
    generation: Cell<u64>,
    result: RefCell<Option<Value>>,
    error: RefCell<Option<Value>>,
}

impl ScriptNativeObject for FileReader {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "FileReader"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    // FileReader::Trace (file_reader.cc): error_ and result_.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(error) = self.error.borrow().clone() {
            visit(error);
        }
        if let Some(result) = self.result.borrow().clone() {
            visit(result);
        }
    }
}

impl FileReader {
    /// FileReader::FileReader (file_reader.cc).
    pub fn new(target: Rc<EventTarget>) -> Rc<Self> {
        Rc::new(Self {
            target,
            state: Cell::new(EMPTY),
            loading_state: Cell::new(LoadingState::None),
            still_firing_events: Cell::new(0),
            read_type: Cell::new(FileReadType::BinaryString),
            encoding: RefCell::new(String::new()),
            blob_type: RefCell::new(String::new()),
            snapshot: RefCell::new(None),
            loader: RefCell::new(None),
            generation: Cell::new(0),
            result: RefCell::new(None),
            error: RefCell::new(None),
        })
    }

    pub fn Target(&self) -> &Rc<EventTarget> {
        &self.target
    }

    /// FileReader::HasPendingActivity (file_reader.cc).
    pub fn HasPendingActivity(&self) -> bool {
        self.state.get() == LOADING || self.still_firing_events.get() > 0
    }

    /// The loader generation a scheduled task belongs to.
    pub fn Generation(&self) -> u64 {
        self.generation.get()
    }

    fn IsCurrentLoad(&self, generation: u64) -> bool {
        self.generation.get() == generation && self.loading_state.get() == LoadingState::Loading
    }

    /// FileReader::ReadInternal (file_reader.cc): the busy check, the Blob
    /// snapshot and the start of the read. Returns the started loader's
    /// generation, whose tasks the caller posts.
    fn ReadInternal(
        &self,
        blob: &Blob,
        read_type: FileReadType,
        context_destroyed: bool,
    ) -> IDLResult<u64> {
        // If multiple concurrent read methods are called on the same
        // FileReader, InvalidStateError should be thrown when the state is
        // kLoading.
        if self.state.get() == LOADING {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "The object is already busy reading Blobs.",
            ));
        }
        if context_destroyed {
            return Err(IDLException::DOM(
                "AbortError",
                "Reading from a detached FileReader is not supported.",
            ));
        }
        // "Snapshot" the Blob data rather than the Blob itself.
        let snapshot = blob.Bytes().map_err(|_| FileErrorCode::NotReadable);
        *self.snapshot.borrow_mut() = Some(snapshot);
        *self.blob_type.borrow_mut() = blob.Type().to_owned();
        self.read_type.set(read_type);
        self.state.set(LOADING);
        self.loading_state.set(LoadingState::Pending);
        *self.error.borrow_mut() = None;
        *self.result.borrow_mut() = None;
        // ThrottlingController::PushReader -> ExecutePendingRead.
        Ok(self.ExecutePendingRead())
    }

    /// FileReader::ExecutePendingRead (file_reader.cc): a new loader over
    /// the snapshot (FileReaderLoader::Start).
    fn ExecutePendingRead(&self) -> u64 {
        debug_assert_eq!(self.loading_state.get(), LoadingState::Pending);
        self.loading_state.set(LoadingState::Loading);
        let contents = self.snapshot.borrow_mut().take();
        let total = match &contents {
            Some(Ok(bytes)) => bytes.len() as u64,
            _ => 0,
        };
        *self.loader.borrow_mut() = Some(Loader {
            contents,
            total,
            bytes_loaded: 0,
            finished: false,
        });
        self.generation.set(self.generation.get() + 1);
        self.generation.get()
    }

    /// FileReader::Terminate (file_reader.cc): cancel the loader.
    fn Terminate(&self) {
        if self.loader.borrow_mut().take().is_some() {
            // FileReaderLoader::Cancel: its pending callbacks are dropped.
            self.generation.set(self.generation.get() + 1);
        }
        self.state.set(DONE);
        *self.result.borrow_mut() = None;
        self.loading_state.set(LoadingState::None);
    }

    /// FileReader::ContextDestroyed (file_reader.cc).
    pub fn ContextDestroyed(&self) {
        // The delayed abort task tidies up and advances to the DONE state.
        if self.loading_state.get() == LoadingState::Aborted {
            return;
        }
        self.Terminate();
    }

    /// FileReader::FireEvent (file_reader.cc): a ProgressEvent with the
    /// loader's progress (none once the loader was cancelled).
    fn FireEvent(&self, events: &dyn XMLHttpRequestEventDispatcher, event_type: &'static str) {
        let progress = match &*self.loader.borrow() {
            None => XMLHttpRequestProgress {
                length_computable: false,
                loaded: 0,
                total: 0,
            },
            Some(loader) => XMLHttpRequestProgress {
                length_computable: true,
                loaded: loader.bytes_loaded,
                total: loader.total,
            },
        };
        events.DispatchEvent(&self.target, event_type, Some(progress));
    }

    /// FileReader::DidStartLoading (file_reader.cc): the loadstart task of
    /// loader `generation`.
    pub fn DidStartLoading(&self, events: &dyn XMLHttpRequestEventDispatcher, generation: u64) {
        if !self.IsCurrentLoad(generation) {
            return;
        }
        self.still_firing_events.set(self.still_firing_events.get() + 1);
        self.FireEvent(events, "loadstart");
        self.still_firing_events.set(self.still_firing_events.get() - 1);
    }

    /// The finishing task of loader `generation`: the loader received all
    /// its data (FileReaderLoader::OnDataPipeReadable -> DidReceiveData)
    /// and completed. `None` when the loader was cancelled meanwhile.
    pub fn TakeLoadOutcome(&self, generation: u64) -> Option<FileReadOutcome> {
        if !self.IsCurrentLoad(generation) {
            return None;
        }
        let mut loader = self.loader.borrow_mut();
        let loader = loader.as_mut()?;
        let contents = loader.contents.take()?;
        Some(match contents {
            Ok(bytes) => {
                loader.bytes_loaded = loader.total;
                loader.finished = true;
                FileReadOutcome::Loaded {
                    bytes,
                    read_type: self.read_type.get(),
                    encoding: self.encoding.borrow().clone(),
                    blob_type: self.blob_type.borrow().clone(),
                }
            }
            Err(code) => FileReadOutcome::Failed(code),
        })
    }

    /// FileReader::DidFinishLoading (file_reader.cc) with the converted
    /// `result` (FileReaderData::AsDOMArrayBuffer / AsString).
    pub fn DidFinishLoading(&self, events: &dyn XMLHttpRequestEventDispatcher, result: Value) {
        if self.loading_state.get() == LoadingState::Aborted {
            return;
        }
        *self.result.borrow_mut() = Some(result);
        // To avoid GC collecting this FileReader while the events fire.
        self.still_firing_events.set(self.still_firing_events.get() + 1);
        // It's important that we change m_loadingState before firing any
        // events since any of the events could call abort().
        self.loading_state.set(LoadingState::None);
        let loaded = self
            .loader
            .borrow()
            .as_ref()
            .is_some_and(|loader| loader.bytes_loaded > 0);
        if loaded {
            self.FireEvent(events, "progress");
        }
        self.state.set(DONE);
        self.FireEvent(events, "load");
        // TODO(https://crbug.com/1204139): Only fire loadend event if no new
        // load was started from the load event handler.
        self.FireEvent(events, "loadend");
        self.still_firing_events.set(self.still_firing_events.get() - 1);
    }

    /// FileReader::DidFail (file_reader.cc) with the DOMException `error`
    /// of the failure's code.
    pub fn DidFail(&self, events: &dyn XMLHttpRequestEventDispatcher, error: Value) {
        if self.loading_state.get() == LoadingState::Aborted {
            return;
        }
        self.still_firing_events.set(self.still_firing_events.get() + 1);
        self.loading_state.set(LoadingState::None);
        self.state.set(DONE);
        *self.error.borrow_mut() = Some(error);
        self.FireEvent(events, "error");
        self.FireEvent(events, "loadend");
        self.still_firing_events.set(self.still_firing_events.get() - 1);
    }

    /// FileReader::abort (file_reader.cc): `error` is the AbortError
    /// DOMException.
    fn Abort(&self, events: &dyn XMLHttpRequestEventDispatcher, error: impl FnOnce() -> Value) {
        if !matches!(
            self.loading_state.get(),
            LoadingState::Loading | LoadingState::Pending
        ) {
            return;
        }
        self.loading_state.set(LoadingState::Aborted);
        // Synchronously cancel the loader before dispatching events.
        self.Terminate();
        self.still_firing_events.set(self.still_firing_events.get() + 1);
        // Setting error implicitly makes |result| return null.
        *self.error.borrow_mut() = Some(error());
        self.FireEvent(events, "abort");
        self.FireEvent(events, "loadend");
        self.still_firing_events.set(self.still_firing_events.get() - 1);
    }

    /// FileReader::result (file_reader.cc): set only once the loader
    /// finished and the state is DONE.
    pub fn Result(&self) -> HostValue {
        if self.error.borrow().is_some() {
            return HostValue::Null(JavaScriptNull);
        }
        let finished = self
            .loader
            .borrow()
            .as_ref()
            .is_some_and(|loader| loader.finished);
        if !finished || self.state.get() != DONE {
            return HostValue::Null(JavaScriptNull);
        }
        self.result
            .borrow()
            .as_ref()
            .map_or(HostValue::Null(JavaScriptNull), host)
    }

    /// FileReader::error.
    pub fn Error(&self) -> HostValue {
        self.error
            .borrow()
            .as_ref()
            .map_or(HostValue::Null(JavaScriptNull), host)
    }
}

/// ToBinaryString (file_reader_data.cc): each byte as one Latin-1 code unit.
pub fn ToBinaryString(bytes: &[u8]) -> Vec<u16> {
    bytes.iter().map(|&byte| u16::from(byte)).collect()
}

/// ToTextString (file_reader_data.cc): a plain-text TextResourceDecoder of
/// the supplied encoding when it is valid, UTF-8 otherwise; a BOM always
/// overrides it.
pub fn ToTextString(bytes: &[u8], encoding: &str) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let encoding = encoding_rs::Encoding::for_label(encoding.trim().as_bytes())
        .unwrap_or(encoding_rs::UTF_8);
    // Encoding::decode sniffs the BOM, which overrides `encoding`.
    let (text, _, _) = encoding.decode(bytes);
    text.into_owned()
}

/// ToDataURL (file_reader_data.cc): "data:" + the MIME type
/// (application/octet-stream when unknown) + ";base64," + the bytes.
pub fn ToDataURL(bytes: &[u8], data_type: &str) -> String {
    let mut url = String::from("data:");
    if data_type.is_empty() {
        // Match Firefox in defaulting to application/octet-stream when the
        // MIME type is unknown. See https://crbug.com/48368.
        url.push_str("application/octet-stream");
    } else {
        url.push_str(data_type);
    }
    url.push_str(";base64,");
    Base64Encode(bytes, &mut url);
    url
}

/// base::Base64Encode (RFC 4648 with padding).
fn Base64Encode(bytes: &[u8], out: &mut String) {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
}

/// The receiver of one generated FileReader member: wrapper `receiver` of
/// the Window's store (0 for the constructor), with the Window's event
/// invocation for the events abort() fires synchronously.
pub struct FileReaderBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub events: &'a dyn XMLHttpRequestEventDispatcher,
    /// The facade's DOMException factory (name, message).
    pub exception: &'a dyn Fn(&str, &str) -> HostValue,
    pub receiver: u64,
    /// The reads this member started (the reader and its loader
    /// generation): the Window glue posts their loader tasks.
    pub started: Vec<(Rc<FileReader>, u64)>,
}

impl FileReaderBinding<'_> {
    fn Reader(&self) -> IDLResult<Rc<FileReader>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<FileReader>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }

    fn Read(&mut self, blob: HostObjectRef, read_type: FileReadType, encoding: String) -> IDLResult<()> {
        let reader = self.Reader()?;
        let blob = NativeFromValue::<Blob>(self.store, &HostValue::Object(blob)).ok_or_else(|| {
            IDLException::TypeError("parameter 1 is not of type 'Blob'.".into())
        })?;
        // readAsText stores its encoding before ReadInternal.
        if read_type == FileReadType::Text {
            *reader.encoding.borrow_mut() = encoding;
        }
        let generation = reader.ReadInternal(&blob, read_type, self.store.IsContextDestroyed())?;
        self.started.push((reader, generation));
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/fileapi/file_reader.cc
impl FileReaderImpl for FileReaderBinding<'_> {
    /// FileReader::Create (file_reader.cc): a new reader over a new
    /// EventTarget.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        let id = self.store.Allocate();
        let target = self
            .store
            .CreateEventTarget(id)
            .ok_or(IDLException::NotImplemented)?;
        let reader = FileReader::new(target);
        self.store.StoreAt(id, reader.clone());
        self.store.Trace(reader);
        Ok(HostObjectRef { id })
    }
    fn readAsArrayBuffer(&mut self, blob: HostObjectRef) -> IDLResult<()> {
        self.Read(blob, FileReadType::ArrayBuffer, String::new())
    }
    fn readAsBinaryString(&mut self, blob: HostObjectRef) -> IDLResult<()> {
        self.Read(blob, FileReadType::BinaryString, String::new())
    }
    fn readAsText(&mut self, blob: HostObjectRef, encoding: Option<DOMString>) -> IDLResult<()> {
        let encoding = encoding.map(|encoding| encoding.ToText()).unwrap_or_default();
        self.Read(blob, FileReadType::Text, encoding)
    }
    fn readAsDataURL(&mut self, blob: HostObjectRef) -> IDLResult<()> {
        self.Read(blob, FileReadType::DataURL, String::new())
    }
    fn abort(&mut self) -> IDLResult<()> {
        let reader = self.Reader()?;
        let (name, message) = FileErrorException(FileErrorCode::Abort);
        let exception = self.exception;
        reader.Abort(self.events, || value(exception(name, message)));
        self.store.Trace(reader);
        Ok(())
    }
    fn getReadyState(&self) -> IDLResult<u16> {
        Ok(self.Reader()?.state.get())
    }
}
