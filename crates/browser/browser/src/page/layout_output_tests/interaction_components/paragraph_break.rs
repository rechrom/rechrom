//! Structural editing borrows one installed engine across typing, paste and deletion.
use super::{
    editor_commands::{eval, send, with_command_page},
    Page,
};
use crate::{
    IParagraphBreakEngine, ParagraphBreak, ParagraphBreakEngine, ParagraphBreakPosition,
    ParagraphBreakResult, ParagraphExit, StructuralCommand,
};
use std::{cell::RefCell, rc::Rc};

type Trace = RefCell<Vec<&'static str>>;
struct Breaks {
    trace: Rc<Trace>,
    soft_return: bool,
}
impl IParagraphBreakEngine for Breaks {
    fn Insert(
        &self,
        command: &StructuralCommand,
        request: ParagraphBreak<'_>,
    ) -> ParagraphBreakResult {
        self.trace.borrow_mut().push(match &request {
            ParagraphBreak::Line(..) => "line",
            ParagraphBreak::Paragraph(..) => "paragraph",
            ParagraphBreak::BeforePaste(_) => "before paste",
            ParagraphBreak::AfterPaste { .. } => "after paste",
            ParagraphBreak::SplitQuote(_) => "split quote",
        });
        let request = match request {
            ParagraphBreak::Paragraph(a, b) if self.soft_return => ParagraphBreak::Line(a, b),
            request => request,
        };
        ParagraphBreakEngine.Insert(command, request)
    }

    fn InsertInQuote(
        &self,
        command: &StructuralCommand,
        anchor: ParagraphBreakPosition,
        focus: ParagraphBreakPosition,
    ) -> ParagraphBreakResult<Option<ParagraphBreakPosition>> {
        self.trace.borrow_mut().push("quoted");
        ParagraphBreakEngine.InsertInQuote(command, anchor, focus)
    }

    fn ExitEmpty(
        &self,
        command: &StructuralCommand,
        caret: &ParagraphBreakPosition,
        kind: ParagraphExit,
    ) -> ParagraphBreakResult<bool> {
        self.trace.borrow_mut().push(match kind {
            ParagraphExit::ListItem => "list",
            ParagraphExit::MailQuote => "mail",
        });
        ParagraphBreakEngine.ExitEmpty(command, caret, kind)
    }
}

fn with_breaks(soft_return: bool, test: impl FnOnce(&mut Page, &Trace)) {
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
        Box::new(Breaks {
            trace: trace.clone(),
            soft_return,
        }),
        Box::new(crate::TypingEngine::default()),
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
fn replacing_paragraph_with_line_break_deletes_the_range_once_and_undoes_together() {
    crate::test_thread::run(|| {
        with_breaks(true, |page, trace| {
            eval(
                page,
                "sel.extend(field.firstChild.firstChild,4);
                check(document.execCommand('insertParagraph'),'return');
                check(field.innerHTML==='<p>he<br>o</p>','soft return');restore()",
            );
            assert_eq!(trace.take(), ["paragraph"]);
        });
    });
}

#[test]
fn explicit_line_break_and_quoted_return_share_the_installed_engine() {
    crate::test_thread::run(|| {
        with_breaks(false, |page, trace| {
            eval(
                page,
                "check(document.execCommand('insertLineBreak'),'line');restore();
                sel.collapse(field.firstChild.firstChild,2);
                check(document.execCommand('insertNewlineInQuotedContent'),'outside quote');
                check(field.innerHTML===before,'unchanged')",
            );
            assert_eq!(trace.take(), ["line", "quoted"]);
        });
    });
}

#[test]
fn inserting_a_block_in_the_middle_of_a_paragraph_uses_the_paste_caret() {
    crate::test_thread::run(|| {
        with_breaks(false, |page, trace| {
            eval(
                page,
                "check(document.execCommand('insertHTML',false,'<p>X</p>'),'paste')",
            );
            assert_eq!(trace.take(), ["before paste"]);
            eval(
                page,
                "check(field.textContent==='heXllo','content');restore()",
            );
        });
    });
}

#[test]
fn backspace_attempts_mail_and_list_exit_in_order() {
    crate::test_thread::run(|| {
        with_breaks(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<ul><li><br></li></ul>';before=field.innerHTML;
                sel.collapse(field.querySelector('li'),0)",
            );
            send(page, "DeleteBackward");
            assert_eq!(trace.take(), ["mail", "list"]);
            eval(
                page,
                "check(!field.querySelector('ul'),'exit list');restore()",
            );
        });
    });
}

#[test]
fn quoted_return_in_a_table_dispatches_an_ordinary_paragraph() {
    crate::test_thread::run(|| {
        with_breaks(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<table><tbody><tr><td>hello</td></tr></tbody></table>';
                before=field.innerHTML;sel.collapse(field.querySelector('td').firstChild,2);
                check(document.execCommand('insertNewlineInQuotedContent'),'return')",
            );
            assert_eq!(trace.take(), ["paragraph"]);
            eval(
                page,
                "check(field.querySelector('td br'),'inside cell');restore()",
            );
        });
    });
}

#[test]
fn insertion_in_mail_quote_splits_at_the_existing_caret() {
    crate::test_thread::run(|| {
        with_breaks(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<blockquote type=cite><p>hello</p></blockquote>';
                before=field.innerHTML;sel.collapse(field.querySelector('p').firstChild,2);
                check(document.execCommand('insertHTML',false,'<b>X</b>'),'paste')",
            );
            assert_eq!(trace.take(), ["split quote"]);
            eval(
                page,
                "check(field.textContent==='heXllo','content');restore()",
            );
        });
    });
}
