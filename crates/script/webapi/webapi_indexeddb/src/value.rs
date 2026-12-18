//! Script values <-> IndexedDB keys and values: Blink's
//! bindings/modules/v8/v8_binding_for_modules.cc (CreateIDBKeyFromValue,
//! CreateIDBKeyFromValueAndKeyPath, GenerateIndexKeysForValue,
//! InjectV8KeyIntoV8Value, CanInjectIDBKeyIntoScriptValue, IDBKey::ToV8)
//! and modules/indexeddb/idb_value_wrapping.cc at 6c1d401f.
//!
//! Keys are read from the structured clone of a value, as the spec's key
//! extraction runs on the clone: the value is serialized
//! (SerializedScriptValue) and its storage tree read without a realm
//! (`javascript::serialized_script_value::structured_value`). Key paths and
//! index keys of a stored value are evaluated on that tree, and a generated
//! primary key is injected into it before the value is deserialized for
//! script (IDBValue::SetInjectedPrimaryKey).

use indexed_db::{IDBIndexMetadata, IDBKey, IDBKeyPath};
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime, JavaScriptNull};
use javascript::serialized_script_value::structured_value::{
    self as structured, ObjectTable, StructuredObject, StructuredValue,
};
use javascript::{JavaScriptSerializationError, SerializedScriptValue};
use std::rc::Rc;
use std::sync::Arc;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult, ScriptException};

