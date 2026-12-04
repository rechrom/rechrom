//! Chromium LayoutObject-tree update transaction.
//!
//! A base module (child of `layout_object_builder`, which owns the tree's
//! private storage). The `layout_invalidation` vocabulary crate stays free of
//! LayoutObject types, while subtree preparation, retirement and failure
//! cleanup keep an invalidation-qualified sampling path through the
//! `layout_invalidation_package` module name.

use super::*;

#[inline(never)]
pub(super) fn reattach(tree: &mut LayoutObjectTree, node_ids: &[u64]) {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(storage.updating, "reattachment belongs to the tree update");
    storage.reattach.extend(node_ids.iter().copied());
}

#[inline(never)]
pub(super) fn place(
    storage: &mut LayoutObjectTreeStorage,
    parent: *mut LayoutObject,
    object: *mut LayoutObject,
    node: *mut Node,
) {
    if parent.is_null() {
        assert!(
            storage.root.Get().is_null() || storage.root.Get() == object,
            "A LayoutObjectTree has exactly one root"
        );
        storage.root.Assign(object);
        if let Some(view) = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(object).as_mut()
        } {
            view.BindEditingSelection(&storage.editing);
            view.BindAutoscrollController(storage.autoscroll_controller.clone());
        }
        return;
    }
    let parent_node = unsafe { &*parent }.GetNodeMetadata().cast::<ContainerNode>();
    let previous = storage
        .last_child
        .get(&parent)
        .copied()
        .unwrap_or(std::ptr::null_mut());
    let linked = unsafe { &*node };
    if linked.parentNode() != parent_node
        || linked.previousSibling() != previous
        || unsafe { &*object }.Parent().is_null()
    {
        storage.stats.moved += 1;
        let _factory_scope = LayoutObjectFactoryScope::new(&storage.factories);
        let mut before = if previous.is_null() {
            unsafe { &*parent_node }.firstChild()
        } else {
            unsafe { &*previous }.nextSibling()
        };
        if before == node {
            before = unsafe { &*node }.nextSibling();
        }
        let mut before_object = std::ptr::null_mut();
        let mut candidate = before;
        while !candidate.is_null() {
            let next = unsafe { &*candidate }.GetLayoutObject();
            if !next.is_null() && !unsafe { &*next }.WasDestroyedForTreeUpdate() {
                before_object = next;
                break;
            }
            candidate = unsafe { &*candidate }.nextSibling();
        }
        if !unsafe { &*object }.Parent().is_null() {
            unsafe { &mut *object }.Remove();
        }
        unsafe { &mut *parent_node }.InsertForTreeUpdate(unsafe { &mut *node }, before);
        unsafe { &mut *parent }.AddChild(object, before_object);
    }
    NodeMetadataRelations::AttachIncrementalRelations(unsafe { &mut *node })
        .unwrap_or_else(|error| panic!("{error:?}"));
    storage.last_child.insert(parent, node);
}

