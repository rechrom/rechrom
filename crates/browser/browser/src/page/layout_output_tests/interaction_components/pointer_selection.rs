//! The event managers must use the pointer child installed in SelectionEngine.
use super::{editor_commands::eval, *};
use crate::{
    FrameMouseSelection, FrameSelectionValue, IPointerSelectionEngine, MouseEventWithSelectionHit,
    PointerHitResult, PointerSelectionEngine, SelectionControllerState, SelectionEngine,
    SelectionGeometryEngine, WebInputEventResult,
};
use interaction::input_events::{
    web::{GestureDevice, Type, WebGestureEvent},
    InputEvent, MouseButton, MouseEvent, MouseEventType, Offset,
};
use std::cell::RefCell;

#[derive(Default)]
struct Trace {
    consume: Cell<bool>,
    refuse_commit: Cell<bool>,
    hold_extent: Cell<bool>,
    non_directional: Cell<bool>,
    collapse_word: Cell<bool>,
    calls: RefCell<Vec<(&'static str, *const SelectionControllerState)>>,
}

impl Trace {
    fn record(&self, name: &'static str, state: &SelectionControllerState) {
        self.calls
            .borrow_mut()
            .push((name, std::ptr::from_ref(state)));
    }
}

struct Ranges(Rc<Trace>);
impl crate::IPointerSelectionRangeEngine for Ranges {
    fn Expand(
        &self,
        frame: &FrameMouseSelection<'_>,
        node: &crate::EventTargetRef,
        selection: crate::FrameFlatSelection,
        expansion: crate::PointerSelectionExpansion,
    ) -> crate::FrameFlatSelection {
        use crate::PointerSelectionExpansion::*;
        let name = match expansion {
            Word { .. } => "word",
            Paragraph => "paragraph",
            UserSelectAll => "user_select_all",
        };
        self.0.record(name, &frame.positions.selection);
        if self.0.collapse_word.get() && matches!(expansion, Word { .. }) {
            // A caret at the word's end must stay before the space, even
            // when the platform requests trailing whitespace for ranges.
            let caret = frame.Collapse(&selection.End().expect("end of word"));
            return crate::PointerSelectionRangeEngine.Expand(
                frame,
                node,
                caret,
                Word {
                    append_whitespace: true,
                },
            );
        }
        crate::PointerSelectionRangeEngine.Expand(frame, node, selection, expansion)
    }

    fn AdjustPosition(
        &self,
        frame: &FrameMouseSelection<'_>,
        node: &crate::EventTargetRef,
        selection: &crate::FrameFlatSelection,
        position: Option<crate::FrameSelectionPosition>,
    ) -> Option<crate::FrameSelectionPosition> {
        self.0.record("adjust", &frame.positions.selection);
        crate::PointerSelectionRangeEngine.AdjustPosition(frame, node, selection, position)
    }

