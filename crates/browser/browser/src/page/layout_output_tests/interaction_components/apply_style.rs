//! Replace the structural style child while retaining command policy, the
//! real document, selection, event dispatch and undo stack.
use super::{
    editor_commands::{eval, with_command_page},
    Page,
};
use crate::{
    ApplyStyleContext, ApplyStyleEngine, CaretStyleContext, CaretStyleResult, IApplyStyleEngine,
    StyleApplication, StyleApplicationResult,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<&'static str>>,
}
struct Styles {
    trace: Rc<Trace>,
    keep_range: bool,
}
impl IApplyStyleEngine for Styles {
    fn Apply(&self, context: ApplyStyleContext<'_>) -> StyleApplicationResult {
        let call = match &context.operation {
            StyleApplication::Range(_) => "range",
            StyleApplication::Paragraph(_) => "paragraph",
            StyleApplication::Wrap(_) => "wrap",
            StyleApplication::Unwrap(_) => "unwrap",
            StyleApplication::RemoveFormat(_) => "remove",
        };
        self.trace.calls.borrow_mut().push(call);
        if self.keep_range && matches!(context.operation, StyleApplication::Range(_)) {
            return Ok(());
        }
        ApplyStyleEngine.Apply(context)
    }
    fn ApplyAtCaret(&self, context: CaretStyleContext<'_>) -> CaretStyleResult {
        self.trace.calls.borrow_mut().push("caret");
        ApplyStyleEngine.ApplyAtCaret(context)
    }
}

fn with_styles(keep_range: bool, test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let editing = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        Box::new(crate::DragEditEngine),
        Box::new(crate::ControlInsertionEngine),
        Box::new(crate::SelectionReplacementEngine::default()),
        Box::new(crate::SelectionDeletionEngine),
        Box::new(Styles {
            trace: trace.clone(),
            keep_range,
        }),
        Box::new(crate::MarkupExportEngine),
        Box::new(crate::MarkupImportEngine),
        Box::new(crate::ParagraphMoveEngine),
        Box::new(crate::WhitespaceRebalanceEngine),
        Box::new(crate::ParagraphBreakEngine),
        Box::new(crate::TypingEngine::default()),
        Box::new(crate::CaretEngine::default()),
        Box::new(crate::TextInputInfoEngine),
    );
    with_command_page(editing, None,
        "<!doctype html><body><div id='edit' contenteditable='true'><p>hello</p><p>world</p></div></body>",
        |page|{
            eval(page,"window.field=document.getElementById('edit');field.focus();
                window.sel=getSelection();window.before=field.innerHTML;
                sel.setBaseAndExtent(field.firstChild.firstChild,1,field.firstChild.firstChild,4);
                window.check=(ok,why)=>{if(!ok)throw Error(why+' '+field.innerHTML)}");
            test(page,&trace);
        });
}

#[test]
fn custom_range_policy_leaves_paragraph_edits_and_undo_installed() {
    crate::test_thread::run(|| {
        with_styles(true, |page, trace| {
            eval(
                page,
                "document.execCommand('bold');check(field.innerHTML===before,'preserve');
            check(document.execCommand('justifyCenter'),'center');
            check(document.queryCommandState('justifyCenter'),'center state');
            check(!field.lastChild.getAttribute('style'),'unselected');
            check(document.execCommand('undo')&&field.innerHTML===before,'undo')",
            );
            assert_eq!(trace.calls.take(), ["range", "paragraph"]);
        })
    });
}

#[test]
fn styled_elements_and_format_removal_share_the_same_instance() {
    crate::test_thread::run(|| {
        with_styles(false, |page, trace| {
            eval(
                page,
                "window.seen=[];field.addEventListener('input',e=>seen.push(e.inputType));
            check(document.execCommand('createLink',false,'/example'),'link');
            check(field.querySelector('a').textContent==='ell','wrap');
            check(seen.join(',')==='insertLink','events '+seen);
            sel.selectAllChildren(field.querySelector('a'));
            check(document.execCommand('unlink')&&!field.querySelector('a'),'unwrap');
            field.innerHTML='<p><b>world</b></p>';
            sel.selectAllChildren(field.querySelector('b'));
            check(document.execCommand('removeFormat')&&!field.querySelector('b'),'remove');
            check(field.textContent==='world','text')",
            );
            assert_eq!(trace.calls.take(), ["wrap", "unwrap", "remove"]);
        })
    });
}

