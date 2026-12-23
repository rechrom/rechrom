//! Web Storage's facade wiring: the Page's shared areas (`dom_storage`)
//! the Window area's localStorage / sessionStorage read
//! (`WindowAreaStore::CreateStorageArea`), and the `storage` events other
//! Windows' mutations send this Window.
//!
//! The owners are the Page's (`DOMBindingsHost::local_storage`, the
//! process's LocalStorageImpl; `DOMBindingsHost::session_storage`, the
//! Page's session storage namespace), bound once per Window like the
//! IndexedDB backend. A Window outside a Page, or whose origin has no
//! storage key, keeps its own areas.
//!
//! Storage events (Chromium modules/storage at 6c1d401f). Each StorageArea
//! the Window creates registers as a source of its shared area
//! (CachedStorageArea::RegisterSource, cached_storage_area.cc:175-179,
//! from the StorageArea constructor, storage_area.cc:89). Another Window's
//! mutation queues a `dom_storage::StorageEventRecord` on the source's
//! inbox and wakes this Window's document thread (the observer pipe of
//! CachedStorageArea::KeyChanged / KeyDeleted / AllDeleted, cached_storage_
//! area.cc:333-495, from any Page of the process); the inbox is a
//! cross-thread task source of the Window's task runner, and each record
//! becomes one task that fires the StorageEvent at the Window
//! (StorageArea::EnqueueStorageEvent's LocalDOMWindow::EnqueueWindowEvent
//! on TaskType::kDOMManipulation, storage_area.cc:214-227; the Window's
//! one host task queue carries it). Adding a `storage` listener to the
//! Window creates both StorageAreas first, which is how a Window subscribes
//! (DOMWindowStorageController::DidAddEventListener,
//! dom_window_storage_controller.cc:37-50).
use super::*;
use dom_storage::{
    LocalStorageImpl, SessionStorageNamespace, StorageAreaImpl, StorageEventInbox,
    StorageEventRecord,
};
use interaction::events::{EventTargetRef, StorageEvent};
use std::cell::OnceCell;
use webapi_events::bound_events::STORAGE_EVENT_STORAGE_AREA;
use webapi_window::storage::{StorageArea, StorageType};

/// The Page's Web Storage owners, as bound to this Window, and the
/// Window's side of its storage events.
#[derive(Default)]
pub(super) struct WindowStorageBackends {
    local: RefCell<Option<Arc<LocalStorageImpl>>>,
    session: RefCell<Option<Arc<SessionStorageNamespace>>>,
    /// The Window's host task runner (bound with its workers' runner): the
    /// storage event inboxes are cross-thread sources of it.
    task_runner: OnceCell<webapi_fetch::workers::WorkerTaskRunner>,
    /// The realm's Storage prototype, for the Storage wrapper a storage
    /// event's storageArea needs before script read localStorage.
    prototype: RefCell<Option<JavaScriptValue>>,
    /// The cross-thread task sources of the Window's StorageAreas.
    sources: RefCell<Vec<u64>>,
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

    /// The realm's Storage prototype (once per Window).
    fn BindStoragePrototype(&self, prototype: Option<JavaScriptValue>) {
        let mut slot = self.storage_backends.prototype.borrow_mut();
        if slot.is_none() {
            *slot = prototype;
        }
    }

