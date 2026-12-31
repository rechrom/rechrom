//! Fragment parsing belongs to the selected InsertCommands implementation.
use super::{
    editor_commands::{eval, send_value, with_rich_commands},
    *,
};
use crate::{
    EditingCommandType as Command, EditorCommandEngine, EditorCommandError as Error,
    EditorCommandSource as Source, FragmentCommandContext, IFragmentCommandEngine,
};

#[derive(Default)]
struct Fragments(RefCell<Vec<(Command, Source, String)>>);
struct Replacement(Rc<Fragments>);
impl IFragmentCommandEngine for Replacement {
    fn Execute(&self, ctx: &FragmentCommandContext<'_>, value: &str) -> Result<bool, Error> {
        self.0
             .0
            .borrow_mut()
            .push((ctx.command, ctx.source, value.into()));
        Ok(ctx.command != Command::InsertImage)
    }
}

#[test]
fn fragment_child_receives_converted_values_and_can_decline_without_native_insertion() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Fragments::default());
        let commands = EditorCommandEngine::new(
            Box::new(crate::ClipboardCommandEngine),
            Box::new(crate::StyleCommandEngine),
            Box::new(crate::ListCommandEngine),
            Box::new(crate::FormatCommandEngine),
            Box::new(Replacement(trace.clone())),
            Box::new(crate::MoveCommandEngine),
            Box::new(crate::SelectionCommandEngine),
            Box::new(crate::DeleteCommandEngine),
        );
        with_rich_commands(commands, |page| {
            eval(page, "window.before = field.innerHTML;
                check(document.queryCommandValue('formatBlock') === 'p', 'native format');
                check(document.execCommand('insertHTML', false, {toString(){return '<b>A</b>'}}), 'html');
                check(!document.execCommand('insertImage', false, 'image.png'), 'image declined');");
            send_value(page, "InsertHorizontalRule", "rule");
            eval(page, "check(field.innerHTML === before, 'no fallback');");
            assert_eq!(
                trace.0.take(),
                [
                    (Command::InsertHTML, Source::kDom, "<b>A</b>".into()),
                    (Command::InsertImage, Source::kDom, "image.png".into()),
                    (
                        Command::InsertHorizontalRule,
                        Source::kMenuOrKeyBinding,
                        "rule".into()
                    ),
                ]
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn rich_html_is_inserted_and_undone_in_one_step() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.before = field.innerHTML;
                check(document.execCommand('insertHTML', false, '<b>rich</b>'), 'insert');
                check(field.querySelector('b').textContent === 'rich', 'parsed');
                check(document.execCommand('undo') && field.innerHTML === before, 'undo');",
            );
        });
    });
}

#[test]
fn input_inserts_fragment_text_without_markup() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.control = document.createElement('input');
                document.body.appendChild(control);
                control.focus();
                check(document.execCommand('insertHTML', false, '<b>plain</b>'), 'insert');
                check(control.value === 'plain', 'input ' + control.value);",
            );
        });
    });
}