    fn Extend(
        &self,
        frame: &FrameMouseSelection<'_>,
        selection: crate::FrameFlatSelection,
        position: &crate::FrameSelectionPosition,
        granularity: crate::TextGranularity,
        direction: crate::PointerSelectionExtension,
    ) -> crate::FrameFlatSelection {
        self.0.record("extend", &frame.positions.selection);
        if self.0.hold_extent.get() {
            return selection;
        }
        let direction = if self.0.non_directional.get() {
            crate::PointerSelectionExtension::NonDirectional
        } else {
            direction
        };
        crate::PointerSelectionRangeEngine.Extend(
            frame,
            selection,
            position,
            granularity,
            direction,
        )
    }
}

struct Commit(Rc<Trace>);
impl crate::IPointerSelectionCommitEngine for Commit {
    fn Commit(
        &self,
        frame: &FrameMouseSelection<'_>,
        selection: &crate::FrameFlatSelection,
        action: crate::PointerSelectionCommit,
    ) {
        use crate::PointerSelectionCommit::*;
        let name = match action {
            Place(options) if options.should_show_handle => "touch_place",
            Place(_) => "place",
            Drag(_) => "drag",
            EndTyping => "end_typing",
        };
        self.0.record(name, &frame.positions.selection);
        if !self.0.refuse_commit.get() {
            crate::PointerSelectionCommitEngine.Commit(frame, selection, action);
        }
    }
}

struct Pointer(Rc<Trace>, PointerSelectionEngine);
impl IPointerSelectionEngine for Pointer {
    fn InitializeSelectionState(&self, frame: &FrameMouseSelection<'_>) {
        self.0
            .record("InitializeSelectionState", &frame.positions.selection);
        self.1.InitializeSelectionState(frame)
    }
    fn NotifySelectionChanged(
        &self,
        state: &SelectionControllerState,
        value: &FrameSelectionValue,
    ) {
        let name = match value.0 {
            None => "clear",
            Some(s) if s.anchor == s.focus => "caret",
            Some(_) => "range",
        };
        self.0.record(name, state);
        self.1.NotifySelectionChanged(state, value);
    }
    fn HasExtendedSelection(&self, frame: &FrameMouseSelection<'_>) -> bool {
        self.0
            .record("HasExtendedSelection", &frame.positions.selection);
        self.1.HasExtendedSelection(frame)
    }
    fn HandleMousePressEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
    ) -> bool {
        self.0
            .record("HandleMousePressEvent", &frame.positions.selection);
        if self.0.consume.get() {
            return true;
        }
        self.1.HandleMousePressEvent(frame, event)
    }
    fn HandleMouseDraggedEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
        mouse_down: (f64, f64),
    ) -> WebInputEventResult {
        self.0
            .record("HandleMouseDraggedEvent", &frame.positions.selection);
        self.1.HandleMouseDraggedEvent(frame, event, mouse_down)
    }
    fn HandleMouseReleaseEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
        drag_start: (f64, f64),
    ) -> bool {
        self.0
            .record("HandleMouseReleaseEvent", &frame.positions.selection);
        self.1.HandleMouseReleaseEvent(frame, event, drag_start)
    }
    fn UpdateSelectionForMouseDragInRootFrame(
        &self,
        frame: &FrameMouseSelection<'_>,
        root_position: (f64, f64),
        has_content_layout: bool,
    ) {
        self.0.record(
            "UpdateSelectionForMouseDragInRootFrame",
            &frame.positions.selection,
        );
        self.1
            .UpdateSelectionForMouseDragInRootFrame(frame, root_position, has_content_layout)
    }
    fn PassMousePressEventToSubframe(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
    ) {
        self.0
            .record("PassMousePressEventToSubframe", &frame.positions.selection);
        self.1.PassMousePressEventToSubframe(frame, event)
    }
    fn UpdateSelectionForContextMenuEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: crate::SelectionContextMenuEvent,
        hit: &PointerHitResult,
        position: (f64, f64),
    ) {
        self.0.record("contextmenu", &frame.positions.selection);
        if !self.0.consume.get() {
            self.1
                .UpdateSelectionForContextMenuEvent(frame, event, hit, position);
        }
    }
    fn HandleGestureLongPress(
        &self,
        frame: &FrameMouseSelection<'_>,
        hit: &PointerHitResult,
        long_press_link_select_text: bool,
    ) -> bool {
        self.0
            .record("HandleGestureLongPress", &frame.positions.selection);
        self.1
            .HandleGestureLongPress(frame, hit, long_press_link_select_text)
    }
    fn HandleGestureTwoFingerTap(&self, frame: &FrameMouseSelection<'_>, hit: &PointerHitResult) {
        self.0
            .record("HandleGestureTwoFingerTap", &frame.positions.selection);
        self.1.HandleGestureTwoFingerTap(frame, hit)
    }
}

