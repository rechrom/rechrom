//! Exercise a substituted geometry child through the default selection owner.
use super::*;
use crate::{
    ISelectionGeometryEngine, PageFrameSelection, SelectionContainment, SelectionContainmentResult,
    SelectionEngine, SelectionGeometryEngine, SelectionHit, SelectionPositionContext,
};
use interaction::{
    embedder::hit_test::{HitTestPositionAnchor, HitTestTextAffinity},
    input_events::{InputEvent, KeyEvent, MouseButton, MouseEvent, MouseEventType, Offset},
};

#[derive(Default)]
struct Trace {
    hit: Cell<Option<dom::Node>>,
    response: Cell<Option<HitTestPositionData>>,
    caret: Cell<Option<dom::Node>>,
    contains: Cell<usize>,
    inside: Cell<bool>,
    bounds: Cell<Option<gfx::Rect>>,
    bounds_calls: Cell<usize>,
    caret_calls: Cell<usize>,
    extent_calls: Cell<usize>,
    menu_calls: Cell<usize>,
    selection: std::cell::RefCell<std::rc::Weak<PageFrameSelection>>,
    native: Cell<bool>,
}

struct Geometry(Rc<Trace>);

impl ISelectionGeometryEngine for Geometry {
    fn PositionForPoint(
        &self,
        ctx: SelectionPositionContext<'_>,
        hit: SelectionHit,
    ) -> Option<HitTestPositionData> {
        let node = hit.node;
        assert_eq!(node.ArenaId(), ctx.document.ArenaId());
        self.0.hit.set(Some(node));
        if self.0.native.get() {
            return SelectionGeometryEngine.PositionForPoint(ctx, hit);
        }
        self.0.response.get()
    }

    fn CaretPosition(
        &self,
        ctx: SelectionPositionContext<'_>,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        self.0.caret.set(Some(node));
        if self.0.native.get() {
            return SelectionGeometryEngine.CaretPosition(ctx, node, query);
        }
        self.0.response.get()
    }

    fn ContainsPoint(
        &self,
        ctx: SelectionContainment<'_>,
        _: &foundation::PhysicalOffset,
    ) -> SelectionContainmentResult {
        self.0.selection.replace(Rc::downgrade(ctx.frame));
        self.0.contains.set(self.0.contains.get() + 1);
        Ok(self.0.inside.get())
    }

