//! Exercise the replay seam through both DOM and menu commands.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    Page,
};
use crate::{
    EditorCommandEngine, HistoryCommandEngine, HistoryDirection,
    HistoryDirection::{Redo, Undo},
    HistoryReplayContext, HistoryReplayEngine, IHistoryReplayEngine,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<HistoryDirection>>,
    decline: Cell<bool>,
}
struct Replay(Rc<Trace>);
impl IHistoryReplayEngine for Replay {
    fn Replay(&self, ctx: &HistoryReplayContext<'_>) -> bool {
        self.0.calls.borrow_mut().push(ctx.direction);
        if self.0.decline.replace(false) {
            return false;
        }
        HistoryReplayEngine.Replay(ctx)
    }
}

fn with_replay(test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let commands = EditorCommandEngine::new(
        Box::new(crate::ClipboardCommandEngine),
        Box::new(crate::StyleCommandEngine),
        Box::new(crate::BlockFormattingEngine),
        Box::new(crate::ListCommandEngine),
        Box::new(crate::FormatCommandEngine),
        Box::new(crate::FragmentCommandEngine),
        Box::new(crate::MoveCommandEngine),
        Box::new(crate::SelectionCommandEngine),
        Box::new(crate::DeleteCommandEngine),
        Box::new(crate::TypingCommandEngine),
        Box::new(HistoryCommandEngine::new(Box::new(Replay(trace.clone())))),
    );
    with_rich_commands(commands, |page| test(page, &trace));
}

#[test]
fn declining_replay_keeps_the_pending_step_and_does_not_fall_back() {
    crate::test_thread::run(|| {
        with_replay(|page, trace| {
            trace.decline.set(true);
            eval(
                page,
                "window.before = field.innerHTML;
                check(document.execCommand('insertText',false,'甲'),'insert');
                window.after = field.innerHTML;
                check(after !== before, 'edited');
                check(!document.execCommand('undo'),'decline');
                check(field.innerHTML === after && document.queryCommandEnabled('undo') &&
                    !document.queryCommandEnabled('redo'),'untouched');
                check(document.execCommand('undo') && field.innerHTML === before,'undo');
                check(document.execCommand('redo') && field.innerHTML === after,'redo');",
            );
            assert_eq!(trace.calls.take(), [Undo, Undo, Redo]);
        });
    });
}

#[test]
fn canceled_beforeinput_never_enters_replay_and_compound_typing_round_trips() {
    crate::test_thread::run(|| {
        with_replay(|page, trace| {
            eval(
                page,
                r"window.before = field.innerHTML;
                check(document.execCommand('insertText',false,'甲\n乙'),'insert');
                window.after = field.innerHTML;
                check(after !== before, 'edited');
                window.events = [];
                field.addEventListener('input', e => events.push(e.inputType));
                field.addEventListener('beforeinput', e => e.preventDefault(), {once:true});",
            );
            send(page, "Undo");
            assert!(trace.calls.borrow().is_empty());
            eval(
                page,
                "check(field.innerHTML === after && !events.length,'canceled');",
            );
            send(page, "Undo");
            eval(
                page,
                "check(field.innerHTML === before, 'undo');
                check(window.getSelection().anchorOffset === 1, 'restore caret');",
            );
            send(page, "Redo");
            eval(
                page,
                "check(field.innerHTML === after, 'redo');
                check(events.join(',') === 'historyUndo,historyRedo','events '+events);",
            );
            assert_eq!(trace.calls.take(), [Undo, Redo]);
        });
    });
}

#[test]
fn registering_the_first_redo_keeps_the_second_redo_available() {
    crate::test_thread::run(|| {
        with_replay(|page, trace| {
            eval(
                page,
                "window.before = field.innerHTML;
                check(document.execCommand('insertHTML',false,'<b>x</b>'),'insert one');
                window.middle = field.innerHTML;
                check(document.execCommand('insertHTML',false,'<i>y</i>'),'insert two');
                window.after = field.innerHTML;
                check(middle !== before && after !== middle,'edited twice');
                check(document.execCommand('undo') && field.innerHTML === middle,'undo two');
                check(document.execCommand('undo') && field.innerHTML === before,'undo one');
                check(document.execCommand('redo') && field.innerHTML === middle,'redo one');
                check(document.execCommand('redo') && field.innerHTML === after,'redo two');
                check(!document.queryCommandEnabled('redo'),'exhausted');",
            );
            assert_eq!(trace.calls.take(), [Undo, Undo, Redo, Redo]);
        });
    });
}
