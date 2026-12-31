//! Exercise the installed document services through the Window and frame.
use super::*;
use crate::{
    CSSAnimationEventEngine, DOMParserEngine, DocumentAnimationEngine, DocumentComponents,
    DocumentMutationEngine, DocumentScrollEngine, HTMLFragmentParserEngine,
    ICSSAnimationEventEngine, IDOMParserEngine, IDocumentMutationEngine, IHTMLFragmentParserEngine,
    IMarkupParserEngine, IScrollEventEngine, MarkupParserEngine, ScrollEventEngine,
};
use document::DocumentEffects;
use dom::{dom_mutation::DOMMutationError, node_removal_observer::MutationFocusTurn};

#[derive(Default)]
struct Calls {
    sheets: RefCell<Vec<dom::Node>>,
    parses: RefCell<Vec<dom::Node>>,
    contexts: RefCell<Vec<dom::Node>>,
    detached: RefCell<Vec<dom::Node>>,
    turns: RefCell<Vec<bool>>,
    events: Cell<usize>,
    redirect: Cell<Option<u64>>,
    suppress: Cell<bool>,
    resolved: RefCell<Vec<u64>>,
    enqueued: RefCell<Vec<u64>>,
}

struct Parser(MarkupParserEngine, Rc<Calls>);

impl IMarkupParserEngine for Parser {
    fn Parse(
        &self,
        document: &mut Document,
        mutation: &DOMMutation,
    ) -> Result<(usize, usize), DOMMutationError> {
        self.1.parses.borrow_mut().push(document.RootHandle());
        self.0.Parse(document, mutation)
    }
}

struct Fragments(Rc<Calls>);

impl IHTMLFragmentParserEngine for Fragments {
    fn ParseFragment(
        &self,
        document: &mut Document,
        context: dom::Node,
        markup: &str,
    ) -> Result<dom::Node, DOMMutationError> {
        self.0.contexts.borrow_mut().push(context);
        let markup = match markup {
            "reject" => {
                return Err(DOMMutationError {
                    kind: dom::error::DOMExceptionKind::InvalidArgument,
                    message: "rejected by selected parser",
                })
            }
            "replace" => "<span id=selected>selected</span>",
            _ => markup,
        };
        HTMLFragmentParserEngine.ParseFragment(document, context, markup)
    }
}

struct Detached(Rc<Calls>);

impl IDOMParserEngine for Detached {
    fn ParseFromString(
        &self,
        document: &mut Document,
        mutation: &DOMMutation,
    ) -> Result<dom::Node, DOMMutationError> {
        self.0.detached.borrow_mut().push(document.RootHandle());
        DOMParserEngine.ParseFromString(
            document,
            &DOMMutation {
                value: "<p>selected document</p>".into(),
                utf16_value: None,
                ..mutation.clone()
            },
        )
    }
}

struct Mutations(DocumentMutationEngine, Rc<Calls>);

impl IDocumentMutationEngine for Mutations {
    fn Apply(
        &self,
        owner: &Rc<RefCell<DOM>>,
        mutation: &DOMMutation,
        turn: Option<&mut dyn MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        if mutation.mutation_type == DOMMutationType::kSetInnerHTML {
            self.1.turns.borrow_mut().push(turn.is_some());
        }
        self.0.Apply(owner, mutation, turn)
    }

    fn AppendStyleSheet(
        &self,
        document: &mut Document,
        sheet: cssom::CSSStyleSheet,
    ) -> DocumentEffects {
        self.1.sheets.borrow_mut().push(document.RootHandle());
        self.0.AppendStyleSheet(document, sheet)
    }
}

struct Events(Rc<Calls>);

impl ICSSAnimationEventEngine for Events {
    fn CreateEvent(
        &self,
        event: animation::CSSAnimationEvent,
    ) -> dom::persistent_document::AnimationFrameEvent {
        self.0.events.set(self.0.events.get() + 1);
        let mut record = CSSAnimationEventEngine.CreateEvent(event);
        if let dom::persistent_document::AnimationFrameEventDetail::Animation {
            pseudo_element,
            ..
        } = &mut record.detail
        {
            *pseudo_element = "::before".into();
        }
        record
    }
}

