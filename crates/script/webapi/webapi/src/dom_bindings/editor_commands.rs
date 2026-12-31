//! Document commands use the Window's current frame and ScriptState.
//! Keep the original exception here if value conversion runs script.

use super::*;
use interaction::editor::{
    DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out,
    DocumentEditorCommandValue,
};
use webapi_dom::editor_commands::{DocumentEditorCommandHost, PrepareEditorCommand};
use webapi_events::window_invocation::ScriptStateInvocation;

impl DOMJavaScriptBindings {
    pub(super) fn PrepareEditorCommand(
        &self,
        receiver: u64,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        PrepareEditorCommand(
            &self.document,
            &self.native_store,
            receiver,
            member,
            arguments,
        )
    }
}

impl DocumentEditorCommandHost for window_store::WindowWrapperStore {
    fn RunEditorCommand(
        &self,
        document: &Rc<RefCell<DOM>>,
        operation: Op,
        name: &str,
        input: &HostValue,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Out, HostResult> {
        let Some(frame) = self.FrameForDocument(document) else {
            return Ok(operation.Unavailable());
        };
        let invocation = ScriptStateInvocation::new(self, runtime, None);
        let scoped = frame.WithScriptInvocation(&invocation);
        let mut exception = None;
        let mut check = |html_sink| match invocation
            .WithRuntime(|runtime| self.CheckExecCommandValue(input, html_sink, runtime))
        {
            Ok(text) => Some(text),
            Err(error) => {
                exception = Some(error);
                None
            }
        };
        let value = if operation == Op::Execute {
            DocumentEditorCommandValue::Check(&mut check)
        } else {
            DocumentEditorCommandValue::Text("")
        };
        let result = scoped.DocumentEditorCommand(document, operation, name, value);
        scoped.CompleteFormSubmissions(document);
        if let Some(error) = exception {
            return Err(error);
        }
        result.map_err(|error| {
            webapi_bindings::host_result::type_error(&format!(
                "Editing command service required: {error:?}"
            ))
        })
    }
}
