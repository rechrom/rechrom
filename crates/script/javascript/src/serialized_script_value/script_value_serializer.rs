//! The platform-object half of structured serialization: Blink's
//! V8ScriptValueSerializer::WriteHostObject / WriteDOMObject and
//! V8ScriptValueDeserializer::ReadHostObject / ReadDOMObject
//! (bindings/core/v8/serialization/v8_script_value_serializer.cc:435-951,
//! 960-990 and v8_script_value_deserializer.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15), with the transferable
//! extraction of V8ScriptValueSerializer::ExtractTransferable
//! (v8_script_value_serializer.cc:89-218).
//!
//! The engine-neutral storage writes a platform object as one host object
//! (`structured_value::wire::C_HOST`) whose payload a
//! [`ScriptValueSerializerDelegate`] writes and reads: the
//! [`serialization_tag`] first (WriteAndRequireInterfaceTag), then the
//! object's fields as Blink writes them. Fields are fixed-width
//! little-endian (this is not the V8 varint wire format); strings are
//! UTF-8 with a length. The delegate is the realm's bindings (the Window's
//! `webapi` facade); bootstrap-implemented interfaces (CryptoKey, a dedicated
//! worker's Blob / File / DOMException) register script hooks that write
//! the same payloads.

use crate::javascript_runtime::{HostObjectId, HostValue};

/// bindings/core/v8/serialization/serialization_tag.h (the tags of the
/// platform objects Rechrom serializes).
#[allow(non_upper_case_globals)]
pub mod serialization_tag {
    /// index:uint32_t -> MessagePort (the message's transferred ports).
    pub const kMessagePortTag: u8 = b'M';
    /// uuid, type, size -> Blob (Rechrom: the BlobDataHandle's bytes
    /// travel inline, see `webapi`'s serializer).
    pub const kBlobTag: u8 = b'b';
    /// RawFile -> File.
    pub const kFileTag: u8 = b'f';
    /// length:uint32_t, files:RawFile[length] -> FileList.
    pub const kFileListTag: u8 = b'l';
    /// Image settings, width, height, pixel data -> ImageData.
    pub const kImageDataTag: u8 = b'#';
    /// Image settings, width, height, pixel data -> ImageBitmap.
    pub const kImageBitmapTag: u8 = b'g';
    /// index:uint32_t -> ImageBitmap (a transferred ImageBitmap).
    pub const kImageBitmapTransferTag: u8 = b'G';
    /// index, width, height, id, ... -> OffscreenCanvas (transferred).
    pub const kOffscreenCanvasTransferTag: u8 = b'H';
    /// index:uint32_t -> ReadableStream (transferred).
    pub const kReadableStreamTransferTag: u8 = b'r';
    /// index:uint32_t -> TransformStream (transferred).
    pub const kTransformStreamTransferTag: u8 = b'm';
    /// index:uint32_t -> WritableStream (transferred).
    pub const kWritableStreamTransferTag: u8 = b'w';
    /// x, y, z, w: Double.
    pub const kDOMPointTag: u8 = b'Q';
    pub const kDOMPointReadOnlyTag: u8 = b'W';
    /// x, y, width, height: Double.
    pub const kDOMRectTag: u8 = b'E';
    pub const kDOMRectReadOnlyTag: u8 = b'R';
    /// p1, p2, p3, p4: four DOMPoints of four Doubles.
    pub const kDOMQuadTag: u8 = b'T';
    /// m11..m44: 16 Double.
    pub const kDOMMatrixTag: u8 = b'Y';
    pub const kDOMMatrixReadOnlyTag: u8 = b'U';
    /// a..f: 6 Double.
    pub const kDOMMatrix2DTag: u8 = b'I';
    pub const kDOMMatrix2DReadOnlyTag: u8 = b'O';
    /// subtag:byte, props, usages:uint32_t, keyData -> CryptoKey.
    pub const kCryptoKeyTag: u8 = b'K';
    /// name:String, message:String, stack:String -> DOMException.
    pub const kDOMExceptionTag: u8 = b'x';
}

/// The payload writer a [`ScriptValueSerializerDelegate`] writes one
/// platform object with (V8ScriptValueSerializer's WriteTag / WriteUint32
/// / WriteUint64 / WriteDouble / WriteUTF8String / WriteRawBytes).
pub struct ScriptValueWriter<'a> {
    bytes: Vec<u8>,
    for_storage: bool,
    read_typed_array: &'a mut dyn FnMut(&HostValue) -> Option<Vec<u8>>,
}

