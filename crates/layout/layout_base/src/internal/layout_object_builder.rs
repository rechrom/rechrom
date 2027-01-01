#![allow(non_snake_case)]

use super::boundary::input::FontResolverScope;
use super::boundary::layout_boundary::{ConstructionFontResolver, CreateLayoutObject};
use super::layout_font_resolver::FontResolver;
use super::layout_inline::LayoutInline;
use super::layout_input::{
    AttachedStyleLayoutEquivalent, FrameLayoutState, NodeKind, StyleResourceData,
};
use crate::style_projection::StyleResourceBindings;
use super::layout_object::{AllowDestroyingLayoutObjectInFinalizerScope, LayoutObject};
use super::layout_object_factory_set::{FirstLetterText, LayoutObjectFactorySet};
use crate::layout_registry::LayoutRegistry;
use super::layout_pass_scope::LayoutObjectFactoryScope;
use super::layout_text::LayoutText;
use foundation::{DynamicTo, InitStringStatics, LayoutHeapScope, MakeGarbageCollected, Persistent, RuntimeEnabledFeatures, String as BlinkString};
use foundation::{Length};
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use memory_allocator::MemoryAllocator;
use std::{collections::HashMap, sync::Arc};

type ObjectMap<K, V> = HashMap<K, V, std::hash::RandomState, MemoryAllocator>;
type InputKeys = Vec<InputKey, MemoryAllocator>;

mod layout_algo_inline_collapsible_whitespace;
mod first_line_style;
mod layout_commit_output_node_lookup;
mod layout_fragment_paint_input;
mod layout_fragment_scroll_input;
mod layout_invalidation_input_updates;
pub use layout_invalidation_input_updates::PaintResourceFacts;
mod layout_invalidation_managed_input_admission;
mod layout_invalidation_managed_object_update;
mod layout_invalidation_node_input;
mod layout_invalidation_package;
mod layout_reuse_managed_input_index;
mod layout_reuse_managed_object_compatibility;
mod layout_reuse_paint_only_font_binding;
use layout_invalidation_managed_input_admission::{
    NonStyleInputsEqual, RefreshInputStyleRoots, RetainInputStyles,
};
use layout_invalidation_managed_object_update::StyleResources;
use layout_reuse_managed_input_index::BuildManagedInputIndex;
use layout_reuse_paint_only_font_binding::{FontRequestInputsEqual, PreservePaintOnlyFontBinding};

// The one-argument constructor is defined by //src/main/default_layout_engine.cc
// and supplies FullLayoutRegistry().objects from outside this Bazel package.
unsafe extern "Rust" {
    fn LayoutObjectTreeNew(space: &FrameLayoutState) -> LayoutObjectTree;
}

// cpp: layoutng/internal/layout_object_builder.h:17-78
pub struct LayoutObjectTree {
    storage_: *mut LayoutObjectTreeStorage,
}

pub use crate::layout_reuse::LayoutTreeUpdateStats;

/// Element::RebuildLayoutTree, core/dom/element.cc:6096-6116. DOM owns
/// the dirty paths. Layout verifies the live attachment and source style
/// before leaving a clean branch outside the transaction.
pub(crate) struct ChildLayoutTreeUpdate<'a> {
    pub style: &'a StyleComputedStyle,
    pub can_visit: &'a dyn Fn(u64, &StyleComputedStyle) -> bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct InputKey(u64, i32, bool, Arc<str>, usize);

// One creation source per text child. A counter never stores its
// generated string among the immutable attachment inputs.
#[derive(Clone, Default)]
enum TextSource {
    #[default]
    Ordinary,
    FirstLetter(FirstLetterText),
    Counter(Persistent<layout_style::style::content_data::CounterContentData>),
}

impl PartialEq for TextSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ordinary, Self::Ordinary) => true,
            (Self::FirstLetter(a), Self::FirstLetter(b)) => a == b,
            (Self::Counter(a), Self::Counter(b)) => {
                a.Get() == b.Get() || unsafe { (&*a.Get()).EqualsCounter(&*b.Get()) }
            }
            _ => false,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct TextInput {
    content: String,
    source: TextSource,
}

/// What LayoutTreeBuilderForElement / LayoutTreeBuilderForText handed one
/// LayoutObject at its last attachment (core/dom/layout_tree_builder.cc): the
/// node's identity and classification, the text, and the ComputedStyle with
/// its document resource bindings. The builder retains it only to recognise
/// an unchanged reattachment (Blink's DOM skips those through its own dirty
/// bits); layout itself reads the LayoutObject and its real node.
#[derive(Clone)]
struct AttachmentInput {
    id: u64,
    kind: NodeKind,
    style_generated: bool,
    /// The canonical Chromium style shared by Element and LayoutObject (a
    /// LayoutText without its own style shares its parent's).
    computed_style: *const StyleComputedStyle,
    /// The document resource client edges Blink keeps beside the style.
    resources: Arc<StyleResourceData>,
    text: TextInput,
    /// The element facts that select its LayoutObject class beyond `kind`
    /// (see [`ElementLayoutIdentity`]).
    identity: ElementLayoutIdentity,
}

