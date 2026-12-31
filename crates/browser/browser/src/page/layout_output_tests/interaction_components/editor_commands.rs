//! Replace only the EditorCommand child. The real editing parent still owns
//! the Document guard, value conversion, and keyboard binding order.
use super::*;
use crate::{
    EditingCommandType as Command, EditingTriState as State, EditorCommandContext,
    EditorCommandEngine, EditorCommandError, EditorCommandSource as Source, IEditorCommandEngine,
};
use interaction::editor::{
    DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out,
    DocumentEditorCommandValue as Value,
};
use interaction::input_events::{web::EditCommand, InputEvent, KeyEvent};

#[derive(Default)]
struct Trace {
    executed: RefCell<Vec<(Command, Source, Option<String>, String)>>,
    probes: Cell<usize>,
}

struct Commands(Rc<Trace>, EditorCommandEngine);
impl IEditorCommandEngine for Commands {
    fn IsSupported(&self, ctx: &EditorCommandContext<'_>) -> bool {
        self.0.probes.set(self.0.probes.get() + 1);
        matches!(ctx.command, Command::InsertHTML | Command::Bold)
    }
    fn IsEnabled(&self, ctx: &EditorCommandContext<'_>) -> Result<bool, EditorCommandError> {
        Ok(ctx.command == Command::Bold)
    }
    fn State(&self, ctx: &EditorCommandContext<'_>) -> Result<State, EditorCommandError> {
        Ok(if ctx.command == Command::Bold {
            State::kMixed
        } else {
            State::kTrue
        })
    }
    fn Value(&self, ctx: &EditorCommandContext<'_>) -> Result<String, EditorCommandError> {
        assert_eq!(ctx.source, Source::kDom);
        assert!(ctx.triggering_event.is_none());
        Ok("injected".into())
    }
    fn Execute(
        &self,
        ctx: &EditorCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        let key = ctx
            .triggering_event
            .map(|event| event.borrow().key().to_string());
        self.0
            .executed
            .borrow_mut()
            .push((ctx.command, ctx.source, key, value.to_owned()));
        match ctx.command {
            Command::SelectAll => self.1.Execute(ctx, value),
            Command::Italic => Ok(false),
            _ => Ok(true),
        }
    }
}

pub(super) fn with_commands(commands: Box<dyn IEditorCommandEngine>, test: impl FnOnce(&mut Page)) {
    with_command_page(
        crate::EditingEngine::new(
            Box::new(crate::InputMethodEngine),
            Box::new(crate::TextInputEngine),
            commands,
        ),
        None,
        "<!doctype html><body><p>select this text</p></body>",
        test,
    )
}

