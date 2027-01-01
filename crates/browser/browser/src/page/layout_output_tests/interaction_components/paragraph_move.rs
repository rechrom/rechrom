//! The paragraph move child runs inside the caller's composite edit.
use super::{
    editor_commands::{eval, with_command_page},
    Page,
};
use crate::{
    IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
    ParagraphMoveEngine, ParagraphMoveResult, ParagraphTransferContext,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<&'static str>>,
}
struct Moves {
    trace: Rc<Trace>,
    keep_blocks: bool,
}
impl IParagraphMoveEngine for Moves {
    fn MoveNodes(&self, context: ParagraphMoveContext<'_>) -> ParagraphMoveResult<MovedParagraph> {
        self.trace.calls.borrow_mut().push("nodes");
        if self.keep_blocks {
            return Ok(MovedParagraph {
                start: context.destination.clone(),
                end: context.destination.clone(),
            });
        }
        ParagraphMoveEngine.MoveNodes(context)
    }
    fn MoveWithClones(&self, context: ParagraphCloneContext<'_>) -> ParagraphMoveResult {
        self.trace.calls.borrow_mut().push("clones");
        ParagraphMoveEngine.MoveWithClones(context)
    }
    fn MoveWithFragment(
        &self,
        context: ParagraphTransferContext<'_, '_, '_>,
    ) -> ParagraphMoveResult {
        self.trace.calls.borrow_mut().push("fragment");
        assert!(context.preserve_style);
        ParagraphMoveEngine.MoveWithFragment(context)
    }
}

fn with_moves(keep_blocks: bool, test: impl FnOnce(&mut Page, &Trace)) {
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
        Box::new(Moves {
            trace: trace.clone(),
            keep_blocks,
        }),
        Box::new(crate::WhitespaceRebalanceEngine),
        Box::new(crate::ParagraphBreakEngine),
        Box::new(crate::TypingEngine::default()),
        Box::new(crate::CaretEngine::default()),
        Box::new(crate::TextInputInfoEngine),
    );
    with_command_page(editor,None,
        "<!doctype html><body><div id='edit' contenteditable='true'><p>hello</p><p>world</p></div></body>",
        |page|{
            eval(page,"window.field=document.getElementById('edit');field.focus();
                window.sel=getSelection();window.before=field.innerHTML;
                window.check=(ok,why)=>{if(!ok)throw Error(why+' '+field.innerHTML)};
                window.restore=()=>check(document.execCommand('undo')&&field.innerHTML===before,'undo');
                sel.collapse(field.firstChild.firstChild,1)");
            test(page,&trace);
        });
}

fn delete_across_paragraphs(page: &mut Page) {
    eval(
        page,
        "window.second=field.lastChild;
        sel.setBaseAndExtent(field.firstChild.firstChild,3,second.firstChild,2);
        check(document.execCommand('delete'),'delete')",
    );
}

#[test]
fn deleting_across_blocks_moves_nodes_in_the_same_undo_group() {
    crate::test_thread::run(|| {
        with_moves(false, |page, trace| {
            delete_across_paragraphs(page);
            assert_eq!(trace.calls.take(), ["nodes"]);
            eval(
                page,
                "check(field.textContent==='helrld'&&field.children.length===1,'merged');
            restore();check(field.lastChild===second,'restored owner')",
            );
        })
    });
}

#[test]
fn the_supplied_mover_can_keep_the_source_block_without_fallback() {
    crate::test_thread::run(|| {
        with_moves(true, |page, trace| {
            delete_across_paragraphs(page);
            assert_eq!(trace.calls.take(), ["nodes"]);
            eval(
                page,
                "check(field.lastChild===second&&field.textContent==='helrld','separate');
            restore()",
            );
        })
    });
}

#[test]
fn block_format_clones_the_selected_paragraph_and_restores_the_original_on_undo() {
    crate::test_thread::run(|| {
        with_moves(false, |page, trace| {
            eval(
                page,
                "window.original=field.firstChild.firstChild;
            check(document.execCommand('formatBlock',false,'<H2>'),'format')",
            );
            assert_eq!(trace.calls.take(), ["clones"]);
            eval(page,"check(field.firstChild.tagName==='H2'&&field.firstChild.textContent==='hello','heading');
            check(field.firstChild.firstChild!==original,'clone');
            restore();check(field.firstChild.firstChild===original,'restored text')");
        })
    });
}

#[test]
fn list_outdent_transfers_a_fragment_and_publishes_one_input_event() {
    crate::test_thread::run(|| {
        with_moves(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<ul><li>hello</li></ul><p>world</p>';
            sel.collapse(field.firstChild.firstChild.firstChild,1);
            before=field.innerHTML;window.seen=[];
            field.addEventListener('input',e=>seen.push(e.inputType));
            check(document.execCommand('outdent'),'outdent')",
            );
            assert_eq!(trace.calls.take(), ["fragment"]);
            eval(page,"check(!field.querySelector('li')&&seen.join(',')==='formatOutdent','events '+seen);
            restore()");
        })
    });
}
