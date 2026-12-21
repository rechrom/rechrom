//! The engine-neutral structured-storage format of [`SerializedScriptValue`]
//! as a value tree, read and written without a realm.
//!
//! Chromium reads a serialized value without V8 in two places this module
//! serves: IndexedDB's key extraction from a stored value's clone (the spec's
//! "evaluate a key path on a value" runs on the structured clone;
//! modules/indexeddb/idb_value_wrapping.cc and bindings/modules/v8/
//! v8_binding_for_modules.cc read the value V8ScriptValueDeserializer
//! produced) and IDBValue::SetInjectedPrimaryKey, which injects a generated
//! primary key into the value before it reaches script. The wire format is
//! the one the QuickJS adapter's structured clone writes
//! (`quickjs_javascript_runtime::adapter::clone`, after V8
//! value-serializer.cc); the tags and header are defined here once and that
//! adapter names them.

use super::SerializedScriptValue;
use std::collections::HashMap;

/// The wire tags and version header shared with the adapter's writer and
/// reader.
pub(crate) mod wire {
    pub(crate) const CLONE_HEADER: &[u8] = b"RSC\0\x01";
    pub(crate) const C_UNDEFINED: u8 = 0;
    pub(crate) const C_NULL: u8 = 1;
    pub(crate) const C_FALSE: u8 = 2;
    pub(crate) const C_TRUE: u8 = 3;
    pub(crate) const C_NUMBER: u8 = 4;
    pub(crate) const C_STRING: u8 = 5;
    pub(crate) const C_BIGINT: u8 = 6;
    pub(crate) const C_REFERENCE: u8 = 7;
    pub(crate) const C_OBJECT: u8 = 16;
    pub(crate) const C_ARRAY: u8 = 17;
    pub(crate) const C_DATE: u8 = 18;
    pub(crate) const C_BOXED: u8 = 19;
    pub(crate) const C_MAP: u8 = 20;
    pub(crate) const C_SET: u8 = 21;
    pub(crate) const C_BUFFER: u8 = 22;
    pub(crate) const C_VIEW: u8 = 23;
    pub(crate) const C_REGEXP: u8 = 24;
    pub(crate) const C_ERROR: u8 = 25;
    /// A platform object (V8 ValueSerializer's host object): its id, then
    /// its payload's length and the payload Blink's V8ScriptValueSerializer::
    /// WriteDOMObject writes, beginning with its SerializationTag
    /// (`script_value_serializer`).
    pub(crate) const C_HOST: u8 = 26;
}
use wire::*;

/// One serialized value (V8 ValueSerializer's tag stream as a tree).
#[derive(Clone, Debug, PartialEq)]
pub enum StructuredValue {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    /// UTF-16 code units.
    String(Vec<u16>),
    /// The decimal spelling of a BigInt.
    BigInt(Vec<u16>),
    /// A back reference to the object with this id (an earlier object in
    /// serialization order).
    Reference(u32),
    /// An object and its serialization id.
    Object(u32, StructuredObject),
}

/// The serialized object kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum StructuredObject {
    /// An ordinary object's own enumerable properties, in order.
    Plain(Vec<(Vec<u16>, StructuredValue)>),
    /// An Array: its `length` and own properties (indices as strings).
    Array {
        length: u32,
        properties: Vec<(Vec<u16>, StructuredValue)>,
    },
    /// A Date's [[DateValue]] (ms since the epoch, NaN for an invalid Date).
    Date(f64),
    /// A Boolean / Number / String / BigInt wrapper object.
    Boxed(Box<StructuredValue>),
    /// A Map's keys and values, alternating.
    Map(Vec<StructuredValue>),
    Set(Vec<StructuredValue>),
    ArrayBuffer {
        max_byte_length: Option<u32>,
        bytes: Vec<u8>,
    },
    /// An ArrayBuffer view: its kind (typed array class index, 12 for a
    /// DataView), byte offset and byte length into its buffer.
    View {
        kind: u8,
        byte_offset: u32,
        byte_length: u32,
        length_tracking: bool,
        buffer: Box<StructuredValue>,
    },
    RegExp {
        pattern: Vec<u16>,
        flags: u32,
    },
    Error {
        kind: u8,
        message: Option<Vec<u16>>,
        stack: Option<Vec<u16>>,
        cause: Option<Box<StructuredValue>>,
    },
    /// A platform object's payload (its SerializationTag first), opaque
    /// without the realm that reads it (V8ScriptValueDeserializer::
    /// ReadDOMObject).
    HostObject(Vec<u8>),
}

