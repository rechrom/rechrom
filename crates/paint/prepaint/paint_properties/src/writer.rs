use crate::*;
use paint_artifact::paint_property_tree::TransformAnimationState;
use prepaint_data::slots::PaintPropertySlotNodeRef;

/// Only the current visit can register property slots or update their live nodes.
/// The walk retains the lease, document state and both child engines.
pub struct PropertyWriter<'a> {
    /// The ancestor or this fragment's paint offset requires a full update.
    pub force_update: bool,
    pub property_node_store: &'a mut PaintPropertyNodeStore,
    pub property_keys: &'a mut BTreeMap<u64, PaintPropertyKey, MemoryAllocator>,
    pub own_key_log: &'a mut Vec<(u64, PaintPropertyKey), MemoryAllocator>,
    pub own_change_log: &'a mut Vec<PaintPropertyChangeType, MemoryAllocator>,
    pub own_key_start: usize,
    pub own_slot_nodes: &'a mut Vec<(ObjectPaintPropertySlot, PaintPropertySlotNodeRef)>,
    pub mask_suppresses_opacity: &'a mut bool,
    pub fixed_scroll_translation: Option<&'a Arc<TransformPaintPropertyNode>>,
    pub viewport_properties: &'a PropertyTreeState,
    pub requires_main_thread_for_background_attachment_fixed: Option<bool>,
    pub local_frame_depth: u32,
    pub unclipped_layout_view: bool,
}