/// SerializedScriptValue::Serialize of `value` for storage (IDBValueWrapper):
/// a DataCloneError for a value that cannot be cloned, or the exception a
/// getter threw.
pub fn Serialize(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<SerializedScriptValue> {
    runtime.SerializeForStorage(value).map_err(|error| match error {
        JavaScriptSerializationError::DataCloneError(message) => IDLException::DOM("DataCloneError", message),
        JavaScriptSerializationError::Exception { value, exception } => IDLException::Script(ScriptException {
            thrown: Some(value),
            exception: Some(exception),
        }),
    })
}

/// The script value of stored bytes (IDBValueUnwrapper +
/// SerializedScriptValue::Deserialize); undefined when they do not read.
pub fn Deserialize(runtime: &mut dyn JavaScriptHostRuntime, bytes: &Arc<[u8]>) -> HostValue {
    runtime
        .Deserialize(&SerializedScriptValue::FromStorageBytes(bytes.clone()))
        .unwrap_or_default()
}

/// The script value of a stored value with `primary_key` injected at
/// `key_path` (an auto-increment store with an inline key path:
/// IDBValue::SetInjectedPrimaryKey, InjectV8KeyIntoV8Value).
pub fn DeserializeInjecting(
    runtime: &mut dyn JavaScriptHostRuntime,
    bytes: &Arc<[u8]>,
    primary_key: &IDBKey,
    key_path: &[u16],
) -> HostValue {
    let Some(mut tree) = structured::ParseBytes(bytes) else {
        return Deserialize(runtime, bytes);
    };
    if !InjectKey(&mut tree, key_path, primary_key) {
        return Deserialize(runtime, bytes);
    }
    let injected = structured::Encode(&tree);
    runtime.Deserialize(&injected).unwrap_or_default()
}

/// CreateIDBKeyFromValue (v8_binding_for_modules.cc:116-228): the key of a
/// script value, None when it is not a valid key. Objects are read from
/// their structured clone; an exception the clone's getters throw
/// propagates.
pub fn ValueToKey(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<Option<IDBKey>> {
    match value {
        HostValue::Number(number) => return Ok((!number.is_nan()).then_some(IDBKey::Number(*number))),
        HostValue::String(text) => return Ok(Some(IDBKey::String(text.encode_utf16().collect()))),
        HostValue::String16(units) => return Ok(Some(IDBKey::String(units.to_vec()))),
        HostValue::Bytes(bytes) => return Ok(Some(IDBKey::Binary(bytes.to_vec()))),
        HostValue::Undefined(_)
        | HostValue::Null(_)
        | HostValue::Boolean(_)
        | HostValue::JavaScriptFunction(_)
        | HostValue::Method(_) => return Ok(None),
        _ => {}
    }
    let serialized = match runtime.SerializeForStorage(value) {
        Ok(serialized) => serialized,
        // A value that cannot be cloned (a function, a symbol, a platform
        // object) is not a key.
        Err(JavaScriptSerializationError::DataCloneError(_)) => return Ok(None),
        Err(JavaScriptSerializationError::Exception { value, exception }) => {
            return Err(IDLException::Script(ScriptException {
                thrown: Some(value),
                exception: Some(exception),
            }))
        }
    };
    let Some(tree) = structured::Parse(&serialized) else {
        return Ok(None);
    };
    let table = ObjectTable::new(&tree);
    Ok(StructuredToKey(&table, &tree, &mut Vec::new()))
}

/// The key a script value converts to, or the DataError of an invalid one
/// (IDBDatabase::kNotValidKeyErrorMessage).
pub fn RequireKey(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<IDBKey> {
    ValueToKey(runtime, value)?.ok_or_else(|| IDLException::DOM("DataError", "The parameter is not a valid key."))
}

/// The bytes of an ArrayBuffer or of a view's range of its buffer.
fn BufferBytes<'a>(table: &ObjectTable<'a>, value: &'a StructuredValue) -> Option<Vec<u8>> {
    match table.Resolve(value) {
        StructuredValue::Object(_, StructuredObject::ArrayBuffer { bytes, .. }) => Some(bytes.clone()),
        StructuredValue::Object(
            _,
            StructuredObject::View {
                byte_offset,
                byte_length,
                buffer,
                ..
            },
        ) => {
            let StructuredValue::Object(_, StructuredObject::ArrayBuffer { bytes, .. }) = table.Resolve(buffer) else {
                return None;
            };
            let start = *byte_offset as usize;
            let end = start.checked_add(*byte_length as usize)?;
            bytes.get(start..end).map(<[u8]>::to_vec)
        }
        _ => None,
    }
}

/// The own property `name` of an object or array.
fn OwnProperty<'a>(table: &ObjectTable<'a>, value: &'a StructuredValue, name: &[u16]) -> Option<&'a StructuredValue> {
    match table.Resolve(value) {
        StructuredValue::Object(_, StructuredObject::Plain(properties))
        | StructuredValue::Object(_, StructuredObject::Array { properties, .. }) => properties
            .iter()
            .find(|(key, _)| key.as_slice() == name)
            .map(|(_, item)| item),
        _ => None,
    }
}

fn IndexName(index: u32) -> Vec<u16> {
    index.to_string().encode_utf16().collect()
}

/// "Convert a value to a key" over a structured clone (IndexedDB 3.0 7.1;
/// CreateIDBKeyFromValue's per-type steps): numbers (not NaN), Dates (valid),
/// strings, buffer sources and arrays of keys (no cycles, every index
/// present).
fn StructuredToKey<'a>(table: &ObjectTable<'a>, value: &'a StructuredValue, seen: &mut Vec<u32>) -> Option<IDBKey> {
    let value = table.Resolve(value);
    match value {
        StructuredValue::Number(number) => (!number.is_nan()).then_some(IDBKey::Number(*number)),
        StructuredValue::String(units) => Some(IDBKey::String(units.clone())),
        StructuredValue::Object(id, object) => match object {
            StructuredObject::Date(time) => (!time.is_nan()).then_some(IDBKey::Date(*time)),
            StructuredObject::ArrayBuffer { .. } | StructuredObject::View { .. } => {
                BufferBytes(table, value).map(IDBKey::Binary)
            }
            StructuredObject::Array { length, .. } => {
                if seen.contains(id) {
                    return None;
                }
                seen.push(*id);
                let mut keys = Vec::with_capacity(*length as usize);
                for index in 0..*length {
                    let item = OwnProperty(table, value, &IndexName(index));
                    let key = item.and_then(|item| StructuredToKey(table, item, seen));
                    match key {
                        Some(key) => keys.push(key),
                        None => {
                            seen.pop();
                            return None;
                        }
                    }
                }
                seen.pop();
                Some(IDBKey::Array(keys))
            }
            _ => None,
        },
        _ => None,
    }
}

/// One step of key path evaluation: a value of the tree, or a synthetic
/// length.
enum PathValue<'a> {
    Tree(&'a StructuredValue),
    Number(f64),
}

/// "Evaluate a key path on a value" for one string key path
/// (GetValueFrom / CreateIDBKeyFromValueAndKeyPath, v8_binding_for_modules.cc
/// 248-330): None when an identifier cannot be followed.
fn EvaluatePath<'a>(table: &ObjectTable<'a>, root: &'a StructuredValue, path: &[u16]) -> Option<PathValue<'a>> {
    let mut current = PathValue::Tree(root);
    for identifier in IDBKeyPath::Components(path) {
        let PathValue::Tree(value) = current else {
            return None;
        };
        let value = table.Resolve(value);
        let length: Vec<u16> = "length".encode_utf16().collect();
        current = match value {
            StructuredValue::String(units) if identifier == length.as_slice() => {
                PathValue::Number(units.len() as f64)
            }
            StructuredValue::Object(_, StructuredObject::Array { length: count, .. })
                if identifier == length.as_slice() =>
            {
                PathValue::Number(*count as f64)
            }
            StructuredValue::Object(_, StructuredObject::Plain(_))
            | StructuredValue::Object(_, StructuredObject::Array { .. }) => {
                PathValue::Tree(OwnProperty(table, value, identifier)?)
            }
            _ => return None,
        };
    }
    Some(current)
}

/// The result of evaluating a key path on a value.
#[derive(Debug, PartialEq)]
pub enum KeyPathKey {
    /// A component could not be followed (the spec's "failure").
    Missing,
    /// The value reached is not a valid key.
    Invalid,
    Key(IDBKey),
}

fn PathKey<'a>(table: &ObjectTable<'a>, root: &'a StructuredValue, path: &[u16]) -> KeyPathKey {
    match EvaluatePath(table, root, path) {
        None => KeyPathKey::Missing,
        Some(PathValue::Number(number)) => KeyPathKey::Key(IDBKey::Number(number)),
        Some(PathValue::Tree(value)) => match StructuredToKey(table, value, &mut Vec::new()) {
            Some(key) => KeyPathKey::Key(key),
            None => KeyPathKey::Invalid,
        },
    }
}