impl IScrollEventEngine for Calls {
    fn EventTarget(
        &self,
        scroller: &dom::persistent_document::DOMNode,
        document_id: u64,
    ) -> Option<u64> {
        self.resolved.borrow_mut().push(scroller.Id());
        if self.suppress.get() {
            return None;
        }
        ScrollEventEngine
            .EventTarget(scroller, document_id)
            .map(|target| self.redirect.get().unwrap_or(target))
    }

    fn Enqueue(&self, targets: &mut Vec<u64>, node_id: u64) {
        self.enqueued.borrow_mut().push(node_id);
        ScrollEventEngine.Enqueue(targets, node_id);
    }
}

fn install(rendering: &mut PageRendering, calls: &Rc<Calls>) {
    let parser = MarkupParserEngine::new(
        Box::new(Fragments(calls.clone())),
        Box::new(Detached(calls.clone())),
    );
    let mutations = DocumentMutationEngine::new(Box::new(Parser(parser, calls.clone())));
    let components = DocumentComponents {
        mutations: Rc::new(Mutations(mutations, calls.clone())),
        animation: Rc::new(DocumentAnimationEngine::new(Box::new(Events(
            calls.clone(),
        )))),
        scroll: Box::new(DocumentScrollEngine::new(calls.clone())),
    };
    rendering.initial.document = Rc::new(DocumentEngine::new(
        rendering.initial.document.Handle(),
        components,
    ));
}

fn scripted_page(calls: &Rc<Calls>) -> Page {
    let context = crate::BrowserContext::default();
    let allocator = context.memory_allocator.child("Page");
    let mut rendering =
        PageRendering::default_in(&allocator, Some(crate::InteractionModule::default()));
    install(&mut rendering, calls);
    let mut config = PageConfig::new(&context, 320., 200., rendering);
    config.allocator = Some(allocator);
    config.scripts = crate::ScriptConfig::Enabled;
    Page::new(config).unwrap()
}

#[test]
fn script_and_parser_borrows_follow_the_selected_document_across_commits() {
    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let mut page = scripted_page(&calls);
        for _ in 0..2 {
            page.ParseDocumentSource("<style>span{width:17px}</style><div id=target></div>")
                .unwrap();
            let owner = page.MainDocument();
            let root = page.Document().GetDocument().RootHandle();
            assert_eq!(calls.sheets.borrow().last(), Some(&root));
            let before = calls.parses.borrow().len();
            calls.contexts.borrow_mut().clear();
            calls.detached.borrow_mut().clear();
            assert!(page
                .Evaluate(
                    "document.getElementById('target').innerHTML = 'replace'",
                    "selected-parser",
                )
                .unwrap()
                .Succeeded());
            assert_eq!(calls.turns.borrow().last(), Some(&true));
            let selected = id(&page.state, "selected");
            let target = id(&page.state, "target");
            let error = owner
                .document
                .ApplyDOMMutation(&DOMMutation {
                    mutation_type: DOMMutationType::kSetInnerHTML,
                    target_node_id: target,
                    value: "reject".into(),
                    ..Default::default()
                })
                .unwrap_err();
            assert_eq!(error.message, "rejected by selected parser");
            assert_eq!(calls.turns.borrow().last(), Some(&false));
            assert!(page
                .Evaluate(
                    r#"
                        const parsed = new DOMParser().parseFromString('replace', 'text/html');
                        if (parsed.body.textContent !== 'selected document') throw Error('wrong detached parser');
                        if (document.getElementById('target').textContent !== 'selected') throw Error('wrong fragment');
                    "#,
                    "selected-document-parser",
                )
                .unwrap()
                .Succeeded());
            assert_eq!(&calls.parses.borrow()[before..], &[root, root, root]);
            assert_eq!(&*calls.detached.borrow(), &[root]);
            let contexts = calls.contexts.borrow();
            assert_eq!(contexts.len(), 2);
            assert!(contexts.iter().all(|node| node.Id() == target));
            let dom = page.Document();
            let tree = dom.GetDocument();
            assert!(tree.IsConnectedToDocument(tree.FindNodeById(selected).unwrap()));
        }
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}

