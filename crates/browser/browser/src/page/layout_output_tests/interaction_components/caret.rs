//! Replace the appearance subtree and its three children through a real Page.
//! The scheduler and the rendering turn must consult the same installed engine.
use super::{
    editor_commands::{eval, with_command_page},
    text_drag_data, Page,
};
use crate::{
    CaretContext, CaretEngine, DragCaretEngine, EditingEngine, FrameCaretChange, FrameCaretEngine,
    FrameCaretInput, ICaretEngine, IDragCaretEngine, IFrameCaretEngine, ISelectionPaintEngine,
    PageFrameSelection, SelectionPaintChange, SelectionPaintEngine,
};
use interaction::mutation::{DragOperation, DragTargetAction};
use layout::values::DOMSelection;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Trace {
    calls: RefCell<Vec<&'static str>>,
    deadline: Cell<Option<Instant>>,
    stop: Cell<bool>,
    dragging: Cell<bool>,
    restart: Cell<bool>,
    focused: Cell<bool>,
}

struct Root(Rc<Trace>, CaretEngine);
impl ICaretEngine for Root {
    fn NextBlinkDeadline(&self, selection: &PageFrameSelection) -> Option<Instant> {
        self.1.NextBlinkDeadline(selection)
    }
    fn NeedsUpdate(&self, ctx: &CaretContext<'_>) -> bool {
        self.1.NeedsUpdate(ctx)
    }
    fn Update(&self, ctx: &CaretContext<'_>, restart: bool) -> bool {
        self.0.calls.borrow_mut().push("root");
        !self.0.stop.get() && self.1.Update(ctx, restart)
    }
}

struct Insertion(Rc<Trace>);
impl IFrameCaretEngine for Insertion {
    fn NextBlinkDeadline(&self, _: &PageFrameSelection) -> Option<Instant> {
        self.0.deadline.get()
    }
    fn Update(&self, input: FrameCaretInput<'_>) -> FrameCaretChange {
        self.0.calls.borrow_mut().push("insert");
        self.0.restart.set(input.restart_blink);
        self.0.focused.set(input.focused.is_some());
        FrameCaretEngine.Update(input)
    }
}

struct Drag(Rc<Trace>);
impl IDragCaretEngine for Drag {
    fn Update(&self, selection: &PageFrameSelection, target: Option<DOMSelection>) -> bool {
        self.0.calls.borrow_mut().push("drag");
        self.0.dragging.set(target.is_some());
        DragCaretEngine.Update(selection, target)
    }
}

struct Paint(Rc<Trace>);
impl ISelectionPaintEngine for Paint {
    fn InvalidationNodes(&self, change: SelectionPaintChange<'_>) -> Vec<u64> {
        self.0.calls.borrow_mut().push("paint");
        SelectionPaintEngine.InvalidationNodes(change)
    }
}

fn with_caret(test: impl FnOnce(&mut Page, &Trace)) {
    let trace = Rc::new(Trace::default());
    let caret = CaretEngine::new(
        Box::new(Insertion(trace.clone())),
        Box::new(Drag(trace.clone())),
        Box::new(Paint(trace.clone())),
    );
    let editor = EditingEngine::new(
        Box::new(crate::EditorKeyboardEngine::default()),
        Box::new(crate::InputMethodEngine::default()),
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
        Box::new(Root(trace.clone(), caret)),
        Box::new(crate::TextInputInfoEngine),
    );
    with_command_page(editor, None, super::drop_editing::HTML, |page| {
        page.SetSystemCursorSize(0., 0.).unwrap();
        trace.calls.borrow_mut().clear();
        test(page, &trace);
    });
}

fn update(page: &Page, restart: bool) -> bool {
    page.state
        .InteractionEngine()
        .unwrap()
        .UpdateAppearance(page.state.MainFrame().state.Identity(), restart)
}

#[test]
fn scheduler_and_frame_use_the_same_injected_blink_deadline() {
    crate::test_thread::run(|| {
        with_caret(|page, trace| {
            update(page, false);
            let root = page.state.MainFrame().state.Identity();
            let engine = page.state.InteractionEngine().unwrap();
            assert!(!engine.NeedsAppearanceUpdate(root));
            let now = Instant::now();
            let due = now - Duration::from_secs(5);
            trace.deadline.set(Some(due));
            assert_eq!(page.NextTaskDeadline(now), Some(due));
            assert!(engine.NeedsAppearanceUpdate(root));
            trace.deadline.set(None);
            assert_ne!(page.NextTaskDeadline(now), Some(due));
            assert!(!engine.NeedsAppearanceUpdate(root));
        })
    });
}

