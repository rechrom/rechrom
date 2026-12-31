// Copyright 2021 The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/closewatcher/close_watcher.h
use dom_values::popup_types::CloseWatcherId;
use interaction_event_dispatch::bindings::script_invocation::ScriptNativeObject;
use interaction_event_dispatch::core::dom::events::event_target::EventTarget;
use std::{cell::RefCell, rc::Rc};

/// EventTarget and AbortSignal handle are the source watcher's native members;
/// state and stack membership remain exclusively on its canonical DOM owner.
pub struct NativeCloseWatcher {
    pub watcher: CloseWatcherId,
    pub host_id: u64,
    pub target: Rc<EventTarget>,
    pub abort_handle: RefCell<Option<Rc<dyn ScriptNativeObject>>>,
    pub did_destroy: RefCell<Option<Rc<dyn Fn()>>>,
}
impl ScriptNativeObject for NativeCloseWatcher {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "CloseWatcher"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(handle) = self.abort_handle.borrow().clone() {
            visit(handle);
        }
    }
}