#[inline(never)]
pub(super) fn update_subtree(
    tree: &mut LayoutObjectTree,
    id: u64,
    parent_id: u64,
    build: impl FnOnce(&mut LayoutObjectTree, &mut LayoutObject),
) -> bool {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating);
    let keys = storage.InputKeys(id).to_vec();
    if keys.len() != 1 {
        return false;
    }
    let Some(record) = storage.managed.get(&keys[0]) else {
        // Element::RebuildLayoutTree only performs the narrow attachment when
        // the retained object/index proof is complete.  A stale derived index
        // rejects this root without changing the tree; the caller widens the
        // attachment root and the next lookup rebuilds the index from the
        // canonical managed objects.
        storage.input_index.take();
        return false;
    };
    let parent = record.parent;
    if parent.is_null()
        || record.input.style_generated
        || unsafe { &*record.object }.WasDestroyedForTreeUpdate()
        || unsafe { &*record.object }.Parent() != parent
        || unsafe { &*parent }.IsAnonymous()
        || unsafe { &*(*parent).GetNodeMetadata() }.InputId() != parent_id
    {
        return false;
    }
    let previous = unsafe { &*record.node }.previousSibling();
    let mut collect_trace =
        crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::CollectSubtree);
    let mut affected = keys;
    let mut seen = std::collections::HashSet::new();
    let mut position = 0;
    while position < affected.len() {
        let key = &affected[position];
        let Some(record) = storage.managed.get(key) else {
            storage.input_index.take();
            return false;
        };
        if !seen.insert(key.clone()) {
            storage.input_index.take();
            return false;
        }
        let object = record.object;
        affected.extend_from_slice(storage.ChildKeys(object));
        position += 1;
    }
    collect_trace.set("objects", affected.len() as f64);
    drop(collect_trace);
    let stable_nodes = affected
        .iter()
        .map(|key| storage.managed[key].node)
        .collect::<Vec<_>>();
    let parent_node = unsafe { &*parent }.GetNodeMetadata();
    let mut index = storage.input_index.take().unwrap();
    assert!(storage.pending.is_empty());
    storage.updating = true;
    storage.occurrences.clear();
    storage.last_child.clear();
    storage.last_child.insert(parent, previous);
    unsafe { &mut *(*parent).GetNodeMetadata() }.UnsealForTreeUpdate();
    storage.attached_keys.clear();
    storage.stats = LayoutTreeUpdateStats::default();
    let prepare_trace =
        crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::PrepareSubtree);
    for key in affected {
        let record = storage.managed.remove(&key).unwrap();
        index.Remove(&key, &record);
        let node = unsafe { &mut *record.node };
        node.UnsealForTreeUpdate();
        NodeMetadataRelations::ResetForTreeUpdate(node);
        storage.pending.insert(key, record);
    }
    drop(prepare_trace);
    storage.partial_index = Some(index);
    complete_update(tree, |tree| build(tree, unsafe { &mut *parent }));
    let stats = tree.UpdateStats();
    if stats.created == 0 && stats.updated == 0 && stats.removed == 0 && stats.moved == 0 {
        // Reused descendants reattach their local control relations during the
        // partial transaction. When every input is unchanged, those relations
        // are complete and the document relations can be resealed locally.
        if !parent_node.is_null() {
            unsafe { &mut *parent_node }.seal_input_tree();
        }
        for node in stable_nodes {
            unsafe { &mut *node }.seal_input_tree();
        }
    }
    true
}

/// Node::DetachLayoutTree / LayoutObject::Destroy with the same retained
/// input-owner retirement used by FinishUpdate. This is a local index walk,
/// never a second DOM tree or a census of every managed allocation.
#[inline(never)]
pub(super) fn detach_element_layout_tree(
    tree: &mut LayoutObjectTree,
    id: u64,
    performing_reattach: bool,
) -> bool {
    let _heap_scope = LayoutHeapScope::new();
    let storage = unsafe { &mut *tree.storage_ };
    assert!(
        !storage.updating,
        "DOM detach is outside an attachment transaction"
    );
    let roots = storage.InputKeys(id).to_vec();
    if roots.is_empty() {
        return false;
    }
    let mut affected = roots.clone();
    let mut seen = std::collections::HashSet::new();
    let mut position = 0;
    while position < affected.len() {
        let key = affected[position].clone();
        position += 1;
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(record) = storage.managed.get(&key) {
            affected.extend_from_slice(storage.ChildKeys(record.object));
        }
    }
    let _factory_scope = LayoutObjectFactoryScope::new(&storage.factories);
    // Derived destruction owns native children/anonymous objects and its
    // existing child-before-parent ElementLayoutDetached notification queue.
    // Keep every allocation/input root pinned until all destruction finishes.
    for key in roots {
        let Some(record) = storage.managed.get(&key) else {
            continue;
        };
        let object = unsafe { &mut *record.object };
        if !object.WasDestroyedForTreeUpdate() {
            unsafe { &mut *record.node }.SetLayoutObject(std::ptr::null_mut());
            if let Some(parent) = object.DestroyAndCleanupAnonymousWrappers(performing_reattach) {
                storage.detached_parent = Some(parent);
            }
        }
    }
    let mut index = storage
        .input_index
        .take()
        .expect("InputKeys prepared the resident index");
    let mut retired = Vec::new();
    for key in affected {
        let Some(record) = storage.managed.remove(&key) else {
            continue;
        };
        index.Remove(&key, &record);
        let node = unsafe { &mut *record.node };
        if storage.last_child.get(&record.parent) == Some(&record.node) {
            let previous = node.previousSibling();
            if previous.is_null() {
                storage.last_child.remove(&record.parent);
            } else {
                storage.last_child.insert(record.parent, previous);
            }
        }
        storage.last_child.remove(&record.object);
        node.DetachForTreeUpdate();
        if storage.root.Get() == record.object {
            storage.root.Assign(std::ptr::null_mut());
        }
        retired.push((record.object, record.node));
        storage.stats.removed += 1;
    }
    for (object, node) in retired {
        storage.objects.remove(&object);
        storage.metadata.remove(&node);
    }
    assert!(storage.input_index.set(index).is_ok());
    true
}