#[test]
fn replacing_the_parent_can_defer_the_entire_commit() {
    crate::test_thread::run(|| {
        with_caret(|page, trace| {
            trace.stop.set(true);
            eval(
                page,
                "const field = document.getElementById('edit');
                 field.focus();
                 getSelection().collapse(field.firstChild, 1);",
            );
            trace.calls.borrow_mut().clear();
            assert!(!update(page, true));
            assert_eq!(*trace.calls.borrow(), ["root"]);
            trace.stop.set(false);
            trace.calls.borrow_mut().clear();
            assert!(update(page, true));
            assert_eq!(*trace.calls.borrow(), ["root", "drag", "insert", "paint"]);
            assert!(trace.restart.get() && trace.focused.get());
            trace.calls.borrow_mut().clear();
            update(page, false);
            assert_eq!(*trace.calls.borrow(), ["root", "drag", "insert"]);
            assert!(!trace.restart.get());
        })
    });
}

#[test]
fn drag_child_observes_the_current_editable_drop_target_and_exit() {
    crate::test_thread::run(|| {
        with_caret(|page, trace| {
            // Use a live insertion point in the editable, as in the native drop tests.
            eval(
                page,
                "const field = document.getElementById('edit');
                 field.focus();
                 getSelection().collapse(field.firstChild, 0);",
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
            assert_eq!(over.operation, DragOperation::Copy);
            update(page, false);
            assert!(trace.dragging.get());
            page.TargetSystemDrag(
                DragTargetAction::Leave,
                (56., 15.),
                Some((56., 15.)),
                0,
                Instant::now(),
            )
            .unwrap();
            update(page, false);
            assert!(!trace.dragging.get());
        })
    });
}

#[test]
fn frame_queries_use_resident_geometry_without_borrowing_paint() {
    use interaction::embedder::frame::{
        CaretQuery, FocusNavigationNode, FocusQuery, LifecycleTarget, QueryRequest,
        ReadingFlowItem, SelectionQuery,
    };
    crate::test_thread::run(|| {
        with_caret(|page, _| {
            eval(
                page,
                "const field = document.getElementById('edit');
                 field.firstChild.data = 'a😀b';
                 field.focus();
                 getSelection().collapse(field.firstChild, 1);",
            );
            let binding =
                crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame())
                    .unwrap();
            binding
                .UpdateLifecycle(LifecycleTarget::PrePaintClean)
                .unwrap();
            let node = super::id(&page.state, "edit");
            let doc = page.MainDocument();
            let (focused, text_id) = {
                let owner = doc.document.borrow();
                let native = owner.GetDocument();
                let index = native.FindNodeById(node).unwrap();
                let text = native.Node(index).Children()[0];
                (
                    native.NodeHandle(index).AsElement(native).unwrap(),
                    native.NodeHandle(text).Id(),
                )
            };
            let mut active = None;
            binding.Query(QueryRequest::ActiveDocument {
                result: &mut active,
            });
            let root = active.unwrap();
            let insertion = || CaretQuery::Insertion {
                focused: Some(focused),
            };
            let _paint = page.state.PaintEngine().borrow_mut();
            let mut has_view = false;
            binding.Query(QueryRequest::HasLayoutView {
                document: root,
                result: &mut has_view,
            });
            assert!(has_view);
            let mut has_object = false;
            binding.Query(QueryRequest::HasLayoutObject {
                document: root,
                node,
                result: &mut has_object,
            });
            assert!(has_object);
            let mut facts = None;
            binding.Query(QueryRequest::Focus {
                document: root,
                query: FocusQuery::Facts {
                    node: FocusNavigationNode(node),
                    result: &mut facts,
                },
            });
            assert!(facts.is_some());
            let mut items =
                [node, text_id, u64::MAX].map(|id| ReadingFlowItem::new(FocusNavigationNode(id)));
            binding.Query(QueryRequest::Focus {
                document: root,
                query: FocusQuery::ReadingOrder { items: &mut items },
            });
            assert_eq!(items.map(|item| item.order), [Some(0), None, None]);

            let mut caret = None;
            binding.Query(QueryRequest::Selection {
                document: root,
                query: SelectionQuery::Caret {
                    query: &insertion(),
                    result: &mut caret,
                },
            });
            let caret = caret.unwrap();
            assert_eq!(caret.utf16_offset, 1);
            assert!(caret.native.is_some());
            let mut text = Vec::new();
            binding.Query(QueryRequest::Selection {
                document: root,
                query: SelectionQuery::Text {
                    read: &mut |selection| {
                        assert!(selection.VisitText(&mut |id, order| text.push((id, order))));
                    },
                },
            });
            assert!(text.iter().any(|&(id, _)| id == text_id));
            let mut visits = 0;
            binding.Query(QueryRequest::Selection {
                document: root,
                query: SelectionQuery::Positions {
                    read: &mut |positions| {
                        use layout::values::{EditingPosition, EditingTextAffinity};
                        visits += 1;
                        let backwards = DOMSelection {
                            anchor: EditingPosition::new(text_id, 3),
                            focus: EditingPosition::new(text_id, 1),
                            affinity: EditingTextAffinity::Downstream,
                        };
                        let mut flat_reads = 0;
                        positions.WithFlatTree(&Default::default(), &mut |flat| {
                            flat_reads += 1;
                            assert_eq!(
                                flat.Compare(backwards.anchor, backwards.focus),
                                Some(std::cmp::Ordering::Greater),
                            );
                            assert!(flat.VisibleFlatSelection(backwards).is_some());
                            assert_eq!(flat.RangeLength(backwards), 2);
                            assert!(flat.HasSelectableWord(backwards));
                            let from = layout::values::EditingPositionWithAffinity {
                                position: backwards.focus,
                                affinity: backwards.affinity,
                            };
                            for forward in [false, true] {
                                let mut count = 0;
                                flat.VisitPositions(from, forward, &mut |current, id| {
                                    assert_eq!(id, Some(text_id));
                                    assert!(current.position == from.position);
                                    count += 1;
                                    false
                                });
                                assert_eq!(count, 1);
                            }
                            let mut spans = Vec::new();
                            use interaction::embedder::editing::marker_geometry::MarkerProbe;
                            flat.VisitMarkerText(from, MarkerProbe::Suggestion, &mut |range| {
                                spans.push((range.node, range.start, range.end));
                                true
                            });
                            assert_eq!(spans, [(text_id, 0, 2)]);
                        });
                        assert_eq!(flat_reads, 1);
                        let (offsets, forward) = positions
                            .SelectionOffsetsWithDirection(node, backwards)
                            .unwrap();
                        assert!(!forward);
                        assert_eq!((offsets.start, offsets.end), (1, 3));
                        let range = positions.RangeForOffsets(node, offsets).unwrap();
                        let emoji = "😀".encode_utf16().collect::<Vec<_>>();
                        assert_eq!(positions.OriginalTextLength(range), emoji.len());
                        assert_eq!(positions.OriginalText(range), emoji);
                        assert_eq!(positions.SelectedTextForClipboard(backwards, false), emoji);
                    },
                },
            });
            assert_eq!(visits, 1);
            binding.Query(QueryRequest::Selection {
                document: focused.AsNode(),
                query: SelectionQuery::Positions {
                    read: &mut |_| panic!("stale document"),
                },
            });
            // A stale root must not resolve the same node ID on this frame.
            let mut stale_object = false;
            binding.Query(QueryRequest::HasLayoutObject {
                document: focused.AsNode(),
                node,
                result: &mut stale_object,
            });
            assert!(!stale_object);
            let mut stale_items = [ReadingFlowItem::new(FocusNavigationNode(node))];
            binding.Query(QueryRequest::Focus {
                document: focused.AsNode(),
                query: FocusQuery::ReadingOrder {
                    items: &mut stale_items,
                },
            });
            assert_eq!(stale_items[0].order, None);
            let mut stale_facts = None;
            binding.Query(QueryRequest::Focus {
                document: focused.AsNode(),
                query: FocusQuery::Facts {
                    node: FocusNavigationNode(node),
                    result: &mut stale_facts,
                },
            });
            assert!(stale_facts.is_none());
            let mut detached = binding;
            detached.frame = u64::MAX;
            let mut missing = None;
            detached.Query(QueryRequest::ActiveDocument {
                result: &mut missing,
            });
            assert!(missing.is_none());
        });
    });
}
