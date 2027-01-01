//! Exercise the replaceable selection children through a live page.
use super::{editor_commands::eval, *};
use crate::{
    ControlSelectionSource, DOMSelectionEngine, DOMSelectionQuery, FocusParams,
    FrameSelectionValue, IDOMSelectionEngine, ISelectionFocusEngine, ISelectionMutationEngine,
    ITextControlSelectionEngine, PageFrameSelection, SelectionEndpoints, SelectionEngine,
    SelectionFocusEffects, SelectionFocusEngine, SelectionFocusFrame, SelectionFocusKind,
    SelectionFocusTarget, SelectionGeometryEngine, SelectionMutation, SelectionMutationEngine,
    TextControlSelectionContext, TextControlSelectionEngine,
};
use interaction::editor::{DOMSelectionSnapshot, TextControlSelectionSnapshot};
use layout::values::SelectionState;

#[derive(Default)]
struct Trace {
    mutations: std::cell::RefCell<Vec<&'static str>>,
    keep_offsets: Cell<bool>,
    frame: Cell<*const ()>,
    bindings: Cell<usize>,
    focused: Cell<Option<(u64, SelectionFocusKind)>>,
    dom_read: Cell<Option<DOMSelectionQuery>>,
    dom_writes: Cell<usize>,
    reject: Cell<bool>,
    control_read: Cell<Option<u64>>,
    reset: Cell<Option<u64>>,
    write: Cell<
        Option<(
            u64,
            bool,
            ControlSelectionSource,
            TextControlSelectionSnapshot,
        )>,
    >,
}

struct Mutations(Rc<Trace>);

impl ISelectionMutationEngine for Mutations {
    fn AdjustEndpoints(
        &self,
        document: &dom::Document,
        mutation: &SelectionMutation,
        endpoints: &mut SelectionEndpoints,
    ) {
        let operation = match *mutation {
            SelectionMutation::CharacterData { .. } => "replace",
            SelectionMutation::SplitText { .. } => "split",
            SelectionMutation::MergeText { removed, .. } => {
                assert!(document.Node(removed).Parent().is_some());
                "merge"
            }
            SelectionMutation::RemoveNode { node } => {
                assert!(document.Node(node).Parent().is_some());
                "remove"
            }
        };
        self.0.mutations.borrow_mut().push(operation);
        if !self.0.keep_offsets.get() {
            SelectionMutationEngine.AdjustEndpoints(document, mutation, endpoints);
        }
    }
}

struct Focus(Rc<Trace>);

impl ISelectionFocusEngine for Focus {
    fn BindFrame(
        &self,
        frame: SelectionFocusFrame,
    ) -> Rc<dyn SelectionFocusEffects<FrameSelectionValue>> {
        self.0.frame.set(Rc::as_ptr(&frame.host).cast());
        self.0.bindings.set(self.0.bindings.get() + 1);
        SelectionFocusEngine.BindFrame(frame)
    }

    fn UpdateSelectionOnFocus(&self, target: &SelectionFocusTarget<'_>, params: &FocusParams) {
        assert_eq!(
            self.0.frame.get(),
            Rc::as_ptr(target.selection.Host()).cast()
        );
        assert!(Rc::ptr_eq(
            target.actions.DOMOwner(),
            target.selection.DocumentOwner()
        ));
        if target.kind == SelectionFocusKind::TextControl {
            let (id, focused, _, _) = self.0.write.get().expect("control restored before reveal");
            assert_eq!(id, target.element);
            assert!(focused);
        }
        self.0.focused.set(Some((target.element, target.kind)));
        if !self.0.reject.get() {
            SelectionFocusEngine.UpdateSelectionOnFocus(target, params);
        }
    }
}

