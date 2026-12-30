//! ClipboardItem behind its generated `ClipboardItemImpl`
//! (idl/clipboard_item.idl; Chromium modules/clipboard/clipboard_item.cc
//! at 6c1d401f). It binds here, beside Blob, because its ClipboardItemData
//! union and getType's result are this area's Blob; navigator.clipboard's
//! read / write (the window area's host members) reach it through the
//! facade (`dom_bindings::async_clipboard`).
//!
//! An item is either eager (AccessMode::kEager: created by script, its
//! representations the converted `Promise<(DOMString or Blob)>` values in
//! record order) or lazy (AccessMode::kLazy: created by Clipboard.read(),
//! its MIME types the clipboard's available formats, read on getType
//! through the frame's SystemClipboard; ReadClipboardDataOnClipboardItem-
//! GetType is a stable runtime feature at this revision).
//!
//! The promises are retained script values traced from the item's wrapper
//! (ClipboardItem::Trace: representations_, representations_with_resolvers_).
//!
//! Gaps: a lazy item has no clipboard sequence number to compare (the
//! frame's SystemClipboardHost exposes none), so
//! HasClipboardChangedSinceClipboardRead (clipboard_item.cc:274-287) never
//! rejects with "Clipboard data has changed"; a lazy read resolves in the
//! getType call instead of after ClipboardReader's asynchronous OS read and
//! background UTF-8 encode (clipboard_reader.cc:84-138); the lazy-read
//! metrics are not recorded.

use crate::blob::Blob;
use crate::idl::ClipboardItemImpl;
use crate::script_tasks::{NewResolver, Settle, Thrown};
use crate::script_value::{host, value};
use crate::window_fetch::WindowFetchStore;
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
    JavaScriptNativeFunction,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLRecord, IDLResult};

/// ui::kMimeTypePlainText, kMimeTypeHtml, kMimeTypeSvg, kMimeTypePng
/// (ui/base/clipboard/clipboard_constants.h:21,33,36,40).
pub const MIME_TYPE_PLAIN_TEXT: &str = "text/plain";
pub const MIME_TYPE_HTML: &str = "text/html";
pub const MIME_TYPE_SVG: &str = "image/svg+xml";
pub const MIME_TYPE_PNG: &str = "image/png";
/// ui::kWebClipboardFormatPrefix (clipboard_constants.h:182).
pub const WEB_CLIPBOARD_FORMAT_PREFIX: &str = "web ";
/// ui::kMaxRegisteredClipboardFormats (clipboard_constants.h:179).
pub const MAX_REGISTERED_CLIPBOARD_FORMATS: usize = 100;
/// mojom::blink::ClipboardHost::kMaxFormatSize (clipboard.mojom:100).
const MAX_FORMAT_SIZE: usize = 1024;

/// ClipboardItem::AccessMode (clipboard_item.h:44-47).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessMode {
    /// Created by web author for clipboard write.
    Eager,
    /// Created by `clipboard.read()` for lazy read.
    Lazy,
}

/// ClipboardItem::GetSystemClipboard + ClipboardReader::Create(format)->Read()
/// (clipboard_item.cc:256-272) for a lazy item: the bytes of `format` read
/// from the frame's SystemClipboard (ClipboardTextReader's UTF-8 encoded
/// plain text), or `None` when the frame has no SystemClipboard or no
/// reader reads `format` (ResolveFormatData with a null Blob). The facade
/// supplies it over its SystemClipboardHost when Clipboard.read() creates
/// the item.
pub type ClipboardFormatReader = Rc<dyn Fn(&str) -> Option<Vec<u8>>>;

/// HttpUtil::IsTokenChar (net/http/http_util.cc:569-582, RFC 7230 3.2.6).
fn IsTokenChar(c: u8) -> bool {
    !(c >= 0x7F
        || c <= 0x20
        || matches!(
            c,
            b'(' | b')' | b'<' | b'>' | b'@' | b',' | b';' | b':' | b'\\' | b'"' | b'/' | b'['
                | b']' | b'?' | b'=' | b'{' | b'}'
        ))
}

