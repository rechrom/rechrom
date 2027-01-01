//! Replace one whole branch at a time. The separate document_assembly
//! tests exercise the children of the standard implementations.
use super::*;
use crate::{
    DocumentComponents, IDocumentAnimationEngine, IDocumentEngine, IDocumentMutationEngine,
    IDocumentScrollEngine,
};
use document::{DocumentEffects, PendingScrollUpdate, PendingScrollUpdates};
use dom::{
    document_mutation, dom_mutation::DOMMutationError, node_removal_observer::MutationFocusTurn,
    persistent_document::DOMNode,
};
use foundation::LifecycleInvalidation;
use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use std::rc::Weak;

type Arena = RefCell<DOM>;

// The root selects the value of one attribute according to the commit
// that produced it. Keep all other calls on the adopted document.
struct Owner {
    inner: Rc<dyn IDocumentEngine>,
    commits: Rc<RefCell<Vec<Weak<Arena>>>>,
    views: Rc<RefCell<Vec<(usize, bool)>>>,
    generation: usize,
}

macro_rules! forward {
    ($(fn $method:ident($($arg:ident: $ty:ty),*) $(-> $result:ty)?;)+) => {
        $(fn $method(&self, $($arg: $ty),*) $(-> $result)? {
            self.inner.$method($($arg),*)
        })+
    };
}

impl IDocumentEngine for Owner {
    fn for_document(&self, dom: Rc<Arena>) -> Rc<dyn IDocumentEngine> {
        self.commits.borrow_mut().push(Rc::downgrade(&dom));
        Rc::new(Self {
            inner: self.inner.for_document(dom),
            commits: self.commits.clone(),
            views: self.views.clone(),
            generation: self.generation + 1,
        })
    }

    fn Apply(&self, input: document::DocumentInput<'_>) {
        match &input {
            document::DocumentInput::AttachView => self.views.borrow_mut().push((self.generation, true)),
            document::DocumentInput::RetireView { .. } => self.views.borrow_mut().push((self.generation, false)),
            _ => {}
        }
        self.inner.Apply(input);
    }

    fn ApplyDOMMutationInTurn(
        &self,
        request: &DOMMutation,
        turn: Option<&mut dyn MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        if request.mutation_type == DOMMutationType::kSetAttribute && request.name == "data-owner" {
            let mut selected = request.clone();
            selected.value = format!("owner-{}", self.generation);
            return self.inner.ApplyDOMMutationInTurn(&selected, turn);
        }
        self.inner.ApplyDOMMutationInTurn(request, turn)
    }

