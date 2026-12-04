//! Handoff of Element.requestFullscreen / Document.exitFullscreen to the
//! DOM area (`webapi_dom::fullscreen`, where their IDL lives) over this
//! realm's emitter, the bootstrap's event helper and the Window task queue.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn PrepareFullscreen(&mut self, receiver: HostObjectId, member: &str) -> Option<HostContinuation> {
        let store = self.window_store.clone();
        let fire = self.method_wrappers.get("__fireFullscreenEvent").cloned();
        webapi_dom::fullscreen::PrepareFullscreen(&self.document, &self.emit_mutation, fire, Rc::new(move |task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>| store.PostWindowTask(task)), receiver, member)
    }
}
