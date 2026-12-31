//! Verify the public engine contracts from outside the interaction crate.
use super::*;
use crate::{IEventDispatchEngine, IScrollingEngine, ISelectionEngine, InteractionComponents};
use interaction::embedder::{
    components::{AttachedFrame, DispatchEventResult, ObservedDocument},
    hit_test::{CaretPositionQuery, HitTestPositionData},
    scroll::ScrollSourceType,
};
use interaction::events::{Event, EventRef};
use interaction::mutation::{
    InteractionDocument, InteractionFrameId, InteractionMutation, PageInteractionMutation,
    SelectionEdit, TurnScope,
};
use interaction::Interaction;
use std::cell::Cell;

#[derive(Default)]
struct Calls {
    attached: Cell<usize>,
    detached: Cell<usize>,
    moves: Cell<usize>,
    scrolls: Cell<usize>,
    events: Cell<usize>,
    observed: Cell<*const dom::Document>,
    prepaint: Cell<*const dom::Document>,
    hit: Cell<Option<dom::Node>>,
    boundary: Cell<Option<u64>>,
}

struct Dispatch(Rc<Calls>);
impl IEventDispatchEngine for Dispatch {
    fn Dispatch(
        &self,
        frame: &Interaction<'_>,
        event: EventRef,
        target: u64,
        document: &InteractionDocument,
    ) -> DispatchEventResult {
        self.0.events.set(self.0.events.get() + 1);
        // A synchronous listener can enter a second capability on the same frame.
        frame
            .Apply(
                InteractionMutation::SelectionHandle(SelectionEdit::MoveCaret((1, 2))),
                TurnScope::Document(document),
            )
            .unwrap();
        crate::EventDispatchEngine.Dispatch(frame, event, target, document)
    }
}

struct Selection(Rc<Calls>);
impl ISelectionEngine for Selection {
    fn PositionForPoint(
        &self,
        geometry: &crate::SelectionGeometry<'_>,
        hit: crate::SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        assert!(geometry.FrameId().is_some());
        self.0.hit.set(hit.Node());
        None
    }
    fn CaretPosition(
        &self,
        geometry: &crate::SelectionGeometry<'_>,
        node: u64,
        _query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        assert!(geometry.FrameId().is_some());
        self.0.boundary.set(Some(node));
        None
    }

    fn WithLayoutSelection(
        &self,
        _frame: &Interaction<'_>,
        document: &dom::Document,
        read: &mut crate::LayoutSelectionVisitor<'_>,
    ) {
        self.0.prepaint.set(std::ptr::from_ref(document));
        read(None);
    }
    fn DidUpdateCharacterData(
        &self,
        ctx: &ObservedDocument<'_>,
        _node: usize,
        _offset: usize,
        _old_length: usize,
        _new_length: usize,
    ) {
        self.0.observed.set(std::ptr::from_ref(ctx.document));
    }
    fn Attach(&self, _ctx: AttachedFrame<'_>) {
        self.0.attached.set(self.0.attached.get() + 1);
    }
    fn Detach(&self, _id: InteractionFrameId) {
        self.0.detached.set(self.0.detached.get() + 1);
    }
    fn MoveHandle(&self, _frame: &Interaction<'_>, _edit: SelectionEdit) {
        self.0.moves.set(self.0.moves.get() + 1);
    }
    fn Text(&self, _frame: &Interaction<'_>) -> Vec<u16> {
        vec![self.0.moves.get() as u16]
    }
}

struct Scroll(Rc<Calls>);
impl IScrollingEngine for Scroll {
    fn SetProgrammaticScrollOffset(
        &self,
        _frame: InteractionFrameId,
        _node: u64,
        _offset: gfx::Vector2dF,
        _smooth: bool,
        _source: ScrollSourceType,
    ) {
        self.0.scrolls.set(self.0.scrolls.get() + 1);
    }
}

