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

/// An attachment transaction leaves the tree's layout input unprepared until
/// the next PrepareTree installs the frame facts again
/// (LayoutObject::HasPreparedLayoutInput).
fn invalidate_prepared_input(storage: &mut LayoutObjectTreeStorage) {
    let root = storage.root.Get();
    if let Some(facts) = unsafe { root.as_mut() }
        .and_then(|root| root.AttachmentMut().document_facts.as_deref_mut())
    {
        facts.prepared = false;
    }
}

/// Remove `object` from its LayoutTreeBuilder parent's attachment order
/// (Node::DetachLayoutTree leaves the flat-tree position to the next
/// attachment). Its own attached children keep their order.
pub(super) fn unlink_attachment(storage: &mut LayoutObjectTreeStorage, object: *mut LayoutObject) {
    let Some(links) = storage.attachment_links.remove(&object) else {
        return;
    };
    if links.previous.is_null() {
        if let Some(children) = storage.attachment_children.get_mut(&links.parent) {
            children.first = links.next;
        }
    } else if let Some(previous) = storage.attachment_links.get_mut(&links.previous) {
        previous.next = links.next;
    }
    if links.next.is_null() {
        if let Some(children) = storage.attachment_children.get_mut(&links.parent) {
            children.last = links.previous;
        }
    } else if let Some(next) = storage.attachment_links.get_mut(&links.next) {
        next.previous = links.previous;
    }
    if storage
        .attachment_children
        .get(&links.parent)
        .is_some_and(|children| children.first.is_null())
    {
        storage.attachment_children.remove(&links.parent);
    }
}

/// Insert `object` before `before` (or last) in `parent`'s attachment order.
fn insert_attachment(
    storage: &mut LayoutObjectTreeStorage,
    parent: *mut LayoutObject,
    object: *mut LayoutObject,
    before: *mut LayoutObject,
) {
    unlink_attachment(storage, object);
    let children = storage
        .attachment_children
        .get(&parent)
        .copied()
        .unwrap_or(AttachmentChildren {
            first: std::ptr::null_mut(),
            last: std::ptr::null_mut(),
        });
    let previous = if before.is_null() {
        children.last
    } else {
        storage.attachment_links[&before].previous
    };
    storage.attachment_links.insert(
        object,
        AttachmentLinks {
            parent,
            previous,
            next: before,
        },
    );
    let mut children = children;
    if previous.is_null() {
        children.first = object;
    } else {
        storage.attachment_links.get_mut(&previous).unwrap().next = object;
    }
    if before.is_null() {
        children.last = object;
    } else {
        storage.attachment_links.get_mut(&before).unwrap().previous = object;
    }
    storage.attachment_children.insert(parent, children);
}

fn first_attached_child(
    storage: &LayoutObjectTreeStorage,
    parent: *mut LayoutObject,
) -> *mut LayoutObject {
    storage
        .attachment_children
        .get(&parent)
        .map_or(std::ptr::null_mut(), |children| children.first)
}

fn next_attached_sibling(
    storage: &LayoutObjectTreeStorage,
    object: *mut LayoutObject,
) -> *mut LayoutObject {
    storage
        .attachment_links
        .get(&object)
        .map_or(std::ptr::null_mut(), |links| links.next)
}

fn previous_attached_sibling(
    storage: &LayoutObjectTreeStorage,
    object: *mut LayoutObject,
) -> *mut LayoutObject {
    storage
        .attachment_links
        .get(&object)
        .map_or(std::ptr::null_mut(), |links| links.previous)
}

// LayoutTreeBuilder::CreateLayoutObject's
// `parent_layout_object->AddChild(new_layout_object, next_layout_object)`
// (core/dom/layout_tree_builder.cc): the next LayoutObject in attachment
// order is the insertion point.
#[inline(never)]
pub(super) fn place(
    storage: &mut LayoutObjectTreeStorage,
    parent: *mut LayoutObject,
    object: *mut LayoutObject,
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
            view.registry = Some(storage.registry.clone());
            view.BindEditingSelection(&storage.editing);
            view.BindAutoscrollController(storage.autoscroll_controller.clone());
        }
        return;
    }
    let previous = storage
        .last_child
        .get(&parent)
        .copied()
        .unwrap_or(std::ptr::null_mut());
    let linked = storage.attachment_links.get(&object).copied();
    if linked.is_none_or(|links| links.parent != parent || links.previous != previous)
        || unsafe { &*object }.Parent().is_null()
    {
        storage.stats.moved += 1;
        let _factory_scope = LayoutObjectFactoryScope::new(&storage.registry.objects);
        let mut before = if previous.is_null() {
            first_attached_child(storage, parent)
        } else {
            next_attached_sibling(storage, previous)
        };
        if before == object {
            before = next_attached_sibling(storage, object);
        }
        let mut before_object = std::ptr::null_mut();
        let mut candidate = before;
        while !candidate.is_null() {
            if !unsafe { &*candidate }.WasDestroyedForTreeUpdate() {
                before_object = candidate;
                break;
            }
            candidate = next_attached_sibling(storage, candidate);
        }
        if !unsafe { &*object }.Parent().is_null() {
            unsafe { &mut *object }.Remove();
        }
        insert_attachment(storage, parent, object, before);
        unsafe { &mut *parent }.AddChild(object, before_object);
    }
    storage.last_child.insert(parent, object);
}