/// CreateIDBKeyFromValueAndKeyPath over the clone `root`.
pub fn EvaluateKeyPath(root: &StructuredValue, key_path: &IDBKeyPath) -> KeyPathKey {
    let table = ObjectTable::new(root);
    match key_path {
        IDBKeyPath::Null => KeyPathKey::Missing,
        IDBKeyPath::String(path) => PathKey(&table, root, path),
        IDBKeyPath::Array(paths) => {
            let mut keys = Vec::with_capacity(paths.len());
            for path in paths {
                match PathKey(&table, root, path) {
                    KeyPathKey::Key(key) => keys.push(key),
                    other => return other,
                }
            }
            KeyPathKey::Key(IDBKey::Array(keys))
        }
    }
}

/// GenerateIndexKeysForValue (v8_binding_for_modules.cc:612-655): the keys
/// of `index` for the stored value `root`; none when its key path does not
/// yield a key. A multiEntry index takes each valid, distinct element of an
/// array.
pub fn IndexKeysForValue(root: &StructuredValue, index: &IDBIndexMetadata) -> Vec<IDBKey> {
    let table = ObjectTable::new(root);
    if index.multi_entry {
        if let IDBKeyPath::String(path) = &index.key_path {
            let value = match EvaluatePath(&table, root, path) {
                None => return Vec::new(),
                Some(PathValue::Number(number)) => return vec![IDBKey::Number(number)],
                Some(PathValue::Tree(value)) => value,
            };
            let resolved = table.Resolve(value);
            if let StructuredValue::Object(_, StructuredObject::Array { length, .. }) = resolved {
                // "Convert a value to a multiEntry key": each valid element
                // once (IDBKey::ToMultiEntryArray drops the invalid ones).
                let mut keys = Vec::new();
                for item in 0..*length {
                    if let Some(element) = OwnProperty(&table, resolved, &IndexName(item)) {
                        if let Some(key) = StructuredToKey(&table, element, &mut vec![]) {
                            keys.push(key);
                        }
                    }
                }
                return IDBKey::Array(keys).ToMultiEntryArray();
            }
            return StructuredToKey(&table, resolved, &mut Vec::new()).into_iter().collect();
        }
    }
    match EvaluateKeyPath(root, &index.key_path) {
        KeyPathKey::Key(key) => vec![key],
        _ => Vec::new(),
    }
}