fn with_pointer(test: impl FnOnce(&mut Page, &Trace)) {
    let context = crate::BrowserContext::default();
    let trace = Rc::new(Trace::default());
    let components = InteractionComponents {
        selection: Some(Box::new(SelectionEngine::new(
            Box::new(crate::SelectionModifierEngine::default()),
            Box::new(SelectionGeometryEngine),
            Box::new(crate::DOMSelectionEngine),
            Box::new(crate::TextControlSelectionEngine),
            Box::new(crate::SelectionFocusEngine),
            Box::new(crate::SelectionMutationEngine),
            Box::new(Pointer(
                trace.clone(),
                PointerSelectionEngine::new(
                    Box::new(Ranges(trace.clone())),
                    Box::new(Commit(trace.clone())),
                ),
            )),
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
    load(&mut page);
    page.SetActive(true).unwrap();
    trace.calls.borrow_mut().clear();
    test(&mut page, &trace);
    drop(page);
    assert_eq!(Rc::strong_count(&trace), 1);
}

fn load(page: &mut Page) {
    page.ParseDocumentSource(
        "<!doctype html><body style='margin:0;font:20px/32px monospace'>hello world</body>",
    )
    .unwrap();
    page.RunTask().unwrap();
    paint(page);
}

fn paint(page: &mut Page) {
    page.PaintInto(
        320,
        200,
        1.,
        &mut vec![0; 320 * 200],
        PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
}

fn mouse(page: &mut Page, kind: MouseEventType, x: f64) {
    mouse_with_shift(page, kind, x, false);
}

fn mouse_with_shift(page: &mut Page, kind: MouseEventType, x: f64, shift: bool) {
    mouse_with_click_count(
        page,
        kind,
        x,
        shift,
        i32::from(kind != MouseEventType::kMove),
    );
}

fn mouse_with_click_count(
    page: &mut Page,
    kind: MouseEventType,
    x: f64,
    shift: bool,
    click_count: i32,
) {
    page.Dispatch(&InputEvent::Mouse(MouseEvent {
        r#type: kind,
        position: Offset { x, y: 14. },
        button: if kind == MouseEventType::kMove {
            MouseButton::kNone
        } else {
            MouseButton::kPrimary
        },
        buttons: if kind == MouseEventType::kUp {
            0
        } else {
            MouseButton::kPrimary.ButtonsMask()
        },
        click_count,
        modifiers: interaction::input_events::EventModifiers {
            shift,
            ..Default::default()
        },
        ..Default::default()
    }))
    .unwrap();
}

fn gesture(page: &mut Page, kind: Type) {
    let mut event = WebGestureEvent::new(kind, 0, Default::default(), GestureDevice::kTouchscreen);
    let point = gfx::PointF::new(14., 14.);
    event.SetPositionInWidget(point);
    event.SetPositionInScreen(point);
    page.Dispatch(&InputEvent::Gesture(event)).unwrap();
}

#[test]
fn pointer_capture_follows_the_active_manager_and_removed_target() {
    crate::test_thread::run(|| {
        with_pointer(|page, _| {
            eval(page, "document.body.id = 'owner';
                const captureNode = document.createElement('span');
                captureNode.id = 'capture';
                document.body.appendChild(captureNode);");
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            let target = id(&page.state, "capture");
            let owner = id(&page.state, "owner");
            const MOUSE: i32 = 1;
            mouse(page, MouseEventType::kDown, 14.);
            frame.SetPointerCapture(&document, MOUSE, target).unwrap();
            assert!(frame.Query().HasPointerCapture(&document, MOUSE, target));
            // Rebuild the viewport between input turns. The Document and
            // its pointer manager still own the active capture.
            page.Apply(crate::page::PageHostInput::ResizeViewport(360., 200., 1.))
                .unwrap();
            page.RunTask().unwrap();
            page.PaintInto(360, 200, 1., &mut vec![0; 360 * 200], PixelFormat::Rgba8888, 360)
                .unwrap();
            assert!(frame.Query().HasPointerCapture(&document, MOUSE, target));
            mouse(page, MouseEventType::kMove, 25.);
            assert!(frame.Query().HasPointerCapture(&document, MOUSE, target));
            eval(page, "captureNode.remove()");
            assert!(!frame.Query().HasPointerCapture(&document, MOUSE, target));
            frame.SetPointerCapture(&document, MOUSE, owner).unwrap();
            assert!(frame.Query().HasPointerCapture(&document, MOUSE, owner));
            frame.ReleasePointerCapture(&document, MOUSE, owner).unwrap();
            assert!(!frame.Query().HasPointerCapture(&document, MOUSE, owner));
            frame.SetPointerCapture(&document, MOUSE, owner).unwrap();
            load(page);
            eval(page, "document.body.id = 'owner'");
            let next_owner = id(&page.state, "owner");
            let next = page.state.RootInteraction().unwrap();
            let next_document = page.MainDocument().engines.document.Handle();
            assert!(!next.Query().HasPointerCapture(&next_document, MOUSE, next_owner));
            mouse(page, MouseEventType::kUp, 25.);
        });
    });
}

#[test]
fn mouse_drag_and_release_use_the_installed_child_and_one_frame_state() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            mouse(page, MouseEventType::kDown, 14.);
            mouse(page, MouseEventType::kMove, 60.);
            mouse(page, MouseEventType::kMove, 92.);
            mouse(page, MouseEventType::kUp, 92.);
            let calls = trace.calls.take();
            let index = |name| {
                calls
                    .iter()
                    .position(|(op, _)| *op == name)
                    .unwrap_or_else(|| panic!("missing {name} in {calls:?}"))
            };
            let press = index("HandleMousePressEvent");
            let drag = index("HandleMouseDraggedEvent");
            let release = index("HandleMouseReleaseEvent");
            assert!(press < index("place") && index("place") < drag);
            assert!(drag < index("drag") && index("drag") < release);
            assert!(index("adjust") < index("extend") && index("extend") < release);
            assert!(
                calls[drag..].iter().any(|(op, _)| *op == "range"),
                "{calls:?}"
            );
            assert!(calls.iter().all(|(_, state)| *state == calls[press].1));
            let frame = page.state.RootInteraction().unwrap();
            assert!(!frame.Query().DOMSelectionText().is_empty());
        });
    });
}

#[test]
fn consumed_press_skips_native_caret_and_gestures_reuse_the_pointer_child() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            trace.consume.set(true);
            mouse(page, MouseEventType::kDown, 14.);
            let document = page.MainDocument().engines.document.Handle();
            assert!(page
                .state
                .RootInteraction()
                .unwrap()
                .Query()
                .DOMSelectionSnapshot(&document)
                .is_none());
            mouse(page, MouseEventType::kUp, 14.);
            trace.consume.set(false);
            gesture(page, Type::kGestureLongPress);
            gesture(page, Type::kGestureTwoFingerTap);
            let calls = trace.calls.take();
            for name in [
                "HandleMousePressEvent",
                "HandleGestureLongPress",
                "HandleGestureTwoFingerTap",
            ] {
                assert!(
                    calls.iter().any(|(op, _)| *op == name),
                    "{name} in {calls:?}"
                );
            }
            assert!(calls.iter().all(|(_, state)| *state == calls[0].1));
        });
    });
}

