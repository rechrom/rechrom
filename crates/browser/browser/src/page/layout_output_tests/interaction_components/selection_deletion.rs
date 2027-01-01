//! Replace only structural range deletion. The outer command still owns undo
//! and event delivery even when it invokes another command to move a paragraph.
use super::{
    editor_commands::{eval, with_command_page},
    Page,
};
use crate::{
    ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionEngine,
    SelectionDeletionOptions, SelectionDeletionResult,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<SelectionDeletionOptions>>,
}
struct Delete {
    trace: Rc<Trace>,
    preserve: bool,
}
impl ISelectionDeletionEngine for Delete {
    fn Delete(&self, context: SelectionDeletionContext<'_>) -> SelectionDeletionResult {
        self.trace.calls.borrow_mut().push(context.options);
        if self.preserve {
            return Ok(context.start);
        }
        SelectionDeletionEngine.Delete(context)
    }
}

fn with_deletion(preserve: bool, test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let editor = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        Box::new(crate::DragEditEngine),
        Box::new(crate::ControlInsertionEngine),
        Box::new(crate::SelectionReplacementEngine::default()),
        Box::new(Delete {
            trace: trace.clone(),
            preserve,
        }),
        Box::new(crate::ApplyStyleEngine),
        Box::new(crate::MarkupExportEngine),
        Box::new(crate::MarkupImportEngine),
        Box::new(crate::ParagraphMoveEngine),
        Box::new(crate::WhitespaceRebalanceEngine),
        Box::new(crate::ParagraphBreakEngine),
        Box::new(crate::TypingEngine::default()),
        Box::new(crate::CaretEngine::default()),
        Box::new(crate::TextInputInfoEngine),
    );
    with_command_page(
        editor,
        None,
        "<!doctype html><body><div id='edit' contenteditable='true'>hello</div></body>",
        |page| {
            eval(
                page,
                "window.field=document.getElementById('edit');field.focus();
            getSelection().setBaseAndExtent(field.firstChild,1,field.firstChild,4)",
            );
            test(page, &trace);
        },
    );
}

#[test]
fn typing_respects_the_injected_caret_without_a_second_deletion() {
    crate::test_thread::run(|| {
        with_deletion(true, |page, trace| {
            eval(page, "document.execCommand('insertText',false,'X')");
            assert_eq!(trace.calls.take(), [SelectionDeletionOptions::default()]);
            eval(page,"if(field.textContent!=='hXello')throw Error(field.innerHTML);
                if(!document.execCommand('undo')||field.innerHTML!=='hello')throw Error(field.innerHTML)");
        })
    });
}

#[test]
fn fragment_replacement_shares_one_undo_group_with_deletion() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "document.execCommand('insertHTML',false,'<b>rich</b>')",
            );
            assert_eq!(trace.calls.take().len(), 1);
            eval(page,"if(field.textContent!=='hricho'||!field.querySelector('b'))throw Error(field.innerHTML);
                if(!document.execCommand('undo')||field.innerHTML!=='hello')throw Error(field.innerHTML)");
        })
    });
}

#[test]
fn moving_a_paragraph_reuses_the_installed_engine_and_outer_undo_group() {
    crate::test_thread::run(|| {
        with_deletion(false, |page, trace| {
            eval(
                page,
                "field.innerHTML='<ul><li>hello</li></ul><p>world</p>';
                getSelection().collapse(field.firstChild.firstChild.firstChild,1);
                window.before=field.innerHTML;window.seen=[];
                field.addEventListener('input',e=>seen.push(e.inputType));
                document.execCommand('outdent')",
            );
            assert_eq!(trace.calls.take(), [SelectionDeletionOptions::default()]);
            eval(page,"if(field.querySelector('li')||seen.join(',')!=='formatOutdent')throw Error(field.innerHTML+' '+seen);
                if(!document.execCommand('undo')||field.innerHTML!==before)throw Error(field.innerHTML)");
        })
    });
}