    fn CaretBounds(
        &self,
        frame: &PageFrameSelection,
        query: crate::CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect> {
        let calls = match &query {
            crate::CaretBoundsQuery::Current => &self.0.caret_calls,
            crate::CaretBoundsQuery::VisibleFocus(_) => &self.0.extent_calls,
        };
        calls.set(calls.get() + 1);
        if self.0.native.get() {
            return SelectionGeometryEngine.CaretBounds(frame, query);
        }
        self.0.bounds.get()
    }

    fn ContextMenuSelection(&self, frame: &PageFrameSelection) -> Option<crate::NonLocatedSelection> {
        self.0.menu_calls.set(self.0.menu_calls.get() + 1);
        SelectionGeometryEngine.ContextMenuSelection(frame)
    }

    fn AbsoluteSelectionBounds(&self, frame: &PageFrameSelection) -> Option<gfx::Rect> {
        self.0.bounds_calls.set(self.0.bounds_calls.get() + 1);
        if self.0.native.get() {
            return SelectionGeometryEngine.AbsoluteSelectionBounds(frame);
        }
        self.0.bounds.get()
    }
}

fn with_geometry(test: impl FnOnce(&mut Page, &Trace)) {
    let context = crate::BrowserContext::with_script_provider(None);
    let trace = Rc::new(Trace::default());
    let components = InteractionComponents {
        selection: Some(Box::new(SelectionEngine::new(
            Box::new(crate::SelectionModifierEngine::default()),
            Box::new(Geometry(trace.clone())),
            Box::new(crate::DOMSelectionEngine),
            Box::new(crate::TextControlSelectionEngine),
            Box::new(crate::SelectionFocusEngine),
            Box::new(crate::SelectionMutationEngine),
            Box::new(crate::PointerSelectionEngine::default()),
            Box::new(crate::SelectionHandleEngine),
        ))),
        ..Default::default()
    };
    let config = PageConfig::new(
        &context,
        320.,
        200.,
        PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(components.into()),
        ),
    );
    let mut page = Page::new(config).unwrap();
    crate::test_thread::InstallInteractionTextSettings(&mut page);
    page.SetSystemCursorSize(0., 0.).unwrap();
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

fn at_point(page: &Page) -> Option<(u64, usize)> {
    let mut heap = foundation::LayoutHeapScope::new();
    heap.DeferCollection();
    let binding =
        crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
    page.state
        .InteractionEngine()
        .unwrap()
        .Query()
        .CaretPositionAtPoint(&binding, layout::values::Offset { x: 14., y: 14. })
        .unwrap()
}

#[test]
fn keyboard_menu_reads_the_installed_geometry_once_per_event() {
    crate::test_thread::run(|| {
        with_geometry(|page, trace| {
            load(page);
            page.Apply(crate::page::PageHostInput::ContextMenuWidgetGeometry(
                interaction::embedder::event_handler::NativeContextMenuWidgetGeometry {
                    screen_origin_dip: gfx::Point::new(24, 36),
                    blink_to_dip_scale: 1.,
                },
            ))
            .unwrap();
            for expected in 1..=2 {
                page.Dispatch(&InputEvent::Key(KeyEvent {
                    key: "ContextMenu".into(),
                    code: "ContextMenu".into(),
                    key_code: 0x5d,
                    ..Default::default()
                }))
                .unwrap();
                assert_eq!(trace.menu_calls.get(), expected);
            }
        });
    });
}

#[test]
fn native_parent_keeps_the_same_child_and_rejects_previous_document_anchors() {
    crate::test_thread::run(|| {
        with_geometry(|page, trace| {
            for _ in 0..2 {
                load(page);
                trace.hit.set(None);
                assert_eq!(at_point(page), None);
                let node = trace.hit.get().expect("point reached geometry");
                if let Some(previous) = trace.response.get() {
                    assert_eq!(previous.node.Id(), node.Id());
                    assert_ne!(previous.node.ArenaId(), node.ArenaId());
                }
                trace.response.set(Some(HitTestPositionData {
                    node,
                    offset: 3,
                    anchor: HitTestPositionAnchor::OffsetInAnchor,
                    affinity: HitTestTextAffinity::Upstream,
                }));
                assert_eq!(at_point(page), Some((node.Id(), 3)));
                let frame = page.state.RootInteraction().unwrap();
                trace.caret.set(None);
                let position = frame
                    .EditingPositions()
                    .CaretPosition(node, CaretPositionQuery::FirstInOrBefore)
                    .unwrap();
                assert_eq!(trace.caret.get(), Some(node));
                assert_eq!(position.offset, 3);
                assert_eq!(position.node, node);
                trace.response.set(None);
                assert!(frame
                    .EditingPositions()
                    .CaretPosition(node, CaretPositionQuery::FirstInOrBefore)
                    .is_none());
                trace.response.set(Some(position));
            }
        });
    });
}

#[test]
fn bounds_and_point_containment_use_the_child_without_native_fallback() {
    crate::test_thread::run(|| {
        with_geometry(|page, trace| {
            load(page);
            let frame = page.state.RootInteraction().unwrap();
            let point = foundation::PhysicalOffset::default();
            assert_eq!(frame.Query().AbsoluteSelectionBounds(), None);
            let bounds = gfx::Rect::new(gfx::Point::new(24, 19), gfx::Size::new(40, 12));
            trace.bounds.set(Some(bounds));
            assert_eq!(frame.Query().AbsoluteSelectionBounds(), Some(bounds));
            trace.contains.set(0);
            for answer in [true, false] {
                trace.inside.set(answer);
                assert_eq!(frame.EditingPositions().SelectionContains(&point), answer);
            }
            assert_eq!(trace.contains.get(), 2);
        });
    });
}

#[test]
fn mouse_selection_reaches_the_installed_geometry_after_relayout() {
    crate::test_thread::run(|| {
        with_geometry(|page, trace| {
            trace.native.set(true);
            load(page);
            page.SetActive(true).unwrap();
            page.ResizeViewport(180., 200., 1.).unwrap();
            assert!(at_point(page).is_some());
            trace.contains.set(0);
            for kind in [MouseEventType::kDown, MouseEventType::kUp] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 14., y: 14. },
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
            assert!(trace.contains.get() > 0);
        });
    });
}

