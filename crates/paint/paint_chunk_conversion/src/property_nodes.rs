//! The live paint property node handles Blink's compositing code reads
//! (`const TransformPaintPropertyNode*` and its clip, effect and scroll
//! siblings, paint_property_node.h), the three-node PropertyTreeState
//! (property_tree_state.h), PaintChunkSubset (paint_chunk_subset.h) and the
//! GeometryMapper context they map through. Moved from layerize_compositing's
//! `runtime::paint` so that PaintChunksToCcLayer's drawing half can run for
//! Paint (PaintArtifact::GetPaintRecord) as well as for Layerize.
//!
//! Each handle retains the actual live node `Arc`; reads go through the
//! node itself under the document sequence's proof. Nothing here is a copy
//! of the property tree.

use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

use paint_artifact::paint_property_tree;

mod artifact_nodes;
mod conversion_nodes;
mod geometry_mapper;
mod geometry_nodes;
mod pending_nodes;
mod property_state;
mod reasons;
mod scroll_nodes;
mod subset;

pub use geometry_mapper::GeometryMapperContext;
pub use paint_artifact::paint_property_tree::PaintPropertyChangeType as PaintPropertyChange;
pub use property_state::PendingUpcastResult;
pub use reasons::{CompositingReason, CompositingReasons};
pub use subset::{PaintChunkSubset, PaintChunkSubsetEntry};

/// A live Paint node's address (Chromium compares node pointers); numeric
/// node ids are diagnostic only. The handles below keep the node alive while
/// its identity is in use.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PropertyNodeIdentity(usize);

/// One node read under the document sequence's proof (decision D1: layerize
/// handles take the proof per call; LayerizeEngine runs on the document
/// sequence that owns the nodes).
#[inline]
pub fn read<T>(f: impl FnOnce(&paint_artifact::property_cell::PropertyAccess) -> T) -> T {
    paint_artifact::property_cell::with_access(f)
}

macro_rules! node_handle {
    ($handle:ident, $node:ident) => {
        /// Retains the actual live node (Chromium's `const Node*`); its links
        /// are read through the node itself. Equality and hash are the node's
        /// identity.
        pub struct $handle {
            node: Arc<paint_property_tree::$node>,
        }
        impl Clone for $handle {
            fn clone(&self) -> Self {
                Self::from_arc(Arc::clone(&self.node))
            }
        }
        impl $handle {
            pub fn from_arc(node: Arc<paint_property_tree::$node>) -> Self {
                Self {
                    node,
                }
            }
            /// This node's current parent.
            pub fn parent_handle(&self) -> Option<Self> {
                read(|a| self.node.Parent(a).map(|parent| Self::from_arc(parent.clone())))
            }
            /// Whether this node is `other` or one of its current ancestors.
            pub fn is_ancestor_of(&self, other: &Self) -> bool {
                // Source: paint_property_node.h:159-168 walks `const Node*`
                // parents. One proof covers the walk; parents are borrowed,
                // never retained per step.
                let target = Arc::as_ptr(&self.node);
                read(|a| {
                    let mut current: Option<&paint_property_tree::$node> = Some(&*other.node);
                    while let Some(node) = current {
                        if std::ptr::eq(node, target) {
                            return true;
                        }
                        current = node.Parent(a).map(|parent| &**parent);
                    }
                    false
                })
            }
            /// Lowest common ancestor over current parents, by identity.
            /// Source: paint_property_node.cc:12-60 (LowestCommonAncestorInternal
            /// compares depths, then walks both sides up by `const Node*`).
            pub fn lowest_common_ancestor(&self, other: &Self) -> Self {
                if Arc::ptr_eq(&self.node, &other.node) {
                    return self.clone();
                }
                read(|access| {
                    let depth = |node: &Arc<paint_property_tree::$node>| {
                        let mut depth = 0usize;
                        let mut current = node.Parent(access);
                        while let Some(node) = current {
                            depth += 1;
                            current = node.Parent(access);
                        }
                        depth
                    };
                    let mut a: &Arc<paint_property_tree::$node> = &self.node;
                    let mut b: &Arc<paint_property_tree::$node> = &other.node;
                    let (mut depth_a, mut depth_b) = (depth(a), depth(b));
                    while depth_a > depth_b {
                        a = a.Parent(access).expect("source common-root tree");
                        depth_a -= 1;
                    }
                    while depth_b > depth_a {
                        b = b.Parent(access).expect("source common-root tree");
                        depth_b -= 1;
                    }
                    while !Arc::ptr_eq(a, b) {
                        a = a.Parent(access).expect("source nonnull common ancestor");
                        b = b.Parent(access).expect("source nonnull common ancestor");
                    }
                    Self::from_arc(Arc::clone(a))
                })
            }
            pub fn as_arc(&self) -> &Arc<paint_property_tree::$node> {
                &self.node
            }
            pub fn node(&self) -> &paint_property_tree::$node {
                &self.node
            }
            pub fn identity(&self) -> PropertyNodeIdentity {
                PropertyNodeIdentity(Arc::as_ptr(&self.node) as *const u8 as usize)
            }
            pub fn cc_node_id(&self, sequence_number: i32) -> i32 {
                paint_artifact::property_cell::with_access(|a| self.node.lifecycle.cc_node_id(a, sequence_number))
            }
            pub fn set_cc_node_id(&self, sequence_number: i32, node_id: i32) {
                paint_artifact::property_cell::with_access(|a| self.node.lifecycle.set_cc_node_id(a, sequence_number, node_id));
            }
        }
        impl PartialEq for $handle {
            fn eq(&self, other: &Self) -> bool {
                self.identity() == other.identity()
            }
        }
        impl Eq for $handle {}
        impl Hash for $handle {
            fn hash<H: Hasher>(&self, hasher: &mut H) {
                self.identity().hash(hasher);
            }
        }
        impl std::fmt::Debug for $handle {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_tuple(stringify!($handle))
                    .field(&self.identity())
                    .finish()
            }
        }
    };
}
node_handle!(TransformNode, TransformPaintPropertyNode);
node_handle!(ClipNode, ClipPaintPropertyNode);
node_handle!(EffectNode, EffectPaintPropertyNode);
node_handle!(ScrollNode, ScrollPaintPropertyNode);

