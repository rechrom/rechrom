//! Exercise deletion through both the Document and widget command owners.
use super::{
    editor_commands::{eval, send, with_rich_commands},
    *,
};
use crate::{
    DeleteCommandContext, EditingCommandType as Command, EditorCommandEngine, EditorCommandError,
    EditorCommandSource as Source, IDeleteCommandEngine,
};
use interaction::embedder::editing::{KillRingPlatform, RequiredKillRingPlatform as RingError};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<(Command, Source)>>,
}
struct Deletes(Rc<Trace>);
impl IDeleteCommandEngine for Deletes {
    fn Execute(&self, ctx: &DeleteCommandContext<'_>) -> Result<bool, EditorCommandError> {
        assert!(ctx.FrameSelection().IsAvailable());
        self.0.calls.borrow_mut().push((ctx.command, ctx.source));
        Ok(ctx.source != Source::kDom)
    }
}

#[test]
fn deletion_injection_respects_source_range_cancellation_and_refusal() {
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
            Box::new(Deletes(trace.clone())),
            Box::new(crate::TypingCommandEngine),
            Box::new(crate::HistoryCommandEngine::default()),
        );
        with_rich_commands(commands, |page| {
            eval(
                page,
                "check(!document.execCommand('delete'),'refused');
                check(!document.execCommand('forwardDelete'),'refused forward');
                window.seen = [];
                field.addEventListener('beforeinput', e => {
                    seen.push(e.inputType);
                    if (e.inputType === 'deleteWordBackward') e.preventDefault();
                });",
            );
            send(page, "Delete");
            send(page, "DeleteWordBackward");
            send(page, "DeleteForward");
            send(page, "Yank");
            send(page, "MoveForward");
            eval(page,"check(seen.join(',') === 'deleteWordBackward,deleteContentForward','events '+seen);
                check(field.firstChild.textContent === 'hello','no fallback');
                check(window.getSelection().focusOffset === 2,'native movement');");
            assert_eq!(
                trace.calls.take(),
                [
                    (Command::Delete, Source::kDom),
                    (Command::ForwardDelete, Source::kDom),
                    (Command::DeleteForward, Source::kMenuOrKeyBinding),
                    (Command::Yank, Source::kMenuOrKeyBinding),
                ]
            );
        });
    });
}

#[test]
fn dom_delete_edits_at_caret_without_a_platform_ring_and_supports_undo() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.beforeCount = 0;
                field.addEventListener('beforeinput', e => { beforeCount++; });
                check(document.queryCommandEnabled('delete'),'enabled');
                check(document.execCommand('delete'),'delete');
                check(field.firstChild.textContent === 'ello','backward');
                check(document.execCommand('undo'),'undo');
                check(field.firstChild.textContent === 'hello','restore');
                window.getSelection().collapse(field.firstChild.firstChild,1);
                check(document.execCommand('forwardDelete'),'forward');
                check(field.firstChild.textContent === 'hllo','forward result');
                check(beforeCount === 0,'DOM beforeinput');",
            );
        });
    });
}

#[test]
fn binding_deletes_at_the_live_caret_after_beforeinput() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.seen = [];
                field.addEventListener('beforeinput', e => {
                    seen.push(e.inputType);
                    window.getSelection().collapse(field.lastChild.firstChild, 2);
                });",
            );
            send(page, "DeleteBackward");
            eval(
                page,
                "check(seen.join(',') === 'deleteContentBackward','single event');
                check(field.firstChild.textContent === 'hello','old caret');
                check(field.lastChild.textContent === 'wrld','new caret');",
            );
        });
    });
}

#[derive(Default)]
pub(super) struct Ring {
    reads: Cell<usize>,
    commits: Cell<usize>,
    pub(super) appended: RefCell<Vec<String>>,
}
impl KillRingPlatform for Ring {
    fn Append(&self, text: &foundation::String) -> Result<(), RingError> {
        self.appended.borrow_mut().push(text.Utf8());
        Ok(())
    }
    fn Prepend(&self, _: &foundation::String) -> Result<(), RingError> {
        unreachable!()
    }
    fn Yank(&self) -> Result<foundation::String, RingError> {
        let index = self.reads.get();
        self.reads.set(index + 1);
        // NativeKillRing returns UTF-16. The char* constructor is Latin-1.
        let text = ["cancel", "X", "before", "新"][index];
        Ok(foundation::String::from_utf16(
            &text.encode_utf16().collect::<Vec<_>>(),
        ))
    }
    fn StartNewSequence(&self) -> Result<(), RingError> {
        Ok(())
    }
    fn SetToYankedState(&self) -> Result<(), RingError> {
        self.commits.set(self.commits.get() + 1);
        Ok(())
    }
}

#[test]
fn yank_cancellation_and_second_read_are_visible_through_the_host_ring() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            let ring = Rc::new(Ring::default());
            page.SetKillRing(ring.clone());
            eval(
                page,
                "window.seen = [];
                field.addEventListener('beforeinput', e => {
                    seen.push(e.inputType+':'+e.data);
                    if (e.data === 'cancel') e.preventDefault();
                });",
            );
            send(page, "YankAndSelect");
            assert_eq!((ring.reads.get(), ring.commits.get()), (1, 0));
            send(page, "Yank");
            assert_eq!((ring.reads.get(), ring.commits.get()), (2, 1));
            send(page, "YankAndSelect");
            assert_eq!((ring.reads.get(), ring.commits.get()), (4, 2));
            eval(page,"check(seen.join(',') === 'insertFromYank:cancel,insertFromYank:X,insertFromYank:before','events '+seen);
                check(field.firstChild.textContent === 'hX新ello','ring text');
                check(window.getSelection().toString() === '新','selected');");
        });
    });
}

#[test]
fn menu_delete_requires_a_range_and_only_menu_deletion_appends_to_ring() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            let ring = Rc::new(Ring::default());
            page.SetKillRing(ring.clone());
            send(page, "Delete");
            eval(
                page,
                "check(field.firstChild.textContent === 'hello','menu caret');
                window.selectPart = () => {
                    const node = field.firstChild.firstChild;
                    window.getSelection().setBaseAndExtent(node,1,node,3);
                };
                selectPart();
                check(document.execCommand('delete'),'DOM range');
                check(field.firstChild.textContent === 'hlo','DOM result');
                check(document.execCommand('undo'),'undo');
                selectPart();",
            );
            assert!(ring.appended.borrow().is_empty());
            send(page, "Delete");
            assert_eq!(ring.appended.take(), ["el"]);
            eval(
                page,
                "check(field.firstChild.textContent === 'hlo','menu range');",
            );
        });
    });
}

#[test]
fn word_delete_uses_the_existing_range_and_reports_content_direction() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            let ring = Rc::new(Ring::default());
            page.SetKillRing(ring.clone());
            eval(
                page,
                "window.seen = [];
                const text = field.firstChild.firstChild;
                window.getSelection().setBaseAndExtent(text,1,text,3);
                field.addEventListener('beforeinput', e => seen.push(e.inputType));",
            );
            send(page, "DeleteWordForward");
            assert_eq!(ring.appended.take(), ["el"]);
            eval(
                page,
                "check(field.firstChild.textContent === 'hlo','existing range');
                check(seen.join(',') === 'deleteContentForward','direction '+seen);",
            );
        });
    });
}