#[test]
fn revealing_a_range_and_reading_bounds_share_the_installed_geometry() {
    use interaction::embedder::editing::{RevealExtentOption, SelectionAlignment};
    crate::test_thread::run(|| {
        with_geometry(|page, trace| {
            trace.native.set(true);
            load(page);
            page.SetActive(true).unwrap();
            let (node_id, _) = at_point(page).unwrap();
            let frame = page.state.RootInteraction().unwrap();
            assert!(frame.SetDOMSelectionFromRange(Some(dom::DOMStaticRange {
                start: dom::DOMBoundaryPoint { node_id, offset: 1 },
                end: dom::DOMBoundaryPoint { node_id, offset: 5 },
            })));
            // Reach the same document-bound FrameSelection as the focus path.
            frame
                .EditingPositions()
                .SelectionContains(&foundation::PhysicalOffset::default());
            let selection = trace.selection.borrow().upgrade().unwrap();
            let native = frame.Query().AbsoluteSelectionBounds().unwrap();
            assert_ne!(native, gfx::Rect::default());
            trace.native.set(false);
            trace.bounds_calls.set(0);
            selection.RevealSelection(
                SelectionAlignment::CenterIfNeeded,
                RevealExtentOption::kDoNotRevealExtent,
            );
            assert_eq!(trace.bounds_calls.get(), 1);
            trace.extent_calls.set(0);
            selection.RevealSelection(
                SelectionAlignment::CenterIfNeeded,
                RevealExtentOption::kRevealExtent,
            );
            assert_eq!(trace.extent_calls.get(), 1);
            assert_eq!(trace.bounds_calls.get(), 1);
            assert_eq!(selection.AbsoluteSelectionBounds(), gfx::Rect::default());
            assert_eq!(frame.Query().AbsoluteSelectionBounds(), None);
            let bounds = gfx::Rect::new(gfx::Point::new(83, 12), gfx::Size::new(32, 19));
            trace.bounds.set(Some(bounds));
            assert_eq!(selection.AbsoluteSelectionBounds(), bounds);
            assert_eq!(frame.Query().AbsoluteSelectionBounds(), Some(bounds));
            trace.native.set(true);
            assert_eq!(selection.AbsoluteSelectionBounds(), native);
            let point = dom::DOMBoundaryPoint { node_id, offset: 3 };
            assert!(frame.SetDOMSelectionFromRange(Some(dom::DOMStaticRange {
                start: point,
                end: point,
            })));
            trace.caret_calls.set(0);
            selection.RevealSelection(
                SelectionAlignment::CenterIfNeeded,
                RevealExtentOption::kRevealExtent,
            );
            assert_eq!(trace.caret_calls.get(), 1);
        });
    });
}

