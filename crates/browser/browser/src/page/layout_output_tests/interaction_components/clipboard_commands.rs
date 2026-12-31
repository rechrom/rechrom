//! Exercise the nested clipboard engine through the public Page entry points.
use super::{editor_commands::with_commands, *};
use crate::{
    ClipboardCommand as Command, ClipboardCommandContext, EditorCommandEngine,
    EditorCommandSource as Source, IClipboardCommandEngine, ITextInputEngine, TextInputContext,
    TextInputError,
};
use interaction::editor::{
    DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out,
};
use interaction::embedder::editing::{
    ClipboardAccessPolicy, ClipboardHostError, ClipboardHtml, PrimaryClipboardSnapshot,
};
use interaction::input_events::{
    web::EditCommand, InputEvent, KeyEvent, MouseButton, MouseEvent, MouseEventType, Offset,
};

#[derive(Default)]
struct Trace {
    probes: RefCell<Vec<(Command, Source)>>,
    executions: RefCell<Vec<(Command, Source)>>,
}

struct Clipboard(Rc<Trace>);
impl IClipboardCommandEngine for Clipboard {
    fn IsEnabled(&self, ctx: &ClipboardCommandContext<'_>) -> Result<bool, &'static str> {
        self.0.probes.borrow_mut().push((ctx.command, ctx.source));
        // Copy is disabled but its cancelable event can still be dispatched.
        Ok(ctx.command != Command::Copy)
    }
    fn Execute(&self, ctx: &ClipboardCommandContext<'_>) -> Result<bool, &'static str> {
        self.0
            .executions
            .borrow_mut()
            .push((ctx.command, ctx.source));
        Ok(true)
    }
}

fn with_clipboard(test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let commands = EditorCommandEngine::new(
        Box::new(Clipboard(trace.clone())),
        Box::new(crate::StyleCommandEngine),
        Box::new(crate::ListCommandEngine),
        Box::new(crate::FormatCommandEngine),
        Box::new(crate::FragmentCommandEngine),
        Box::new(crate::MoveCommandEngine),
        Box::new(crate::SelectionCommandEngine),
        Box::new(crate::DeleteCommandEngine),
    );
    with_commands(Box::new(commands), |page| test(page, &trace));
    assert_eq!(Rc::strong_count(&trace), 1);
}

#[test]
fn document_permissions_precede_both_child_operations() {
    crate::test_thread::run(|| {
        with_clipboard(|page, trace| {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            for name in [
                "Paste",
                "PasteAndMatchStyle",
                "PasteGlobalSelection",
                "Copy",
                "Cut",
            ] {
                for op in [Op::Enabled, Op::Execute] {
                    let result = frame
                        .DocumentEditorCommand(&document, op, name, "")
                        .unwrap();
                    assert!(matches!(result, Out::Boolean(false)), "{name}: {result:?}");
                }
            }
            assert!(trace.probes.borrow().is_empty());
            assert!(trace.executions.borrow().is_empty());
        });
    });
}

#[test]
fn widget_and_middle_release_share_the_installed_clipboard() {
    crate::test_thread::run(|| {
        with_clipboard(|page, trace| {
            page.Dispatch(&InputEvent::Key(KeyEvent {
                key: "ArrowLeft".into(),
                code: "ArrowLeft".into(),
                key_code: 37,
                edit_commands: ["Copy", "Cut", "Paste", "PasteAndMatchStyle"]
                    .into_iter()
                    .map(EditCommand::new)
                    .collect(),
                ..Default::default()
            }))
            .unwrap();
            let expected = [
                Command::Copy,
                Command::Cut,
                Command::Paste,
                Command::PasteAndMatchStyle,
            ]
            .map(|cmd| (cmd, Source::kMenuOrKeyBinding));
            assert_eq!(trace.probes.take(), expected);
            assert_eq!(trace.executions.take(), expected);
            page.SetSystemCursorSize(0., 0.).unwrap();
            for kind in [MouseEventType::kDown, MouseEventType::kUp] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 16., y: 20. },
                    button: MouseButton::kMiddle,
                    buttons: if kind == MouseEventType::kDown {
                        MouseButton::kMiddle.ButtonsMask()
                    } else {
                        0
                    },
                    click_count: 1,
                    ..Default::default()
                }))
                .unwrap();
                if kind == MouseEventType::kDown {
                    assert!(trace.probes.borrow().is_empty());
                    assert!(trace.executions.borrow().is_empty());
                }
            }
            let paste = [(Command::PasteGlobalSelection, Source::kMenuOrKeyBinding)];
            assert_eq!(trace.probes.take(), paste);
            assert_eq!(trace.executions.take(), paste);
        });
    });
}