/// The id an object inserted into a parsed tree carries before
/// [`Encode`] renumbers it (no reference names it).
pub const NEW_OBJECT_ID: u32 = u32::MAX;

/// The value tree of `value`; `None` when its bytes are not this format.
pub fn Parse(value: &SerializedScriptValue) -> Option<StructuredValue> {
    ParseBytes(value.Bytes())
}

/// The value tree of serialized `bytes`.
pub fn ParseBytes(bytes: &[u8]) -> Option<StructuredValue> {
    let body = bytes.strip_prefix(CLONE_HEADER)?;
    let mut reader = Reader {
        bytes: body,
        offset: 0,
        depth: 0,
    };
    let value = reader.Value()?;
    (reader.offset == body.len()).then_some(value)
}

/// The serialized storage of `value`. Object ids are renumbered in
/// serialization order (so objects inserted with [`NEW_OBJECT_ID`] get
/// theirs) and references follow their objects.
pub fn Encode(value: &StructuredValue) -> SerializedScriptValue {
    let mut writer = Writer {
        bytes: CLONE_HEADER.to_vec(),
        ids: HashMap::new(),
        next: 0,
    };
    writer.Value(value);
    SerializedScriptValue::FromBytes(writer.bytes)
}

impl StructuredValue {
    /// An object of `kind` to insert into a parsed tree.
    pub fn NewObject(kind: StructuredObject) -> Self {
        Self::Object(NEW_OBJECT_ID, kind)
    }
    /// A string value of `text`.
    pub fn Text(text: &str) -> Self {
        Self::String(text.encode_utf16().collect())
    }
}

/// The objects of a tree by serialization id, for following
/// [`StructuredValue::Reference`]s.
pub struct ObjectTable<'a> {
    objects: HashMap<u32, &'a StructuredValue>,
}

impl<'a> ObjectTable<'a> {
    pub fn new(root: &'a StructuredValue) -> Self {
        let mut objects = HashMap::new();
        Collect(root, &mut objects);
        Self { objects }
    }
    /// `value`, or the object a reference names.
    pub fn Resolve(&self, value: &'a StructuredValue) -> &'a StructuredValue {
        match value {
            StructuredValue::Reference(id) => self
                .objects
                .get(id)
                .copied()
                .unwrap_or(&StructuredValue::Undefined),
            value => value,
        }
    }
}

fn Collect<'a>(value: &'a StructuredValue, objects: &mut HashMap<u32, &'a StructuredValue>) {
    let StructuredValue::Object(id, object) = value else {
        return;
    };
    objects.insert(*id, value);
    match object {
        StructuredObject::Plain(properties) | StructuredObject::Array { properties, .. } => {
            for (_, item) in properties {
                Collect(item, objects);
            }
        }
        StructuredObject::Boxed(inner) => Collect(inner, objects),
        StructuredObject::Map(items) | StructuredObject::Set(items) => {
            for item in items {
                Collect(item, objects);
            }
        }
        StructuredObject::View { buffer, .. } => Collect(buffer, objects),
        StructuredObject::Error { cause: Some(cause), .. } => Collect(cause, objects),
        _ => {}
    }
}

/// The reader of the adapter's CloneReader, without a realm.
struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    depth: usize,
}

/// Deeper nesting than this is refused (the adapter's stack check).
const MAX_DEPTH: usize = 2048;

