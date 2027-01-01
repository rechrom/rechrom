//! History availability, beforeinput targeting and replay use one owner.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    *,
};
use crate::{
    EditingCommandType as Command, EditorCommandEngine, EditorCommandError,
    EditorCommandSource as Source, HistoryCommandContext, IHistoryCommandEngine,
};

#[derive(Default)]
struct Trace {
    targets: RefCell<Vec<Command>>,
    calls: RefCell<Vec<(Command, Source)>>,
}
struct History(Rc<Trace>);
impl IHistoryCommandEngine for History {
    fn IsEnabled(&self, ctx: &HistoryCommandContext<'_>) -> bool {
        ctx.command == Command::Undo
    }
    fn BeforeInputTarget(&self, ctx: &HistoryCommandContext<'_>) -> Option<u64> {
        self.0.targets.borrow_mut().push(ctx.command);
        None
    }
    fn Execute(&self, ctx: &HistoryCommandContext<'_>) -> Result<bool, EditorCommandError> {
        self.0.calls.borrow_mut().push((ctx.command, ctx.source));
        Ok(false)
    }
}

#[test]
fn custom_history_controls_empty_stack_queries_cancellation_and_refusal() {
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
            Box::new(crate::SelectionCommandEngine),
            Box::new(crate::DeleteCommandEngine),
            Box::new(crate::TypingCommandEngine),
            Box::new(History(trace.clone())),
        );
        with_rich_commands(commands, |page| {
            eval(
                page,
                "check(document.queryCommandEnabled('undo'),'replacement enabled');
                check(!document.queryCommandEnabled('redo'),'disabled');
                check(!document.execCommand('redo'),'disabled execution');
                check(!document.execCommand('undo'),'decline');
                window.seen = [];
                field.addEventListener('beforeinput',e=>{
                    seen.push(e.inputType);
                    if (seen.length === 1) e.preventDefault();
                });",
            );
            send(page, "Redo");
            send(page, "Undo");
            assert_eq!(trace.calls.borrow().len(), 1);
            send(page, "Undo");
            assert_eq!(
                trace.calls.take(),
                [
                    (Command::Undo, Source::kDom),
                    (Command::Undo, Source::kMenuOrKeyBinding),
                ]
            );
            assert_eq!(trace.targets.take(), [Command::Undo, Command::Undo]);
            eval(
                page,
                "check(seen.join(',') === 'historyUndo,historyUndo','events '+seen);
                check(field.firstChild.textContent === 'hello','no edit');",
            );
        });
    });
}

#[test]
fn native_history_replays_the_same_typing_transaction_across_sources() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "check(!document.queryCommandEnabled('undo'),'empty');
                check(document.execCommand('insertText',false,'甲'),'insert');
                check(document.queryCommandEnabled('undo'),'undoable');
                check(field.firstChild.textContent === 'h甲ello','inserted');
                window.seen = [];
                field.addEventListener('beforeinput',e=>seen.push(e.inputType));",
            );
            send(page, "Undo");
            eval(
                page,
                "check(field.firstChild.textContent === 'hello','undone');
                check(document.queryCommandEnabled('redo'),'redoable');",
            );
            send(page, "Redo");
            eval(
                page,
                "check(field.firstChild.textContent === 'h甲ello','redone');
                check(seen.join(',') === 'historyUndo,historyRedo','events '+seen);",
            );
        });
    });
}

#[test]
fn composition_commit_widget_undo_and_dom_redo_share_one_frame_history() {
    use interaction::input_events::{CompositionEvent, CompositionEventType as Kind, InputEvent};
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            for (kind, text) in [
                (Kind::kStart, ""),
                (Kind::kUpdate, "ni"),
                (Kind::kEnd, "你"),
            ] {
                page.Dispatch(&InputEvent::Composition(CompositionEvent {
                    r#type: kind,
                    data: text.into(),
                    ..Default::default()
                }))
                .unwrap();
            }
            eval(
                page,
                "check(field.firstChild.textContent === 'h你ello', 'commit');
                 check(document.queryCommandEnabled('undo'), 'undoable');",
            );
            send(page, "Undo");
            eval(
                page,
                "check(field.firstChild.textContent === 'hello', 'undo');
                 check(document.execCommand('redo'), 'redoable');
                 check(field.firstChild.textContent === 'h你ello', 'redo');",
            );
        });
    });
}