#[test]
fn default_child_dispatches_copy_even_without_a_range() {
    crate::test_thread::run(|| {
        with_commands(Box::new(EditorCommandEngine::default()), |page| {
            let setup = page
                .Evaluate(
                    "window.clipEvents = [];
                 for (const name of ['beforecopy', 'copy'])
                     document.addEventListener(name, e => clipEvents.push(e.type));",
                    "test:clipboard-default",
                )
                .unwrap();
            assert!(setup.Succeeded(), "{:?}", setup.exception);
            page.Dispatch(&InputEvent::Key(KeyEvent {
                key: "ArrowLeft".into(),
                code: "ArrowLeft".into(),
                key_code: 37,
                edit_commands: vec![EditCommand::new("Copy")],
                ..Default::default()
            }))
            .unwrap();
            let check = page.Evaluate(
                "if (clipEvents.join(',') !== 'beforecopy,copy') throw Error(JSON.stringify(clipEvents))",
                "test:clipboard-order",
            ).unwrap();
            assert!(check.Succeeded(), "{:?}", check.exception);
        });
    });
}

#[test]
fn keydown_activation_permits_document_copy_but_not_paste() {
    crate::test_thread::run(|| {
        with_clipboard(|page, trace| {
            let setup = page
                .Evaluate(
                    "document.addEventListener('keydown', () => {
                    document.execCommand('copy');
                    document.execCommand('paste');
                 })",
                    "test:clipboard-activation",
                )
                .unwrap();
            assert!(setup.Succeeded(), "{:?}", setup.exception);
            page.Dispatch(&InputEvent::Key(KeyEvent {
                key: "ArrowLeft".into(),
                code: "ArrowLeft".into(),
                key_code: 37,
                ..Default::default()
            }))
            .unwrap();
            let copy = [(Command::Copy, Source::kDom)];
            assert_eq!(trace.probes.take(), copy);
            assert_eq!(trace.executions.take(), copy);
        });
    });
}

struct PasteHost {
    html: Option<&'static str>,
    reads: Cell<usize>,
}
impl WebViewClient for PasteHost {
    fn DidEventHandlerChromeEffect(&mut self, _: crate::page::EventHandlerChromeEffect) {}
}
impl WebLocalFrameClient for PasteHost {
    fn ClipboardAccessPolicy(&self) -> ClipboardAccessPolicy {
        ClipboardAccessPolicy {
            javascript_can_access_clipboard: true,
            dom_paste_allowed: true,
            ..Default::default()
        }
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        self.reads.set(self.reads.get() + 1);
        Ok(PrimaryClipboardSnapshot {
            plain_text: "A你🙂".into(),
            html: self.html.map(|markup| ClipboardHtml {
                markup: markup.to_owned(),
                source_url: String::new(),
                fragment_start: 0,
                fragment_end: markup.encode_utf16().count() as u32,
            }),
            ..Default::default()
        })
    }
}

#[derive(Debug, PartialEq)]
struct PasteEvent {
    text: Vec<u16>,
    match_style: bool,
    transfer: bool,
}

struct PasteInput(Rc<RefCell<Vec<PasteEvent>>>);
impl ITextInputEngine for PasteInput {
    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        {
            let event = ctx.event.borrow();
            let text = event.AsTextEvent().unwrap();
            assert!(text.IsPaste());
            self.0.borrow_mut().push(PasteEvent {
                text: text.data().to_vec(),
                match_style: text.ShouldMatchStyle(),
                transfer: text.DataTransfer().is_some(),
            });
        }
        crate::TextInputEngine.HandleTextEvent(ctx)
    }
}

