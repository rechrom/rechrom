//! Blob and File behind their generated `BlobImpl` / `FileImpl`
//! (idl/blob.idl, idl/file.idl, idl/blob_property_bag.idl,
//! idl/file_property_bag.idl). Chromium core/fileapi/blob.cc:148-359 and
//! file.cc:118-148,318-322.
//!
//! Blink's Blob holds a BlobDataHandle; a File is a Blob with a name, a
//! modification time and an optional backing path. Here the immutable
//! data owner is the File API value root's canonical `fileapi::File`
//! (its backing: memory bytes or a lazily read native file, its content
//! type and source identity), shared by `Arc` with FormData entries,
//! DataTransfer and file inputs. A plain Blob carries its data in an
//! unnamed `fileapi::File`. The wrapper identity is the data owner's, so a
//! File value read back from a FormData entry is the File object script
//! appended (form_data.cc keeps the File member).
//!
//! Routed: the facade dispatches the generated members through
//! `body_bindings::DispatchBody` (crates/script/webapi/README.md).

use crate::idl::{
    BlobImpl, BlobPropertyBag, EndingType, FileImpl, FilePropertyBag,
};
use crate::promise::{RejectedWith, ResolveBytes, Resolved, UTF8Decode};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::script::ScriptNativeObject;
use interaction::fileapi::File;
use javascript::javascript_runtime::{HostObjectRef, HostValue, JavaScriptHostRuntime};
use std::{any::Any, rc::Rc, sync::Arc};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// Blob / File (blob.h, file.h): the shared immutable data owner.
pub struct Blob {
    data: Arc<File>,
    is_file: bool,
}

impl Blob {
    /// A Blob over `bytes` (Blob::Create(span, content_type), blob.cc:170).
    pub fn FromBytes(bytes: Arc<[u8]>, content_type: String) -> Rc<Self> {
        Rc::new(Self {
            data: File::Create(String::new(), content_type, File::NowMilliseconds(), bytes),
            is_file: false,
        })
    }
    /// The File object of a canonical File value (a FormData entry, a file
    /// input's FileList item, DataTransfer).
    pub fn FromFile(file: Arc<File>) -> Rc<Self> {
        Rc::new(Self {
            data: file,
            is_file: true,
        })
    }
    /// The canonical File value: the data owner of a File, or the unnamed
    /// owner of a Blob's data.
    pub fn Data(&self) -> &Arc<File> {
        &self.data
    }
    pub fn IsFile(&self) -> bool {
        self.is_file
    }
    /// Blob::type.
    pub fn Type(&self) -> &str {
        self.data.type_()
    }
    /// Blob::size: a native file's snapshot length (File::
    /// CaptureSnapshotIfNeeded), or the memory bytes' length.
    pub fn Size(&self) -> IDLResult<u64> {
        if let Ok(size) = self.data.TrySize() {
            return Ok(size as u64);
        }
        self.data
            .SnapshotMetadataSync()
            .map(|metadata| metadata.length as u64)
            .map_err(|error| IDLException::DOM("NotReadableError", error.to_string()))
    }
    /// The Blob's bytes (BlobBytesConsumer / FileReaderLoader reading the
    /// BlobDataHandle): memory bytes, or the native file read through the
    /// admitted reader.
    pub fn Bytes(&self) -> IDLResult<Arc<[u8]>> {
        self.data
            .ReadBytesSync()
            .map_err(|error| IDLException::DOM("NotReadableError", error.to_string()))
    }
    /// File::lastModified (file.cc:318-322): a File's modification time.
    pub fn LastModified(&self) -> i64 {
        self.data
            .TryLastModified()
            .or_else(|_| self.data.SnapshotMetadataSync().map(|metadata| metadata.last_modified))
            .unwrap_or_else(|_| File::NowMilliseconds())
    }
    /// Blob::NormalizeType (blob.cc:346-359): a type with a code unit
    /// outside U+0020..U+007E (IsValidBlobType), or longer than 65535, is
    /// the empty string; otherwise its ASCII lowercase.
    pub fn NormalizeType(content_type: &str) -> String {
        if content_type.encode_utf16().count() > 65535
            || !content_type.chars().all(|c| ('\u{20}'..='\u{7E}').contains(&c))
        {
            return String::new();
        }
        content_type.to_ascii_lowercase()
    }
    /// Blob::ClampSliceOffsets (blob.cc:210-232).
    pub fn ClampSliceOffsets(size: u64, start: &mut i64, end: &mut i64) {
        let size = size.min(i64::MAX as u64) as i64;
        if *start < 0 {
            *start += size;
        }
        if *end < 0 {
            *end += size;
        }
        if *start < 0 {
            *start = 0;
        }
        if *end < 0 {
            *end = 0;
        }
        if *start >= size {
            *start = 0;
            *end = 0;
        } else if *end < *start {
            *end = *start;
        } else if *end > size {
            *end = size;
        }
    }
}

