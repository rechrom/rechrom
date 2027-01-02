//! The DOM owner changes its live objects synchronously, in place, and
//! reports only the `LifecycleInvalidation` the change made dirty
//! (AGENTS.md 1.6, "Live objects change only through their owner").

use dom::style_document::IStyleDocument as _;
use dom::document_mutation::{AppendStyleSheetTo, ApplyDOMMutation};
use dom::dom_mutation::{DOMMutation, DOMMutationError, DOMMutationType};
use dom::persistent_document::{DOMNamespace, PersistentDocument};
use dom::{UserInteractionState, DOM};
use foundation::LifecycleInvalidation;
use std::{cell::RefCell, rc::Rc};

fn no_fragment(_: &mut PersistentDocument, _: &DOMMutation) -> Result<dom::Node, DOMMutationError> {
    unreachable!("no innerHTML mutation in these tests")
}

/// A DOM owner with one `div` connected under the document root.
fn connected_div() -> (Rc<RefCell<DOM>>, usize, u64) {
    let owner = Rc::new(RefCell::new(DOM::new()));
    let (div, id) = {
        let mut dom = owner.borrow_mut();
        let tree = dom.GetDocumentMut();
        let div = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        tree.AppendChild(tree.Root(), div);
        (div, tree.Node(div).Id())
    };
    (owner, div, id)
}

#[test]
fn node_handle_names_one_node_of_one_arena() {
    let mut first = DOM::new();
    let mut second = DOM::new();
    let first_doc = first.GetDocumentMut();
    let first_div = first_doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    let first_text = first_doc.CreateText("text".into());
    let second_doc = second.GetDocumentMut();
    let second_div = second_doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());

    let first_doc = first.GetDocument();
    let second_doc = second.GetDocument();
    let node = first_doc.NodeHandle(first_div);
    let other = second_doc.NodeHandle(second_div);

    assert_eq!(node.Id(), first_doc.Node(first_div).Id());
    assert_eq!(node.ArenaId(), first_doc.ArenaId());
    assert_ne!(node.ArenaId(), other.ArenaId());
    // Equal node ids in two arenas never alias.
    assert_ne!(node.Identity(), other.Identity());
    assert_ne!(node, other);
    assert_eq!(node.Index(first_doc), Some(first_div));
    assert_eq!(node.Index(second_doc), None);

    let element = node.AsElement(first_doc).expect("div is an element");
    assert_eq!(element.AsNode(), node);
    assert_eq!(element.Identity(), node.Identity());
    assert_eq!(first_doc.ElementHandle(first_div), Some(element));
    let text = first_doc.NodeHandle(first_text);
    assert!(text.AsElement(first_doc).is_none());
    assert!(first_doc.ElementHandle(first_text).is_none());
    // A handle checked against another arena is not an element there.
    assert!(node.AsElement(second_doc).is_none());
}

#[test]
fn set_attribute_applies_in_place_and_invalidates_style_only() {
    let (owner, div, id) = connected_div();
    let effects = ApplyDOMMutation(
        &owner,
        &DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id,
            name: "class".into(),
            value: "after".into(),
            ..Default::default()
        },
        no_fragment,
    )
    .unwrap();
    assert_eq!(
        owner
            .borrow()
            .GetDocument()
            .Node(div)
            .FindAttribute("class")
            .map(|attribute| attribute.value.clone()),
        Some("after".to_string())
    );
    // Class changes keep geometry until the computed-style diff. CSS images
    // follow style resolution, so class does not request image discovery.
    assert_eq!(
        effects.invalidation,
        LifecycleInvalidation {
            style: true,
            active_style_sheets: true,
            image_sources: false,
            ..LifecycleInvalidation::NONE
        }
    );
}

#[test]
fn detached_attribute_change_invalidates_nothing() {
    let owner = Rc::new(RefCell::new(DOM::new()));
    let (div, id) = {
        let mut dom = owner.borrow_mut();
        let tree = dom.GetDocumentMut();
        let div = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        (div, tree.Node(div).Id())
    };
    let effects = ApplyDOMMutation(
        &owner,
        &DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id,
            name: "class".into(),
            value: "detached".into(),
            ..Default::default()
        },
        no_fragment,
    )
    .unwrap();
    // DOM semantics still run on the detached node.
    assert!(owner
        .borrow()
        .GetDocument()
        .Node(div)
        .FindAttribute("class")
        .is_some());
    assert!(effects.invalidation.is_empty());
}

#[test]
fn text_and_removal_apply_in_place_and_invalidate_style() {
    let (owner, div, id) = connected_div();
    let text = ApplyDOMMutation(
        &owner,
        &DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: id,
            value: "hello".into(),
            ..Default::default()
        },
        no_fragment,
    )
    .unwrap();
    {
        let dom = owner.borrow();
        let tree = dom.GetDocument();
        let children = tree.Node(div).Children();
        assert_eq!(children.len(), 1);
        assert_eq!(tree.Node(children[0]).Data(), "hello");
    }
    assert!(text.invalidation.style);

    let root_id = {
        let dom = owner.borrow();
        let tree = dom.GetDocument();
        tree.Node(tree.Root()).Id()
    };
    let removed = ApplyDOMMutation(
        &owner,
        &DOMMutation {
            mutation_type: DOMMutationType::kRemoveChild,
            target_node_id: root_id,
            child_node_id: id,
            ..Default::default()
        },
        no_fragment,
    )
    .unwrap();
    assert_eq!(owner.borrow().GetDocument().Node(div).Parent(), None);
    assert!(removed.invalidation.style);
}