#[test]
fn child_frame_inherits_the_parser_and_owns_its_scroll_queue() {
    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let context = crate::BrowserContext::with_script_provider(None);
        let mut rendering = navigation_engines();
        install(&mut rendering, &calls);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.Navigate(
            "data:text/html,%3Ciframe%20srcdoc=%22%3Cp%3Echild%3C/p%3E%22%3E%3C/iframe%3E",
        )
        .unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.FrameTree().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        let frames = page.state.FrameTree().FramesInTreeOrder();
        let child = frames[1].CurrentDocument().unwrap();
        let (root, target) = {
            let owner = child.document.borrow();
            let tree = owner.GetDocument();
            (
                tree.RootHandle(),
                tree.Node(tree.BodyElement().unwrap()).Id(),
            )
        };
        assert_ne!(root, page.Document().GetDocument().RootHandle());
        frames[1].ApplyDOMMutationWithoutScript(&DOMMutation {
            mutation_type: DOMMutationType::kSetInnerHTML,
            target_node_id: target,
            value: "replace".into(),
            ..Default::default()
        });
        assert_eq!(calls.parses.borrow().last(), Some(&root));
        assert_eq!(calls.contexts.borrow().last().unwrap().Id(), target);
        assert!(calls.detached.borrow().is_empty());
        let before = calls.enqueued.borrow().len();
        child.document.EnqueueScrollEventForScroller(target);
        assert_eq!(calls.enqueued.borrow().len(), before + 1);
        assert!(!page.MainDocument().document.HasPendingScrollEvents());
        let owner = child.document.borrow();
        let tree = owner.GetDocument();
        assert_eq!(
            child.document.TakePendingScrollEvents(),
            [tree.Node(tree.Root()).Id()]
        );
    });
}

#[test]
fn frame_scroll_and_animation_use_separate_document_state() {
    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let context = crate::BrowserContext::with_script_provider(None);
        let mut rendering = layout_engines();
        install(&mut rendering, &calls);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for _ in 0..2 {
            let previous = page.MainDocument();
            previous.document.EnqueueScrollEventForNode(42);
            page.ParseDocumentSource("<div id=s style='height:20px;overflow:hidden'><div style='height:100px'></div></div>").unwrap();
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            let frame = page.state.MainFrame();
            let owner = page.MainDocument();
            assert!(!owner.document.HasPendingScrollEvents());
            assert_eq!(previous.document.TakePendingScrollEvents(), [42]);
            let node_id = id(&page.state, "s");
            let offset = Offset { x: 0., y: 10. };
            let root = {
                let owner = page.Document();
                let tree = owner.GetDocument();
                tree.Node(tree.Root()).Id()
            };
            calls.enqueued.borrow_mut().clear();
            calls.resolved.borrow_mut().clear();
            calls.redirect.set(Some(root));
            for _ in 0..2 {
                frame.SetScrollOffset(ScrollMutation {
                    target_node_id: node_id,
                    offset,
                    scroll_type:
                        layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
                });
            }
            assert_eq!(&*calls.resolved.borrow(), &[node_id]);
            assert_eq!(&*calls.enqueued.borrow(), &[root]);
            owner.document.EnqueueScrollEventForScroller(node_id);
            assert_eq!(owner.document.TakePendingScrollEvents(), [root]);
            calls.redirect.set(None);
            owner.document.DidCompositorScroll(node_id, offset, offset);
            assert!(!owner.document.HasPendingScrollEvents());
            assert_eq!(&*calls.enqueued.borrow(), &[root, root]);
            assert_eq!(&*calls.resolved.borrow(), &[node_id, node_id]);
            let batch = owner.document.TakePendingScrollUpdates();
            assert!(batch.compositor_owned);
            assert_eq!(batch.updates.len(), 1);
            assert_eq!(batch.updates[0].node_id, node_id);
            assert_eq!(batch.updates[0].before, Offset::default());

            let events = calls.events.get();
            frame.ApplyAnimationOutput(animation::AnimationOutput {
                document: vec![animation::DocumentMutation::SetPropertyFlags(vec![
                    animation::AnimationPropertyFlags {
                        node_id,
                        transform: true,
                        opacity: false,
                    },
                ])],
                events: [node_id, u64::MAX]
                    .map(|node_id| animation::CSSAnimationEvent {
                        node_id,
                        event_type: "animationstart",
                        detail: animation::CSSAnimationEventDetail::Animation {
                            animation_name: "fixture".into(),
                            elapsed_time: 0.,
                        },
                    })
                    .into(),
                ..Default::default()
            });
            let dom = page.Document();
            assert_eq!(
                dom.GetDocument().AnimationPropertyFlags(node_id),
                (true, false)
            );
            if animation::CSS_ANIMATIONS_ENABLED {
                assert_eq!(
                    calls.events.get(),
                    events + 1,
                    "only live targets reach the delegate"
                );
                assert!(owner.document.HasPendingScrollEvents());
                let pending = dom.GetDocument().TakePendingAnimationFrameEvents();
                assert_eq!(pending.len(), 1);
                assert_eq!(pending[0].node_id, node_id);
                assert!(matches!(&pending[0].detail,
                    dom::persistent_document::AnimationFrameEventDetail::Animation { pseudo_element, .. }
                        if pseudo_element == "::before"));
            }
        }
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}