impl<'a> Reader<'a> {
    fn Take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(n).filter(|end| *end <= self.bytes.len())?;
        let bytes = &self.bytes[self.offset..end];
        self.offset = end;
        Some(bytes)
    }
    fn Byte(&mut self) -> Option<u8> {
        Some(self.Take(1)?[0])
    }
    fn Bool(&mut self) -> Option<bool> {
        match self.Byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn U32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.Take(4)?.try_into().ok()?))
    }
    fn F64(&mut self) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(self.Take(8)?.try_into().ok()?)))
    }
    fn String(&mut self) -> Option<Vec<u16>> {
        let len = self.U32()? as usize;
        let bytes = self.Take(len.checked_mul(2)?)?;
        Some(
            bytes
                .chunks_exact(2)
                .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
                .collect(),
        )
    }
    fn Properties(&mut self) -> Option<Vec<(Vec<u16>, StructuredValue)>> {
        let count = self.U32()?;
        if count as usize > self.bytes.len().saturating_sub(self.offset) / 5 {
            return None;
        }
        let mut properties = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let key = self.String()?;
            let item = self.Value()?;
            properties.push((key, item));
        }
        Some(properties)
    }
    fn Value(&mut self) -> Option<StructuredValue> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let value = self.ValueInner();
        self.depth -= 1;
        value
    }
    fn ValueInner(&mut self) -> Option<StructuredValue> {
        let tag = self.Byte()?;
        match tag {
            C_UNDEFINED => return Some(StructuredValue::Undefined),
            C_NULL => return Some(StructuredValue::Null),
            C_FALSE => return Some(StructuredValue::Boolean(false)),
            C_TRUE => return Some(StructuredValue::Boolean(true)),
            C_NUMBER => return Some(StructuredValue::Number(self.F64()?)),
            C_STRING => return Some(StructuredValue::String(self.String()?)),
            C_BIGINT => return Some(StructuredValue::BigInt(self.String()?)),
            C_REFERENCE => return Some(StructuredValue::Reference(self.U32()?)),
            C_OBJECT..=C_HOST => {}
            _ => return None,
        }
        let id = self.U32()?;
        let object = match tag {
            C_OBJECT => StructuredObject::Plain(self.Properties()?),
            C_ARRAY => {
                let length = self.U32()?;
                StructuredObject::Array {
                    length,
                    properties: self.Properties()?,
                }
            }
            C_DATE => StructuredObject::Date(self.F64()?),
            C_BOXED => StructuredObject::Boxed(Box::new(self.Value()?)),
            C_MAP | C_SET => {
                let count = self.U32()?;
                if count as usize > self.bytes.len().saturating_sub(self.offset) {
                    return None;
                }
                let mut items = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    items.push(self.Value()?);
                }
                if tag == C_MAP {
                    StructuredObject::Map(items)
                } else {
                    StructuredObject::Set(items)
                }
            }
            C_BUFFER => {
                let max_byte_length = if self.Bool()? { Some(self.U32()?) } else { None };
                let length = self.U32()?;
                StructuredObject::ArrayBuffer {
                    max_byte_length,
                    bytes: self.Take(length as usize)?.to_vec(),
                }
            }
            C_VIEW => {
                let kind = self.Byte()?;
                let byte_offset = self.U32()?;
                let byte_length = self.U32()?;
                let length_tracking = self.Bool()?;
                let buffer = Box::new(self.Value()?);
                StructuredObject::View {
                    kind,
                    byte_offset,
                    byte_length,
                    length_tracking,
                    buffer,
                }
            }
            C_REGEXP => StructuredObject::RegExp {
                pattern: self.String()?,
                flags: self.U32()?,
            },
            C_ERROR => {
                let kind = self.Byte()?;
                let message = if self.Bool()? { Some(self.String()?) } else { None };
                let stack = if self.Bool()? { Some(self.String()?) } else { None };
                let cause = if self.Bool()? {
                    Some(Box::new(self.Value()?))
                } else {
                    None
                };
                StructuredObject::Error {
                    kind,
                    message,
                    stack,
                    cause,
                }
            }
            C_HOST => {
                let length = self.U32()?;
                StructuredObject::HostObject(self.Take(length as usize)?.to_vec())
            }
            _ => return None,
        };
        Some(StructuredValue::Object(id, object))
    }
}

/// The writer of the adapter's CloneWriter over a tree.
struct Writer {
    bytes: Vec<u8>,
    /// Original id -> serialized id.
    ids: HashMap<u32, u32>,
    next: u32,
}