pub(super) fn with_command_page(
    editing: crate::EditingEngine,
    client: Option<Rc<RefCell<dyn crate::page::PageClient>>>,
    html: &str,
    test: impl FnOnce(&mut Page),
) {
    let context = crate::BrowserContext::default();
    let mut config = PageConfig::new(
        &context,
        320.,
        200.,
        PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
    );
    config.scripts = ScriptConfig::Enabled;
    config.client = client;
    config.rendering.interaction = Some(
        InteractionComponents {
            editing: Some(Box::new(editing)),
            ..Default::default()
        }
        .into(),
    );
    let mut page = Page::new(config).unwrap();
    crate::test_thread::InstallInteractionTextSettings(&mut page);
    page.ParseDocumentSource(html).unwrap();
    page.RunTask().unwrap();
    page.PaintInto(
        320,
        200,
        1.,
        &mut vec![0; 320 * 200],
        PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    page.SetActive(true).unwrap();
    test(&mut page);
}

pub(super) fn eval(page: &mut Page, script: &str) {
    let result = page.Evaluate(script, "test:rich-commands").unwrap();
    assert!(result.Succeeded(), "{:?}", result.exception);
}

pub(super) fn with_rich_commands(commands: EditorCommandEngine, test: impl FnOnce(&mut Page)) {
    let editing = crate::EditingEngine::new(
        Box::new(crate::InputMethodEngine),
        Box::new(crate::TextInputEngine),
        Box::new(commands),
    );
    with_command_page(editing,None,"<!doctype html><body><div id='editor' contenteditable='true'><p>hello</p><p>world</p></div></body>",|page|{
        eval(page, "window.field = document.getElementById('editor');
            field.focus();
            window.getSelection().collapse(field.firstChild.firstChild, 1);
            window.check = (ok, why) => { if (!ok) throw Error(why + ' ' + field.innerHTML) };");
        test(page);
    });
}

pub(super) fn send(page: &mut Page, name: &str) {
    send_value(page, name, "");
}

pub(super) fn send_value(page: &mut Page, name: &str, value: &str) {
    page.Dispatch(&InputEvent::Key(KeyEvent {
        key: "b".into(),
        code: "KeyB".into(),
        key_code: 66,
        edit_commands: vec![EditCommand {
            name: name.into(),
            value: value.into(),
        }],
        ..Default::default()
    }))
    .unwrap();
}

fn with_editor(test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let commands = Commands(trace.clone(), EditorCommandEngine::default());
    with_commands(Box::new(commands), |page| test(page, &trace));
    assert_eq!(Rc::strong_count(&trace), 1);
}

#[test]
fn value_conversion_allows_queries_but_rejects_recursive_execution() {
    crate::test_thread::run(|| {
        with_editor(|page, trace| {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            let run = |operation, name: &str| {
                frame
                    .DocumentEditorCommand(&document, operation, name, "")
                    .unwrap()
            };
            let mut check = |html: bool| {
                assert!(html);
                assert!(matches!(run(Op::Supported, "bold"), Out::Boolean(true)));
                assert!(matches!(run(Op::Enabled, "Bold"), Out::Boolean(true)));
                assert!(matches!(run(Op::State, "bold"), Out::Boolean(false)));
                assert!(matches!(run(Op::Indeterm, "bold"), Out::Boolean(true)));
                assert!(matches!(run(Op::Value, "bold"), Out::Text(s) if s == "injected"));
                assert!(matches!(run(Op::Execute, "bold"), Out::Boolean(false)));
                assert!(trace.executed.borrow().is_empty());
                Some("converted".to_owned())
            };
            let result = frame
                .DocumentEditorCommand(
                    &document,
                    Op::Execute,
                    "iNsErThTmL",
                    Value::Check(&mut check),
                )
                .unwrap();
            assert!(matches!(result, Out::Boolean(true)));
            assert_eq!(trace.probes.get(), 2);
            assert_eq!(
                trace.executed.take(),
                [(Command::InsertHTML, Source::kDom, None, "converted".into())]
            );
            let result = frame
                .DocumentEditorCommand(
                    &document,
                    Op::Execute,
                    "insertHTML",
                    Value::Check(&mut |_| None),
                )
                .unwrap();
            assert!(matches!(result, Out::Boolean(false)));
            assert!(trace.executed.borrow().is_empty());
            assert!(matches!(run(Op::Execute, "SelectAll"), Out::Boolean(true)));
            assert!(frame.Query().DOMSelectionSnapshot(&document).is_some());
        })
    });
}

#[test]
fn script_widget_and_interpreted_bindings_share_one_child_and_keep_their_sources() {
    crate::test_thread::run(|| {
        with_editor(|page, trace| {
            let setup = page
                .Evaluate(
                    "document.addEventListener('keydown', () => document.execCommand('bold'))",
                    "test:editor-commands",
                )
                .unwrap();
            assert!(setup.Succeeded(), "{:?}", setup.exception);
            let send = |page: &mut Page, edit_commands| {
                page.Dispatch(&InputEvent::Key(KeyEvent {
                    key: "ArrowLeft".into(),
                    code: "ArrowLeft".into(),
                    key_code: 37,
                    edit_commands,
                    ..Default::default()
                }))
                .unwrap();
            };
            let mut insert = EditCommand::new("InsertText");
            insert.value = "你🙂".into();
            // A partially handled widget list stops at the first refusal. It
            // must not fall back to the arrow binding or replay the last item.
            send(
                page,
                vec![
                    insert,
                    EditCommand::new("Italic"),
                    EditCommand::new("SelectAll"),
                ],
            );
            send(page, vec![]);
            assert_eq!(
                trace.executed.take(),
                [
                    (Command::Bold, Source::kDom, None, String::new()),
                    (
                        Command::InsertText,
                        Source::kMenuOrKeyBinding,
                        None,
                        "你🙂".into()
                    ),
                    (
                        Command::Italic,
                        Source::kMenuOrKeyBinding,
                        None,
                        String::new()
                    ),
                    (Command::Bold, Source::kDom, None, String::new()),
                    (
                        Command::MoveLeft,
                        Source::kMenuOrKeyBinding,
                        Some("ArrowLeft".into()),
                        String::new()
                    ),
                ]
            );
        })
    });
}