#[inline(never)]
pub(super) fn complete_update<T>(
    tree: &mut LayoutObjectTree,
    build: impl FnOnce(&mut LayoutObjectTree) -> T,
) -> T {
    let storage = unsafe { &mut *tree.storage_ };
    let fonts: *mut dyn FontResolver = &mut *storage.fonts;
    // LayoutObjects retain this exact source vtable set by reference. Point at
    // the tree-owned storage, never a stack copy whose address would expire at
    // the end of this attachment transaction.
    let factories: *const LayoutObjectFactorySet = &storage.factories;
    let _heap = LayoutHeapScope::new();
    // One RebuildLayoutTree transaction owns the construction environment.
    let _font_scope = unsafe { FontResolverScope::new_from_raw(fonts) };
    let _factory_scope = LayoutObjectFactoryScope::new(factories);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build(tree))) {
        Ok(value) => {
            finish_update(tree);
            value
        }
        Err(error) => {
            let _heap = LayoutHeapScope::new();
            let storage = unsafe { &mut *tree.storage_ };
            let _factories = LayoutObjectFactoryScope::new(&storage.factories);
            for object in storage.objects.values() {
                let object = unsafe { &mut *object.Get() };
                if !object.WasDestroyedForTreeUpdate() {
                    object.Destroy();
                }
            }
            for node in storage.metadata.values() {
                let node = unsafe { &mut *node.Get() };
                node.SetLayoutObject(std::ptr::null_mut());
                node.DetachForTreeUpdate();
            }
            storage.root = Persistent::from_ptr(std::ptr::null_mut());
            storage.objects.clear();
            storage.metadata.clear();
            storage.retired.clear();
            storage.managed.clear();
            storage.pending.clear();
            storage.partial_index = None;
            storage.attached_keys.clear();
            storage.input_index.take();
            storage.reattach.clear();
            storage.last_child.clear();
            storage.updating = false;
            std::panic::resume_unwind(error);
        }
    }
}

#[inline(never)]
pub(super) fn begin_update(tree: &mut LayoutObjectTree) {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating, "layout tree update already active");
    storage.updating = true;
    debug_assert!(storage.retired.is_empty());
    storage.partial_index = None;
    storage.attached_keys.clear();
    storage.input_index.take();
    // Reuse both maps' buckets across complete projections.
    debug_assert!(storage.pending.is_empty());
    std::mem::swap(&mut storage.pending, &mut storage.managed);
    storage.root = Persistent::from_ptr(std::ptr::null_mut());
    storage.occurrences.clear();
    storage.last_child.clear();
    storage.stats = LayoutTreeUpdateStats::default();
    for node in storage.metadata.values() {
        let node = unsafe { &mut *node.Get() };
        node.UnsealForTreeUpdate();
        NodeMetadataRelations::ResetForTreeUpdate(node);
    }
}

