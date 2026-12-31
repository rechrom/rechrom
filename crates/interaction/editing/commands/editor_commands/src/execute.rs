//! InternalCommand routing for menu, key and DOM sources.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15, editor_command.cc:2096-2198.
use super::{EditingCommandType, EditorCommandContext, EditorCommandError, EditorCommandSource};

/// Editor::Command execution: EditorCommand::Execute (editor_command.cc
/// :2096-2198) with its InternalCommand dispatch to the command families.
pub(super) fn Execute(
    engine: &super::EditorCommandEngine,
    ctx: &EditorCommandContext<'_>,
    value: &str,
) -> Result<bool, EditorCommandError> {
    let EditorCommandContext {
        dispatch,
        command,
        source,
        triggering_event,
    } = *ctx;
    use interaction_editing_core::core::editing::{
        commands::{
            editor_command_input_type::InputTypeFromCommandType,
            editor_command_table::ExecuteFunction as F,
        },
        ime::local_input_method_controller as editor,
    };
    let Some(descriptor) = command.Descriptor() else {
        return Ok(false);
    };
    // editor_command.cc EditorCommand::Execute: `if
    // (!CanExecute(triggering_event)) return false;` for every source. A
    // key binding (kMenuOrKeyBinding) is gated too: MoveDown, MoveToEndOf
    // Line, ... are EnabledInEditableTextOrCaretBrowsing, so an arrow,
    // Home or End key over a caret in non-editable content is not handled
    // by the Editor and reaches KeyboardEventManager's scroll default
    // (keyboard_event_manager.cc DefaultKeyboardEventHandler). The
    // enabled checks of a key binding first update the editing lifecycle
    // (EnabledInEditableText: UpdateStyleAndLayout(kEditing)).
    if source == EditorCommandSource::kMenuOrKeyBinding {
        dispatch.FrameSelection().PrepareEditing();
    }
    let can_execute = engine
        .CanExecute(ctx, descriptor)
        .map_err(EditorCommandError::RequiredPort)?;
    if !can_execute {
        return Ok(false);
    }
    if descriptor.execute == F::ExecuteDefaultParagraphSeparator {
        use interaction_editing_core::core::editing::editor::EditorParagraphSeparator;
        let separator = if value.eq_ignore_ascii_case("div") {
            Some(EditorParagraphSeparator::kIsDiv)
        } else if value.eq_ignore_ascii_case("p") {
            Some(EditorParagraphSeparator::kIsP)
        } else {
            None
        };
        if let Some(separator) = separator {
            dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .SetDefaultParagraphSeparator(separator);
        }
        return Ok(true);
    }
    match descriptor.execute {
        F::Move => {
            return engine
                .movement
                .Execute(&super::MoveCommandContext::new(dispatch, command, source))
        }
        F::Selection => {
            return engine
                .selection
                .Execute(&super::SelectionCommandContext::new(
                    dispatch, command, source,
                ))
        }
        _ => {}
    }
    use EditingCommandType as C;
    enum Action<'a> {
        List(&'a dyn super::IListCommandEngine),
        Format(&'a dyn super::IFormatCommandEngine),
        Fragment(&'a dyn super::IFragmentCommandEngine),
        Style(&'a dyn super::IStyleCommandEngine),
        Delete(&'a dyn super::IDeleteCommandEngine),
        Typing,
    }
    let action = match descriptor.execute {
        F::InsertCommands_ExecuteInsertOrderedList
        | F::InsertCommands_ExecuteInsertUnorderedList
        | F::ExecuteIndent
        | F::ExecuteOutdent => Action::List(&*engine.list),
        F::ExecuteFormatBlock
        | F::ExecuteCreateLink
        | F::ExecuteUnlink
        | F::ExecuteRemoveFormat => Action::Format(&*engine.format),
        F::InsertCommands_ExecuteInsertHtml
        | F::InsertCommands_ExecuteInsertImage
        | F::InsertCommands_ExecuteInsertHorizontalRule => Action::Fragment(&*engine.fragment),
        F::StyleCommands_ExecuteStyleWithCss | F::StyleCommands_ExecuteUseCss => {
            return engine.style.Execute(
                &super::StyleCommandContext::new(dispatch, descriptor, source),
                value,
            )
        }
        f if f.IsStyleCommand() => Action::Style(&*engine.style),
        F::Delete | F::Yank => Action::Delete(&*engine.deletion),
        F::ExecuteUndo
        | F::ExecuteRedo
        | F::InsertCommands_ExecuteInsertLineBreak
        | F::InsertCommands_ExecuteInsertParagraph
        | F::InsertCommands_ExecuteInsertNewline
        | F::InsertCommands_ExecuteInsertNewlineInQuotedContent
        | F::InsertCommands_ExecuteInsertTab
        | F::InsertCommands_ExecuteInsertBacktab
        | F::InsertCommands_ExecuteInsertText => Action::Typing,
        _ => {
            if let Some(result) = dispatch.ExecuteFrameHostCommand(descriptor.execute) {
                return result;
            }
            if let Some(command) = ctx.Clipboard(descriptor.execute) {
                return engine
                    .clipboard
                    .Execute(&command)
                    .map_err(EditorCommandError::RequiredPort);
            }
            return Ok(false);
        }
    };

    let menu = source == EditorCommandSource::kMenuOrKeyBinding;
    let frame = dispatch.FrameSelection();
    if menu
        && !matches!(descriptor.execute, F::ExecuteUndo | F::ExecuteRedo)
        && !editor::CanExecuteEditingCommand(dispatch)
    {
        return Ok(false);
    }
    if !matches!(action, Action::Delete(_) | Action::Typing)
        && ((command != C::InsertHTML && !frame.CanEditRichly())
            || (command == C::CreateLink && value.is_empty()))
    {
        return Ok(false);
    }

    // editor_command.cc:2096-2185. Only bindings send this event. Yank
    // supplies its own text payload. Never retain a selection across script.
    if menu && descriptor.execute != F::Yank {
        let identity = dispatch
            .Document()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        let input = InputTypeFromCommandType(command, frame);
        if !dispatch.EditingBeforeInputFromSource(command, input, source)? {
            return Ok(true);
        }
        if !frame.IsAvailable()
            || dispatch
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity()
                != identity
        {
            return Ok(false);
        }
        if let Some(context) = dispatch
            .InputMethodState()
            .as_ref()
            .and_then(|state| state.GetActiveEditContext())
        {
            match command {
                C::ToggleBold
                | C::ToggleItalic
                | C::ToggleUnderline
                | C::InsertTab
                | C::InsertBacktab
                | C::InsertNewline
                | C::InsertLineBreak => return Ok(true),
                C::DeleteBackward => {
                    context.DeleteBackward();
                    return Ok(true);
                }
                C::DeleteForward => {
                    context.DeleteForward();
                    return Ok(true);
                }
                C::DeleteWordBackward => {
                    context.DeleteWordBackward();
                    return Ok(true);
                }
                C::DeleteWordForward => {
                    context.DeleteWordForward();
                    return Ok(true);
                }
                _ => {}
            }
        }
    }
    frame.PrepareEditing();
    match action {
        Action::List(list) => {
            list.Execute(&super::ListCommandContext::new(dispatch, command, source))
        }
        Action::Format(format) => format.Execute(
            &super::FormatCommandContext::new(dispatch, command, source),
            value,
        ),
        Action::Fragment(fragment) => fragment.Execute(
            &super::FragmentCommandContext::new(dispatch, command, source),
            value,
        ),
        Action::Style(style) => style.Execute(
            &super::StyleCommandContext::new(dispatch, descriptor, source),
            value,
        ),
        Action::Delete(deletion) => {
            deletion.Execute(&super::DeleteCommandContext::new(dispatch, command, source))
        }
        Action::Typing => editor::ExecuteTypingEditorCommand(
            dispatch,
            descriptor.execute,
            value,
            source,
            triggering_event,
        ),
    }
}
