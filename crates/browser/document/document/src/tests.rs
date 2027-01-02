use super::*;
use dom::dom_mutation::DOMMutation;
use dom::style_document::IStyleDocument as _;
use dom::{
    dom_mutation::DOMMutationType,
    persistent_document::{DOMAttribute, DOMNamespace},
};
use foundation::LifecycleInvalidation;
use layout::values::Offset;

fn connected_image(engine: &DocumentEngine) -> u64 {
    let mut owner = engine.borrow_mut();
    let tree = owner.GetDocumentMut();
    let image = tree.CreateElementDefault(DOMNamespace::kHTML, "img".into());
    tree.SetAttribute(
        image,
        DOMAttribute {
            local_name: "src".into(),
            value: "before.png".into(),
            ..Default::default()
        },
    );
    tree.AppendChild(tree.Root(), image);
    tree.Node(image).Id()
}

#[test]
fn attribute_mutation_schedules_style_and_resource_without_eager_layout() {
    let engine = DocumentEngine::default();
    let image_id = connected_image(&engine);
    let effects = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: image_id,
            name: "src".into(),
            value: "after.png".into(),
            ..Default::default()
        })
        .unwrap();

    assert_eq!(effects.invalidation.style, true);
    assert!(!effects.invalidation.layout);
    assert_eq!(
        effects.resource,
        vec![
            ResourceRequest::ResetImage { node_id: image_id },
            ResourceRequest::DiscoverConnectedSubtree(ConnectedSubtreeRequest {
                root_node_id: image_id,
                prepare_scripts: true,
                image_request: true,
            }),
        ]
    );
}

#[test]
fn tree_mutation_invalidates_geometry_and_routes_subtree_discovery() {
    let engine = DocumentEngine::default();
    let (root_id, child_id) = {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let child = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        (tree.Node(tree.Root()).Id(), tree.Node(child).Id())
    };
    let effects = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: root_id,
            child_node_id: child_id,
            ..Default::default()
        })
        .unwrap();

    assert_eq!(effects.invalidation.style, true);
    assert_eq!(effects.invalidation.layout, true);
    assert_eq!(
        effects.resource,
        vec![ResourceRequest::DiscoverConnectedSubtree(
            ConnectedSubtreeRequest {
                root_node_id: child_id,
                prepare_scripts: true,
                image_request: true,
            }
        )]
    );
    let detached_id = {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let detached = tree.CreateElementDefault(DOMNamespace::kHTML, "section".into());
        tree.Node(detached).Id()
    };
    let moved = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: detached_id,
            child_node_id: child_id,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(moved.invalidation.layout, true);
    let geometry = engine.borrow().GetDocument().Query().GeometryRevision();
    let detached = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: child_id,
            value: "detached text".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(!detached.invalidation.style);
    assert!(!detached.invalidation.layout);
    assert_eq!(engine.borrow().GetDocument().Query().GeometryRevision(), geometry);
    let attached = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: root_id,
            child_node_id: detached_id,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(attached.invalidation.style, true);
    assert_eq!(attached.invalidation.layout, true);
    assert!(engine.borrow().GetDocument().Query().GeometryRevision() > geometry);
    // A style element has no layout subtree. Its CSS invalidation still
    // reaches StyleEngine; Document must preserve query geometry meanwhile.
    let (sheet_id, option_id) = {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let sheet = tree.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        let select = tree.CreateElementDefault(DOMNamespace::kHTML, "select".into());
        let option = tree.CreateElementDefault(DOMNamespace::kHTML, "option".into());
        let root = tree.Root();
        tree.AppendChild(root, sheet);
        tree.AppendChild(root, select);
        tree.AppendChild(select, option);
        tree.SetResolvedStyle(
            select,
            dom::persistent_document::ResolvedNodeStyle::default(),
        );
        let pending = tree.GetDirtyTraverser().Revision();
        tree.ClearDirty(tree.Root(), dom::style_document::DirtyType::StyleChanges(pending));
        (tree.Node(sheet).Id(), tree.Node(option).Id())
    };
    let geometry = engine.borrow().GetDocument().Query().GeometryRevision();
    let stylesheet = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: sheet_id,
            value: "div{color:red}".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(stylesheet.invalidation.style, true);
    assert!(!stylesheet.invalidation.layout);
    assert_eq!(engine.borrow().GetDocument().Query().GeometryRevision(), geometry);
    // Option text also feeds a rendered select even without option style.
    let option = engine
        .ApplyDOMMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: option_id,
            value: "new menu label".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(option.invalidation.layout, true);
    assert!(engine.borrow().GetDocument().Query().GeometryRevision() > geometry);
    let textarea_id = {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let textarea = tree.CreateElementDefault(DOMNamespace::kHTML, "textarea".into());
        let root = tree.Root();
        tree.AppendChild(root, textarea);
        tree.InvalidateAllStyles();
        tree.Node(textarea).Id()
    };
    let value = DOMMutation {
        mutation_type: DOMMutationType::kSetControlValue,
        target_node_id: textarea_id,
        value: "same value".into(),
        ..Default::default()
    };
    assert_eq!(
        engine.ApplyDOMMutation(&value).unwrap().invalidation.layout,
        true
    );
    let geometry = engine.borrow().GetDocument().Query().GeometryRevision();
    assert!(!engine.ApplyDOMMutation(&value).unwrap().invalidation.layout);
    assert_eq!(engine.borrow().GetDocument().Query().GeometryRevision(), geometry);
    let changed = DOMMutation {
        value: "different value".into(),
        ..value
    };
    assert_eq!(
        engine
            .ApplyDOMMutation(&changed)
            .unwrap()
            .invalidation
            .layout,
        true
    );
    assert!(engine.borrow().GetDocument().Query().GeometryRevision() > geometry);
}

#[test]
fn scroll_mutation_enqueues_event_and_suppresses_noop() {
    let engine = DocumentEngine::default();
    let node_id = {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let node = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        tree.AppendChild(tree.Root(), node);
        tree.Node(node).Id()
    };
    let offset = Offset { x: 3.0, y: 14.0 };
    assert_eq!(engine.ScrollEventTarget(node_id), Some(node_id));
    assert_eq!(
        engine.DidSetScrollOffset(
            node_id,
            Offset::default(),
            offset,
        ),
        LifecycleInvalidation::SCROLL_OFFSET
    );
    assert_eq!(engine.TakePendingScrollEvents(), vec![node_id]);
    assert_eq!(
        engine.DidSetScrollOffset(node_id, offset, offset),
        LifecycleInvalidation::NONE
    );
    assert!(!engine.HasPendingScrollEvents());
}
