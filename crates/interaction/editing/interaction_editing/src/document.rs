//! Blink core/editing/commands/document_exec_command.cc:53-93, 106-210.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Document commands borrow one frame dispatcher. A query can run during
//! value conversion. A recursive execution returns false.

use crate::core::editing::editing_event_dispatch::{EditingEventDispatch, EditorCommandError};
use crate::{
    EditingCommandType, EditingEngine, EditingTriState, EditorCommandContext, EditorCommandSource,
};
use std::{borrow::Cow, rc::Rc};

/// Document exposes only the operation and primitive command result; the
/// descriptor, selection, compiled declarations and Editor remain private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentEditorCommandOperation {
    Execute,
    Supported,
    Enabled,
    State,
    Indeterm,
    Value,
}
#[derive(Clone, Debug)]
pub enum DocumentEditorCommandResult {
    Boolean(bool),
    Text(String),
}

impl DocumentEditorCommandOperation {
    pub fn Unavailable(self) -> DocumentEditorCommandResult {
        match self {
            Self::Value => DocumentEditorCommandResult::Text(String::new()),
            _ => DocumentEditorCommandResult::Boolean(false),
        }
    }
}

/// A native caller supplies text directly. The bindings defer conversion
/// until the editor has identified the HTML sink and entered the command
/// scope. None keeps the exception in the calling script invocation.
pub enum DocumentEditorCommandValue<'a> {
    Text(&'a str),
    Check(&'a mut dyn FnMut(bool) -> Option<String>),
}

impl<'a> From<&'a str> for DocumentEditorCommandValue<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

impl<'a> DocumentEditorCommandValue<'a> {
    pub fn Resolve(self, html_sink: bool) -> Option<Cow<'a, str>> {
        match self {
            Self::Text(text) => Some(Cow::Borrowed(text)),
            Self::Check(check) => check(html_sink).map(Cow::Owned),
        }
    }
}

impl EditingEngine {
    pub fn DocumentEditorCommand(
        &self,
        dispatch: &dyn EditingEventDispatch,
        operation: DocumentEditorCommandOperation,
        name: &str,
        value: DocumentEditorCommandValue<'_>,
    ) -> Result<DocumentEditorCommandResult, EditorCommandError> {
        use DocumentEditorCommandOperation::*;
        use DocumentEditorCommandResult::{Boolean, Text};
        let Some(frame) = dispatch.BoundFrameSelection() else {
            return Ok(operation.Unavailable());
        };
        if !Rc::ptr_eq(dispatch.Document(), frame.DocumentOwner()) || !frame.IsAvailable() {
            return Ok(operation.Unavailable());
        }
        // document_exec_command.cc:126-150. The event queue drains before
        // the recursion guard drops, including on conversion failure.
        let _command;
        let _events;
        if operation == Execute {
            let Some(scope) = dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .TryExecCommandScope()
            else {
                return Ok(Boolean(false));
            };
            _command = scope;
            _events = dispatch.EditorCommandEventQueueScope();
            dispatch.TidyUpHtmlStructure()?;
        }

        let command = EditingCommandType::FromCommandName(name);
        let ctx = EditorCommandContext::new(dispatch, command, EditorCommandSource::kDom, None);
        Ok(match operation {
            Execute => {
                let root = dispatch.Document().borrow().GetDocument().RootHandle();
                let html =
                    command == EditingCommandType::InsertHTML && self.commands.IsSupported(&ctx);
                let Some(text) = value.Resolve(html) else {
                    return Ok(Boolean(false));
                };
                // Script can replace the frame's Document during conversion.
                if dispatch.Document().borrow().GetDocument().RootHandle() != root
                    || !frame.IsAvailable()
                {
                    return Ok(Boolean(false));
                }
                Boolean(self.commands.Execute(&ctx, &text)?)
            }
            Supported => Boolean(self.commands.IsSupported(&ctx)),
            Enabled => Boolean(self.commands.IsEnabled(&ctx)?),
            State => Boolean(self.commands.State(&ctx)? == EditingTriState::kTrue),
            Indeterm => Boolean(self.commands.State(&ctx)? == EditingTriState::kMixed),
            Value => Text(self.commands.Value(&ctx)?),
        })
    }
}
