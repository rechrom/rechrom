//! Exercise the selection and command interfaces independently through a Page.
use super::*;
use interaction::editor::{
    DocumentEditorCommandOperation as Op, DocumentEditorCommandResult as Out,
    DocumentEditorCommandValue, EditorCommandError,
};
use interaction::input_events::{
    web::EditCommand, InputEvent, KeyEvent, MouseButton, MouseEvent, MouseEventType, Offset,
};

#[test]
fn label_and_form_reset_use_the_installed_selection_without_an_editor() {
    crate::test_thread::run(|| {
        #[derive(Default)]
        struct Trace {
            range: Cell<bool>,
            target: Cell<Option<u64>>,
            reset: Cell<Option<u64>>,
        }
        struct Selections(Rc<Trace>);
        impl ISelectionEngine for Selections {
            fn IsRange(&self, _: &crate::DispatchContext<'_, '_, '_>) -> bool {
                self.0.range.get()
            }
            fn CanStartSelection(&self, _: &crate::DispatchContext<'_, '_, '_>, node: u64) -> bool {
                self.0.target.set(Some(node));
                true
            }
            fn DidResetControlValue(&self, turn: &crate::DispatchContext<'_, '_, '_>, node: u64) {
                self.0.reset.set(Some(node));
                crate::SelectionEngine::default().DidResetControlValue(turn, node);
            }
            fn MoveHandle(&self, _: &Interaction<'_>, _: SelectionEdit) {}
        }
        let context = crate::BrowserContext::default();
        let trace = Rc::new(Trace::default());
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                selection: Some(Box::new(Selections(trace.clone()))),
                editing: None,
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<label id=caption for=flag style='display:block;width:240px;height:50px;user-select:text'>Caption</label>",
            "<input id=flag type=checkbox>",
            "<form id=owner><input id=text value='A&#x1F600;'></form>",
        )).unwrap();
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
        let caption = id(&page.state, "caption");
        let text = id(&page.state, "text");
        let run = |page: &mut Page, script: &str| {
            let result = page.Evaluate(script, "test:selection-actions").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        let click = |page: &mut Page| {
            for kind in [MouseEventType::kDown, MouseEventType::kUp] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 110., y: 20. },
                    button: MouseButton::kPrimary,
                    buttons: if kind == MouseEventType::kDown {
                        MouseButton::kPrimary.ButtonsMask()
                    } else {
                        0
                    },
                    click_count: 1,
                    ..Default::default()
                }))
                .unwrap();
            }
        };
        // The same positioned click must stop forwarding when text is selected.
        trace.range.set(true);
        click(&mut page);
        assert_eq!(trace.target.take(), Some(caption));
        run(
            &mut page,
            "if (document.getElementById('flag').checked) throw new Error('selection ignored')",
        );
        trace.range.set(false);
        click(&mut page);
        assert_eq!(trace.target.take(), None);
        run(
            &mut page,
            r#"
            if (!document.getElementById('flag').checked) throw new Error('click lost');
            var field = document.getElementById('text');
            field.value = 'edited';
            document.getElementById('owner').reset();
            if (field.value.length !== 3 || document.activeElement === field)
                throw new Error('reset value or focus');
        "#,
        );
        assert_eq!(trace.reset.take(), Some(text));
        let cached = page
            .Document()
            .GetDocument()
            .TextControlCachedSelection(text)
            .unwrap();
        assert_eq!((cached.Start(), cached.End()), (3, 3));
        run(&mut page, "document.getElementById('owner').reset()");
        assert_eq!(trace.reset.take(), None);
    });
}

