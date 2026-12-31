// Behavioural tests for the PendingInvalidations -> StyleInvalidator chain over
// a live dom::Document (node = arena index), as Blink's
// pending_invalidations_test.cc and style_invalidator_test.cc run it over a
// real Document. Ported from the mock-DOM tests deleted in a760db57.
// cpp: third_party/blink/renderer/core/css/invalidation/pending_invalidations.cc
// cpp: third_party/blink/renderer/core/css/invalidation/style_invalidator.cc

use dom::persistent_document::{
    DOMAttribute, DOMNamespace, DOMShadowRootMode, DOMSlotAssignmentMode, ResolvedNodeStyle,
    StyleChangeType,
};
use dom::Document;
use foundation::{AtomicString, Persistent};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use style_invalidation::invalidation_set::{
    DescendantInvalidationSet, InvalidationLists, InvalidationSet, InvalidationSetRef,
    NthSiblingInvalidationSet, SiblingInvalidationSet,
};
use style_invalidation::pending_invalidations::PendingInvalidations;
use style_invalidation_traversal::{
    IInvalidationTraversalEngine, InvalidationTraversalContext, InvalidationTraversalEngine,
};

/// Roots a fresh ComputedStyle on `node` (Node::GetComputedStyle != nullptr).
fn set_computed_style(document: &mut Document, node: usize, sibling_functions: bool) {
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    let mut builder = ComputedStyleBuilder::from_style(initial);
    if sibling_functions {
        builder.SetHasSiblingFunctions();
    }
    let owner = Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
    let mut resolved = ResolvedNodeStyle::default();
    resolved.SetComputedStyleOwner(owner);
    document.SetResolvedStyle(node, resolved);
}

/// Appends an HTML element with the given class attribute. `styled` elements
/// carry a computed style; unstyled ones stand for display:none subtrees.
fn element(document: &mut Document, parent: usize, tag: &str, classes: &str, styled: bool) -> usize {
    let mut attributes = Vec::new();
    if !classes.is_empty() {
        attributes.push(DOMAttribute {
            local_name: "class".into(),
            value: classes.into(),
            ..Default::default()
        });
    }
    let node = document.CreateElement(DOMNamespace::kHTML, tag.into(), attributes);
    document.AppendChild(parent, node);
    if styled {
        set_computed_style(document, node, false);
    }
    node
}

fn div(document: &mut Document, parent: usize, classes: &str) -> usize {
    element(document, parent, "div", classes, true)
}

fn descendants(class: &str) -> InvalidationSetRef {
    let set = DescendantInvalidationSet::Create();
    set.borrow_mut().AddClass(&AtomicString::from_str(class));
    set
}

fn schedule_descendants(
    pending: &mut PendingInvalidations,
    document: &Document,
    node: usize,
    set: InvalidationSetRef,
) {
    pending.ScheduleInvalidationSetsForNode(
        &InvalidationLists {
            descendants: vec![set],
            siblings: Vec::new(),
        },
        node,
        document,
    );
}

fn schedule_siblings(
    pending: &mut PendingInvalidations,
    document: &Document,
    node: usize,
    sets: Vec<InvalidationSetRef>,
) {
    pending.ScheduleInvalidationSetsForNode(
        &InvalidationLists {
            descendants: Vec::new(),
            siblings: sets,
        },
        node,
        document,
    );
}

// cpp: StyleEngine::InvalidateStyle ->
// StyleInvalidator(pending_invalidations_.GetPendingInvalidationMap())
//     .Invalidate(GetDocument(), GetDocument().documentElement()).
fn invalidate(pending: &mut PendingInvalidations, document: &Document) {
    InvalidationTraversalEngine.Invalidate(&mut InvalidationTraversalContext::new(document, pending));
}

fn change(document: &Document, node: usize) -> StyleChangeType {
    document.GetStyleChangeType(node)
}

#[test]
fn document_schedule_matches_only_descendants_and_clears_all_flags() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let yes = div(document, html, "b");
    let no = div(document, html, "c");
    let document: &Document = document;
    let mut pending = PendingInvalidations::default();
    schedule_descendants(&mut pending, document, document_node, descendants("b"));
    assert!(document.NeedsStyleInvalidation(document_node));
    invalidate(&mut pending, document);
    assert_eq!(change(document, yes), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, no), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, html), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, document_node), StyleChangeType::NoStyleChange);
    assert!(pending.GetPendingInvalidationMap().is_empty());
    for node in [document_node, html, yes, no] {
        assert!(!document.NeedsStyleInvalidation(node));
        assert!(!document.ChildNeedsStyleInvalidation(node));
    }
}

