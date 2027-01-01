//! One list child handles both DOM and widget edits. CSS and block format
//! remain independent, even when the replacement declines a command.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    *,
};
use crate::{
    ClipboardCommandEngine, EditingCommandType as Command, EditingTriState as State,
    EditorCommandEngine, EditorCommandError as Error, EditorCommandSource as Source,
    IListCommandEngine, ListCommandContext, StyleCommandEngine,
};

#[derive(Default)]
struct Trace {
    states: RefCell<Vec<Command>>,
    edits: RefCell<Vec<(Command, Source)>>,
}
struct Lists(Rc<Trace>);
impl IListCommandEngine for Lists {
    fn State(&self, ctx: &ListCommandContext<'_>) -> Result<State, Error> {
        self.0.states.borrow_mut().push(ctx.command);
        Ok(State::kTrue)
    }
    fn Execute(&self, ctx: &ListCommandContext<'_>) -> Result<bool, Error> {
        self.0.edits.borrow_mut().push((ctx.command, ctx.source));
        Ok(ctx.command != Command::Outdent)
    }
}

#[test]
fn list_state_value_and_edits_share_one_injected_child() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        let commands = EditorCommandEngine::new(
            Box::new(ClipboardCommandEngine),
            Box::new(StyleCommandEngine),
            Box::new(crate::BlockFormattingEngine),
            Box::new(Lists(trace.clone())),
            Box::new(crate::FormatCommandEngine),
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
                check(document.queryCommandState('insertOrderedList'), 'state');
                check(document.queryCommandValue('insertUnorderedList') === 'true', 'value');
                check(!document.queryCommandState('bold'), 'bold');
                check(document.queryCommandValue('formatBlock') === 'p', 'block');
                check(document.execCommand('insertUnorderedList'), 'insert');
                check(!document.execCommand('outdent'), 'decline');
                window.seen = [];
                field.addEventListener('beforeinput', e => {
                    seen.push(e.inputType);
                    if (e.inputType === 'formatIndent') e.preventDefault();
                });",
            );
            send(page, "InsertOrderedList");
            send(page, "Indent");
            send(page, "Outdent");
            eval(page, "check(seen.join(',') === 'insertOrderedList,formatIndent,formatOutdent', 'beforeinput '+JSON.stringify(seen));
                check(!field.querySelector('ol, ul, blockquote'), 'no native fallback');");
            assert_eq!(
                trace.states.take(),
                [Command::InsertOrderedList, Command::InsertUnorderedList]
            );
            assert_eq!(
                trace.edits.take(),
                [
                    (Command::InsertUnorderedList, Source::kDom),
                    (Command::Outdent, Source::kDom),
                    (Command::InsertOrderedList, Source::kMenuOrKeyBinding),
                    (Command::Outdent, Source::kMenuOrKeyBinding)
                ]
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn list_insertion_updates_live_state_and_undo_restores_the_paragraph() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.before = field.innerHTML;
                window.seen = [];
                field.addEventListener('input', e => seen.push(e.inputType));
                check(document.execCommand('insertOrderedList'), 'insert');
                check(field.querySelector('ol li').textContent === 'hello', 'item');
                check(document.queryCommandState('insertOrderedList'), 'ordered');
                check(!document.queryCommandState('insertUnorderedList'), 'unordered');
                check(seen.join(',') === 'insertOrderedList', 'input '+JSON.stringify(seen));
                check(document.execCommand('undo'), 'undo');
                check(field.innerHTML === before, 'restored');",
            );
        });
    });
}

#[test]
fn nested_opposite_list_disables_range_state_but_not_caret_state() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "field.innerHTML = '<ol><li>one<ul><li>sub</li></ul></li><li>two</li></ol>';
                window.sel = window.getSelection();
                sel.collapse(field.firstChild.firstChild.firstChild, 1);
                check(document.queryCommandState('insertOrderedList'), 'caret');
                sel.extend(field.firstChild.lastChild.firstChild, 1);
                check(!document.queryCommandState('insertOrderedList'), 'mixed range');",
            );
        });
    });
}

#[test]
fn indent_and_outdent_use_the_frame_undo_stack() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.before = field.innerHTML;
                check(document.execCommand('indent'), 'indent');
                check(field.querySelector('blockquote').textContent === 'hello', 'quote');
                check(field.querySelector('blockquote').getAttribute('style').includes('40px'), 'margin');
                window.indented = field.innerHTML;
                check(document.execCommand('outdent'), 'outdent');
                check(!field.querySelector('blockquote'), 'removed quote');
                check(document.execCommand('undo') && field.innerHTML === indented, 'undo outdent');
                check(document.execCommand('undo') && field.innerHTML === before, 'undo indent');",
            );
        });
    });
}

#[test]
fn outdenting_a_list_item_commits_one_edit() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "field.innerHTML = '<ul><li>hello</li></ul><p>world</p>';
                window.getSelection().collapse(field.firstChild.firstChild.firstChild, 1);
                window.before = field.innerHTML;
                window.seen = [];
                field.addEventListener('input', e => seen.push(e.inputType));
                check(document.execCommand('outdent'), 'list outdent');
                check(!field.querySelector('li') && field.textContent === 'helloworld', 'unlisted');
                check(seen.join(',') === 'formatOutdent', 'single input '+JSON.stringify(seen));
                check(document.execCommand('undo') && field.innerHTML === before, 'restore list');",
            );
        });
    });
}