#[test]
fn nested_script_command_leaves_the_native_key_binding_for_the_installed_editor() {
    crate::test_thread::run(|| {
        #[derive(Default)]
        struct Trace {
            script: RefCell<Vec<String>>,
            keys: RefCell<Vec<Vec<EditCommand>>>,
        }
        struct Editor(Rc<Trace>);
        impl crate::IEditingEngine for Editor {
            fn Command(
                &self,
                _: &Interaction<'_>,
                _: &InteractionDocument,
                operation: Op,
                name: &str,
                _: DocumentEditorCommandValue<'_>,
            ) -> Result<Out, EditorCommandError> {
                if operation == Op::Execute {
                    self.0.script.borrow_mut().push(name.into());
                    return Ok(Out::Boolean(true));
                }
                Ok(operation.Unavailable())
            }
            fn HandleKeyboardEvent(
                &self,
                turn: &crate::KeyboardEditContext<'_, '_>,
                event: &interaction::events::KeyboardEventRef,
            ) {
                if event.borrow().r#type() == "keydown" {
                    self.0.keys.borrow_mut().push(turn.TakeEditCommands());
                    assert!(turn.TakeEditCommands().is_empty());
                    event.borrow_mut().SetDefaultHandled();
                }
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
        let trace = Rc::new(Trace::default());
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                selection: None,
                editing: Some(Box::new(Editor(trace.clone()))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource("<!doctype html><body>Editor</body>")
            .unwrap();
        page.RunTask().unwrap();
        let setup = page
            .Evaluate(
                r#"
            var commands = [];
            document.addEventListener('keydown', () => {
                commands.push(document.execCommand('bold'));
            });
        "#,
                "test:key-commands",
            )
            .unwrap();
        assert!(setup.Succeeded(), "{:?}", setup.exception);
        let binding = EditCommand::new("SelectAll");
        for edit_commands in [vec![binding.clone()], vec![]] {
            page.Dispatch(&InputEvent::Key(KeyEvent {
                key: "a".into(),
                code: "KeyA".into(),
                key_code: 65,
                edit_commands,
                ..Default::default()
            }))
            .unwrap();
        }
        assert_eq!(trace.script.take(), ["bold", "bold"]);
        assert_eq!(trace.keys.take(), [vec![binding], vec![]]);
        let result = page
            .Evaluate(
                "if (commands.join() !== 'true,true') throw new Error('editor result lost')",
                "test:key-result",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn native_selection_operates_alone_and_reports_changes_to_the_installed_editor() {
    use crate::SelectionChange::{DidSet, WillSet};

    crate::test_thread::run(|| {
        #[derive(Default)]
        struct Trace {
            changes: RefCell<Vec<crate::SelectionChange>>,
            document: RefCell<Option<InteractionDocument>>,
        }
        struct Editor(Rc<Trace>);
        impl crate::IEditingEngine for Editor {
            fn SelectionChanged(
                &self,
                ctx: &crate::SelectionChangeContext<'_>,
                change: crate::SelectionChange,
            ) {
                if let Some(document) = self.0.document.borrow().as_ref() {
                    assert!(Rc::ptr_eq(document, ctx.document));
                    self.0.changes.borrow_mut().push(change);
                }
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

        for installed in [false, true] {
            let trace = Rc::new(Trace::default());
            let context = crate::BrowserContext::with_script_provider(None);
            let mut config = PageConfig::new(
                &context,
                320.,
                200.,
                PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
            );
            config.rendering.interaction = Some(
                InteractionComponents {
                    editing: installed
                        .then(|| Box::new(Editor(trace.clone())) as Box<dyn crate::IEditingEngine>),
                    ..Default::default()
                }
                .into(),
            );
            let mut page = Page::new(config).unwrap();
            crate::test_thread::InstallInteractionTextSettings(&mut page);
            page.ParseDocumentSource(
                "<!doctype html><body><p id=para>abc</p><input id=field value=abc>",
            )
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

            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            trace.document.replace(Some(document.clone()));
            let node_id = id(&page.state, "para");
            let range = dom::DOMStaticRange {
                start: dom::DOMBoundaryPoint { node_id, offset: 0 },
                end: dom::DOMBoundaryPoint { node_id, offset: 1 },
            };
            for _ in 0..2 {
                assert!(frame.SetDOMSelectionFromRange(Some(range)));
                let read = frame.Query().DOMSelectionRangeSnapshot(&document).unwrap();
                assert_eq!((read.anchor, read.focus), (range.start, range.end));
            }
            if installed {
                let will = WillSet {
                    close_typing: true,
                    clear_typing_style: true,
                };
                assert_eq!(trace.changes.take(), [will, DidSet, will]);
            }
            let field = id(&page.state, "field");
            assert!(frame.SetTextControlSelectionRange(&document, field, 1, 3, true));
            let read = frame
                .Query()
                .TextControlSelectionSnapshot(&document, field)
                .unwrap();
            assert_eq!((read.start, read.end, read.backward), (1, 3, true));
            trace.document.take();
        }
    });
}

#[test]
fn installed_input_method_handles_preedit_commit_and_focus_on_the_same_frame() {
    use crate::{
        CompositionMarkerContext, CompositionMarkerEffect, CompositionMarkerEngine,
        CompositionMarkerUpdate, ICompositionMarkerEngine, IInputMethodEngine, ImeInputResult,
        InputMethodContext, InputMethodEngine, InputMethodEvent,
    };
    use interaction::input_events::{
        CompositionEvent, CompositionEventType, FocusEvent, TextInputEvent, TextInputRange,
    };

    crate::test_thread::run(|| {
        #[derive(Default)]
        struct Trace {
            calls: RefCell<Vec<(Option<u64>, u64)>>,
            focus: Cell<Option<u64>>,
            span: Cell<Option<(u64, usize, usize, usize)>>,
            cleared: Cell<bool>,
            finished: Cell<bool>,
        }

        struct Markers(Rc<Trace>);
        impl ICompositionMarkerEngine for Markers {
            fn Update(
                &self,
                ctx: &CompositionMarkerContext<'_>,
                update: CompositionMarkerUpdate<'_>,
            ) -> Vec<CompositionMarkerEffect> {
                match &update {
                    CompositionMarkerUpdate::AddImeSpans { root, offset, spans } => {
                        assert_eq!(spans.len(), 1);
                        let span = &spans[0];
                        self.0.span.set(Some((
                            *root,
                            *offset,
                            span.StartOffset(),
                            span.EndOffset(),
                        )));
                    }
                    CompositionMarkerUpdate::ReplaceComposition(None) => self.0.cleared.set(true),
                    CompositionMarkerUpdate::RemoveAutocorrect => self.0.finished.set(true),
                    _ => {}
                }
                CompositionMarkerEngine.Update(ctx, update)
            }
        }

        struct Method(Rc<Trace>, InputMethodEngine);
        impl IInputMethodEngine for Method {
            fn Dispatch(
                &self,
                ctx: &InputMethodContext<'_>,
                event: InputMethodEvent<'_>,
            ) -> ImeInputResult {
                self.0
                    .calls
                    .borrow_mut()
                    .push((ctx.FocusedElement(), event.Sequence()));
                match event {
                    InputMethodEvent::Composition(preedit) => {
                        assert_eq!(preedit.selection, Some((1, 3)));
                        assert_eq!(preedit.data, "你🙂");
                    }
                    InputMethodEvent::TextInput(input) if input.text == "reject" => {
                        return ImeInputResult {
                            target_node_id: ctx.FocusedElement(),
                            default_prevented: true,
                        };
                    }
                    _ => {}
                }
                self.1.Dispatch(ctx, event)
            }

            fn WillChangeFocus(&self, ctx: &InputMethodContext<'_>) {
                self.0.focus.set(ctx.FocusedElement());
                self.1.WillChangeFocus(ctx);
            }
        }

        let trace = Rc::new(Trace::default());
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = ScriptConfig::Enabled;
        config.rendering.interaction = Some(
            InteractionComponents {
                editing: Some(Box::new(crate::EditingEngine::new(
                    Box::new(crate::EditorKeyboardEngine::default()),
                    Box::new(Method(
                        trace.clone(),
                        InputMethodEngine::new(Box::new(Markers(trace.clone()))),
                    )),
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
                    Box::new(crate::TypingEngine::default()),
                    Box::new(crate::CaretEngine::default()),
                    Box::new(crate::TextInputInfoEngine),
                ))),
                ..Default::default()
            }
            .into(),
        );
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource("<!doctype html><input id=edit><input id=next>")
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
        let next = id(&page.state, "next");
        let focus = |page: &mut Page, target_node_id| {
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                target_node_id,
                ..Default::default()
            }))
            .unwrap();
        };
        focus(&mut page, field);
        page.Dispatch(&InputEvent::Composition(CompositionEvent {
            ime_sequence: 11,
            r#type: CompositionEventType::kUpdate,
            data: "你🙂".into(),
            selection: Some((1, 3)),
            spans: vec![interaction::input_events::ImeTextSpan {
                start_offset: 1,
                end_offset: 3,
                ..Default::default()
            }],
            ..Default::default()
        }))
        .unwrap();
        let state = page.TextInputState().unwrap();
        assert_eq!(state.composition, Some(0..3));
        assert_eq!(state.selection, 1..3);
        assert_eq!(state.ime_sequence, 11);
        assert_eq!(trace.span.take(), Some((field, 0, 1, 3)));
        trace.cleared.set(false);
        let commit = |page: &mut Page, ime_sequence, text: &str, range| {
            page.Dispatch(&InputEvent::TextInput(TextInputEvent {
                ime_sequence,
                text: text.into(),
                range,
                ..Default::default()
            }))
            .unwrap()
        };
        let refused = commit(&mut page, 12, "reject", None);
        assert!(refused.default_prevented);
        assert_eq!(refused.target_node_id, Some(field));
        let state = page.TextInputState().unwrap();
        assert_eq!(state.ime_sequence, 12);
        assert_eq!(state.composition, Some(0..3));
        assert!(!trace.cleared.get());
        commit(&mut page, 13, "你好", None);
        assert!(trace.cleared.get());
        let state = page.TextInputState().unwrap();
        assert_eq!(state.composition, None);
        assert_eq!(String::from_utf16(&state.text).unwrap(), "你好");
        commit(&mut page, 0, "🙂", Some(TextInputRange::Replace(1..2)));
        let state = page.TextInputState().unwrap();
        assert_eq!(state.ime_sequence, 13);
        assert_eq!(String::from_utf16(&state.text).unwrap(), "你🙂");
        let result = page.Evaluate(
            "document.getElementById('edit').addEventListener('beforeinput', e => e.preventDefault())",
            "test:ime-cancel",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        let canceled = commit(&mut page, 14, "x", None);
        assert!(canceled.default_prevented);
        assert_eq!(state.text, page.TextInputState().unwrap().text);
        assert_eq!(
            trace.calls.take(),
            [11, 12, 13, 0, 14].map(|seq| (Some(field), seq))
        );
        trace.focus.take();
        trace.finished.set(false);
        focus(&mut page, next);
        assert!(trace.finished.get());
        assert_eq!(trace.focus.take(), Some(field));
        assert_eq!(page.FocusedNodeId(), Some(next));
        drop(page);
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn textarea_inner_range_reads_visible_utf16_runs_only() {
    use super::editor_commands::{eval, with_command_page};
    crate::test_thread::run(|| {
        with_command_page(
            crate::EditingEngine::default(),
            None,
            "<!doctype html><textarea id='edit'></textarea>",
            |page| {
                eval(
                    page,
                    r"window.field=document.getElementById('edit');
                    field.focus(); field.value='a中\n🙂z\n';",
                );
                let node = id(&page.state, "edit");
                let owner = page.Document();
                let document = owner.GetDocument();
                let root = document.FindNodeById(node).unwrap();
                let expected: Vec<_> = "a中\n🙂z\n".encode_utf16().collect();
                assert_eq!(document.TextControlInnerEditorLength(root), expected.len());
                for start in 0..=expected.len() {
                    for end in start..=expected.len() {
                        assert_eq!(
                            document.TextControlInnerEditorRange(root, start..end),
                            &expected[start..end],
                            "UTF-16 range {start}..{end}"
                        );
                    }
                }
                assert!(document
                    .TextControlInnerEditorRange(root, 1..expected.len() + 1)
                    .is_empty());
            },
        );
    });
}