#[inline(never)]
pub(super) fn finish_update(tree: &mut LayoutObjectTree) {
    let _heap_scope = LayoutHeapScope::new();
    let storage = unsafe { &mut *tree.storage_ };
    assert!(storage.updating, "layout tree update is not active");
    let _factory_scope = LayoutObjectFactoryScope::new(&storage.factories);
    let mut retire_trace =
        crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::RetireObjects);
    retire_trace.set("objects", storage.pending.len() as f64);
    for old in storage.pending.values() {
        if !unsafe { &*old.object }.WasDestroyedForTreeUpdate() {
            unsafe { &mut *old.object }.Destroy();
        }
        let node = unsafe { &mut *old.node };
        node.SetLayoutObject(std::ptr::null_mut());
        node.DetachForTreeUpdate();
        storage.stats.removed += 1;
        storage.retired.push((old.object, old.node));
    }
    storage.pending.clear();
    // Destroy every removed object before releasing any roots, preserving
    // transaction lifetime and parent dependencies.
    for (object, node) in storage.retired.drain(..) {
        storage.objects.remove(&object);
        storage.metadata.remove(&node);
    }
    drop(retire_trace);
    if let Some(mut index) = storage.partial_index.take() {
        for key in storage.attached_keys.drain(..) {
            index.Insert(key.clone(), &storage.managed[&key]);
        }
        assert!(storage.input_index.set(index).is_ok());
    }
    storage.reattach.clear();
    storage.updating = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immediate_detach_retires_subtree_input_keys_and_preserves_live_sibling() {
        let space = ConstraintSpace::default();
        let factories = LayoutObjectFactorySet::default();
        let mut tree = LayoutObjectTree::new_with_factories(&space, &factories);
        tree.Update(|tree| {
            let root = tree.CreateRootDefault(1, &ComputedStyle::default()) as *mut LayoutObject;
            let parent = tree.AddBoxDefault(unsafe { &mut *root }, 2, &ComputedStyle::default())
                as *mut LayoutObject;
            tree.AddBoxDefault(unsafe { &mut *parent }, 3, &ComputedStyle::default());
            tree.AddBoxDefault(unsafe { &mut *root }, 4, &ComputedStyle::default());
        });
        let sibling = tree.GetLayoutObjectForNode(4).unwrap() as *const LayoutObject;
        assert!(tree.DetachElementLayoutTree(2, false));
        assert!(!tree.HasManagedInputForNode(2));
        assert!(!tree.HasManagedInputForNode(3));
        assert!(tree.GetLayoutObjectForNode(2).is_none());
        assert!(tree.GetLayoutObjectForNode(3).is_none());
        assert_eq!(
            tree.GetLayoutObjectForNode(4).unwrap() as *const LayoutObject,
            sibling
        );
        assert!(!tree.DetachElementLayoutTree(2, false));
    }

    #[test]
    fn narrow_update_rejects_a_stale_derived_child_index_without_mutation() {
        let space = ConstraintSpace::default();
        let factories = LayoutObjectFactorySet::default();
        let mut tree = LayoutObjectTree::new_with_factories(&space, &factories);
        tree.Update(|tree| {
            let root = tree.CreateRootDefault(1, &ComputedStyle::default()) as *mut LayoutObject;
            let parent = tree.AddBoxDefault(unsafe { &mut *root }, 2, &ComputedStyle::default())
                as *mut LayoutObject;
            tree.AddBoxDefault(unsafe { &mut *parent }, 3, &ComputedStyle::default());
        });

        // The index is derived and can be discarded. Simulate a stale child
        // entry while retaining the canonical record so the fixture can put it
        // back after checking the rejection path.
        let (key, record) = {
            let storage = unsafe { &mut *tree.storage_ };
            let key = storage.InputKeys(3)[0].clone();
            let record = storage.managed.remove(&key).unwrap();
            (key, record)
        };
        let mut called = false;
        assert!(!tree.UpdateSubtree(2, 1, |_, _| called = true));
        assert!(!called);

        let storage = unsafe { &mut *tree.storage_ };
        assert!(storage.input_index.get().is_none());
        storage.managed.insert(key, record);
        assert_eq!(storage.InputKeys(3).len(), 1);
    }
}
