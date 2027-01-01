//! Widget commands and interpreted keys must reach the chosen movement
//! instance, while selection and Document support stay independent.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    *,
};
use crate::{
    EditingCommandType as Command, EditorCommandEngine, EditorCommandError as Error,
    EditorCommandSource as Source, IMoveCommandEngine, MoveCommandContext,
};
use interaction::input_events::{InputEvent, KeyEvent};

#[derive(Default)]
struct Trace(RefCell<Vec<(Command, Source)>>);
struct Moves(Rc<Trace>);
impl IMoveCommandEngine for Moves {
    fn Execute(&self, ctx: &MoveCommandContext<'_>) -> Result<bool, Error> {
        self.0 .0.borrow_mut().push((ctx.command, ctx.source));
        Ok(ctx.command != Command::MoveRight)
    }
}

#[test]
fn widget_and_interpreted_arrows_use_the_same_child_without_dom_fallback() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        let commands = EditorCommandEngine::new(
            Box::new(crate::ClipboardCommandEngine),
            Box::new(crate::StyleCommandEngine),
            Box::new(crate::BlockFormattingEngine),
            Box::new(crate::ListCommandEngine),
            Box::new(crate::FormatCommandEngine),
            Box::new(crate::FragmentCommandEngine),
            Box::new(Moves(trace.clone())),
            Box::new(crate::SelectionCommandEngine),
            Box::new(crate::DeleteCommandEngine),
            Box::new(crate::TypingCommandEngine),
            Box::new(crate::HistoryCommandEngine::default()),
        );
        with_rich_commands(commands, |page| {
            eval(
                page,
                "check(!document.execCommand('moveLeft'), 'menu only');",
            );
            send(page, "MoveRight");
            send(page, "MovePageDownAndModifySelection");
            page.Dispatch(&InputEvent::Key(KeyEvent {
                key: "ArrowLeft".into(),
                code: "ArrowLeft".into(),
                key_code: 37,
                ..Default::default()
            }))
            .unwrap();
            eval(page,"check(window.getSelection().focusOffset === 1, 'no fallback');
                check(document.execCommand('selectAll') && !window.getSelection().isCollapsed, 'selection child');");
            assert_eq!(
                trace.0.take(),
                [
                    (Command::MoveRight, Source::kMenuOrKeyBinding),
                    (
                        Command::MovePageDownAndModifySelection,
                        Source::kMenuOrKeyBinding
                    ),
                    (Command::MoveLeft, Source::kMenuOrKeyBinding)
                ]
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn move_and_extend_share_the_live_caret_and_respect_selectstart() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            send(page, "MoveForward");
            eval(
                page,
                "window.sel = window.getSelection();
                check(sel.isCollapsed && sel.focusOffset === 2, 'forward '+sel.focusOffset);
                window.cancelSelection = e => e.preventDefault();
                field.addEventListener('selectstart', cancelSelection);",
            );
            send(page, "MoveForwardAndModifySelection");
            eval(
                page,
                "check(sel.isCollapsed && sel.focusOffset === 2, 'canceled');
                field.removeEventListener('selectstart', cancelSelection);",
            );
            send(page, "MoveForwardAndModifySelection");
            eval(page,"check(sel.anchorOffset === 2 && sel.focusOffset === 3, 'extended '+sel.anchorOffset+' '+sel.focusOffset);");
        });
    });
}
