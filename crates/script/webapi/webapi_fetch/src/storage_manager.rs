//! StorageManager behind the generated `StorageManagerImpl`
//! (idl/storage_manager.idl, storage_estimate.idl; Chromium modules/quota/
//! storage_manager.cc and modules/file_system_access/
//! storage_manager_file_system_access.cc at 6c1d401f).
//!
//! Each member answers in a later Window task, as the QuotaManagerHost and
//! PermissionService replies do. Rechrom has no quota manager:
//! estimate() reports a fixed default-bucket quota ([`QUOTA_BYTES`]) and
//! no usage (the IndexedDB backend reports no per-origin size yet), so its
//! usageDetails are empty (StorageUsageDetails lists only systems with
//! usage). persisted() reads the persistent-storage permission's state and
//! persist() requests it; without a prompt, a fresh profile's state is not
//! granted, so both answer false. getDirectory() rejects with a
//! NotSupportedError: Rechrom has no origin private file system.

use crate::idl::{self, StorageManagerImpl};
use crate::script_tasks::{NewResolver, Settle};
use crate::window_fetch::{WindowFetch, WindowFetchStore};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

/// The quota estimate() reports for the default storage bucket: a fixed
/// 10 GiB (Chromium's QuotaSettings give a bucket a share of the volume;
/// Rechrom reports this constant instead of probing the disk).
pub const QUOTA_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// The TypeError of an opaque origin (storage_manager.cc kUniqueOriginErrorMessage).
pub(crate) const UNIQUE_ORIGIN_ERROR: &str = "The operation is not supported in this context.";

/// getDirectory()'s NotSupportedError: no origin private file system.
pub(crate) const NO_FILE_SYSTEM_ERROR: &str = "The origin private file system is not available.";

/// The StorageEstimate estimate() answers (QueryStorageUsageAndQuotaCallback),
/// shared by the Window's and the workers' StorageManager.
pub(crate) fn Estimate() -> HostValue {
    HostValue::Record(vec![
        ("quota".into(), HostValue::Number(QUOTA_BYTES as f64)),
        ("usage".into(), HostValue::Number(0.0)),
        ("usageDetails".into(), HostValue::Record(Vec::new())),
    ])
}

/// StorageManager: the Window's `navigator.storage`.
pub struct StorageManager;

impl ScriptNativeObject for StorageManager {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "StorageManager"
    }
}

/// The Window's StorageManager state.
#[derive(Default)]
pub struct StorageManagerState {
    manager: RefCell<Option<Rc<StorageManager>>>,
}

impl StorageManagerState {
    /// The StorageManager, once created.
    pub(crate) fn Existing(&self) -> Option<Rc<StorageManager>> {
        self.manager.borrow().clone()
    }
    /// The Window's one StorageManager (NavigatorStorageQuota::storage).
    pub(crate) fn Manager(&self) -> Rc<StorageManager> {
        self.manager
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(StorageManager))
            .clone()
    }
}

/// The receiver of one generated StorageManager member.
pub struct StorageManagerBinding<'a, S: WindowFetchStore> {
    pub store: &'a S,
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
}

impl<S: WindowFetchStore> StorageManagerBinding<'_, S> {
    fn Runtime(&mut self) -> IDLResult<&mut dyn JavaScriptHostRuntime> {
        match self.runtime.as_deref_mut() {
            Some(runtime) => Ok(runtime),
            None => Err(IDLException::NotImplemented),
        }
    }
    /// SecurityOrigin::IsOpaque of the Window's origin: a TypeError.
    fn CheckOrigin(&self) -> IDLResult<()> {
        let origin = crate::workers::dedicated_worker::WindowOrigin(&self.store.DocumentURL(), &self.store.BaseURL());
        if origin.is_tuple() {
            Ok(())
        } else {
            Err(IDLException::TypeError(UNIQUE_ORIGIN_ERROR.into()))
        }
    }
    /// A promise the Window's next task settles with `answer()`
    /// (resolve with Ok, reject with Err).
    fn Reply(
        &mut self,
        answer: Box<dyn FnOnce(&S, &mut dyn JavaScriptHostRuntime) -> Result<HostValue, HostValue>>,
    ) -> IDLResult<HostValue> {
        let store = self.store;
        let runtime = self.Runtime()?;
        let resolver = NewResolver(runtime)?;
        let Some(runner) = store.FetchState().workers.TaskRunner() else {
            return Err(IDLException::TypeError("The operation was aborted due to shutdown.".into()));
        };
        let owner = store.WeakSelf();
        let (resolve, reject) = (resolver.resolve.clone(), resolver.reject.clone());
        (runner.post)(Box::new(move |runtime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.IsContextDestroyed() {
                return;
            }
            match answer(&*owner, runtime) {
                Ok(value) => Settle(runtime, &resolve, value),
                Err(reason) => Settle(runtime, &reject, reason),
            }
        }));
        Ok(resolver.promise)
    }
}

// cpp: third_party/blink/renderer/modules/quota/storage_manager.cc
impl<S: WindowFetchStore> StorageManagerImpl for StorageManagerBinding<'_, S> {
    /// StorageManager::persisted: whether the persistent-storage permission
    /// is granted.
    fn persisted(&mut self) -> IDLResult<HostValue> {
        self.CheckOrigin()?;
        self.Reply(Box::new(|_, _| Ok(HostValue::Boolean(false))))
    }
    /// StorageManager::persist: the persistent-storage permission request
    /// (no prompt: not granted).
    fn persist(&mut self) -> IDLResult<HostValue> {
        self.CheckOrigin()?;
        self.Reply(Box::new(|_, _| Ok(HostValue::Boolean(false))))
    }
    /// StorageManager::estimate (QueryStorageUsageAndQuotaCallback).
    fn estimate(&mut self) -> IDLResult<HostValue> {
        self.CheckOrigin()?;
        self.Reply(Box::new(|_, _| Ok(Estimate())))
    }
    /// StorageManagerFileSystemAccess::getDirectory: no origin private file
    /// system in Rechrom.
    fn getDirectory(&mut self) -> IDLResult<HostValue> {
        self.Reply(Box::new(|owner, _| Err(owner.Exception("NotSupportedError", NO_FILE_SYSTEM_ERROR))))
    }
}

/// One generated StorageManager member.
pub fn Dispatch<'a, S: WindowFetchStore>(
    store: &'a S,
    runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = StorageManagerBinding { store, runtime };
    idl::DispatchStorageManager(&mut binding, operation, member, arguments)
}