impl ScriptNativeObject for Blob {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    /// The data owner's identity: one wrapper per File value.
    fn ScriptIdentity(&self) -> usize {
        Arc::as_ptr(&self.data) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        if self.is_file {
            "File"
        } else {
            "Blob"
        }
    }
}

/// BlobData::AppendText's line-ending normalization
/// (NormalizeLineEndingsToNative, platform/text/line_ending.cc): CRLF on
/// Windows, LF elsewhere.
fn NormalizeLineEndingsToNative(text: &str, crlf: bool) -> String {
    let lf = text.replace("\r\n", "\n").replace('\r', "\n");
    if crlf {
        lf.replace('\n', "\r\n")
    } else {
        lf
    }
}

/// The wrapper id of `blob` in the Window's store (its existing wrapper
/// when the data owner has one).
pub fn Wrap(store: &dyn FetchBindingsHost, blob: Rc<Blob>) -> HostObjectRef {
    HostObjectRef {
        id: store.EnsureObject(blob),
    }
}

/// The Blob a script value wraps (V8Blob::ToWrappable).
pub fn FromValue(store: &dyn FetchBindingsHost, value: &HostValue) -> Option<Rc<Blob>> {
    NativeFromValue::<Blob>(store, value)
}

/// Blob::PopulateBlobData (blob.cc:181-208): the bytes of the converted
/// BlobPart sequence (ArrayBuffer and ArrayBufferView cross as copied
/// bytes, a Blob as its wrapper, a USVString as its text).
pub fn PopulateBlobData(
    store: &dyn FetchBindingsHost,
    parts: &[HostValue],
    normalize_line_endings_to_native: bool,
) -> IDLResult<Vec<u8>> {
    let mut data = Vec::new();
    let crlf = store.Preferences().native_crlf;
    for part in parts {
        match part {
            HostValue::Bytes(bytes) => data.extend_from_slice(bytes),
            HostValue::String(text) => {
                AppendText(&mut data, text, normalize_line_endings_to_native, crlf)
            }
            HostValue::String16(units) => AppendText(
                &mut data,
                &String::from_utf16_lossy(units),
                normalize_line_endings_to_native,
                crlf,
            ),
            value => {
                let blob = FromValue(store, value).ok_or_else(|| {
                    IDLException::TypeError(
                        "The provided value is not of type '(ArrayBuffer or ArrayBufferView or Blob or USVString)'."
                            .into(),
                    )
                })?;
                data.extend_from_slice(&blob.Bytes()?);
            }
        }
    }
    Ok(data)
}

/// BlobData::AppendText: the UTF-8 bytes of `text`.
fn AppendText(data: &mut Vec<u8>, text: &str, normalize_line_endings_to_native: bool, crlf: bool) {
    if normalize_line_endings_to_native {
        data.extend_from_slice(NormalizeLineEndingsToNative(text, crlf).as_bytes());
    } else {
        data.extend_from_slice(text.as_bytes());
    }
}

/// The receiver of one generated Blob / File member: wrapper `receiver`
/// (0 for a constructor) of the Window's store, with the realm runtime the
/// promise-returning members settle their promises in.
pub struct BlobBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    /// The facade's DOMException factory (name, message).
    pub exception: &'a dyn Fn(&str, &str) -> HostValue,
    pub receiver: u64,
}

impl BlobBinding<'_> {
    fn Blob(&self) -> IDLResult<Rc<Blob>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<Blob>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }
    fn File(&self) -> IDLResult<Rc<Blob>> {
        let blob = self.Blob()?;
        if !blob.is_file {
            return Err(IDLException::TypeError("Illegal invocation".into()));
        }
        Ok(blob)
    }
    fn Bind(&self, blob: Rc<Blob>) -> HostObjectRef {
        let id = self.store.Allocate();
        self.store.StoreAt(id, blob);
        HostObjectRef { id }
    }
}

