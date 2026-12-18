//! IDBKeyRange (modules/indexeddb/idb_key_range.{h,cc} at 6c1d401f): the
//! script object over `indexed_db::IDBKeyRange`, its static constructors
//! and IDBKeyRange::FromScriptValue.

use crate::store::{IndexedDBStore, Native};
use crate::value;
use indexed_db::{IDBKey, IDBKeyRange};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cmp::Ordering;
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLResult};

/// The IDBKeyRange script object.
pub struct KeyRange {
    pub range: IDBKeyRange,
}

impl ScriptNativeObject for KeyRange {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IDBKeyRange"
    }
}

const NOT_VALID_KEY: &str = "The parameter is not a valid key.";

impl KeyRange {
    pub fn new(range: IDBKeyRange) -> Rc<Self> {
        Rc::new(Self { range })
    }

    /// IDBKeyRange::only (idb_key_range.cc:173-189).
    pub fn Only(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> IDLResult<Rc<Self>> {
        let key = value::ValueToKey(runtime, value)?
            .ok_or_else(|| IDLException::DOM("DataError", NOT_VALID_KEY))?;
        Ok(Self::new(IDBKeyRange::Only(key)))
    }

    /// IDBKeyRange::lowerBound (idb_key_range.cc:191-206).
    pub fn LowerBound(runtime: &mut dyn JavaScriptHostRuntime, bound: &HostValue, open: bool) -> IDLResult<Rc<Self>> {
        let key = value::ValueToKey(runtime, bound)?
            .ok_or_else(|| IDLException::DOM("DataError", NOT_VALID_KEY))?;
        Ok(Self::new(IDBKeyRange {
            lower: Some(key),
            upper: None,
            lower_open: open,
            upper_open: true,
        }))
    }

    /// IDBKeyRange::upperBound (idb_key_range.cc:208-223).
    pub fn UpperBound(runtime: &mut dyn JavaScriptHostRuntime, bound: &HostValue, open: bool) -> IDLResult<Rc<Self>> {
        let key = value::ValueToKey(runtime, bound)?
            .ok_or_else(|| IDLException::DOM("DataError", NOT_VALID_KEY))?;
        Ok(Self::new(IDBKeyRange {
            lower: None,
            upper: Some(key),
            lower_open: true,
            upper_open: open,
        }))
    }

    /// IDBKeyRange::bound (idb_key_range.cc:225-262).
    pub fn Bound(
        runtime: &mut dyn JavaScriptHostRuntime,
        lower: &HostValue,
        upper: &HostValue,
        lower_open: bool,
        upper_open: bool,
    ) -> IDLResult<Rc<Self>> {
        let lower = value::ValueToKey(runtime, lower)?
            .ok_or_else(|| IDLException::DOM("DataError", "The lower key is not a valid key."))?;
        let upper = value::ValueToKey(runtime, upper)?
            .ok_or_else(|| IDLException::DOM("DataError", "The upper key is not a valid key."))?;
        match upper.Compare(&lower) {
            Ordering::Less => {
                return Err(IDLException::DOM("DataError", "The upper key is less than the lower key."))
            }
            Ordering::Equal if lower_open || upper_open => {
                return Err(IDLException::DOM(
                    "DataError",
                    "The lower key and upper key are equal and one of the bounds is open.",
                ))
            }
            _ => {}
        }
        Ok(Self::new(IDBKeyRange {
            lower: Some(lower),
            upper: Some(upper),
            lower_open,
            upper_open,
        }))
    }
}

/// The IDBKeyRange script object a value wraps.
pub fn KeyRangeOf<S: IndexedDBStore>(store: &S, value: &HostValue) -> Option<Rc<KeyRange>> {
    match value {
        HostValue::Object(object) => Native::<KeyRange, S>(store, object.id),
        HostValue::Retained(..) => webapi_bindings::native_reference::RetainedNativeOwner::<KeyRange>(value),
        _ => None,
    }
}

/// IDBKeyRange::FromScriptValue (idb_key_range.cc:37-65): null / undefined
/// is no range (None), an IDBKeyRange its range, a valid key its only-key
/// range; anything else is a DataError.
pub fn FromScriptValue<S: IndexedDBStore>(
    store: &S,
    runtime: &mut dyn JavaScriptHostRuntime,
    value: &HostValue,
) -> IDLResult<Option<IDBKeyRange>> {
    if matches!(value, HostValue::Undefined(_) | HostValue::Null(_)) {
        return Ok(None);
    }
    if let Some(range) = KeyRangeOf(store, value) {
        return Ok(Some(range.range.clone()));
    }
    let key = value::ValueToKey(runtime, value)?.ok_or_else(|| IDLException::DOM("DataError", NOT_VALID_KEY))?;
    Ok(Some(IDBKeyRange::Only(key)))
}

/// A range that must be given (get / getKey / delete: "No key or key range
/// specified.").
pub fn RequiredRange<S: IndexedDBStore>(
    store: &S,
    runtime: &mut dyn JavaScriptHostRuntime,
    value: &HostValue,
) -> IDLResult<IDBKeyRange> {
    FromScriptValue(store, runtime, value)?
        .ok_or_else(|| IDLException::DOM("DataError", "No key or key range specified."))
}

/// IDBKeyRange::includes (idb_key_range.cc:145-171).
pub fn Includes(range: &IDBKeyRange, key: &IDBKey) -> bool {
    range.Contains(key)
}
