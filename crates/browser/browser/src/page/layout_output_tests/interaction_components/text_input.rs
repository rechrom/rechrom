//! Exercise the text default through the same raw target used by Node
//! (node.cc:3432-3437) and through a real widget commit.
use super::*;
use crate::{IEditingEngine, ITextInputEngine, TextInputContext, TextInputError};
use interaction::events::{TextEvent, TextEventInputType};
use interaction::input_events::{FocusEvent, InputEvent, TextInputEvent};

#[derive(Default)]
struct Probe {
    handled: Cell<bool>,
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

fn with_page(components: InteractionComponents, test: impl FnOnce(&mut Page, u64)) {
    let context = crate::BrowserContext::with_script_provider(None);
    let mut config = PageConfig::new(
        &context,
        320.,
        200.,
        PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
    );
    config.rendering.interaction = Some(components.into());
    let mut page = Page::new(config).unwrap();
    crate::test_thread::InstallInteractionTextSettings(&mut page);
    page.ParseDocumentSource("<!doctype html><input id=edit>")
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

#[test]
fn the_same_text_child_handles_paste_and_widget_commit_without_stealing_other_defaults() {
    crate::test_thread::run(|| {
        let probe = Rc::new(Probe::default());
        probe.handled.set(true);
        let editing = crate::EditingEngine::new(
            Box::new(crate::InputMethodEngine),
            Box::new(TextInput(probe.clone())),
            Box::new(crate::EditorCommandEngine::default()),
        );
        let components = InteractionComponents {
            editing: Some(Box::new(editing)),
            ..Default::default()
        };
        with_page(components, |page, field| {
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                target_node_id: field,
                ..Default::default()
            }))
            .unwrap();
            {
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
            assert_eq!(state.ime_sequence, 11);
            assert!(state.text.is_empty());
        });
        assert_eq!(Rc::strong_count(&probe), 1);
    });
}