struct Ranges(Rc<Trace>);
impl IDOMSelectionEngine for Ranges {
    fn Snapshot(
        &self,
        frame: &PageFrameSelection,
        query: DOMSelectionQuery,
    ) -> Option<DOMSelectionSnapshot> {
        self.0.dom_read.set(Some(query));
        if self.0.reject.get() {
            return None;
        }
        DOMSelectionEngine.Snapshot(frame, query)
    }
    fn SetRange(&self, frame: &PageFrameSelection, range: Option<dom::DOMStaticRange>) -> bool {
        self.0.dom_writes.set(self.0.dom_writes.get() + 1);
        !self.0.reject.get() && DOMSelectionEngine.SetRange(frame, range)
    }
    fn Text(&self, _: &PageFrameSelection) -> Vec<u16> {
        "选区".encode_utf16().collect()
    }
}

struct Controls(Rc<Trace>);
impl ITextControlSelectionEngine for Controls {
    fn DidResetControlValue(
        &self,
        document: &InteractionDocument,
        id: u64,
        selections: &SelectionState,
    ) {
        self.0.reset.set(Some(id));
        TextControlSelectionEngine.DidResetControlValue(document, id, selections);
    }
    fn Snapshot(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        self.0.control_read.set(Some(id));
        TextControlSelectionEngine.Snapshot(document, id)
    }
    fn SetSelectionRange(
        &self,
        ctx: &TextControlSelectionContext<'_>,
        range: TextControlSelectionSnapshot,
        source: ControlSelectionSource,
    ) -> bool {
        self.0.write.set(Some((
            ctx.id,
            ctx.focused_selection.is_some(),
            source,
            range,
        )));
        !self.0.reject.get() && TextControlSelectionEngine.SetSelectionRange(ctx, range, source)
    }
}

fn with_ranges(html: &str, test: impl FnOnce(&mut Page, &Trace)) {
    let context = crate::BrowserContext::default();
    let trace = Rc::new(Trace::default());
    let components = InteractionComponents {
        selection: Some(Box::new(SelectionEngine::new(
            Box::new(crate::SelectionModifierEngine::default()),
            Box::new(SelectionGeometryEngine),
            Box::new(Ranges(trace.clone())),
            Box::new(Controls(trace.clone())),
            Box::new(Focus(trace.clone())),
            Box::new(Mutations(trace.clone())),
            Box::new(crate::PointerSelectionEngine::default()),
            Box::new(crate::SelectionHandleEngine),
        ))),
        ..Default::default()
    };
    let mut config = PageConfig::new(
        &context,
        320.,
        200.,
        PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(components.into()),
        ),
    );
    config.scripts = ScriptConfig::Enabled;
    let mut page = Page::new(config).unwrap();
    crate::test_thread::InstallInteractionTextSettings(&mut page);
    page.SetSystemCursorSize(0., 0.).unwrap();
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
    test(&mut page, &trace);
    drop(page);
    assert_eq!(Rc::strong_count(&trace), 1);
}

#[test]
fn raw_and_primary_range_reads_validate_the_document_before_dispatch() {
    crate::test_thread::run(|| {
        with_ranges("<!doctype html><p id=para>abc</p>", |page, trace| {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            let node_id = id(&page.state, "para");
            let range = dom::DOMStaticRange {
                start: dom::DOMBoundaryPoint { node_id, offset: 0 },
                end: dom::DOMBoundaryPoint { node_id, offset: 1 },
            };
            trace.dom_writes.set(0);
            assert!(frame.SetDOMSelectionFromRange(Some(range)));
            trace.dom_read.set(None);
            {
                let other = Rc::new(std::cell::RefCell::new(dom::DOM::new()));
                let _write = other.borrow_mut();
                assert!(frame.Query().DOMSelectionSnapshot(&other).is_none());
                assert!(frame.Query().DOMSelectionRangeSnapshot(&other).is_none());
                assert_eq!(trace.dom_read.get(), None);
            }
            assert!(frame.Query().DOMSelectionSnapshot(&document).is_some());
            assert_eq!(trace.dom_read.take(), Some(DOMSelectionQuery::Endpoints));
            let read = frame.Query().DOMSelectionRangeSnapshot(&document).unwrap();
            assert_eq!((read.anchor, read.focus), (range.start, range.end));
            assert_eq!(trace.dom_read.take(), Some(DOMSelectionQuery::PrimaryRange));
            assert_eq!(
                frame.Query().DOMSelectionText(),
                "选区".encode_utf16().collect::<Vec<_>>()
            );
            trace.reject.set(true);
            assert!(!frame.SetDOMSelectionFromRange(None));
            assert!(frame.Query().DOMSelectionRangeSnapshot(&document).is_none());
            trace.reject.set(false);
            assert_eq!(
                frame.Query().DOMSelectionRangeSnapshot(&document),
                Some(read)
            );
            assert!(frame.SetDOMSelectionFromRange(None));
            assert_eq!(trace.dom_writes.get(), 3);
            assert!(frame.Query().DOMSelectionSnapshot(&document).is_none());
        });
    });
}

