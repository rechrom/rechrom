//! Drive the selected selection command child from script and real widget
//! bindings. The frame retains its selection and mark across input turns.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    *,
};
use crate::{
    EditingCommandType as Command, EditorCommandEngine, EditorCommandError as Error,
    EditorCommandSource as Source, ISelectionCommandEngine, SelectionCommandContext,
};

#[derive(Default)]
struct Trace(RefCell<Vec<(Command, Source)>>);
struct Selections(Rc<Trace>);
impl ISelectionCommandEngine for Selections {
    fn Execute(&self, ctx: &SelectionCommandContext<'_>) -> Result<bool, Error> {
        self.0 .0.borrow_mut().push((ctx.command, ctx.source));
        Ok(ctx.command != Command::SelectAll)
    }
}

#[test]
fn selection_child_can_decline_select_all_and_leave_native_motion_available() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        let commands = EditorCommandEngine::new(
            Box::new(crate::ClipboardCommandEngine),
            Box::new(crate::StyleCommandEngine),
            Box::new(crate::BlockFormattingEngine),
            Box::new(crate::ListCommandEngine),
            Box::new(crate::FormatCommandEngine),
            Box::new(crate::FragmentCommandEngine),
            Box::new(crate::MoveCommandEngine),
            Box::new(Selections(trace.clone())),
            Box::new(crate::DeleteCommandEngine),
            Box::new(crate::TypingCommandEngine),
            Box::new(crate::HistoryCommandEngine::default()),
        );
        with_rich_commands(commands, |page| {
            eval(
                page,
                "check(!document.execCommand('selectAll'),'refusal');
                check(window.getSelection().isCollapsed,'no fallback');",
            );
            send(page, "SelectWord");
            send(page, "SetMark");
            send(page, "Transpose");
            send(page, "MoveForward");
            eval(
                page,
                "check(window.getSelection().focusOffset === 2,'movement');",
            );
            assert_eq!(
                trace.0.take(),
                [
                    (Command::SelectAll, Source::kDom),
                    (Command::SelectWord, Source::kMenuOrKeyBinding),
                    (Command::SetMark, Source::kMenuOrKeyBinding),
                    (Command::Transpose, Source::kMenuOrKeyBinding),
                ]
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
// frame_selection.cc:1049-1118. With only a contenteditable child,
// selecting the document from no selection has no visible DOM range.
// A caret inside the editor selects the editable root instead.
fn expand_word_unselect_and_select_all_use_the_frame_selection() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            send(page, "SelectWord");
            eval(
                page,
                "window.sel = window.getSelection();
                check(sel.toString() === 'hello','word '+sel.toString());
                check(document.execCommand('unselect') && !sel.rangeCount, 'unselect');
                window.targets = [];
                document.addEventListener('selectstart', e => targets.push(e.target));
                check(document.execCommand('selectAll'), 'document select all');
                check(targets[0] === document.body && sel.rangeCount === 0, 'outside editing boundary');
                sel.collapse(field.firstChild.firstChild, 1);
                check(document.execCommand('selectAll'), 'editor select all');
                check(targets[1] === field && sel.rangeCount === 1, 'editable root');
                check(sel.anchorNode === field.firstChild.firstChild && sel.anchorOffset === 0 &&
                      sel.focusNode === field.lastChild.firstChild && sel.focusOffset === 5,
                      'editor range ' + sel.anchorOffset + ' ' + sel.focusOffset);",
            );
        });
    });
}

#[test]
fn successive_swap_commands_exchange_the_live_caret_and_the_retained_mark() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            send(page, "SetMark");
            send(page, "MoveForward");
            send(page, "SwapWithMark");
            eval(
                page,
                "window.sel = window.getSelection();
                check(sel.isCollapsed && sel.focusOffset === 1, 'to mark '+sel.focusOffset);",
            );
            send(page, "SwapWithMark");
            eval(
                page,
                "check(sel.isCollapsed && sel.focusOffset === 2, 'to caret '+sel.focusOffset);",
            );
        });
    });
}

#[test]
fn transpose_rechecks_the_range_after_a_listener_moves_the_caret() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.seen = [];
                field.addEventListener('beforeinput', e => {
                    if (e.inputType !== 'insertTranspose') return;
                    seen.push(e.data);
                    if (seen.length === 1) e.preventDefault();
                    else window.getSelection().collapse(field.lastChild.firstChild, 1);
                });",
            );
            send(page, "Transpose");
            eval(
                page,
                "check(field.textContent === 'helloworld','canceled');",
            );
            send(page, "Transpose");
            eval(
                page,
                "check(seen.join(',') === 'eh,eh', 'beforeinput '+JSON.stringify(seen));
                check(field.textContent === 'helloowrld', 'new range');
                check(document.execCommand('undo') && field.textContent === 'helloworld', 'undo');",
            );
        });
    });
}

#[test]
fn transpose_rejects_more_than_two_utf16_units_before_dispatch() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.seen = [];
                const text = field.firstChild.firstChild;
                text.replaceData(0, 1, '😀');
                window.getSelection().collapse(text, 2);
                field.addEventListener('beforeinput', e => {
                    if (e.inputType === 'insertTranspose') seen.push(e.data);
                });",
            );
            send(page, "Transpose");
            eval(
                page,
                "check(seen.length === 0, 'invalid transpose event');
                check(field.textContent === '😀elloworld', 'intact text');",
            );
        });
    });
}