impl<'a> ScriptValueWriter<'a> {
    pub(crate) fn new(
        for_storage: bool,
        read_typed_array: &'a mut dyn FnMut(&HostValue) -> Option<Vec<u8>>,
    ) -> Self {
        Self {
            bytes: Vec::new(),
            for_storage,
            read_typed_array,
        }
    }
    pub(crate) fn Finish(self) -> Vec<u8> {
        self.bytes
    }
    /// WriteAndRequireInterfaceTag: the object's SerializationTag, first.
    pub fn WriteTag(&mut self, tag: u8) {
        self.bytes.push(tag);
    }
    pub fn WriteUint32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub fn WriteUint64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub fn WriteDouble(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    /// WriteUTF8String: the UTF-8 length, then the bytes.
    pub fn WriteUTF8String(&mut self, value: &str) {
        self.WriteUint32(value.len() as u32);
        self.bytes.extend_from_slice(value.as_bytes());
    }
    /// A byte run with its length (Blink writes the length with
    /// WriteUint32 / WriteUint64, then WriteRawBytes).
    pub fn WriteRawBytes(&mut self, bytes: &[u8]) {
        self.WriteUint64(bytes.len() as u64);
        self.bytes.extend_from_slice(bytes);
    }
    /// SerializedScriptValue::kForStorage: the value is serialized for
    /// IndexedDB or session history rather than a message.
    pub fn IsForStorage(&self) -> bool {
        self.for_storage
    }
    /// The bytes of TypedArray `value` of the serializing realm (an
    /// ImageData's DOMUint8ClampedArray script already holds).
    pub fn ReadTypedArray(&mut self, value: &HostValue) -> Option<Vec<u8>> {
        (self.read_typed_array)(value)
    }
}

/// The payload reader of one platform object (V8ScriptValueDeserializer's
/// ReadUint32 / ReadUint64 / ReadDouble / ReadUTF8String / ReadRawBytes),
/// positioned after its tag.
pub struct ScriptValueReader<'a> {
    bytes: &'a [u8],
    offset: usize,
    message_ports: &'a [HostValue],
}

impl<'a> ScriptValueReader<'a> {
    pub(crate) fn new(bytes: &'a [u8], message_ports: &'a [HostValue]) -> Self {
        Self {
            bytes,
            offset: 0,
            message_ports,
        }
    }
    fn Take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(n).filter(|end| *end <= self.bytes.len())?;
        let bytes = &self.bytes[self.offset..end];
        self.offset = end;
        Some(bytes)
    }
    pub fn ReadUint32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.Take(4)?.try_into().ok()?))
    }
    pub fn ReadUint64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.Take(8)?.try_into().ok()?))
    }
    pub fn ReadDouble(&mut self) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(self.Take(8)?.try_into().ok()?)))
    }
    pub fn ReadUTF8String(&mut self) -> Option<String> {
        let length = self.ReadUint32()? as usize;
        String::from_utf8(self.Take(length)?.to_vec()).ok()
    }
    pub fn ReadRawBytes(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.ReadUint64()?).ok()?;
        self.Take(length)
    }
    /// Whether the whole payload was read.
    pub fn IsAtEnd(&self) -> bool {
        self.offset == self.bytes.len()
    }
    /// DeserializeOptions::message_ports: the transferred port at `index`
    /// (the MessageEvent's ports, entangled in the receiving context).
    pub fn MessagePort(&self, index: u32) -> Option<HostValue> {
        self.message_ports.get(index as usize).cloned()
    }
}

/// V8ScriptValueSerializer::WriteDOMObject's outcome.
pub enum WriteDOMObjectResult {
    /// The object was written.
    Written,
    /// WriteDOMObject returned false without an exception: the serializer
    /// throws DataCloneError "<interface> object could not be cloned."
    /// (WriteHostObject, v8_script_value_serializer.cc:979-990).
    NotSerializable(String),
    /// WriteDOMObject threw this DataCloneError message.
    Error(String),
}

/// V8ScriptValueSerializer::ExtractTransferable's outcome for a platform
/// object of the transfer list.
pub enum ExtractTransferableResult {
    /// Not a transferable interface ("Value at index N does not have a
    /// transferable type.").
    NotTransferable,
    /// A transferable platform object of this interface (its duplicate
    /// is "<interface> at index N is a duplicate of an earlier
    /// <interface>.").
    Transferable(&'static str),
    /// The DataCloneError of a transferable that cannot move (a detached
    /// ImageBitmap).
    Error(String),
}

// Kept: V8ScriptValueSerializer / V8ScriptValueDeserializer's DOM-object
// delegate (WriteDOMObject / ReadDOMObject), impl in webapi.
/// The platform objects of one host namespace, as Blink's
/// V8ScriptValueSerializer::WriteDOMObject and V8ScriptValueDeserializer::
/// ReadDOMObject dispatch over the ScriptWrappable's type. The runtime asks
/// it for every wrapper object it meets; it never borrows the host
/// bindings while serializing (the bindings hand it out once,
/// `JavaScriptHostBindings::ScriptValueSerializerDelegate`).
pub trait ScriptValueSerializerDelegate {
    /// ExtractTransferable for wrapper `id` at transfer-list `index`.
    fn ExtractTransferable(&self, _id: HostObjectId, _index: usize) -> ExtractTransferableResult {
        ExtractTransferableResult::NotTransferable
    }
    /// WriteDOMObject for wrapper `id`; `transfer_index` is its index among
    /// the transfer list's platform objects when it is transferred.
    fn WriteDOMObject(
        &self,
        id: HostObjectId,
        transfer_index: Option<u32>,
        writer: &mut ScriptValueWriter<'_>,
    ) -> WriteDOMObjectResult;
    /// FinalizeTransfer (v8_script_value_serializer.cc:363-422) once the
    /// value serialized: each transferred platform object is detached
    /// (ImageBitmap::Transfer, OffscreenCanvas::SetNeutered).
    fn FinalizeTransfer(&self, _ids: &[HostObjectId]) {}
    /// ReadDOMObject for `tag`: the new platform object's wrapper value in
    /// this namespace, or `None` when the tag is not this namespace's or
    /// the payload is malformed ("Unable to deserialize cloned data.").
    fn ReadDOMObject(&self, tag: u8, reader: &mut ScriptValueReader<'_>) -> Option<HostValue>;
}
