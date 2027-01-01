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
    use super::table::{Action as F, Lookup};
    use interaction_editing_core::core::editing::commands::{
        editor_command_input_type::InputTypeFromCommandType,
        local_editor_commands::editor_command_queries::CommandQuery,
    };
    let Some(descriptor) = Lookup(command) else {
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
    use EditingCommandType as C;
    // Commands that edit through the lifecycle barrier share one dispatch.
    // StyleWithCSS and UseCSS only change the editing mode.
    if matches!(
        descriptor.action,
        F::List | F::Format | F::Fragment | F::Style | F::Delete | F::Yank | F::Typing | F::History
    ) && !matches!(command, C::StyleWithCss | C::UseCss)
    {
        let menu = source == EditorCommandSource::kMenuOrKeyBinding;
        let frame = dispatch.FrameSelection();
        if menu
            && descriptor.action != F::History
            && !CommandQuery(dispatch).CanExecuteEditingCommand()
        {
            return Ok(false);
        }
        if matches!(
            descriptor.action,
            F::List | F::Format | F::Fragment | F::Style
        ) && ((command != C::InsertHTML && !frame.CanEditRichly())
            || (command == C::CreateLink && value.is_empty()))
        {
            return Ok(false);
        }

        // editor_command.cc:2096-2185. Only bindings send this event. Yank
        // supplies its own text payload. Never retain a selection across script.
        if menu && descriptor.action != F::Yank {
            let identity = dispatch
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity();
            let input = InputTypeFromCommandType(command, frame);
            let history_root = if descriptor.action == F::History {
                engine.history.BeforeInputTarget(&ctx.History())
            } else {
                None
            };
            if !dispatch.EditingBeforeInput(command, input, history_root)? {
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
            if let Some(context) = dispatch.GetActiveEditContext() {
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
    }

    match descriptor.action {
        F::DefaultParagraphSeparator => {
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
            Ok(true)
        }
        F::Move => engine
            .movement
            .Execute(&super::MoveCommandContext::new(dispatch, command, source)),
        F::Selection => engine
            .selection
            .Execute(&super::SelectionCommandContext::new(
                dispatch, command, source,
            )),
        F::Host(action) => dispatch.ExecuteFrameHostCommand(action),
        F::Clipboard(action) => engine
            .clipboard
            .Execute(&super::ClipboardCommandContext::new(
                dispatch, action, source,
            ))
            .map_err(EditorCommandError::RequiredPort),
        F::OverWrite => Ok(false),

        F::List => engine.list.Execute(&engine.Paragraph(ctx)),
        F::Format => engine.format.Execute(&engine.Paragraph(ctx), value),
        F::Fragment => {
            // INPUT consumes a fragment's UTF-16 text via the same typing
            // child. This nested insertion has no key or second beforeinput.
            let insert = |text: &[u16]| {
                engine.typing.Execute(
                    &super::TypingCommandContext::new(dispatch, C::InsertText, source, None),
                    text,
                )
            };
            engine.fragment.Execute(
                &super::FragmentCommandContext::new(dispatch, command, source, &insert),
                value,
            )
        }
        F::Style => engine.style.Execute(
            &super::StyleCommandContext::new(dispatch, command, source),
            value,
        ),
        F::Delete | F::Yank => engine
            .deletion
            .Execute(&super::DeleteCommandContext::new(dispatch, command, source)),
        F::Typing => {
            let text = if command == C::InsertText {
                value.encode_utf16().collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            engine.typing.Execute(
                &super::TypingCommandContext::new(dispatch, command, source, triggering_event),
                &text,
            )
        }
        F::History => engine.history.Execute(&ctx.History()),
    }
}
