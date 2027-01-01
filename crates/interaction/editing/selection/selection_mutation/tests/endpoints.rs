//! Positions are directional even when a DOM Range would order its boundaries.
use dom::{persistent_document::DOMShadowRootMode, DOMNamespace, DOM};
use layout::values::EditingPosition;
use selection_mutation::{
    ISelectionMutationEngine, SelectionEndpoints, SelectionMutation, SelectionMutationEngine,
};

#[test]
fn split_moves_only_the_endpoint_beyond_the_utf16_boundary() {
    let mut owner = DOM::new();
    let document = owner.GetDocumentMut();
    let parent = document.CreateElementDefault(DOMNamespace::kHTML, "p".into());
    let old = document.CreateText("a😀".into());
    let tail = document.CreateText("bc".into());
    document.AppendChild(parent, old);
    document.AppendChild(parent, tail);
    let old_id = document.Node(old).Id();
    let mut endpoints = SelectionEndpoints {
        anchor: EditingPosition::new(old_id, 5),
        focus: EditingPosition::new(old_id, 3),
    };
    SelectionMutationEngine.AdjustEndpoints(
        document,
        &SelectionMutation::SplitText { old },
        &mut endpoints,
    );
    assert_eq!(
        endpoints.anchor,
        EditingPosition::new(document.Node(tail).Id(), 2)
    );
    assert_eq!(endpoints.focus, EditingPosition::new(old_id, 3));
}

#[test]
fn removal_moves_a_shadow_descendant_and_shifts_a_later_parent_offset() {
    let mut owner = DOM::new();
    let document = owner.GetDocumentMut();
    let parent = document.CreateElementDefault(DOMNamespace::kHTML, "main".into());
    let host = document.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    let sibling = document.CreateText("after".into());
    document.AppendChild(document.Root(), parent);
    document.AppendChild(parent, host);
    document.AppendChild(parent, sibling);
    let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
    let text = document.CreateText("inside".into());
    document.AppendChild(shadow, text);
    let parent_id = document.Node(parent).Id();
    let mut endpoints = SelectionEndpoints {
        anchor: EditingPosition::new(parent_id, 2),
        focus: EditingPosition::new(document.Node(text).Id(), 3),
    };
    SelectionMutationEngine.AdjustEndpoints(
        document,
        &SelectionMutation::RemoveNode { node: host },
        &mut endpoints,
    );
    assert_eq!(endpoints.anchor, EditingPosition::new(parent_id, 1));
    assert_eq!(endpoints.focus, EditingPosition::new(parent_id, 0));
}
