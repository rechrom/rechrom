//! `DocumentEngine` changes the scroll, viewport and animation state it owns
//! synchronously, in place, and reports only the `LifecycleInvalidation` the
//! change made dirty (AGENTS.md 1.6, "Live objects change only through their
//! owner"). The scroll offset itself lives on Layout's resident
//! PaintLayerScrollableArea; the Document records the scroll event and the
//! pending paint-property update.

use document::{DocumentEngine, IDocumentEngine};
use dom::persistent_document::DOMNamespace;
use foundation::LifecycleInvalidation;
use layout::values::Offset;
use layout_style::style::scroll_enums::mojom::blink::ScrollType;

use document::{ScrollInput, ScrollMutation};
use layout::queries::scroll::ScrollOffsetUpdate;

fn connected_div(engine: &DocumentEngine) -> u64 {
    let mut owner = engine.borrow_mut();
    let tree = owner.GetDocumentMut();
    let div = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    tree.AppendChild(tree.Root(), div);
    tree.Node(div).Id()
}

// Source: ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc):
// an unchanged offset is a no-op.
#[test]
fn set_scroll_offset_applies_in_place_and_invalidates_scroll_offset_only() {
    let engine = DocumentEngine::default();
    let node_id = connected_div(&engine);
    let offset = Offset { x: 0.0, y: 40.0 };

    let change = ScrollOffsetUpdate { target_node_id: node_id, before: Offset::default(), offset };
    let first = engine.DidScrollOffset(change, false, true);
    assert_eq!(first, LifecycleInvalidation::SCROLL_OFFSET);
    assert_eq!(engine.PendingScrollUpdateCount(), 1);
    assert!(engine.HasPendingScrollEvents());
    let unchanged = ScrollOffsetUpdate { before: offset, ..change };
    assert_eq!(engine.DidScrollOffset(unchanged, false, true), LifecycleInvalidation::NONE);
    let pending = engine.TakePendingScrollUpdates();
    assert_eq!(pending.updates.len(), 1);
    assert!(!pending.compositor_owned);
}

#[test]
fn compositor_scroll_is_always_queued_as_compositor_owned() {
    let engine = DocumentEngine::default();
    let node_id = connected_div(&engine);
    let offset = Offset { x: 5.0, y: 0.0 };

    let change = ScrollOffsetUpdate { target_node_id: node_id, before: Offset::default(), offset };
    assert_eq!(engine.DidScrollOffset(change, true, true), LifecycleInvalidation::SCROLL_OFFSET);
    assert_eq!(engine.TakePendingScrollEvents(), [node_id]);
    let same = ScrollOffsetUpdate { before: offset, ..change };
    assert_eq!(engine.DidScrollOffset(same, true, true), LifecycleInvalidation::SCROLL_OFFSET);
    assert!(!engine.HasPendingScrollEvents());
    let pending = engine.TakePendingScrollUpdates();
    assert_eq!(
        pending.updates,
        [document::PendingScrollUpdate {
            node_id,
            before: Offset::default()
        }]
    );
    assert!(pending.compositor_owned);
}

#[test]
fn scroll_output_is_passive_ordered_and_does_not_consume_tree_work() {
    let engine = DocumentEngine::default();
    let id = connected_div(&engine);
    engine.Apply(document::DocumentInput::AttachView);
    for y in [2., 7.] {
        engine.UpdateScroll(ScrollInput::Offset(ScrollMutation {
            target_node_id: id, offset: Offset { x: 0., y }, scroll_type: ScrollType::kProgrammatic,
        }));
    }
    for expected in [2., 7.] {
        let update = engine.GetUpdate();
        assert!(!update.tree_changed && update.fullscreen_scroll_block_changed.is_none());
        let Some(ScrollInput::Offset(m)) = update.scroll_changed else { panic!("expected offset") };
        assert_eq!((m.target_node_id, m.offset.y), (id, expected));
    }
    let update = engine.GetUpdate();
    assert!(update.scroll_changed.is_none());
    assert!(update.tree_changed);
    assert_eq!(update.fullscreen_scroll_block_changed, Some(false));
    assert!(engine.GetUpdate().fullscreen_scroll_block_changed.is_none());
    assert!(!engine.HasPendingScrollEvents() && !engine.HasPendingScrollUpdates());
}

