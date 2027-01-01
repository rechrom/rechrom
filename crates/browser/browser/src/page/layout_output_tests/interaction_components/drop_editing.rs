//! Exercise the renderer's actual drag target and the document under the pointer.
use super::{
    editor_commands::{eval, with_command_page},
    text_drag_data, Page,
};
use crate::{DragEditContext, DropInsertion, EditingEngine, IDragEditEngine};
use interaction::mutation::{DragOperation, DragTargetAction};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Instant};

pub(super) const HTML: &str = "<!doctype html><body style='margin:0'><div id='edit' contenteditable='true' style='width:260px;height:64px;font:20px/32px monospace'>ab</div></body>";

fn with_editor(drag: Box<dyn IDragEditEngine>, test: impl FnOnce(&mut Page)) {
    let editor = EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
        Box::new(crate::TextInputEngine::default()),
        Box::new(crate::EditorCommandEngine::default()),
        drag,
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
    );
    with_command_page(editor, None, HTML, |page| {
        page.SetSystemCursorSize(0., 0.).unwrap();
        eval(page, "window.field = document.getElementById('edit');
            field.focus();
            getSelection().collapse(field.firstChild, 0);
            window.seen = [];
            window.check = (ok, why) => { if (!ok) throw Error(why + ' ' + field.innerHTML + ' ' + JSON.stringify(seen)) };
            field.addEventListener('beforeinput', e => seen.push(e.inputType));");
        test(page);
    });
}

pub(super) fn drop_at_end(page: &mut Page, rich: bool) {
    let mut data = text_drag_data();
    if rich {
        Arc::get_mut(&mut data)
            .unwrap()
            .strings
            .push(("text/html".into(), "<b>rich</b>".into()));
    }
    let source_operations = DragOperation::Copy as u32;
    let mut drag = |action| {
        page.TargetSystemDrag(action, (56., 15.), Some((56., 15.)), 0, Instant::now())
            .unwrap()
    };
    drag(DragTargetAction::Enter {
        data,
        source_operations,
    });
    let over = drag(DragTargetAction::Update { source_operations });
    assert_eq!(over.operation, DragOperation::Copy);
    drag(DragTargetAction::Drop {
        operation: over.operation,
    });
}

#[test]
// drag_controller.cc:738-742. The plain text flavor enables smart spacing
// between the existing word and the HTML fragment.
fn rich_drop_prefers_markup_and_undo_restores_the_original_document() {
    crate::test_thread::run(|| {
        with_editor(Box::new(crate::DragEditEngine), |page| {
            eval(
                page,
                "field.addEventListener('beforeinput', e => {
                window.dropped = e.dataTransfer.getData('text/plain');
                window.ranges = e.getTargetRanges().length;
            });",
            );
            drop_at_end(page, true);
            eval(
                page,
                "check(seen.join() === 'insertFromDrop', 'beforeinput');
                check(field.textContent === 'ab rich', 'html selected');
                check(field.querySelector('b')?.textContent === ' rich', 'format');
                check(window.dropped === 'sample', 'transfer');
                check(window.ranges === 1, 'target ranges');
                check(document.execCommand('undo'), 'undo');
                check(field.innerHTML === 'ab', 'restored');
                check(document.execCommand('redo'), 'redo');
                check(field.textContent === 'ab rich', 'replayed');",
            );
        });
    });
}

#[derive(Default)]
struct Trace {
    groups: Cell<usize>,
    insertions: Cell<usize>,
}

struct Observe(Rc<Trace>);

impl IDragEditEngine for Observe {
    fn Begin(&self, _: &DragEditContext<'_>) {
        self.0.groups.set(self.0.groups.get() + 1);
    }
    fn Delete(&self, _: &DragEditContext<'_>, _: bool) -> Result<(), &'static str> {
        panic!("copy must not delete a selection")
    }
    fn Replace(
        &self,
        ctx: &DragEditContext<'_>,
        insertion: DropInsertion<'_>,
    ) -> Result<(), &'static str> {
        assert!(insertion.fragment.IsCurrent());
        assert!(Rc::ptr_eq(ctx.Document(), &insertion.fragment.document));
        assert!(insertion.plain);
        self.0.insertions.set(self.0.insertions.get() + 1);
        Ok(())
    }
}

#[test]
fn replacement_receives_live_fragment_and_cancellation_skips_the_child() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        with_editor(Box::new(Observe(trace.clone())), |page| {
            drop_at_end(page, false);
            assert_eq!(trace.groups.get(), 1);
            assert_eq!(trace.insertions.get(), 1);
            eval(
                page,
                "check(field.innerHTML === 'ab', 'no native fallback');
                field.addEventListener('beforeinput', e => e.preventDefault());",
            );
            drop_at_end(page, false);
            assert_eq!(trace.groups.get(), 2);
            assert_eq!(trace.insertions.get(), 1);
            eval(
                page,
                "check(seen.join() === 'insertFromDrop,insertFromDrop', 'canceled');
                check(field.innerHTML === 'ab', 'unmodified');
                check(!document.queryCommandEnabled('undo'), 'no history');",
            );
        });
        assert_eq!(Rc::strong_count(&trace), 1);
    });
}

