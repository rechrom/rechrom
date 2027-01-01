//! Drive both typing assembly levels through the real page and editor.
use super::{
    editor_commands::{eval, send, with_command_page},
    Page,
};
use crate::{
    ITextInsertionEngine, ITypingEngine, ImeTypingSelection, TextInsertionContext,
    TextInsertionEngine, TextInsertionResult, TypingBreak, TypingContext, TypingDeletionContext,
    TypingDeletionEngine, TypingDeletionResult, TypingEngine, TypingText, WhitespaceRebalanceMode,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Text(String),
    Run(String, WhitespaceRebalanceMode),
    Break(TypingBreak),
    Delete,
}
type Trace = RefCell<Vec<Call>>;

struct Insertion(Rc<Trace>);

impl ITextInsertionEngine for Insertion {
    fn Insert(&self, context: TextInsertionContext<'_>) -> TextInsertionResult {
        self.0.borrow_mut().push(Call::Run(
            String::from_utf16(context.text).unwrap(),
            context.whitespace,
        ));
        // Override one run. All other text keeps the installed DOM algorithm.
        if context.text == [b'x' as u16] {
            return TextInsertionEngine.Insert(TextInsertionContext {
                text: &[0x03a9],
                ..context
            });
        }
        TextInsertionEngine.Insert(context)
    }
}

struct Typing {
    engine: TypingEngine,
    trace: Rc<Trace>,
}

impl ITypingEngine for Typing {
    fn InsertText(
        &self,
        context: &TypingContext<'_>,
        input: TypingText<'_>,
    ) -> Option<ImeTypingSelection> {
        self.trace
            .borrow_mut()
            .push(Call::Text(String::from_utf16(input.text).unwrap()));
        self.engine.InsertText(context, input)
    }
    fn InsertBreak(&self, context: &TypingContext<'_>, kind: TypingBreak) -> bool {
        self.trace.borrow_mut().push(Call::Break(kind));
        // Override explicit Return without changing pasted or typed newlines.
        let kind = if kind == TypingBreak::Paragraph {
            TypingBreak::Line
        } else {
            kind
        };
        self.engine.InsertBreak(context, kind)
    }
    fn Delete(&self, context: &TypingDeletionContext<'_>) -> TypingDeletionResult {
        self.trace.borrow_mut().push(Call::Delete);
        self.engine.Delete(context)
    }
}

fn with_typing(test: impl FnOnce(&mut Page, &Trace)) {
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
        Box::new(Typing {
            engine: TypingEngine::new(
                Box::new(Insertion(trace.clone())),
                Box::new(TypingDeletionEngine),
            ),
            trace: trace.clone(),
        }),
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
fn installed_run_replaces_a_range_and_undo_restores_the_original() {
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
            eval(
                page,
                "sel.extend(field.firstChild.firstChild,4);
                check(document.execCommand('insertText',false,'x'),'insert');
                check(field.textContent==='heΩo','child override');
                check(sel.isCollapsed&&sel.focusOffset===3,'caret');restore()",
            );
            assert_eq!(
                trace.take(),
                [
                    Call::Text("x".into()),
                    Call::Run("x".into(), WhitespaceRebalanceMode::Edges)
                ]
            );
        });
    });
}

#[test]
fn multiline_text_uses_one_parent_and_only_nonempty_runs() {
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
            eval(
                page,
                r"check(document.execCommand('insertText',false,'x\r\n\n乙'),'multiline')",
            );
            assert_eq!(
                trace.take(),
                [
                    Call::Text("x\n\n乙".into()),
                    Call::Run("x".into(), WhitespaceRebalanceMode::Edges),
                    Call::Run("乙".into(), WhitespaceRebalanceMode::Edges),
                ]
            );
            eval(
                page,
                "check(field.children.length===3,'two breaks');
                check(field.textContent==='heΩ乙llo','run order');restore()",
            );
        });
    });
}