#[test]
fn typing_applies_the_pending_style_inside_the_insertion_undo_group() {
    crate::test_thread::run(|| {
        with_styles(false, |page, trace| {
            eval(
                page,
                "sel.collapse(field.firstChild.firstChild,1);
            check(document.execCommand('bold'),'typing style');
            check(document.execCommand('insertText',false,'X'),'insert')",
            );
            assert_eq!(trace.calls.take(), ["range"]);
            eval(
                page,
                "check(field.textContent==='hXelloworld','text');
            check(field.innerHTML.includes('>X<'),'styled');
            check(document.execCommand('undo')&&field.innerHTML===before,'undo')",
            );
        })
    });
}

#[test]
fn splitting_at_the_end_clones_inline_ancestors_without_reapplying_style() {
    crate::test_thread::run(|| {
        with_styles(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<p><b>hello</b></p>';before=field.innerHTML;
            sel.collapse(field.querySelector('b').firstChild,5);
            check(document.execCommand('insertParagraph'),'split')",
            );
            assert!(trace.calls.take().is_empty());
            eval(
                page,
                "check(field.textContent==='hello','text');
            check(field.children.length===2&&field.lastChild.querySelector('b'),'cloned bold');
            check(document.execCommand('undo')&&field.innerHTML===before,'undo')",
            );
        })
    });
}

#[test]
fn exiting_a_styled_empty_list_item_restores_the_caret_inside_the_same_edit() {
    crate::test_thread::run(|| {
        with_styles(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<ul style=\"font-weight: bold\"><li><br></li></ul>';
                before=field.innerHTML;
                sel.collapse(field.querySelector('li'),0);
                check(document.execCommand('insertParagraph'),'paragraph');
                check(!field.querySelector('ul'),'exit list')",
            );
            assert_eq!(trace.calls.take(), ["caret"]);
            eval(
                page,
                "check(document.queryCommandState('bold'),'preserved style');
                check(document.execCommand('undo')&&field.innerHTML===before,'undo')",
            );
        });
    });
}

#[test]
fn paragraph_alignment_restores_both_utf16_offsets_across_a_break() {
    // The new block wrappers change the line separators in Selection.toString().
    // Check the restored DOM endpoints directly, including the surrogate pairs.
    crate::test_thread::run(|| {
        with_styles(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<p>a中😀<br>后😀z</p><p>world</p>';
                window.before=field.innerHTML;
                window.block=field.firstChild;
                sel.setBaseAndExtent(block.lastChild,3,block.firstChild,1);
                window.selected=sel.toString();
                check(selected.includes('中😀') && selected.includes('后😀'),'original range');
                check(document.execCommand('justifyCenter'),'align');
                check(document.queryCommandState('justifyCenter'),'aligned');
                window.restored=sel.getRangeAt(0);
                check(restored.startContainer.textContent==='a中😀' && restored.startOffset===1,
                    'start '+restored.startContainer.textContent+' @'+restored.startOffset);
                check(restored.endContainer.textContent==='后😀z' && restored.endOffset===3,
                    'end '+restored.endContainer.textContent+' @'+restored.endOffset);
                check(field.textContent==='a中😀后😀zworld','content');
                check(!field.lastChild.getAttribute('style'),'other paragraph');
                check(document.execCommand('undo') && field.innerHTML===before,'undo');",
            );
            assert_eq!(trace.calls.take(), ["paragraph"]);
        })
    });
}

#[test]
fn merged_typing_styles_reach_one_range_edit_and_one_undo_step() {
    crate::test_thread::run(|| {
        with_styles(false, |page, trace| {
            eval(
                page,
                "sel.collapse(field.firstChild.firstChild,1);
                 check(document.execCommand('bold'),'bold');
                 check(document.execCommand('italic'),'italic');
                 check(document.queryCommandState('bold'),'retained bold');
                 check(document.queryCommandState('italic'),'merged italic');
                 check(document.execCommand('insertText',false,'中🙂'),'insert');
                 check(field.textContent==='h中🙂elloworld','text');
                 check(document.execCommand('undo')&&field.innerHTML===before,'undo')",
            );
            assert_eq!(trace.calls.take(), ["range"]);
        });
    });
}