impl Writer {
    fn Byte(&mut self, n: u8) {
        self.bytes.push(n);
    }
    fn U32(&mut self, n: u32) {
        self.bytes.extend_from_slice(&n.to_le_bytes());
    }
    fn F64(&mut self, n: f64) {
        self.bytes.extend_from_slice(&n.to_bits().to_le_bytes());
    }
    fn String(&mut self, s: &[u16]) {
        self.U32(s.len() as u32);
        for unit in s {
            self.bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    fn Properties(&mut self, properties: &[(Vec<u16>, StructuredValue)]) {
        self.U32(properties.len() as u32);
        for (key, item) in properties {
            self.String(key);
            self.Value(item);
        }
    }
    fn Value(&mut self, value: &StructuredValue) {
        match value {
            StructuredValue::Undefined => self.Byte(C_UNDEFINED),
            StructuredValue::Null => self.Byte(C_NULL),
            StructuredValue::Boolean(value) => self.Byte(if *value { C_TRUE } else { C_FALSE }),
            StructuredValue::Number(value) => {
                self.Byte(C_NUMBER);
                self.F64(*value);
            }
            StructuredValue::String(units) => {
                self.Byte(C_STRING);
                self.String(units);
            }
            StructuredValue::BigInt(units) => {
                self.Byte(C_BIGINT);
                self.String(units);
            }
            StructuredValue::Reference(id) => match self.ids.get(id).copied() {
                Some(id) => {
                    self.Byte(C_REFERENCE);
                    self.U32(id);
                }
                // A reference to an object that is not in the tree.
                None => self.Byte(C_UNDEFINED),
            },
            StructuredValue::Object(original, object) => {
                let id = self.next;
                self.next += 1;
                if *original != NEW_OBJECT_ID {
                    self.ids.insert(*original, id);
                }
                let tag = match object {
                    StructuredObject::Plain(_) => C_OBJECT,
                    StructuredObject::Array { .. } => C_ARRAY,
                    StructuredObject::Date(_) => C_DATE,
                    StructuredObject::Boxed(_) => C_BOXED,
                    StructuredObject::Map(_) => C_MAP,
                    StructuredObject::Set(_) => C_SET,
                    StructuredObject::ArrayBuffer { .. } => C_BUFFER,
                    StructuredObject::View { .. } => C_VIEW,
                    StructuredObject::RegExp { .. } => C_REGEXP,
                    StructuredObject::Error { .. } => C_ERROR,
                    StructuredObject::HostObject(_) => C_HOST,
                };
                self.Byte(tag);
                self.U32(id);
                match object {
                    StructuredObject::Plain(properties) => self.Properties(properties),
                    StructuredObject::Array { length, properties } => {
                        self.U32(*length);
                        self.Properties(properties);
                    }
                    StructuredObject::Date(time) => self.F64(*time),
                    StructuredObject::Boxed(inner) => self.Value(inner),
                    StructuredObject::Map(items) | StructuredObject::Set(items) => {
                        self.U32(items.len() as u32);
                        for item in items {
                            self.Value(item);
                        }
                    }
                    StructuredObject::ArrayBuffer {
                        max_byte_length,
                        bytes,
                    } => {
                        self.Byte(max_byte_length.is_some() as u8);
                        if let Some(max) = max_byte_length {
                            self.U32(*max);
                        }
                        self.U32(bytes.len() as u32);
                        self.bytes.extend_from_slice(bytes);
                    }
                    StructuredObject::View {
                        kind,
                        byte_offset,
                        byte_length,
                        length_tracking,
                        buffer,
                    } => {
                        self.Byte(*kind);
                        self.U32(*byte_offset);
                        self.U32(*byte_length);
                        self.Byte(*length_tracking as u8);
                        self.Value(buffer);
                    }
                    StructuredObject::RegExp { pattern, flags } => {
                        self.String(pattern);
                        self.U32(*flags);
                    }
                    StructuredObject::Error {
                        kind,
                        message,
                        stack,
                        cause,
                    } => {
                        self.Byte(*kind);
                        for text in [message, stack] {
                            self.Byte(text.is_some() as u8);
                            if let Some(text) = text {
                                self.String(text);
                            }
                        }
                        self.Byte(cause.is_some() as u8);
                        if let Some(cause) = cause {
                            self.Value(cause);
                        }
                    }
                    StructuredObject::HostObject(payload) => {
                        self.U32(payload.len() as u32);
                        self.bytes.extend_from_slice(payload);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_renumbers_inserted_objects() {
        let inner = StructuredValue::Object(
            1,
            StructuredObject::Plain(vec![(
                "a".encode_utf16().collect(),
                StructuredValue::Number(1.0),
            )]),
        );
        let mut root = StructuredValue::Object(
            0,
            StructuredObject::Plain(vec![
                ("x".encode_utf16().collect(), inner),
                ("y".encode_utf16().collect(), StructuredValue::Reference(1)),
            ]),
        );
        let bytes = Encode(&root);
        assert_eq!(ParseBytes(bytes.Bytes()), Some(root.clone()));
        // Insert a new object before the referenced one.
        if let StructuredValue::Object(_, StructuredObject::Plain(properties)) = &mut root {
            properties.insert(
                0,
                (
                    "n".encode_utf16().collect(),
                    StructuredValue::NewObject(StructuredObject::Plain(Vec::new())),
                ),
            );
        }
        let parsed = ParseBytes(Encode(&root).Bytes()).unwrap();
        let StructuredValue::Object(_, StructuredObject::Plain(properties)) = parsed else {
            panic!("object root");
        };
        assert_eq!(properties[2].1, StructuredValue::Reference(2));
    }
}
