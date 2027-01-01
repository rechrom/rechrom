//! Observe one injected formatting child via Document and the widget.
use super::{
    editor_commands::{eval, send_value, with_rich_commands},
    *,
};
use crate::{
    EditingCommandType as Command, EditorCommandEngine, EditorCommandError as Error,
    EditorCommandSource as Source, FormatCommandContext, IFormatCommandEngine,
};

#[derive(Default)]
struct Trace {
    values: RefCell<Vec<Command>>,
    edits: RefCell<Vec<(Command, Source, String)>>,
}
struct Formats(Rc<Trace>);
impl IFormatCommandEngine for Formats {
    fn Value(&self, ctx: &FormatCommandContext<'_>) -> Result<String, Error> {
        self.0.values.borrow_mut().push(ctx.command);
        Ok("section".into())
    }
    fn Execute(&self, ctx: &FormatCommandContext<'_>, value: &str) -> Result<bool, Error> {
        self.0
            .edits
            .borrow_mut()
            .push((ctx.command, ctx.source, value.into()));
        Ok(ctx.command != Command::FormatBlock)
    }
}

#[test]
fn block_value_link_and_widget_use_the_installed_formatter_after_cancellation_checks() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        let commands = EditorCommandEngine::new(
            Box::new(crate::ClipboardCommandEngine),
            Box::new(crate::StyleCommandEngine),
            Box::new(crate::BlockFormattingEngine),
            Box::new(crate::ListCommandEngine),
            Box::new(Formats(trace.clone())),
            Box::new(crate::FragmentCommandEngine),
            Box::new(crate::MoveCommandEngine),
            Box::new(crate::SelectionCommandEngine),
            Box::new(crate::DeleteCommandEngine),
            Box::new(crate::TypingCommandEngine),
            Box::new(crate::HistoryCommandEngine::default()),
        );
        with_rich_commands(commands, |page| {
            eval(
                page,
                "
                check(document.queryCommandValue('formatBlock') === 'section', 'injected block');
                check(!document.queryCommandState('insertOrderedList'), 'other child');
                check(!document.execCommand('formatBlock',false,'h2'), 'declined');
                check(!document.execCommand('createLink',false,''), 'empty');
                check(document.execCommand('createLink',false,'/dom'), 'link');
                window.seen = [];
                field.addEventListener('beforeinput', e => {
                    seen.push(e.inputType);
                    if (seen.length === 1) e.preventDefault();
                });",
            );
            send_value(page, "CreateLink", "/cancel");
            send_value(page, "CreateLink", "/widget");
            eval(page, "check(seen.join(',') === 'insertLink,insertLink', 'beforeinput '+JSON.stringify(seen));
                check(!field.querySelector('h2, a'), 'no default edits');");
            assert_eq!(trace.values.take(), [Command::FormatBlock]);
            assert_eq!(
                trace.edits.take(),
                [
                    (Command::FormatBlock, Source::kDom, "h2".into()),
                    (Command::CreateLink, Source::kDom, "/dom".into()),
                    (
                        Command::CreateLink,
                        Source::kMenuOrKeyBinding,
                        "/widget".into()
                    ),
                ]
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn block_query_tracks_live_tag_and_rejects_unsupported_names_without_an_undo_step() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(page, "window.before = field.innerHTML;
                check(document.queryCommandValue('formatBlock') === 'p','paragraph');
                check(document.execCommand('formatBlock',false,'<H2>'), 'apply');
                check(field.firstChild.tagName === 'H2' && field.lastChild.tagName === 'P','target');
                check(document.queryCommandValue('formatBlock') === 'h2','heading');
                check(!document.execCommand('formatBlock',false,'span'), 'invalid');
                check(document.execCommand('undo') && field.innerHTML === before, 'undo');");
        });
    });
}

#[test]
fn caret_link_reuses_the_url_for_the_anchor_text_and_input_event() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(page, "window.before = field.innerHTML;
                window.url = '/例/😄';
                window.seen = [];
                field.addEventListener('input', e => seen.push([e.inputType, e.data]));
                check(document.execCommand('createLink', false, url), 'link');
                window.link = field.querySelector('a');
                check(link && link.textContent === url && link.getAttribute('href') === url, 'created');
                check(seen.length === 1 && seen[0][0] === 'insertLink' && seen[0][1] === url, 'event ' + JSON.stringify(seen));
                check(document.execCommand('undo') && field.innerHTML === before, 'undo');");
        });
    });
}

#[test]
fn unlink_and_remove_format_keep_the_selected_text() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(page, "field.innerHTML = '<p><a href=/example>hello</a></p>';
                window.sel = window.getSelection();
                sel.selectAllChildren(field.querySelector('a'));
                check(document.execCommand('unlink'), 'unlink');
                check(!field.querySelector('a') && field.textContent === 'hello', 'link removed');
                field.innerHTML = '<p><b>world</b></p>';
                sel.selectAllChildren(field.querySelector('b'));
                check(document.execCommand('removeFormat'), 'remove format');
                check(!field.querySelector('b') && field.textContent === 'world', 'format removed');");
        });
    });
}