impl BlobImpl for BlobBinding<'_> {
    /// Blob::Create (blob.cc:148-168).
    fn Constructor(
        &mut self,
        blob_parts: Option<Vec<HostValue>>,
        options: BlobPropertyBag,
    ) -> IDLResult<HostObjectRef> {
        let native = matches!(options.endings, EndingType::Native);
        let content_type = Blob::NormalizeType(&options.r#type.ToText());
        let data = PopulateBlobData(self.store, &blob_parts.unwrap_or_default(), native)?;
        Ok(self.Bind(Blob::FromBytes(Arc::from(data), content_type)))
    }
    fn size(&self) -> IDLResult<u64> {
        self.Blob()?.Size()
    }
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Blob()?.Type().to_owned()))
    }
    /// Blob::slice (blob.cc:234-247): a new Blob over the clamped range.
    fn slice(&mut self, start: i64, end: i64, content_type: DOMString) -> IDLResult<HostObjectRef> {
        let blob = self.Blob()?;
        let bytes = blob.Bytes()?;
        let (mut start, mut end) = (start, end);
        Blob::ClampSliceOffsets(bytes.len() as u64, &mut start, &mut end);
        let content_type = Blob::NormalizeType(&content_type.ToText());
        let slice: Arc<[u8]> = Arc::from(&bytes[start as usize..end as usize]);
        Ok(self.Bind(Blob::FromBytes(slice, content_type)))
    }
    /// Blob::text (blob.cc:287-297): the UTF-8 decoded bytes.
    fn text(&mut self) -> IDLResult<HostValue> {
        match self.Blob().and_then(|blob| blob.Bytes()) {
            Ok(bytes) => Resolved(self.runtime, HostValue::String(UTF8Decode(&bytes))),
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
    /// Blob::bytes (core/fileapi/blob.cc:311-320), also inherited by File.
    fn bytes(&mut self) -> IDLResult<HostValue> {
        match self.Blob().and_then(|blob| blob.Bytes()) {
            Ok(bytes) => ResolveBytes(self.runtime, &bytes),
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
    /// Blob::arrayBuffer (blob.cc:299-309): a new ArrayBuffer of the bytes.
    fn arrayBuffer(&mut self) -> IDLResult<HostValue> {
        match self.Blob().and_then(|blob| blob.Bytes()) {
            Ok(bytes) => Resolved(self.runtime, HostValue::Bytes(bytes)),
            Err(error) => RejectPromise(self.runtime, self.exception, error),
        }
    }
}

impl FileImpl for BlobBinding<'_> {
    /// File::Create (file.cc:118-148).
    fn Constructor(
        &mut self,
        file_bits: Vec<HostValue>,
        file_name: DOMString,
        options: FilePropertyBag,
    ) -> IDLResult<HostObjectRef> {
        let last_modified = options.lastModified.unwrap_or_else(File::NowMilliseconds);
        let native = matches!(options.endings, EndingType::Native);
        let content_type = Blob::NormalizeType(&options.r#type.ToText());
        let data = PopulateBlobData(self.store, &file_bits, native)?;
        let file = File::Create(file_name.ToText(), content_type, last_modified, Arc::from(data));
        Ok(self.Bind(Blob::FromFile(file)))
    }
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.File()?.data.name().to_owned()))
    }
    fn lastModified(&self) -> IDLResult<i64> {
        Ok(self.File()?.LastModified())
    }
    fn webkitRelativePath(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.File()?.data.webkitRelativePath().to_owned()))
    }
}

/// The exception `error` of a promise-returning operation, as Blink's
/// bindings reject its promise. A TypeError, RangeError or DOMException
/// (the NotReadableError of a failed native read) is thrown through the
/// member's ExceptionState: it is raised to the generated wrapper, whose
/// binding member adds the member's ExceptionContext ("Failed to execute
/// 'text' on 'Response': ...", exception_state.cc AddExceptionContext) and
/// whose promise body rejects with it (ExceptionToRejectPromiseScope,
/// `idlRejected`). A rethrown script value rejects unchanged, as
/// RethrowV8Exception does.
pub(crate) fn RejectPromise(
    runtime: &mut dyn JavaScriptHostRuntime,
    _exception: &dyn Fn(&str, &str) -> HostValue,
    error: IDLException,
) -> IDLResult<HostValue> {
    RejectedWith(runtime, error.IntoThrown()?)
}