/// The element state whose change makes Blink reattach the element so
/// Element::CreateLayoutObject picks a new class: the input type
/// (HTMLInputElement::UpdateType -> LazyReattachIfAttached,
/// core/html/forms/html_input_element.cc) and a select's menu-list/list-box
/// rendering (HTMLSelectElement::ChangeRendering,
/// core/html/forms/html_select_element.cc). Read from the live node.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct ElementLayoutIdentity {
    input_type: Option<dom_node::DOMInputType>,
    select_multiple: bool,
    select_size: Option<u32>,
}

impl ElementLayoutIdentity {
    fn Of(node: Option<dom_node::LiveNode<'_>>) -> Self {
        let Some(node) = node.filter(|node| node.IsElementNode()) else {
            return Self::default();
        };
        if !node.IsHTMLElement("select") {
            return Self {
                input_type: node.InputType(),
                ..Self::default()
            };
        }
        Self {
            input_type: None,
            select_multiple: node.FastHasAttribute("multiple"),
            select_size: node
                .FastGetAttribute("size")
                .and_then(|size| size.trim().parse::<u32>().ok()),
        }
    }

    /// The identity of node `id` under the current Document lease.
    fn OfId(id: u64) -> Self {
        Self::Of(crate::layout_engine::document_lease::LeasedDocument().and_then(|document| {
            document
                .FindNodeById(id)
                .map(|index| document.LiveNodeAt(index))
        }))
    }
}

impl AttachmentInput {
    // core/dom/element.cc:5773-5784, core/css/style_engine.cc:3432-3441.
    // The retained input roots keep these styles live even when destruction
    // of a parent has already cleared the child's LayoutObject style.
    fn AffectsCounters(&self) -> bool {
        self.kind != NodeKind::kText && unsafe { self.computed_style.as_ref() }
            .is_some_and(|s| !s.GetCounterDirectivesMap().is_null() || s.ContainsStyle())
    }

    fn CounterScopeChanged(&self, new: &StyleComputedStyle) -> bool {
        if self.kind == NodeKind::kText || std::ptr::eq(self.computed_style, new) {
            return false;
        }
        let old = unsafe { &*self.computed_style };
        !old.CounterDirectivesEqual(new) || old.ContainsStyle() != new.ContainsStyle()
    }
}

struct ManagedObject {
    object: *mut LayoutObject,
    parent: *mut LayoutObject,
    input: AttachmentInput,
    // Canonical Blink style installed on Node/LayoutObject.
    effective_computed_style: *const StyleComputedStyle,
    // These descriptors survive DOM style replacement and are read during the
    // next incremental comparison. LayoutObject::StyleRef can be a distinct
    // font-bound copy; tracing it does not retain the canonical source styles.
    input_style_roots: Vec<Persistent<StyleComputedStyle>>,
}

/// Non-CSS data attached by DOM/resource loading and needed when a source
/// `ComputedStyle` is frozen for Paint.  This stays separate from Blink's
/// style object, matching the resource/client relationship in Chromium.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaintStyleBinding {
    pub image_resource_id: Option<u64>,
}

pub struct PaintInputUpdate {
    pub sources: Vec<u64>,
    pub inline_ink_changes: Vec<u64>,
}

pub(crate) struct NodeInputObjectUpdate {
    pub(crate) object: *mut LayoutObject,
}

pub(crate) struct NodeInputUpdate {
    pub(crate) objects: Vec<NodeInputObjectUpdate>,
    pub(crate) relations_changed: bool,
}

// cpp: layoutng/internal/layout_object_builder.h:75-77
// cpp: layoutng/internal/boundary/layout_boundary.cc:2181-2191
// cpp: layoutng/internal/boundary/layout_boundary.cc:2355-2362
// Input identities and parent attachments are stable between attachment
// transactions. This is the boundary equivalent of Node::GetLayoutObject;
// local updates must not search every resident object for one DOM identity.
struct ManagedInputIndex {
    owner: MemoryAllocator,
    by_id: ObjectMap<u64, InputKeys>,
    children: ObjectMap<*mut LayoutObject, InputKeys>,
}

/// One attached object's position among the objects attached under the same
/// LayoutTreeBuilder parent, in DOM attachment order (Blink derives it from
/// the flat tree, LayoutTreeBuilderTraversal). Anonymous wrappers the
/// LayoutObject tree inserts between them do not appear here.
#[derive(Clone, Copy)]
struct AttachmentLinks {
    parent: *mut LayoutObject,
    previous: *mut LayoutObject,
    next: *mut LayoutObject,
}

#[derive(Clone, Copy)]
struct AttachmentChildren {
    first: *mut LayoutObject,
    last: *mut LayoutObject,
}