/// CanInjectIDBKeyIntoScriptValue (v8_binding_for_modules.cc:470-511): a
/// generated key can be stored at `key_path` of the clone `root`.
pub fn CanInjectKey(root: &StructuredValue, key_path: &[u16]) -> bool {
    let table = ObjectTable::new(root);
    let components = IDBKeyPath::Components(key_path);
    let Some((_, parents)) = components.split_last() else {
        return false;
    };
    let mut current = table.Resolve(root);
    for identifier in parents {
        if !matches!(
            current,
            StructuredValue::Object(_, StructuredObject::Plain(_)) | StructuredValue::Object(_, StructuredObject::Array { .. })
        ) {
            return false;
        }
        match OwnProperty(&table, current, identifier) {
            None => return true,
            Some(next) => current = table.Resolve(next),
        }
    }
    matches!(
        current,
        StructuredValue::Object(_, StructuredObject::Plain(_)) | StructuredValue::Object(_, StructuredObject::Array { .. })
    )
}

/// InjectV8KeyIntoV8Value (v8_binding_for_modules.cc:400-468): store `key`
/// at `key_path` of the tree, creating the missing intermediate objects.
/// False when a component is not an object (or is shared by reference).
pub fn InjectKey(root: &mut StructuredValue, key_path: &[u16], key: &IDBKey) -> bool {
    let components: Vec<Vec<u16>> = IDBKeyPath::Components(key_path).into_iter().map(<[u16]>::to_vec).collect();
    if components.is_empty() {
        return false;
    }
    InjectAt(root, &components, KeyToStructured(key))
}

fn InjectAt(node: &mut StructuredValue, components: &[Vec<u16>], value: StructuredValue) -> bool {
    let properties = match node {
        StructuredValue::Object(_, StructuredObject::Plain(properties))
        | StructuredValue::Object(_, StructuredObject::Array { properties, .. }) => properties,
        _ => return false,
    };
    let (first, rest) = components.split_first().expect("a component");
    let position = properties.iter().position(|(key, _)| key == first);
    if rest.is_empty() {
        match position {
            Some(position) => properties[position].1 = value,
            None => properties.push((first.clone(), value)),
        }
        return true;
    }
    let position = match position {
        Some(position) => position,
        None => {
            properties.push((
                first.clone(),
                StructuredValue::NewObject(StructuredObject::Plain(Vec::new())),
            ));
            properties.len() - 1
        }
    };
    InjectAt(&mut properties[position].1, rest, value)
}

/// The structured value of a key (IDBKey::ToV8's shapes): an ArrayBuffer
/// for a binary key, a Date, an Array of keys.
pub fn KeyToStructured(key: &IDBKey) -> StructuredValue {
    match key {
        IDBKey::Number(number) => StructuredValue::Number(*number),
        IDBKey::String(units) => StructuredValue::String(units.clone()),
        IDBKey::Date(time) => StructuredValue::NewObject(StructuredObject::Date(*time)),
        IDBKey::Binary(bytes) => StructuredValue::NewObject(StructuredObject::ArrayBuffer {
            max_byte_length: None,
            bytes: bytes.clone(),
        }),
        IDBKey::Array(items) => StructuredValue::NewObject(StructuredObject::Array {
            length: items.len() as u32,
            properties: items
                .iter()
                .enumerate()
                .map(|(index, item)| (IndexName(index as u32), KeyToStructured(item)))
                .collect(),
        }),
    }
}

