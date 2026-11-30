//! Web Storage: the Window's `localStorage` and `sessionStorage` behind the
//! generated `StorageImpl` (idl/storage.idl; Chromium modules/storage/
//! storage_area.cc and cached_storage_area.cc at 6c1d401f).
//!
//! Rechrom has no StorageArea backend (DOMStorage mojo service, disk
//! persistence or StorageEvent fan-out to other Windows), so each Window
//! keeps both areas in memory for its lifetime, as window_webidl.js does
//! today; the per-area quota and the QuotaExceededError are Blink's.
//!
//! Routed: Window.localStorage / sessionStorage are host members of the
//! generated Window; the facade keeps both areas in the Window's wrapper
//! store and gives each one wrapper with Storage's named-property
//! interceptor (`NamedPropertyQuery`, getItem / setItem). The runtime's
//! interceptor has no deleter or enumerator yet, so `delete storage[key]`
//! and own-key enumeration do not reach the area.

use crate::idl::StorageImpl;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use std::{any::Any, cell::RefCell, rc::Rc};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// mojom::blink::StorageArea::kPerStorageAreaQuota (10 MiB).
pub const PER_STORAGE_AREA_QUOTA: usize = 10 * 1024 * 1024;

/// StorageArea::StorageType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageType {
    LocalStorage,
    SessionStorage,
}

/// One storage area's map (StorageAreaMap): the key / value pairs in
/// insertion order (Blink iterates its hash map; window_webidl.js's Map
/// keeps insertion order, which this preserves) and the quota used, in
/// UTF-16 bytes of keys and values (StorageAreaMap::QuotaUsed).
#[derive(Default)]
struct StorageAreaMap {
    entries: Vec<(Vec<u16>, Vec<u16>)>,
    quota_used: usize,
}

impl StorageAreaMap {
    fn Find(&self, key: &[u16]) -> Option<usize> {
        self.entries.iter().position(|(k, _)| k == key)
    }
}

/// StorageArea (storage_area.h) over its CachedStorageArea.
pub struct StorageArea {
    storage_type: StorageType,
    map: RefCell<StorageAreaMap>,
}

impl StorageArea {
    pub fn new(storage_type: StorageType) -> Rc<Self> {
        Rc::new(Self {
            storage_type,
            map: RefCell::new(StorageAreaMap::default()),
        })
    }
    pub fn StorageType(&self) -> StorageType {
        self.storage_type
    }
    /// CachedStorageArea::GetLength.
    pub fn GetLength(&self) -> u32 {
        self.map.borrow().entries.len() as u32
    }
    /// CachedStorageArea::GetKey: the key at `index`, null past the end.
    pub fn GetKey(&self, index: u32) -> Option<Vec<u16>> {
        self.map
            .borrow()
            .entries
            .get(index as usize)
            .map(|(key, _)| key.clone())
    }
    /// CachedStorageArea::GetItem: null without the key.
    pub fn GetItem(&self, key: &[u16]) -> Option<Vec<u16>> {
        let map = self.map.borrow();
        map.Find(key).map(|index| map.entries[index].1.clone())
    }
    /// CachedStorageArea::SetItem: false when the new value would exceed
    /// the area's quota (StorageAreaMap::SetItemInternal: only a size
    /// increase past the quota fails).
    pub fn SetItem(&self, key: Vec<u16>, value: Vec<u16>) -> bool {
        let mut map = self.map.borrow_mut();
        let new_size = (key.len() + value.len()) * 2;
        let old = map.Find(&key);
        let old_size = old.map_or(0, |index| {
            let (k, v) = &map.entries[index];
            (k.len() + v.len()) * 2
        });
        let quota_used = map.quota_used - old_size + new_size;
        if new_size > old_size && quota_used > PER_STORAGE_AREA_QUOTA {
            return false;
        }
        map.quota_used = quota_used;
        match old {
            Some(index) => map.entries[index].1 = value,
            None => map.entries.push((key, value)),
        }
        true
    }
    /// CachedStorageArea::RemoveItem.
    pub fn RemoveItem(&self, key: &[u16]) {
        let mut map = self.map.borrow_mut();
        if let Some(index) = map.Find(key) {
            let (k, v) = map.entries.remove(index);
            map.quota_used -= (k.len() + v.len()) * 2;
        }
    }
    /// CachedStorageArea::Clear.
    pub fn Clear(&self) {
        *self.map.borrow_mut() = StorageAreaMap::default();
    }
    /// StorageArea::NamedPropertyEnumerator (storage_area.cc:150-167): the
    /// keys in order, for the facade's named-property interceptor.
    pub fn Keys(&self) -> Vec<Vec<u16>> {
        self.map
            .borrow()
            .entries
            .iter()
            .map(|(key, _)| key.clone())
            .collect()
    }
    /// StorageArea::NamedPropertyQuery (storage_area.cc:169-175).
    pub fn NamedPropertyQuery(&self, name: &[u16]) -> bool {
        let length: Vec<u16> = "length".encode_utf16().collect();
        name != length.as_slice() && self.GetItem(name).is_some()
    }
}

impl ScriptNativeObject for StorageArea {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Storage"
    }
}

/// The Window's two areas (DOMWindowStorage::localStorage /
/// sessionStorage, created on first access and kept for the Window).
pub struct WindowStorage {
    pub local: Rc<StorageArea>,
    pub session: Rc<StorageArea>,
}

impl Default for WindowStorage {
    fn default() -> Self {
        Self {
            local: StorageArea::new(StorageType::LocalStorage),
            session: StorageArea::new(StorageType::SessionStorage),
        }
    }
}

/// The receiver of one generated Storage member.
pub struct StorageBinding<'a> {
    pub area: &'a StorageArea,
}

// cpp: third_party/blink/renderer/modules/storage/storage_area.cc:93-146.
// CanAccessStorage (the sandbox / opaque-origin SecurityError) has no
// Rechrom origin check yet: every Window may access its areas.
impl StorageImpl for StorageBinding<'_> {
    fn length(&self) -> IDLResult<u32> {
        Ok(self.area.GetLength())
    }
    fn key(&mut self, index: u32) -> IDLResult<Option<DOMString>> {
        Ok(self.area.GetKey(index).map(|key| DOMString::FromUnits(&key)))
    }
    fn getItem(&mut self, key: DOMString) -> IDLResult<Option<DOMString>> {
        Ok(self
            .area
            .GetItem(&key.ToUnits())
            .map(|value| DOMString::FromUnits(&value)))
    }
    /// StorageArea::setItem (storage_area.cc:113-127).
    fn setItem(&mut self, key: DOMString, value: DOMString) -> IDLResult<()> {
        if !self.area.SetItem(key.ToUnits(), value.ToUnits()) {
            return Err(IDLException::DOM(
                "QuotaExceededError",
                format!("Setting the value of '{}' exceeded the quota.", key.ToText()),
            ));
        }
        Ok(())
    }
    fn removeItem(&mut self, key: DOMString) -> IDLResult<()> {
        self.area.RemoveItem(&key.ToUnits());
        Ok(())
    }
    fn clear(&mut self) -> IDLResult<()> {
        self.area.Clear();
        Ok(())
    }
}

/// Dispatch `member` of Storage on `area`.
pub fn DispatchStorage(
    area: &StorageArea,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    arguments: &[javascript::javascript_runtime::HostValue],
) -> Option<javascript::javascript_runtime::HostResult> {
    crate::idl::DispatchStorage(&mut StorageBinding { area }, operation, member, arguments)
}