pub struct LayoutObjectTreeStorage {
    owner: MemoryAllocator,
    detached_elements: std::rc::Rc<std::cell::RefCell<Vec<u64>>>,
    detached_parent: Option<crate::layout_detach::LayoutDetachedParent>,
    fonts: Box<dyn FontResolver>,
    registry: Arc<LayoutRegistry>,
    // Canonical allocation roots, indexed for removal by the exact retired
    // object. Subtree updates must not census every live allocation to unpin one.
    objects: ObjectMap<*mut LayoutObject, Persistent<LayoutObject>>,
    retired: Vec<*mut LayoutObject>,
    root: Persistent<LayoutObject>,
    // The source objects and their input owners have stable storage. Hash
    // bucket updates move handles, never the large style/metadata descriptors.
    managed: ObjectMap<InputKey, Box<ManagedObject, MemoryAllocator>>,
    input_index: std::cell::OnceCell<ManagedInputIndex>,
    partial_index: Option<ManagedInputIndex>,
    attached_keys: InputKeys,
    pending: ObjectMap<InputKey, Box<ManagedObject, MemoryAllocator>>,
    occurrences: ObjectMap<(u64, i32, bool, Arc<str>), usize>,
    // The object placed last under each parent in this transaction.
    last_child: ObjectMap<*mut LayoutObject, *mut LayoutObject>,
    attachment_links: ObjectMap<*mut LayoutObject, AttachmentLinks>,
    attachment_children: ObjectMap<*mut LayoutObject, AttachmentChildren>,
    updating: bool,
    // A local projection can change a counter read by a retained sibling.
    counters_changed: bool,
    may_have_first_line_styles: bool,
    reattach: std::collections::HashSet<u64>,
    stats: LayoutTreeUpdateStats,
    editing: std::rc::Rc<crate::editing_state::LayoutEditingState>,
    // Page::GetAutoscrollController() for LayoutObject::WillBeDestroyed
    // (layout_object.cc:4086-4091), bound on the root LayoutView.
    pub(crate) autoscroll_controller: Option<
        std::rc::Rc<dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController>,
    >,
}

impl LayoutObjectTreeStorage {
    fn new(space: &FrameLayoutState, registry: Arc<LayoutRegistry>) -> Self {
        let _heap_scope = LayoutHeapScope::new();
        let fonts = ConstructionFontResolver(space);
        let owner = &space.object_tree_allocator;
        Self {
            detached_elements: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            detached_parent: None,
            fonts,
            owner: owner.clone(),
            registry,
            objects: HashMap::new_in(owner.clone()),
            retired: Vec::new(),
            root: Persistent::from_ptr(std::ptr::null_mut()),
            managed: HashMap::new_in(owner.clone()),
            input_index: std::cell::OnceCell::new(),
            partial_index: None,
            attached_keys: Vec::new_in(owner.clone()),
            pending: HashMap::new_in(owner.clone()),
            occurrences: HashMap::new_in(owner.clone()),
            last_child: HashMap::new_in(owner.clone()),
            attachment_links: HashMap::new_in(owner.clone()),
            attachment_children: HashMap::new_in(owner.clone()),
            updating: false,
            counters_changed: false,
            may_have_first_line_styles: false,
            reattach: Default::default(),
            stats: LayoutTreeUpdateStats::default(),
            editing: std::rc::Rc::new(Default::default()),
            autoscroll_controller: None,
        }
    }

