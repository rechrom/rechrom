//! Exercise the text default through the same raw target used by Node
//! (node.cc:3432-3437) and through a real widget commit.
use super::*;
use crate::{IEditingEngine, ITextInputEngine, TextInputContext, TextInputError};
use crate::{ITextInputInfoEngine, TextInputInfoContext, TextInputInfoEngine};
use interaction::events::{TextEvent, TextEventInputType};
use interaction::input_events::{FocusEvent, InputEvent, TextInputEvent};
use interaction::queries::{TextInputAction, TextInputState, TextInputTarget};

#[derive(Default)]
struct Probe {
    handled: Cell<bool>,
    probes: Cell<usize>,
    snapshots: Cell<usize>,
    calls: RefCell<Vec<EventRef>>,
}

impl Probe {
    fn record(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        // The caller must release its event borrow before entering the child.
        assert!(ctx.event.borrow_mut().AsTextEvent().is_some());
        self.calls.borrow_mut().push(ctx.event.clone());
        Ok(self.handled.get())
    }
}

struct Editor(Rc<Probe>);
impl IEditingEngine for Editor {
    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        self.0.record(ctx)
    }
    fn Input(
        &self,
        _: &Interaction<'_>,
        _: &InteractionDocument,
        _: &InputEvent,
    ) -> interaction::embedder::components::InputResult {
        Ok(Default::default())
    }
    fn TextInputState(
        &self,
        _: &Interaction<'_>,
        _: &InteractionDocument,
    ) -> Option<interaction::queries::TextInputState> {
        None
    }
}

struct TextInput(Rc<Probe>);
impl ITextInputEngine for TextInput {
    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        self.0.record(ctx)
    }
}

struct Info(Rc<Probe>);
impl ITextInputInfoEngine for Info {
    fn Target(&self, document: &InteractionDocument, hit: u64) -> Option<TextInputTarget> {
        let mut target = TextInputInfoEngine.Target(document, hit)?;
        target.traits.action = TextInputAction::Send;
        Some(target)
    }

    fn State(&self, ctx: &TextInputInfoContext<'_>) -> Option<TextInputState> {
        self.0.snapshots.set(self.0.snapshots.get() + 1);
        let mut state = TextInputInfoEngine.State(ctx)?;
        state.action = TextInputAction::Send;
        Some(state)
    }

    fn HasState(&self, ctx: &TextInputInfoContext<'_>) -> bool {
        self.0.probes.set(self.0.probes.get() + 1);
        TextInputInfoEngine.HasState(ctx)
    }
}

fn with_page(components: InteractionComponents, test: impl FnOnce(&mut Page, u64)) {
    let context = crate::BrowserContext::with_script_provider(None);
    let mut config = PageConfig::new(
        &context,
        320.,
        200.,
        PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            None,
        ),
    );
    config.rendering.interaction = Some(components.into());
    let mut page = Page::new(config).unwrap();
    crate::test_thread::InstallInteractionTextSettings(&mut page);
    page.ParseDocumentSource("<!doctype html><input id=edit><textarea id=multi></textarea>")
        .unwrap();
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
    let field = id(&page.state, "edit");
    test(&mut page, field);
}

#[test]
fn text_default_respects_the_installed_editor_and_absent_owners() {
    crate::test_thread::run(|| {
        for (editor, selection) in [(false, true), (true, false), (false, false)] {
            let probe = Rc::new(Probe::default());
            let mut components = InteractionComponents::default();
            if !selection {
                components.selection = None;
            }
            if editor {
                components.editing = Some(Box::new(Editor(probe.clone())));
            } else if selection {
                components.editing = None;
            }
            with_page(components, |page, field| {
                let frame = page.state.RootInteraction().unwrap();
                let document = page.MainDocument().engines.document.Handle();
                if editor || selection {
                    // Neither an absent editor nor a replacement with no
                    // keyboard policy may fall through to the native query.
                    assert!(frame.Query().TextInputTarget(&document, field).is_none());
                }
                let clock = frame.Query().EventClock();
                for handled in [true, false] {
                    probe.handled.set(handled);
                    let text = EventRef::new(TextEvent::new(
                        None,
                        &[65],
                        TextEventInputType::Keyboard,
                        clock.as_ref(),
                    ));
                    frame.DispatchNativeDOMEvent(text.clone(), field, &document);
                    assert_eq!(
                        text.borrow().BaseEvent().DefaultHandled(),
                        editor && handled
                    );
                    let calls = probe.calls.take();
                    assert_eq!(calls.len(), usize::from(editor));
                    if editor {
                        assert!(calls[0].IsSameEvent(&text));
                    }
                }
            });
            assert_eq!(Rc::strong_count(&probe), 1);
        }
    });
}

fn with_text_defaults(input: Box<dyn ITextInputEngine>, probe: Rc<Probe>) -> InteractionComponents {
    let editing = crate::EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        input,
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
        Box::new(crate::TypingEngine::default()),
        Box::new(crate::CaretEngine::default()),
        Box::new(Info(probe.clone())),
    );
    InteractionComponents {
        editing: Some(Box::new(editing)),
        ..Default::default()
    }
}

