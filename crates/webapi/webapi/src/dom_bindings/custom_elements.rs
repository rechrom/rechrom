//! Handoffs to the HTML area's custom element routing
//! (`webapi_html::custom_element_bindings`): this realm lends its Document,
//! the Window's registry and the store's ElementInternals value projection;
//! `new` of a custom element creates it through the DOM area's
//! createElement (`webapi_dom::document::CreateElementMutation`).
use super::*;
pub(super) use webapi_html::custom_element_bindings::ReactionInvoker;
use webapi_html::custom_element_bindings::{CustomElementsArea, IsCustomElementRegistry};

impl DOMJavaScriptBindings {
    fn CustomElementsArea(&self) -> CustomElementsArea<'_> {
        let store = self.native_store.clone();
        CustomElementsArea {
            document: &self.document,
            registry: self.window_store.CustomElementRegistry(),
            state_value: Rc::new(move |state| store.ElementInternalsStateValue(state)),
        }
    }

    /// The emitter a continuation applies a DOM mutation through.
    fn ContinuationEmitter(&self) -> ScopedDOMMutationEmitter {
        match self.scoped_emit_mutation.clone() {
            Some(emitter) => emitter,
            None => {
                let emitter = self.emit_mutation.clone();
                Rc::new(move |mutation: &DOMMutation, _: &mut dyn JavaScriptHostRuntime| {
                    (emitter.borrow_mut())(mutation);
                    Ok(())
                })
            }
        }
    }

    pub(super) fn CustomElementReactionInvoker(&self) -> ReactionInvoker {
        self.CustomElementsArea().ReactionInvoker()
    }

    pub fn ScheduleCustomElementBackupReactions(&mut self) -> Result<(), javascript::javascript_runtime::NativeMicrotaskEnqueueError> {
        self.CustomElementsArea().ScheduleBackupReactions(&self.custom_element_backup_queued, self.HostObjectNamespace(), &self.runtime_realm)
    }

    pub(super) fn IsCustomElementRegistry(&self, receiver: HostObjectId) -> bool {
        IsCustomElementRegistry(&*self.native_store, receiver)
    }

    /// LocalDOMWindow::customElements (window.idl, a host member of the
    /// generated Window): the Window's one registry, whose wrapper the
    /// Window keeps.
    pub(super) fn PrepareCustomElementsGetter(&self) -> HostContinuation {
        let store = self.native_store.clone();
        Box::new(move |_| store.CustomElementRegistryValue())
    }

    pub(super) fn PrepareCustomElementRegistryMember(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        self.CustomElementsArea().PrepareRegistryMember(call, &|value| self.LocalHostObject(value), &|id| self.IsCustomElementRegistry(id))
    }

    pub(super) fn PrepareHTMLConstructor(&self, arguments: &[HostValue]) -> HostContinuation {
        let document = self.document.clone();
        let create = Rc::new(move |name: &str| webapi_dom::document::CreateElementMutation(&document, name));
        self.CustomElementsArea().PrepareHTMLConstructor(arguments, self.ContinuationEmitter(), create)
    }
}