#[test]
fn layout_clamps_use_the_selected_scroll_policy_and_dispatch_in_the_window() {
    crate::test_thread::run(|| {
        let calls = Rc::new(Calls::default());
        let mut page = scripted_page(&calls);
        for _ in 0..2 {
            page.ParseDocumentSource(
                "<!doctype html><div id=s style='height:20px;overflow:auto'><div id=inner style='height:160px'></div></div>"
            ).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            let doc = page.MainDocument();
            let node_id = id(&page.state, "s");
            let root = doc.document.borrow().GetDocument().RootHandle().Id();
            let eval = |page: &mut Page, script| {
                let result = page.Evaluate(script, "layout-scroll").unwrap();
                assert!(result.Succeeded(), "{:?}", result.exception);
            };
            eval(
                &mut page,
                r#"
                window.received = [];
                document.addEventListener('scroll', () => received.push('document'));
                document.getElementById('s').addEventListener('scroll', () => received.push('scroller'));
            "#,
            );
            // The event policy can suppress a notification without losing the
            // dirty scroller. Layout will publish its final offset below.
            calls.resolved.borrow_mut().clear();
            calls.enqueued.borrow_mut().clear();
            calls.suppress.set(true);
            page.state.MainFrame().SetScrollOffset(ScrollMutation {
                target_node_id: node_id,
                offset: Offset { x: 0., y: 60. },
                scroll_type:
                    layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
            });
            assert_eq!(&*calls.resolved.borrow(), &[node_id]);
            assert!(!doc.document.HasPendingScrollEvents());
            assert_eq!(doc.document.PendingScrollUpdateCount(), 1);
            // A missing node and a non-element must not reach the delegate.
            doc.document.DidLayoutScroll(&[u64::MAX, root]);
            assert_eq!(&*calls.resolved.borrow(), &[node_id]);
            assert_eq!(doc.document.PendingScrollUpdateCount(), 1);

            calls.suppress.set(false);
            calls.redirect.set(Some(root));
            eval(
                &mut page,
                r#"
                document.getElementById('inner').style.height = '8px';
                if (document.getElementById('s').scrollTop !== 0) throw Error('expected a clamp');
                if (received.length) throw Error('event dispatched during layout');
            "#,
            );
            assert_eq!(&*calls.resolved.borrow(), &[node_id, node_id]);
            assert_eq!(&*calls.enqueued.borrow(), &[root]);
            assert!(!doc.document.HasPendingScrollUpdates());
            let window = page.state.MainFrame().DomWindow().unwrap();
            assert!(window.DispatchScrollEvents());
            assert!(!window.DispatchScrollEvents());
            eval(
                &mut page,
                r#"
                if (received.join(',') !== 'document') throw Error('wrong target ' + received);
            "#,
            );
            calls.redirect.set(None);
        }
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}