fn with_paste(html: Option<&'static str>, test: impl FnOnce(&mut Page, &RefCell<Vec<PasteEvent>>)) {
    let host = Rc::new(RefCell::new(PasteHost {
        html,
        reads: Cell::new(0),
    }));
    let events = Rc::new(RefCell::new(Vec::new()));
    let editing = crate::EditingEngine::new(
        Box::new(crate::InputMethodEngine),
        Box::new(PasteInput(events.clone())),
        Box::new(EditorCommandEngine::default()),
    );
    super::editor_commands::with_command_page(
        editing,
        Some(host.clone()),
        "<!doctype html><body><div id='edit' contenteditable='true'>x</div></body>",
        |page| {
            let setup = page
                .Evaluate(
                    "window.field = document.getElementById('edit');
                 field.focus();
                 window.getSelection().collapse(field.firstChild, 0);
                 window.clipEvents = [];
                 for (const name of ['paste','beforeinput'])
                     document.addEventListener(name, e => clipEvents.push(e.type));",
                    "test:paste-setup",
                )
                .unwrap();
            assert!(setup.Succeeded(), "{:?}", setup.exception);
            test(page, &events);
            assert_eq!(host.borrow().reads.get(), 1);
        },
    );
}

fn send_paste(page: &mut Page, name: &str) {
    page.Dispatch(&InputEvent::Key(KeyEvent {
        key: "v".into(),
        code: "KeyV".into(),
        key_code: 86,
        edit_commands: vec![EditCommand::new(name)],
        ..Default::default()
    }))
    .unwrap();
}

#[test]
fn script_paste_inserts_a_fragment_without_a_menu_transfer() {
    crate::test_thread::run(|| {
        with_paste(None, |page, events| {
            let result = page
                .Evaluate(
                    "if (!document.execCommand('paste')) throw Error('paste rejected');
             if (clipEvents.join(',') !== 'paste') throw Error(JSON.stringify(clipEvents));
             if (field.textContent !== 'A你🙂x') throw Error(field.innerHTML);",
                    "test:paste-script",
                )
                .unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert_eq!(
                events.take(),
                [PasteEvent {
                    text: vec![],
                    match_style: true,
                    transfer: false
                }]
            );
        })
    });
}

#[test]
fn menu_paste_carries_beforeinput_transfer_to_the_fragment() {
    crate::test_thread::run(|| {
        with_paste(None, |page, events| {
            send_paste(page, "Paste");
            assert_eq!(
                events.take(),
                [PasteEvent {
                    text: vec![],
                    match_style: true,
                    transfer: true
                }]
            );
            let result = page.Evaluate(
            "if (clipEvents.join(',') !== 'paste,beforeinput') throw Error(JSON.stringify(clipEvents));
             if (field.textContent !== 'A你🙂x') throw Error(field.innerHTML);",
            "test:paste-menu",
        ).unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        })
    });
}

#[test]
fn match_style_prefers_plain_text_to_html() {
    crate::test_thread::run(|| {
        with_paste(Some("<b>other</b>"), |page, events| {
            send_paste(page, "PasteAndMatchStyle");
            assert_eq!(
                events.take(),
                [PasteEvent {
                    text: "A你🙂".encode_utf16().collect(),
                    match_style: false,
                    transfer: false,
                }]
            );
        });
    });
}

#[test]
fn canceling_beforeinput_stops_the_paste_before_text_dispatch() {
    crate::test_thread::run(|| {
        with_paste(None, |page, events| {
            let setup = page
                .Evaluate(
                    "field.addEventListener('beforeinput', e => e.preventDefault())",
                    "test:paste-cancel",
                )
                .unwrap();
            assert!(setup.Succeeded(), "{:?}", setup.exception);
            send_paste(page, "Paste");
            assert!(events.borrow().is_empty());
            let result = page
                .Evaluate(
                    "if (field.textContent !== 'x') throw Error(field.innerHTML)",
                    "test:paste-cancel",
                )
                .unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        });
    });
}

#[test]
fn document_paste_prefers_html_and_joins_the_native_undo_stack() {
    crate::test_thread::run(|| {
        with_paste(Some("<b>rich🙂</b>"), |page, events| {
            let result = page.Evaluate(
                "if (!document.execCommand('paste')) throw Error('paste rejected');
                 if (field.textContent !== 'rich🙂x') throw Error(field.innerHTML);
                 if (!document.execCommand('undo') || field.textContent !== 'x') throw Error(field.innerHTML);",
                "test:paste-html",
            ).unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert_eq!(
                events.take(),
                [PasteEvent {
                    text: vec![],
                    match_style: false,
                    transfer: false
                }]
            );
        })
    });
}
