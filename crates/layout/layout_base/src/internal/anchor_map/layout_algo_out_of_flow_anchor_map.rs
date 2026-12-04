#![allow(non_snake_case)]

use foundation::{
    gfx, GCedHeapHashSet, HeapHashMap, MakeGarbageCollected, Member, PhysicalOffset,
    PhysicalRect, PhysicalSize, TransformState, Visitor,
};
use crate::physical_fragment::PhysicalFragment;

use super::super::anchor_map_services::anchor_map_internal::HasRunningTransformAnimation;
use super::super::anchor_scope::AnchorScopedName;
use super::super::layout_box::LayoutBox;
use super::super::layout_object::{LayoutObject, LayoutObjectForNode};
use super::super::transform_utils::UpdateTransformState;

/// Blink's `Member<Element>` in the anchor containers: the real DOM node
/// (`dom_node::Node`, Blink's `Element*` identity). Every key and value names
/// an element; the handle is the node identity the LayoutObject binds.
pub type AnchorElement = dom_node::Node;

/// `GCedHeapHashSet<Member<Element>>` (anchor_map.h display_locks_,
/// out_of_flow_layout_part.h display_locks_affected_by_anchors).
pub type DisplayLockElementSet = GCedHeapHashSet<AnchorElement>;

mod layout_algo_out_of_flow_anchor_map_operations;
use layout_algo_out_of_flow_anchor_map_operations::{
    AnchorMapAnchorReference, AnchorMapEntries, AnchorMapSetFromChild, AnchorMapSetReference,
    PhysicalAnchorReferenceInsertInReverseTreeOrderInto,
};

// cpp: layoutng/internal/anchor_map.h:20-25
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorMapSetOptions {
    kInFlow,
    kOutOfFlow,
}

// cpp: layoutng/internal/anchor_map.h:39-93
pub struct PhysicalAnchorReference {
    transform_state_: TransformState,
    element_: AnchorElement,
    next_: Member<PhysicalAnchorReference>,
    display_locks_: Member<DisplayLockElementSet>,
    is_out_of_flow_: bool,
    has_running_transform_animation_: bool,
}

#[allow(non_snake_case)]
impl PhysicalAnchorReference {
    // cpp: layoutng/internal/anchor_map.h:42-51
    pub fn new(
        element: AnchorElement,
        transform_state: &TransformState,
        is_out_of_flow: bool,
        has_running_transform_animation: bool,
        display_locks: *mut DisplayLockElementSet,
    ) -> Self {
        Self {
            transform_state_: transform_state.clone(),
            element_: element,
            next_: Member::default(),
            display_locks_: Member::from_ptr(display_locks),
            is_out_of_flow_: is_out_of_flow,
            has_running_transform_animation_: has_running_transform_animation,
        }
    }

    // cpp: layoutng/internal/anchor_map.h:53
    // cpp: layoutng/internal/anchor_map.cc:17-21
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.next_);
        visitor.Trace(&self.display_locks_);
    }

    // cpp: layoutng/internal/anchor_map.h:56
    // cpp: layoutng/internal/anchor_map.cc:23-38
    pub fn InsertInReverseTreeOrderInto(&mut self, head_ptr: &mut Member<PhysicalAnchorReference>) {
        PhysicalAnchorReferenceInsertInReverseTreeOrderInto(self, head_ptr)
    }

    // cpp: layoutng/internal/anchor_map.h:58
    // cpp: layoutng/internal/anchor_map_services.cc:12-14
    // (`element_->GetLayoutObject()`, read through the leased Document).
    pub fn GetLayoutObject(&self) -> *mut LayoutObject {
        LayoutObjectForNode(self.element_)
    }

    // cpp: layoutng/internal/anchor_map.h:60-63
    pub fn TransformedBoundingRect(&self) -> PhysicalRect {
        let rect = self.transform_state_.MappedQuad().BoundingBox();
        PhysicalRect::EnclosingRect(&rect)
    }

    // cpp: layoutng/internal/anchor_map.h:65
    pub fn GetTransformState(&self) -> &TransformState {
        &self.transform_state_
    }

    // cpp: layoutng/internal/anchor_map.h:66-68
    pub fn SetTransformState(&mut self, state: &TransformState) {
        self.transform_state_ = state.clone();
    }

    // cpp: layoutng/internal/anchor_map.h:70-75
    pub fn GetElement(&self) -> AnchorElement {
        self.element_
    }
    pub fn Next(&self) -> *mut PhysicalAnchorReference {
        self.next_.Get()
    }
    pub fn GetDisplayLocks(&self) -> &Member<DisplayLockElementSet> {
        &self.display_locks_
    }
    pub fn IsOutOfFlow(&self) -> bool {
        self.is_out_of_flow_
    }

    // cpp: layoutng/internal/anchor_map.h:79-81
    pub fn HasRunningTransformAnimation(&self) -> bool {
        self.has_running_transform_animation_
    }
}