#[test]
fn reduced_interaction_reuses_components_across_document_turns() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Rc::new(Calls::default());
        let components = InteractionComponents {
            events: Box::new(Dispatch(calls.clone())),
            handling: None,
            hit_testing: Some(Box::new(crate::HitTestingEngine)),
            scrolling: Some(Box::new(Scroll(calls.clone()))),
            focus: None,
            selection: Some(Box::new(Selection(calls.clone()))),
            editing: None,
            default_actions: None,
        };
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, Some(components.into())),
        );
        let mut page = Page::new(config).unwrap();
        for color in ["red", "blue"] {
            let previous = calls.attached.get();
            page.ParseDocumentSource(&format!(
                "<!doctype html><body style='background:{color}'>Hello</body>"
            ))
            .unwrap();
            page.RunTask().unwrap();
            assert!(calls.attached.get() > previous);
            let frame = page.state.RootInteraction().unwrap();
            let document = page.MainDocument().engines.document.Handle();
            assert!(page.MainDocument().form_controller.get().is_none());
            {
                let mut owner = document.borrow_mut();
                let live = owner.GetDocumentMut();
                let body = live.BodyElement().unwrap();
                let text = live.CreateText("abc".into());
                live.AppendChild(body, text);
                calls.observed.set(std::ptr::null());
                live.ReplaceData(text, 1, 1, "x").unwrap();
                assert_eq!(calls.observed.get(), std::ptr::from_ref(live));
            }
            let mut pixels = vec![0u32; 320 * 200];
            page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
                .unwrap();
            let doc = page.MainDocument();
            let pending = &doc.editing.selections.layout_selection;
            calls.prepaint.set(std::ptr::null());
            pending.borrow_mut().SetHasPendingSelection();
            crate::page::lifecycle::UpdateLifecycleToPrePaintClean(&page.state);
            assert_eq!(calls.prepaint.get(), calls.observed.get());
            assert!(!pending.borrow().HasPendingSelection());
            let engine = page.state.InteractionEngine().unwrap();
            let root = page.state.FrameTree().root;
            let scrolls = calls.scrolls.get();
            engine.ApplyPage(PageInteractionMutation::SetProgrammaticScrollOffset {
                frame: root,
                node: 1,
                offset: gfx::Vector2dF::default(),
                smooth: false,
                source_type: ScrollSourceType::kAbsoluteScroll,
            });
            assert_eq!(calls.scrolls.get(), scrolls + 1);
            let events = calls.events.get();
            let moves = calls.moves.get();
            let clock = frame.Query().EventClock();
            frame.DispatchNativeDOMEvent(
                EventRef::new(Event::CreateWithType("example", clock.as_ref())),
                0,
                &document,
            );
            assert_eq!(calls.events.get(), events + 1);
            assert_eq!(calls.moves.get(), moves + 1);
            assert_eq!(frame.Query().DOMSelectionText(), vec![(moves + 1) as u16]);
            assert!(!engine.NeedsAppearanceUpdate(root));
            assert!(frame.Query().TextInputState(&document).is_none());
            let binding =
                crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame())
                    .unwrap();
            calls.hit.set(None);
            assert!(engine
                .Query()
                .CaretPositionAtPoint(&binding, layout::values::Offset { x: 14., y: 14. })
                .unwrap()
                .is_none());
            let node = calls.hit.get().expect("point reaches injected selection");
            assert!(node.Index(document.borrow().GetDocument()).is_some());
            calls.boundary.set(None);
            assert!(frame
                .EditingPositions()
                .CaretPosition(node.Id(), CaretPositionQuery::FirstInOrBefore)
                .is_none());
            assert_eq!(calls.boundary.get(), Some(node.Id()));
        }
        assert!(calls.detached.get() > 0);
        assert_eq!(calls.attached.get(), calls.detached.get() + 1);
    });
}

