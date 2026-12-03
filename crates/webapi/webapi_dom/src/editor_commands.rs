//! Document execCommand / queryCommand* (document.idl; Blink
//! core/editing/commands/document_exec_command.cc). The continuation
//! releases the bindings before entering the existing synchronous
//! Interaction transaction through the Page's editor doors.

use std::cell::RefCell;
use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use interaction::editor::{DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out};
use javascript::javascript_runtime::{HostContinuation, HostResult, HostValue, JavaScriptHostRuntime};
use webapi_bindings::host_result::{type_error, value};

use crate::doors::{DocumentEditorCommandExecutor, DocumentEditorCommandHandler};

/// The TrustedHTML check of execCommand's value (`html_sink`: whether the
/// command inserts HTML), with the current script invocation.
pub type ExecCommandValueCheck =
    Rc<dyn Fn(&HostValue, bool, &mut dyn JavaScriptHostRuntime) -> Result<String, HostResult>>;

/// Document `receiver`'s execCommand / queryCommand* member `member`
/// (`__editorCommandBrand` checks the receiver only). `None` for another
/// member.
pub fn PrepareEditorCommand(
    document: &RefCell<DOM>,
    handler: Option<DocumentEditorCommandHandler>,
    execute: Option<DocumentEditorCommandExecutor>,
    check_value: ExecCommandValueCheck,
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
    let owner = document.borrow();
    let document = owner.GetDocument();
    let Some(index) = document
        .FindNodeById(receiver)
        .filter(|index| document.Node(*index).Type() == DOMNodeType::kDocument)
    else {
        return Some(Box::new(|_| type_error("Illegal Document invocation")));
    };
    if operation.is_none() {
        return Some(Box::new(|_| HostResult::default()));
    }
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
    let current = index == document.Root();
    let operation = operation.unwrap();
    let name = match arguments.first() {
        Some(value) => value.clone(),
        _ => return Some(Box::new(|_| type_error("Editing command requires a DOMString name"))),
    };
    // execCommand(commandId, showUI, value) (document.idl); the
    // queryCommand* members take the commandId alone.
    let command_value = arguments
        .get(if operation == Op::Execute { 2 } else { 1 })
        .cloned()
        .unwrap_or_default();
    Some(Box::new(move |runtime| {
        if !current {
            return value(if operation == Op::Value {
                HostValue::String(String::new())
            } else {
                HostValue::Boolean(false)
            });
        }
        let converted = runtime.ToString(&name);
        if converted.exception.is_some() || converted.thrown.is_some() {
            return converted;
        }
        let Some(name) = runtime.PrimitiveString(&converted.value) else {
            return type_error("Editing command name conversion failed");
        };
        let name = String::from_utf16_lossy(&name);
        if operation == Op::Execute {
            let Some(execute) = execute else {
                return value(HostValue::Boolean(false));
            };
            let mut check = |html_sink, runtime: &mut dyn JavaScriptHostRuntime| {
                check_value(&command_value, html_sink, runtime)
            };
            return execute(&name, &mut check, runtime);
        }
        let Some(handler) = handler else {
            return value(if operation == Op::Value {
                HostValue::String(String::new())
            } else {
                HostValue::Boolean(false)
            });
        };
        match handler(operation, &name, "", runtime) {
            Ok(Out::Boolean(result)) => value(HostValue::Boolean(result)),
            Ok(Out::Text(result)) => value(HostValue::String(result)),
            Err(error) => type_error(&format!("Editing command service required: {error:?}")),
        }
    }))
}
