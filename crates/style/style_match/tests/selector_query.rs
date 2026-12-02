// SelectorQuery execution over a live dom::Document, through the
// querySelector / matches / closest doors (SelectorDocumentState), as Blink's
// selector_query_test.cc runs over a real Document. Ported from the mock
// backend DFA tests deleted in 8a18ad13.
// cpp: third_party/blink/renderer/core/css/selector_query.cc

use dom::persistent_document::{DOMAttribute, DOMNamespace};
use dom::Document;
use style_match::selector_document::SelectorDocumentState;
use style_match::selector_query::SelectorQuery;

fn element(d: &mut Document, parent: usize, id: &str, class: &str) -> usize {
    let i = d.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    for (name, value) in [("id", id), ("class", class)] {
        if !value.is_empty() {
            d.SetAttribute(
                i,
                DOMAttribute {
                    local_name: name.into(),
                    value: value.into(),
                    ..Default::default()
                },
            );
        }
    }
    d.AppendChild(parent, i);
    i
}

fn attribute(d: &mut Document, element: usize, name: &str, value: &str) {
    d.SetAttribute(
        element,
        DOMAttribute {
            local_name: name.into(),
            value: value.into(),
            ..Default::default()
        },
    );
}

fn html(d: &mut Document) -> usize {
    let root = d.Root();
    let i = d.CreateElementDefault(DOMNamespace::kHTML, "html".into());
    d.AppendChild(root, i);
    i
}

/// Every element below `root` (exclusive) in tree order.
fn descendants(d: &Document, root: usize, out: &mut Vec<usize>) {
    for &child in d.Node(root).Children() {
        if d.Node(child).Type() == dom::DOMNodeType::kElement {
            out.push(child);
            descendants(d, child, out);
        }
    }
}

/// QueryAll and QueryFirst agree with `expected`; when the selector has no
/// :scope dependency, the fast/DFA path also agrees with Element::matches on
/// every descendant (Blink's SelectorQuery::ExecuteSlow oracle).
fn result(
    state: &mut SelectorDocumentState,
    d: &Document,
    root: usize,
    selector: &str,
    expected: &[usize],
) {
    assert_eq!(
        state.QueryAll(d, root, selector).unwrap(),
        expected,
        "querySelectorAll({selector})"
    );
    assert_eq!(
        state.QueryFirst(d, root, selector).unwrap(),
        expected.first().copied(),
        "querySelector({selector})"
    );
    if !selector.contains(":scope") {
        let mut all = Vec::new();
        descendants(d, root, &mut all);
        let slow: Vec<usize> = all
            .into_iter()
            .filter(|&e| state.Matches(d, e, selector).unwrap())
            .collect();
        assert_eq!(slow, expected, "matches({selector}) over the subtree");
    }
}

#[test]
fn excludes_root_and_keeps_tree_order_with_bloom_pruning() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "target");
    let n2 = element(d, n1, "", "miss");
    let n3 = element(d, n2, "", "target");
    let n4 = element(d, n1, "", "miss");
    let n5 = element(d, n4, "", "");
    let n6 = element(d, n1, "", "target");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    result(&mut state, d, n1, ".target", &[n3, n6]);
    let all = state.QueryAll(d, n1, ".target").unwrap();
    assert_eq!(all.len(), 2);
    if cfg!(debug_assertions) {
        // QueryStats are counted only in debug builds.
        assert!(SelectorQuery::LastQueryStats().skipped_subtree > 0);
    }
    assert!(state.Matches(d, n1, ".target").unwrap());
    assert_eq!(state.Closest(d, n5, ".target").unwrap(), Some(n1));
}