#[test]
fn native_scroll_owners_work_without_focus_selection_or_editor() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let interaction = Some(
            InteractionComponents {
                events: Box::new(crate::EventDispatchEngine),
                handling: Some(Box::new(crate::WheelEventHandlingEngine)),
                hit_testing: Some(Box::new(crate::HitTestingEngine)),
                scrolling: Some(Box::new(crate::ScrollingEngine::default())),
                focus: None,
                selection: None,
                editing: None,
                default_actions: None,
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource("<!doctype html><div style='height:2000px'>scroll</div>")
            .unwrap();
        page.RunTask().unwrap();
        let mut pixels = vec![0u32; 320 * 200];
        page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
            .unwrap();
        page.EnsureInteractionScrollOwners();
        let root = page.state.FrameTree().root;
        let alive = page
            .state
            .InteractionEngine()
            .unwrap()
            .Query()
            .ControllerLivenessForTesting(root)
            .expect("scroll owners");
        assert_eq!(alive(), (true, true));
        let mut wheel = interaction::input_events::WheelEvent::default();
        wheel.position.x = 16.;
        wheel.position.y = 16.;
        wheel.delta.y = -64.;
        wheel.phase = interaction::input_events::WheelPhase::kBegan;
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(wheel.clone()))
            .unwrap();
        let frame = page.state.RootInteraction().unwrap();
        assert!(frame.Query().HasRetainedWheelTarget());
        let binding =
            crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
        let engine = page.state.InteractionEngine().unwrap();
        let point = layout::values::Offset { x: 16., y: 16. };
        assert!(!engine
            .Query()
            .NodesAtPoint(&binding, point, false)
            .unwrap()
            .is_empty());
        assert!(engine
            .Query()
            .CaretPositionAtPoint(&binding, point)
            .unwrap()
            .is_none());
        assert!(frame.Query().AbsoluteSelectionBounds().is_none());
        let mut visited = false;
        frame.Query().WithLayoutSelection(
            page.MainDocument().engines.document.borrow().GetDocument(),
            &mut |range| {
                assert!(range.is_none());
                visited = true;
            },
        );
        assert!(visited);
        assert!(!frame.SetDOMSelectionFromRange(None));
        assert!(frame.Query().DOMSelectionText().is_empty());
        assert!(!frame
            .Query()
            .HasTextInputState(&page.MainDocument().engines.document.Handle()));
        drop(frame);
        wheel.phase = interaction::input_events::WheelPhase::kEnded;
        wheel.delta.y = 0.;
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(wheel))
            .unwrap();
        assert!(!page
            .state
            .RootInteraction()
            .unwrap()
            .Query()
            .HasRetainedWheelTarget());
        drop(page);
        assert_eq!(alive(), (false, false));
    });
}

#[test]
fn keyboard_and_mouse_reach_the_document_without_native_selection_or_editor() {
    crate::test_thread::run(|| {
        use interaction::input_events::{
            InputEvent, KeyEvent, KeyEventType, MouseButton, MouseEvent, MouseEventType, Offset,
        };
        let context = crate::BrowserContext::with_script_provider(None);
        let interaction = Some(
            InteractionComponents {
                events: Box::new(crate::EventDispatchEngine),
                handling: Some(Box::new(crate::EventHandlingEngine)),
                hit_testing: Some(Box::new(crate::HitTestingEngine)),
                scrolling: Some(Box::new(crate::ScrollingEngine::default())),
                focus: None,
                selection: None,
                editing: None,
                default_actions: None,
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<button id='hit' style='width:100px;height:50px'>Target</button></body>",
        ))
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
        let body = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            tree.Node(tree.BodyElement().unwrap()).Id()
        };
        for kind in [KeyEventType::kDown, KeyEventType::kUp] {
            let result = page
                .Dispatch(&InputEvent::Key(KeyEvent {
                    r#type: kind,
                    key: "a".into(),
                    code: "KeyA".into(),
                    key_code: 65,
                    ..Default::default()
                }))
                .unwrap();
            assert!(result.input_result.is_some());
            assert_eq!(result.target_node_id, Some(body));
            assert!(!result.default_prevented);
        }
        let button = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), "hit").unwrap())
                .Id()
        };
        for kind in [
            MouseEventType::kMove,
            MouseEventType::kDown,
            MouseEventType::kUp,
        ] {
            let result = page
                .Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 16., y: 16. },
                    click_count: i32::from(kind != MouseEventType::kMove),
                    button: if kind == MouseEventType::kMove {
                        MouseButton::kNone
                    } else {
                        MouseButton::kPrimary
                    },
                    buttons: if kind == MouseEventType::kDown {
                        MouseButton::kPrimary.ButtonsMask()
                    } else {
                        0
                    },
                    ..Default::default()
                }))
                .unwrap();
            assert!(result.input_result.is_some(), "{kind:?}");
            assert_eq!(result.target_node_id, Some(button), "{kind:?}");
        }
    });
}