#[test]
fn script_selection_changes_notify_the_same_child_without_a_mouse_turn() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            eval(
                page,
                "window.getSelection().collapse(document.body.firstChild, 2)",
            );
            let caret = trace.calls.take();
            assert!(caret.iter().any(|(op, _)| *op == "caret"), "{caret:?}");
            eval(page, "window.getSelection().removeAllRanges()");
            let clear = trace.calls.take();
            assert!(clear.iter().any(|(op, _)| *op == "clear"), "{clear:?}");
            mouse(page, MouseEventType::kDown, 14.);
            mouse(page, MouseEventType::kUp, 14.);
            let mouse_calls = trace.calls.take();
            let (_, controller) = mouse_calls
                .iter()
                .find(|(op, _)| *op == "HandleMousePressEvent")
                .unwrap();
            assert!(caret
                .iter()
                .chain(&clear)
                .all(|(_, state)| state == controller));
        });
    });
}

#[test]
fn selection_autoscroll_reuses_the_drag_controller_on_the_animation_turn() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            eval(page, "document.body.style.height = '1600px'");
            paint(page);
            mouse(page, MouseEventType::kDown, 14.);
            mouse(page, MouseEventType::kMove, 60.);
            mouse(page, MouseEventType::kMove, 92.);
            let drag = trace.calls.take();
            let (_, state) = drag
                .iter()
                .find(|(op, _)| *op == "HandleMouseDraggedEvent")
                .unwrap();
            let frame = page
                .state
                .InteractionEngine()
                .unwrap()
                .AutoscrollAnimationFrame()
                .expect("selection drag starts autoscroll");
            page.state
                .WithFrameTurn(frame, |engine, document, script| {
                    engine.Apply(
                        frame,
                        InteractionMutation::SelectionAutoscroll(
                            interaction::events::TimeTicks::FromInternalValue(16000),
                        ),
                        interaction::mutation::TurnScope::Document(document).WithScript(script),
                    )
                })
                .unwrap()
                .unwrap();
            let animation = trace.calls.take();
            assert!(
                animation.contains(&("UpdateSelectionForMouseDragInRootFrame", *state)),
                "{animation:?}"
            );
            mouse(page, MouseEventType::kUp, 92.);
            assert!(page
                .state
                .InteractionEngine()
                .unwrap()
                .AutoscrollAnimationFrame()
                .is_none());
        });
    });
}