#[test]
fn sibling_states_reset_for_children_and_strict_combinators_recheck() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "");
    let n2 = element(d, n1, "", "a");
    let n3 = element(d, n2, "", "b");
    let _n4 = element(d, n3, "", "c");
    let n5 = element(d, n1, "", "gap");
    let _n6 = element(d, n5, "", "c");
    let n7 = element(d, n1, "", "b");
    let n8 = element(d, n7, "", "c");
    let n9 = element(d, n1, "", "b");
    let n10 = element(d, n9, "", "c");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    // .a ~ .b .c matches descendants of later siblings, not children of .a.
    result(&mut state, d, n1, ".a ~ .b .c", &[n8, n10]);
    // .a + .b > .c cannot jump across the gap sibling.
    result(&mut state, d, n1, ".a + .b > .c", &[]);
}

#[test]
fn ancestors_before_root_and_closest_scope_use_real_checker() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "a");
    let n2 = element(d, n1, "", "b");
    let n3 = element(d, n2, "", "c");
    let n4 = element(d, n3, "", "c");
    let n5 = element(d, n2, "", "c");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    // Ancestors above the query root still satisfy combinators.
    result(&mut state, d, n2, ".a .c", &[n3, n4, n5]);
    result(&mut state, d, n2, ".b > .c", &[n3, n5]);
    // :scope is the element itself for matches/closest and the (excluded)
    // root for querySelectorAll.
    assert!(state.Matches(d, n3, ":scope").unwrap());
    assert_eq!(state.Closest(d, n3, ":scope").unwrap(), Some(n3));
    result(&mut state, d, n2, ":scope", &[]);
}

#[test]
fn nth_child_counts_siblings_skipped_by_bloom() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "");
    let _n2 = element(d, n1, "", "miss");
    let n3 = element(d, n1, "", "x");
    let _n4 = element(d, n1, "", "miss");
    let n5 = element(d, n1, "", "x");
    let _n6 = element(d, n1, "", "x");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    result(&mut state, d, n1, ":nth-child(2n).x", &[n3, n5]);
    result(&mut state, d, n1, ":nth-child(-n+3).x", &[n3]);
}

#[test]
fn id_anchor_limits_traversal_and_duplicate_ancestor_ids_avoid_duplicates() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "");
    let n2 = element(d, n1, "anchor", "");
    let n3 = element(d, n2, "anchor", "target");
    let n4 = element(d, n3, "", "target");
    let n5 = element(d, n1, "", "");
    let _n6 = element(d, n5, "", "target");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    result(&mut state, d, n1, "#anchor .target", &[n3, n4]);
    result(&mut state, d, n1, "#anchor", &[n2, n3]);
    assert_eq!(state.QueryFirst(d, n5, "#anchor").unwrap(), None);
    result(&mut state, d, n1, "#missing", &[]);
}

#[test]
fn comma_list_scan_filters_pseudo_elements_and_deduplicates() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "");
    let n2 = element(d, n1, "", "a b");
    let n3 = element(d, n1, "", "b");
    let _n4 = element(d, n1, "", "");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    // n2 matches both .a and .b but is returned once, in tree order.
    result(&mut state, d, n1, "::before, .a, .b", &[n2, n3]);
    result(&mut state, d, n1, "::before", &[]);
    assert!(!state.Matches(d, n2, "::before").unwrap());
}

#[test]
fn exact_attributes_keep_case_flags() {
    let mut owner = dom::DOM::new();
    let d = owner.GetDocumentMut();
    let top = html(d);
    let n1 = element(d, top, "", "");
    let n2 = element(d, n1, "", "");
    let n3 = element(d, n1, "", "");
    attribute(d, n2, "data-v", "YES");
    attribute(d, n3, "data-v", "yes");
    let d: &Document = d;
    let mut state = SelectorDocumentState::default();
    result(&mut state, d, n1, "[data-v=yes i]", &[n2, n3]);
    // data-v is not a legacy case-insensitive HTML attribute.
    result(&mut state, d, n1, "[data-v=yes]", &[n3]);
    result(&mut state, d, n1, "[data-v=YES]", &[n2]);
}
