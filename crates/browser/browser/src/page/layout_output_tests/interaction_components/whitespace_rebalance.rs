//! Editing commands must share the installed whitespace engine and undo owner.
use super::{
    editor_commands::{eval, with_command_page},
    Page,
};
use crate::{
    IWhitespaceRebalanceEngine, StructuralCommand, WhitespaceEdit, WhitespaceRebalanceEngine,
    WhitespaceRebalanceMode, WhitespaceRebalanceResult,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Insert(WhitespaceRebalanceMode, String),
    Boundary,
    Split,
    Delete,
}
type Trace = RefCell<Vec<Call>>;
struct Whitespace {
    trace: Rc<Trace>,
    keep_spaces: bool,
}

impl IWhitespaceRebalanceEngine for Whitespace {
    fn Rebalance(
        &self,
        command: &StructuralCommand,
        edit: WhitespaceEdit<'_>,
    ) -> WhitespaceRebalanceResult {
        self.trace.borrow_mut().push(match &edit {
            WhitespaceEdit::Inserted { text, mode, .. } => {
                Call::Insert(*mode, String::from_utf16(text).unwrap())
            }
            WhitespaceEdit::Boundary(_) => Call::Boundary,
            WhitespaceEdit::BeforeSplit(_) => Call::Split,
            WhitespaceEdit::DeleteInsignificantDownstream(_) => Call::Delete,
        });
        if self.keep_spaces && matches!(edit, WhitespaceEdit::Inserted { .. }) {
            return Ok(());
        }
        WhitespaceRebalanceEngine.Rebalance(command, edit)
    }
}

fn with_whitespace(keep_spaces: bool, test: impl FnOnce(&mut Page, &Trace)) {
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
        Box::new(Whitespace {
            trace: trace.clone(),
            keep_spaces,
        }),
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
            eval(page,"window.field=document.getElementById('edit');field.focus();
                window.sel=getSelection();sel.collapse(field.firstChild,5);
                window.check=(ok,why)=>{if(!ok)throw Error(why+' '+field.innerHTML)};
                window.restore=()=>check(document.execCommand('undo')&&field.innerHTML==='hello','undo')");
            test(page, &trace);
        },
    );
}

#[test]
fn typing_uses_the_supplied_boundary_policy_once_and_retains_undo() {
    crate::test_thread::run(|| {
        for keep in [false, true] {
            with_whitespace(keep, |page, trace| {
                eval(
                    page,
                    "check(document.execCommand('insertText',false,' '),'insert')",
                );
                assert_eq!(
                    trace.take(),
                    [Call::Insert(WhitespaceRebalanceMode::Edges, " ".into())]
                );
                if keep {
                    eval(
                        page,
                        "check(field.textContent==='hello ','preserved');restore()",
                    );
                } else {
                    eval(
                        page,
                        r"check(field.textContent==='hello\u00a0','visible');restore()",
                    );
                }
            });
        }
    });
}

#[test]
fn composition_passes_the_whole_utf16_run_and_keeps_the_caret() {
    use interaction::input_events::{CompositionEvent, CompositionEventType, InputEvent};
    crate::test_thread::run(|| {
        with_whitespace(false, |page, trace| {
            page.Dispatch(&InputEvent::Composition(CompositionEvent {
                ime_sequence: 11,
                r#type: CompositionEventType::kUpdate,
                data: "中  🙂".into(),
                selection: Some((5, 5)),
                ..Default::default()
            }))
            .unwrap();
            assert_eq!(
                trace.take(),
                [Call::Insert(WhitespaceRebalanceMode::All, "中  🙂".into())]
            );
            // A contenteditable host exposes its offsets through the DOM selection.
            eval(
                page,
                r"check(field.textContent==='hello中\u00a0 🙂','composition');
                  check(sel.isCollapsed && sel.focusNode===field.firstChild && sel.focusOffset===10,
                        'caret '+sel.focusOffset)",
            );
        })
    });
}

#[test]
fn fragment_split_and_deletion_share_the_outer_edit() {
    crate::test_thread::run(|| {
        with_whitespace(false, |page, trace| {
            eval(
                page,
                "sel.setBaseAndExtent(field.firstChild,1,field.firstChild,4);
            check(document.execCommand('insertHTML',false,'<b>rich</b>'),'replace')",
            );
            let calls = trace.take();
            assert_eq!(
                calls,
                [
                    Call::Delete,
                    Call::Boundary,
                    Call::Split,
                    Call::Boundary,
                    Call::Boundary
                ]
            );
            eval(
                page,
                "check(field.textContent==='hricho','result');restore()",
            );
        })
    });
}

#[test]
fn preserving_white_space_skips_the_rewrite() {
    crate::test_thread::run(|| {
        with_whitespace(false, |page, trace| {
            eval(
                page,
                "field.style.whiteSpace='pre';
            check(document.execCommand('insertText',false,'  '),'insert');
            check(field.textContent==='hello  ','pre');restore()",
            );
            assert_eq!(
                trace.take(),
                [Call::Insert(WhitespaceRebalanceMode::Edges, "  ".into())]
            );
        })
    });
}
