use super::editor_commands::{eval, with_command_page};
use crate::{ControlInsertionContext, ControlKind, IControlInsertionEngine};
use interaction::input_events::{
    CompositionEvent, CompositionEventType, InputEvent, TextInputEvent,
};
use std::{borrow::Cow, cell::RefCell, rc::Rc};

struct Replace(Rc<RefCell<Vec<ControlKind>>>);
impl IControlInsertionEngine for Replace {
    fn Filter<'t>(
        &self,
        ctx: &ControlInsertionContext<'_>,
        _: &'t [u16],
    ) -> Option<Cow<'t, [u16]>> {
        self.0.borrow_mut().push(ctx.kind);
        Some(Cow::Owned(vec![b'X' as u16]))
    }
}

#[test]
fn installed_policy_handles_widget_and_document_commands_once_and_skips_rich_text() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let editor = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        Box::new(crate::DragEditEngine),
        Box::new(Replace(calls.clone())),
        Box::new(crate::SelectionReplacementEngine::default()),
        Box::new(crate::SelectionDeletionEngine),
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
        "<!doctype html><input id=f><textarea id=t></textarea><p contenteditable id=r>abc</p>",
        |page| {
            eval(
                page,
                "window.field=document.getElementById('f');field.focus()",
            );
            page.Dispatch(&InputEvent::TextInput(TextInputEvent {
                text: "a".into(),
                ..Default::default()
            }))
            .unwrap();
            assert_eq!(calls.take(), [ControlKind::TextField]);
            eval(
                page,
                "if(field.value!=='X') throw Error(field.value);
            window.area=document.getElementById('t');area.focus();
            document.execCommand('insertText',false,'b');
            if(area.value!=='X') throw Error('area '+area.value)",
            );
            assert_eq!(calls.take(), [ControlKind::TextArea]);
            eval(
                page,
                "field.focus();field.setSelectionRange(0,1);
            document.execCommand('insertHTML',false,'c');
            if(field.value!=='X') throw Error('html '+field.value)",
            );
            assert_eq!(calls.take(), [ControlKind::TextField]);
            eval(
                page,
                "window.rich=document.getElementById('r');rich.focus();
            document.execCommand('insertText',false,'q');
            if(!rich.textContent.includes('q')) throw Error(rich.textContent)",
            );
            assert!(calls.take().is_empty());
        },
    );
}

#[test]
fn preedit_can_exceed_maxlength_and_commit_keeps_a_complete_utf16_prefix() {
    with_command_page(
        crate::EditingEngine::default(),
        None,
        "<!doctype html><input id=f maxlength=2>",
        |page| {
            eval(page, "document.getElementById('f').focus()");
            page.Dispatch(&InputEvent::Composition(CompositionEvent {
                ime_sequence: 11,
                r#type: CompositionEventType::kUpdate,
                data: "你🙂".into(),
                selection: Some((3, 3)),
                ..Default::default()
            }))
            .unwrap();
            let state = page.TextInputState().unwrap();
            assert_eq!(state.composition, Some(0..3));
            assert_eq!(String::from_utf16(&state.text).unwrap(), "你🙂");
            page.Dispatch(&InputEvent::TextInput(TextInputEvent {
                ime_sequence: 12,
                text: "你🙂".into(),
                ..Default::default()
            }))
            .unwrap();
            let state = page.TextInputState().unwrap();
            assert_eq!(state.composition, None);
            assert_eq!(String::from_utf16(&state.text).unwrap(), "你");
            assert_eq!(state.selection, 1..1);
        },
    );
}

#[test]
fn textarea_fragment_uses_the_installed_filter_before_replacing_selection() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let editor = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        Box::new(crate::DragEditEngine),
        Box::new(Replace(calls.clone())),
        Box::new(crate::SelectionReplacementEngine::default()),
        Box::new(crate::SelectionDeletionEngine),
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
        "<!doctype html><textarea id=t>abc</textarea>",
        |page| {
            eval(
                page,
                "window.area=document.getElementById('t');area.focus();
            area.setSelectionRange(1,2);
            document.execCommand('insertHTML',false,'new')",
            );
            assert_eq!(calls.take(), [ControlKind::TextArea]);
            eval(page, "if(area.value!=='aXc') throw Error(area.value)");
        },
    );
}

#[test]
fn maxlength_accounts_for_selected_text_and_suppresses_empty_caret_input() {
    with_command_page(
        crate::EditingEngine::default(),
        None,
        "<!doctype html><input id=f maxlength=3 value=abc>",
        |page| {
            eval(
                page,
                "window.field=document.getElementById('f');field.focus();
            field.setSelectionRange(1,2); window.inputs=[];
            field.addEventListener('input',e=>inputs.push(e.data))",
            );
            for text in ["xy", "z"] {
                page.Dispatch(&InputEvent::TextInput(TextInputEvent {
                    text: text.into(),
                    ..Default::default()
                }))
                .unwrap();
            }
            eval(
                page,
                "if(field.value!=='axc'||inputs.length!==1||inputs[0]!=='x')
            throw Error(JSON.stringify([field.value,inputs]))",
            );
        },
    );
}

#[test]
fn textarea_fragment_reuses_the_selected_utf16_capacity() {
    with_command_page(
        crate::EditingEngine::default(),
        None,
        "<!doctype html><textarea id=t maxlength=5>a😀bc</textarea>",
        |page| {
            eval(
                page,
                "window.area = document.getElementById('t');
                area.focus();
                area.setSelectionRange(1, 3);
                document.execCommand('insertHTML', false, 'xyz');
                if (area.value !== 'axybc') throw Error(area.value);",
            );
        },
    );
}
