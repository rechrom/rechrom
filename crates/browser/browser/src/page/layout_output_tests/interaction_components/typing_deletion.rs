//! Exercise the installed deletion engine from the live editor.
use super::{
    editor_commands::{eval, send, with_command_page},
    Page,
};
use crate::{
    DeleteDirection::{self, Backward, Forward},
    ITypingDeletionEngine, TypingDeletionContext, TypingDeletionEngine, TypingDeletionResult,
};
use std::{cell::RefCell, rc::Rc};

type Trace = RefCell<Vec<(DeleteDirection, bool)>>;
struct Deletion {
    trace: Rc<Trace>,
    keep_backward: bool,
}

impl ITypingDeletionEngine for Deletion {
    fn Delete(&self, context: &TypingDeletionContext<'_>) -> TypingDeletionResult {
        let ending = context.EndingSelection();
        let raw = context.RawSelection(&ending);
        self.trace
            .borrow_mut()
            .push((context.direction, raw.anchor != raw.focus));
        if self.keep_backward && context.direction == Backward {
            return Ok(());
        }
        TypingDeletionEngine.Delete(context)
    }
}

fn with_deletion(keep_backward: bool, test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let editor = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        Box::new(crate::DragEditEngine),
        Box::new(crate::ControlInsertionEngine),
        Box::new(crate::SelectionReplacementEngine::default()),
        Box::new(crate::SelectionDeletionEngine),
        Box::new(crate::ApplyStyleEngine),
        Box::new(crate::MarkupExportEngine),
        Box::new(crate::MarkupImportEngine),
        Box::new(crate::ParagraphMoveEngine),
        Box::new(crate::WhitespaceRebalanceEngine),
        Box::new(crate::ParagraphBreakEngine),
        Box::new(crate::TypingEngine::new(
            Box::new(crate::TextInsertionEngine),
            Box::new(Deletion {
                trace: trace.clone(),
                keep_backward,
            }),
        )),
        Box::new(crate::CaretEngine::default()),
        Box::new(crate::TextInputInfoEngine),
    );
    with_command_page(
        editor,
        None,
        "<!doctype html><body><div id='edit' contenteditable='true'><p>hello</p></div></body>",
        |page| {
            eval(page, "window.field=document.getElementById('edit');field.focus();
                window.sel=getSelection();sel.collapse(field.firstChild.firstChild,2);
                window.before=field.innerHTML;
                window.check=(ok,why)=>{if(!ok)throw Error(why+' '+field.innerHTML)};
                window.restore=()=>check(document.execCommand('undo')&&field.innerHTML===before,'undo')");
            test(page, &trace);
        },
    );
}

#[test]
fn injected_deletion_can_keep_the_caret_without_falling_back() {
    crate::test_thread::run(|| {
        with_deletion(true, |page, trace| {
            eval(
                page,
                "window.events=[];field.addEventListener('input',e=>events.push(e.inputType))",
            );
            send(page, "DeleteBackward");
            eval(
                page,
                "check(field.innerHTML===before&&sel.focusOffset===2,'unchanged');
                check(events.length===0,'no input')",
            );
            send(page, "DeleteForward");
            assert_eq!(trace.take(), [(Backward, false), (Forward, false)]);
            eval(
                page,
                "check(field.textContent==='helo','forward');
                check(events.join(',')==='deleteContentForward','events '+events);restore()",
            );
        });
    });
}

#[test]
fn coalesced_backward_deletions_keep_the_original_undo_step() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "sel.collapse(field.firstChild.firstChild,4);
                check(document.execCommand('delete'),'first');
                check(document.execCommand('delete'),'second');
                check(field.textContent==='heo','backward');restore()",
            );
            assert_eq!(trace.take(), [(Backward, false), (Backward, false)]);
        });
    });
}

#[test]
fn deletion_reads_the_live_range_after_beforeinput() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "field.addEventListener('beforeinput',e=>{
                sel.collapse(field.firstChild.firstChild,1);
                sel.extend(field.firstChild.firstChild,4);
            },{once:true})",
            );
            send(page, "DeleteBackward");
            assert_eq!(trace.take(), [(Backward, true)]);
            eval(
                page,
                "check(field.textContent==='ho','live range');restore()",
            );
        });
    });
}

#[test]
fn canceled_beforeinput_does_not_enter_typing_deletion() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "field.addEventListener('beforeinput',e=>e.preventDefault())",
            );
            send(page, "DeleteForward");
            assert!(trace.take().is_empty());
            eval(page, "check(field.innerHTML===before,'canceled')");
        });
    });
}

#[test]
fn character_deletion_stays_inside_table_cells() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<table><tbody><tr><td>ab</td><td>cd</td></tr></tbody></table>';
                before=field.innerHTML;
                sel.collapse(field.querySelector('td').firstChild,2);
                check(document.execCommand('forwardDelete'),'end of cell');
                check(field.innerHTML===before,'forward boundary');
                sel.collapse(field.querySelectorAll('td')[1].firstChild,0);
                check(document.execCommand('delete'),'start of cell');
                check(field.innerHTML===before,'backward boundary')",
            );
            assert_eq!(trace.take(), [(Forward, false), (Backward, false)]);
        });
    });
}

#[test]
fn backward_deletion_consumes_a_complete_surrogate_pair() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "field.firstChild.textContent='甲𐐀乙';before=field.innerHTML;
                sel.collapse(field.firstChild.firstChild,3);
                check(document.execCommand('delete'),'delete character');
                check(field.textContent==='甲乙','UTF-16 boundary');restore()",
            );
            assert_eq!(trace.take(), [(Backward, false)]);
        });
    });
}
