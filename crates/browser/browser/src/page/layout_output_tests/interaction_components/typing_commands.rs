//! A single typing instance receives DOM commands, bindings and the
//! plain-text branch of InsertHTML without re-entering EditorCommand.
use super::{
    editor_commands::{eval, send, send_value, with_rich_commands},
    *,
};
use crate::{
    EditingCommandType as Command, EditorCommandEngine, EditorCommandError,
    EditorCommandSource as Source, ITypingCommandEngine, TypingCommandContext,
};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<(Command, Source, Vec<u16>)>>,
}
struct Typing(Rc<Trace>);
impl ITypingCommandEngine for Typing {
    fn Execute(
        &self,
        ctx: &TypingCommandContext<'_>,
        text: &[u16],
    ) -> Result<bool, EditorCommandError> {
        if ctx.source == Source::kDom {
            assert!(ctx.triggering_event.is_none());
        }
        self.0
            .calls
            .borrow_mut()
            .push((ctx.command, ctx.source, text.to_vec()));
        Ok(ctx.command != Command::InsertLineBreak)
    }
}

#[test]
fn typing_child_receives_widget_dom_and_plain_fragment_insertions() {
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
            Box::new(Typing(trace.clone())),
            Box::new(crate::HistoryCommandEngine::default()),
        );
        with_rich_commands(commands, |page| {
            eval(
                page,
                "check(document.execCommand('insertText',false,'你好'),'DOM text');
                check(!document.execCommand('insertLineBreak'),'decline');
                window.seen = [];
                field.addEventListener('beforeinput', e => {
                    seen.push(e.inputType);
                    if (e.inputType === 'insertParagraph') e.preventDefault();
                });",
            );
            send_value(page, "InsertText", "𐐀");
            send(page, "InsertParagraph");
            eval(
                page,
                "check(seen.join(',') === 'insertText,insertParagraph','events '+seen);
                check(field.firstChild.textContent === 'hello','no fallback');
                window.control = document.createElement('input');
                document.body.appendChild(control);
                control.focus();
                check(document.execCommand('insertHTML',false,'<b>字</b>'),'fragment');
                check(control.value === '', 'no native fragment edit');",
            );
            assert_eq!(
                trace.calls.take(),
                [
                    (
                        Command::InsertText,
                        Source::kDom,
                        "你好".encode_utf16().collect()
                    ),
                    (Command::InsertLineBreak, Source::kDom, vec![]),
                    (
                        Command::InsertText,
                        Source::kMenuOrKeyBinding,
                        "𐐀".encode_utf16().collect()
                    ),
                    (
                        Command::InsertText,
                        Source::kDom,
                        "字".encode_utf16().collect()
                    ),
                ]
            );
        });
    });
}

#[test]
fn binding_line_break_uses_cancelable_text_event_and_dom_bypasses_it() {
    crate::test_thread::run(|| {
        with_rich_commands(EditorCommandEngine::default(), |page| {
            eval(
                page,
                "window.events = [];
                field.addEventListener('textInput',e=>{events.push(e.type);e.preventDefault();});",
            );
            send(page, "InsertLineBreak");
            eval(
                page,
                "check(events.length === 1,'one binding TextEvent');
                check(field.getElementsByTagName('br').length === 0,'canceled');
                check(document.execCommand('insertLineBreak'),'DOM break');
                check(field.getElementsByTagName('br').length === 1,'direct insertion');
                check(events.length === 1,'no DOM TextEvent');",
            );
        });
    });
}