#[inline(never)]
pub(super) fn update_subtree(
    tree: &mut LayoutObjectTree,
    id: u64,
    parent_id: u64,
    children: Option<ChildLayoutTreeUpdate<'_>>,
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
    let object = record.object;
    if parent.is_null()
        || record.input.style_generated
        || unsafe { &*object }.WasDestroyedForTreeUpdate()
        || unsafe { &*object }.Parent() != parent
        || unsafe { &*parent }.IsAnonymous()
    {
        return false;
    }
    // The LayoutTreeBuilder parent must be the parent node's own object.
    let parent_is_parent_node = storage
        .InputKeys(parent_id)
        .iter()
        .any(|key| storage.managed.get(key).is_some_and(|record| record.object == parent));
    if !parent_is_parent_node {
        return false;
    }
    let mut collect_trace =
        crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::CollectSubtree);
    // ContainerNode::RebuildChildrenLayoutTrees (container_node.cc:1622-1661).
    // When only the children need a visit, the element keeps its own box.
    // Do not withdraw clean child subtrees from the managed index. Text and
    // anonymous/flattened contexts still go through the attachment builder.
    let (parent, previous, mut affected) = if let Some(children) = children {
        if !std::ptr::eq(record.input.computed_style, children.style)
            || record.input.kind != NodeKind::kBox
            || record.input.identity != ElementLayoutIdentity::OfId(id)
            || !unsafe { &*object }.CanHaveChildren()
        {
            return false;
        }
        let mut affected = Vec::new();
        for key in storage.ChildKeys(object) {
            let Some(child) = storage.managed.get(key) else {
                storage.input_index.take();
                return false;
            };
            if child.parent != object {
                storage.input_index.take();
                return false;
            }
            if !child.input.style_generated
                && child.input.kind != NodeKind::kText
                && !unsafe { &*child.object }.WasDestroyedForTreeUpdate()
                && unsafe { &*child.object }.Parent() == object
                && storage.InputKeys(child.input.id) == std::slice::from_ref(key)
                // The managed record roots its source style until retirement.
                && unsafe { child.input.computed_style.as_ref() }
                    .is_some_and(|style| (children.can_visit)(child.input.id, style))
            {
                continue;
            }
            affected.push(key.clone());
        }
        (object, std::ptr::null_mut(), affected)
    } else {
        (parent, previous_attached_sibling(storage, object), keys)
    };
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
    let mut index = storage.input_index.take().unwrap();
    assert!(storage.pending.is_empty());
    invalidate_prepared_input(storage);
    storage.updating = true;
    storage.occurrences.clear();
    storage.last_child.clear();
    storage.last_child.insert(parent, previous);
    storage.attached_keys.clear();
    storage.stats = LayoutTreeUpdateStats::default();
    let prepare_trace =
        crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::PrepareSubtree);
    for key in affected {
        let record = storage.managed.remove(&key).unwrap();
        index.Remove(&key, &record);
        storage.pending.insert(key, record);
    }
    drop(prepare_trace);
    storage.partial_index = Some(index);
    complete_update(tree, |tree| build(tree, unsafe { &mut *parent }));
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
    let _factory_scope = LayoutObjectFactoryScope::new(&storage.registry.objects);
    // Derived destruction owns native children/anonymous objects and its
    // existing child-before-parent ElementLayoutDetached notification queue.
    // Keep every allocation/input root pinned until all destruction finishes.
    for key in roots {
        let Some(record) = storage.managed.get(&key) else {
            continue;
        };
        let object = unsafe { &mut *record.object };
        if !object.WasDestroyedForTreeUpdate() {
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
        storage.counters_changed |= record.input.AffectsCounters();
        if storage.last_child.get(&record.parent) == Some(&record.object) {
            let previous = previous_attached_sibling(storage, record.object);
            if previous.is_null() {
                storage.last_child.remove(&record.parent);
            } else {
                storage.last_child.insert(record.parent, previous);
            }
        }
        storage.last_child.remove(&record.object);
        unlink_attachment(storage, record.object);
        storage.attachment_children.remove(&record.object);
        if storage.root.Get() == record.object {
            storage.root.Assign(std::ptr::null_mut());
        }
        retired.push(record.object);
        storage.stats.removed += 1;
    }
    for object in retired {
        storage.objects.remove(&object);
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
    let factories: *const LayoutObjectFactorySet = &storage.registry.objects;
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
            let _factories = LayoutObjectFactoryScope::new(&storage.registry.objects);
            for object in storage.objects.values() {
                let object = unsafe { &mut *object.Get() };
                if !object.WasDestroyedForTreeUpdate() {
                    object.Destroy();
                }
            }
            storage.root = Persistent::from_ptr(std::ptr::null_mut());
            storage.objects.clear();
            storage.retired.clear();
            storage.managed.clear();
            storage.pending.clear();
            storage.partial_index = None;
            storage.attached_keys.clear();
            storage.input_index.take();
            storage.reattach.clear();
            storage.last_child.clear();
            storage.attachment_links.clear();
            storage.attachment_children.clear();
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
    invalidate_prepared_input(storage);
    storage.root = Persistent::from_ptr(std::ptr::null_mut());
    storage.occurrences.clear();
    storage.last_child.clear();
    storage.stats = LayoutTreeUpdateStats::default();
}

#[inline(never)]
pub(super) fn finish_update(tree: &mut LayoutObjectTree) {
    let _heap_scope = LayoutHeapScope::new();
    let storage = unsafe { &mut *tree.storage_ };
    assert!(storage.updating, "layout tree update is not active");
    let _factory_scope = LayoutObjectFactoryScope::new(&storage.registry.objects);
    let mut retire_trace =
        crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::RetireObjects);
    retire_trace.set("objects", storage.pending.len() as f64);
    let pending = std::mem::replace(
        &mut storage.pending,
        HashMap::new_in(storage.owner.clone()),
    );
    for old in pending.values() {
        storage.counters_changed |= old.input.AffectsCounters();
        if !unsafe { &*old.object }.WasDestroyedForTreeUpdate() {
            unsafe { &mut *old.object }.Destroy();
        }
        storage.stats.removed += 1;
        storage.retired.push(old.object);
    }
    for old in pending.values() {
        unlink_attachment(storage, old.object);
        storage.attachment_children.remove(&old.object);
    }
    // Destroy every removed object before releasing any roots, preserving
    // transaction lifetime and parent dependencies.
    for object in std::mem::take(&mut storage.retired) {
        storage.objects.remove(&object);
        storage.attachment_links.remove(&object);
        storage.attachment_children.remove(&object);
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
    use layout_style::style::computed_style::ComputedStyleBuilder;

    /// A real display:block ComputedStyle built from the initial style, as
    /// StyleEngine would produce for these fixture elements.
    fn block_style() -> &'static StyleComputedStyle {
        let initial = unsafe { &*StyleComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetDisplay(style_values::EDisplay::kBlock);
        unsafe { &*builder.TakeStyle() }
    }

    /// Root 1 with child 2 (holding 3) and, when `sibling`, child 4.
    fn attach(tree: &mut LayoutObjectTree, sibling: bool) {
        let style = block_style();
        let none = StyleResourceData::default();
        let resources = StyleResourceBindings::FromData(&none);
        tree.Update(|tree| {
            let root = tree.CreateRoot(1, style, &resources, None, String::new())
                as *mut LayoutObject;
            let add = |tree: &mut LayoutObjectTree, parent: *mut LayoutObject, id| {
                tree.AddBox(
                    unsafe { &mut *parent },
                    id,
                    style,
                    &resources,
                    None,
                    String::new(),
                    NodeKind::kBox,
                    false,
                ).unwrap() as *mut LayoutObject
            };
            let parent = add(tree, root, 2);
            add(tree, parent, 3);
            if sibling {
                add(tree, root, 4);
            }
        });
    }

    #[test]
    fn immediate_detach_retires_subtree_input_keys_and_preserves_live_sibling() {
        let _heap = LayoutHeapScope::new();
        let space = FrameLayoutState::default();
        let factories = LayoutObjectFactorySet::default();
        let mut tree = LayoutObjectTree::new_with_factories(&space, &factories);
        attach(&mut tree, true);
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
        let _heap = LayoutHeapScope::new();
        let space = FrameLayoutState::default();
        let factories = LayoutObjectFactorySet::default();
        let mut tree = LayoutObjectTree::new_with_factories(&space, &factories);
        attach(&mut tree, false);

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