#[test]
fn pressing_an_iframe_notifies_the_parent_before_the_child_handles_the_press() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            page.Navigate("data:text/html,%3Cbody%20style=%22margin:0%22%3E%3Ciframe%20srcdoc=%22child%22%3E%3C/iframe%3E").unwrap();
            for _ in 0..100 {
                page.RunTask().unwrap();
                if !page.IsLoading() && page.state.FrameTree().FramesInTreeOrder().len() == 2 {
                    break;
                }
            }
            assert_eq!(page.state.FrameTree().FramesInTreeOrder().len(), 2);
            paint(page);
            trace.calls.borrow_mut().clear();
            mouse(page, MouseEventType::kDown, 14.);
            let calls = trace.calls.take();
            let index = |name| {
                calls
                    .iter()
                    .position(|(op, _)| *op == name)
                    .unwrap_or_else(|| panic!("missing {name} in {calls:?}"))
            };
            let parent = index("PassMousePressEventToSubframe");
            let child = index("HandleMousePressEvent");
            assert!(parent < child);
            assert_ne!(calls[parent].1, calls[child].1);
            mouse(page, MouseEventType::kUp, 14.);
        });
    });
}

#[test]
fn canceling_selectstart_keeps_the_range_written_by_the_listener() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            eval(
                page,
                r#"
                document.addEventListener('selectstart', event => {
                    event.preventDefault();
                    const text = document.body.firstChild;
                    const range = document.createRange();
                    range.setStart(text, 6);
                    range.setEnd(text, 11);
                    const selection = window.getSelection();
                    selection.removeAllRanges();
                    selection.addRange(range);
                }, { once: true });
            "#,
            );
            mouse(page, MouseEventType::kDown, 14.);
            let calls = trace.calls.take();
            let press = calls
                .iter()
                .position(|(op, _)| *op == "HandleMousePressEvent")
                .unwrap();
            assert!(
                calls[press + 1..].contains(&("range", calls[press].1)),
                "{calls:?}"
            );
            assert!(!calls.iter().any(|(name, _)| *name == "place"), "{calls:?}");
            eval(page, "if (window.getSelection().toString() !== 'world') throw new Error('listener range lost')");
            mouse(page, MouseEventType::kUp, 14.);
        });
    });
}

#[test]
fn pointer_commit_can_decline_mouse_and_touch_without_a_second_write() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            trace.refuse_commit.set(true);
            mouse(page, MouseEventType::kDown, 14.);
            mouse(page, MouseEventType::kUp, 14.);
            gesture(page, Type::kGestureLongPress);
            gesture(page, Type::kGestureTwoFingerTap);
            let calls = trace.calls.take();
            assert!(calls.iter().any(|(name, _)| *name == "place"), "{calls:?}");
            assert!(
                calls
                    .iter()
                    .filter(|(name, _)| *name == "touch_place")
                    .count()
                    >= 2,
                "{calls:?}"
            );
            eval(
                page,
                "if (window.getSelection().rangeCount) throw Error('unexpected pointer write')",
            );
            trace.refuse_commit.set(false);
            mouse(page, MouseEventType::kDown, 14.);
            trace.refuse_commit.set(true);
            mouse(page, MouseEventType::kMove, 60.);
            mouse(page, MouseEventType::kMove, 92.);
            mouse(page, MouseEventType::kUp, 92.);
            let calls = trace.calls.take();
            assert!(calls.iter().any(|(name, _)| *name == "drag"), "{calls:?}");
            eval(page, "const s=window.getSelection(); if (!s.rangeCount || !s.isCollapsed) throw Error('unexpected drag write')");
        });
    });
}

