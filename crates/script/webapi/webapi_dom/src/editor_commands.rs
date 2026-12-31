//! Document execCommand / queryCommand* (document.idl; Blink
//! core/editing/commands/document_exec_command.cc:53-93, 106-210).
//! Match the member and receiver before retaining the Window. Argument
//! conversion and command dispatch run after the bindings release the DOM.

use std::cell::RefCell;
use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use interaction::editor::{DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out};
use javascript::javascript_runtime::{HostContinuation, HostResult, HostValue, JavaScriptHostRuntime};
use webapi_bindings::host_result::{type_error, value};

/// The Window resolves its current frame and checks the command's value
/// in the calling ScriptState. JavaScript values stay in WebAPI.
// Kept: Document's Editor and Trusted Types services (document_exec_command.cc:53-93, 138-150), implemented by the Window store in webapi.
pub trait DocumentEditorCommandHost: 'static {
    fn RunEditorCommand(
        &self,
        document: &Rc<RefCell<DOM>>,
        operation: Op,
        name: &str,
        input: &HostValue,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Out, HostResult>;
}

/// Document `receiver`'s execCommand / queryCommand* member `member`
/// (`__editorCommandBrand` checks the receiver only). `None` for another
/// member.
pub fn PrepareEditorCommand(
    owner: &Rc<RefCell<DOM>>,
    host: &Rc<impl DocumentEditorCommandHost>,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostContinuation> {
    let operation = match member {
        "__editorCommandBrand" => None,
        "execCommand" => Some(Op::Execute),
        "queryCommandSupported" => Some(Op::Supported),
        "queryCommandEnabled" => Some(Op::Enabled),
        "queryCommandState" => Some(Op::State),
        "queryCommandIndeterm" => Some(Op::Indeterm),
        "queryCommandValue" => Some(Op::Value),
        _ => return None,
    };
    let dom = owner.borrow();
    let document = dom.GetDocument();
    let Some(index) = document
        .FindNodeById(receiver)
        .filter(|index| document.Node(*index).Type() == DOMNodeType::kDocument)
    else {
        return Some(Box::new(|_| type_error("Illegal Document invocation")));
    };
    let Some(operation) = operation else {
        return Some(Box::new(|_| HostResult::default()));
    };
    let html = document.DocumentType(index) == dom::persistent_document::DOMDocumentType::kHTML
        || document
            .Node(index)
            .Children()
            .iter()
            .any(|child| document.Node(*child).IsHTMLElement("html"));
    if !html {
        return Some(Box::new(|_| {
            crate::dom_exception::ThrowDOMException(&dom::error::DOMException {
                kind: dom::error::DOMExceptionKind::InvalidStateError,
                message: "Editing commands are only supported on HTML documents.",
            })
        }));
    }
    if index != document.Root() {
        return Some(Box::new(move |_| result(operation.Unavailable())));
    }
    let root = document.RootHandle();
    let name = match arguments.first() {
        Some(value) => value.clone(),
        _ => {
            return Some(Box::new(|_| {
                type_error("Editing command requires a DOMString name")
            }))
        }
    };
    // Only execCommand takes a value. Keep its union intact until the
    // editor has entered its recursion and event scopes.
    let input = if operation == Op::Execute {
        arguments.get(2).cloned().unwrap_or_default()
    } else {
        HostValue::default()
    };
    let owner = owner.clone();
    let host: Rc<dyn DocumentEditorCommandHost> = host.clone();
    Some(Box::new(move |runtime| {
        let converted = runtime.ToString(&name);
        if converted.exception.is_some() || converted.thrown.is_some() {
            return converted;
        }
        let name = match converted.value {
            HostValue::String(name) => name,
            HostValue::String16(units) => String::from_utf16_lossy(&units),
            other => match runtime.PrimitiveString(&other) {
                Some(units) => String::from_utf16_lossy(&units),
                None => return type_error("Editing command name conversion failed"),
            },
        };
        if owner.borrow().GetDocument().RootHandle() != root {
            return result(operation.Unavailable());
        }
        match host.RunEditorCommand(&owner, operation, &name, &input, runtime) {
            Ok(output) => result(output),
            Err(exception) => exception,
        }
    }))
}

fn result(output: Out) -> HostResult {
    match output {
        Out::Boolean(result) => value(HostValue::Boolean(result)),
        Out::Text(result) => value(HostValue::String(result)),
    }
}