/// HttpUtil::IsToken (http_util.cc:588-596).
fn IsToken(string: &str) -> bool {
    !string.is_empty() && string.bytes().all(IsTokenChar)
}

/// net::ParseMimeTypeWithoutParameter (net/base/mime_util.cc:629-648): the
/// top-level type and subtype of a "type/subtype" string.
fn ParseMimeTypeWithoutParameter(type_string: &str) -> Option<(&str, &str)> {
    let components: Vec<&str> = type_string.split('/').collect();
    let [top_level_type, subtype] = components.as_slice() else {
        return None;
    };
    let top_level_type = top_level_type.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let subtype = subtype.trim_end_matches(|c: char| c.is_ascii_whitespace());
    if !IsToken(top_level_type) || !IsToken(subtype) {
        return None;
    }
    Some((top_level_type, subtype))
}

/// Clipboard::ParseWebCustomFormat (clipboard.cc:146-161): the MIME type
/// after a "web " prefix, or the empty string.
pub fn ParseWebCustomFormat(format: &str) -> String {
    if let Some(suffix) = format.strip_prefix(WEB_CLIPBOARD_FORMAT_PREFIX) {
        if let Some((top_level_type, subtype)) = ParseMimeTypeWithoutParameter(suffix) {
            return format!("{top_level_type}/{subtype}");
        }
    }
    String::new()
}

/// ClipboardItem::supports (clipboard_item.cc:324-337). `length` is the
/// type's length in UTF-16 code units (String::length).
pub fn Supports(kind: &str, length: usize) -> bool {
    if length >= MAX_FORMAT_SIZE {
        return false;
    }
    if !ParseWebCustomFormat(kind).is_empty() {
        return true;
    }
    // TODO(https://crbug.com/1029857): Add support for other types.
    // ClipboardSvgWriter parses the document before serializing it.
    kind == MIME_TYPE_PNG
        || kind == MIME_TYPE_PLAIN_TEXT
        || kind == MIME_TYPE_HTML
        || (kind == MIME_TYPE_SVG && foundation::WEB_MODULES.xml.is_some())
}

/// ClipboardItem (clipboard_item.h).
pub struct ClipboardItem {
    /// `representations_`: built-in and web custom MIME types with their
    /// `Promise<(DOMString or Blob)>` (an eager item).
    representations: Vec<(String, Value)>,
    /// `custom_format_types_`: the types with a "web " prefix.
    custom_format_types: Vec<String>,
    /// `mime_types_`: the MIME types available for a lazy item.
    mime_types: Vec<String>,
    access_mode: AccessMode,
    /// `representations_with_resolvers_`: the promise getType returned for
    /// each lazily read type (later calls share it).
    representations_with_resolvers: RefCell<Vec<(String, Value)>>,
    /// The frame's SystemClipboard reader of a lazy item.
    reader: Option<ClipboardFormatReader>,
}

impl ScriptNativeObject for ClipboardItem {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ClipboardItem"
    }
    // ClipboardItem::Trace (clipboard_item.cc:339-345): representations_ and
    // representations_with_resolvers_.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        for (_, promise) in &self.representations {
            visit(promise.clone());
        }
        for (_, promise) in self.representations_with_resolvers.borrow().iter() {
            visit(promise.clone());
        }
    }
}

impl ClipboardItem {
    /// ClipboardItem::ClipboardItem(representations) (clipboard_item.cc:
    /// 102-136): each type with its promise; a "web " type keeps its
    /// parsed custom format, prefixed again, and is recorded as custom.
    pub fn FromRepresentations(representations: Vec<(String, HostValue)>) -> Self {
        let mut item = Self {
            representations: Vec::with_capacity(representations.len()),
            custom_format_types: Vec::new(),
            mime_types: Vec::new(),
            access_mode: AccessMode::Eager,
            representations_with_resolvers: RefCell::new(Vec::new()),
            reader: None,
        };
        for (kind, promise) in representations {
            let web_custom_format = ParseWebCustomFormat(&kind);
            if web_custom_format.is_empty() {
                // Any arbitrary type can be added to ClipboardItem, but there
                // may not be any read/write support for that type.
                item.representations.push((kind, value(promise)));
            } else {
                // Types with "web " prefix are special, so we do some level of
                // MIME type parsing here to get a valid web custom format type.
                let web_custom_format_string = format!("{WEB_CLIPBOARD_FORMAT_PREFIX}{web_custom_format}");
                item.representations.push((web_custom_format_string.clone(), value(promise)));
                item.custom_format_types.push(web_custom_format_string);
            }
        }
        item
    }