#[test]
fn releasing_inside_a_range_routes_end_typing_through_the_installed_commit() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            eval(
                page,
                "const t=document.body.firstChild; window.getSelection().setBaseAndExtent(t,0,t,5)",
            );
            paint(page);
            trace.refuse_commit.set(true);
            mouse(page, MouseEventType::kDown, 14.);
            mouse(page, MouseEventType::kUp, 14.);
            let calls = trace.calls.take();
            assert!(
                calls.iter().any(|(name, _)| *name == "end_typing"),
                "{calls:?}"
            );
            eval(
                page,
                "if (window.getSelection().toString() !== 'hello') throw Error('release fallback')",
            );
        });
    });
}

#[test]
fn replacing_range_extension_keeps_the_caret_until_shift_click_is_allowed() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            mouse(page, MouseEventType::kDown, 14.);
            mouse(page, MouseEventType::kUp, 14.);
            eval(
                page,
                "window.sel=window.getSelection(); window.anchor=sel.anchorOffset;",
            );
            trace.calls.borrow_mut().clear();
            trace.hold_extent.set(true);
            mouse_with_shift(page, MouseEventType::kDown, 92., true);
            mouse_with_shift(page, MouseEventType::kUp, 92., true);
            let calls = trace.calls.take();
            let actions: Vec<_> = calls
                .iter()
                .map(|(name, _)| *name)
                .filter(|name| matches!(*name, "adjust" | "extend" | "place"))
                .collect();
            assert_eq!(actions, ["adjust", "extend", "place"], "{calls:?}");
            eval(page,"if (!sel.isCollapsed || sel.focusOffset !== anchor) throw Error('extension fallback')");
            trace.hold_extent.set(false);
            mouse_with_shift(page, MouseEventType::kDown, 92., true);
            mouse_with_shift(page, MouseEventType::kUp, 92., true);
            eval(page,"if (sel.isCollapsed || sel.anchorOffset !== anchor) throw Error('shift extension')");
        });
    });
}

#[test]
fn long_press_publishes_the_range_childs_caret_without_appending_a_space() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            trace.collapse_word.set(true);
            gesture(page, Type::kGestureLongPress);
            let calls = trace.calls.take();
            let word = calls
                .iter()
                .position(|(name, _)| *name == "word")
                .expect("word proposal");
            assert!(
                calls[word + 1..].contains(&("touch_place", calls[word].1)),
                "{calls:?}"
            );
            eval(page,"const s = window.getSelection();
                if (!s.isCollapsed || s.focusOffset !== 5) throw Error('unexpected word end '+s.focusOffset)");
        });
    });
}

fn context_menu(page: &mut Page, x: f64) {
    page.Dispatch(&InputEvent::Mouse(MouseEvent {
        r#type: MouseEventType::kContextMenu,
        position: Offset { x, y: 14. },
        button: MouseButton::kSecondary,
        click_count: 1,
        ..Default::default()
    }))
    .unwrap();
}

fn mac_context_clicks(page: &mut Page) {
    page.Apply(crate::page::PageHostInput::InteractionTextSettings {
        editing_behavior: interaction::embedder::editing::EditingBehaviorType::Mac,
        ui_locale: c"en-US".to_owned(),
        smart_insert_delete_enabled: true,
    })
    .unwrap();
}

