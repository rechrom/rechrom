//! insert_commands.cc:80-199. Create exactly one fragment for the current
//! document. Text fields consume its text, rich editors use ReplaceSelection.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    commands::editor_command_table::{
        EditingCommandType as Command, EditorCommandSource, ExecuteFunction as F,
    },
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError},
    editing_owners::InteractionDocument,
    ime::local_input_method_controller as editor,
    serializers::selection_markup::{self as markup, RetainedFragment},
};

pub struct FragmentCommandContext<'a> {
    pub command: Command,
    pub source: EditorCommandSource,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> FragmentCommandContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        command: Command,
        source: EditorCommandSource,
    ) -> Self {
        Self {
            command,
            source,
            dispatch,
        }
    }
    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }

    fn InInput(&self) -> bool {
        self.dispatch
            .FrameSelection()
            .Current()
            .and_then(|s| s.anchor.node_id)
            .is_some_and(|node| {
                let owner = self.Document().borrow();
                let doc = owner.GetDocument();
                let mut node = doc.FindNodeById(node);
                while let Some(index) = node {
                    if doc.Node(index).IsHTMLElement("input") {
                        return true;
                    }
                    node = doc.ParentOrShadowHostElement(index);
                }
                false
            })
    }

    pub fn Insert(&self, fragment: &RetainedFragment) -> Result<bool, EditorCommandError> {
        if !std::rc::Rc::ptr_eq(self.Document(), &fragment.document) || !fragment.IsCurrent() {
            return Ok(false);
        }
        // insert_commands.cc:116-133. INPUT inserts textContent (including
        // script/style text) with BR converted to LF through InsertText.
        if self.command == Command::InsertHTML && self.InInput() {
            let text = markup::FragmentTextContentWithBreaks(fragment);
            return editor::ExecuteTypingEditorCommand(
                self.dispatch,
                F::InsertCommands_ExecuteInsertText,
                &String::from_utf16_lossy(&text),
                self.source,
                None,
            );
        }
        editor::ApplyCommandFragment(self.dispatch, fragment)
            .map_err(EditorCommandError::RequiredPort)
    }
}

// Kept: a frame can replace InsertCommands independently of clipboard paste,
// trusted value conversion and the default formatting command set.
pub trait IFragmentCommandEngine {
    fn Execute(
        &self,
        ctx: &FragmentCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError>;
}

pub struct FragmentCommandEngine;

impl IFragmentCommandEngine for FragmentCommandEngine {
    fn Execute(
        &self,
        ctx: &FragmentCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        let owner = ctx.Document();
        let fragment = match ctx.command {
            Command::InsertHTML => {
                let text = value.encode_utf16().collect::<Vec<_>>();
                markup::CreateFragmentForInsertHTML(owner, &text)
            }
            Command::InsertImage => markup::CreateFragmentFromElement(owner, "img", "src", value),
            Command::InsertHorizontalRule => {
                markup::CreateFragmentFromElement(owner, "hr", "id", value)
            }
            _ => return Ok(false),
        }
        .map_err(|_| EditorCommandError::RequiredPort("InsertCommands native fragment"))?;
        ctx.Insert(&fragment)
    }
}
