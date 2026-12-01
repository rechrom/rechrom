//! CloseWatcher bindings live in the HTML area
//! (`webapi_html::close_watcher`, Blink core/html/closewatcher). The facade
//! keeps the Page door binding and lends its native wrapper store as
//! `webapi_html::close_watcher::CloseWatcherBindings`.
use super::*;
use interaction::default::core::html::closewatcher::close_watcher::NativeCloseWatcher;

impl WindowWrapperStore {
    pub(in crate::dom_bindings) fn BindCloseWatcherHost(&self, host: services::CloseWatcherHost) {
        *self.close_watcher_host.borrow_mut() = Some(host);
    }
    /// One generated CloseWatcher member (`webapi_html::close_watcher::
    /// DispatchCloseWatcher`) on wrapper `receiver` (0 for the
    /// constructor), with the document's CloseWatcher stack door and the
    /// current runtime.
    pub(in crate::dom_bindings) fn DispatchCloseWatcherGenerated(
        &self,
        receiver: u64,
        operation: webapi_bindings::idl::IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let host = self.close_watcher_host.borrow().clone();
        let mut binding = webapi_html::close_watcher::CloseWatcherBinding {
            bindings: self,
            host,
            receiver,
            runtime,
        };
        webapi_html::close_watcher::DispatchCloseWatcher(&mut binding, operation, member, args)
            .filter(|result| result.handled)
            .unwrap_or_else(|| {
                HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
            })
    }
}

// The wrapper store lent to the HTML area's CloseWatcher bindings. Each
// method forwards to the store's own inherent operation.
impl webapi_html::close_watcher::CloseWatcherBindings for WindowWrapperStore {
    fn IsContextDestroyed(&self) -> bool {
        self.destroyed.get()
    }
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>> {
        WindowWrapperStore::SignalFromValue(self, value)
    }
    fn Allocate(&self) -> u64 {
        WindowWrapperStore::Allocate(self)
    }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        let target =
            event_listeners::CreateGenericTarget(self.document.clone(), self.graph.clone(), id);
        target
            .EventTarget()
            .expect("native CloseWatcher EventTarget")
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::StoreAt(self, id, object)
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::Trace(self, object)
    }
    fn PublishChange(&self, change: C) {
        self.Publish([change]);
    }
    fn UnrootOnDestroy(&self, id: u64, native: Weak<NativeCloseWatcher>) -> Rc<dyn Fn()> {
        let graph = self.graph.clone();
        let bindings = self.self_.clone();
        Rc::new(move || {
            if let Some(graph) = graph.upgrade() {
                graph.Publish([webapi_html::close_watcher::UnrootChange(id)]);
            }
            if let (Some(bindings), Some(native)) = (bindings.upgrade(), native.upgrade()) {
                bindings.Trace(native);
            }
        })
    }
    fn CloseWatcher(&self, id: u64) -> Option<Rc<NativeCloseWatcher>> {
        self.NativeFromValue::<NativeCloseWatcher>(&HostValue::Object(HostObjectRef { id }))
    }
}