#[test]
fn appended_style_sheet_changes_active_sheets() {
    let mut owner = DOM::new();
    let document = owner.GetDocumentMut();
    let sheets_before = document.StyleSheets(None).len();
    let revision_before = document.GetDirtyTraverser().SheetRevision();

    let effects = AppendStyleSheetTo(document, style::ParseCSS("div{color:red}"));

    assert_eq!(document.StyleSheets(None).len(), sheets_before + 1);
    assert!(document.GetDirtyTraverser().SheetRevision() > revision_before);
    // Active-sheet diffing decides geometry, so layout is not invalidated.
    assert_eq!(effects.invalidation, LifecycleInvalidation::STYLE_AND_RESOURCES);
    assert!(effects.invalidation.active_style_sheets);
    assert!(!effects.invalidation.layout);
}

#[test]
fn interaction_state_invalidates_style_only_when_it_changes() {
    let (owner, div, id) = connected_div();
    let mut owner = owner.borrow_mut();
    let element = owner
        .GetDocument()
        .ElementHandle(div)
        .expect("div is an element");
    let mut current = UserInteractionState::default();
    let no_appearance = |_: u64| false;

    // Source: Node::InvalidateIfHasEffectiveAppearance (node.cc:2605-2614):
    // :hover without native appearance repaints nothing.
    let hovered = UserInteractionState {
        hover_element: Some(element),
        ..Default::default()
    };
    let invalidation = owner.SetUserInteractionState(&mut current, hovered, &no_appearance);
    assert_eq!(current.hover_element, Some(element));
    assert_eq!(invalidation, LifecycleInvalidation::STYLE);

    // An unchanged state is no change.
    assert_eq!(
        owner.SetUserInteractionState(&mut current, hovered, &no_appearance),
        LifecycleInvalidation::NONE
    );

    // A focus change always repaints (focus ring, caret).
    let focused = UserInteractionState {
        focused_element: Some(element),
        ..hovered
    };
    let invalidation = owner.SetUserInteractionState(&mut current, focused, &no_appearance);
    assert_eq!(current.focused_element, Some(element));
    assert_eq!(
        invalidation,
        LifecycleInvalidation::STYLE | LifecycleInvalidation::PAINT
    );
    assert!(owner.GetDocument().Query().StyleImpact().paint);
    assert!(owner
        .GetDocument()
        .GetUpdate().NeedsPaint(id));
}

#[test]
fn fonts_need_update_invalidates_style_and_layout() {
    let mut owner = DOM::new();
    let invalidation = owner.FontsNeedUpdate();
    assert!(owner.GetDocument().Query().StyleImpact().layout);
    assert_eq!(
        invalidation,
        LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
    );
}

#[test]
fn image_failure_invalidates_once() {
    let mut owner = DOM::new();
    let source = "https://example.test/missing.png".to_string();
    let first = dom::image_resource::ImageNotifyFailed(&mut owner, source.clone());
    assert!(owner.GetDocument().ImageResourceContentFor(&source).is_some());
    assert_eq!(
        first,
        LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
    );
    // A second failure for an already-failed resource changes nothing.
    assert_eq!(
        dom::image_resource::ImageNotifyFailed(&mut owner, source),
        LifecycleInvalidation::NONE
    );
}

#[test]
fn style_layout_and_paint_acknowledge_only_their_own_work() {
    use dom::style_state::{StyleDependencies, StyleUpdateImpact, StyleUpdateStats};
    let _heap = foundation::LayoutHeapScope::new();
    let (owner, first, first_id) = connected_div();
    let mut owner = owner.borrow_mut();
    let doc = owner.GetDocumentMut();
    let second = doc.CreateElementDefault(DOMNamespace::kHTML, "span".into());
    doc.AppendChild(first, second);
    let second_id = doc.Node(second).Id();
    doc.DidApplyLayoutTree();
    doc.DidCommitPaint();
    let revision = doc.Query().GeometryRevision();

    doc.SetResolvedStyle(first, Default::default());
    doc.SetResolvedStyle(second, Default::default());
    doc.ClearDirty(
        StyleUpdateStats {
            resolved_nodes: 2,
            ..Default::default()
        },
        StyleUpdateImpact::LAYOUT,
        Some(StyleDependencies {
            counters: None,
            reattach: [second_id].into(),
        }),
    );
    assert!(!doc.Query().HasStyleChanges());
    assert_eq!(doc.Query().StyleStats().resolved_nodes, 2);
    assert_eq!(doc.Query().GeometryRevision(), revision.wrapping_add(1));
    assert!(doc.GetUpdate().LayoutStyleNodes().eq([first_id, second_id]));

    doc.DidApplyLocalLayout(&[first_id]);
    doc.ClearDirty(Default::default(), Default::default(), None);
    assert!(doc.GetUpdate().LayoutStyleNodes().eq([second_id]));
    assert!(doc.GetUpdate().NeedsReattach(second_id));
    assert!(doc.GetUpdate().NeedsPaint(first_id));
    doc.DidApplyLayoutTree();
    assert!(!doc.GetUpdate().HasPendingAttachment());
    assert!(doc.GetUpdate().NeedsPaint(second_id));
    assert!(doc.Query().StyleImpact().paint);

    doc.InvalidateAllStyles();
    doc.DidCommitPaint();
    assert!(doc.Query().HasStyleChanges());
    assert!(doc.Query().StyleImpact().IsEmpty());
    assert_eq!(doc.GetUpdate().PaintNodes().len(), 0);
}
