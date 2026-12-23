//! Web Storage's facade wiring: the Page's shared areas (`dom_storage`)
//! the Window area's localStorage / sessionStorage read
//! (`WindowAreaStore::StorageCachedArea`).
//!
//! The owners are the Page's (`DOMBindingsHost::local_storage`, the
//! process's LocalStorageImpl; `DOMBindingsHost::session_storage`, the
//! Page's session storage namespace), bound once per Window like the
//! IndexedDB backend. A Window outside a Page, or whose origin has no
//! storage key, keeps its own areas.
use super::*;
use dom_storage::{LocalStorageImpl, SessionStorageNamespace, StorageAreaImpl};
use webapi_window::storage::StorageType;

/// The Page's Web Storage owners, as bound to this Window.
#[derive(Default)]
pub(super) struct WindowStorageBackends {
    local: RefCell<Option<Arc<LocalStorageImpl>>>,
    session: RefCell<Option<Arc<SessionStorageNamespace>>>,
}

impl WindowWrapperStore {
    /// Bind the Page's Web Storage owners (once per Window).
    fn BindStorageBackends(
        &self,
        local: Option<Arc<LocalStorageImpl>>,
        session: Option<Arc<SessionStorageNamespace>>,
    ) {
        if let Some(local) = local {
            self.storage_backends.local.borrow_mut().get_or_insert(local);
        }
        if let Some(session) = session {
            self.storage_backends.session.borrow_mut().get_or_insert(session);
        }
    }

    /// LocalDOMWindow::GetStorageKey (the first-party BlinkStorageKey of the
    /// Window's origin), serialized; None for an origin that serializes as
    /// "null" (an opaque origin), which shares no area.
    fn StorageKey(&self) -> Option<String> {
        let document = self.events.Document().borrow().upgrade()?;
        let owner = document.borrow();
        let origin = owner.GetDocument().SecurityContext().Origin();
        if origin.IsOpaque() {
            return None;
        }
        let key = origin.ToString();
        (key != "null").then_some(key)
    }

    /// DOMWindowStorage::GetOrCreateLocalStorage / GetOrCreateSessionStorage
    /// (dom_window_storage.cc:109-187): StorageController::
    /// GetLocalStorageArea (storage_controller.cc:114-122) or the Page's
    /// StorageNamespace::GetCachedArea (storage_namespace.cc:73-121) for
    /// the Window's storage key.
    pub(super) fn StorageCachedAreaFor(&self, storage_type: StorageType) -> Arc<StorageAreaImpl> {
        let Some(storage_key) = self.StorageKey() else {
            // CanAccessLocalStorage / CanAccessSessionStorage are false for
            // an opaque origin (Blink throws SecurityError); the Window
            // keeps its own area instead.
            return StorageAreaImpl::new();
        };
        match storage_type {
            StorageType::LocalStorage => match self.storage_backends.local.borrow().as_ref() {
                Some(local) => local.GetOrCreateStorageArea(&storage_key),
                None => StorageAreaImpl::new(),
            },
            StorageType::SessionStorage => match self.storage_backends.session.borrow().as_ref() {
                Some(session) => session.GetCachedArea(&storage_key),
                None => StorageAreaImpl::new(),
            },
        }
    }
}

impl DOMJavaScriptBindings {
    /// Window.localStorage / sessionStorage (window_local_storage.idl,
    /// window_session_storage.idl): bind the Page's owners, then read the
    /// Window's StorageArea, whose first read creates the named-property
    /// wrapper.
    pub(in crate::dom_bindings) fn PrepareStorageGetter(&self, local: bool) -> HostContinuation {
        self.window_store.BindStorageBackends(
            self.services.host.local_storage.clone(),
            self.services.host.session_storage.clone(),
        );
        let owner = self.window_store.clone();
        let prototype = self.prototypes.get("Storage").cloned();
        Box::new(move |runtime| owner.StorageWrapper(local, prototype, runtime))
    }
}