    /// The Window's host task runner, which takes the storage events other
    /// Windows' mutations queue for this one.
    pub(in crate::dom_bindings) fn BindStorageTaskRunner(
        &self,
        runner: webapi_fetch::workers::WorkerTaskRunner,
    ) {
        let _ = self.storage_backends.task_runner.set(runner);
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

    /// StorageArea::GetPageUrl (storage_area.cc:210-212): the Window's
    /// Document URL; empty while the Document is gone or being mutated.
    fn StoragePageURL(&self) -> String {
        let Some(document) = self.events.Document().borrow().upgrade() else {
            return String::new();
        };
        let Ok(owner) = document.try_borrow() else {
            return String::new();
        };
        owner.GetDocument().DocumentURL().to_owned()
    }

    /// DOMWindowStorage::GetOrCreateLocalStorage / GetOrCreateSessionStorage
    /// (dom_window_storage.cc:109-187): StorageController::
    /// GetLocalStorageArea (storage_controller.cc:114-122) or the Page's
    /// StorageNamespace::GetCachedArea (storage_namespace.cc:73-121) for
    /// the Window's storage key.
    fn StorageCachedAreaFor(&self, storage_type: StorageType) -> Arc<StorageAreaImpl> {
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

    /// StorageArea::Create (dom_window_storage.cc:146, 185; storage_area.cc:
    /// 79-95): the Window's StorageArea over the shared area, registered as
    /// its source (CachedStorageArea::RegisterSource) with the document
    /// thread's wake, the registration's inbox a cross-thread task source
    /// of the Window's task runner. A Window without a task runner
    /// registers no source (nothing could take its events).
    pub(super) fn CreateStorageAreaFor(&self, storage_type: StorageType) -> Rc<StorageArea> {
        let cached_area = self.StorageCachedAreaFor(storage_type);
        let store = self.self_.clone();
        let page_url: Box<dyn Fn() -> String> = Box::new(move || {
            store
                .upgrade()
                .map(|store| store.StoragePageURL())
                .unwrap_or_default()
        });
        let Some(runner) = self.storage_backends.task_runner.get().cloned() else {
            return StorageArea::new(storage_type, cached_area, None, page_url);
        };
        let source = cached_area.RegisterSource(self.DocumentThreadWakeForPosts());
        let inbox = source.Inbox().clone();
        let area = StorageArea::new(storage_type, cached_area, Some(source), page_url);
        self.RegisterStorageEventSource(&runner, &area, inbox);
        area
    }

    /// The StorageArea's inbox as a cross-thread task source of the
    /// Window's task runner: at the Window's next turn each record queued
    /// for it becomes one task (StorageArea::EnqueueStorageEvent,
    /// storage_area.cc:214-227).
    fn RegisterStorageEventSource(
        &self,
        runner: &webapi_fetch::workers::WorkerTaskRunner,
        area: &Rc<StorageArea>,
        inbox: Arc<StorageEventInbox>,
    ) {
        let has_inbox = inbox.clone();
        let has_posted: Rc<dyn Fn() -> bool> = Rc::new(move || has_inbox.HasEvent());
        let owner = self.self_.clone();
        let weak_area = Rc::downgrade(area);
        let post = runner.post.clone();
        let take: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(record) = inbox.TakeEvent() {
                let (owner, weak_area) = (owner.clone(), weak_area.clone());
                post(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
                    let (Some(owner), Some(area)) = (owner.upgrade(), weak_area.upgrade()) else {
                        return;
                    };
                    owner.DispatchStorageEvent(&area, record, runtime);
                }));
            }
        });
        let id = (runner.register)(has_posted, take);
        self.storage_backends.sources.borrow_mut().push(id);
    }

    /// The task StorageArea::EnqueueStorageEvent queued (storage_area.cc:
    /// 222-225): a trusted StorageEvent (StorageEvent::Create,
    /// storage_event.cc:42-68: `storage`, not bubbling, not cancelable)
    /// carrying the record's key, old and new value and the mutating
    /// Window's URL, whose storageArea is this Window's own StorageArea,
    /// dispatched at the Window. A destroyed Window, or one without any
    /// listener target, fires nothing.
    fn DispatchStorageEvent(
        &self,
        area: &Rc<StorageArea>,
        record: StorageEventRecord,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        if self.wrappers.IsContextDestroyed() {
            return;
        }
        // LocalDOMWindow's EventTarget (the realm's listener target 0); a
        // Window none of whose listeners was ever registered has none.
        let Some(target) = self.events.Listeners().borrow().get(&0).cloned() else {
            return;
        };
        if target.GetExecutionContext().is_none() {
            return;
        }
        let Some(clock) = self.events.Clock() else {
            return;
        };
        // StorageEvent::storage_area_: the Window's Storage wrapper (the
        // one `localStorage` / `sessionStorage` returns).
        let local = area.StorageType() == StorageType::LocalStorage;
        let prototype = self.storage_backends.prototype.borrow().clone();
        let wrapper = WindowMembers::StorageWrapper(self, local, prototype, runtime);
        if wrapper.thrown.is_some() || wrapper.exception.is_some() {
            return;
        }
        let storage_area = self.EnsureObject(area.clone() as Rc<dyn ScriptNativeObject>);
        let text = |units: Option<Vec<u16>>| units.map(|units| String::from_utf16_lossy(&units));
        let event = EventRef::new(StorageEvent::new(
            "storage",
            text(record.key),
            text(record.old_value),
            text(record.new_value),
            record.url,
            clock.as_ref(),
        ));
        // EnqueueWindowEvent dispatches from the engine: trusted.
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        {
            let mut events = self.events.Events().borrow_mut();
            let id = events.BindConstructedNative(&event, || self.Allocate());
            events.SetObjectMember(id, STORAGE_EVENT_STORAGE_AREA, Some(HostObjectRef { id: storage_area }));
        }
        WindowAreaStore::WithEventInvocation(self, runtime, &mut |invoker| {
            let current: EventTargetRef = target.clone();
            target.DispatchEventInternalWithTarget(&event, current, Some(invoker));
        });
    }

    /// ExecutionContext teardown: the StorageAreas leave their areas'
    /// sources and their inboxes leave the Window's task runner.
    pub(super) fn StorageEventsContextDestroyed(&self) {
        WindowMembers::StorageContextDestroyed(self);
        let sources = std::mem::take(&mut *self.storage_backends.sources.borrow_mut());
        if let Some(runner) = self.storage_backends.task_runner.get() {
            for source in sources {
                (runner.unregister)(source);
            }
        }
    }
}

impl DOMJavaScriptBindings {
    /// Bind the Page's storage owners and the realm's Storage prototype.
    fn BindStorage(&self) {
        self.window_store.BindStorageBackends(
            self.services.host.local_storage.clone(),
            self.services.host.session_storage.clone(),
        );
        self.window_store
            .BindStoragePrototype(self.prototypes.get("Storage").cloned());
    }

    /// Window.localStorage / sessionStorage (window_local_storage.idl,
    /// window_session_storage.idl): bind the Page's owners, then read the
    /// Window's StorageArea, whose first read creates the named-property
    /// wrapper.
    pub(in crate::dom_bindings) fn PrepareStorageGetter(&self, local: bool) -> HostContinuation {
        self.BindStorage();
        let owner = self.window_store.clone();
        let prototype = self.prototypes.get("Storage").cloned();
        Box::new(move |runtime| owner.StorageWrapper(local, prototype, runtime))
    }

    /// DOMWindowStorageController::DidAddEventListener
    /// (dom_window_storage_controller.cc:37-50): a `storage` listener added
    /// to the Window creates its localStorage and sessionStorage
    /// StorageAreas, which subscribes it to the storage events of both
    /// areas.
    pub(in crate::dom_bindings) fn DidAddWindowEventListener(&self, receiver: HostObjectId, event_type: &str) {
        if receiver != 0 || event_type != "storage" {
            return;
        }
        self.BindStorage();
        self.window_store
            .GetOrCreateStorageArea(StorageType::LocalStorage);
        self.window_store
            .GetOrCreateStorageArea(StorageType::SessionStorage);
    }
}