#[test]
fn no_map_entry_for_sibling_set_without_next_sibling() {
    // cpp: pending_invalidations.cc:85-88 (crbug 40257823): no entry is allocated
    // before a schedulable sibling set is found.
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let last = div(document, html, "");
    let document: &Document = document;
    let mut pending = PendingInvalidations::default();
    schedule_siblings(
        &mut pending,
        document,
        last,
        vec![SiblingInvalidationSet::Create(None)],
    );
    assert!(pending.GetPendingInvalidationMap().is_empty());
    assert!(!document.NeedsStyleInvalidation(last));
    assert!(!document.ChildNeedsStyleInvalidation(html));
}

#[test]
fn display_none_does_not_schedule_descendants_or_leak_nth_to_other_children() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let none = element(document, html, "div", "", false);
    let hidden = div(document, none, "b");
    let other = div(document, html, "");
    let visible = div(document, other, "b");
    let document: &Document = document;
    let mut pending = PendingInvalidations::default();
    schedule_descendants(&mut pending, document, none, descendants("b"));
    assert!(pending.GetPendingInvalidationMap().is_empty());
    let nth = NthSiblingInvalidationSet::Create();
    nth.borrow_mut().AddClass(&AtomicString::from_str("b"));
    nth.borrow_mut().SetInvalidatesSelf();
    schedule_siblings(&mut pending, document, none, vec![nth]);
    schedule_descendants(&mut pending, document, other, descendants("b"));
    invalidate(&mut pending, document);
    assert_eq!(change(document, hidden), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, other), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, visible), StyleChangeType::LocalStyleChange);
}

#[test]
fn direct_adjacent_limit_and_sibling_descendants_restore_at_recursion_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let trigger = div(document, html, "");
    let first = div(document, html, "b");
    let nested = div(document, first, "c");
    let second = div(document, html, "b");
    let outside = div(document, second, "c");
    let document: &Document = document;
    let sibling = SiblingInvalidationSet::Create(None);
    sibling.borrow_mut().AddClass(&AtomicString::from_str("b"));
    sibling.borrow_mut().SetInvalidatesSelf();
    sibling
        .borrow_mut()
        .EnsureSiblingDescendants()
        .AddClass(&AtomicString::from_str("c"));
    let mut pending = PendingInvalidations::default();
    schedule_siblings(&mut pending, document, trigger, vec![sibling]);
    invalidate(&mut pending, document);
    assert_eq!(change(document, first), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, nested), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, second), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, outside), StyleChangeType::NoStyleChange);
}

#[test]
fn nth_sets_start_on_parent_and_target_all_matching_children() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let parent = div(document, html, "");
    let a = div(document, parent, "b");
    let b = div(document, parent, "");
    let c = div(document, parent, "b");
    let document: &Document = document;
    let nth = NthSiblingInvalidationSet::Create();
    nth.borrow_mut().AddClass(&AtomicString::from_str("b"));
    nth.borrow_mut().SetInvalidatesSelf();
    let mut pending = PendingInvalidations::default();
    // An nth set is schedulable even on the last child (nth_only path).
    schedule_siblings(&mut pending, document, parent, vec![nth]);
    invalidate(&mut pending, document);
    assert_eq!(change(document, a), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, b), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, c), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, parent), StyleChangeType::NoStyleChange);
}

#[test]
fn shadow_whole_subtree_invalidates_host_and_parts_cross_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let host = div(document, html, "");
    let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
    let part = document.CreateElement(
        DOMNamespace::kHTML,
        "span".into(),
        vec![DOMAttribute {
            local_name: "part".into(),
            value: "label".into(),
            ..Default::default()
        }],
    );
    document.AppendChild(shadow, part);
    set_computed_style(document, part, false);
    let plain = div(document, shadow, "");
    let document: &Document = document;
    let mut pending = PendingInvalidations::default();
    schedule_descendants(&mut pending, document, host, InvalidationSet::PartInvalidationSet());
    invalidate(&mut pending, document);
    assert_eq!(change(document, part), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, plain), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, host), StyleChangeType::NoStyleChange);
    let whole = DescendantInvalidationSet::Create();
    whole.borrow_mut().SetWholeSubtreeInvalid();
    schedule_descendants(&mut pending, document, shadow, whole);
    assert_eq!(change(document, host), StyleChangeType::SubtreeStyleChange);
}