#[test]
fn beforeinput_detaching_the_target_skips_replacement() {
    crate::test_thread::run(|| {
        let trace = Rc::new(Trace::default());
        with_editor(Box::new(Observe(trace.clone())), |page| {
            eval(
                page,
                "field.addEventListener('beforeinput', () => field.remove());",
            );
            drop_at_end(page, false);
            assert_eq!(trace.groups.get(), 1);
            assert_eq!(trace.insertions.get(), 0);
            eval(
                page,
                "check(seen.join() === 'insertFromDrop', 'dispatched');
                check(!field.isConnected, 'detached');",
            );
        });
    });
}

struct NoDropEditor;
impl crate::IEditingEngine for NoDropEditor {
    fn Input(
        &self,
        _: &interaction::Interaction<'_>,
        _: &interaction::mutation::InteractionDocument,
        _: &interaction::input_events::InputEvent,
    ) -> interaction::embedder::components::InputResult {
        Ok(Default::default())
    }

    fn TextInputState(
        &self,
        _: &interaction::Interaction<'_>,
        _: &interaction::mutation::InteractionDocument,
    ) -> Option<interaction::queries::TextInputState> {
        None
    }
}

#[test]
fn editor_without_drag_support_keeps_dom_delivery_without_native_insertion() {
    crate::test_thread::run(|| {
        with_command_page(NoDropEditor, None, HTML, |page| {
            page.SetSystemCursorSize(0., 0.).unwrap();
            eval(
                page,
                "window.field = document.getElementById('edit');
                window.over = 0;
                field.addEventListener('dragover', () => over++);",
            );
            let source_operations = DragOperation::Copy as u32;
            let mut drag = |action| {
                page.TargetSystemDrag(action, (56., 15.), Some((56., 15.)), 0, Instant::now())
                    .unwrap()
            };
            drag(DragTargetAction::Enter {
                data: text_drag_data(),
                source_operations,
            });
            let over = drag(DragTargetAction::Update { source_operations });
            assert_eq!(over.operation, DragOperation::None);
            drag(DragTargetAction::Leave);
            eval(
                page,
                "if (!over || field.innerHTML !== 'ab') throw Error('unexpected default');",
            );
        });
    });
}

// A host round trip preserves the source selection and the initiating
// document. Only the serialized payload crosses this boundary.
#[test]
fn moving_a_selection_deletes_and_inserts_in_one_undo_group() {
    use crate::page::{EventHandlerChromeEffect, WebLocalFrameClient, WebViewClient};
    use interaction::embedder::drag::{SystemDragRequest, SystemDragSupport};
    use interaction::input_events::{InputEvent, MouseButton, MouseEvent, MouseEventType, Offset};
    use std::cell::RefCell;
    #[derive(Default)]
    struct Host(RefCell<Option<SystemDragRequest>>);
    impl WebLocalFrameClient for Host {}
    impl WebViewClient for Host {
        fn DidEventHandlerChromeEffect(&mut self, _: EventHandlerChromeEffect) {}
        fn StartSystemDrag(&self, request: SystemDragRequest) -> SystemDragSupport {
            self.0.replace(Some(request));
            SystemDragSupport::Supported
        }
    }

    crate::test_thread::run(|| {
        let host = Rc::new(RefCell::new(Host::default()));
        with_command_page(EditingEngine::default(), Some(host.clone()), HTML, |page| {
            page.SetSystemCursorSize(0., 0.).unwrap();
            eval(page, "window.field = document.getElementById('edit');
                field.textContent = 'one two';
                field.focus();
                getSelection().setBaseAndExtent(field.firstChild, 0, field.firstChild, 3);
                window.seen = [];
                field.addEventListener('beforeinput', e => seen.push(e.inputType));
                window.check = (ok, why) => { if (!ok) throw Error(why + ' ' + field.innerHTML + ' ' + seen) };
                check(getSelection().toString() === 'one', 'initial selection');");
            for (kind, x) in [(MouseEventType::kDown, 8.), (MouseEventType::kMove, 122.)] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x, y: 15. },
                    button: MouseButton::kPrimary,
                    buttons: MouseButton::kPrimary.ButtonsMask(),
                    click_count: if kind == MouseEventType::kDown { 1 } else { 0 },
                    ..Default::default()
                }))
                .unwrap();
            }
            let request = host
                .borrow()
                .0
                .take()
                .expect("host starts the selected text drag");
            let source_operations = request.source_operations;
            let point = (122., 15.);
            let mut drag = |action| {
                page.TargetSystemDrag(action, point, Some(point), 0, Instant::now())
                    .unwrap()
            };
            drag(DragTargetAction::Enter {
                data: Arc::new(request.data),
                source_operations,
            });
            let over = drag(DragTargetAction::Update { source_operations });
            assert_eq!(over.operation, DragOperation::Move);
            drag(DragTargetAction::Drop {
                operation: over.operation,
            });
            page.EndSystemDrag(
                request.pointer_id,
                Some(point),
                Some(point),
                Instant::now(),
                over.operation,
            )
            .unwrap();
            eval(
                page,
                r"check(seen.join() === 'deleteByDrag,insertFromDrop', 'order');
                check(field.textContent.replace(/\s/g, '') === 'twoone', 'move');
                check(document.execCommand('undo'), 'undo');
                check(field.textContent === 'one two', 'one group');
                check(document.execCommand('redo'), 'redo');
                check(field.textContent.replace(/\s/g, '') === 'twoone', 'redo group');",
            );
        });
    });
}