/// IDBKey::ToV8 (idb_key.cc:183-222): the script value of a key.
pub fn KeyToValue(runtime: &mut dyn JavaScriptHostRuntime, key: &IDBKey) -> HostValue {
    match key {
        IDBKey::Number(number) => HostValue::Number(*number),
        IDBKey::String(units) => match String::from_utf16(units) {
            Ok(text) => HostValue::String(text),
            Err(_) => HostValue::String16(Rc::from(units.as_slice())),
        },
        IDBKey::Binary(bytes) => HostValue::Bytes(Arc::from(bytes.as_slice())),
        IDBKey::Date(_) | IDBKey::Array(_) => runtime
            .Deserialize(&structured::Encode(&KeyToStructured(key)))
            .unwrap_or_default(),
    }
}

/// The script value of an optional key (null for none).
pub fn OptionalKeyToValue(runtime: &mut dyn JavaScriptHostRuntime, key: Option<&IDBKey>) -> HostValue {
    match key {
        Some(key) => KeyToValue(runtime, key),
        None => HostValue::Undefined(Default::default()),
    }
}

fn StringValue(units: &[u16]) -> HostValue {
    match String::from_utf16(units) {
        Ok(text) => HostValue::String(text),
        Err(_) => HostValue::String16(Rc::from(units)),
    }
}

/// IDBKeyPath's script value (IDBObjectStore / IDBIndex keyPath): null, a
/// string, or an array of strings.
pub fn KeyPathToValue(key_path: &IDBKeyPath) -> HostValue {
    match key_path {
        IDBKeyPath::Null => HostValue::Null(JavaScriptNull),
        IDBKeyPath::String(path) => StringValue(path),
        IDBKeyPath::Array(paths) => HostValue::Array(paths.iter().map(|path| StringValue(path)).collect()),
    }
}

/// The UTF-16 units of a converted DOMString host value.
fn Units(value: &HostValue) -> Option<Vec<u16>> {
    match value {
        HostValue::String(text) => Some(text.encode_utf16().collect()),
        HostValue::String16(units) => Some(units.to_vec()),
        _ => None,
    }
}

/// The (DOMString or sequence<DOMString>) union as a list of strings: the
/// string itself, or the sequence's elements (IDBDatabase::transaction's
/// storeNames, the key path unions).
pub fn StringOrSequence(value: &HostValue) -> Option<(bool, Vec<Vec<u16>>)> {
    match value {
        HostValue::Array(items) => Some((true, items.iter().map(|item| Units(item).unwrap_or_default()).collect())),
        value => Units(value).map(|units| (false, vec![units])),
    }
}

/// IDBKeyPath from the (DOMString or sequence<DOMString>)? key path union.
pub fn KeyPathFromValue(value: &HostValue) -> IDBKeyPath {
    match StringOrSequence(value) {
        None => IDBKeyPath::Null,
        Some((true, paths)) => IDBKeyPath::Array(paths),
        Some((false, mut paths)) => IDBKeyPath::String(paths.pop().unwrap_or_default()),
    }
}

/// A DOMString of UTF-16 units.
pub fn ToDOMString(units: &[u16]) -> DOMString {
    DOMString::FromUnits(units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn object(properties: Vec<(&str, StructuredValue)>) -> StructuredValue {
        StructuredValue::NewObject(StructuredObject::Plain(
            properties.into_iter().map(|(key, value)| (units(key), value)).collect(),
        ))
    }

    #[test]
    fn evaluates_key_paths_and_injects() {
        let mut value = object(vec![("a", object(vec![("b", StructuredValue::Number(4.0))]))]);
        assert_eq!(
            EvaluateKeyPath(&value, &IDBKeyPath::String(units("a.b"))),
            KeyPathKey::Key(IDBKey::Number(4.0))
        );
        assert_eq!(EvaluateKeyPath(&value, &IDBKeyPath::String(units("a.c"))), KeyPathKey::Missing);
        assert!(CanInjectKey(&value, &units("x.y")));
        assert!(InjectKey(&mut value, &units("x.y"), &IDBKey::Number(7.0)));
        assert_eq!(
            EvaluateKeyPath(&value, &IDBKeyPath::String(units("x.y"))),
            KeyPathKey::Key(IDBKey::Number(7.0))
        );
        assert!(!CanInjectKey(&value, &units("a.b.c")));
    }
}