#[test]
fn slotted_sets_match_assigned_elements_and_skip_already_dirty_or_text_nodes() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let host = div(document, html, "");
    let shadow = document.AttachShadowRootWithSlotAssignment(
        host,
        DOMShadowRootMode::kOpen,
        DOMSlotAssignmentMode::kManual,
    );
    let slot = element(document, shadow, "slot", "", true);
    let assigned = div(document, host, "b");
    let dirty = div(document, host, "b");
    let nonmatching = div(document, host, "c");
    let text = document.CreateText("text".into());
    document.AppendChild(host, text);
    document.AssignSlotNodes(slot, vec![assigned, dirty, nonmatching, text]);
    assert_eq!(
        document.FlattenedAssignedNodes(slot),
        vec![assigned, dirty, nonmatching, text]
    );
    let document: &Document = document;
    document.SetNeedsStyleRecalc(dirty, StyleChangeType::SubtreeStyleChange);
    // ::slotted() sets are scheduled inside the shadow tree that owns the
    // slot (RuleFeatureSet's slotted invalidation is scoped to the shadow
    // root's TreeScope).
    let slotted = descendants("b");
    slotted.borrow_mut().SetInvalidatesSlotted();
    let mut pending = PendingInvalidations::default();
    schedule_descendants(&mut pending, document, shadow, slotted);
    schedule_descendants(&mut pending, document, shadow, descendants("c"));
    invalidate(&mut pending, document);
    assert_eq!(change(document, assigned), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, dirty), StyleChangeType::SubtreeStyleChange);
    assert_eq!(change(document, nonmatching), StyleChangeType::NoStyleChange);
    assert_eq!(change(document, text), StyleChangeType::NoStyleChange);
}

#[test]
fn reschedule_removed_siblings_as_parent_descendants_and_deduplicate_by_identity() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let parent = div(document, html, "");
    let removed = div(document, parent, "");
    let other = div(document, parent, "b");
    let sibling = SiblingInvalidationSet::Create(None);
    sibling.borrow_mut().AddClass(&AtomicString::from_str("b"));
    sibling.borrow_mut().SetInvalidatesSelf();
    let mut pending = PendingInvalidations::default();
    {
        let document: &Document = document;
        schedule_siblings(
            &mut pending,
            document,
            removed,
            vec![sibling.clone(), sibling.clone()],
        );
        assert_eq!(
            pending.GetPendingInvalidationMap()[&removed].Siblings().len(),
            1
        );
        // cpp: ContainerNode::RemoveChild -> StyleEngine::NodeWillBeRemoved
        // (PendingInvalidations::RescheduleSiblingInvalidationsAsDescendants)
        // and Node::RemovedFrom (ClearInvalidation), before the unlink.
        pending.RescheduleSiblingInvalidationsAsDescendants(removed, document);
        pending.ClearInvalidation(removed, document);
    }
    document.Remove(removed);
    let document: &Document = document;
    invalidate(&mut pending, document);
    assert_eq!(change(document, other), StyleChangeType::LocalStyleChange);
}

#[test]
fn sibling_as_descendants_marks_subtree_for_whole_subtree_sibling_descendants() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let parent = div(document, html, "");
    let document: &Document = document;
    let sibling = SiblingInvalidationSet::Create(None);
    sibling
        .borrow_mut()
        .EnsureSiblingDescendants()
        .SetWholeSubtreeInvalid();
    let mut pending = PendingInvalidations::default();
    pending.ScheduleSiblingInvalidationsAsDescendants(
        &InvalidationLists {
            descendants: Vec::new(),
            siblings: vec![sibling],
        },
        parent,
        document,
    );
    assert_eq!(change(document, parent), StyleChangeType::SubtreeStyleChange);
    assert!(document.NeedsStyleInvalidation(parent));
}

#[test]
fn sibling_as_descendants_schedules_self_and_sibling_descendants_once() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let parent = div(document, html, "");
    let first = div(document, parent, "b");
    let nested = div(document, first, "c");
    let unrelated = div(document, parent, "d");
    let document: &Document = document;
    let sibling = SiblingInvalidationSet::Create(None);
    sibling.borrow_mut().AddClass(&AtomicString::from_str("b"));
    sibling.borrow_mut().SetInvalidatesSelf();
    sibling
        .borrow_mut()
        .EnsureSiblingDescendants()
        .AddClass(&AtomicString::from_str("c"));
    let mut pending = PendingInvalidations::default();
    let lists = InvalidationLists {
        descendants: Vec::new(),
        siblings: vec![sibling.clone(), sibling],
    };
    pending.ScheduleSiblingInvalidationsAsDescendants(&lists, parent, document);
    assert_eq!(
        pending.GetPendingInvalidationMap()[&parent].Descendants().len(),
        2
    );
    invalidate(&mut pending, document);
    assert_eq!(change(document, first), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, nested), StyleChangeType::LocalStyleChange);
    assert_eq!(change(document, unrelated), StyleChangeType::NoStyleChange);
}

#[test]
fn tree_counting_matches_sibling_function_styles_only_with_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut dom = dom::DOM::new();
    let document = dom.GetDocumentMut();
    let document_node = document.Root();
    let html = div(document, document_node, "");
    let unstyled = element(document, html, "div", "", false);
    let counting = element(document, html, "div", "", false);
    set_computed_style(document, counting, true);
    let document: &Document = document;
    let set = InvalidationSet::TreeCountingInvalidationSet();
    assert!(!set.borrow().InvalidatesElement(document, unstyled));
    assert!(set.borrow().InvalidatesElement(document, counting));
}