#[test]
fn context_menu_targets_the_installed_pointer_policy_after_listeners() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            mac_context_clicks(page);
            eval(
                page,
                "window.menus=0;
                document.addEventListener('contextmenu', e => { menus++; });",
            );
            trace.consume.set(true);
            context_menu(page, 14.);
            let calls = trace.calls.take();
            assert_eq!(
                calls
                    .iter()
                    .filter(|(name, _)| *name == "contextmenu")
                    .count(),
                1,
                "{calls:?}"
            );
            eval(page, "if (menus!==1 || window.getSelection().rangeCount) throw Error('context fallback '+menus)");
            trace.consume.set(false);
            context_menu(page, 14.);
            let calls = trace.calls.take();
            let i = calls
                .iter()
                .position(|(name, _)| *name == "contextmenu")
                .expect("context menu");
            assert!(calls[i + 1..].contains(&("word", calls[i].1)), "{calls:?}");
            eval(page, "if (menus!==2 || window.getSelection().toString()!=='hello') throw Error('context word '+window.getSelection().toString())");
        });
    });
}

#[test]
fn canceling_context_menu_preserves_listener_selection_and_skips_the_child() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            mac_context_clicks(page);
            eval(
                page,
                "document.addEventListener('contextmenu', e => {
                e.preventDefault();
                const text = document.body.firstChild;
                window.getSelection().setBaseAndExtent(text,6,text,11);
            }, {once:true});",
            );
            context_menu(page, 14.);
            let calls = trace.calls.take();
            assert!(
                !calls.iter().any(|(name, _)| *name == "contextmenu"),
                "{calls:?}"
            );
            eval(page, "if (window.getSelection().toString()!=='world') throw Error('listener selection lost')");
        });
    });
}

#[test]
fn secondary_button_reaches_context_selection_once_and_respects_unix_behavior() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            page.Apply(crate::page::PageHostInput::InteractionTextSettings {
                editing_behavior: interaction::embedder::editing::EditingBehaviorType::Unix,
                ui_locale: c"en-US".to_owned(),
                smart_insert_delete_enabled: false,
            })
            .unwrap();
            for kind in [MouseEventType::kDown, MouseEventType::kUp] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 14., y: 14. },
                    button: MouseButton::kSecondary,
                    buttons: if kind == MouseEventType::kDown {
                        MouseButton::kSecondary.ButtonsMask()
                    } else {
                        0
                    },
                    click_count: 1,
                    ..Default::default()
                }))
                .unwrap();
            }
            let calls = trace.calls.take();
            assert_eq!(
                calls
                    .iter()
                    .filter(|(name, _)| *name == "contextmenu")
                    .count(),
                1,
                "{calls:?}"
            );
            assert!(!calls.iter().any(|(name, _)| *name == "word"), "{calls:?}");
            eval(
                page,
                "if (window.getSelection().toString()) throw Error('unexpected context word')",
            );
        });
    });
}

#[test]
fn reversing_a_drag_keeps_the_anchor_and_orders_the_visible_range() {
    crate::test_thread::run(|| {
        with_pointer(|page, _| {
            mouse(page, MouseEventType::kDown, 60.);
            mouse(page, MouseEventType::kMove, 72.);
            mouse(page, MouseEventType::kMove, 108.);
            eval(
                page,
                r#"
                const selection = window.getSelection();
                const anchor = selection.anchorOffset;
                if (selection.focusOffset <= anchor) throw Error('forward drag');
            "#,
            );
            mouse(page, MouseEventType::kMove, 14.);
            mouse(page, MouseEventType::kUp, 14.);
            eval(
                page,
                r#"
                if (selection.anchorOffset !== anchor || selection.focusOffset >= anchor)
                    throw Error('backward drag');
                const text = document.body.firstChild.data;
                if (selection.toString() !== text.slice(selection.focusOffset, anchor))
                    throw Error('range order');
            "#,
            );
        });
    });
}

#[test]
fn replacing_the_text_during_selectstart_discards_the_stale_caret() {
    crate::test_thread::run(|| {
        with_pointer(|page, _| {
            eval(
                page,
                r#"
                const oldText = document.body.firstChild;
                document.addEventListener('selectstart', () => {
                    if (document.body.firstChild === oldText)
                        document.body.textContent = 'replacement';
                });
            "#,
            );
            mouse(page, MouseEventType::kDown, 14.);
            eval(
                page,
                r#"
                if (oldText === document.body.firstChild || window.getSelection().rangeCount)
                    throw Error('stale selection after selectstart');
            "#,
            );
            mouse(page, MouseEventType::kUp, 14.);
            paint(page);
            mouse(page, MouseEventType::kDown, 60.);
            mouse(page, MouseEventType::kUp, 60.);
            eval(
                page,
                r#"
                const current = window.getSelection();
                if (!current.isCollapsed || current.anchorNode !== document.body.firstChild)
                    throw Error('missing replacement caret');
            "#,
            );
        });
    });
}