    fn InputIndex(&self) -> &ManagedInputIndex {
        if let Some(index) = self.input_index.get() {
            index
        } else {
            BuildManagedInputIndex(self)
        }
    }
    fn InputKeys(&self, id: u64) -> &[InputKey] {
        self.InputIndex()
            .by_id
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    fn ChildKeys(&self, parent: *mut LayoutObject) -> &[InputKey] {
        self.InputIndex()
            .children
            .get(&parent)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn Place(&mut self, parent: *mut LayoutObject, object: *mut LayoutObject) {
        layout_invalidation_package::place(self, parent, object)
    }
}

impl Drop for LayoutObjectTreeStorage {
    fn drop(&mut self) {
        let root = self.root.Get();
        if !root.is_null() && !unsafe { &*root }.WasDestroyedForTreeUpdate() {
            let _object_factory_scope = LayoutObjectFactoryScope::new(&self.registry.objects);
            let _allow_destroy = AllowDestroyingLayoutObjectInFinalizerScope::new();
            unsafe { &mut *root }.Destroy();
        }
    }
}

impl Drop for LayoutObjectTree {
    // cpp: layoutng/internal/layout_object_builder.h:24-24
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2376-2376
    fn drop(&mut self) {
        if !self.storage_.is_null() {
            // A tree owned by a garbage-collected object (an SVG image's
            // document, for one) is dropped by that object's finalizer while
            // the heap sweeps. The sweep is already the active heap context and
            // forbids opening a scope; only a mutator-side drop opens one.
            let _heap_scope = (!foundation::IsLayoutHeapSweepingOnOwningThread())
                .then(LayoutHeapScope::new);
            unsafe { drop(Box::from_raw(self.storage_)) };
            self.storage_ = std::ptr::null_mut();
        }
    }
}

impl LayoutObjectTree {
    #[inline(always)]
    pub fn OutputNode(&self, id: u64) -> Option<&LayoutObject> {
        layout_commit_output_node_lookup::output_node(self, id)
    }

    #[inline(always)]
    pub(crate) fn OutputNodeMut(&mut self, id: u64) -> Option<&mut LayoutObject> {
        layout_commit_output_node_lookup::output_node_mut(self, id)
    }
    // cpp: layoutng/internal/layout_object_builder.h:22-23
    pub fn new(space: &FrameLayoutState) -> Self {
        unsafe { LayoutObjectTreeNew(space) }
    }

    // cpp: layoutng/internal/boundary/layout_boundary.cc:2364-2374
    pub fn new_with_factories(space: &FrameLayoutState, factories: &LayoutObjectFactorySet) -> Self {
        let registry = LayoutRegistry { objects: factories.clone(), ..Default::default() };
        Self::from_registry(space, Arc::new(registry))
    }

    pub(crate) fn from_registry(space: &FrameLayoutState, registry: Arc<LayoutRegistry>) -> Self {
        InitStringStatics();
        Length::Initialize();
        Self {
            storage_: Box::into_raw(Box::new(LayoutObjectTreeStorage::new(space, registry))),
        }
    }

    /// Reconcile one projection while keeping the tree reusable after a panic.
    pub fn Update<T>(&mut self, build: impl FnOnce(&mut Self) -> T) -> T {
        self.BeginUpdate();
        self.CompleteUpdate(build)
    }

    // Element::RebuildLayoutTree keeps clean branches outside the attachment
    // transaction. Validate the existing parent/anchor before changing anything;
    // anonymous or flattened attachment contexts need a wider dirty root.
    pub fn UpdateSubtree(
        &mut self,
        id: u64,
        parent_id: u64,
        build: impl FnOnce(&mut Self, &mut LayoutObject),
    ) -> bool {
        layout_invalidation_package::update_subtree(self, id, parent_id, None, build)
    }

    pub(crate) fn RebuildChildrenLayoutTrees(
        &mut self,
        id: u64,
        parent_id: u64,
        children: ChildLayoutTreeUpdate<'_>,
        build: impl FnOnce(&mut Self, &mut LayoutObject),
    ) -> bool {
        layout_invalidation_package::update_subtree(self, id, parent_id, Some(children), build)
    }

    // ContainerNode::RebuildLayoutTreeForChild (container_node.cc:1622-1642).
    // Only the direct children deliberately left in the live index by
    // update_subtree can be visited here. Advance the normal insertion cursor
    // so text sees the same preceding in-flow sibling as on attachment.
    pub(crate) fn DidVisitElement(&mut self, parent: &mut LayoutObject, id: u64) -> bool {
        let storage = unsafe { &mut *self.storage_ };
        let Some(keys) = storage.partial_index.as_ref().and_then(|index| index.by_id.get(&id)) else {
            return false;
        };
        let [key] = keys.as_slice() else { return false };
        let Some(record) = storage.managed.get(key) else { return false };
        if !std::ptr::eq(record.parent, parent) || record.input.style_generated {
            return false;
        }
        let object = record.object;
        storage.Place(parent, object);
        storage.stats.reused += 1;
        true
    }

    fn CompleteUpdate<T>(&mut self, build: impl FnOnce(&mut Self) -> T) -> T {
        layout_invalidation_package::complete_update(self, build)
    }

    /// Give a one-shot input adapter only attachment operations. The host
    /// retains ownership and transaction control; no additional Update begins.
    pub fn WithAttachment<T>(
        &mut self,
        build: impl FnOnce(&mut crate::layout_engine::LayoutTreeBuilder<'_>) -> T,
    ) -> T {
        build(&mut crate::layout_engine::LayoutTreeBuilder::new(self))
    }

    pub fn BeginUpdate(&mut self) {
        layout_invalidation_package::begin_update(self)
    }

    pub fn FinishUpdate(&mut self) {
        layout_invalidation_package::finish_update(self)
    }

    pub(crate) fn HasManagedInputForNode(&self, node_id: u64) -> bool {
        !unsafe { &*self.storage_ }.InputKeys(node_id).is_empty()
    }
    pub(crate) fn DetachElementLayoutTree(
        &mut self,
        node_id: u64,
        performing_reattach: bool,
    ) -> bool {
        layout_invalidation_package::detach_element_layout_tree(self, node_id, performing_reattach)
    }

    pub(crate) fn Reattach(&mut self, node_ids: &[u64]) {
        layout_invalidation_package::reattach(self, node_ids)
    }

    pub fn UpdateStats(&self) -> &LayoutTreeUpdateStats {
        &unsafe { &*self.storage_ }.stats
    }
    pub(crate) fn TakeDetachedParent(
        &mut self,
    ) -> Option<crate::layout_detach::LayoutDetachedParent> {
        unsafe { &mut *self.storage_ }.detached_parent.take()
    }
    pub(crate) fn TakeDetachedElements(&mut self) -> Vec<u64> {
        std::mem::take(&mut *unsafe { &*self.storage_ }.detached_elements.borrow_mut())
    }

    pub(crate) fn TakeCountersChanged(&mut self) -> bool {
        let storage = unsafe { &mut *self.storage_ };
        std::mem::take(&mut storage.counters_changed)
    }

    pub(crate) fn HasRoot(&self) -> bool {
        let root = unsafe { &*self.storage_ }.root.Get();
        !root.is_null() && !unsafe { &*root }.WasDestroyedForTreeUpdate()
    }

    // Rust's ownership move preserves the source's move-only tree contract;
    // Clone and Copy are deliberately absent.
    // cpp: layoutng/internal/layout_object_builder.h:25-28
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2378-2381
    pub fn Move(self) -> Self {
        self
    }

    /// Dispatch source virtuals with the factories retained by this tree.
    /// Keep the scope synchronous so its thread-local pointer cannot outlive
    /// the storage which owns the actual SVG/table assembly callbacks.
    pub(crate) fn WithObjectFactoryScope<T>(&self, operation: impl FnOnce() -> T) -> T {
        let storage = unsafe { &*self.storage_ };
        let _factory_scope = LayoutObjectFactoryScope::new(&storage.registry.objects);
        operation()
    }

    // LayoutTreeBuilderForElement::CreateLayoutObject over the element's
    // ComputedStyle (core/dom/layout_tree_builder.cc,
    // core/layout/layout_object.cc:2991-2995 LayoutObject::SetStyle; Chromium
    // 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the object retains the
    // StyleEngine's style itself, with the document resource bindings and
    // ImageLoader's image beside it.
    // cpp: layoutng/internal/layout_object_builder.h:30-35
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2383-2392
    pub fn CreateRoot(
        &mut self,
        id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
    ) -> &mut LayoutObject {
        let object = unsafe { &mut *self.storage_ }.Create(
            std::ptr::null_mut(),
            id,
            NodeKind::kBox,
            style,
            StyleResources::Bindings(resources, image_resource_id),
            debug_name,
            TextInput::default(),
            false,
            None,
        );
        unsafe { &mut *object }
    }

    // cpp: layoutng/internal/layout_object_builder.h:39-47
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2394-2408
    pub fn AddBox(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
        kind: NodeKind,
        style_generated: bool,
    ) -> Option<&mut LayoutObject> {
        if kind == NodeKind::kText || kind == NodeKind::kReplaced {
            panic!("AddBox requires a box-producing NodeKind");
        }
        let object = unsafe { &mut *self.storage_ }.Create(
            parent,
            id,
            kind,
            style,
            StyleResources::Bindings(resources, image_resource_id),
            debug_name,
            TextInput::default(),
            style_generated,
            None,
        );
        unsafe { object.as_mut() }
    }

    // cpp: layoutng/internal/layout_object_builder.h:49-55
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2410-2421
    pub fn AddReplaced(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        debug_name: String,
        kind: NodeKind,
    ) -> &mut LayoutObject {
        if kind != NodeKind::kReplaced && kind != NodeKind::kFrame {
            panic!("AddReplaced requires a replaced NodeKind");
        }
        let object = unsafe { &mut *self.storage_ }.Create(
            parent,
            id,
            kind,
            style,
            StyleResources::Bindings(resources, image_resource_id),
            debug_name,
            TextInput::default(),
            false,
            None,
        );
        unsafe { &mut *object }
    }

    /// Anonymous replaced child created by generated ContentData. Chromium's
    /// ImageContentData::CreateLayoutObject creates a LayoutImage and applies
    /// the originating pseudo style; keep that identity distinct from a real
    /// DOM replaced element while using the same translated replaced factory.
    // cpp: core/layout/layout_image.h:53-53
    // cpp: core/layout/layout_image.cc:54-58
    pub fn AddGeneratedReplaced(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
        image_resource_id: Option<u64>,
        style_image: *mut layout_style::style::style_image::StyleImage,
        list_marker_image: bool,
        debug_name: String,
    ) -> &mut LayoutObject {
        let object = unsafe { &mut *self.storage_ }.Create(
            parent,
            id,
            NodeKind::kReplaced,
            style,
            StyleResources::Bindings(resources, image_resource_id),
            debug_name,
            TextInput::default(),
            true,
            None,
        );
        // cpp: core/style/content_data.cc ImageContentData::CreateLayoutObject:
        // the generated LayoutImage's resource is a LayoutImageResourceStyleImage
        // over the content's StyleImage; its natural size follows that image
        // (LayoutImage::ImageChanged -> UpdateNaturalSizeIfNeeded, then
        // LayoutReplaced::NaturalSizeChanged when it changed).
        // ImageContentData::CreateLayoutObject (content_data.cc:84-95) gives
        // the generated LayoutImage SetPseudoElementStyle(owner): a style
        // inheriting from the ::before/::after/::marker box, not the box's
        // own, so the box's margins, borders and sizes are not applied to
        // the image again. A generated (gradient/paint) image fills the box.
        // For display:contents, PseudoElement::AdjustedLayoutStyle supplies
        // an internal inline owner (pseudo_element.cc:423-441). It is recognised by
        // its pseudo style type, not by pointer identity with `style`: the
        // pseudo box's attached style is replaced by its font-bound copy
        // (layout_invalidation_prepare_tree rebind_element_fonts), so a later
        // attach transaction that recreates the image would otherwise give
        // it the box's own margins and size (docs.rs toolbar icons, a
        // flex-item ::before with content: url()).
        if !list_marker_image && parent.IsPseudoElement() {
            let match_parent_size = unsafe { style_image.as_ref() }
                .is_some_and(|style_image| style_image.IsGeneratedImage());
            unsafe { &mut *object }
                .SetPseudoElementStyleWithMatchParentSize(parent, match_parent_size);
        }
        let image = DynamicTo::<crate::internal::layout_replaced::LayoutInputReplaced>(object);
        if !image.is_null()
            && !style_image.is_null()
            && unsafe { &*image }.SetStyleImage(style_image, list_marker_image)
        {
            unsafe { &mut *object }.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                &raw const crate::internal::layout_invalidation_reason::kSizeChanged,
            );
        }
        unsafe { &mut *object }
    }

    /// LayoutTreeBuilderForText: a LayoutText with its own ComputedStyle, or,
    /// for `style` None, its LayoutTreeBuilder parent's style and resource
    /// bindings (Text::RecalcTextStyle, core/dom/text.cc).
    // cpp: layoutng/internal/layout_object_builder.h:61-67
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2423-2433
    pub fn AddText(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        text: String,
        debug_name: String,
        style: Option<(&StyleComputedStyle, &StyleResourceBindings<'_>)>,
        style_generated: bool,
    ) -> &mut LayoutObject {
        self.AddTextFragment(parent, id, text, debug_name, style, style_generated, None)
    }

    pub(crate) fn AddTextFragment(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        content: String,
        debug_name: String,
        style: Option<(&StyleComputedStyle, &StyleResourceBindings<'_>)>,
        style_generated: bool,
        first_letter: Option<FirstLetterText>,
    ) -> &mut LayoutObject {
        self.AddTextInput(
            parent, id, debug_name, style, style_generated,
            TextInput {
                content,
                source: first_letter.map_or(TextSource::Ordinary, TextSource::FirstLetter),
            },
        )
    }

    pub(crate) fn AddCounter(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        debug_name: String,
        style: Option<(&StyleComputedStyle, &StyleResourceBindings<'_>)>,
        data: &Persistent<layout_style::style::content_data::CounterContentData>,
    ) -> &mut LayoutObject {
        self.AddTextInput(
            parent, id, debug_name, style, true,
            TextInput { content: String::new(), source: TextSource::Counter(data.clone()) },
        )
    }

    fn AddTextInput(
        &mut self,
        parent: &mut LayoutObject,
        id: u64,
        debug_name: String,
        style: Option<(&StyleComputedStyle, &StyleResourceBindings<'_>)>,
        style_generated: bool,
        text: TextInput,
    ) -> &mut LayoutObject {
        let (style, resources) = match style {
            Some((style, resources)) => (
                style as *const StyleComputedStyle,
                StyleResources::Bindings(resources, None),
            ),
            None => (std::ptr::null(), StyleResources::Inherited),
        };
        let object = unsafe { &mut *self.storage_ }.Create(
            parent,
            id,
            NodeKind::kText,
            style,
            resources,
            debug_name,
            text,
            style_generated,
            None,
        );
        unsafe { &mut *object }
    }

    // cpp: layoutng/internal/layout_object_builder.h:69-71
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2435-2451
    pub fn NeedsCollapsibleWhitespace(&self, parent: &LayoutObject) -> bool {
        layout_algo_inline_collapsible_whitespace::needs_collapsible_whitespace(self, parent)
    }

    /// Attach the shared editing state to the resident layout tree.
    pub fn SetEditingState(
        &mut self,
        state: std::rc::Rc<crate::editing_state::LayoutEditingState>,
    ) {
        let storage = unsafe { &mut *self.storage_ };
        if !std::rc::Rc::ptr_eq(&storage.editing, &state) {
            state
                .selections
                .layout_selection
                .borrow_mut()
                .SetHasPendingSelection();
        }
        storage.editing = state;
        if let Some(view) = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(storage.root.Get())
                .as_mut()
        } {
            view.BindEditingSelection(&storage.editing);
        }
    }
    pub(crate) fn BindLayoutEngines(&mut self, registry: &Arc<LayoutRegistry>) {
        let storage = unsafe { &mut *self.storage_ };
        if let Some(view) = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(storage.root.Get())
                .as_mut()
        } {
            view.registry = Some(Arc::clone(registry));
        }
    }

    /// Page::GetAutoscrollController() for this tree's LayoutObjects
    /// (layout_object.cc:4086-4091), bound on its LayoutView.
    pub fn SetAutoscrollController(
        &mut self,
        controller: &std::rc::Rc<
            dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController,
        >,
    ) {
        let storage = unsafe { &mut *self.storage_ };
        storage.autoscroll_controller = Some(controller.clone());
        if let Some(view) = unsafe {
            foundation::DynamicTo::<crate::internal::layout_view::LayoutView>(storage.root.Get())
                .as_mut()
        } {
            view.BindAutoscrollController(storage.autoscroll_controller.clone());
        }
    }
    pub fn EditingState(&self) -> std::rc::Rc<crate::editing_state::LayoutEditingState> {
        unsafe { &*self.storage_ }.editing.clone()
    }
    /// Invalidate the affected control and its container chain, retaining siblings.
    pub fn InvalidateEditing(&mut self, id: u64) -> bool {
        layout_invalidation_input_updates::invalidate_editing(self, id)
    }

    /// Invalidate selection drawing without invalidating text-control geometry.
    ///
    /// Chromium's LayoutSelection marks every LayoutObject whose selection
    /// state or boundary changed, and ObjectPaintInvalidator converts that bit
    /// to kSelection invalidation. Rechrom records a control's selection with
    /// the text object's ordinary display-item client, so invalidate the
    /// resident selection leaves below the control input before the paint-only
    /// export. Text controls use generated editor/text inputs with derived ids,
    /// so looking up only the host id would miss the client that records glyphs.
    ///
    /// Source: third_party/blink/renderer/core/editing/layout_selection.cc:
    ///         217-334, 954-977;
    ///         core/paint/object_paint_invalidator.cc:96-116.
    pub fn InvalidateSelectionPaint(&mut self, id: u64) -> Vec<*mut LayoutObject> {
        layout_invalidation_input_updates::invalidate_selection_paint(self, id)
    }

    pub(crate) fn InvalidateCaretTextPaint(&mut self, id: u64) -> Vec<*mut LayoutObject> {
        layout_invalidation_input_updates::invalidate_caret_text_paint(self, id)
    }

    /// Deliver ImageResourceObserver::ImageChanged to source document-image
    /// clients when an embedding environment value changes.
    pub fn InvalidateDocumentImageClients(
        &mut self,
        images: &[super::layout_input::PaintImage],
    ) -> usize {
        layout_invalidation_input_updates::invalidate_document_image_clients(self, images)
    }

    /// Deliver the paint-client invalidations (ImageChanged, canvas DidDraw,
    /// base background, viewport and paint-environment changes) for the
    /// difference between two immutable document paint-resource catalogs.
    pub fn InvalidatePaintResourceClients(
        &mut self,
        before: &PaintResourceFacts<'_>,
        after: &PaintResourceFacts<'_>,
    ) -> usize {
        layout_invalidation_input_updates::invalidate_paint_resource_clients(self, before, after)
    }

    pub(crate) fn InvalidateGeometryClients(
        &mut self,
        before: &PaintResourceFacts<'_>,
        after: &PaintResourceFacts<'_>,
    ) {
        layout_invalidation_input_updates::invalidate_geometry_clients(self, before, after)
    }

    /// Synchronize ordinary scroll paint metadata while retaining geometry,
    /// node identity and the owning tree's source descriptor.
    /// None means no target. A matched request still clears its scroll
    /// anchor, but only an actual offset change requires a paint refresh.
    pub fn UpdateScrollOffset(
        &mut self,
        id: u64,
        offset: super::layout_input::Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
    ) -> Option<bool> {
        layout_fragment_scroll_input::update_scroll_offset(self, id, offset, scroll_type)
    }

    /// Retain the compositor-admitted visibility bit on the source scroll owner.
    pub fn UpdateScrollbarsHiddenIfOverlay(&mut self, id: u64, hidden: bool) -> bool {
        layout_fragment_scroll_input::update_scrollbars_hidden_if_overlay(self, id, hidden)
    }

    /// Update the source style for one real element after style resolution has
    /// proved that geometry and tree attachment are unchanged. This is the
    /// targeted counterpart of the paint-only branch in Create(): the source
    /// layout style/result remain resident, while fragment-local paint data reads the new
    /// paint data from the element metadata.
    pub fn UpdatePaintStyle(
        &mut self,
        id: u64,
        style: &StyleComputedStyle,
    ) -> Option<PaintStyleBinding> {
        layout_fragment_paint_input::update_paint_style(self, id, style)
    }

    /// Element::RecalcOwnStyle / Text::RecalcTextStyle -> LayoutObject::SetStyle
    /// (core/dom/element.cc, core/dom/text.cc, core/layout/layout_object.cc:
    /// 2991-3030) on every resident LayoutObject of node `id` and the
    /// LayoutTexts that take its style; ordinary style changes do not
    /// reattach siblings. A retained object is restyled in place (one style
    /// diff, dirty bits from it); a change of attachment inputs reuses
    /// Create's implementation after proving the object class and attachment
    /// are unchanged. Complex generated sources keep the ordinary attachment
    /// transaction (None). `style` is shared by every restyled object, with
    /// one resource projection of `resources`.
    pub fn SetStyleForNode(
        &mut self,
        id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<NodeInputUpdate> {
        layout_invalidation_node_input::update_node_input(self, id, style, resources)
    }

    pub(crate) fn UpdateVideoLayoutState(
        &mut self,
        id: u64,
    ) -> Option<*mut LayoutObject> {
        layout_invalidation_node_input::update_video_layout_state(self, id)
    }

    /// LayoutObject::UpdateFromElement (core/layout/layout_object.h, the
    /// virtual LayoutImage / LayoutVideo / form-control objects override)
    /// together with the SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaint-
    /// Invalidation(kAttributeChanged) Element::AttributeChanged and the
    /// resource observers issue when element state the LayoutObject reads
    /// changed without a style change. Returns the updated objects.
    pub fn UpdateFromElement(&mut self, id: u64) -> Vec<*mut LayoutObject> {
        layout_invalidation_node_input::update_from_element(self, id)
    }

    /// The SetStyle of a paint-only lifecycle: Element::RecalcOwnStyle whose
    /// StyleDifference keeps geometry (ComputedStyle::VisualInvalidationDiff),
    /// applied on the resident objects without invalidating the layout
    /// result. None when the change needs layout.
    pub fn SetPaintOnlyStyleForNode(
        &mut self,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate> {
        layout_fragment_paint_input::update_paint_input(self, id, style, resources)
    }

    /// The resident LayoutObjects attached for input node `id`.
    pub(crate) fn InputObjects(&self, id: u64) -> impl Iterator<Item = *mut LayoutObject> + '_ {
        let storage = unsafe { &*self.storage_ };
        storage
            .InputKeys(id)
            .iter()
            .map(move |key| storage.managed[key].object)
    }

    /// Exclusive access to the tree-owned root for the layout entry point.
    pub fn RootMut(&mut self) -> &mut LayoutObject {
        let root = unsafe { &mut *self.storage_ }.root.Get();
        assert!(!root.is_null(), "LayoutObjectTree has no root");
        unsafe { &mut *root }
    }

    /// Native Node::GetLayoutObject identity lookup. Reuses the resident
    /// attachment index; resource consumers never traverse a copied hit tree.
    pub fn GetLayoutObjectForNode(&self, node_id: u64) -> Option<&LayoutObject> {
        let storage = unsafe { &*self.storage_ };
        storage.InputKeys(node_id).iter().find_map(|key| {
            let managed = storage.managed.get(key)?;
            if managed.input.style_generated {
                return None;
            }
            unsafe { managed.object.as_ref() }.filter(|object| !object.WasDestroyedForTreeUpdate())
        })
    }

    /// The LayoutObject owning the ScrollableArea `node_id`'s scroll APIs
    /// reach: the node's own box, except that the document element (the
    /// scrolling element) reaches the LayoutView's area
    /// (LocalFrameView::LayoutViewport), as Element::scrollTop/setScrollTop
    /// and LocalDOMWindow::scrollTo do. The html box itself never scrolls:
    /// its overflow propagates to the viewport.
    pub fn GetScrollerObjectForNode(&self, node_id: u64) -> Option<&LayoutObject> {
        let object = self.GetLayoutObjectForNode(node_id)?;
        if object.IsDocumentElementBox() {
            return unsafe { object.Parent().as_ref() };
        }
        Some(object)
    }

    pub fn GetLayoutObjectForNodeMut(&mut self, node_id: u64) -> Option<&mut LayoutObject> {
        let storage = unsafe { &mut *self.storage_ };
        let keys = storage.InputKeys(node_id).to_vec();
        keys.into_iter().find_map(|key| {
            let managed = storage.managed.get_mut(&key)?;
            if managed.input.style_generated {
                return None;
            }
            unsafe { managed.object.as_mut() }.filter(|object| !object.WasDestroyedForTreeUpdate())
        })
    }

    // cpp: layoutng/internal/layout_object_builder.h:73-73
    // cpp: layoutng/internal/boundary/layout_boundary.cc:2453-2457
    pub fn Root(&self) -> &LayoutObject {
        let root = unsafe { &*self.storage_ }.root.Get();
        if root.is_null() {
            panic!("LayoutObjectTree has no root");
        }
        unsafe { &*root }
    }
}
