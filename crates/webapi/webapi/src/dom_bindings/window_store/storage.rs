//! The Window's Web Storage areas (`webapi_window::storage`) in its wrapper
//! store: Window.localStorage / sessionStorage (DOMWindowStorage, host
//! members of the generated Window), the generated Storage members and the
//! named-property interceptor of a Storage wrapper (V8Storage's
//! NamedPropertyHandlerConfiguration -> StorageArea::AnonymousNamedGetter /
//! AnonymousNamedSetter / NamedPropertyQuery, Chromium
//! modules/storage/storage_area.cc:129-175 at 6c1d401f).
use super::*;
use javascript::javascript_runtime::{HostNamedPropertiesBinding, HostNamedSetterConversion};
use webapi_bindings::idl::IDLOperation;
use webapi_window::storage::{DispatchStorage, StorageArea};

/// The named-property callbacks of a Storage wrapper.
pub(in crate::dom_bindings) const STORAGE_NAMED_MEMBERS: [&str; 3] =
    ["__storageNamedGet", "__storageNamedSet", "__storageNamedQuery"];

impl WindowWrapperStore {
    /// The Storage area bound to wrapper `id`.
    pub(in crate::dom_bindings) fn StorageOf(&self, id: u64) -> Option<Rc<StorageArea>> {
        self.NativeObject(id)?.downcast().ok()
    }

    /// DOMWindowStorage::localStorage / sessionStorage: the Window's one
    /// area of each kind. Its wrapper is a platform object with Storage's
    /// named-property interceptor, created on the first read; later reads
    /// return the same wrapper.
    pub(in crate::dom_bindings) fn StorageWrapper(
        &self,
        local: bool,
        prototype: Option<JavaScriptValue>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if self.destroyed.get() {
            return HostResult::default();
        }
        let area = if local {
            self.storage.local.clone()
        } else {
            self.storage.session.clone()
        };
        let id = self.EnsureObject(area);
        if self.storage_wrappers.borrow().contains(&id) {
            return HostResult {
                value: self.NativeValue(id),
                ..Default::default()
            };
        }
        let binding = HostNamedPropertiesBinding {
            wrapper: true,
            holder: self.NativeValue(id),
            prototype: prototype
                .map(HostValue::JavaScriptValue)
                .unwrap_or(HostValue::Null(JavaScriptNull)),
            getter: STORAGE_NAMED_MEMBERS[0].into(),
            setter: STORAGE_NAMED_MEMBERS[1].into(),
            query: STORAGE_NAMED_MEMBERS[2].into(),
            // V8Storage::NamedPropertySetterCallback converts the value
            // with NativeValueTraits<IDLString>.
            setter_conversion: HostNamedSetterConversion::DOMString,
        };
        let result = runtime.CreateNamedPropertiesObject(&binding);
        if result.thrown.is_none() && result.exception.is_none() {
            self.storage_wrappers.borrow_mut().insert(id);
        }
        result
    }

    /// One generated Storage member on wrapper `receiver`.
    pub(in crate::dom_bindings) fn DispatchStorageGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
    ) -> HostResult {
        let Some(area) = self.StorageOf(receiver) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        match DispatchStorage(&area, operation, member, args) {
            Some(result) if result.handled => result,
            _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation"),
        }
    }

    /// The named-property callbacks (storage_area.cc:129-175): a read of a
    /// stored key returns its value (other names fall through to the
    /// ordinary lookup), a write stores the converted value, the query
    /// answers NamedPropertyQuery.
    pub(in crate::dom_bindings) fn StorageNamedProperty(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
    ) -> HostResult {
        let Some(area) = self.StorageOf(receiver) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        let units = |value: Option<&HostValue>| -> Option<Vec<u16>> {
            match value? {
                HostValue::String(text) => Some(text.encode_utf16().collect()),
                HostValue::String16(units) => Some(units.to_vec()),
                _ => None,
            }
        };
        let Some(name) = units(args.first()) else {
            return HostResult {
                handled: false,
                ..Default::default()
            };
        };
        match member {
            "__storageNamedQuery" => HostResult {
                value: HostValue::Boolean(area.NamedPropertyQuery(&name)),
                ..Default::default()
            },
            "__storageNamedSet" => {
                let Some(value) = units(args.get(1)) else {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        "Storage value must be a string",
                    );
                };
                if !area.SetItem(name.clone(), value) {
                    return HostResult {
                        thrown: Some((self.exception)(
                            "QuotaExceededError",
                            &format!(
                                "Setting the value of '{}' exceeded the quota.",
                                String::from_utf16_lossy(&name)
                            ),
                        )),
                        ..Default::default()
                    };
                }
                HostResult::default()
            }
            _ => match area.GetItem(&name) {
                Some(value) => HostResult {
                    value: HostValue::String16(value.into()),
                    ..Default::default()
                },
                None => HostResult {
                    handled: false,
                    ..Default::default()
                },
            },
        }
    }
}