fn with_modifier(modifier: Box<dyn crate::ISelectionModifierEngine>, test: impl FnOnce(&mut Page)) {
    use super::editor_commands::eval;
    let context = crate::BrowserContext::default();
    let selection = SelectionEngine::new(
        modifier,
        Box::new(SelectionGeometryEngine),
        Box::new(crate::DOMSelectionEngine),
        Box::new(crate::TextControlSelectionEngine),
        Box::new(crate::SelectionFocusEngine),
        Box::new(crate::SelectionMutationEngine),
        Box::new(crate::PointerSelectionEngine::default()),
        Box::new(crate::SelectionHandleEngine),
    );
    let components = InteractionComponents {
        selection: Some(Box::new(selection)),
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
    page.ParseDocumentSource("<!doctype html><body><div id='edit' contenteditable='true' style='height:80px;overflow:auto'><p>hello</p><p>world</p></div></body>").unwrap();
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
    eval(
        &mut page,
        "window.field = document.getElementById('edit');
            field.focus();
            window.sel = window.getSelection();
            sel.collapse(field.firstChild.firstChild, 3);",
    );
    test(&mut page);
}

#[test]
fn one_modifier_serves_movement_page_keys_target_ranges_and_live_deletion() {
    use super::editor_commands::{eval, send};
    use crate::{
        ISelectionMovementQuery, ISelectionModifierEngine, SelectionModifierEngine,
        SelectionModifyAlteration as Alter, SelectionModifyDirection as Direction, SelectionMove,
        SelectionMovement, TextGranularity,
    };
    #[derive(Default)]
    struct Calls {
        steps: Cell<usize>,
        pages: Cell<usize>,
        extensions: Cell<usize>,
        directions: Cell<usize>,
    }
    struct Modifier(Rc<Calls>, SelectionModifierEngine);
    impl ISelectionModifierEngine for Modifier {
        fn Modify(
            &self,
            geometry: &dyn ISelectionMovementQuery,
            state: &mut SelectionMovement,
            alteration: Alter,
            movement: SelectionMove,
        ) -> bool {
            let movement = match movement {
                SelectionMove::Step {
                    direction: Direction::Forward,
                    granularity,
                } if alteration == Alter::Move => {
                    self.0.steps.set(self.0.steps.get() + 1);
                    SelectionMove::Step {
                        direction: Direction::Backward,
                        granularity,
                    }
                }
                SelectionMove::Page { distance, .. } => {
                    assert!(distance > 0);
                    self.0.pages.set(self.0.pages.get() + 1);
                    return false;
                }
                SelectionMove::Step {
                    direction: Direction::Backward,
                    granularity: TextGranularity::kCharacter,
                } if alteration == Alter::Extend => {
                    self.0.extensions.set(self.0.extensions.get() + 1);
                    movement
                }
                other => other,
            };
            self.1.Modify(geometry, state, alteration, movement)
        }

        fn DirectionOfSelection(
            &self,
            geometry: &dyn ISelectionMovementQuery,
            state: &SelectionMovement,
        ) -> foundation::TextDirection {
            self.0.directions.set(self.0.directions.get() + 1);
            self.1.DirectionOfSelection(geometry, state)
        }
    }

    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let modifier = Modifier(calls.clone(), SelectionModifierEngine::default());
        with_modifier(Box::new(modifier), |page| {
            send(page, "MoveForward");
            assert_eq!(calls.steps.get(), 1);
            assert_eq!(calls.directions.get(), 1);
            eval(
                page,
                "if (sel.focusOffset !== 2) throw Error('reversed step '+sel.focusOffset)",
            );
            send(page, "MovePageDown");
            assert_eq!(calls.pages.get(), 1);
            eval(
                page,
                "if (sel.focusOffset !== 2) throw Error('page fallback');
            window.retarget = e => sel.collapse(field.lastChild.firstChild, 2);
            window.cancel = e => e.preventDefault();
            field.addEventListener('beforeinput', cancel);",
            );
            send(page, "DeleteBackward");
            assert_eq!(
                calls.extensions.get(),
                1,
                "only the target range is calculated"
            );
            eval(
                page,
                "if (field.firstChild.textContent !== 'hello') throw Error('canceled');
            field.removeEventListener('beforeinput', cancel);
            field.addEventListener('beforeinput', retarget);",
            );
            send(page, "DeleteBackward");
            assert_eq!(
                calls.extensions.get(),
                3,
                "predict the range and recompute after script"
            );
            eval(page, "if (field.firstChild.textContent !== 'hello' || field.lastChild.textContent !== 'wrld') throw Error(field.innerHTML)");
        });
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}

#[test]
fn line_paragraph_and_page_walks_use_the_same_line_child() {
    use super::editor_commands::{eval, send};
    use crate::{
        ILineNavigationQuery, ILineNavigationEngine, LineNavigationEngine, PositionWithAffinity,
        SelectionModifierEngine, SelectionModifyVerticalDirection as Direction,
    };
    use foundation::LayoutUnit;

    #[derive(Default)]
    struct Lines {
        refuse: Cell<bool>,
        boundaries: RefCell<Vec<bool>>,
        visits: RefCell<Vec<(Direction, LayoutUnit)>>,
    }
    struct Navigation(Rc<Lines>);
    impl ILineNavigationEngine for Navigation {
        fn LogicalLineBoundary(
            &self,
            geometry: &dyn ILineNavigationQuery,
            position: &PositionWithAffinity<u64>,
            end: bool,
        ) -> PositionWithAffinity<u64> {
            self.0.boundaries.borrow_mut().push(end);
            if self.0.refuse.get() {
                return PositionWithAffinity::default();
            }
            LineNavigationEngine.LogicalLineBoundary(geometry, position, end)
        }

        fn AdjacentLine(
            &self,
            geometry: &dyn ILineNavigationQuery,
            position: &PositionWithAffinity<u64>,
            coordinate: LayoutUnit,
            direction: Direction,
        ) -> PositionWithAffinity<u64> {
            assert!(geometry.HasLayoutObject(position.position.AnchorNode().unwrap()));
            self.0.visits.borrow_mut().push((direction, coordinate));
            if self.0.refuse.get() {
                return PositionWithAffinity::default();
            }
            LineNavigationEngine.AdjacentLine(geometry, position, coordinate, direction)
        }
    }

    crate::test_thread::run(|| {
        let lines = Rc::new(Lines::default());
        let modifier = SelectionModifierEngine::new(
            Box::new(crate::WordNavigationEngine),
            Box::new(crate::SentenceNavigationEngine),
            Box::new(Navigation(lines.clone())),
        );
        with_modifier(Box::new(modifier), |page| {
            // A rejected adjacent line ends each walk. No concrete navigation
            // may run after the injected result, even for a page command.
            lines.refuse.set(true);
            send(page, "MoveToBeginningOfLine");
            send(page, "MoveToRightEndOfLine");
            send(page, "MoveToRightEndOfLineAndModifySelection");
            assert_eq!(lines.boundaries.take(), [false, true, true]);
            eval(
                page,
                "if (sel.focusOffset !== 3 || !sel.isCollapsed) throw Error('line fallback')",
            );

            for (command, expected) in [
                ("MoveDown", Direction::Down),
                ("MoveParagraphBackward", Direction::Up),
                ("MovePageDown", Direction::Down),
            ] {
                send(page, command);
                let visits = lines.visits.take();
                assert_eq!(visits.len(), 1, "{command}");
                assert_eq!(visits[0].0, expected, "{command}");
                eval(
                    page,
                    "if (sel.focusNode !== field.firstChild.firstChild || sel.focusOffset !== 3)
                     throw Error('unexpected fallback '+sel.focusOffset)",
                );
            }

            // Reuse the installed child and the frame's preferred horizontal
            // coordinate across two consecutive vertical commands.
            lines.refuse.set(false);
            send(page, "MoveDown");
            eval(
                page,
                "if (sel.focusNode !== field.lastChild.firstChild)
                 throw Error('down '+sel.focusOffset)",
            );
            send(page, "MoveUp");
            eval(
                page,
                "if (sel.focusNode !== field.firstChild.firstChild)
                 throw Error('up '+sel.focusOffset)",
            );
            let visits = lines.visits.take();
            assert_eq!(visits.len(), 2);
            assert_eq!(visits[0].0, Direction::Down);
            assert_eq!(visits[1].0, Direction::Up);
            assert_eq!(visits[0].1, visits[1].1);
        });
        assert_eq!(Rc::strong_count(&lines), 1);
    });
}

#[test]
fn word_and_sentence_children_control_movement_and_word_deletion() {
    use super::editor_commands::{eval, send};
    use crate::{
        ISelectionMovementQuery, IWordNavigationQuery, ISentenceNavigationQuery, ISentenceNavigationEngine, IWordNavigationEngine,
        LineNavigationEngine, PositionWithAffinity, SelectionModifierEngine,
        SentenceNavigation as Sentence, SentenceNavigationEngine, WordNavigation as Word,
        WordNavigationEngine,
    };

    #[derive(Default)]
    struct Calls {
        refuse: Cell<bool>,
        words: RefCell<Vec<Word>>,
        sentences: RefCell<Vec<Sentence>>,
    }
    // The default command table exposes sentence boundaries. Exercise
    // the distinct sentence-step protocol with a custom key policy too.
    struct SentenceKeys(SelectionModifierEngine);
    impl crate::ISelectionModifierEngine for SentenceKeys {
        fn Modify(
            &self,
            geometry: &dyn ISelectionMovementQuery,
            state: &mut crate::SelectionMovement,
            alteration: crate::SelectionModifyAlteration,
            mut movement: crate::SelectionMove,
        ) -> bool {
            if let crate::SelectionMove::Step { granularity, .. } = &mut movement {
                if alteration == crate::SelectionModifyAlteration::Move
                    && *granularity == crate::TextGranularity::kCharacter
                {
                    *granularity = crate::TextGranularity::kSentence;
                }
            }
            self.0.Modify(geometry, state, alteration, movement)
        }

        fn DirectionOfSelection(
            &self,
            geometry: &dyn ISelectionMovementQuery,
            state: &crate::SelectionMovement,
        ) -> foundation::TextDirection {
            self.0.DirectionOfSelection(geometry, state)
        }
    }
    struct Navigation(Rc<Calls>);
    impl IWordNavigationEngine for Navigation {
        fn WordPosition(
            &self,
            geometry: &dyn IWordNavigationQuery,
            start: &PositionWithAffinity<u64>,
            movement: Word,
        ) -> PositionWithAffinity<u64> {
            self.0.words.borrow_mut().push(movement);
            if self.0.refuse.get() {
                return PositionWithAffinity::default();
            }
            WordNavigationEngine.WordPosition(geometry, start, movement)
        }
    }
    impl ISentenceNavigationEngine for Navigation {
        fn SentencePosition(
            &self,
            geometry: &dyn ISentenceNavigationQuery,
            start: &PositionWithAffinity<u64>,
            movement: Sentence,
        ) -> PositionWithAffinity<u64> {
            self.0.sentences.borrow_mut().push(movement);
            if self.0.refuse.get() {
                return PositionWithAffinity::default();
            }
            SentenceNavigationEngine.SentencePosition(geometry, start, movement)
        }
    }

    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let modifier = SelectionModifierEngine::new(
            Box::new(Navigation(calls.clone())),
            Box::new(Navigation(calls.clone())),
            Box::new(LineNavigationEngine),
        );
        with_modifier(Box::new(SentenceKeys(modifier)), |page| {
            calls.refuse.set(true);
            send(page, "MoveWordForward");
            send(page, "MoveWordBackwardAndModifySelection");
            send(page, "MoveToBeginningOfSentence");
            send(page, "MoveToEndOfSentence");
            assert!(matches!(
                calls.words.take().as_slice(),
                [Word::Next { .. }, Word::Previous]
            ));
            assert_eq!(calls.sentences.take(), [Sentence::Start, Sentence::End]);
            eval(
                page,
                "if (sel.focusOffset !== 3 || !sel.isCollapsed) throw Error('movement fallback')",
            );

            // Expanding a range is independent of moving the focus.
            send(page, "SelectWord");
            eval(
                page,
                "if (sel.anchorOffset !== 0 || sel.focusOffset !== 5) throw Error('select word');
                sel.collapse(field.firstChild.firstChild, 3);",
            );
            assert!(calls.words.take().is_empty());
            calls.refuse.set(false);
            send(page, "MoveBackward");
            eval(
                page,
                "if (sel.focusOffset !== 0) throw Error('previous sentence')",
            );
            send(page, "MoveForward");
            assert_eq!(calls.sentences.take(), [Sentence::Previous, Sentence::Next]);
            eval(
                page,
                "if (sel.focusOffset !== 5) throw Error('next sentence');
                sel.collapse(field.firstChild.firstChild, 3);",
            );
            send(page, "MoveToEndOfSentence");
            assert_eq!(calls.sentences.take(), [Sentence::End]);
            eval(
                page,
                "if (sel.focusOffset !== 5) throw Error('sentence end');
                sel.collapse(field.firstChild.firstChild, 3);",
            );
            let ring = Rc::new(super::delete_commands::Ring::default());
            page.SetKillRing(ring.clone());
            send(page, "DeleteWordBackward");
            // beforeinput target range and the actual edit both use this instance.
            assert_eq!(calls.words.take(), [Word::Previous, Word::Previous]);
            assert_eq!(ring.appended.take(), ["hel"]);
            eval(
                page,
                "if (field.firstChild.textContent !== 'lo') throw Error('word deletion')",
            );
        });
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}
