//! Widget coordinates enter through PageHostInput. The parent must apply
//! the installed child's decision to the frame observed by the Selection API.
use super::{editor_commands::eval, *};
use crate::{
    page::PageHostInput, ISelectionHandleEngine, PageFrameSelection, SelectionEngine,
    SelectionHandleEngine, SelectionHandleUpdate,
};
use interaction::editor::DOMSelectionSnapshot;

#[derive(Default)]
struct Trace {
    calls: Cell<usize>,
    frame: Cell<*const PageFrameSelection>,
    override_next: Cell<Option<SelectionHandleUpdate>>,
}

struct Handles(Rc<Trace>);

impl ISelectionHandleEngine for Handles {
    fn Resolve(&self, frame: &PageFrameSelection, edit: SelectionEdit) -> SelectionHandleUpdate {
        let previous = self.0.frame.replace(std::ptr::from_ref(frame));
        if !previous.is_null() {
            assert_eq!(previous, std::ptr::from_ref(frame));
        }
        self.0.calls.set(self.0.calls.get() + 1);
        self.0
            .override_next
            .take()
            .unwrap_or_else(|| SelectionHandleEngine.Resolve(frame, edit))
    }
}

fn with_handles(test: impl FnOnce(&mut Page, &Trace)) {
    let context = crate::BrowserContext::default();
    let trace = Rc::new(Trace::default());
    let components = InteractionComponents {
        selection: Some(Box::new(SelectionEngine::new(
            Box::new(crate::SelectionModifierEngine::default()),
            Box::new(crate::SelectionGeometryEngine),
            Box::new(crate::DOMSelectionEngine),
            Box::new(crate::TextControlSelectionEngine),
            Box::new(crate::SelectionFocusEngine),
            Box::new(crate::SelectionMutationEngine),
            Box::new(crate::PointerSelectionEngine::default()),
            Box::new(Handles(trace.clone())),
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
    page.ParseDocumentSource(
        "<!doctype html><body style='margin:0;font:20px/32px monospace'><div id=field contenteditable>abcdefghijklmnop</div></body>",
    ).unwrap();
    page.RunTask().unwrap();
    page.SetActive(true).unwrap();
    eval(&mut page, "const field = document.getElementById('field'); field.focus(); window.getSelection().collapse(field.firstChild, 0)");
    page.PaintInto(
        320,
        200,
        1.,
        &mut vec![0; 320 * 200],
        PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    test(&mut page, &trace);
    drop(page);
    assert_eq!(Rc::strong_count(&trace), 1);
}

fn apply(page: &mut Page, edit: SelectionEdit) {
    page.Apply(PageHostInput::SelectionHandle(edit)).unwrap();
}

fn snapshot(page: &Page) -> Option<DOMSelectionSnapshot> {
    let document = page.MainDocument().engines.document.Handle();
    page.state
        .RootInteraction()
        .unwrap()
        .Query()
        .DOMSelectionSnapshot(&document)
}

#[test]
fn handles_use_the_same_frame_for_caret_range_and_extent_across_the_anchor() {
    crate::test_thread::run(|| {
        with_handles(|page, trace| {
            let base = (65, 14);
            let extent = (123, 14);
            let before = snapshot(page).unwrap();
            apply(page, SelectionEdit::MoveExtent(extent));
            apply(page, SelectionEdit::SelectBetween { base, extent });
            assert_eq!(trace.calls.get(), 0, "range handles start hidden");
            assert_eq!(snapshot(page), Some(before));

            apply(page, SelectionEdit::MoveCaret((24, 14)));
            let caret = snapshot(page).unwrap();
            assert_eq!(caret.anchor, caret.focus);
            assert!(caret.anchor.offset > before.anchor.offset, "{caret:?}");
            apply(page, SelectionEdit::SelectBetween { base, extent });
            let range = snapshot(page).unwrap();
            assert!(range.anchor.offset > caret.anchor.offset, "{range:?}");
            assert!(range.anchor.offset < range.focus.offset, "{range:?}");

            apply(page, SelectionEdit::MoveExtent(base));
            assert_eq!(snapshot(page), Some(range), "keep the range at coincidence");
            apply(page, SelectionEdit::MoveExtent((24, 14)));
            let backwards = snapshot(page).unwrap();
            assert_eq!(backwards.anchor, range.anchor);
            assert_eq!(backwards.focus, caret.anchor);
            assert_eq!(trace.calls.get(), 4);
        });
    });
}

#[test]
fn unchanged_and_clear_are_distinct_and_inactive_pages_skip_the_child() {
    crate::test_thread::run(|| {
        with_handles(|page, trace| {
            let initial = snapshot(page).unwrap();
            let edit = SelectionEdit::MoveCaret((92, 14));
            trace
                .override_next
                .set(Some(SelectionHandleUpdate::Unchanged));
            apply(page, edit);
            assert_eq!(trace.calls.get(), 1);
            assert_eq!(snapshot(page), Some(initial));
            page.SetActive(false).unwrap();
            apply(page, edit);
            assert_eq!(trace.calls.get(), 1);
            page.SetActive(true).unwrap();
            assert!(snapshot(page).is_some());
            trace.override_next.set(Some(SelectionHandleUpdate::Clear));
            apply(page, edit);
            assert_eq!(trace.calls.get(), 2);
            assert!(snapshot(page).is_none());
            eval(
                page,
                "if (window.getSelection().rangeCount !== 0) throw new Error('stale range')",
            );
        });
    });
}

#[test]
fn cursor_control_gestures_move_the_same_caret_as_the_widget() {
    use interaction::input_events::{
        web::{GestureDevice, Type, WebGestureEvent},
        InputEvent,
    };
    crate::test_thread::run(|| {
        with_handles(|page, trace| {
            apply(page, SelectionEdit::MoveCaret((24, 14)));
            let start = snapshot(page).unwrap();
            for (kind, x) in [
                (Type::kGestureScrollBegin, 24.),
                (Type::kGestureScrollUpdate, 90.),
                (Type::kGestureScrollEnd, 90.),
            ] {
                let mut gesture =
                    WebGestureEvent::new(kind, 0, Default::default(), GestureDevice::kTouchscreen);
                if kind == Type::kGestureScrollBegin {
                    gesture.data.scroll_begin.cursor_control = true;
                }
                let point = gfx::PointF::new(x, 14.);
                gesture.SetPositionInWidget(point);
                gesture.SetPositionInScreen(point);
                page.Dispatch(&InputEvent::Gesture(gesture)).unwrap();
            }
            let end = snapshot(page).unwrap();
            assert_eq!(trace.calls.get(), 4);
            assert_eq!(end.anchor, end.focus);
            assert!(end.anchor.offset > start.anchor.offset, "{end:?}");
        });
    });
}