// The two arms name an object, just as in the source variant (a scoped-name
// pointer, or the element). Keeping the discriminant avoids treating a
// scoped name as an implicit element key.
// cpp: layoutng/internal/anchor_map.h:95
#[derive(Clone, Copy)]
pub enum AnchorKey {
    Named(*const AnchorScopedName),
    Implicit(AnchorElement),
}

impl From<*const AnchorScopedName> for AnchorKey {
    fn from(value: *const AnchorScopedName) -> Self {
        Self::Named(value)
    }
}
impl From<*mut AnchorScopedName> for AnchorKey {
    fn from(value: *mut AnchorScopedName) -> Self {
        Self::Named(value)
    }
}
impl From<AnchorElement> for AnchorKey {
    fn from(value: AnchorElement) -> Self {
        Self::Implicit(value)
    }
}
impl From<&AnchorKey> for AnchorKey {
    fn from(value: &AnchorKey) -> Self {
        *value
    }
}

type NamedAnchorMap = HeapHashMap<Member<AnchorScopedName>, Member<PhysicalAnchorReference>>;
type ImplicitAnchorMap = HeapHashMap<AnchorElement, Member<PhysicalAnchorReference>>;

// cpp: layoutng/internal/anchor_map.h:123-127
pub struct AddResult {
    pub stored_value: *mut Member<PhysicalAnchorReference>,
    pub is_new_entry: bool,
}

// cpp: layoutng/internal/anchor_map.h:147-150
#[derive(Clone, Copy)]
pub struct AnchorMapEntry {
    pub key: AnchorKey,
    pub value: *mut PhysicalAnchorReference,
}

// cpp: layoutng/internal/anchor_map.h:103-108
// cpp: layoutng/internal/anchor_map.h:236-238
#[derive(Default)]
pub struct AnchorMap {
    named_anchors_: NamedAnchorMap,
    implicit_anchors_: ImplicitAnchorMap,
}

#[allow(non_snake_case)]
impl AnchorMap {
    // cpp: layoutng/internal/anchor_map.h:110-112
    pub fn IsEmpty(&self) -> bool {
        self.named_anchors_.is_empty() && self.implicit_anchors_.is_empty()
    }

    // cpp: layoutng/internal/anchor_map.h:114-121
    // cpp: layoutng/internal/anchor_map.h:220-226
    pub fn GetAnchorReference(&self, key: &AnchorKey) -> *const PhysicalAnchorReference {
        match *key {
            AnchorKey::Named(name) => self
                .named_anchors_
                .get(&Member::from_ptr(name as *mut AnchorScopedName))
                .map_or(std::ptr::null(), |reference| reference.Get()),
            AnchorKey::Implicit(element) => self
                .implicit_anchors_
                .get(&element)
                .map_or(std::ptr::null(), |reference| reference.Get()),
        }
    }