    /// ClipboardItem::ClipboardItem(mime_types, ..., AccessMode::kLazy)
    /// (clipboard_item.cc:67-100): the clipboard's available formats, read
    /// on getType through `reader`.
    pub fn Lazy(mime_types: Vec<String>, reader: ClipboardFormatReader) -> Self {
        let mut item = Self {
            representations: Vec::new(),
            custom_format_types: Vec::new(),
            mime_types: Vec::with_capacity(mime_types.len()),
            access_mode: AccessMode::Lazy,
            representations_with_resolvers: RefCell::new(Vec::new()),
            reader: Some(reader),
        };
        for mime_type in mime_types {
            let web_custom_format = ParseWebCustomFormat(&mime_type);
            if web_custom_format.is_empty() {
                item.mime_types.push(mime_type);
            } else {
                let web_custom_format_string = format!("{WEB_CLIPBOARD_FORMAT_PREFIX}{web_custom_format}");
                item.mime_types.push(web_custom_format_string.clone());
                item.custom_format_types.push(web_custom_format_string);
            }
        }
        item
    }

    /// ClipboardItem::types (clipboard_item.cc:138-155).
    pub fn Types(&self) -> Vec<String> {
        match self.access_mode {
            AccessMode::Lazy => self.mime_types.clone(),
            AccessMode::Eager => self.representations.iter().map(|(kind, _)| kind.clone()).collect(),
        }
    }

    /// ClipboardItem::GetRepresentations (clipboard_item.h:94-97): each type
    /// with its promise's live script value.
    pub fn Representations(&self) -> Vec<(String, HostValue)> {
        self.representations
            .iter()
            .map(|(kind, promise)| (kind.clone(), host(promise)))
            .collect()
    }

    /// ClipboardItem::CustomFormats (clipboard_item.h:100).
    pub fn CustomFormats(&self) -> &[String] {
        &self.custom_format_types
    }
}

/// The value of a Web IDL `(DOMString or Blob)` conversion of `value` as a
/// Blob (UnionToBlobResolverFunction::React, clipboard_item.cc:35-45): a
/// Blob is itself; any other value converts to a DOMString, whose UTF-8
/// bytes become a Blob of `mime_type`. `Err` carries the exception ToString
/// threw.
fn UnionToBlob<S: WindowFetchStore>(
    store: &S,
    runtime: &mut dyn JavaScriptHostRuntime,
    value: HostValue,
    mime_type: &str,
) -> Result<HostValue, HostValue> {
    if crate::blob::FromValue(store, &value).is_some() {
        return Ok(value);
    }
    let text = StringValue(runtime, &value)?;
    // ClipboardItem::getType() returns a Blob, so we need to convert the
    // string to a Blob here.
    let blob = Blob::FromBytes(Arc::from(text.into_bytes()), mime_type.to_owned());
    let id = crate::blob::Wrap(store, blob).id;
    Ok(store.NativeValue(id))
}