#[test]
fn focus_restores_the_injected_controls_backward_utf16_selection() {
    crate::test_thread::run(|| {
        with_ranges(
            "<!doctype html><textarea id=field>A&#x1f600;B</textarea>",
            |page, trace| {
                let field = id(&page.state, "field");
                let range = TextControlSelectionSnapshot {
                    start: 1,
                    end: 3,
                    backward: true,
                };
                eval(
                    page,
                    "window.field = document.getElementById('field');
                field.setSelectionRange(1,3,'backward');",
                );
                assert_eq!(
                    trace.write.take(),
                    Some((field, false, ControlSelectionSource::Binding, range))
                );
                trace.control_read.set(None);
                eval(page, "field.focus()");
                assert_eq!(
                    trace.focused.take(),
                    Some((field, SelectionFocusKind::TextControl))
                );
                assert_eq!(trace.control_read.take(), Some(field));
                assert_eq!(
                    trace.write.take(),
                    Some((field, true, ControlSelectionSource::Binding, range))
                );
                eval(
                    page,
                    "if (field.selectionStart !== 1 || field.selectionEnd !== 3 ||
                field.selectionDirection !== 'backward') throw Error('lost direction');",
                );
                let frame = page.state.RootInteraction().unwrap();
                let document = page.MainDocument().engines.document.Handle();
                trace.reject.set(true);
                assert!(!frame.SetTextControlSelectionRange(&document, field, 0, 1, false));
                assert_eq!(
                    frame.Query().TextControlSelectionSnapshot(&document, field),
                    Some(range)
                );
            },
        );
    });
}

#[test]
fn document_focus_reuses_the_frame_and_keeps_ordinary_elements_out_of_control_restore() {
    crate::test_thread::run(|| {
        with_ranges(
            "<!doctype html><button id=go>Go</button><input id=field value=abc>",
            |page, trace| {
                let go = id(&page.state, "go");
                let field = id(&page.state, "field");
                let bindings = trace.bindings.get();
                assert!(bindings > 0);
                trace.write.take();
                eval(page, "document.getElementById('go').focus()");
                assert_eq!(
                    trace.focused.take(),
                    Some((go, SelectionFocusKind::Element))
                );
                assert!(trace.write.take().is_none());

                eval(page, "document.getElementById('field').focus()");
                assert_eq!(
                    trace.focused.take(),
                    Some((field, SelectionFocusKind::TextControl))
                );
                assert_eq!(trace.write.take().unwrap().0, field);
                assert_eq!(trace.bindings.get(), bindings);
            },
        );
    });
}