    // cpp: layoutng/internal/anchor_map.h:128-134
    // cpp: layoutng/internal/anchor_map.h:228-234
    pub fn insert(
        &mut self,
        key: &AnchorKey,
        reference: *mut PhysicalAnchorReference,
    ) -> AddResult {
        match *key {
            AnchorKey::Named(name) => {
                let (stored_value, is_new_entry) = match self
                    .named_anchors_
                    .entry(Member::from_ptr(name as *mut AnchorScopedName))
                {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        (entry.insert(Member::from_ptr(reference)), true)
                    }
                    std::collections::hash_map::Entry::Occupied(entry) => (entry.into_mut(), false),
                };
                AddResult {
                    stored_value,
                    is_new_entry,
                }
            }
            AnchorKey::Implicit(element) => {
                let (stored_value, is_new_entry) = match self.implicit_anchors_.entry(element) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        (entry.insert(Member::from_ptr(reference)), true)
                    }
                    std::collections::hash_map::Entry::Occupied(entry) => (entry.into_mut(), false),
                };
                AddResult {
                    stored_value,
                    is_new_entry,
                }
            }
        }
    }

    // C++ concatenates two map iterators. A value iterator retains named-map
    // then implicit-map order without exposing foundation iterator types.
    // cpp: layoutng/internal/anchor_map.h:136-183
    pub fn iter(&self) -> std::vec::IntoIter<AnchorMapEntry> {
        AnchorMapEntries(self)
    }

    // cpp: layoutng/internal/anchor_map.h:185-188
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.named_anchors_);
        visitor.Trace(&self.implicit_anchors_);
    }

    // cpp: layoutng/internal/anchor_map.h:195-198
    // cpp: layoutng/internal/anchor_map.cc:40-72
    pub fn AnchorReference<K: Into<AnchorKey>>(
        &self,
        query_box: &LayoutBox,
        containing_block: *const LayoutObject,
        key: K,
    ) -> *const PhysicalAnchorReference {
        AnchorMapAnchorReference(self, query_box, containing_block, key.into())
    }

    // cpp: layoutng/internal/anchor_map.h:199-200
    // cpp: layoutng/internal/anchor_map.cc:74-81
    pub fn AnchorLayoutObject<K: Into<AnchorKey>>(
        &self,
        query_box: &LayoutBox,
        key: K,
    ) -> *const LayoutObject {
        let reference = self.AnchorReference(query_box, std::ptr::null(), key);
        if !reference.is_null() {
            return unsafe { &*reference }.GetLayoutObject();
        }
        std::ptr::null()
    }

    // cpp: layoutng/internal/anchor_map.h:204-208
    // cpp: layoutng/internal/anchor_map_services.cc:34-50
    pub fn Set<K: Into<AnchorKey>>(
        &mut self,
        key: K,
        object: &LayoutObject,
        transform_state: &TransformState,
        options: AnchorMapSetOptions,
        element_for_display_lock: Option<AnchorElement>,
    ) {
        let mut display_locks = std::ptr::null_mut();
        if let Some(element_for_display_lock) = element_for_display_lock {
            display_locks = MakeGarbageCollected(DisplayLockElementSet::default());
            unsafe { &mut *display_locks }.insert(element_for_display_lock);
        }
        // To<Element>(object.GetNode()): an anchor is always an element (or
        // PseudoElement). A generated object the DOM holds no node for
        // cannot be named by an anchor key.
        let Some(element) = object.DOMNodeHandle() else {
            return;
        };
        let reference = MakeGarbageCollected(PhysicalAnchorReference::new(
            element,
            transform_state,
            options == AnchorMapSetOptions::kOutOfFlow,
            HasRunningTransformAnimation(object),
            display_locks,
        ));
        self.SetReference(key.into(), reference);
    }

    // cpp: layoutng/internal/anchor_map.h:209
    // cpp: layoutng/internal/anchor_map.cc:83-113
    pub fn SetReference(&mut self, key: AnchorKey, reference: *mut PhysicalAnchorReference) {
        AnchorMapSetReference(self, key, reference)
    }

    // cpp: layoutng/internal/anchor_map.h:212-217
    // cpp: layoutng/internal/anchor_map.cc:115-160
    pub fn SetFromChild(
        &mut self,
        child: &PhysicalFragment,
        additional_offset: PhysicalOffset,
        container_object: &LayoutObject,
        container_size: PhysicalSize,
        options: AnchorMapSetOptions,
        element_for_display_lock: Option<AnchorElement>,
    ) {
        AnchorMapSetFromChild(
            self,
            child,
            additional_offset,
            container_object,
            container_size,
            options,
            element_for_display_lock,
        )
    }
}

impl<'a> IntoIterator for &'a AnchorMap {
    type Item = AnchorMapEntry;
    type IntoIter = std::vec::IntoIter<AnchorMapEntry>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