    forward! {
        fn arena() -> &Rc<Arena>;
        fn Update(update: document::DocumentUpdate<'_>) -> bool;
        fn AttachFrame(frame: Rc<dyn dom::content_frames::ContentFrameSource>) -> Result<(), dom::content_frames::FrameOwnerError>;
        fn BeginForcedUpdate(node: u64, phase: dom::persistent_document::DisplayLockForcedPhase, include_self: bool) -> Option<dom::persistent_document::DisplayLockForcedScopeHandle>;
        fn TakeDisplayLockObservations() -> Vec<(u64, bool)>;
        fn TakeScrollMarkerUpdates() -> Vec<(u64, u64, bool)>;
        fn HasRenderableRoot() -> bool;
        fn AppendStyleSheetTo(tree: &mut Document, sheet: cssom::CSSStyleSheet) -> DocumentEffects;
        fn DidLoadSVGResourceDocument(url: &str, text: Option<String>) -> LifecycleInvalidation;
        fn ApplyAnimationMutation(m: animation::DocumentMutation) -> DocumentEffects;
        fn EnqueueCSSAnimationEvents(events: Vec<animation::CSSAnimationEvent>) -> LifecycleInvalidation;
        fn ScrollEventTarget(id: u64) -> Option<u64>;
        fn EnqueueScrollEventForScroller(id: u64);
        fn DidLayoutScroll(ids: &[u64]);
        fn UpdateScroll(input: document::ScrollInput);
        fn GetUpdate() -> document::DocumentLayoutUpdate;
        fn DidScrollOffset(change: layout::queries::scroll::ScrollOffsetUpdate, compositor: bool, is_local_root: bool) -> LifecycleInvalidation;
        fn HasPendingScrollUpdates() -> bool;
        fn PendingScrollUpdateCount() -> usize;
        fn TakePendingScrollUpdates() -> PendingScrollUpdates;
        fn DropPendingScrollUpdate(id: u64);
        fn EnqueueScrollEventForNode(id: u64);
        fn HasPendingScrollEvents() -> bool;
        fn TakePendingScrollEvents() -> Vec<u64>;
    }
}

#[test]
fn page_uses_the_selected_owner_after_each_commit() {
    crate::test_thread::run(|| {
        let commits = Rc::new(RefCell::new(Vec::new()));
        let views = Rc::new(RefCell::new(Vec::new()));
        let owner = Rc::new(Owner {
            views: views.clone(),
            inner: Rc::new(DocumentEngine::default()),
            commits: commits.clone(),
            generation: 0,
        });
        let context = crate::BrowserContext::with_script_provider(None);
        let initial = DocumentEngines::new(
            owner.clone(),
            None,
            None,
            Box::new(crate::AnimationEngine::WithoutScript()),
        );
        let rendering = PageRendering::new(
            initial,
            std::rc::Rc::new(crate::DocumentParserEngine::default()),
            crate::page_resource_fetch_engine(),
            crate::page_decode_engine(Default::default()),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        assert!(std::ptr::addr_eq(
            owner.as_ref(),
            page.MainDocument().document.as_ref()
        ));
        drop(owner);
        for generation in 1..=2 {
            page.ParseDocumentSource("<p id=target></p>").unwrap();
            let current = page.MainDocument();
            let committed = commits.borrow()[generation - 1].upgrade().unwrap();
            assert!(Rc::ptr_eq(current.document.arena(), &committed));
            let target = id(&page.state, "target");
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: target,
                name: "data-owner".into(),
                value: "caller".into(),
                ..Default::default()
            })
            .unwrap();
            let dom = committed.borrow();
            let tree = dom.GetDocument();
            let node = tree.Node(tree.FindNodeById(target).unwrap());
            assert_eq!(
                node.FindAttribute("data-owner").unwrap().value,
                format!("owner-{generation}")
            );
        }
        assert_eq!(&*views.borrow(), &[(0, true), (0, false), (1, true), (1, false), (2, true)]);
        drop(page);
        assert_eq!(commits.borrow().len(), 2);
        assert_eq!(Rc::strong_count(&commits), 1);
    });
}

// A host may support text-only fragments and decline independent documents.
// Exercise recovery through the Window without constructing a markup engine.
struct TextOnly(Rc<RefCell<Vec<DOMMutationType>>>);

impl IDocumentMutationEngine for TextOnly {
    fn Apply(
        &self,
        owner: &Rc<Arena>,
        request: &DOMMutation,
        turn: Option<&mut dyn MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        document_mutation::ApplyDOMMutationInTurn(
            owner,
            request,
            |tree, request| {
                self.0.borrow_mut().push(request.mutation_type);
                if request.mutation_type == DOMMutationType::kParseFromString {
                    return Err(DOMMutationError {
                        kind: dom::error::DOMExceptionKind::NotSupportedError,
                        message: "text-only document",
                    });
                }
                let fragment = tree.CreateDocumentFragment();
                tree.AppendText(fragment, &request.value);
                Ok(tree.NodeHandle(fragment))
            },
            turn,
        )
    }

    fn AppendStyleSheet(
        &self,
        tree: &mut Document,
        sheet: cssom::CSSStyleSheet,
    ) -> DocumentEffects {
        document_mutation::AppendStyleSheetTo(tree, sheet)
    }
}

fn select(rendering: &mut PageRendering, components: DocumentComponents) {
    let arena = rendering.initial.document.Handle();
    rendering.initial.document = Rc::new(DocumentEngine::new(arena, components));
}