#[test]
fn installed_text_defaults_receive_only_their_own_events() {
    struct Entry;
    impl crate::ITextEntryEngine for Entry {
        fn Insert(&self, ctx: &crate::TextEntryContext<'_>) -> bool {
            let native = ctx.event.borrow_mut();
            let data = native.AsTextEvent().unwrap().data();
            assert!(std::ptr::eq(ctx.text, data));
            assert_eq!(ctx.text, &[0xd83d, 0xde42, 0xd800]);
            ctx.composing
        }
    }
    struct Newline(Rc<RefCell<Vec<bool>>>);
    impl crate::ITextNewlineEngine for Newline {
        fn Insert(&self, ctx: &crate::TextNewlineContext<'_>) -> bool {
            self.0.borrow_mut().push(ctx.line_break);
            ctx.line_break
        }
    }
    crate::test_thread::run(|| {
        let breaks = Rc::new(RefCell::new(Vec::new()));
        let input = crate::TextInputEngine::new(
            Box::new(Entry),
            Box::new(Newline(breaks.clone())),
            Box::new(crate::TextPasteEngine),
        );
        let components = with_text_defaults(Box::new(input), Rc::new(Probe::default()));
        with_page(components, |page, field| {
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                target_node_id: field,
                ..Default::default()
            }))
            .unwrap();
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            let clock = frame.Query().EventClock();
            let data: &[u16] = &[0xd83d, 0xde42, 0xd800];
            let send = |target, text: &[u16], kind| {
                let event = EventRef::new(TextEvent::new(None, text, kind, clock.as_ref()));
                frame.DispatchNativeDOMEvent(event.clone(), target, &document);
                let handled = event.borrow().BaseEvent().DefaultHandled();
                handled
            };
            assert!(!send(field, data, TextEventInputType::Keyboard));
            assert!(send(field, data, TextEventInputType::Composition));
            // html_input_element.cc:1662-1672 consumes an implicit submit
            // even when the single-line control has no associated form.
            assert!(send(field, &[10], TextEventInputType::Keyboard));
            assert!(breaks.borrow().is_empty());
            let multi = id(&page.state, "multi");
            assert!(!send(multi, &[10], TextEventInputType::Keyboard));
            assert!(send(multi, &[10], TextEventInputType::LineBreak));
            assert_eq!(breaks.take(), [false, true]);
            assert!(page.TextInputState().unwrap().text.is_empty());
        });
    });
}

#[test]
fn the_same_text_child_handles_paste_and_widget_commit_without_stealing_other_defaults() {
    crate::test_thread::run(|| {
        let probe = Rc::new(Probe::default());
        probe.handled.set(true);
        let components = with_text_defaults(Box::new(TextInput(probe.clone())), probe.clone());
        with_page(components, |page, field| {
            let target = page
                .TextInputTargetAt(interaction::input_events::Offset { x: 20., y: 16. })
                .unwrap();
            assert_eq!(target.node_id, field);
            assert_eq!(target.traits.action, TextInputAction::Send);
            assert!(page.TextInputState().is_none());
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                target_node_id: field,
                ..Default::default()
            }))
            .unwrap();
            {
                let before = probe.snapshots.get();
                let probes = probe.probes.get();
                page.state
                    .InteractionEngine()
                    .unwrap()
                    .UpdateAppearance(page.state.FrameTree().root, true);
                assert!(probe.probes.get() > probes);
                assert_eq!(probe.snapshots.get(), before);
                let frame = page.state.RootInteraction().unwrap();
                let document = page.MainDocument().engines.document.Handle();
                let clock = frame.Query().EventClock();
                let make = |kind| EventRef::new(TextEvent::new(None, &[65], kind, clock.as_ref()));
                for kind in [
                    TextEventInputType::Drop,
                    TextEventInputType::IncrementalInsertion,
                ] {
                    let event = make(kind);
                    frame.DispatchNativeDOMEvent(event.clone(), field, &document);
                    assert!(!event.borrow().BaseEvent().DefaultHandled());
                }
                let canceled = make(TextEventInputType::Keyboard);
                canceled.borrow_mut().BaseEventMut().preventDefault();
                frame.DispatchNativeDOMEvent(canceled, field, &document);
                frame.DispatchEventForBindings(
                    make(TextEventInputType::Keyboard),
                    field,
                    &document,
                );
                assert!(probe.calls.take().is_empty());

                let data = [0xd83d, 0xde42, 0xd800];
                let paste = TextEvent::CreateForPlainTextPaste(None, &data, true, clock.as_ref());
                let original = paste.dataUTF16();
                let paste = EventRef::new(paste);
                frame.DispatchNativeDOMEvent(paste.clone(), field, &document);
                assert!(paste.borrow().BaseEvent().DefaultHandled());
                let calls = probe.calls.take();
                assert_eq!(calls.len(), 1);
                assert!(calls[0].IsSameEvent(&paste));
                let native = calls[0].borrow();
                let text = native.AsTextEvent().unwrap();
                assert!(text.IsPaste() && text.ShouldSmartReplace());
                assert!(Rc::ptr_eq(&original, &text.dataUTF16()));
                assert_eq!(text.data(), data);
            }
            page.Dispatch(&InputEvent::TextInput(TextInputEvent {
                ime_sequence: 11,
                text: "你🙂".into(),
                ..Default::default()
            }))
            .unwrap();
            let calls = probe.calls.take();
            assert_eq!(calls.len(), 1);
            assert_eq!(
                calls[0].borrow().AsTextEvent().unwrap().data(),
                "你🙂".encode_utf16().collect::<Vec<_>>()
            );
            let state = page.TextInputState().unwrap();
            assert_eq!(state.action, TextInputAction::Send);
            assert_eq!(state.ime_sequence, 11);
            assert!(state.text.is_empty());
        });
        assert_eq!(Rc::strong_count(&probe), 1);
    });
}