#[test]
fn text_edits_follow_the_explicit_range_and_removal_stays_silent() {
    crate::test_thread::run(|| {
        with_ranges("<!doctype html><p id=p>abcdef</p>", |page, trace| {
            eval(
                page,
                r#"
                var p = document.getElementById('p'), text = p.firstChild;
                var s = window.getSelection(), changes = 0;
                document.addEventListener('selectionchange', () => changes++);
                s.collapse(text, 5);
            "#,
            );
            page.RunTask().unwrap();
            trace.mutations.borrow_mut().clear();
            eval(
                page,
                r#"
                changes = 0;
                text.replaceData(0, 2, 'x');
                var tail = text.splitText(2);
                if (s.anchorNode !== tail || s.anchorOffset !== 2)
                    throw Error('split endpoint');
                p.normalize();
                var range = s.getRangeAt(0);
                if (s.anchorNode !== text || s.anchorOffset !== 4 ||
                    range.startContainer !== text || range.startOffset !== 4)
                    throw Error('merged range');
                if (changes) throw Error('synchronous selectionchange');
            "#,
            );
            let calls = trace.mutations.take();
            assert!(calls.starts_with(&["replace", "split"]), "{calls:?}");
            assert!(calls.ends_with(&["merge", "remove"]), "{calls:?}");
            page.RunTask().unwrap();
            eval(
                page,
                r#"
                if (changes !== 1) throw Error('uncoalesced selectionchange ' + changes);
                changes = 0;
                p.removeChild(text);
                if (s.anchorNode !== p || s.anchorOffset !== 0)
                    throw Error('detached endpoint');
            "#,
            );
            assert_eq!(trace.mutations.take(), ["remove"]);
            page.RunTask().unwrap();
            eval(
                page,
                "if (changes) throw Error('removal posted a text event')",
            );
        });
    });
}

#[test]
fn mutation_child_can_keep_offsets_and_is_skipped_without_a_selection() {
    crate::test_thread::run(|| {
        with_ranges("<!doctype html><p id=p>abcdef</p>", |page, trace| {
            eval(
                page,
                r#"
                var text = document.getElementById('p').firstChild, s = window.getSelection();
                s.removeAllRanges();
            "#,
            );
            trace.mutations.borrow_mut().clear();
            eval(page, "text.replaceData(0, 1, 'x')");
            assert!(trace.mutations.borrow().is_empty());
            eval(page, "s.collapse(text, 3)");
            page.RunTask().unwrap();
            trace.keep_offsets.set(true);
            eval(
                page,
                r#"
                var changes = 0;
                document.addEventListener('selectionchange', () => changes++);
                text.replaceData(0, 1, '😀');
                if (s.focusOffset !== 3 || s.getRangeAt(0).startOffset !== 3)
                    throw Error('native offset adjustment ran after the installed child');
            "#,
            );
            assert_eq!(trace.mutations.take(), ["replace"]);
            page.RunTask().unwrap();
            eval(page, "if (changes) throw Error('unchanged selection')");
        });
    });
}

#[test]
fn reset_and_spin_default_reach_the_installed_control_child() {
    use interaction::events::MouseEvent;
    crate::test_thread::run(|| {
        with_ranges("<!doctype html><form id=owner><input id=text value='A&#x1F600;'></form><input id=amount type=number value=12>", |page,trace| {
            let text=id(&page.state,"text");
            let amount=id(&page.state,"amount");
            eval(page,"document.getElementById('text').value = 'edited';
                document.getElementById('owner').reset();");
            assert_eq!(trace.reset.take(),Some(text));
            let frame=page.state.RootInteraction().unwrap();
            let document=page.MainDocument().engines.document.Handle();
            let read=frame.Query().TextControlSelectionSnapshot(&document,text).unwrap();
            assert_eq!((read.start,read.end),(3,3));
            let spin={
                let owner=document.borrow();
                let doc=owner.GetDocument();
                let index=doc.FindNodeById(amount).unwrap();
                doc.Node(doc.TextFieldSpinButton(index).unwrap()).Id()
            };
            let clock=frame.Query().EventClock();
            for kind in ["mousedown","mouseup"] {
                let event=MouseEvent::CreateFromScript(None,kind,&Default::default(),clock.as_ref(),Default::default());
                frame.DispatchNativeDOMEvent(EventRef::new(event),spin,&document);
            }
            let (control,_,source,_)=trace.write.take().expect("spin selection");
            assert_eq!((control,source),(amount,ControlSelectionSource::DefaultAction));
        });
    });
}