/// The DOMString conversion of `value` (ToString, which may run author
/// code); `Err` carries what it threw. Lone surrogates become U+FFFD, as
/// StringUtf8Adaptor encodes them.
pub fn StringValue(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> Result<String, HostValue> {
    match value {
        HostValue::String(text) => return Ok(text.clone()),
        HostValue::String16(units) => return Ok(String::from_utf16_lossy(units)),
        _ => {}
    }
    if let Some(units) = runtime.PrimitiveString(value) {
        return Ok(String::from_utf16_lossy(&units));
    }
    let result = runtime.ToString(value);
    if let Some(thrown) = Thrown(runtime, &result) {
        return Err(thrown);
    }
    Ok(match result.value {
        HostValue::String(text) => text,
        HostValue::String16(units) => String::from_utf16_lossy(&units),
        other => runtime
            .PrimitiveString(&other)
            .map(|units| String::from_utf16_lossy(&units))
            .unwrap_or_default(),
    })
}

/// UnionToBlobResolverFunction (clipboard_item.cc:27-49) and the rejection
/// step of the derived promise getType returns: ScriptPromise::Then's
/// reactions settling `resolve` / `reject` of the derived promise.
struct UnionToBlobResolverFunction<S> {
    owner: Weak<S>,
    mime_type: String,
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    fulfilled: bool,
}

impl<S: WindowFetchStore> JavaScriptNativeFunction for UnionToBlobResolverFunction<S> {
    fn Call(&self, runtime: &mut dyn JavaScriptHostRuntime, _receiver: &HostValue, arguments: &[HostValue]) -> HostResult {
        // The fulfilled (DOMString or Blob) value, a Blob as its wrapper.
        let value = runtime.HostArgument(&arguments.first().cloned().unwrap_or_default());
        if !self.fulfilled {
            // The representation's rejection rejects the derived promise.
            Settle(runtime, &self.reject, value);
            return HostResult::default();
        }
        let Some(owner) = self.owner.upgrade() else {
            return HostResult::default();
        };
        match UnionToBlob(&*owner, runtime, value, &self.mime_type) {
            Ok(blob) => Settle(runtime, &self.resolve, blob),
            Err(thrown) => Settle(runtime, &self.reject, thrown),
        }
        HostResult::default()
    }
}

/// The receiver of one generated ClipboardItem member: wrapper `receiver`
/// (0 for the constructor and supports) of the Window's store, with the
/// realm runtime its promises are created in.
pub struct ClipboardItemBinding<'a, S: WindowFetchStore> {
    pub store: &'a S,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    pub receiver: u64,
}

impl<S: WindowFetchStore> ClipboardItemBinding<'_, S> {
    fn Item(&self) -> IDLResult<Rc<ClipboardItem>> {
        crate::wrapper_store::NativeFromValue::<ClipboardItem>(
            self.store,
            &HostValue::Object(HostObjectRef { id: self.receiver }),
        )
        .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }

    /// The eager getType: `promise`.Then(UnionToBlobResolverFunction(type))
    /// (clipboard_item.cc:201-207).
    fn ThenUnionToBlob(&mut self, promise: &HostValue, mime_type: &str) -> IDLResult<HostValue> {
        let store = self.store;
        let runtime: &mut dyn JavaScriptHostRuntime = &mut *self.runtime;
        let derived = NewResolver(runtime)?;
        let reaction = |fulfilled: bool, runtime: &mut dyn JavaScriptHostRuntime| {
            let function = runtime.CreateNativeFunction(Rc::new(UnionToBlobResolverFunction {
                owner: store.WeakSelf(),
                mime_type: mime_type.to_owned(),
                resolve: derived.resolve.clone(),
                reject: derived.reject.clone(),
                fulfilled,
            }));
            runtime.CallableFunction(&function.value)
        };
        let (Some(fulfilled), Some(rejected)) = (reaction(true, runtime), reaction(false, runtime)) else {
            return Err(IDLException::TypeError("Illegal invocation".into()));
        };
        crate::promise::Completed(runtime.PerformPromiseThen(promise, &fulfilled, &rejected))?;
        Ok(derived.promise)
    }

    /// The lazy getType (clipboard_item.cc:215-253) with
    /// ReadRepresentationFromClipboardReader and ResolveFormatData
    /// (clipboard_item.cc:157-196, 256-272).
    fn LazyGetType(&mut self, item: &Rc<ClipboardItem>, kind: &str) -> IDLResult<HostValue> {
        if self.store.IsContextDestroyed() {
            // !GetExecutionContext(): an empty ScriptPromise.
            return Ok(HostValue::default());
        }
        // Return cached promise if we've already started reading this type.
        // This ensures multiple getType() calls for the same type share the
        // same promise.
        if let Some((_, promise)) = item
            .representations_with_resolvers
            .borrow()
            .iter()
            .find(|(cached, _)| cached == kind)
        {
            return Ok(host(promise));
        }
        if !item.mime_types.iter().any(|mime_type| mime_type == kind) {
            // If we get here, the type was not found.
            return Err(IDLException::DOM("NotFoundError", "The type was not found"));
        }
        // Create the promise resolver first, then store it.
        let resolver = NewResolver(self.runtime)?;
        item.representations_with_resolvers
            .borrow_mut()
            .push((kind.to_owned(), value(resolver.promise.clone())));
        self.store.Trace(item.clone());
        let bytes = item.reader.as_ref().and_then(|reader| reader(kind));
        match bytes {
            Some(bytes) => {
                // ClipboardTextReader::NextRead: Blob::Create(utf8_bytes,
                // kMimeTypePlainText), created even when empty.
                let blob = Blob::FromBytes(Arc::from(bytes), kind.to_owned());
                let id = crate::blob::Wrap(self.store, blob).id;
                let blob = self.store.NativeValue(id);
                Settle(self.runtime, &resolver.resolve, blob);
            }
            None => {
                let error = self.store.Exception("InvalidStateError", "Failed to read clipboard data.");
                Settle(self.runtime, &resolver.reject, error);
            }
        }
        Ok(resolver.promise)
    }
}