#[test]
fn explicit_paragraph_can_be_replaced_by_the_parent_without_a_text_run() {
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
            eval(
                page,
                "check(document.execCommand('insertParagraph'),'return');
                check(field.innerHTML==='<p>he<br>llo</p>','soft break');restore()",
            );
            assert_eq!(trace.take(), [Call::Break(TypingBreak::Paragraph)]);
        });
    });
}

#[test]
fn empty_text_still_replaces_the_selected_range() {
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
            eval(
                page,
                "sel.extend(field.firstChild.firstChild,4);
                check(document.execCommand('insertText',false,''),'replace empty')",
            );
            assert_eq!(
                trace.take(),
                [
                    Call::Text(String::new()),
                    Call::Run(String::new(), WhitespaceRebalanceMode::Edges)
                ]
            );
            eval(page, "check(field.textContent==='heo','removed');restore()");
        });
    });
}

#[test]
fn directional_delete_enters_the_parent_without_inserting_text() {
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
            send(page, "DeleteBackward");
            assert_eq!(trace.take(), [Call::Delete]);
            eval(page, "check(field.textContent==='hllo','delete');restore()");
        });
    });
}

#[test]
fn preedit_uses_the_complete_utf16_run_and_composition_whitespace() {
    use interaction::input_events::{CompositionEvent, CompositionEventType, InputEvent};
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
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
                [
                    Call::Text("中  🙂".into()),
                    Call::Run("中  🙂".into(), WhitespaceRebalanceMode::All)
                ]
            );
            eval(
                page,
                r"check(field.textContent==='he中\u00a0 🙂llo','preedit');
                check(sel.isCollapsed&&sel.focusOffset===7,'caret')",
            );
        });
    });
}

#[test]
fn typing_into_an_empty_block_removes_its_placeholder_in_one_edit() {
    crate::test_thread::run(|| {
        with_typing(|page, trace| {
            eval(
                page,
                "field.innerHTML='<p><br></p>';before=field.innerHTML;
                sel.collapse(field.firstChild,0);
                check(document.execCommand('insertText',false,'x'),'insert');
                check(field.innerHTML==='<p>Ω</p>','placeholder');restore()",
            );
            assert_eq!(
                trace.take(),
                [
                    Call::Text("x".into()),
                    Call::Run("x".into(), WhitespaceRebalanceMode::Edges)
                ]
            );
        });
    });
}

#[test]
fn rich_preedit_replaces_the_live_range_and_commits_once() {
    use interaction::input_events::{
        CompositionEvent, CompositionEventType, InputEvent, TextInputEvent,
    };
    crate::test_thread::run(|| {
        with_typing(|page, _| {
            eval(
                page,
                "window.starts=[];window.ends=[];
                field.addEventListener('compositionstart',e=>starts.push(e.data));
                field.addEventListener('compositionend',e=>ends.push(e.data));
                sel.setBaseAndExtent(field.firstChild.firstChild,4,field.firstChild.firstChild,1);",
            );
            for (sequence, data, offset) in [(11, "中🙂", 3), (12, "中文", 2)] {
                page.Dispatch(&InputEvent::Composition(CompositionEvent {
                    ime_sequence: sequence,
                    r#type: CompositionEventType::kUpdate,
                    data: data.into(),
                    selection: Some((offset, offset)),
                    ..Default::default()
                }))
                .unwrap();
            }
            eval(
                page,
                "check(starts.length===1 && starts[0]==='ell','original selection '+starts);
                check(field.textContent==='h中文o','second update');
                check(sel.isCollapsed && sel.focusOffset===3,'updated caret');",
            );
            page.Dispatch(&InputEvent::TextInput(TextInputEvent {
                ime_sequence: 13,
                text: "文🙂".into(),
                ..Default::default()
            }))
            .unwrap();
            eval(
                page,
                "check(field.textContent==='h文🙂o','commit');
                check(ends.length===1 && ends[0]==='文🙂','end '+ends);
                check(sel.isCollapsed && sel.focusOffset===4,'committed caret');",
            );
        });
    });
}
