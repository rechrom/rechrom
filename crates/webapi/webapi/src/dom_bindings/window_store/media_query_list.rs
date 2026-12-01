//! The Window's MediaQueryLists (`webapi_window::media_query_list`) in its
//! wrapper store: matchMedia (MediaQueryMatcher::MatchMedia, a host member
//! of the generated Window), the generated MediaQueryList members, the
//! deprecated addListener / removeListener, and the `change` events
//! MediaQueryMatcher::MediaFeaturesChanged queues after Page's viewport /
//! preference mutations. Blink enqueues them as unique animation-frame
//! events (Document::EnqueueUniqueAnimationFrameEvent), dispatched before
//! the next frame's requestAnimationFrame callbacks, as trusted `change`
//! MediaQueryListEvents (`webapi_events::script_event_binding::
//! CreateMediaQueryListEvent`).
use super::*;
use interaction::dispatch::core::dom::events::event::EventTargetRef;
use webapi_bindings::idl::IDLOperation;
use webapi_window::media_query_list::{DispatchMediaQueryList, MediaQueryList, MediaQueryListStore};
use webapi_window::viewport::WindowViewport;

impl MediaQueryListStore for WindowWrapperStore {
    fn Allocate(&self) -> u64 {
        WindowWrapperStore::Allocate(self)
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::StoreAt(self, id, object)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        self.objects.borrow().get(&id).cloned()
    }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        event_listeners::CreateGenericTarget(self.document.clone(), self.graph.clone(), id)
            .EventTarget()
            .expect("a generic EventTarget")
    }
}

impl WindowWrapperStore {
    /// The bootstrap's capture of EventTarget's initial addEventListener /
    /// removeEventListener.
    pub(in crate::dom_bindings) fn BindEventTargetListenerOperation(
        &self,
        name: &str,
        callback: &JavaScriptFunction,
    ) {
        let mut operations = self.event_target_operations.borrow_mut();
        match name {
            "__eventTargetAddListener" => operations.0 = Some(callback.clone()),
            "__eventTargetRemoveListener" => operations.1 = Some(callback.clone()),
            _ => {}
        }
    }

    /// The MediaQueryList bound to wrapper `id`.
    pub(in crate::dom_bindings) fn MediaQueryListOf(&self, id: u64) -> Option<Rc<MediaQueryList>> {
        self.NativeObject(id)?.downcast().ok()
    }

    /// LocalDOMWindow::matchMedia (local_dom_window.cc): a new list from
    /// the Window's MediaQueryMatcher.
    pub(in crate::dom_bindings) fn MatchMedia(&self, args: &[HostValue]) -> HostResult {
        if self.destroyed.get() {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            );
        }
        let query = match args.first() {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        let viewport = self.media_viewport.borrow().clone();
        let list = self.media_matcher.MatchMedia(self, &viewport, &query);
        HostResult {
            value: self.NativeValue(list.id),
            ..Default::default()
        }
    }

    /// One generated MediaQueryList member on wrapper `receiver`.
    /// addListener / removeListener (addDeprecatedListener /
    /// removeDeprecatedListener, media_query_list.cc:53-59) add or remove a
    /// `change` listener; a null listener does nothing.
    pub(in crate::dom_bindings) fn DispatchMediaQueryListGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if self.MediaQueryListOf(receiver).is_none() {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        }
        if operation == IDLOperation::Call && matches!(member, "addListener" | "removeListener") {
            let listener = args.first().cloned().unwrap_or_default();
            if matches!(listener, HostValue::Null(_) | HostValue::Undefined(_)) {
                return HostResult::default();
            }
            let operations = self.event_target_operations.borrow().clone();
            let function = if member == "addListener" {
                operations.0
            } else {
                operations.1
            };
            let Some(function) = function else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "EventTarget listener operations are unavailable",
                );
            };
            let result = runtime.CallValue(
                &HostValue::JavaScriptFunction(function),
                &self.NativeValue(receiver),
                &[HostValue::String("change".into()), listener],
            );
            if result.thrown.is_some() || result.exception.is_some() {
                return result;
            }
            return HostResult::default();
        }
        let viewport = self.media_viewport.borrow().clone();
        DispatchMediaQueryList(self, &viewport, receiver, operation, member, args)
            .filter(|result| result.handled)
            .unwrap_or_else(|| {
                HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
            })
    }

    /// Page changed a media value (viewport size, scale or a preference):
    /// MediaQueryMatcher::MediaFeaturesChanged re-evaluates the lists and
    /// queues the change events of those whose result changed.
    pub(in crate::dom_bindings) fn MediaFeaturesChanged(&self, viewport: WindowViewport) {
        *self.media_viewport.borrow_mut() = viewport.clone();
        let changed = self.media_matcher.MediaFeaturesChanged(&viewport);
        let mut queued = self.media_changes.borrow_mut();
        for list in changed {
            // EnqueueUniqueAnimationFrameEvent: one event per list.
            if !queued.iter().any(|queued| Rc::ptr_eq(queued, &list)) {
                queued.push(list);
            }
        }
    }

    pub(in crate::dom_bindings) fn HasPendingMediaQueryChanges(&self) -> bool {
        !self.media_changes.borrow().is_empty()
    }

    /// Dispatch the queued `change` events (ScriptedAnimationController's
    /// DispatchEvents, before the frame's animation frame callbacks).
    pub(in crate::dom_bindings) fn DispatchMediaQueryChanges(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        let lists = std::mem::take(&mut *self.media_changes.borrow_mut());
        let Some(clock) = self.clock.clone() else {
            return;
        };
        if self.destroyed.get() {
            return;
        }
        let invocation = AbortInvocation {
            owner: self,
            runtime: RefCell::new(runtime),
            native_events: RefCell::new(Vec::new()),
            synthetic: None,
        };
        for list in lists {
            let target = list.Target().clone();
            if target.GetExecutionContext().is_none() {
                continue;
            }
            // MediaQueryMatcher::MediaFeaturesChanged: a trusted
            // MediaQueryListEvent carrying the list's media and matches.
            let event = webapi_events::script_event_binding::CreateMediaQueryListEvent(
                clock.as_ref(),
                list.Media(),
                list.Matches(),
            );
            let current: EventTargetRef = target.clone();
            target.DispatchEventInternalWithTarget(&event, current, Some(&invocation));
        }
    }
}