#[test]
fn focus_works_without_widget_input_selection_editor_or_default_actions() {
    crate::test_thread::run(|| {
        use interaction::input_events::{FocusEvent, FocusEventType, InputEvent};
        let context = crate::BrowserContext::with_script_provider(None);
        let interaction = Some(
            InteractionComponents {
                events: Box::new(crate::EventDispatchEngine),
                handling: None,
                hit_testing: None,
                scrolling: None,
                focus: Some(Box::new(crate::FocusEngine::default())),
                selection: None,
                editing: None,
                default_actions: None,
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        let mut pixels = vec![0u32; 320 * 200];
        for tag in ["input", "textarea"] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><button id='first'>Button</button><{tag} id='second'>"
            ))
            .unwrap();
            page.RunTask().unwrap();
            page.PaintInto(320, 200, 1., &mut pixels, PixelFormat::Rgba8888, 320)
                .unwrap();
            page.SetActive(true).unwrap();
            assert!(page.state.IsPageFocused());
            assert_eq!(page.FocusedNodeId(), None);
            for id in ["first", "second"] {
                let target_node_id = {
                    let doc = page.Document();
                    let tree = doc.GetDocument();
                    tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), id).unwrap())
                        .Id()
                };
                page.Dispatch(&InputEvent::Focus(FocusEvent {
                    target_node_id,
                    ..Default::default()
                }))
                .unwrap();
                assert_eq!(page.FocusedNodeId(), Some(target_node_id));
            }
            let frame = page.state.RootInteraction().unwrap();
            assert!(frame.Query().DOMSelectionText().is_empty());
            assert!(!frame
                .Query()
                .HasTextInputState(&page.MainDocument().engines.document.Handle()));
            page.Dispatch(&InputEvent::Focus(FocusEvent {
                r#type: FocusEventType::kBlur,
                ..Default::default()
            }))
            .unwrap();
            assert_eq!(page.FocusedNodeId(), None);
            page.SetActive(false).unwrap();
            assert!(!page.state.IsPageFocused());
        }
    });
}

#[test]
fn mouse_and_tab_navigation_share_focus_without_selection_or_editor() {
    crate::test_thread::run(|| {
        use interaction::input_events::{
            EventModifiers, InputEvent, KeyEvent, KeyEventType, MouseButton, MouseEvent,
            MouseEventType, Offset,
        };
        let context = crate::BrowserContext::with_script_provider(None);
        let interaction = Some(
            InteractionComponents {
                selection: None,
                editing: None,
                ..InteractionComponents::default()
            }
            .into(),
        );
        let config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, interaction),
        );
        let mut page = Page::new(config).unwrap();
        page.SetSystemCursorSize(0., 0.).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<button id='a' style='width:100px;height:50px'>First</button>",
            "<button id='b'>Second</button></body>",
        ))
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
        let [first, second] = {
            let doc = page.Document();
            let tree = doc.GetDocument();
            ["a", "b"].map(|id| {
                tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), id).unwrap())
                    .Id()
            })
        };
        for kind in [MouseEventType::kDown, MouseEventType::kUp] {
            page.Dispatch(&InputEvent::Mouse(MouseEvent {
                r#type: kind,
                position: Offset { x: 16., y: 16. },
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
        assert_eq!(page.FocusedNodeId(), Some(first));
        for (shift, target) in [(false, second), (true, first)] {
            for kind in [KeyEventType::kDown, KeyEventType::kUp] {
                page.Dispatch(&InputEvent::Key(KeyEvent {
                    r#type: kind,
                    key: "Tab".into(),
                    code: "Tab".into(),
                    key_code: 9,
                    modifiers: EventModifiers {
                        shift,
                        ..Default::default()
                    },
                    ..Default::default()
                }))
                .unwrap();
            }
            assert_eq!(page.FocusedNodeId(), Some(target));
        }
    });
}