// Use positions inside each word, even when the test host substitutes
// a different monospace font. Drop the layout scope before input.
fn word_points(page: &Page) -> (f64, f64) {
    let mut heap = foundation::LayoutHeapScope::new();
    heap.DeferCollection();
    let binding =
        crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
    let engine = page.state.InteractionEngine().unwrap();
    let point = |target| {
        (1..320)
            .step_by(4)
            .find(|&x| {
                engine
                    .Query()
                    .CaretPositionAtPoint(&binding, layout::values::Offset { x: x as _, y: 14. })
                    .unwrap()
                    .is_some_and(|(_, offset)| offset == target)
            })
            .unwrap_or_else(|| panic!("missing caret at {target}")) as f64
    };
    (point(2), point(8))
}

#[test]
fn double_click_then_drag_backwards_extends_by_whole_words() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            let (first, second) = word_points(page);
            mouse(page, MouseEventType::kDown, second);
            mouse(page, MouseEventType::kUp, second);
            trace.calls.borrow_mut().clear();
            mouse_with_click_count(page, MouseEventType::kDown, second, false, 2);
            assert!(
                trace.calls.borrow().iter().any(|(op, _)| *op == "word"),
                "double-click at {second}: {:?}",
                trace.calls.borrow()
            );
            eval(
                page,
                r#"
                const selected = window.getSelection();
                if (selected.toString() !== 'world') throw Error('word: ' + selected.anchorOffset + ',' + selected.focusOffset + ' ' + selected.toString());
            "#,
            );
            mouse(page, MouseEventType::kMove, second - 4.);
            mouse(page, MouseEventType::kMove, first);
            mouse_with_click_count(page, MouseEventType::kUp, first, false, 2);
            eval(
                page,
                r#"
                if (selected.anchorOffset !== 11 || selected.focusOffset !== 0 ||
                    selected.toString() !== 'hello world')
                    throw Error('reverse word drag: ' + selected.anchorOffset + ',' + selected.focusOffset);
            "#,
            );
            let calls = trace.calls.take();
            let word = calls
                .iter()
                .position(|(op, _)| *op == "word")
                .expect("double-click reached word expansion");
            assert!(
                calls[word + 1..].contains(&("extend", calls[word].1)),
                "{calls:?}"
            );
        });
    });
}

#[test]
fn shift_click_inside_a_range_moves_the_nearer_endpoint() {
    crate::test_thread::run(|| {
        with_pointer(|page, trace| {
            trace.non_directional.set(true);
            let (left, right) = word_points(page);
            for (x, expected_anchor, expected_focus) in [(left, 11, 2), (right, 0, 8)] {
                eval(
                    page,
                    r#"
                    (() => {
                        const text = document.body.firstChild;
                        const range = document.createRange();
                        range.setStart(text, 0);
                        range.setEnd(text, text.length);
                        const selection = window.getSelection();
                        selection.removeAllRanges();
                        selection.addRange(range);
                    })();
                "#,
                );
                mouse_with_shift(page, MouseEventType::kDown, x, true);
                mouse_with_shift(page, MouseEventType::kUp, x, true);
                eval(
                    page,
                    &format!(
                        r#"
                    (() => {{
                        const s = window.getSelection();
                        if (s.anchorOffset !== {expected_anchor} || s.focusOffset !== {expected_focus})
                            throw Error('shift range: ' + s.anchorOffset + ',' + s.focusOffset);
                    }})();
                "#
                    ),
                );
            }
            assert_eq!(
                trace
                    .calls
                    .borrow()
                    .iter()
                    .filter(|(op, _)| *op == "extend")
                    .count(),
                2
            );
        });
    });
}