/// The native three-node state. Clone retains only its three actual Arc nodes.
/// No property node, directory, ancestry or recorded state is materialized.
pub struct PropertyTreeState {
    transform_: TransformNode,
    clip_: ClipNode,
    effect_: EffectNode,
}

impl Clone for PropertyTreeState {
    fn clone(&self) -> Self {
        Self {
            transform_: self.transform_.clone(),
            clip_: self.clip_.clone(),
            effect_: self.effect_.clone(),
        }
    }
}
impl std::fmt::Debug for PropertyTreeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PropertyTreeState")
            .field("transform", &self.transform_)
            .field("clip", &self.clip_)
            .field("effect", &self.effect_)
            .finish()
    }
}
impl PartialEq for PropertyTreeState {
    fn eq(&self, other: &Self) -> bool {
        self.transform_ == other.transform_
            && self.clip_ == other.clip_
            && self.effect_ == other.effect_
    }
}
impl Eq for PropertyTreeState {}
impl Default for PropertyTreeState {
    fn default() -> Self {
        // PropertyTreeState::Root() (property_tree_state.h:275-280) is a
        // `const&` to the sequence's sentinels: retain each root node once.
        paint_property_tree::PropertyTreeState::WithRoot(Self::from_source)
    }
}

impl PropertyTreeState {
    /// The three-node state of `transform`, `clip` and `effect`
    /// (property_tree_state.h:91-96), without passing through the root.
    pub fn new(transform: TransformNode, clip: ClipNode, effect: EffectNode) -> Self {
        Self {
            transform_: transform,
            clip_: clip,
            effect_: effect,
        }
    }
    pub fn from_source(state: &paint_property_tree::PropertyTreeState) -> Self {
        Self {
            transform_: TransformNode::from_arc(state.transform.clone()),
            clip_: ClipNode::from_arc(state.clip.clone()),
            effect_: EffectNode::from_arc(state.effect.clone()),
        }
    }
    pub fn as_source(&self) -> paint_property_tree::PropertyTreeState {
        paint_property_tree::PropertyTreeState {
            transform: self.transform_.node.clone(),
            clip: self.clip_.node.clone(),
            effect: self.effect_.node.clone(),
        }
    }
    pub fn transform(&self) -> TransformNode {
        self.transform_.clone()
    }
    pub fn clip(&self) -> ClipNode {
        self.clip_.clone()
    }
    pub fn effect(&self) -> EffectNode {
        self.effect_.clone()
    }
    pub fn set_transform(&mut self, node: TransformNode) {
        self.transform_ = node;
    }
    pub fn set_clip(&mut self, node: ClipNode) {
        self.clip_ = node;
    }
    pub fn set_effect(&mut self, node: EffectNode) {
        self.effect_ = node;
    }
    /// Chromium: property_tree_state.h:142-146 and the four property-node
    /// ClearChangedToRoot implementations. The sequence marker lives on each
    /// actual persistent Paint node identity, so shared ancestors are visited
    /// once without cloning or rewriting the artifact.
    pub fn clear_changed_to_root(&self, sequence_number: i32) {
        // PropertyTreeState::ClearChangedToRoot order (transform, clip,
        // effect) on the live nodes, without assembling a source state.
        paint_artifact::property_cell::with_access(|a| {
            self.transform_.node.ClearChangedToRoot(a, sequence_number);
            self.clip_.node.ClearChangedToRoot(a, sequence_number);
            self.effect_.node.ClearChangedToRoot(a, sequence_number);
        });
    }
}

fn clear_transform_changed(
    node: &paint_property_tree::TransformPaintPropertyNode,
    sequence_number: i32,
) {
    paint_artifact::property_cell::with_access(|a| node.ClearChangedToRoot(a, sequence_number));
}
