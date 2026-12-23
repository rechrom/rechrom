//! Web Storage: the Window's `localStorage` and `sessionStorage` behind the
//! generated `StorageImpl` (idl/storage.idl; Chromium modules/storage/
//! storage_area.cc and dom_window_storage.cc at 6c1d401f).
//!
//! Each Window keeps one StorageArea of each type (DOMWindowStorage::
//! local_storage_ / session_storage_), the script object over a shared
//! area (`dom_storage::StorageAreaImpl`, Blink's CachedStorageArea): the
//! profile's localStorage area of the Window's storage key
//! (StorageController::GetLocalStorageArea, storage_controller.cc:114-122)
//! or the Page's sessionStorage area of it (StorageNamespace::
//! GetCachedArea, storage_namespace.cc:73-121). The shared areas outlive
//! the Window, so a navigation, a reload and every same-origin frame see
//! the same items. The per-area quota and the QuotaExceededError are
//! Blink's.
//!
//! Not yet: the `storage` event fan-out to the other Windows of an area
//! (CachedStorageArea::EnqueueStorageEvent, cached_storage_area.cc) and
//! CanAccessStorage's SecurityError for opaque origins (dom_window_storage.
//! cc:117-125, 161-169): a Window of an opaque origin keeps its own areas.
//!
//! Routed: Window.localStorage / sessionStorage are host members of the
//! generated Window; the facade keeps both areas in the Window's wrapper
//! store and gives each one wrapper with Storage's named-property
//! interceptor (`NamedPropertyQuery`, getItem / setItem, the deleter and the
//! enumerator).

use crate::idl::StorageImpl;
use dom_storage::StorageAreaImpl;
use interaction::script::ScriptNativeObject;
use std::{
    any::Any,
    cell::OnceCell,
    rc::Rc,
    sync::Arc,
};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// mojom::blink::StorageArea::kPerStorageAreaQuota (10 MiB).
pub const PER_STORAGE_AREA_QUOTA: usize = dom_storage::kPerStorageAreaQuota;

/// StorageArea::StorageType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageType {
    LocalStorage,
    SessionStorage,
}

/// StorageArea (storage_area.h): one Window's script object over its
/// CachedStorageArea, the shared area of its storage key.
pub struct StorageArea {
    storage_type: StorageType,
    cached_area: Arc<StorageAreaImpl>,
}

impl StorageArea {
    /// StorageArea::Create (storage_area.cc).
    pub fn new(storage_type: StorageType, cached_area: Arc<StorageAreaImpl>) -> Rc<Self> {
        Rc::new(Self {
            storage_type,
            cached_area,
        })
    }
    pub fn StorageType(&self) -> StorageType {
        self.storage_type
    }
    /// CachedStorageArea::GetLength.
    pub fn GetLength(&self) -> u32 {
        self.cached_area.GetLength()
    }
    /// CachedStorageArea::GetKey: the key at `index`, null past the end.
    pub fn GetKey(&self, index: u32) -> Option<Vec<u16>> {
        self.cached_area.GetKey(index)
    }
    /// CachedStorageArea::GetItem: null without the key.
    pub fn GetItem(&self, key: &[u16]) -> Option<Vec<u16>> {
        self.cached_area.GetItem(key)
    }
    /// CachedStorageArea::SetItem: false when the new value would exceed
    /// the area's quota.
    pub fn SetItem(&self, key: Vec<u16>, value: Vec<u16>) -> bool {
        self.cached_area.SetItem(key, value)
    }
    /// CachedStorageArea::RemoveItem.
    pub fn RemoveItem(&self, key: &[u16]) {
        self.cached_area.RemoveItem(key)
    }
    /// CachedStorageArea::Clear.
    pub fn Clear(&self) {
        self.cached_area.Clear()
    }
    /// StorageArea::NamedPropertyEnumerator (storage_area.cc:150-167): the
    /// keys in order, for the facade's named-property interceptor.
    pub fn Keys(&self) -> Vec<Vec<u16>> {
        self.cached_area.Keys()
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

/// The Window's two StorageAreas (DOMWindowStorage::local_storage_ /
/// session_storage_), created on first access over the shared area and
/// kept for the Window (DOMWindowStorage::GetOrCreateLocalStorage /
/// GetOrCreateSessionStorage, dom_window_storage.cc:109-187).
#[derive(Default)]
pub struct WindowStorage {
    local: OnceCell<Rc<StorageArea>>,
    session: OnceCell<Rc<StorageArea>>,
}

impl WindowStorage {
    /// The Window's StorageArea of `storage_type`; the first access binds
    /// it to the shared area `cached_area` gives.
    pub fn GetOrCreate(
        &self,
        storage_type: StorageType,
        cached_area: impl FnOnce() -> Arc<StorageAreaImpl>,
    ) -> Rc<StorageArea> {
        let slot = match storage_type {
            StorageType::LocalStorage => &self.local,
            StorageType::SessionStorage => &self.session,
        };
        slot.get_or_init(|| StorageArea::new(storage_type, cached_area()))
            .clone()
    }
}

/// The receiver of one generated Storage member.
pub struct StorageBinding<'a> {
    pub area: &'a StorageArea,
}

// cpp: third_party/blink/renderer/modules/storage/storage_area.cc:93-146.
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