#[test]
fn animation_property_flags_invalidate_style_only_when_changed() {
    let engine = DocumentEngine::default();
    let node_id = connected_div(&engine);
    let flags = || {
        animation_data::DocumentMutation::SetPropertyFlags(vec![
            animation_data::AnimationPropertyFlags {
                node_id,
                transform: true,
                opacity: false,
            },
        ])
    };

    let effects = engine.ApplyAnimationMutation(flags());
    assert_eq!(
        engine
            .borrow()
            .GetDocument()
            .AnimationPropertyFlags(node_id),
        (true, false)
    );
    assert_eq!(effects.invalidation, LifecycleInvalidation::STYLE);

    assert_eq!(
        engine.ApplyAnimationMutation(flags()).invalidation,
        LifecycleInvalidation::NONE
    );
}

// Replace the entire markup engine. Validating just its built-in children
// cannot protect the DOM transaction when this parser is selected.
#[test]
fn markup_replacement_rejects_foreign_fragments_and_missing_documents() {
    use document::{DocumentComponents, DocumentMutationEngine, IMarkupParserEngine};
    use dom::{
        dom_mutation::{DOMMutation, DOMMutationError, DOMMutationType},
        error::DOMExceptionKind,
        Document, Node, DOM,
    };
    use std::{cell::RefCell, rc::Rc};

    struct WrongResult(Node);
    impl IMarkupParserEngine for WrongResult {
        fn Parse(
            &self,
            doc: &mut Document,
            request: &DOMMutation,
        ) -> Result<Node, DOMMutationError> {
            if request.mutation_type == DOMMutationType::kParseFromString {
                return Ok(doc.RootHandle());
            }
            Ok(self.0)
        }
    }

    let mut local = DOM::new();
    let mut other = DOM::new();
    let doc = local.GetDocumentMut();
    let fragment = doc.CreateDocumentFragment();
    let unrelated = doc.AppendText(fragment, "unrelated");
    let foreign = other.GetDocumentMut().CreateDocumentFragment();
    let supplied = other.GetDocument().NodeHandle(foreign);
    assert_eq!(doc.Node(fragment).Id(), supplied.Id());
    let parent = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    let target = doc.CreateElementDefault(DOMNamespace::kHTML, "p".into());
    doc.AppendChild(doc.Root(), parent);
    doc.AppendChild(parent, target);
    let old = doc.AppendText(target, "old");
    let target_id = doc.Node(target).Id();
    let engine = DocumentEngine::new(
        Rc::new(RefCell::new(local)),
        DocumentComponents {
            mutations: Rc::new(DocumentMutationEngine::new(Box::new(WrongResult(supplied)))),
            ..Default::default()
        },
    );

    for mutation_type in [
        DOMMutationType::kSetInnerHTML,
        DOMMutationType::kSetOuterHTML,
        DOMMutationType::kInsertAdjacentHTML,
    ] {
        let request = DOMMutation {
            mutation_type,
            target_node_id: target_id,
            source_node_id: target_id,
            value: "new".into(),
            ..Default::default()
        };
        let error = engine.ApplyDOMMutation(&request).unwrap_err();
        assert_eq!(error.kind, DOMExceptionKind::LogicError);
        let owner = engine.borrow();
        let doc = owner.GetDocument();
        assert_eq!(doc.Node(parent).Children(), [target]);
        assert_eq!(doc.Node(target).Children(), [old]);
        assert_eq!(doc.Node(fragment).Children(), [unrelated]);
    }

    let request = DOMMutation::ParseFromString(
        engine.borrow().GetDocument(),
        "text/html",
        "<p>new</p>".into(),
        None,
    );
    let error = engine.ApplyDOMMutation(&request).unwrap_err();
    assert_eq!(error.kind, DOMExceptionKind::LogicError);
    assert_eq!(
        engine.borrow().GetDocument().NextNodeId(),
        request.child_node_id
    );
}