impl PropertyWriter<'_> {
    /// The ObjectPaintProperties slot that this build's `RegisterProperty`
    /// gave the node id `id`, if it is a fragment-owned slot. Unowned nodes
    /// (no DisplayItemClient) and the frame-level viewport roles have none.
    fn OwnPropertySlot(&self, id: u64) -> Option<ObjectPaintPropertySlot> {
        let (_, key) = self.own_key_log[self.own_key_start..]
            .iter()
            .rev()
            .find(|(own_id, _)| *own_id == id)?;
        match key.owner {
            PaintPropertyOwner::Fragment { .. } => ObjectPaintPropertySlot::FromRole(key.role),
            _ => None,
        }
    }

    // Source: paint_property_tree_builder.cc OnUpdateTransform / OnUpdateClip
    // / OnUpdateEffect / OnUpdateScroll around ObjectPaintProperties::Update*
    // (object_paint_properties.h:68-87,528-551). The walk's keyed store still
    // performs the update and its change bookkeeping; the resulting live node
    // is recorded for the occurrence's slot so both name the same node.
    pub(crate) fn UpdateTransformProperty(
        &mut self,
        node: TransformPaintPropertyNode,
    ) -> Arc<TransformPaintPropertyNode> {
        self.UpdateTransformPropertyWithAnimationState(node, None)
    }

    pub(crate) fn UpdateTransformPropertyWithAnimationState(
        &mut self,
        node: TransformPaintPropertyNode,
        animation_state: Option<TransformAnimationState>,
    ) -> Arc<TransformPaintPropertyNode> {
        let key = self.PropertySlotKey(node.id);
        let slot = self.OwnPropertySlot(node.id);
        let (node, change) = paint_artifact::property_cell::with_writer(|writer| {
            self.property_node_store.UpdateTransformWithAnimationState(
                writer, key, node, animation_state,
            )
        });
        self.own_change_log.push(change);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Transform(node.clone())));
        }
        node
    }

    /// Advance the clip context past a fragment's existing nodes. Keep the
    /// same slot references when the rest of this visit is published.
    pub(crate) fn RetainOverflowClip(
        &mut self,
        fragment: &FragmentPaintData,
        node: &mut PaintTreeNode<'_>,
    ) -> bool {
        let Some(properties) = node.FragmentData().and_then(|data| data.PaintProperties()) else {
            return false;
        };
        let Some(clip) = properties.OverflowClip().cloned() else {
            return false;
        };
        let inner = properties.InnerBorderRadiusClip().cloned();
        let compatible = paint_artifact::property_cell::with_access(|a| {
            let state = inner.as_ref().unwrap_or(&clip).state(a);
            state.parent.as_ref().is_some_and(|p| Arc::ptr_eq(p, &node.properties.nodes.clip))
                && Arc::ptr_eq(&state.local_transform_space, &node.properties.nodes.transform)
        });
        if !compatible || inner.is_some() != NeedsInnerBorderRadiusClip(fragment) {
            return false;
        }
        let mut retain = |role, slot, clip: Arc<ClipPaintPropertyNode>| {
            let id = self.RegisterProperty(fragment, role);
            debug_assert_eq!(id, clip.id);
            let geometry = paint_artifact::property_cell::with_access(|a| {
                let state = clip.state(a);
                (state.rect, state.radii)
            });
            self.own_slot_nodes.push((slot, PaintPropertySlotNodeRef::Clip(clip)));
            geometry
        };
        if let Some(inner) = inner {
            (node.local_inner_border_radius_clip, node.local_inner_border_radius_radii) = retain(
                PaintPropertyRole::InnerBorderRadiusClip,
                ObjectPaintPropertySlot::InnerBorderRadiusClip,
                inner,
            );
        }
        (node.local_clip, node.local_clip_radii) = retain(
            PaintPropertyRole::OverflowClip,
            ObjectPaintPropertySlot::OverflowClip,
            clip.clone(),
        );
        node.properties.clip_id = clip.id;
        node.properties.nodes.clip = clip;
        node.applies_overflow_clip = true;
        true
    }

    pub(crate) fn UpdateClipProperty(
        &mut self,
        node: ClipPaintPropertyNode,
    ) -> Arc<ClipPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.WriteClipProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Clip(node.clone())));
        }
        node
    }

    pub(crate) fn UpdateEffectProperty(
        &mut self,
        node: EffectPaintPropertyNode,
    ) -> Arc<EffectPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.WriteEffectProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Effect(node.clone())));
        }
        node
    }

    pub(crate) fn UpdateScrollProperty(
        &mut self,
        node: ScrollPaintPropertyNode,
    ) -> Arc<ScrollPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.WriteScrollProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Scroll(node.clone())));
        }
        node
    }

    /// The ObjectPaintProperties slot `role` of the fragment being built: its
    /// resident node id (or a new one) for the `Update*Property` that
    /// follows. A fragment without a source DisplayItemClient has no slot.
    pub(crate) fn RegisterProperty(
        &mut self,
        fragment: &FragmentPaintData,
        role: PaintPropertyRole,
    ) -> u64 {
        let client = fragment.paint.DisplayItemClientId();
        if client == 0 {
            return self.property_node_store.SlotId(None);
        }
        let owner = PaintPropertyOwner::Fragment {
            client,
            fragment: fragment.ViewPaintPropertyFragment(),
        };
        // Chromium client creation is the lifetime boundary, including
        // allocator address reuse. The owner key is the process-unique client
        // id (DisplayItemClient::Id), never a recycled pointer, so slots the
        // store holds for it are this same client's own.
        let key = PaintPropertyKey { owner, role };
        let id = self.property_node_store.SlotId(Some(key));
        self.property_keys.insert(id, key);
        self.own_key_log.push((id, key));
        id
    }

    /// The slot key `RegisterProperty` gave the node id `id` in this pass.
    fn PropertySlotKey(&self, id: u64) -> Option<PaintPropertyKey> {
        self.property_keys.get(&id).copied()
    }
}

macro_rules! update_property {
    ($name:ident, $node:ty, $update:ident) => {
        impl PropertyWriter<'_> {
            /// Source: paint_property_tree_builder.cc `OnUpdate*` around
            /// ObjectPaintProperties::Update*: updates the registered slot
            /// of `node.id` in place (or creates it) and records the change
            /// for the object being built.
            pub(crate) fn $name(&mut self, node: $node) -> Arc<$node> {
                let key = self.PropertySlotKey(node.id);
                let store = &mut self.property_node_store;
                let (node, change) = paint_artifact::property_cell::with_writer(|writer| {
                    store.$update(writer, key, node)
                });
                self.own_change_log.push(change);
                node
            }
        }
    };
}
update_property!(WriteClipProperty, ClipPaintPropertyNode, UpdateClip);
update_property!(WriteEffectProperty, EffectPaintPropertyNode, UpdateEffect);
update_property!(WriteScrollProperty, ScrollPaintPropertyNode, UpdateScroll);
