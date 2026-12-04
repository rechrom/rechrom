//! Handoff of Document execCommand / queryCommand* to the DOM area's
//! editing bindings (`webapi_dom::editor_commands`) over the Page's editor
//! doors and the Window store's Trusted Types check of the value.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn PrepareEditorCommand(&self, receiver: u64, member: &str, arguments: &[HostValue]) -> Option<HostContinuation> {
        let store = self.native_store.clone();
        let check = Rc::new(move |value: &HostValue, html_sink, runtime: &mut dyn JavaScriptHostRuntime| store.CheckExecCommandValue(value, html_sink, runtime));
        let host = &self.services.host;
        webapi_dom::editor_commands::PrepareEditorCommand(&self.document, host.document_editor_command.clone(), host.execute_document_editor_command.clone(), check, receiver, member, arguments)
    }
}