// cpp: third_party/blink/renderer/modules/clipboard/clipboard_item.cc
impl<S: WindowFetchStore> ClipboardItemImpl for ClipboardItemBinding<'_, S> {
    /// ClipboardItem::Create (clipboard_item.cc:51-65) after the bindings
    /// converted each record value to a `Promise<(DOMString or Blob)>`
    /// (Web IDL "converting to a promise type": PromiseResolve).
    fn Constructor(&mut self, items: IDLRecord<HostValue>) -> IDLResult<HostObjectRef> {
        let mut representations = Vec::with_capacity(items.0.len());
        for (kind, data) in items.0 {
            let promise = crate::promise::Completed(self.runtime.PromiseResolve(&data))?;
            representations.push((kind.ToText(), promise));
        }
        // Check that incoming dictionary isn't empty. If it is, it's possible
        // that Javascript bindings implicitly converted an Object (like a
        // ScriptPromise<V8UnionBlobOrString>) into {}, an empty dictionary.
        if representations.is_empty() {
            return Err(IDLException::TypeError("Empty dictionary argument".into()));
        }
        let item = Rc::new(ClipboardItem::FromRepresentations(representations));
        let id = self.store.Allocate();
        self.store.StoreAt(id, item.clone());
        self.store.Trace(item);
        Ok(HostObjectRef { id })
    }

    fn types(&self) -> IDLResult<Vec<DOMString>> {
        Ok(self.Item()?.Types().into_iter().map(DOMString::Text).collect())
    }

    /// ClipboardItem::getType (clipboard_item.cc:198-254).
    fn getType(&mut self, kind: DOMString) -> IDLResult<HostValue> {
        let item = self.Item()?;
        let kind = kind.ToText();
        if item.access_mode != AccessMode::Lazy {
            let promise = item
                .representations
                .iter()
                .find(|(representation, _)| *representation == kind)
                .map(|(_, promise)| host(promise));
            return match promise {
                Some(promise) => self.ThenUnionToBlob(&promise, &kind),
                // For non-lazy ClipboardItems, if type wasn't found above,
                // reject.
                None => Err(IDLException::DOM("NotFoundError", "The type was not found")),
            };
        }
        self.LazyGetType(&item, &kind)
    }

    fn supports(&mut self, kind: DOMString) -> IDLResult<bool> {
        Ok(Supports(&kind.ToText(), kind.Length()))
    }
}

/// One generated ClipboardItem member on wrapper `receiver`.
pub fn Dispatch<'a, S: WindowFetchStore>(
    store: &'a S,
    runtime: &'a mut dyn JavaScriptHostRuntime,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = ClipboardItemBinding {
        store,
        runtime,
        receiver,
    };
    crate::idl::DispatchClipboardItem(&mut binding, operation, member, arguments)
}
