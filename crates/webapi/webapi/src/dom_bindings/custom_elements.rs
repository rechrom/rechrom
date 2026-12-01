//! The custom-element backup reaction scheduling of the bindings; the `__ce*`
//! members live in the HTML area (`webapi_html::custom_element_reactions`).
use super::*;

impl DOMJavaScriptBindings {
    /// Page's existing checkpoint owner schedules unscoped DOM reactions.
    /// Returning a handle never invokes script while the host is borrowed.
    pub fn TakeCustomElementBackupCallback(&mut self) -> Option<JavaScriptFunction> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        if self.custom_element_backup_queued
            || document.HasActiveCustomElementReactionScope()
            || !document.HasPendingCustomElementBackupReactions()
        {
            return None;
        }
        let callback = self
            .method_wrappers
            .get("__customElementBackupReactions")?
            .clone();
        self.custom_element_backup_queued = true;
        Some(callback)
    }

    /// Enqueue the original Document's backup element queue on its same Agent.
    /// The installed helper receives that Document explicitly after Window reuse.
    pub fn ScheduleCustomElementBackupReactions(
        &mut self,
    ) -> Result<(), javascript::javascript_runtime::NativeMicrotaskEnqueueError> {
        let Some(callback) = self.TakeCustomElementBackupCallback() else {
            return Ok(());
        };
        let namespace = self
            .HostObjectNamespace()
            .expect("scripted Document namespace")
            .Downgrade();
        let callback = callback.Downgrade();
        let document = {
            let owner = self.document.borrow();
            owner.GetDocument().Node(owner.GetDocument().Root()).Id()
        };
        self.runtime_realm
            .Upgrade()
            .and_then(|realm| realm.NativeMicrotasks())
            .ok_or(javascript::javascript_runtime::NativeMicrotaskEnqueueError::RealmDestroyed)?
            .Enqueue(Box::new(move |runtime| {
                let Some(namespace) = namespace.Upgrade() else {
                    return;
                };
                let Some(callback) = callback.Upgrade() else {
                    return;
                };
                let runtime = runtime.expect("scripted Agent lends its current runtime");
                let _scope = runtime.EnterHostObjectNamespace(&namespace);
                let result = runtime.Call(
                    &callback,
                    &HostValue::default(),
                    &[namespace.Wrap(HostValue::Object(HostObjectRef { id: document }))],
                );
                if let Some(error) = result.exception {
                    let _ = runtime.ReportException(&HostValue::String(error.message));
                }
            }))
    }

    pub(super) fn CustomElementCall(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        let store = &self.native_store;
        webapi_html::custom_element_reactions::CustomElementCall(
            &self.document,
            &mut self.custom_element_backup_queued,
            &|state| store.ElementInternalsStateValue(state),
            receiver,
            member,
            arguments,
        )
    }
}