#[test]
fn selected_mutations_recover_from_a_window_exception_without_a_parser() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let mut rendering = PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(crate::InteractionModule::default()),
        );
        let calls = Rc::new(RefCell::new(Vec::new()));
        select(
            &mut rendering,
            DocumentComponents {
                mutations: Rc::new(TextOnly(calls.clone())),
                ..Default::default()
            },
        );
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.scripts = ScriptConfig::Enabled;
        let mut page = Page::new(config).unwrap();
        for _ in 0..2 {
            page.ParseDocumentSource("<div id=target>original</div>")
                .unwrap();
            let result = page.Evaluate(r#"
                const el = document.getElementById('target');
                let caught;
                try { new DOMParser().parseFromString('<p/>', 'text/html'); }
                catch (e) { caught = e.name; }
                if (caught !== 'NotSupportedError' || el.textContent !== 'original') throw Error('failure');
                el.innerHTML = '<b>literal</b>';
                if (el.textContent !== '<b>literal</b>') throw Error('fallback');
            "#, "text-only").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert_eq!(
                calls.take(),
                [
                    DOMMutationType::kParseFromString,
                    DOMMutationType::kSetInnerHTML
                ]
            );
        }
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}

// This application service admits only opacity and publishes a single
// notification per batch. The frame still owns the actual animation clock.
struct OpacityOnly(Rc<RefCell<Vec<&'static str>>>);

impl IDocumentAnimationEngine for OpacityOnly {
    fn Apply(&self, owner: &mut DOM, mutation: animation::DocumentMutation) -> bool {
        let animation::DocumentMutation::SetPropertyFlags(flags) = mutation else {
            return false;
        };
        self.0.borrow_mut().push("apply");
        owner.GetDocumentMut().SetAnimationPropertyFlags(
            flags
                .into_iter()
                .map(|flag| (flag.node_id, false, flag.opacity)),
        )
    }

    fn EnqueueEvents(&self, tree: &Document, events: Vec<animation::CSSAnimationEvent>) -> bool {
        let Some(first) = events.first() else {
            return false;
        };
        self.0.borrow_mut().push("notify");
        assert_eq!(tree.AnimationPropertyFlags(first.node_id), (false, true));
        tree.EnqueueAnimationFrameEvent(first.node_id, "sampled");
        true
    }
}

#[test]
fn frame_delivers_samples_before_events_to_the_selected_application_service() {
    crate::test_thread::run(|| {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let context = crate::BrowserContext::with_script_provider(None);
        let mut rendering = layout_engines();
        select(
            &mut rendering,
            DocumentComponents {
                animation: Rc::new(OpacityOnly(calls.clone())),
                ..Default::default()
            },
        );
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for _ in 0..2 {
            page.ParseDocumentSource("<div id=target></div>").unwrap();
            let node_id = id(&page.state, "target");
            calls.borrow_mut().clear();
            let event = animation::CSSAnimationEvent {
                node_id,
                event_type: "animationstart",
                detail: animation::CSSAnimationEventDetail::Animation {
                    animation_name: "fixture".into(),
                    elapsed_time: 0.,
                },
            };
            page.state
                .MainFrame()
                .ApplyAnimationOutput(animation::AnimationOutput {
                    document: vec![animation::DocumentMutation::SetPropertyFlags(vec![
                        animation::AnimationPropertyFlags {
                            node_id,
                            transform: true,
                            opacity: true,
                        },
                    ])],
                    events: vec![event.clone(), event],
                    ..Default::default()
                });
            let dom = page.Document();
            let tree = dom.GetDocument();
            assert_eq!(tree.AnimationPropertyFlags(node_id), (false, true));
            let events = tree.TakePendingAnimationFrameEvents();
            if animation::CSS_ANIMATIONS_ENABLED {
                assert_eq!(calls.take(), ["apply", "notify"]);
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].event_type, "sampled");
                assert_eq!(events[0].node_id, node_id);
            } else {
                assert_eq!(calls.take(), ["apply"]);
                assert!(events.is_empty());
            }
        }
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}

// Only the document receives scroll events. Retain the latest origin
// for each scroller, including an unchanged compositor acknowledgement.
#[derive(Default)]
struct LatestScroll {
    created: Rc<Cell<usize>>,
    target: Cell<Option<u64>>,
    updates: RefCell<PendingScrollUpdates>,
}

impl IDocumentScrollEngine for LatestScroll {
    fn for_document(&self) -> Box<dyn IDocumentScrollEngine> {
        self.created.set(self.created.get() + 1);
        Box::new(Self {
            created: self.created.clone(),
            ..Default::default()
        })
    }

    fn EventTarget(&self, _: &DOMNode, document_id: u64) -> Option<u64> {
        Some(document_id)
    }

    fn QueueUpdate(&self, node_id: u64, before: Offset, compositor_owned: bool) {
        self.DropUpdate(node_id);
        let mut pending = self.updates.borrow_mut();
        pending
            .updates
            .push(PendingScrollUpdate { node_id, before });
        pending.compositor_owned = compositor_owned;
    }

    fn PendingUpdateCount(&self) -> usize {
        self.updates.borrow().updates.len()
    }

    fn TakeUpdates(&self) -> PendingScrollUpdates {
        self.updates.take()
    }

    fn DropUpdate(&self, node_id: u64) {
        self.updates
            .borrow_mut()
            .updates
            .retain(|item| item.node_id != node_id);
    }

    fn EnqueueEvent(&self, id: u64) {
        self.target.set(Some(id));
    }

    fn HasEvents(&self) -> bool {
        self.target.get().is_some()
    }

    fn TakeEvents(&self) -> Vec<u64> {
        self.target.take().into_iter().collect()
    }
}

#[test]
fn selected_scroll_service_keeps_its_policy_and_replaces_both_queues() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut rendering = layout_engines();
        let scroll = LatestScroll::default();
        let created = scroll.created.clone();
        select(
            &mut rendering,
            DocumentComponents {
                scroll: Box::new(scroll),
                ..Default::default()
            },
        );
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for generation in 1..=2 {
            let old = page.MainDocument();
            let offset = Offset { x: 0., y: 10. };
            // Leave both queues populated on the first real scroller when
            // the second navigation replaces it.
            let previous = (generation == 2).then(|| {
                let scroller = id(&page.state, "s");
                let root = page.Document().GetDocument().RootHandle().Id();
                old.UpdateScroll(document::ScrollInput::Offset(ScrollMutation {
                    target_node_id: scroller, offset: Offset::default(), scroll_type: ScrollType::kCompositor,
                }), true);
                (scroller, root)
            });
            page.ParseDocumentSource("<div id=s style='height:20px;overflow:hidden'><div style='height:100px'></div></div>").unwrap();
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            let current = page.MainDocument();
            assert_eq!(created.get(), generation);
            assert!(!current.document.HasPendingScrollEvents());
            assert!(!current.document.HasPendingScrollUpdates());
            if let Some((scroller, root)) = previous {
                assert_eq!(old.document.TakePendingScrollEvents(), [root]);
                let pending = old.document.TakePendingScrollUpdates();
                assert_eq!(pending.updates.len(), 1);
                assert_eq!(pending.updates[0].node_id, scroller);
            }
            let node_id = id(&page.state, "s");
            page.state.MainFrame().SetScrollOffset(ScrollMutation {
                target_node_id: node_id,
                offset,
                scroll_type: ScrollType::kProgrammatic,
            });
            let root = page.Document().GetDocument().RootHandle().Id();
            assert_eq!(current.document.TakePendingScrollEvents(), [root]);
            let ack = current.UpdateScroll(document::ScrollInput::Offset(ScrollMutation {
                target_node_id: node_id, offset, scroll_type: ScrollType::kCompositor,
            }), true);
            assert!(!ack.scroll_changed);
            assert_eq!(ack.invalidation, LifecycleInvalidation::SCROLL_OFFSET);
            assert!(!current.document.HasPendingScrollEvents());
            let pending = current.document.TakePendingScrollUpdates();
            assert!(pending.compositor_owned);
            assert_eq!(pending.updates.len(), 1);
            assert_eq!(pending.updates[0].node_id, node_id);
            assert_eq!(pending.updates[0].before, offset);
        }
        drop(page);
        assert_eq!(Rc::strong_count(&created), 1);
    });
}
