//! Borrowed access to the engine's resident layout result. No exported tree,
//! DOM ownership or source LayoutObject handle crosses this interface.
use super::*;
use crate::internal::{
    layout_box_model_object::LayoutBoxModelObject, layout_inline::LayoutInline,
};
use foundation::{ PhysicalOffset, PhysicalRect, PhysicalSize};
use crate::fragment_tree::{
    FragmentPaintData, LayoutResultHandle, PaintPropertiesHandle,
};
use crate::boundary_types::PrePaintSlot;
use crate::fragment_data::{
    FragmentPaintBinding, FragmentPaintSidecar, FragmentPaintSidecarRef, KeyedPaintSidecars,
};
use memory_allocator::MemoryAllocator;
use crate::layout_result::LayoutResult;
use crate::physical_box_fragment::PhysicalBoxFragment;
use crate::physical_fragment::PhysicalFragment;
use layout_geometry::geometry::physical_rect::PhysicalRectExt;
use layout_style::style::style_transform::{
    ApplyIndependentTransformProperties, ApplyMotionPath, ApplyTransformOperations,
    ApplyTransformOrigin,
};
use std::cell::{Cell, UnsafeCell};
use std::collections::HashMap;
use std::sync::Arc;
// Hit-test family (engine/hit_test), compiled as a LayoutOutput child for LayoutNode access.
mod hit_test;
// PaintLayer facts PrePaint reads from the visited object (CullRectUpdater, PaintInvalidator).
mod pre_paint_layer;
// Borrowed live ComputedStyle and Layout-computed paint data painters read
// from the painted fragment (PhysicalFragment::Style(), rare data).
mod paint_style_access;
pub use paint_style_access::{
    MathMLOperatorGlyphRuns,
};
#[cfg(feature = "translation_in_progress")]
mod spatial_navigation_geometry;
pub use hit_test::{
    NativeHitTestChildren, NativeHitTestCursor, NativeHitTestInlineItem, NativeHitTestInlineItems,
    NativeHitTestTarget,
};

/// Opaque lifetime lease for the canonical Paint publication state and the
/// LayoutResult it was taken from. It carries no Layout API and exposes no
/// storage to Paint.
///
/// The publication state outlives a replacement LayoutResult (see
/// LayoutPaintState::AdoptReplacementResult), as Chromium's FragmentData
/// outlives relayout on its LayoutObject; the lease additionally keeps the
/// exact result alive, so every fragment a consumer retained from it stays
/// resident until that consumer has moved to a newer lease.
#[derive(Clone)]
pub struct PaintFragmentLease {
    owner: Arc<dyn std::any::Any>,
    generation: u64,
    result: foundation::Persistent<()>,
}

impl PaintFragmentLease {
    /// The same publication state and the same LayoutResult: every cursor
    /// taken from one lease names exactly the fragments of the other.
    pub fn PtrEq(&self, other: &Self) -> bool {
        self.SameSidecarOwner(other) && self.result.Get() == other.result.Get()
    }

    /// The same publication state, possibly over a replacement LayoutResult.
    /// Cursors and FragmentPaintData sidecar references taken through
    /// `other` remain valid for `self`'s state; a cursor still names its own
    /// fragment, which the replacement result reaches only if Layout reused
    /// it (a cache hit keeps a clean child's fragment across its parent's
    /// relayout; only relaid-out boxes replace theirs,
    /// core/layout/layout_box.cc:2523-2561,2620-2661).
    pub fn SameSidecarOwner(&self, other: &Self) -> bool {
        self.generation == other.generation && Arc::ptr_eq(&self.owner, &other.owner)
    }
}

mod layout_fragment_fragment_client_rect_queries;
mod layout_fragment_fragment_cursor_children;
mod layout_fragment_layout_metrics;
mod layout_fragment_text_fragment_queries;

#[cfg(feature = "translation_in_progress")]
mod layout_algo_inline_editing_text_runs;
#[cfg(feature = "translation_in_progress")]
pub use layout_algo_inline_editing_text_runs::{
    EditingTextIteratorBehavior, EditingTextRun, EditingTextRunCursor,
};

mod layout_algo_inline_layout_output_editing_queries;

#[cfg(feature = "translation_in_progress")]
mod layout_algo_inline_visual_caret_movement;
#[cfg(feature = "translation_in_progress")]
pub use layout_algo_inline_visual_caret_movement::{
    EditingCaretDirections, VisualCaretMoveDirection, VisualCaretMoveResult,
};

#[cfg(feature = "translation_in_progress")]
mod layout_algo_inline_editing_line_movement;
#[cfg(feature = "translation_in_progress")]
pub use layout_algo_inline_editing_line_movement::EditingLinePositionResult;

mod layout_algo_inline_editing_text_offset_mapping;
pub use layout_algo_inline_editing_text_offset_mapping::EditingInlineContentsBlockIdentity;
#[cfg(feature = "translation_in_progress")]
mod layout_algo_inline_editing_text_iterator_facts;
#[cfg(feature = "translation_in_progress")]
pub use layout_algo_inline_editing_text_iterator_facts::{
    EditingAnonymousPlaceholderFacts, EditingBackwardsTextFacts, EditingBlockFlowPlaceholderFacts,
    EditingMovePageFacts, EditingParagraphLayoutFacts, EditingParagraphTextFacts,
    EditingTextIteratorObjectFacts,
};

#[cfg(feature = "translation_in_progress")]
mod editing_inner_text;
#[cfg(feature = "translation_in_progress")]
pub use editing_inner_text::InnerTextLayoutFacts;

#[cfg(feature = "translation_in_progress")]
mod editing_visible_bounds;

mod paint_fragment_view;
pub use paint_fragment_view::{FragmentChildren as PaintFragmentChildren, FragmentWalk, PaintFragmentView};
mod geometry;
pub use geometry::LayoutGeometry;

#[derive(Clone, Copy)]
pub struct LayoutOutput<'a> {
    pub(super) engine: &'a dyn LayoutGeometry,
}
pub struct LayoutNode<'a> {
    output: LayoutOutput<'a>,
    object: &'a LayoutObject,
}
impl LayoutEngine {
    /// EventHandler::PerformHitTest admission, event_handler.cc:374-387.
    /// The resident LayoutView's layout history survives dirty result removal.
    pub fn HasCompletedLayoutForHitTest(&self) -> bool {
        self.tree_
            .as_ref()
            .is_some_and(|tree| tree.Root().EverHadLayout())
    }
    /// Node::GetLayoutObject reads the resident attachment registry, including
    /// synchronous detach. This does not require/publish a fragment result.
    pub fn CurrentLayoutNode(&self, id: u64) -> Option<LayoutNode<'_>> {
        LayoutNode::from_resident(self, id)
    }
}

impl LayoutNode<'_> {
    /// MoveCommands::VerticalScrollDistance reads the focused native LayoutBox
    /// and the real layout viewport scroll area, move_commands.cc:65-91.
    pub fn EditingPageMovementFacts(&self) -> Option<(bool, i32, i32)> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(self.object).as_ref()
        }?;
        let root = self.output.engine.GetLayoutTree()?.Root();
        let viewport = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(root).as_ref()
        }?;
        let scrollable = unsafe { viewport.GetScrollableArea().as_ref() }?;
        Some((
            matches!(
                self.object.StyleRef().OverflowY(),
                style_values::EOverflow::kScroll | style_values::EOverflow::kAuto
            ),
            box_.PhysicalPaddingBoxRect().size.height.ToInt(),
            scrollable
                .VisibleContentRect(
                    crate::internal::scroll_types::IncludeScrollbarsInRect::kExcludeScrollbars,
                )
                .height(),
        ))
    }
    /// Untransformed device-pixel bounds for a surface painted into a CSS box.
    /// Snap both edges at the fragment's paint offset, as in
    /// PaintLayerScrollableArea::PixelSnappedBorderBoxSize.
    pub fn PixelSnappedBorderBoxSize(&self) -> Option<gfx::Size> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { DynamicTo::<LayoutBox>(self.object as *const _).as_ref() }?;
        let mut rect = box_.PhysicalBorderBoxRect();
        rect.offset = box_.FirstFragment().PaintOffset();
        Some(foundation::ToPixelSnappedRect(rect).size())
    }

    /// LayoutEmbeddedContent::UpdateGeometry, cc:433-481. Child layout uses
    /// the pixel-snapped replaced rect, including its absolute subpixel origin.
    /// Transform/scroll mapping stays on the original native LayoutObject.
    pub fn EmbeddedChildFrameSize(&self) -> Option<gfx::Size> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let replaced = unsafe {
            DynamicTo::<crate::internal::layout_replaced::LayoutReplaced>(self.object).as_ref()
        }?;
        let mut rect = replaced.ReplacedContentRect();
        rect.offset += self
            .object
            .LocalToAbsolutePointPhysical(&PhysicalOffset::default(), Default::default());
        Some(foundation::ToPixelSnappedRect(rect).size())
    }
    /// Source: LayoutObject::IsSelectable. This narrow production query keeps
    /// label/radio selection preparation on the resident LayoutObject without
    /// enabling the unfinished general editing geometry surface.
    /// Node::GetLayoutObject's canonical source Node association. The returned
    /// owner is retained, never a copied DOM or geometry representation.
    pub fn NativeNodeOwner(&self) -> Option<dom_node::Node> {
        self.object.DOMNodeHandle()
    }
    pub fn EditingIsSelectable(&self) -> bool {
        self.object.IsSelectable()
    }
}

/// Pointer-preserving cursor over LayoutNG's canonical fragment graph. It
/// carries no projected geometry or owned descendants. Inline cursors point
/// directly into FragmentItems; physical cursors point directly at the
/// PhysicalFragment retained by LayoutResult.
#[derive(Clone, Copy)]
pub enum FragmentCursor<'a> {
    Physical {
        fragment: &'a PhysicalFragment,
        offset: PhysicalOffset,
    },
    Inline {
        item: &'a crate::fragment_item::FragmentItem,
        items: &'a crate::fragment_items::FragmentItems,
        container: &'a PhysicalBoxFragment,
        index: usize,
        offset: PhysicalOffset,
    },
}

/// Paint cursor over the same source links. Dereferencing resolves the owner's
/// FragmentData Paint sidecar (LayoutPaintState::Slot); `Children` always follows
/// PhysicalFragment/FragmentItem pointers and never a copied child vector.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum PaintFragmentOwner {
    Physical(*const PhysicalFragment),
    Inline(*const crate::fragment_items::FragmentItems, usize),
}

impl PaintFragmentOwner {
    /// The live identity of this resident owner, computed from the owner
    /// itself on every query (no publication census or identity map). Never
    /// 0: an owner without a Chromium identity pair (a line box fragment, an
    /// unnumbered or container-owned inline item, the last fragmentainer)
    /// falls back to a key derived from the owner itself. `state`: the
    /// publication the reaching cursor belongs to, if any.
    fn InstanceId(self, state: Option<&LayoutPaintState>) -> u64 {
        match self {
            Self::Physical(fragment) => {
                let fragment = unsafe { &*fragment };
                // A box's FragmentData::UniqueId is read from the entry of its
                // fragment index; establish the entries first
                // (GetOrCreateFragmentData, pre_paint_tree_walk.cc).
                if fragment.IsBox() {
                    if let Some(object) = unsafe { fragment.GetLayoutObject().as_ref() } {
                        match state {
                            Some(state) => state.SynchronizeBoxObjectFragmentData(object),
                            None => {
                                crate::internal::boundary::layout_boundary::SynchronizeBoxFragmentData(
                                    object,
                                );
                            }
                        }
                    }
                }
                crate::fragment_tree::PhysicalFragmentInstanceId(fragment)
            }
            Self::Inline(items, index) => {
                crate::fragment_tree::InlineItemInstanceId(unsafe { &*items }, index)
            }
        }
    }

    /// The opaque address pair a sidecar binding records for this owner.
    fn ResidentOwner(self) -> crate::boundary_types::ResidentFragmentOwner {
        use crate::boundary_types::ResidentFragmentOwner;
        match self {
            Self::Physical(fragment) => ResidentFragmentOwner::Physical(fragment as usize),
            Self::Inline(items, index) => ResidentFragmentOwner::InlineItem { items: items as usize, index },
        }
    }
}

/// Process-unique serials for paint publications and resource epochs. A
/// sidecar lives on the persistent FragmentData, so a binding made through
/// one LayoutResult must compare directly with the publications of the
/// results that replace it.
fn NextPaintSerial() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The FragmentData entry index of a box fragment whose LayoutObject was
/// destroyed while a retained LayoutResult still reaches it. LayoutBox's
/// result list is gone, so derive FragmentDataFromPhysicalFragment's index
/// (BoxFragmentIndex, fragmentation_utils.cc:1443-1447) from the fragment's
/// own break token: the token after fragment `i` has SequenceNumber `i`.
fn DestroyedBoxFragmentIndex(fragment: &PhysicalFragment, list_size: u32) -> u32 {
    let box_fragment =
        unsafe { &*(fragment as *const PhysicalFragment as *const PhysicalBoxFragment) };
    if box_fragment.IsFirstForNode() {
        return 0;
    }
    let token = box_fragment.GetBreakToken();
    let index = if token.is_null() {
        list_size.saturating_sub(1)
    } else {
        unsafe { &*token }.SequenceNumber()
    };
    index.min(list_size.saturating_sub(1))
}

/// How often sidecar lookups asked for an object's FragmentData list to be
/// synchronized with its fragments, and how often that work actually ran.
#[derive(Clone, Copy, Default)]
struct FragmentDataSyncCounts {
    /// Box-object synchronization requests (every sidecar lookup or identity
    /// query of a box fragment, and every FragmentsForLayoutObject).
    box_requests: u64,
    /// Requests that ran SynchronizeBoxFragmentData (first of the object in
    /// the publication).
    box_synchronized: u64,
    /// Of those, the ones that grew or shrank the list.
    box_resized: u64,
    /// LayoutInline requests and the ones that ran
    /// SynchronizeInlineFragmentData.
    inline_requests: u64,
    inline_synchronized: u64,
}

/// Per-result Paint publication state. It holds no per-fragment directory:
/// each fragment occurrence's FragmentPaintData sidecar lives on the
/// FragmentData Chromium keeps that occurrence's paint state on
/// (core/paint/fragment_data.h) — a box fragment's own FragmentData
/// (PhysicalBoxFragment::GetFragmentData()), the LayoutObject's first
/// FragmentData keyed by FragmentItem::FragmentId for an inline item, the
/// fragmentation-context owner's for a fragmentainer — so it survives a
/// replacement LayoutResult exactly as Chromium's FragmentData does, with no
/// seeding. PrePaintTreeWalk brings the FragmentData of each object it
/// reaches up to date (pre_paint_tree_walk.cc, GetOrCreateFragmentData /
/// WalkInternal); likewise the first cursor of a publication to reach an
/// occurrence rebinds and refreshes its sidecar from the owner.
///
/// Lifetime: the state retains its current LayoutResult, and each
/// PaintFragmentLease (or handle) retains the result it was taken from. A
/// lease therefore keeps that result's fragments alive, they keep every
/// LayoutObject they reach (destroyed or not) through their Member edges,
/// and each object keeps its FragmentDataList and sidecars; a destroyed
/// object's sidecars are released by the GC only once no retained result
/// reaches it. The one way a sidecar can lose its FragmentData earlier is
/// FragmentDataList::Shrink of a fragmented box; such sidecars are pinned by
/// every state that reached them (`pinned`).
///
/// A replacement LayoutResult keeps the state (AdoptReplacementResult): as
/// Chromium keeps FragmentData on the LayoutObject while LayoutBox::
/// SetCachedLayoutResult / ReplaceLayoutResult replace only the relaid-out
/// boxes' results (core/layout/layout_box.cc:2523-2561,2620-2661), the
/// publication owner, its
/// document resources and its resource epoch stay in place, and every clean
/// fragment the replacement result reuses keeps both its sidecar and the
/// cursors PrePaint retained into it.
thread_local! {
    /// Serial of the current paint-input refresh on this document thread
    /// (PaintFragmentCursor::AdvancePrePaintInvalidationEpoch).
    static PRE_PAINT_INVALIDATION_EPOCH: Cell<u64> = const { Cell::new(1) };
}

pub(crate) struct LayoutPaintState {
    fragment_paint_allocator: MemoryAllocator,
    /// The LayoutResult this state currently publishes, held for lifetime
    /// only (see the note above). Replaced in place by
    /// AdoptReplacementResult.
    #[allow(dead_code)]
    result: UnsafeCell<foundation::Persistent<()>>,
    /// Sidecars of occurrences without a Chromium FragmentData: line box
    /// fragments, fragments and items without a LayoutObject or a fragment-local
    /// paint slot. Keyed by the owner-derived instance
    /// id, so such a sidecar is retained exactly while LayoutNG reuses the
    /// immutable owner. A superseded state also keeps here the private
    /// sidecars of occurrences it first reaches after its replacement was
    /// published.
    fallback: UnsafeCell<KeyedPaintSidecars>,
    /// Sidecars reached through a non-first FragmentData entry, keyed by the
    /// sidecar's address; lifetime only, never looked up by fragment.
    pinned: UnsafeCell<HashMap<usize, FragmentPaintSidecarRef, std::hash::RandomState, MemoryAllocator>>,
    /// A replacement LayoutResult's state was published after this one. Its
    /// handles stay readable but never rebind a shared sidecar.
    superseded: Cell<bool>,
    /// LayoutInline objects whose FragmentData list this publication already
    /// synchronized with their inline containers.
    synchronized_inlines: UnsafeCell<std::collections::HashSet<usize, std::hash::RandomState, MemoryAllocator>>,
    /// FragmentData list synchronization counts since the last report
    /// (TakeFragmentDataSyncCounts); the next publication traces them.
    fragment_data_sync: Cell<FragmentDataSyncCounts>,
    /// Serial of the current publication (NextPaintSerial).
    publication: Cell<u64>,
    generation: Cell<u64>,
    /// Serial advanced whenever a publication installs document resources
    /// that are incompatible with the ones the sidecars were exported with.
    resource_epoch: Cell<u64>,
    /// The document's paint resources (fonts, images, canvases, device scale,
    /// layout zoom, base background, viewport) for this result. Chromium
    /// reads these from the Document / LocalFrame / LocalFrameView / Settings
    /// that own the painted LayoutObjects, never from a per-fragment copy, so
    /// every fragment of the result shares this one value.
    document_resources: UnsafeCell<Option<Arc<crate::fragment_tree::PaintResources>>>,
}

impl LayoutPaintState {
    pub(crate) fn New(
        result: &LayoutResult,
        fragment_paint_allocator: MemoryAllocator,
    ) -> Arc<Self> {
        Arc::new(Self {
            result: UnsafeCell::new(foundation::Persistent::from_ptr(
                result as *const LayoutResult as *mut LayoutResult as *mut (),
            )),
            fallback: UnsafeCell::new(KeyedPaintSidecars::with_hasher_in(
                Default::default(),
                fragment_paint_allocator.clone(),
            )),
            pinned: UnsafeCell::new(HashMap::new_in(fragment_paint_allocator.clone())),
            superseded: Cell::new(false),
            synchronized_inlines: UnsafeCell::new(std::collections::HashSet::new_in(
                fragment_paint_allocator.clone(),
            )),
            fragment_paint_allocator,
            fragment_data_sync: Cell::new(FragmentDataSyncCounts::default()),
            publication: Cell::new(0),
            generation: Cell::new(1),
            resource_epoch: Cell::new(NextPaintSerial()),
            document_resources: UnsafeCell::new(None),
        })
    }

    /// The document paint resources this result's fragments paint with.
    pub(crate) fn DocumentResources(
        &self,
    ) -> Option<&Arc<crate::fragment_tree::PaintResources>> {
        unsafe { &*self.document_resources.get() }.as_ref()
    }

    /// Install the document's current paint resources. Returns whether the
    /// value differs from the previously installed one; a pointer-equal or
    /// value-equal catalog keeps its identity, as ImageResourceContent and
    /// Font keep theirs.
    pub(crate) fn SetDocumentResources(
        &self,
        resources: Arc<crate::fragment_tree::PaintResources>,
    ) -> bool {
        let slot = unsafe { &mut *self.document_resources.get() };
        let changed = slot.as_ref().is_none_or(|previous| {
            !Arc::ptr_eq(previous, &resources) && previous.as_ref() != resources.as_ref()
        });
        if changed {
            *slot = Some(resources);
        }
        changed
    }

    /// Continue the document-level facts of the state a replacement
    /// LayoutResult supersedes. FragmentData sidecars need nothing: they stay
    /// on their LayoutObjects across relayout, as Chromium's FragmentData /
    /// ObjectPaintProperties do. Only the owner-keyed fallback sidecars the
    /// previous publication bound are shared, since LayoutNG may reuse those
    /// immutable owners; the sidecars were last exported with the previous
    /// document resources, which the publication compares against before
    /// installing its own.
    pub(crate) fn InheritFrom(&self, previous: &Self) {
        let last = previous.publication.get();
        let fallback = unsafe { &*previous.fallback.get() };
        let mut inherited = KeyedPaintSidecars::with_hasher_in(
            Default::default(),
            self.fragment_paint_allocator.clone(),
        );
        inherited.extend(
            fallback.iter()
                .filter(|(_, sidecar)| sidecar.Binding().publication == last)
                .map(|(instance, sidecar)| (*instance, std::rc::Rc::clone(sidecar))),
        );
        *unsafe { &mut *self.fallback.get() } = inherited;
        self.resource_epoch.set(previous.resource_epoch.get());
        *unsafe { &mut *self.document_resources.get() } = previous.DocumentResources().cloned();
    }

    /// Keep this state as the publication owner of the replacement
    /// LayoutResult `result`. Returns false when it cannot stand for it, and
    /// the caller publishes a new state that supersedes this one.
    ///
    /// Chromium replaces only the relaid-out boxes' LayoutResults
    /// (LayoutBox::SetCachedLayoutResult / ReplaceLayoutResult,
    /// core/layout/layout_box.cc:2523-2561,2620-2661) and keeps every FragmentData on its
    /// LayoutObject (core/paint/fragment_data.h), so PrePaintTreeWalk visits
    /// only dirty objects afterwards (pre_paint_tree_walk.cc:418-437). The
    /// FragmentData sidecars already live on the LayoutObjects; keeping the
    /// state keeps the remaining publication owner in place as well, and with
    /// it the cursors PrePaint retained into clean fragments the replacement
    /// result reuses. Each lease retains the result it was taken from, so the
    /// fragments of this state's previous result stay alive for as long as a
    /// consumer still holds a lease of it.
    ///
    /// The state's own fallback and pinned sidecars are keyed by, or pinned
    /// for, occurrences of the previous result; a retained reference may
    /// name one of them, and the state could neither prune them without a
    /// walk nor keep them without growing per relayout. Only a state with
    /// neither is kept. A terminal fragmentainer's own slot lives with the
    /// physical fragment, retained by the lease of the result that reached it.
    pub(crate) fn AdoptReplacementResult(&self, result: &LayoutResult) -> bool {
        if self.superseded.get()
            || !unsafe { &*self.fallback.get() }.is_empty()
            || !unsafe { &*self.pinned.get() }.is_empty()
        {
            return false;
        }
        *unsafe { &mut *self.result.get() } = foundation::Persistent::from_ptr(
            result as *const LayoutResult as *mut LayoutResult as *mut (),
        );
        true
    }

    /// The owner-keyed fallback and pinned sidecar counts (trace only).
    pub(crate) fn PrivateSidecarCounts(&self) -> (usize, usize) {
        (
            unsafe { &*self.fallback.get() }.len(),
            unsafe { &*self.pinned.get() }.len(),
        )
    }

    /// Visit the sidecars of `object`'s fragment occurrences that the current
    /// publication bound: each FragmentData entry's own sidecar and the first
    /// entry's keyed occurrence sidecars, i.e. the FragmentData Chromium's
    /// LayoutObject::SetStyle / StyleDidChange reach from the object itself
    /// (core/layout/layout_object.cc:2970-3120) without walking the tree.
    /// Returns false for a superseded state, whose handles may read private
    /// fallback sidecars that only a cursor walk reaches.
    pub(crate) fn VisitBoundObjectPaintData(
        &self,
        object: &LayoutObject,
        visit: &mut dyn FnMut(&mut FragmentPaintData),
    ) -> bool {
        let publication = self.publication.get();
        self.VisitObjectPaintSidecars(object, &mut |sidecar| {
            if sidecar.Binding().publication == publication {
                unsafe { FragmentPaintAccess(sidecar).Edit(&mut *visit) };
            }
        })
    }

    /// Visit every sidecar on `object`'s FragmentData (each entry's own
    /// sidecar and the first entry's keyed occurrence sidecars) whichever
    /// publication of this state last bound it. A publication rebinds a
    /// sidecar only when a cursor reaches it, so an object no walk visited
    /// since a Layout publication keeps the binding of an earlier one while
    /// a retained PrePaint node still reads it; Chromium's FragmentData has
    /// no such binding and always reads its LayoutObject's current style.
    /// Returns false for a superseded state.
    pub(crate) fn VisitObjectPaintData(
        &self,
        object: &LayoutObject,
        visit: &mut dyn FnMut(&mut FragmentPaintData),
    ) -> bool {
        self.VisitObjectPaintSidecars(object, &mut |sidecar| {
            unsafe { FragmentPaintAccess(sidecar).Edit(&mut *visit) }
        })
    }

    fn VisitObjectPaintSidecars(
        &self,
        object: &LayoutObject,
        visit_sidecar: &mut dyn FnMut(&FragmentPaintSidecar),
    ) -> bool {
        if self.superseded.get() {
            return false;
        }
        object.PaintSidecarFragments().VisitPaintSidecars(visit_sidecar);
        true
    }

    /// A replacement LayoutResult's state now owns the sidecar bindings.
    pub(crate) fn Supersede(&self) {
        self.superseded.set(true);
    }

    pub(crate) fn BeginPublication(&self) {
        unsafe { &mut *self.synchronized_inlines.get() }.clear();
        self.publication.set(NextPaintSerial());
    }

    /// Install this publication's document resources. `compatible`: whether
    /// the sidecars bound with the previously installed resources stay valid
    /// under these.
    pub(crate) fn InstallPublication(
        &self,
        resources: Arc<crate::fragment_tree::PaintResources>,
        compatible: bool,
    ) {
        if !compatible {
            self.resource_epoch.set(NextPaintSerial());
        }
        self.SetDocumentResources(resources);
    }

    pub(crate) fn FinishPublication(&self, topology_retained: bool) {
        if !topology_retained {
            self.generation.set(
                self.generation
                    .get()
                    .checked_add(1)
                    .expect("paint fragment generation exhausted"),
            );
        }
    }

    /// This state's owner-keyed fallback sidecar `instance`.
    fn FallbackSidecar(&self, instance: u64) -> *const FragmentPaintSidecar {
        let sidecar = unsafe { &mut *self.fallback.get() }
            .entry(instance)
            .or_insert_with(|| FragmentPaintSidecar::NewIn(&self.fragment_paint_allocator));
        std::rc::Rc::as_ptr(sidecar)
    }

    /// Keep a sidecar reached through a FragmentData that
    /// FragmentDataList::Shrink may drop alive for this state's leases.
    fn Pin(&self, sidecar: &FragmentPaintSidecarRef) -> *const FragmentPaintSidecar {
        let pointer = std::rc::Rc::as_ptr(sidecar);
        unsafe { &mut *self.pinned.get() }
            .entry(pointer as usize)
            .or_insert_with(|| std::rc::Rc::clone(sidecar));
        pointer
    }

    /// The sidecar `owner`'s occurrence owns on its FragmentData:
    /// a box fragment's own entry (FragmentDataFromPhysicalFragment), the
    /// first entry of a non-box fragment's object, the object's keyed table
    /// for an inline item (DisplayItemClient, FragmentId) or a fragmentainer
    /// (owner, break-token sequence), else this state's fallback.
    fn ResolveSidecar(&self, owner: PaintFragmentOwner) -> *const FragmentPaintSidecar {
        match owner {
            PaintFragmentOwner::Physical(fragment) => {
                let fragment = unsafe { &*fragment };
                if fragment.IsFragmentainerBox() {
                    let box_fragment = unsafe {
                        &*(fragment as *const PhysicalFragment as *const PhysicalBoxFragment)
                    };
                    let instance =
                        crate::fragment_tree::FragmentainerInstanceId(box_fragment);
                    // A fragmentainer is not a CSS box: GetLayoutObject()
                    // hides the fragmentation-context owner it was laid out
                    // for, which owns its (owner, sequence) identity.
                    let context = fragment.layout_object_ptr();
                    if !context.is_null() && !box_fragment.GetBreakToken().is_null() {
                        return unsafe { &*context }.PaintSidecarFragments()
                            .PaintSidecar(instance, &self.fragment_paint_allocator);
                    }
                    // A lease keeps its own result and therefore this
                    // fragment alive across AdoptReplacementResult. Never
                    // put its address in the long-lived object's key table.
                    if let Some(sidecar) =
                        box_fragment.FragmentainerPaintSidecar(&self.fragment_paint_allocator)
                    {
                        return std::rc::Rc::as_ptr(sidecar);
                    }
                    return self.FallbackSidecar(instance);
                }
                let object = fragment.GetLayoutObject();
                if object.is_null() || fragment.IsLineBox() {
                    return self.FallbackSidecar(
                        crate::fragment_tree::PhysicalFragmentInstanceId(fragment),
                    );
                }
                let object = unsafe { &*object };
                // Grow or shrink the list before borrowing any of its entries.
                if fragment.IsBox() && !object.WasDestroyedForTreeUpdate() {
                    self.SynchronizeBoxObjectFragmentData(object);
                }
                let list = object.PaintSidecarFragments();
                let entry = if !fragment.IsBox() {
                    list.front()
                } else if object.WasDestroyedForTreeUpdate() {
                    list.at(DestroyedBoxFragmentIndex(fragment, list.size()))
                } else {
                    unsafe { fragment.GetFragmentData().as_ref() }.unwrap_or(list.front())
                };
                if std::ptr::eq(entry, list.front()) {
                    list.PaintSidecar(0, &self.fragment_paint_allocator)
                } else {
                    self.Pin(entry.OwnPaintSidecar(&self.fragment_paint_allocator))
                }
            }
            PaintFragmentOwner::Inline(items, index) => {
                let items = unsafe { &*items };
                let instance = crate::fragment_tree::InlineItemInstanceId(items, index);
                match items
                    .Items()
                    .get(index)
                    .and_then(|item| unsafe { item.GetLayoutObject().as_ref() })
                {
                    Some(object) => object.PaintSidecarFragments()
                        .PaintSidecar(instance, &self.fragment_paint_allocator),
                    None => self.FallbackSidecar(instance),
                }
            }
        }
    }

    /// The current publication's sidecar value of `owner`, rebinding and
    /// refreshing it on the publication's first access. `display_item_fragment`
    /// is the display-item fragment scope the reaching walk carries for a
    /// physical owner, when known.
    fn Slot(
        &self,
        owner: PaintFragmentOwner,
        display_item_fragment: Option<u32>,
    ) -> *mut FragmentPaintData {
        unsafe { &*self.SlotSidecar(owner, display_item_fragment) }.Data()
    }

    /// The current publication's sidecar of `owner` (see `Slot`): the
    /// FragmentData-owned occurrence state whose FragmentPaintData and
    /// PrePaint slot a cursor reaches.
    fn SlotSidecar(
        &self,
        owner: PaintFragmentOwner,
        display_item_fragment: Option<u32>,
    ) -> *const FragmentPaintSidecar {
        let sidecar = unsafe { &*self.ResolveSidecar(owner) };
        let binding = sidecar.Binding();
        let publication = self.publication.get();
        let key = owner.ResidentOwner();
        if binding.publication == publication && sidecar.ResidentOwner() == key {
            Self::Current(sidecar, owner, binding, display_item_fragment);
            return sidecar;
        }
        // A replacement result's publication (a newer serial) rebound this
        // FragmentData's sidecar: as with Chromium's single FragmentData, an
        // older handle reads the same, current value and never rebinds it.
        if binding.publication > publication
            || (self.superseded.get() && binding.publication == publication)
        {
            return sidecar;
        }
        if self.superseded.get() {
            // Reached through this superseded handle only now: refresh a
            // private sidecar from the old owner so the shared one keeps
            // the replacement's binding.
            let private = unsafe { &*self.FallbackSidecar(owner.InstanceId(Some(self))) };
            let binding = private.Binding();
            if binding.publication == publication && private.ResidentOwner() == key {
                Self::Current(private, owner, binding, display_item_fragment);
                return private;
            }
            self.Bind(owner, private, display_item_fragment);
            return private;
        }
        self.Bind(owner, sidecar, display_item_fragment);
        sidecar
    }

    /// A sidecar this publication already bound to `owner`. A first binding
    /// through a call-scoped cursor (no walk context) left the inherited
    /// display-item fragment scope unresolved; resolve it now.
    fn Current(
        sidecar: &FragmentPaintSidecar,
        owner: PaintFragmentOwner,
        mut binding: FragmentPaintBinding,
        display_item_fragment: Option<u32>,
    ) -> *mut FragmentPaintData {
        let data = sidecar.Data();
        if !binding.scope_known && display_item_fragment.is_some() {
            binding.scope_known = true;
            sidecar.SetBinding(binding);
            if let PaintFragmentOwner::Physical(fragment) = owner {
                if let Some(value) =
                    PhysicalDisplayItemFragment(unsafe { &*fragment }, display_item_fragment)
                {
                    let data = unsafe { &mut *data };
                    if data.paint.display_item_fragment != value {
                        data.paint.display_item_fragment = value;
                    }
                }
            }
        }
        data
    }

    /// Bind `sidecar` to `owner` for this publication and refresh it from the
    /// owner: the same FragmentData / (client, FragmentId) occurrence keeps
    /// the sidecar it last published, whichever immutable fragment of a
    /// replacement LayoutResult now carries it.
    fn Bind(
        &self,
        owner: PaintFragmentOwner,
        sidecar: &FragmentPaintSidecar,
        display_item_fragment: Option<u32>,
    ) -> *mut FragmentPaintData {
        // GetOrCreateFragmentData (pre_paint_tree_walk.cc): a LayoutInline's
        // FragmentData list matches its inline containers before the sidecar
        // is refreshed.
        if let PaintFragmentOwner::Inline(items, index) = owner {
            if let Some(object) = unsafe { &*items }
                .Items()
                .get(index)
                .and_then(|item| unsafe { item.GetLayoutObject().as_ref() })
            {
                self.SynchronizeInlineObjectFragmentData(object);
            }
        }
        let previous = sidecar.Binding();
        let epoch = self.resource_epoch.get();
        let key = owner.ResidentOwner();
        let retained = previous.publication != 0 && previous.resource_epoch == epoch;
        let same_owner = sidecar.ResidentOwner() == key;
        sidecar.SetBinding(FragmentPaintBinding {
            publication: self.publication.get(),
            resource_epoch: epoch,
            scope_known: match owner {
                PaintFragmentOwner::Physical(_) => display_item_fragment.is_some(),
                PaintFragmentOwner::Inline(..) => true,
            },
        });
        let pointer = sidecar.Data();
        let output = unsafe { &mut *pointer };
        output.resident_owner = key;
        match owner {
            PaintFragmentOwner::Physical(fragment) => {
                let fragment = unsafe { &*fragment };
                crate::internal::boundary::layout_boundary::InitializePhysicalFragmentPaintData(
                    &self.fragment_paint_allocator,
                    fragment,
                    output,
                    retained,
                    same_owner,
                    PhysicalDisplayItemFragment(fragment, display_item_fragment),
                );
            }
            PaintFragmentOwner::Inline(items, index) => {
                crate::internal::boundary::layout_boundary::InitializeInlineItemPaintData(
                    &self.fragment_paint_allocator,
                    unsafe { &*items },
                    index,
                    output,
                    retained,
                    same_owner,
                );
            }
        }
        pointer
    }

    /// SynchronizeInlineFragmentData once per LayoutInline and publication.
    fn SynchronizeInlineObjectFragmentData(&self, object: &LayoutObject) {
        if !object.IsLayoutInline() {
            return;
        }
        let mut counts = self.fragment_data_sync.get();
        counts.inline_requests += 1;
        if unsafe { &mut *self.synchronized_inlines.get() }
            .insert(object as *const LayoutObject as usize)
        {
            counts.inline_synchronized += 1;
            crate::internal::boundary::layout_boundary::SynchronizeInlineFragmentData(object);
        }
        self.fragment_data_sync.set(counts);
    }

    /// SynchronizeBoxFragmentData once per LayoutObject and publication.
    ///
    /// Chromium sizes a LayoutObject's FragmentData list to its physical
    /// fragments once per object per PrePaintTreeWalk, in
    /// PrePaintTreeWalk::GetOrCreateFragmentData
    /// (core/paint/pre_paint_tree_walk.cc), and every later reader of that
    /// lifecycle (FragmentDataIterator, PhysicalBoxFragment::GetFragmentData)
    /// reads the list without re-checking it. The paint sidecar lookups of a
    /// publication are Rechrom's equivalent of that walk, but they reach the
    /// same object many times (every PaintData/Deref of each of its
    /// fragments), so the object's first FragmentData records the publication
    /// that synchronized it and later requests of that publication return at
    /// once. The physical fragment count and the list only change through
    /// layout, which starts a new publication (a new serial) before PrePaint
    /// reads them, and through these synchronizations, so the skipped checks
    /// would have found the list already matching.
    fn SynchronizeBoxObjectFragmentData(&self, object: &LayoutObject) {
        let publication = self.publication.get();
        let mut counts = self.fragment_data_sync.get();
        counts.box_requests += 1;
        if publication != 0
            && object.PaintSidecarFragments().FragmentListSyncPublication() == publication
        {
            self.fragment_data_sync.set(counts);
            return;
        }
        counts.box_synchronized += 1;
        if crate::internal::boundary::layout_boundary::SynchronizeBoxFragmentData(object) {
            counts.box_resized += 1;
        }
        // The first entry is never removed by FragmentDataList::Shrink.
        object
            .PaintSidecarFragments()
            .SetFragmentListSyncPublication(publication);
        self.fragment_data_sync.set(counts);
    }

    /// The FragmentData synchronization counts since the previous call:
    /// (box requests, box synchronizations, box resizes, inline requests,
    /// inline synchronizations).
    pub(crate) fn TakeFragmentDataSyncCounts(&self) -> (u64, u64, u64, u64, u64) {
        let counts = self.fragment_data_sync.replace(FragmentDataSyncCounts::default());
        (
            counts.box_requests,
            counts.box_synchronized,
            counts.box_resized,
            counts.inline_requests,
            counts.inline_synchronized,
        )
    }

    fn Generation(&self) -> u64 {
        self.generation.get()
    }
}

/// The display-item fragment a physical fragment paints under: its own scope
/// (a fragmentainer's break-token sequence, box_fragment_painter.cc:398-403,
/// 1211-1212; a layered box's fragment index in its LayoutBox,
/// paint_layer_painter.cc:776-778), else the scope `inherited` from the walk
/// that reached it.
fn PhysicalDisplayItemFragment(
    fragment: &PhysicalFragment,
    inherited: Option<u32>,
) -> Option<u32> {
    if !fragment.IsBox() {
        return inherited;
    }
    let box_fragment =
        unsafe { &*(fragment as *const PhysicalFragment as *const PhysicalBoxFragment) };
    if box_fragment.IsFragmentainerBox() {
        let token = box_fragment.GetBreakToken();
        return Some(if token.is_null() {
            0
        } else {
            unsafe { &*token }.SequenceNumber() + 1
        });
    }
    let Some(object) = (unsafe { box_fragment.GetLayoutObject().as_ref() }) else {
        return inherited;
    };
    if !object.HasLayer() {
        return inherited;
    }
    let mut fragments = crate::fragment_data_iterator::AccompaniedFragmentIterator::new(object);
    let mut index = 0;
    while let Some(physical) = fragments.GetPhysicalBoxFragment() {
        if std::ptr::eq(physical, box_fragment) {
            return Some(index);
        }
        index += 1;
        fragments.Advance();
    }
    inherited
}

/// Opaque, publication-scoped identity of a physical or inline occurrence.
/// The borrowed slot provides O(1) addressing without a parallel index.
/// No public constructor, pointer conversion, layout object or lease.
#[derive(Clone, Copy)]
pub struct FragmentId<'a> {
    publication: u64,
    owner: PaintFragmentOwner,
    slot: &'a FragmentPaintSidecar,
}

impl PartialEq for FragmentId<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.publication == other.publication && self.owner == other.owner
    }
}
impl Eq for FragmentId<'_> {}
impl std::hash::Hash for FragmentId<'_> {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        std::hash::Hash::hash(&self.publication, hasher);
        std::hash::Hash::hash(&self.owner, hasher);
    }
}

/// One checked read. Only scalar accessors cross the boundary. The slot
/// has already been resolved, so further fields need no tree or hash lookup.
#[derive(Clone, Copy)]
pub struct FragmentFacts<'a>(&'a FragmentPaintSidecar);

impl FragmentFacts<'_> {
    #[inline]
    fn data(&self) -> &FragmentPaintData {
        unsafe { &*self.0.Data() }
    }

    #[inline]
    pub fn NodeId(self) -> u64 { self.data().ViewNodeId() }

    #[inline]
    pub fn Kind(self) -> crate::fragment_tree::FragmentKind { self.data().ViewKind() }

    #[inline]
    pub fn LogicalTreeOrder(self) -> u64 { self.data().paint.LogicalTreeOrder() }

    #[inline]
    pub fn Size(self) -> foundation::LayoutSize { self.data().ViewSize() }

    #[inline]
    pub fn Identity(self) -> (u64, u64, u64, u32) { self.data().PaintIdentity() }

    #[inline]
    pub fn IsSVGHiddenContainer(self) -> bool { self.data().paint.IsSVGHiddenContainer() }
}

/// Resolve the type-erased publication once per tree borrow, outside the loop.
pub struct FragmentQueries<'a>(&'a LayoutPaintState);

impl<'a> FragmentQueries<'a> {
    pub fn new(input: &crate::layout_engine::LayoutPaintOutput<'a>) -> Option<Self> {
        input.Handle().PaintState::<LayoutPaintState>().map(Self)
    }

    #[inline]
    pub fn Query<'q>(&'q self, id: FragmentId<'q>) -> Option<FragmentFacts<'q>> {
        self.0.CheckFragment(id).map(FragmentFacts)
    }
}

impl LayoutPaintState {
    /// Reject stale publications (even when a sidecar was reused), foreign
    /// documents and slots rebound to a different physical or inline owner.
    #[inline]
    fn CheckFragment<'a>(&self, id: FragmentId<'a>) -> Option<&'a FragmentPaintSidecar> {
        if self.superseded.get()
            || self.publication.get() != id.publication
            || id.slot.Binding().publication != id.publication
            || id.slot.ResidentOwner() != id.owner.ResidentOwner()
        {
            return None;
        }
        Some(id.slot)
    }

    #[inline]
    unsafe fn WriteFragmentPaintData<T>(
        &self,
        id: FragmentId<'_>,
        edit: impl FnOnce(&mut FragmentPaintData) -> T,
    ) -> Option<T> {
        let slot = self.CheckFragment(id)?;
        Some(unsafe { FragmentPaintAccess(slot).Edit(edit) })
    }
}

impl crate::layout_engine::LayoutPaintOutput<'_> {
    /// Apply an edit to a previously identified occurrence without walking.
    ///
    /// # Safety
    /// The caller must be the single writer with no active payload aliases.
    pub unsafe fn WriteFragmentPaintData<T>(
        &self,
        id: FragmentId<'_>,
        edit: impl FnOnce(&mut FragmentPaintData) -> T,
    ) -> Option<T> {
        let state = self.Handle().PaintState::<LayoutPaintState>()?;
        unsafe { state.WriteFragmentPaintData(id, edit) }
    }
}

/// A resolved FragmentData occurrence (pre_paint_tree_walk.cc:418-436).
/// Reuse the slot during a visit without exporting a mutable pointer.
#[derive(Clone, Copy)]
pub struct FragmentPaintAccess<'a>(&'a FragmentPaintSidecar);

impl<'a> FragmentPaintAccess<'a> {
    pub fn PaintData(self) -> &'a FragmentPaintData {
        unsafe { &*self.0.Data() }
    }

    pub fn PrePaintSlot(self) -> &'a PrePaintSlot {
        self.0.PrePaint()
    }

    /// # Safety
    /// The caller is the document sequence's sole writer. No other reference
    /// to this occurrence's payload may be used during the edit.
    #[inline]
    unsafe fn Edit<T>(self, edit: impl FnOnce(&mut FragmentPaintData) -> T) -> T {
        edit(unsafe { &mut *self.0.Data() })
    }

    #[inline]
    pub fn Id(self, cursor: PaintFragmentCursor<'a>) -> FragmentId<'a> {
        FragmentId {
            publication: cursor.state.expect("committed fragment").publication.get(),
            owner: cursor.source.PaintOwner(),
            slot: self.0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct PaintFragmentCursor<'a> {
    source: FragmentCursor<'a>,
    state: Option<&'a LayoutPaintState>,
    /// The display-item fragment scope inherited from the walk that reached
    /// this cursor (ScopedDisplayItemFragment of the nearest enclosing
    /// fragmentainer, layered box or atomic inline); None for a call-scoped
    /// cursor rebound without a walk.
    display_item_fragment: Option<u32>,
}

/// Opaque borrowed identity of the live LayoutObject behind a Paint client.
/// Only Layout may project it back to its native layer; no object storage or
/// geometry crosses this identity port.
#[derive(Clone, Copy)]
pub struct PaintLayoutObjectIdentity<'a> {
    pub(crate) object: &'a LayoutObject,
}

impl PaintLayoutObjectIdentity<'_> {
    pub fn PtrEq(self, other: PaintLayoutObjectIdentity<'_>) -> bool {
        std::ptr::eq(self.object, other.object)
    }
}

/// Native Layout geometry facts consumed by source PaintLayerClipper.
/// Only the two queried rectangles cross this boundary; Layout keeps ownership.
pub struct PaintLayerClipGeometry {
    pub has_non_visible_overflow: bool,
    pub clips_overflow: bool,
    pub has_border_radius: bool,
    pub local_visual_rect: Option<PhysicalRect>,
    pub overflow_clip_rect: Option<PhysicalRect>,
}
impl<'a> PaintLayoutObjectIdentity<'a> {
    pub fn PaintTimingIdentity(self) -> u64 {
        self.object.PaintTimingIdentity()
    }

    /// Narrow identity projection for call-scoped clip geometry queries. The
    /// caller already borrows this live native object from the retained owner.
    pub fn ForClipPathGeometry(object: &'a LayoutObject) -> Self {
        object.CheckIsNotDestroyed();
        Self { object }
    }

    pub fn LayerClipGeometry(
        self,
        behavior: foundation::OverlayScrollbarClipBehavior,
        include_rects: bool,
    ) -> PaintLayerClipGeometry {
        let object = self.object;
        let box_ptr = foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object);
        let box_ = unsafe { box_ptr.as_ref() };
        let non_visible = box_.is_some_and(|box_| box_.ShouldClipOverflowAlongEitherAxis());
        let radius = object.StyleRef().HasBorderRadius();
        let visual = if !include_rects || !non_visible {
            None
        } else if object.IsGlobalRootScroller() {
            Some(
                unsafe { object.View().as_ref() }
                    .expect("global root scroller has view")
                    .ViewRect(),
            )
        } else {
            box_.map(|box_| box_.VisualOverflowRect())
        };
        PaintLayerClipGeometry {
            has_non_visible_overflow: non_visible,
            clips_overflow: non_visible || (object.IsLayoutEmbeddedContent() && radius),
            has_border_radius: radius,
            local_visual_rect: visual,
            overflow_clip_rect: if include_rects
                && (non_visible || (object.IsLayoutEmbeddedContent() && radius))
            {
                box_.map(|box_| box_.OverflowClipRectWithBehavior(behavior))
            } else {
                None
            },
        }
    }

    /// Source: ClipPathClipper::BorderBoxRect, clip_path_clipper.cc:84-111.
    pub fn ClipPathBorderBox(self) -> PhysicalRect {
        assert!(
            !self.object.IsSVGChild(),
            "SVG uses SVGResources reference geometry"
        );
        if let Some(box_) = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(self.object).as_ref()
        } {
            return if box_.PhysicalFragmentCount() == 0 {
                PhysicalRect::default()
            } else {
                box_.PhysicalBorderBoxRect()
            };
        }
        let inline = unsafe { foundation::DynamicTo::<LayoutInline>(self.object).as_ref() }
            .expect("non-SVG clip box owner");
        if inline.IsInLayoutNGInlineFormattingContext() {
            let mut cursor = crate::inline_cursor::InlineCursor::default();
            cursor.MoveToLayoutObject(self.object);
            if !cursor.IsNull() {
                return cursor.Current().RectInContainerFragment();
            }
        }
        PhysicalRect::default()
    }
    pub fn ClipPathReferenceBox(
        self,
        geometry: layout_style::style::computed_style_constants::GeometryBox,
    ) -> PhysicalRect {
        let mut rect = self.ClipPathBorderBox();
        rect.Expand(&self.ReferenceBoxBorderBoxOutsets(geometry));
        rect
    }

    /// Source: GeometryBoxUtils::ReferenceBoxBorderBoxOutsets,
    /// core/paint/geometry_box_utils.cc:13-50.
    pub fn ReferenceBoxBorderBoxOutsets(
        self,
        geometry: layout_style::style::computed_style_constants::GeometryBox,
    ) -> layout_geometry::geometry::box_strut::PhysicalBoxStrut {
        use layout_style::style::computed_style_constants::GeometryBox;
        let object = self.object;
        assert!(
            !object.IsSVGChild(),
            "SVG effects use their native reference boxes"
        );
        let model = unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(object).as_ref() }
            .expect("geometry box owner");
        let border = model.BorderOutsets();
        match geometry {
            GeometryBox::kBorderBox | GeometryBox::kStrokeBox | GeometryBox::kViewBox => {
                layout_geometry::geometry::box_strut::PhysicalBoxStrut::default()
            }
            GeometryBox::kPaddingBox => {
                layout_geometry::geometry::box_strut::PhysicalBoxStrut::new(
                    -border.top,
                    -border.right,
                    -border.bottom,
                    -border.left,
                )
            }
            GeometryBox::kContentBox | GeometryBox::kFillBox => {
                let padding = model.PaddingOutsets();
                layout_geometry::geometry::box_strut::PhysicalBoxStrut::new(
                    -border.top - padding.top,
                    -border.right - padding.right,
                    -border.bottom - padding.bottom,
                    -border.left - padding.left,
                )
            }
            GeometryBox::kMarginBox => {
                if object.IsBox() {
                    unsafe {
                        &*foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object)
                    }
                    .MarginOutsets()
                } else {
                    unsafe { &*foundation::DynamicTo::<LayoutInline>(object) }.MarginOutsets()
                }
            }
            GeometryBox::kHalfBorderBox => {
                layout_geometry::geometry::box_strut::PhysicalBoxStrut::new(
                    -border.top / 2,
                    -border.right / 2,
                    -border.bottom / 2,
                    -border.left / 2,
                )
            }
        }
    }
    /// core/paint/border_shape_utils.cc:13-51. Both reference boxes come
    /// from the same live LayoutBoxModelObject as the clip and hit test.
    pub fn BorderShapeReferenceRects(
        self,
        rect: PhysicalRect,
        style: &layout_style::style::computed_style::ComputedStyle,
    ) -> (PhysicalRect, PhysicalRect) {
        let object = self.object;
        if !style.HasBorderShape() || !object.IsBoxModelObject() || object.IsSVGChild() {
            return (rect, rect);
        }
        let shape = unsafe { style.BorderShape().Get().as_ref() }.expect("source border-shape");
        let reference = |geometry| {
            let mut result = rect;
            result.Expand(&self.ReferenceBoxBorderBoxOutsets(geometry));
            result
        };
        let outer = reference(shape.OuterBox());
        let inner = if shape.OuterBox() == shape.InnerBox() {
            outer
        } else {
            reference(shape.InnerBox())
        };
        (outer, inner)
    }
    pub fn BorderShapeOuterReferenceRect(
        self,
        rect: PhysicalRect,
        style: &layout_style::style::computed_style::ComputedStyle,
    ) -> PhysicalRect {
        self.BorderShapeReferenceRects(rect, style).0
    }

    /// Source: paint_layer_clipper.cc:69-90. The caller supplies the feature
    /// gate; the native layer owner determines the exact active ancestor.
    pub fn ActiveUnboundedAncestor(self) -> Option<Self> {
        if !self.object.IsInclusiveDescendantOfUnboundedElement() {
            return None;
        }
        let mut layer = unsafe { self.object.EnclosingLayer().as_ref() };
        while let Some(current) = layer {
            let object = current.GetLayoutObject();
            if object.StyleRef().IsUnboundedElementActive() {
                return Some(Self { object });
            }
            layer = unsafe { current.Parent().as_ref() };
        }
        unreachable!("unbounded descendant has an active native ancestor")
    }
}

/// Source FragmentDataIterator/AccompaniedFragmentIterator projection. Inline
/// boxes in one container share one FragmentData entry, so only its first
/// exact native item is returned, matching PaintLayer::CollectFragments.
pub struct PaintObjectFragmentCursors<'a> {
    root: PaintFragmentCursor<'a>,
    object: &'a LayoutObject,
    fragments: Option<crate::fragment_data_iterator::AccompaniedFragmentIterator<'a>>,
    previous_data: Option<usize>,
}
impl<'a> Iterator for PaintObjectFragmentCursors<'a> {
    type Item = PaintFragmentCursor<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        let fragments = self.fragments.as_mut()?;
        while !fragments.IsDone() {
            let data = fragments.GetFragmentData()? as *const _ as usize;
            let cursor = if let Some(fragment) = fragments.GetPhysicalBoxFragment() {
                // The retained result lease, not the temporary iterator, owns
                // this source fragment and its LayoutObject association.
                let fragment = unsafe { &*(fragment as *const PhysicalBoxFragment) };
                Some(self.root.ForPhysicalFragment(fragment))
            } else {
                fragments
                    .Cursor()
                    .and_then(|cursor| self.root.ForNativeInlineCursor(cursor))
            };
            fragments.Advance();
            if self.previous_data == Some(data) {
                continue;
            }
            let Some(cursor) = cursor else {
                continue;
            };
            if cursor.Cursor().GetLayoutObject() != self.object as *const _ {
                continue;
            }
            if cursor.PaintDataOption().is_none() {
                continue;
            }
            self.previous_data = Some(data);
            return Some(cursor);
        }
        None
    }
}

pub(crate) fn RootForHandle(handle: &LayoutResultHandle) -> &PhysicalFragment {
    let result = unsafe { handle.LayoutResult::<LayoutResult>() };
    assert!(
        !result.is_null(),
        "empty fragment handle has no source result"
    );
    unsafe { &*result }.GetPhysicalFragment()
}

impl<'a> PaintFragmentCursor<'a> {
    /// Source: LocalFrameView::UpdateLifecyclePhasesInternal(), immediately
    /// before PrePaintTreeWalk. Layout publication can be followed by layer
    /// tree mutations (for example, document-image or editing updates), so
    /// descendant-dependent PaintLayer flags must be made current at the
    /// consumer boundary rather than only when the LayoutResult is published.
    pub fn UpdateRootLayerDescendantDependentFlags(self) {
        let Some(object) = (unsafe { self.source.GetLayoutObject().as_ref() }) else {
            return;
        };
        let enclosing = object.EnclosingLayer();
        if enclosing.is_null() {
            return;
        }
        let root = unsafe { &*enclosing }.Root();
        if !root.is_null() {
            unsafe { &mut *root }.UpdateDescendantDependentFlags();
        }
    }

    /// Source: LocalFrameView::ExecuteAllPendingUpdates
    /// (local_frame_view.cc:5498-5525), called by PrePaintTreeWalk::WalkTree
    /// after its walk (pre_paint_tree_walk.cc:109). Hands PrePaint the
    /// DisplayItemClient identities of the LayoutObjects scheduled by
    /// PaintPropertyTreeBuilder::ScheduleDeferredTransformNodeUpdate and
    /// clears the frame view's pending set. Chromium's
    /// DirectlyUpdateTransformMatrix reads each object's current style;
    /// the hand-off makes that style current on the object's sidecars, which
    /// the PrePaint walk then reads when it visits the object.
    ///
    /// Each entry is the DisplayItemClient id of the scheduled object
    /// followed by those of its LayoutObject ancestors up to the LayoutView:
    /// the path PrePaintTreeWalk must descend to reach the object (Chromium
    /// reaches it through its LayoutObject pointer instead).
    pub fn TakePendingTransformUpdateClientChains(self) -> Vec<Vec<u64>> {
        use foundation::graphics_types::graphics::paint::display_item_client::DisplayItemClient;
        let Some(object) = (unsafe { self.source.GetLayoutObject().as_ref() }) else {
            return Vec::new();
        };
        let Some(view) = (unsafe { object.View().as_ref() }) else {
            return Vec::new();
        };
        let state = self.state;
        let client_id = |object: &LayoutObject| {
            unsafe { &*(object as *const LayoutObject as *const DisplayItemClient) }.Id() as u64
        };
        view.TakePendingTransformUpdates()
            .into_iter()
            .map(|member| {
                // The member keeps the LayoutObject alive; a destroyed object
                // removed itself from the set (LayoutObject::WillBeDestroyed).
                let object = unsafe { &*(member.Get() as *const LayoutObject) };
                if let Some(state) = state {
                    crate::internal::boundary::layout_boundary::RefreshDeferredTransformPaintStyle(
                        state, object,
                    );
                }
                let mut chain = vec![client_id(object)];
                let mut parent = object.Parent();
                while let Some(ancestor) = unsafe { parent.as_ref() } {
                    chain.push(client_id(ancestor));
                    parent = ancestor.Parent();
                }
                chain
            })
            .collect()
    }

    /// Source BoxFragmentPainter/InlineBoxFragmentPainter's aggregation gate.
    /// Anonymous objects deliberately do not establish a new aggregation root.
    pub fn TextPaintTimingAggregator(self) -> Option<(u64, u64)> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        if !object.IsBox() && !object.IsLayoutInline() {
            return None;
        }
        let node = object.DOMNodeHandle()?;
        Some((node.Id(), object.PaintTimingIdentity()))
    }
    pub fn TextPaintShouldSkipDrawing(self) -> bool {
        let object =
            unsafe { self.source.GetLayoutObject().as_ref() }.expect("native text LayoutObject");
        let font = unsafe { object.StyleRef().GetFont().as_ref() }.expect("canonical text Font");
        font.ShouldSkipDrawing()
    }

    /// The LayoutView root fragment's canvas background selection
    /// (ViewPainter, view_painter.cc:76-449; root/body transfer per
    /// layout_box_model_object.cc:1123-1151), read live from the resident
    /// root and body fragments. None for any other fragment, for documents
    /// without root background behavior, or when nothing would be painted.
    /// The style is the selected element's live ComputedStyle, borrowed.
    pub fn CanvasBackground(
        self,
    ) -> Option<crate::fragment_tree::CanvasBackgroundPaintView<'a>> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        if !object.IsLayoutView() {
            return None;
        }
        crate::internal::boundary::layout_boundary::CanvasBackgroundForRoot(object, self)
    }

    /// CanvasBackground including a transparent selection (LayoutView
    /// background invalidation geometry).
    pub fn ViewBackground(
        self,
    ) -> Option<crate::fragment_tree::CanvasBackgroundPaintView<'a>> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        if !object.IsLayoutView() {
            return None;
        }
        crate::internal::boundary::layout_boundary::ViewBackgroundForRoot(object, self)
    }

    /// The document element geometry of ViewBackground alone (its
    /// `document_element_*`, `previous_document_element_geometry` and
    /// `document_element_has_transform` values), without selecting and
    /// reading the canvas background source. Chromium's
    /// ComputeViewBackgroundInvalidation reads only these from the root box
    /// before it needs any background layer (box_paint_invalidator.cc:
    /// 280-311). None exactly when ViewBackground's root geometry is None.
    pub fn ViewBackgroundRootGeometry(
        self,
    ) -> Option<crate::fragment_tree::CanvasBackgroundPaintView<'a>> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        if !object.IsLayoutView() {
            return None;
        }
        crate::internal::boundary::layout_boundary::ViewBackgroundRootGeometryForRoot(object, self)
    }

    /// `GetDocument().documentElement()->GetLayoutObject()->StyleRef()`,
    /// reached through this fragment's LayoutView: the document element's box
    /// is the view's child. PaintLayerPainter's paint-timing invisibility
    /// test reads its opacity (paint_layer_painter.cc:338-348). None without
    /// a document element box.
    pub fn DocumentElementStyle(
        self,
    ) -> Option<&'a layout_style::style::computed_style::ComputedStyle> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        let view = unsafe { object.View().as_ref() }?;
        let element = unsafe { view.DocumentElementBox().as_ref() }?;
        Some(element.StyleRef())
    }

    /// The document element's own background facts, reached from any fragment
    /// through its LayoutObject's View(): the document element's box, the
    /// view's child, as BoxFragmentPainter paints it for a kPageBorderBox.
    /// The style is the document element's live ComputedStyle, borrowed.
    pub fn DocumentElementBackground(
        self,
    ) -> Option<crate::fragment_tree::CanvasBackgroundPaintView<'a>> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        crate::internal::boundary::layout_boundary::DocumentElementBackgroundForObject(object, self)
    }

    /// Enter the source fragment graph through the opaque owner supplied by
    /// `LayoutResultHandle` (`layout_result_handle.rs`). Concrete type recovery stays
    /// inside the LayoutNG assembly adapter.
    pub fn TryFromHandle(handle: &'a LayoutResultHandle) -> Option<Self> {
        let source = FragmentCursor::Physical {
            fragment: RootForHandle(handle),
            offset: PhysicalOffset::default(),
        };
        let state = handle.PaintState::<LayoutPaintState>()?;
        // The root's scope is 0 (PaintLayerPainter scopes the LayoutView
        // layer's own fragment index over it).
        Some(Self {
            source,
            state: Some(state),
            display_item_fragment: Some(0),
        })
    }

    pub fn FromHandle(handle: &'a LayoutResultHandle) -> Self {
        Self::TryFromHandle(handle)
            .expect("layout result handle has no committed root paint input")
    }

    /// Hit-test fact: the cursor LayoutObject's own scrollable area, when it
    /// is a LayoutBoxModelObject with one (box_fragment_painter.cc
    /// HitTestOverflowControl reads GetScrollableArea() of the fragment's
    /// box).
    #[inline]
    pub fn ScrollableArea(
        self,
    ) -> Option<&'a crate::internal::layout_scrollable_area::PaintLayerScrollableArea> {
        let object = self.source.GetLayoutObject();
        let box_ = unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(object).as_ref() }?;
        unsafe { box_.GetScrollableArea().as_ref() }
    }

    /// PaintPropertyTreeBuilder's positioning of the box's overflow controls
    /// while the document lifecycle is kInPrePaint
    /// (paint_property_tree_builder.cc:4172-4175,
    /// `scrollable_area->PositionOverflowControls()`): the scrollbar and
    /// scroll-corner frame rects are set once per property update of the
    /// object, before its overflow-control clips and effects are built and
    /// before Paint reads them. A no-op without a scrollable area or overflow
    /// controls.
    pub fn PositionOverflowControlsForPrePaint(self) {
        let object = self.source.GetLayoutObject();
        let Some(layout_box) = (unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object).as_ref()
        }) else {
            return;
        };
        let area = layout_box.GetScrollableArea();
        if area.is_null() {
            return;
        }
        // SAFETY: PrePaint runs on the document sequence that owns the
        // resident LayoutObject tree, and no other borrow of this
        // PaintLayerScrollableArea is live during the property update.
        unsafe { &mut *area }.PositionOverflowControlsForPrePaint();
    }

    /// Hit-test fact: the LayoutBox border outsets for clipping when the
    /// cursor LayoutObject is a LayoutBox that applies overflow-clip-margin
    /// (BoxFragmentPainter::NodeAtPoint's descendant border-shape clip).
    #[inline]
    pub fn OverflowClipMarginBorderOutsets(
        self,
    ) -> Option<layout_geometry::geometry::box_strut::PhysicalBoxStrut> {
        let object = self.source.GetLayoutObject();
        let box_ = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object).as_ref()
        }?;
        box_.ShouldApplyOverflowClipMargin()
            .then(|| box_.BorderOutsetsForClipping())
    }

    /// The physical fragment's GetSelfOrContainerLayoutObject(), or the inline
    /// item's LayoutObject: the owner hit-test services query per fragment.
    #[inline]
    fn SelfOrContainerLayoutObject(self) -> *const LayoutObject {
        match self.source {
            FragmentCursor::Physical { fragment, .. } => {
                fragment.GetSelfOrContainerLayoutObject() as *const LayoutObject
            }
            FragmentCursor::Inline { item, .. } => item.GetLayoutObject() as *const LayoutObject,
        }
    }

    /// [`Self::ScrollableArea`] of the self-or-container LayoutObject
    /// (paint_layer_scrollable_area.cc HitTestOverflowControls caller).
    #[inline]
    pub fn SelfOrContainerScrollableArea(
        self,
    ) -> Option<&'a crate::internal::layout_scrollable_area::PaintLayerScrollableArea> {
        let object = unsafe { self.SelfOrContainerLayoutObject().as_ref() }?;
        let box_ = unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(object).as_ref() }?;
        unsafe { box_.GetScrollableArea().as_ref() }
    }

    /// LayoutBoxModelObject::ApplyFiltersToRect of the self-or-container
    /// LayoutObject (PaintLayer hit testing of filtered layers). None when
    /// that owner is not a box model object.
    #[inline]
    pub fn SelfOrContainerApplyFiltersToRect(self, rect: &PhysicalRect) -> Option<PhysicalRect> {
        let object = unsafe { self.SelfOrContainerLayoutObject().as_ref() }?;
        let box_ = unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(object).as_ref() }?;
        Some(box_.ApplyFiltersToRect(rect))
    }

    pub fn SvgContextReferenceBox(self) -> Option<gfx::RectF> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        Some(object.SvgLayout()?.ObjectBoundingBox(object))
    }
    /// IsA<SVGUseElement>(GetNode). Only an SVG container's object can be
    /// one, so every other object answers without reading its node.
    pub fn IsSvgUse(self) -> bool {
        let Some(object) = (unsafe { self.source.GetLayoutObject().as_ref() }) else {
            return false;
        };
        if !object.IsSVGContainer() && !object.IsSVGHiddenContainer() {
            return false;
        }
        object.GetNode().is_some_and(|node| {
            node.HasTagName(dom_node::persistent_document::DOMNamespace::kSVG, "use")
        })
    }
    /// svg_shape_painter.cc:256-280. Return only native resource identities
    /// and derived instance transforms; no resource or geometry tree is copied.
    pub fn SvgMarkerPaints(self) -> Option<Vec<crate::internal::paint_input::SvgMarkerPaint>> {
        Some(
            self.SvgMarkers()?
                .into_iter()
                .map(|(paint, _)| paint)
                .collect(),
        )
    }

    /// Whether this fragment's LayoutObject is a LayoutReplaced (the only
    /// object with replaced content, `ViewReplacedContent`), read from the
    /// LayoutObject without creating the fragment's paint sidecar.
    pub fn IsLayoutReplaced(self) -> bool {
        unsafe { self.source.GetLayoutObject().as_ref() }
            .is_some_and(|object| object.IsLayoutReplaced())
    }

    /// svg_shape_painter.cc:282-323 PaintMarker: each painted marker with
    /// the resident fragment of its LayoutSVGResourceMarker, whose subtree
    /// SVGObjectPainter::PaintResourceSubtree paints. None for a marker
    /// resource without a fragment in this result.
    pub fn SvgMarkers(
        self,
    ) -> Option<Vec<(crate::internal::paint_input::SvgMarkerPaint, Option<Self>)>> {
        let object = unsafe { self.source.GetLayoutObject().as_ref() }?;
        if !object.IsSVGShape() {
            return Some(Vec::new());
        }
        let svg = object.SvgLayout()?;
        Some(
            svg.SvgMarkerPaints(object)
                .into_iter()
                .map(|(paint, resource)| {
                    // The resource LayoutObject lives in this result's tree
                    // (LayoutPassScope's resource tree query).
                    let resource = unsafe { resource.as_ref() }
                        .and_then(|resource| self.ForLayoutObject(resource));
                    (paint, resource)
                })
                .collect(),
        )
    }

    pub fn Cursor(self) -> FragmentCursor<'a> {
        self.source
    }

    /// Whether `other` is this same cursor value: the same resident fragment
    /// or item at the same offset, over the same paint state, in the same
    /// display-item fragment scope. Compared by address, never dereferenced.
    pub fn IsSameCursor(self, other: PaintFragmentCursor<'_>) -> bool {
        let same_source = match (self.source, other.source) {
            (
                FragmentCursor::Physical { fragment, offset },
                FragmentCursor::Physical {
                    fragment: other_fragment,
                    offset: other_offset,
                },
            ) => std::ptr::eq(fragment, other_fragment) && offset == other_offset,
            (
                FragmentCursor::Inline {
                    item,
                    items,
                    container,
                    index,
                    offset,
                },
                FragmentCursor::Inline {
                    item: other_item,
                    items: other_items,
                    container: other_container,
                    index: other_index,
                    offset: other_offset,
                },
            ) => {
                std::ptr::eq(item, other_item)
                    && std::ptr::eq(items, other_items)
                    && std::ptr::eq(container, other_container)
                    && index == other_index
                    && offset == other_offset
            }
            _ => false,
        };
        same_source
            && match (self.state, other.state) {
                (Some(a), Some(b)) => std::ptr::eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.display_item_fragment == other.display_item_fragment
    }

    pub fn LayerForPaintObject(
        self,
        identity: PaintLayoutObjectIdentity<'a>,
    ) -> Option<&'a crate::internal::paint_layer::PaintLayer> {
        // The token borrows the canonical source object. Check its existing
        // FragmentData Paint sidecar before projection so identities from another
        // Page/result cannot cross this domain. No document walk is involved.
        self.ForLayoutObject(identity.object)?;
        unsafe { identity.object.EnclosingLayer().as_ref() }
    }

    pub fn ForPaintObject(self, identity: PaintLayoutObjectIdentity<'a>) -> Option<Self> {
        self.ForLayoutObject(identity.object)
    }

    /// The cursor naming this fragment's paint occurrence: for a box
    /// fragment a FragmentItem links into an inline formatting context (an
    /// atomic inline, a block-in-inline, an inline-level float), that item,
    /// whose FragmentData the box fragment shares (`LinkingInlineItem`);
    /// otherwise this cursor. The PrePaint walk reaches such a box through
    /// the item and records the item as the walked owner.
    pub fn PaintOccurrence(self) -> Self {
        if let FragmentCursor::Physical { fragment, .. } = self.source {
            if let Some((container, index)) = LinkingInlineItem(fragment) {
                return self.ForInlineItem(container, index);
            }
        }
        self
    }

    /// PaintLayerScrollableArea::InvalidatePaintForStickyDescendants
    /// (core/paint/paint_layer_scrollable_area.cc:2417-2440). Layout has
    /// resolved the consumed axes already. Expose only the occurrences this
    /// scroller owns, including sticky boxes propagated through other boxes.
    pub fn AllConsumedStickyDescendants(
        self,
        mut check: impl FnMut(PaintFragmentCursor<'a>) -> bool,
    ) -> bool {
        let Some(object) = self.ViewLayoutObject() else {
            return false;
        };
        let layout_box = foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object);
        // The borrowed layout result owns the box, its physical fragments
        // and the LayoutBoxModelObjects referenced by their propagated data.
        let Some(layout_box) = (unsafe { layout_box.as_ref() }) else {
            return false;
        };
        for fragment in layout_box.PhysicalFragments() {
            for item in fragment.StickyDescendants() {
                let Some(descendant) = (unsafe { item.GetIfConsumed().as_ref() }) else {
                    continue;
                };
                let mut occurrences = self.FragmentsForLayoutObject(descendant);
                let Some(first) = occurrences.next() else {
                    return false;
                };
                if !check(first) || !occurrences.all(&mut check) {
                    return false;
                }
            }
        }
        true
    }

    pub fn FragmentsForLayoutObject(
        self,
        object: &'a LayoutObject,
    ) -> PaintObjectFragmentCursors<'a> {
        // The FragmentData list is iterated directly; establish its entries
        // first (GetOrCreateFragmentData, pre_paint_tree_walk.cc).
        if let Some(state) = self.state {
            state.SynchronizeBoxObjectFragmentData(object);
            state.SynchronizeInlineObjectFragmentData(object);
        }
        let layout_box = foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object);
        let empty = object.IsFragmentLessBox()
            || unsafe { layout_box.as_ref() }
                .is_some_and(|layout_box| layout_box.PhysicalFragmentCount() == 0);
        PaintObjectFragmentCursors {
            root: self,
            object,
            fragments: (!empty)
                .then(|| crate::fragment_data_iterator::AccompaniedFragmentIterator::new(object)),
            previous_data: None,
        }
    }

    /// Selection invalidation follows native same-object and parent indices,
    /// including inline box/line sidecars, without a fragment-tree census.
    pub fn VisitSelectionInputsForObject(
        self,
        object: &'a LayoutObject,
        visitor: &mut impl FnMut(Self),
    ) {
        if let Some(box_) = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object).as_ref()
        } {
            for fragment in box_.PhysicalFragments() {
                let cursor = self.ForPhysicalFragment(fragment);
                if cursor.PaintDataOption().is_some() {
                    visitor(cursor);
                }
            }
            return;
        }
        if !object.IsInLayoutNGInlineFormattingContext() {
            return;
        }
        let mut inline = crate::inline_cursor::InlineCursor::default();
        inline.MoveToLayoutObject(object);
        while inline.IsNotNull() {
            let mut parent = inline.clone();
            while parent.IsNotNull() {
                if let Some(cursor) = self.ForNativeInlineCursor(&parent) {
                    visitor(cursor);
                }
                parent.MoveToParent();
            }
            inline.MoveToNextForSameLayoutObject();
        }
    }

    fn ForNativeInlineCursor(self, inline: &crate::inline_cursor::InlineCursor) -> Option<Self> {
        if inline.IsNull() {
            return None;
        }
        let container = unsafe { &*(inline.ContainerFragment() as *const PhysicalBoxFragment) };
        let items = inline.Items();
        let index = unsafe { inline.CurrentItem().offset_from(items.Items().as_ptr()) } as usize;
        let cursor = self.ForInlineItem(container, index);
        cursor.PaintDataOption().map(|_| cursor)
    }

    /// Resolve the first resident fragment for an existing LayoutObject using
    /// LayoutBox's retained result list or InlineCursor's same-object index.
    /// No document walk or projected fragment directory is constructed. The
    /// result-local Paint owner check also rejects objects from another lease.
    pub fn ForLayoutObject(self, object: &'a LayoutObject) -> Option<Self> {
        let layout_box = foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object);
        if let Some(layout_box) = unsafe { layout_box.as_ref() } {
            if layout_box.PhysicalFragmentCount() != 0 {
                let fragment = unsafe { &*layout_box.GetPhysicalFragment(0) };
                let cursor = self.ForPhysicalFragment(fragment);
                if cursor.PaintDataOption().is_some() {
                    return Some(cursor);
                }
            }
        }
        // InlineCursor::MoveToLayoutObject DCHECKs an inline formatting
        // context (inline_cursor.cc:937-948): a box outside one (a flex
        // item, say) has no FragmentItemsContainer to root the cursor in.
        if !object.IsInLayoutNGInlineFormattingContext()
            || object.IsOutOfFlowPositioned()
            || object.FragmentItemsContainer().is_null()
        {
            return None;
        }
        let mut inline = crate::inline_cursor::InlineCursor::default();
        inline.MoveToLayoutObject(object);
        self.ForNativeInlineCursor(&inline)
    }

    /// Rebind a call-scoped cursor to an existing physical owner in this
    /// result. The owner's FragmentData supplies the same canonical Paint
    /// sidecar; this never searches or copies the fragment graph.
    pub fn ForPhysicalFragment(self, fragment: &'a PhysicalFragment) -> Self {
        Self {
            source: FragmentCursor::Physical {
                fragment,
                offset: PhysicalOffset::default(),
            },
            state: self.state,
            display_item_fragment: None,
        }
    }

    /// Rebind to the canonical item occurrence in its resident container.
    pub fn ForInlineItem(self, container: &'a PhysicalBoxFragment, index: usize) -> Self {
        let items = unsafe { container.Items().as_ref() }
            .expect("inline cursor requires resident FragmentItems");
        let item = &items.Items()[index];
        Self {
            source: FragmentCursor::Inline {
                item,
                items,
                container,
                index,
                offset: *item.OffsetInContainerFragment(),
            },
            state: self.state,
            display_item_fragment: None,
        }
    }

    /// The further FragmentItems of this inline item's LayoutObject in the
    /// same container fragment, in item order: the items that share this
    /// item's FragmentData (PaintObjectFragmentCursors yields only the first
    /// of them). Source: InlineBoxFragmentPainter::PaintAllFragments
    /// (core/paint/inline_box_fragment_painter.cc), whose
    /// `cursor.MoveToNextForSameLayoutObject()` loop stays within one
    /// container fragment (FragmentItem::DeltaToNextForSameLayoutObject,
    /// fragment_item.h). Empty for a physical fragment cursor.
    pub fn NextItemsForSameLayoutObject(self) -> impl Iterator<Item = Self> + 'a {
        let (container, mut index, mut delta) = match self.source {
            FragmentCursor::Inline {
                item,
                container,
                index,
                ..
            } => (Some(container), index, item.DeltaToNextForSameLayoutObject()),
            FragmentCursor::Physical { .. } => (None, 0, 0),
        };
        std::iter::from_fn(move || {
            let container = container?;
            let items = unsafe { container.Items().as_ref() }?;
            while delta != 0 {
                index += delta as usize;
                let item = items.Items().get(index)?;
                delta = item.DeltaToNextForSameLayoutObject();
                let cursor = self.ForInlineItem(container, index);
                if cursor.PaintDataOption().is_some() {
                    return Some(cursor);
                }
            }
            None
        })
    }

    pub fn Children(self) -> impl Iterator<Item = Self> + 'a {
        layout_fragment_fragment_cursor_children::paint_fragment_children(self)
    }

    // Borrowed-view boundary (stage 1 of replacing the per-fragment paint
    // sidecar): geometry read straight from the resident PhysicalFragment or
    // FragmentItem and its link, in the sidecar's CSS-pixel units, the way
    // Chromium's painters read PhysicalBoxFragment::Size() and the
    // PhysicalFragmentLink offset.

    /// The fragment's size (PhysicalFragment::Size / FragmentItem::Size).
    pub fn ViewSize(self) -> foundation::LayoutSize {
        let size = self.source.Size();
        foundation::LayoutSize {
            width: size.width.ToDouble(),
            height: size.height.ToDouble(),
        }
    }

    /// The fragment's offset in its paint-tree parent: a physical
    /// fragment's child-link offset, or an inline item's offset from its
    /// parent item (from the container fragment for a top-level item), as
    /// FragmentChildren records it.
    pub fn ViewOffsetInContainer(self) -> foundation::LayoutOffset {
        let offset = self.source.Offset();
        foundation::LayoutOffset {
            x: offset.left.ToDouble(),
            y: offset.top.ToDouble(),
        }
    }

    /// The LayoutObject behind the fragment, if any.
    pub fn ViewLayoutObject(self) -> Option<&'a LayoutObject> {
        unsafe { self.source.GetLayoutObject().as_ref() }
    }

    /// Chromium identity of this occurrence, computed from the resident
    /// owner without a publication census: FragmentData::UniqueId for a box
    /// fragment (ensured on demand), (DisplayItemClient, FragmentItem::
    /// FragmentId) for an inline item, (owner client, break-token sequence)
    /// for a fragmentainer, the immutable fragment itself for a line box or
    /// the other cases without a Chromium pair (see
    /// `fragment_tree::PhysicalFragmentInstanceId` / `InlineItemInstanceId`).
    /// FragmentData-less occurrences key their fallback sidecar by it.
    pub fn FragmentInstanceId(self) -> u64 {
        self.source.PaintOwner().InstanceId(self.state)
    }

    /// The identity of the fragmentainer this cursor itself is (a column or
    /// page area), else None. Descendants inherit the nearest one through
    /// the walk that reaches them, as PrePaintTreeWalk carries
    /// `fragmentainer_idx` (pre_paint_tree_walk.cc).
    pub fn FragmentainerInstanceId(self) -> Option<u64> {
        match self.source {
            FragmentCursor::Physical { fragment, .. } if fragment.IsFragmentainerBox() => {
                Some(crate::fragment_tree::FragmentainerInstanceId(
                    unsafe { &*(fragment as *const PhysicalFragment as *const PhysicalBoxFragment) },
                ))
            }
            _ => None,
        }
    }

    pub fn PaintData(self) -> &'a FragmentPaintData {
        self.PaintDataOption()
            .expect("source fragment has no committed paint input")
    }

    /// The fragment's resident Paint sidecar, bound and brought up to date
    /// for the current publication on first access; it lives on the owner's
    /// FragmentData (LayoutPaintState::ResolveSidecar).
    #[inline]
    pub fn ResolvePaintData(self) -> FragmentPaintAccess<'a> {
        let state = self.state.expect("paint cursor has no result state");
        let sidecar = state.SlotSidecar(self.source.PaintOwner(), self.display_item_fragment);
        FragmentPaintAccess(unsafe { &*sidecar })
    }

    #[inline]
    pub fn FragmentId(self) -> FragmentId<'a> {
        self.ResolvePaintData().Id(self)
    }

    /// Write a fragment of this publication independently of any walk.
    ///
    /// # Safety
    /// The payload must be exclusively available for the edit. The callback
    /// must not re-enter a read or write of this occurrence.
    #[inline]
    pub unsafe fn WriteFragmentPaintData<T>(
        self,
        id: FragmentId<'_>,
        edit: impl FnOnce(&mut FragmentPaintData) -> T,
    ) -> Option<T> {
        unsafe { self.state?.WriteFragmentPaintData(id, edit) }
    }

    /// The PrePaint-owned paint state slot of this fragment occurrence: the
    /// paint side of Chromium's FragmentData (PaintOffset,
    /// ObjectPaintProperties, LocalBorderBoxProperties, cull rects;
    /// core/paint/fragment_data.h:32-38,104-168,228-233). It lives on the
    /// occurrence's sidecar beside, not inside, the shared PaintProperties
    /// payload, so it survives relayout with the LayoutObject's FragmentData
    /// and keeps its address across targeted updates. None for a cursor
    /// without a result state (hand-built fixtures).
    pub fn PrePaintSlot(self) -> Option<&'a PrePaintSlot> {
        let state = self.state?;
        let sidecar =
            unsafe { &*state.SlotSidecar(self.source.PaintOwner(), self.display_item_fragment) };
        Some(sidecar.PrePaint())
    }

    /// `PrePaintSlot`, but None when this cursor's box fragment is no longer
    /// one of its LayoutBox's current physical fragments (a stale occurrence
    /// from an older layout, e.g. a multicol box that now has fewer
    /// fragments). Chromium never reaches FragmentData through a stale
    /// fragment: FragmentDataFromPhysicalFragment (layout_box.cc) is only
    /// called with a fragment of the current layout results.
    pub fn PrePaintSlotIfCurrent(self) -> Option<&'a PrePaintSlot> {
        if let PaintFragmentOwner::Physical(fragment) = self.source.PaintOwner() {
            let fragment = unsafe { &*fragment };
            if fragment.IsBox() && !fragment.IsFragmentainerBox() && !fragment.IsLineBox() {
                let object = fragment.GetLayoutObject();
                if !object.is_null() {
                    if unsafe { &*object }.WasDestroyedForTreeUpdate() {
                        return None;
                    }
                    if let Some(box_) = unsafe {
                        foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object)
                            .as_ref()
                    } {
                        let current = (0..box_.PhysicalFragmentCount()).any(|i| {
                            std::ptr::eq(
                                box_.GetPhysicalFragment(i) as *const PhysicalFragment,
                                fragment as *const PhysicalFragment,
                            )
                        });
                        if !current {
                            return None;
                        }
                    }
                }
            }
        }
        self.PrePaintSlot()
    }

    /// The PrePaint state PrePaint last wrote for this occurrence, if any
    /// (Chromium reads FragmentData's rare data, null before the first
    /// PrePaintTreeWalk reaches it: core/paint/fragment_data.h:105-110,
    /// 160-168). `T` is PrePaint's concrete FragmentData state.
    pub fn PrePaintData<T: std::any::Any>(self) -> Option<&'a T> {
        self.PrePaintSlot()?.Get::<T>()
    }

    /// `PaintData()` and `PrePaintData::<T>()` resolved through one sidecar
    /// lookup, as a painter reaches its object's FragmentData once per Paint
    /// call (core/paint/box_fragment_painter.cc PaintObject reads
    /// `box_fragment_.GetFragmentData()` once).
    pub fn PaintDataAndPrePaintData<T: std::any::Any>(
        self,
    ) -> (&'a FragmentPaintData, Option<&'a T>) {
        let state = self.state.expect("source fragment has no committed paint input");
        let sidecar: &'a FragmentPaintSidecar =
            unsafe { &*state.SlotSidecar(self.source.PaintOwner(), self.display_item_fragment) };
        (unsafe { &*sidecar.Data() }, sidecar.PrePaint().Get::<T>())
    }

    /// The occurrence's PrePaint state for writing, created on first use as
    /// FragmentData::EnsureRareData creates its rare data
    /// (core/paint/fragment_data.cc:43-47).
    ///
    /// # Safety
    /// Only PrePaint writes it, on the document sequence, with no other live
    /// reference to this occurrence's state (the single-writer discipline of
    /// `WriteFragmentPaintData`).
    pub unsafe fn PrePaintDataMut<T: std::any::Any + Default>(self) -> &'a mut T {
        let slot = self
            .PrePaintSlot()
            .expect("paint cursor has no result state");
        unsafe { slot.Ensure::<T>() }
    }

    /// Read dirty bits once per refresh on the already resolved occurrence
    /// (pre_paint_tree_walk.cc:418-436). A second walk in the same epoch
    /// after a rejected deferred update reuses the first observation.
    ///
    /// # Safety
    /// The resolved slot must belong to this cursor and be exclusively writable.
    pub unsafe fn ReadPrePaintInvalidationForResolvedVisit(self, slot: FragmentPaintAccess<'a>) {
        let epoch = PRE_PAINT_INVALIDATION_EPOCH.with(Cell::get);
        if slot.PaintData().pre_paint_invalidation_epoch == epoch {
            return;
        }
        unsafe {
            self.WriteFragmentPaintData(slot.Id(self), |data| {
                data.pre_paint_invalidation_epoch = epoch;
                let direct = data.paint.SourceObjectPointer() as *const LayoutObject;
                let source = if !direct.is_null() {
                    direct
                } else if data.paint.HasSource() {
                    self.source.GetLayoutObject()
                } else {
                    std::ptr::null()
                };
                if !source.is_null() {
                    data.pre_paint_invalidation =
                        crate::internal::boundary::layout_boundary::ExportSelectionPrePaintInvalidation(source);
                }
            }).expect("current PrePaint occurrence");
        }
    }

    /// A paint-input refresh: later PrePaint visits read the LayoutObject
    /// dirty bits again (ReadPrePaintInvalidationForResolvedVisit).
    pub(crate) fn AdvancePrePaintInvalidationEpoch() {
        PRE_PAINT_INVALIDATION_EPOCH.with(|epoch| epoch.set(epoch.get() + 1));
    }

    /// `PaintData`, or None for a cursor without a result state.
    pub fn PaintDataOption(self) -> Option<&'a FragmentPaintData> {
        let state = self.state?;
        Some(unsafe { &*state.Slot(self.source.PaintOwner(), self.display_item_fragment) })
    }

    /// The display-item fragment scope this cursor's children inherit: an
    /// atomic inline's FragmentItem::FragmentId (box_fragment_painter.cc:
    /// 2025-2026,2071-2072), a box's own scope, else this cursor's inherited
    /// one.
    pub(crate) fn ChildDisplayItemFragmentScope(self) -> Option<u32> {
        match self.source {
            FragmentCursor::Physical { fragment, .. } => {
                PhysicalDisplayItemFragment(fragment, self.display_item_fragment)
            }
            FragmentCursor::Inline { item, .. } => Some(item.FragmentId()),
        }
    }

    /// The paint resources of the document this fragment belongs to. Chromium
    /// reads them from the fragment's Document / LocalFrameView, not from the
    /// fragment. Each result carries its own document's value, so a cursor
    /// into an embedded LocalFrame's result sees that frame's resources.
    pub fn DocumentResources(
        self,
    ) -> Option<&'a Arc<crate::fragment_tree::PaintResources>> {
        self.state?.DocumentResources()
    }

    /// Build the final immutable glyph payload from the canonical
    /// FragmentItem/ShapeResult only when Paint records this text item. A
    /// cached drawing never calls this method, matching Blink's
    /// TextFragmentPainter ownership and avoiding a document-wide glyph
    /// projection during Layout publication.
    pub fn PaintGlyphRuns(
        self,
    ) -> Option<std::sync::Arc<Vec<crate::fragment_tree::PaintGlyphRun>>> {
        layout_fragment_text_fragment_queries::paint_glyph_runs(self)
    }

    /// Primary-font text origin used by caret geometry. This reads the source
    /// font metrics directly and does not allocate or enumerate glyphs.
    pub fn TextPaintBaseline(self) -> Option<f64> {
        layout_fragment_text_fragment_queries::text_paint_baseline(self)
    }

    /// Query the canonical FragmentItem/ShapeResult for an insertion
    /// position. Chromium keeps this data beside FragmentItem and performs
    /// the query only for editing or hit testing; it is not projected into
    /// every paint fragment during layout publication.
    pub fn TextInlinePosition(self, offset: u32) -> Option<f64> {
        layout_fragment_text_fragment_queries::text_inline_position(self, offset)
    }

    /// Measure the next grapheme with the source effective style. This is the
    /// width source used by Chromium's block and underscore caret geometry.
    pub fn TextNextCharacterWidth(self, offset: u32) -> Option<f64> {
        layout_fragment_text_fragment_queries::text_next_character_width(self, offset)
    }

    /// Return the physical local rectangle of a logical text range directly
    /// from FragmentItem. The result is valid only while this cursor borrows
    /// its LayoutResult owner.
    pub fn TextRangeRect(self, start: u32, end: u32) -> Option<LayoutRect> {
        layout_fragment_text_fragment_queries::text_range_rect(self, start, end)
    }

    /// Return Chromium's complete local selection rect, including containing
    /// line block expansion and an explicitly selected soft line break.
    pub fn TextSelectionRangeRect(
        self,
        start: u32,
        end: u32,
        select_soft_line_break: bool,
    ) -> Option<LayoutRect> {
        layout_fragment_text_fragment_queries::text_selection_range_rect(
            self,
            start,
            end,
            select_soft_line_break,
        )
    }

    /// Return HighlightPainter's line-relative local range rectangle. This is
    /// deliberately distinct from the physical selection-background rect:
    /// Paint uses it for selected glyph/decorations clipping after applying
    /// the writing-mode rotation.
    pub fn TextHighlightRangeRect(self, start: u32, end: u32) -> Option<LayoutRect> {
        layout_fragment_text_fragment_queries::text_highlight_range_rect(self, start, end)
    }

    /// Resolve a local physical point to a UTF-16 text offset through the
    /// source FragmentItem/ShapeResult hit-test path.
    pub fn TextOffsetForPoint(self, point: crate::internal::layout_input::Offset) -> Option<u32> {
        layout_fragment_text_fragment_queries::text_offset_for_point(self, point)
    }
}

pub(crate) fn PaintLeaseForHandle(handle: &LayoutResultHandle) -> PaintFragmentLease {
    let state = handle
        .PaintState::<LayoutPaintState>()
        .expect("layout result handle has no committed paint state");
    PaintFragmentLease {
        owner: handle
            .PaintStateLease()
            .expect("layout result handle has no committed paint state"),
        generation: state.Generation(),
        result: handle.ResultOwner(),
    }
}

impl<'a> std::ops::Deref for PaintFragmentCursor<'a> {
    type Target = FragmentPaintData;

    fn deref(&self) -> &Self::Target {
        self.PaintDataOption()
            .expect("source fragment has no committed paint input")
    }
}

/// The FragmentItem that links the box fragment `fragment` into its inline
/// formatting context (FragmentItem::BoxFragment), as its container fragment
/// and item index: an atomic inline (an inline-block, an inline replaced
/// element or <svg>, a text control), a block-in-inline or a float laid out
/// among the inline items. None for any other fragment, and for a box
/// fragment no current item links (a stale fragment of an older layout).
///
/// Chromium keeps one FragmentData per LayoutObject fragment: the item and
/// the box fragment it links are one paint occurrence, which PrePaintTreeWalk
/// reaches through the item (pre_paint_tree_walk.cc WalkChildren over
/// InlineCursor) and BoxFragmentPainter / PaintLayerPainter / hit testing
/// read through the box fragment (FragmentItem::BoxFragment()->
/// GetFragmentData()). Both cursors therefore resolve to the item's sidecar.
///
/// InlineCursor::MoveToLayoutObject requires an object inside an inline
/// formatting context with a LayoutBlockFlow items container
/// (inline_cursor.cc:937-948 DCHECKs it); check both first.
fn LinkingInlineItem<'a>(fragment: &'a PhysicalFragment) -> Option<(&'a PhysicalBoxFragment, usize)> {
    if !fragment.IsBox() || fragment.IsFragmentainerBox() {
        return None;
    }
    let object = unsafe { fragment.GetLayoutObject().as_ref() }?;
    if !object.IsInLayoutNGInlineFormattingContext()
        || object.IsLayoutInline()
        || object.IsOutOfFlowPositioned()
        || object.WasDestroyedForTreeUpdate()
        || object.FragmentItemsContainer().is_null()
    {
        return None;
    }
    let target = fragment as *const PhysicalFragment as *const PhysicalBoxFragment;
    let mut inline = crate::inline_cursor::InlineCursor::default();
    inline.MoveToLayoutObject(object);
    while inline.IsNotNull() {
        let item = inline.CurrentItem();
        if std::ptr::eq(unsafe { &*item }.BoxFragment(), target) {
            // The container fragment is resident for as long as `fragment`
            // (both belong to the same LayoutResult lease).
            let container =
                unsafe { &*(inline.ContainerFragment() as *const PhysicalBoxFragment) };
            let items = inline.Items();
            let index = unsafe { item.offset_from(items.Items().as_ptr()) } as usize;
            return Some((container, index));
        }
        inline.MoveToNextForSameLayoutObject();
    }
    None
}

impl<'a> FragmentCursor<'a> {
    fn PaintOwner(self) -> PaintFragmentOwner {
        match self {
            Self::Physical { fragment, .. } => match LinkingInlineItem(fragment) {
                // One FragmentData for the item and its linked box fragment.
                Some((container, index)) => PaintFragmentOwner::Inline(container.Items(), index),
                None => PaintFragmentOwner::Physical(fragment as *const PhysicalFragment),
            },
            Self::Inline { items, index, .. } => {
                PaintFragmentOwner::Inline(items as *const _, index)
            }
        }
    }

    pub fn PhysicalFragment(self) -> Option<&'a PhysicalFragment> {
        match self {
            Self::Physical { fragment, .. } => Some(fragment),
            Self::Inline { item, .. } => unsafe { item.BoxFragment().as_ref() }
                .map(|fragment| fragment as &PhysicalBoxFragment as &PhysicalFragment),
        }
    }

    pub fn InlineItem(self) -> Option<&'a crate::fragment_item::FragmentItem> {
        match self {
            Self::Physical { .. } => None,
            Self::Inline { item, .. } => Some(item),
        }
    }

    pub fn Offset(self) -> PhysicalOffset {
        match self {
            Self::Physical { offset, .. } | Self::Inline { offset, .. } => offset,
        }
    }

    pub fn Size(self) -> PhysicalSize {
        match self {
            Self::Physical { fragment, .. } => fragment.Size(),
            Self::Inline { item, .. } => item.Size(),
        }
    }

    pub fn GetLayoutObject(self) -> *const LayoutObject {
        match self {
            Self::Physical { fragment, .. } => fragment.GetLayoutObject(),
            Self::Inline { item, .. } => item.GetLayoutObject(),
        }
    }

    /// Direct child links in LayoutNG paint order. Iteration follows the
    /// source PhysicalFragment/FragmentItem storage without materializing a
    /// parallel child vector.
    pub fn Children(self) -> impl Iterator<Item = Self> + 'a {
        layout_fragment_fragment_cursor_children::fragment_children(self)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutScrollRange {
    pub minimum: crate::internal::layout_input::Offset,
    pub maximum: crate::internal::layout_input::Offset,
}
#[derive(Clone, Copy, Debug)]
pub enum LayoutMetric {
    OffsetWidth,
    OffsetHeight,
    OffsetLeft,
    OffsetTop,
    ClientWidth,
    ClientHeight,
    ClientLeft,
    ClientTop,
    ScrollWidth,
    ScrollHeight,
    ContentWidth,
    ContentHeight,
    BorderBoxWidth,
    BorderBoxHeight,
    TransformReferenceWidth,
    TransformReferenceHeight,
    MinimumScrollLeft,
    MaximumScrollLeft,
    MinimumScrollTop,
    MaximumScrollTop,
    /// PaintLayerScrollableArea::GetScrollOffset, in the box's zoomed
    /// pixels (Element::scrollLeft / scrollTop before unzooming).
    ScrollOffsetLeft,
    ScrollOffsetTop,
    /// LayoutBox::MarginOutsets, unzoomed: the resolved margin
    /// getComputedStyle reads (longhands_custom.cc:6796-6866).
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    /// LayoutBox::ComputedPaddingOutsets, unzoomed: the resolved padding
    /// getComputedStyle reads (longhands_custom.cc:7964-8038).
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    /// ComputedStyleUtils::ValueForPositionOffset's used inset of a
    /// positioned box, unzoomed (computed_style_utils.cc:758-893): the
    /// resolved top/right/bottom/left getComputedStyle reads. `None` where
    /// Blink keeps the computed value ("insetTop", "insetRight",
    /// "insetBottom", "insetLeft").
    InsetTop,
    InsetRight,
    InsetBottom,
    InsetLeft,
    /// LayoutGrid::TrackSizesForComputedStyle, the used track sizes
    /// grid-template-columns/rows resolve to (computed_style_utils.cc:
    /// 2121-2246): their count ("gridColumnTrackCount", "gridRowTrackCount";
    /// `None` when the box is not a laid-out grid container) and one size,
    /// unzoomed ("gridColumnTrack:<index>", "gridRowTrack:<index>").
    GridTrackCount { columns: bool },
    GridTrackSize { columns: bool, index: usize },
}
impl TryFrom<&str> for LayoutMetric {
    type Error = ();
    fn try_from(name: &str) -> Result<Self, ()> {
        use LayoutMetric::*;
        if let Some((axis, index)) = name.split_once(':') {
            let columns = match axis {
                "gridColumnTrack" => true,
                "gridRowTrack" => false,
                _ => return Err(()),
            };
            let index = index.parse().map_err(|_| ())?;
            return Ok(GridTrackSize { columns, index });
        }
        Ok(match name {
            "gridColumnTrackCount" => GridTrackCount { columns: true },
            "gridRowTrackCount" => GridTrackCount { columns: false },
            "offsetWidth" => OffsetWidth,
            "offsetHeight" => OffsetHeight,
            "offsetLeft" => OffsetLeft,
            "offsetTop" => OffsetTop,
            "clientWidth" => ClientWidth,
            "clientHeight" => ClientHeight,
            "clientLeft" => ClientLeft,
            "clientTop" => ClientTop,
            "scrollWidth" => ScrollWidth,
            "scrollHeight" => ScrollHeight,
            "contentWidth" => ContentWidth,
            "contentHeight" => ContentHeight,
            "borderBoxWidth" => BorderBoxWidth,
            "borderBoxHeight" => BorderBoxHeight,
            "transformReferenceWidth" => TransformReferenceWidth,
            "transformReferenceHeight" => TransformReferenceHeight,
            "minimumScrollLeft" => MinimumScrollLeft,
            "maximumScrollLeft" => MaximumScrollLeft,
            "minimumScrollTop" => MinimumScrollTop,
            "maximumScrollTop" => MaximumScrollTop,
            "scrollOffsetLeft" => ScrollOffsetLeft,
            "scrollOffsetTop" => ScrollOffsetTop,
            "marginTop" => MarginTop,
            "marginRight" => MarginRight,
            "marginBottom" => MarginBottom,
            "marginLeft" => MarginLeft,
            "paddingTop" => PaddingTop,
            "paddingRight" => PaddingRight,
            "paddingBottom" => PaddingBottom,
            "paddingLeft" => PaddingLeft,
            "insetTop" => InsetTop,
            "insetRight" => InsetRight,
            "insetBottom" => InsetBottom,
            "insetLeft" => InsetLeft,
            _ => return Err(()),
        })
    }
}
impl<'a> LayoutOutput<'a> {
    /// Source ScrollableAreaTraversal over this already-borrowed resident
    /// Layout tree. Widget point queries must keep using this loan instead of
    /// reaching back through a Page callback for a second engine borrow.
    pub fn WheelScrollableAreaTraversal(
        self,
        target_node_id: u64,
    ) -> crate::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal {
        self.engine.WheelScrollableAreaTraversal(target_node_id)
    }

    /// TextControlElement's hard-wrap value from the resident InlineCursor and
    /// OffsetMapping owner. No geometry or layout tree crosses this boundary.
    pub fn TextControlValueWithHardLineBreaks(
        self,
        inner_editor: u64,
    ) -> Option<std::rc::Rc<[u16]>> {
        self.engine.TextControlValueWithHardLineBreaks(inner_editor)
    }

    fn PageView(self) -> Option<&'a crate::internal::layout_view::LayoutView> {
        let root = self.engine.GetLayoutTree()?.Root();
        unsafe { DynamicTo::<crate::internal::layout_view::LayoutView>(root as *const _).as_ref() }
    }

    /// Blink core/layout/pagination_utils.cc:338-342. Screen layout has
    /// no pages. A blank printed document still has one page container.
    pub fn PageCount(self) -> usize {
        self.PageView().map_or(0, |view| view.PageCount())
    }

    /// Blink core/layout/layout_view.cc:784-801. Zero-based page number.
    /// The null atom represents an unnamed or absent page.
    pub fn NamedPageAtIndex(self, index: usize) -> foundation::AtomicString {
        self.PageView()
            .map(|view| view.NamedPageAtIndex(index))
            .unwrap_or_default()
    }

    /// Content area in stitched document coordinates before viewport
    /// scrolling. Page-local paint offsets start over on every sheet.
    pub fn StitchedPageContentRect(self, index: usize) -> Option<PhysicalRect> {
        self.PageView()?.StitchedPageContentRect(index)
    }

    pub fn FragmentRoot(self) -> Option<FragmentCursor<'a>> {
        let root = DynamicTo::<LayoutBox>(self.engine.GetLayoutTree()?.Root() as *const _);
        let root = unsafe { root.as_ref() }?;
        let result = root.GetLayoutResult(0);
        let result = unsafe { result.as_ref() }?;
        Some(FragmentCursor::Physical {
            fragment: result.GetPhysicalFragment(),
            offset: PhysicalOffset::default(),
        })
    }

    /// LocalFrameView::hasViewportConstrainedObjects, using Blink's
    /// propagated PhysicalFragment::StickyDescendants and PaintLayer flags.
    /// Read only after PrePaint has updated descendant-dependent flags.
    pub fn HasViewportConstrainedObjects(self) -> bool {
        if self.FragmentRoot().and_then(|root| root.PhysicalFragment())
            .is_some_and(|fragment| !fragment.StickyDescendants().is_empty())
        {
            return true;
        }
        // The resident layout tree owns the root's layer during this borrow.
        let layer = self.Root().object.EnclosingLayer();
        unsafe { layer.as_ref() }.is_some_and(|layer| layer.HasFixedPositionDescendant())
    }

    pub fn Node(self, id: u64) -> Option<LayoutNode<'a>> {
        Some(LayoutNode {
            object: self.engine.GetLayoutTree()?.OutputNode(id)?,
            output: self,
        })
    }
    pub fn Root(self) -> LayoutNode<'a> {
        LayoutNode {
            object: self.engine.GetLayoutTree().unwrap().Root(),
            output: self,
        }
    }
    /// EventHandler::SelectCursor, event_handler.cc:729-755. This is
    /// LocalFrame::ContentLayoutObject, with the original native coordinate
    /// conversion and LayoutView visual-rect owner under the normal pass scope.
    pub fn CursorContentLocalToRootAncestorPoint(self, point: gfx::PointF) -> gfx::PointF {
        use crate::internal::map_coordinates_flags::{MapCoordinatesFlags, MapCoordinatesMode};
        let _scope = self.engine.NativeScrollPassScope();
        let root = self
            .engine.GetLayoutTree()
            .expect("resident frame tree")
            .Root();
        root.LocalToAncestorPoint(
            &point,
            std::ptr::null(),
            MapCoordinatesFlags::from_mode(MapCoordinatesMode::kTraverseDocumentBoundaries)
                | MapCoordinatesFlags::from_mode(
                    MapCoordinatesMode::kApplyRemoteMainFrameTransform,
                ),
        )
    }

    pub fn CursorMapContentRectToRootAncestorSpace(self, rect: gfx::RectF) -> gfx::RectF {
        let _scope = self.engine.NativeScrollPassScope();
        let root = self
            .engine.GetLayoutTree()
            .expect("resident frame tree")
            .Root();
        let mut rect = PhysicalRect::EnclosingRect(&rect);
        root.MapToVisualRectInAncestorSpacePhysical(
            std::ptr::null(),
            &mut rect,
            foundation::graphics_types::graphics::visual_rect_flags::VisualRectFlags::default(),
        );
        gfx::RectF::from(rect)
    }

    /// VisualViewport::VisibleRect, visual_viewport.cc:440-453. Rechrom's
    /// independent Page uses the inactive VisualViewport branch: its retained
    /// host size is returned at origin, even for kExcludeScrollbars. Do not
    /// substitute PaintLayerScrollableArea::VisibleContentRect's scroll offset.
    pub fn CursorVisibleContentRectExcludingScrollbars(self) -> Option<gfx::RectF> {
        let root = self.engine.GetLayoutTree()?.Root();
        let viewport = root.DocumentLayoutFacts().viewport.as_ref()?;
        assert!(
            !viewport.visual_viewport_is_active,
            "active VisualViewport must provide its native visible rect owner"
        );
        Some(gfx::RectF::new(
            gfx::PointF::default(),
            gfx::SizeF::new(viewport.size.width as f32, viewport.size.height as f32),
        ))
    }
    /// HitTestResult::GetPosition (hit_test_result.cc:203-280) supplies
    /// the arena-qualified node selected by NodeForHitTest. Resolve it in
    /// this read's document lease after any event-driven layout rebuild.
    /// Source layout_object.cc:4504-4512, layout_block.cc:405-441,
    /// layout_inline.cc:699-708, layout_text.cc:661-713.
    #[cfg(feature = "translation_in_progress")]
    pub fn PositionForHitNode(
        self,
        node: dom_node::Node,
        point: &PhysicalOffset,
        options: crate::EditingPositionOptions,
    ) -> Option<crate::EditingPositionWithAffinity> {
        let root = self.engine.GetLayoutTree()?.Root();
        // Node::GetLayoutObject (node.h), accepted only inside this engine's
        // LayoutView.
        let object =
            unsafe { crate::internal::layout_object::LayoutObjectForNode(node).as_ref() }?;
        if object.WasDestroyedForTreeUpdate() {
            return None;
        }
        let mut top = object;
        while let Some(parent) = unsafe { top.Parent().as_ref() } {
            top = parent;
        }
        if !std::ptr::eq(top, root as *const LayoutObject) {
            return None;
        }
        LayoutNode {
            output: self,
            object,
        }
        .PositionForPoint(point, options)
    }
}
impl<'a> LayoutNode<'a> {
    /// Source: context_menu_controller.cc:317-321. Read the original box's
    /// background opacity proof for exactly the hit-test point rectangle.
    pub fn BackgroundIsKnownToBeOpaqueInRect(&self, rect: &PhysicalRect) -> bool {
        let _scope = self.output.engine.NativeScrollPassScope();
        unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(self.object).as_ref()
        }
        .is_some_and(|box_| box_.BackgroundIsKnownToBeOpaqueInRect(rect))
    }
    pub fn PaintObjectIdentity(&self) -> PaintLayoutObjectIdentity<'a> {
        PaintLayoutObjectIdentity {
            object: self.object,
        }
    }
    /// LayoutEmbeddedContent::BorderBoxFromEmbeddedContent + the original
    /// LayoutObject ancestor mapping. Frame assembly only composes the same
    /// native mappings across the actual FrameTree owner links.
    pub fn EmbeddedContentPointToDocument(&self, point: gfx::PointF) -> gfx::PointF {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ =
            unsafe { DynamicTo::<LayoutBox>(self.object).as_ref() }.expect("embedded LayoutBox");
        let offset = box_.PhysicalContentBoxRect().offset;
        self.object.LocalToAbsolutePointF(
            &gfx::PointF::new(
                point.x() + offset.left.ToFloat(),
                point.y() + offset.top.ToFloat(),
            ),
            Default::default(),
        )
    }
    /// LocalFrameView::ConvertFromRootFrame: inverse of the embedded owner's
    /// native content-box mapping, including transforms and ancestor scroll.
    pub fn DocumentPointToEmbeddedContent(&self, point: gfx::PointF) -> Option<gfx::PointF> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { DynamicTo::<LayoutBox>(self.object).as_ref() }?;
        let point = self
            .object
            .AbsoluteToLocalPointF(&point, Default::default());
        let origin = box_.PhysicalContentBoxRect().offset;
        Some(gfx::PointF::new(
            point.x() - origin.left.ToFloat(),
            point.y() - origin.top.ToFloat(),
        ))
    }
    pub fn EmbeddedContentRectToDocument(&self, rect: gfx::RectF) -> gfx::RectF {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ =
            unsafe { DynamicTo::<LayoutBox>(self.object).as_ref() }.expect("embedded LayoutBox");
        let offset = box_.PhysicalContentBoxRect().offset;
        let rect = gfx::RectF::new(
            gfx::PointF::new(
                rect.x() + offset.left.ToFloat(),
                rect.y() + offset.top.ToFloat(),
            ),
            rect.size(),
        );
        self.object
            .LocalToAbsoluteQuad(&gfx::QuadF::from(rect), Default::default())
            .BoundingBox()
    }

    /// Read the same resident document-order index used by fragment selection
    /// paint. Editing never reconstructs a parallel DOM/Layout tree order.
    pub fn LogicalTreeOrder(&self) -> Option<u64> {
        self.output.engine.LogicalTreeOrder(self.object)
    }
    pub fn PaintClientId(&self) -> u64 {
        // LayoutObject's base-first representation retains DisplayItemClient.
        unsafe { &*(self.object as *const _ as *const foundation::graphics_types::graphics::paint::display_item_client::DisplayItemClient) }.Id() as u64
    }
    /// Source: LayoutObject::CanBeSelectionLeaf, layout_object.cc:5582-5588.
    pub fn CanBeSelectionLeaf(&self) -> bool {
        let _scope = self.output.engine.NativeScrollPassScope();
        self.object.CanBeSelectionLeaf()
    }

    /// Source: LayoutObject::AbsoluteToLocalPoint. Coordinate mapping keeps
    /// the canonical object and its installed virtual providers in this scope.
    pub fn AbsoluteToLocalPoint(&self, point: &PhysicalOffset) -> PhysicalOffset {
        let _scope = self.output.engine.NativeScrollPassScope();
        self.object.AbsoluteToLocalPointPhysical(
            point,
            crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
        )
    }

    /// The LayoutBox reads of SpinButtonElement::
    /// CalculateUpDownStateByMouseLocation (spin_button_element.cc:234-241):
    /// `gfx::ToRoundedPoint(box->AbsoluteToLocalPoint(absolute))` and
    /// `box->StitchedSize()`. None when the object is not a LayoutBox
    /// (Element::GetLayoutBox() is null).
    pub fn LayoutBoxLocalPointAndStitchedSize(
        &self,
        absolute: gfx::PointF,
    ) -> Option<(gfx::Point, PhysicalSize)> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { DynamicTo::<LayoutBox>(self.object as *const _).as_ref() }?;
        let local = box_.AbsoluteToLocalPointF(
            &absolute,
            crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
        );
        Some((
            gfx::point_conversions::ToRoundedPoint(local),
            box_.StitchedSize(),
        ))
    }

    /// html_anchor_element.cc:149-165. Borrow the image's native LayoutBox;
    /// preserve transformed coordinates, content origin and effective zoom.
    pub fn ServerMapContentPoint(&self, absolute: &gfx::PointF) -> Option<(f32, f32, f32)> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { DynamicTo::<LayoutBox>(self.object as *const _).as_ref() }?;
        let point = self.object.AbsoluteToLocalPointF(
            absolute,
            crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
        );
        let origin = box_.PhysicalContentBoxRect().offset;
        Some((
            point.x() - origin.left.ToFloat(),
            point.y() - origin.top.ToFloat(),
            self.object.StyleRef().EffectiveZoom(),
        ))
    }

    /// Source: LayoutObject::AbsoluteQuads. Enumerate native fragments with
    /// the object's installed virtual owner, never an enclosing client rect.
    pub fn AbsoluteQuads(&self) -> Vec<gfx::QuadF> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let mut quads = Vec::new();
        self.object.AbsoluteQuads(
            &mut quads,
            crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
            crate::internal::layout_object::BoxQuadType::kBorder,
        );
        quads
    }

    /// Source: LayoutText::AbsoluteQuadsForRange. The UTF-16 range uses the
    /// canonical OffsetMapping and shaped resident FragmentItems.
    pub fn AbsoluteQuadsForRange(&self, range: std::ops::Range<u32>) -> Vec<gfx::QuadF> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let mut quads = Vec::new();
        let text = unsafe {
            foundation::DynamicTo::<crate::internal::layout_text::LayoutText>(
                self.object as *const _,
            )
            .as_ref()
        };
        if let Some(text) = text {
            text.AbsoluteQuadsForRange(&mut quads, range.start, range.end);
        }
        quads
    }

    /// Blink core/dom/element.cc:3337-3372. Both CSSOM queries use the
    /// object's quads. A repeated fragment can have a distinct paint position
    /// even when it shares the original's offset in the fragmentation context.
    fn ClientQuads(&self) -> Vec<gfx::QuadF> {
        if let Some(quads) = layout_fragment_fragment_client_rect_queries::svg_client_quads(self) {
            quads
        } else if self.object.IsBoxModelObject() || self.object.IsBR() {
            self.AbsoluteQuads()
        } else {
            Vec::new()
        }
    }

    /// Blink core/dom/element.cc:3443-3467.
    pub fn HTMLBoundingClientRectNoLifecycleUpdate(&self, absolute_zoom: f32) -> gfx::RectF {
        let mut bounds = gfx::RectF::default();
        for quad in self.ClientQuads() {
            bounds.Union(quad.BoundingBox());
        }
        if bounds != gfx::RectF::default() && absolute_zoom != 1.0 {
            bounds.Scale(1.0 / absolute_zoom, 1.0 / absolute_zoom);
        }
        bounds
    }

    /// Document::AdjustRectForScrollAndAbsoluteZoom, document.cc:8939-8948;
    /// AdjustForAbsoluteZoom::GetAbsoluteZoom, adjust_for_absolute_zoom.h:44-50.
    /// The frame supplies its layout zoom and Document feature policy; the
    /// native LayoutObject remains the owner of effective CSS zoom.
    pub fn HTMLBoundingClientRectForDocument(
        &self,
        frame_layout_zoom: f32,
        standardized_browser_zoom: bool,
    ) -> gfx::RectF {
        let zoom = if standardized_browser_zoom {
            frame_layout_zoom
        } else {
            self.object.StyleRef().EffectiveZoom()
        };
        self.HTMLBoundingClientRectNoLifecycleUpdate(zoom)
    }

    /// Element::getClientRects and
    /// Document::AdjustRectForScrollAndAbsoluteZoom, element.cc:3373-3384.
    /// ClientRects remains the native, unadjusted geometry query for Layout
    /// consumers; this projection is the CSSOM-facing value after Chromium's
    /// absolute-zoom adjustment.
    pub fn HTMLClientRectsForDocument(
        &self,
        frame_layout_zoom: f32,
        standardized_browser_zoom: bool,
    ) -> Vec<LayoutRect> {
        let zoom = if standardized_browser_zoom {
            frame_layout_zoom
        } else {
            self.object.StyleRef().EffectiveZoom()
        };
        let scale = if zoom.is_finite() && zoom > 0.0 {
            1.0 / f64::from(zoom)
        } else {
            1.0
        };
        // Blink core/dom/element.cc:3424-3441, GetClientRectsNoAdjustment.
        let mut trace = crate::layout_commit::fragment_trace::client_rects();
        let quads = self.ClientQuads();
        trace.set("rects", quads.len() as f64);
        quads.into_iter()
            .map(|quad| {
                let rect = quad.BoundingBox();
                LayoutRect {
                    x: f64::from(rect.x()) * scale,
                    y: f64::from(rect.y()) * scale,
                    width: f64::from(rect.width()) * scale,
                    height: f64::from(rect.height()) * scale,
                }
            })
            .collect()
    }

    /// Element::GetBoundingClientRect cc3443-3473 and
    /// DOMRectReadOnly::IsPointInside h50-52, on the resident client quads.
    pub fn BoundingClientRectContainsPoint(&self, x: f64, y: f64) -> bool {
        let mut bounds = gfx::RectF::default();
        for rect in self.ClientRects() {
            bounds.Union(gfx::RectF::new(
                gfx::PointF::new(rect.x as f32, rect.y as f32),
                gfx::SizeF::new(rect.width as f32, rect.height as f32),
            ));
        }
        x >= bounds.x() as f64
            && x < bounds.right() as f64
            && y >= bounds.y() as f64
            && y < bounds.bottom() as f64
    }
    /// Borrow the enclosing fixed or sticky box and its plain background.
    /// This query has no knowledge of the viewport edge or embedding UI.
    pub fn ViewportConstrainedBackground(&self) -> Option<(Self, foundation::Color)> {
        let mut object = self.object;
        let mut background = None;
        loop {
            let style = object.StyleRef();
            if style.HasBackdropFilter() || style.HasFilter() || style.Opacity() < 1.0 {
                return None;
            }
            if background.is_none() && (object.IsFixedPositioned() || style.HasStickyConstrainedPosition()) {
                let color = style.ResolvedColor(style.BackgroundColor(), None);
                if !color.IsOpaque() || style.HasBackgroundImage() {
                    return None;
                }
                background = Some((LayoutNode { object, output: self.output }, color));
            }
            // The LayoutOutput borrow holds the resident tree for this traversal.
            let Some(parent) = (unsafe { object.Parent().as_ref() }) else { return background };
            object = parent;
        }
    }

    /// Element::VisibleBoundsRespectingClipsInLocalRoot, element.cc:3313-3336.
    /// Stop at this engine's native LayoutView: the embedding supplies each
    /// actual LocalFrame owner separately, rather than fabricating a native
    /// pointer from a different engine. Scroll, transforms and overflow clips
    /// are evaluated by the existing visual-rect slow path in this scope.
    pub fn VisibleBoundsInFrame(&self) -> Option<gfx::RectF> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { foundation::DynamicTo::<LayoutBox>(self.object).as_ref() }?;
        let rect = gfx::RectF::from(box_.PhysicalBorderBoxRect());
        self.MapLocalVisualRectInFrame(rect)
    }

    /// LocalFrameView::MapToVisualRectInAncestorSpace's embedded-content
    /// boundary. Input is already clipped in the child viewport; offset it to
    /// this owner's content box, then use the same native ancestor clip chain.
    pub fn EmbeddedContentVisibleRectInFrame(&self, mut rect: gfx::RectF) -> Option<gfx::RectF> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { foundation::DynamicTo::<LayoutBox>(self.object).as_ref() }?;
        let content = box_.PhysicalContentBoxRect();
        rect.Intersect(gfx::RectF::new(
            gfx::PointF::default(),
            gfx::SizeF::new(content.size.width.ToFloat(), content.size.height.ToFloat()),
        ));
        rect.Offset(content.offset.left.ToFloat(), content.offset.top.ToFloat());
        self.MapLocalVisualRectInFrame(rect)
    }

    fn MapLocalVisualRectInFrame(&self, mut rect: gfx::RectF) -> Option<gfx::RectF> {
        use foundation::graphics_types::graphics::visual_rect_flags::VisualRectFlags;
        use foundation::TransformState;
        if self.object.HasLockedAncestorPreventingPaint() || rect.IsEmpty() {
            return None;
        }
        let root = self.output.engine.GetLayoutTree()?.Root();
        let root_box = unsafe { foundation::DynamicTo::<LayoutBox>(root).as_ref() }?;
        if !self.object.MapToVisualRectInAncestorSpaceFloat(
            root as *const _ as *const LayoutBoxModelObject,
            &mut rect,
            VisualRectFlags::default(),
        ) {
            return None;
        }
        // Mapping to an explicit ancestor intentionally leaves that ancestor's
        // content scroll/clip unapplied. Apply LayoutView's own native owner
        // once, including the fixed-position exemption in ContainedContentsScroll.
        let mut state = TransformState::new(
            TransformState::kApplyTransformDirection,
            gfx::QuadF::from(rect),
        );
        if !root_box.MapContentsRectToBoxSpace(
            &mut state,
            TransformState::kFlattenTransform,
            self.object,
            VisualRectFlags::default(),
        ) {
            return None;
        }
        state.Flatten();
        let mut rect = state.LastPlanarQuad().BoundingBox();
        // LocalFrameView clipping also applies when CSS overflow propagation
        // leaves LayoutView without a HasClipRelatedProperty bit.
        rect.Intersect(gfx::RectF::from(root_box.OverflowClipRect()));
        (!rect.IsEmpty()).then_some(rect)
    }

    pub fn ClientRects(&self) -> Vec<LayoutRect> {
        layout_fragment_fragment_client_rect_queries::client_rects(self)
    }

    /// LayoutBox::ComputeResourcePriority (layout_box.cc:2158-2188).
    /// The layout viewport and untransformed content box decide priority.
    /// Only LayoutImage caches the result. Non-box observers inherit the
    /// default kNotVisible (image_resource_observer.h:84-88).
    pub fn IsVisibleForResourcePriority(&self) -> bool {
        use crate::internal::{
            layout_replaced::LayoutInputReplaced,
            loader::fetch::resource_priority::VisibilityStatus,
        };
        let _scope = self.output.engine.NativeScrollPassScope();
        let object = self.object as *const LayoutObject;
        let priority = if let Some(image) = unsafe { DynamicTo::<LayoutInputReplaced>(object).as_ref() } {
            image.ComputeResourcePriority()
        } else if let Some(box_) = unsafe { DynamicTo::<LayoutBox>(object).as_ref() } {
            box_.ComputeResourcePriority()
        } else {
            return false;
        };
        priority.visibility == VisibilityStatus::kVisible
    }

    pub fn ScrollRange(&self) -> LayoutScrollRange {
        layout_fragment_layout_metrics::scroll_range(self)
    }
    pub fn NativeOffsetWidth(&self) -> Option<foundation::LayoutUnit> {
        layout_fragment_layout_metrics::native_offset_width(self)
    }
    pub fn Metric(&self, metric: LayoutMetric) -> Option<f64> {
        layout_fragment_layout_metrics::metric(self, metric)
    }
    /// HTMLElement::offsetParent (unclosedOffsetParent): the node id of
    /// LayoutObject::OffsetParent(this), None for null.
    pub fn OffsetParent(&self) -> Option<u64> {
        layout_fragment_layout_metrics::offset_parent(self)
    }
}

/// Minimal source Layout facts consumed by sequential focus navigation.
#[derive(Clone, Copy, Debug)]
pub struct LayoutFocusNavigationFacts {
    pub is_box: bool,
    pub is_canvas: bool,
    pub is_embedded_content: bool,
    pub is_snap_container: bool,
    pub is_table: bool,
    pub is_table_cell: bool,
    pub is_user_scrollable: bool,
    pub is_reading_flow_container: bool,
}
impl LayoutNode<'_> {
    pub fn FocusNavigationFacts(&self) -> LayoutFocusNavigationFacts {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe { DynamicTo::<LayoutBox>(self.object as *const _).as_ref() };
        LayoutFocusNavigationFacts {
            is_box: box_.is_some(),
            is_canvas: self.object.IsCanvas(),
            is_embedded_content: self.object.IsLayoutEmbeddedContent(),
            is_table: self.object.IsTable(),
            is_table_cell: self.object.IsTableCell(),
            is_snap_container: box_
                .is_some_and(|box_| !box_.StyleRef().GetScrollSnapType().is_none),
            is_user_scrollable: box_.is_some_and(|box_| box_.IsUserScrollable()),
            is_reading_flow_container: box_.is_some_and(|box_| box_.IsReadingFlowContainer()),
        }
    }
    pub fn ReadingFlowNodes(&self) -> Vec<u64> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let Some(box_) = (unsafe { DynamicTo::<LayoutBox>(self.object as *const _).as_ref() })
        else {
            return Vec::new();
        };
        box_.ReadingFlowNodes()
            .iter()
            .map(|node| node.Id())
            .collect()
    }
}

mod layout_fragment_grid_focusgroup_cursor;
pub use layout_fragment_grid_focusgroup_cursor::TableFocusgroupCursor;

#[cfg(feature = "translation_in_progress")]
mod editing_bidi_range;
#[cfg(feature = "translation_in_progress")]
pub use editing_bidi_range::EditingBidiRangeAdjustment;

/// Scalar source virtual facts, borrowed from this node's current native owner.
pub struct LayoutHitTestFacts {
    pub image: bool,
    pub svg_image: bool,
    pub box_: bool,
    pub media: bool,
    pub locked_ancestor_preventing_paint: bool,
    pub child_paint_blocked: bool,
    pub direction: foundation::TextDirection,
}
impl LayoutNode<'_> {
    /// Source touch_action_util.cc:14-59 and touch_adjustment.cc:132-136.
    /// These values are read from the same resident ComputedStyle owner.
    pub fn PointerTouchActionFacts(&self) -> (foundation::TouchAction, bool, bool) {
        (
            self.object.StyleRef().EffectiveTouchAction(),
            self.object.StyleRef().AffectedByActive(),
            self.object.StyleRef().AffectedByHover(),
        )
    }
    pub fn PointerHasHorizontallyScrollableAncestor(&self) -> bool {
        let _scope = self.output.engine.NativeScrollPassScope();
        crate::internal::layout_box::LayoutBox::HasHorizontallyScrollableAncestor(
            self.object as *const _ as *mut _,
        )
    }
    pub fn VisibleToHitTesting(&self) -> bool {
        self.object.VisibleToHitTesting()
    }
    pub fn HitTestFacts(&self) -> LayoutHitTestFacts {
        LayoutHitTestFacts {
            image: self.object.IsImage(),
            svg_image: self.object.IsSVGImage(),
            box_: self.object.IsBox(),
            media: self.object.IsMedia(),
            locked_ancestor_preventing_paint: self.object.HasLockedAncestorPreventingPaint(),
            child_paint_blocked: self.object.ChildPaintBlockedByDisplayLock(),
            direction: self.object.StyleRef().Direction(),
        }
    }
    pub fn AbsoluteContentQuadForHitTest(&self) -> gfx::QuadF {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(self.object).as_ref()
        }
        .expect("HitTestResult::ImageRect uses the owning LayoutBox");
        box_.AbsoluteContentQuad(Default::default())
    }
    /// Source LayoutObject::UpdateHitTestResult cc:4440-4448;
    /// LayoutInline cc:834-844 and LayoutView cc:916-932.
    pub fn UpdateHitTestNodeAndPoint(
        &self,
        point: PhysicalOffset,
        document_element: Option<u64>,
    ) -> Option<(u64, PhysicalOffset)> {
        let _scope = self.output.engine.NativeScrollPassScope();
        if self.object.IsLayoutView() {
            let node = document_element?;
            let mut point = point;
            if let Some(object) = self
                .output
                .engine
                .GetLayoutTree()
                .and_then(|tree| tree.GetLayoutObjectForNode(node))
            {
                if let Some(box_) = unsafe {
                    foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(object).as_ref()
                } {
                    point -= box_.PhysicalLocation();
                }
            }
            if self.object.IsScrollContainer() {
                let box_ = unsafe {
                    &*(self.object as *const LayoutObject)
                        .cast::<crate::internal::layout_box::LayoutBox>()
                };
                let scroll = box_.PixelSnappedScrolledContentOffset();
                point += PhysicalOffset::new(
                    foundation::LayoutUnit::from_signed(scroll.x()),
                    foundation::LayoutUnit::from_signed(scroll.y()),
                );
            }
            return Some((node, point));
        }
        // LayoutInline::UpdateHitTestResult reads GetNode; the base reads
        // NodeForHitTest (layout_object.cc:4547-4590).
        let cursor = hit_test::NativeHitTestCursor::ForObject(self.object);
        let node = if self.object.IsLayoutInline() {
            cursor.NodeId()
        } else {
            cursor.NodeForHitTestId()
        }?;
        Some((node, point))
    }
    pub fn IsSelected(&self) -> bool {
        let _scope = self.output.engine.NativeScrollPassScope();
        self.object.IsSelected()
    }
}

impl LayoutNode<'_> {
    pub fn LayoutSelectionRange(&self) -> std::ops::Range<u32> {
        let _scope = self.output.engine.NativeScrollPassScope();
        let text = unsafe {
            foundation::DynamicTo::<crate::internal::layout_text::LayoutText>(self.object).as_ref()
        }
        .expect("touch selected range belongs to LayoutText");
        let editing = self
            .output
            .engine
            .GetLayoutTree()
            .expect("live layout tree")
            .EditingState();
        let range = editing
            .selections
            .layout_selection
            .borrow()
            .TextSelectionRange(text);
        range
    }
    pub fn ImageMapContainer(&self) -> foundation::native_path::ImageMapContainer {
        let _scope = self.output.engine.NativeScrollPassScope();
        let box_ = unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(self.object).as_ref()
        };
        foundation::native_path::ImageMapContainer {
            effective_zoom: self.object.StyleRef().EffectiveZoom(),
            border_box: box_.map(|b| {
                let rect = b.PhysicalBorderBoxRect();
                gfx::RectF::new(
                    gfx::PointF::new(rect.offset.left.ToFloat(), rect.offset.top.ToFloat()),
                    gfx::SizeF::new(rect.size.width.ToFloat(), rect.size.height.ToFloat()),
                )
            }),
        }
    }
}

mod input_control_geometry;

#[cfg(feature = "translation_in_progress")]
mod layout_algo_inline_editing_find_buffer;
#[cfg(feature = "translation_in_progress")]
pub use layout_algo_inline_editing_find_buffer::{
    EditingFindBlockIdentity, EditingFindMapping, EditingFindStyleFacts,
};

mod resize_observer_geometry;

mod range_geometry;

#[cfg(feature = "translation_in_progress")]
mod editing_apply_style_facts;

impl LayoutOutput<'_> {
    pub fn BlockZoomBoundsForNode(self, node: u64) -> Option<(bool, gfx::Rect)> {
        self.engine.BlockZoomBoundsForNode(node)
    }
    pub fn PageScaleGeometry(
        self,
    ) -> Option<crate::engine::scroll::page_scale_geometry::NativePageScaleGeometry> {
        self.engine.PageScaleGeometry()
    }
}

impl<'a> LayoutPaintOutput<'a> {
    /// A changed cc layer invalidates the owning box's paint subsequence,
    /// even if layout and computed style remained identical.
    pub fn SetPaintingLayerNeedsRepaint(&self, node_id: u64) {
        let Some(object) = self.tree.GetLayoutObjectForNode(node_id) else {
            return;
        };
        for cursor in self.PaintCursor().FragmentsForLayoutObject(object) {
            cursor.PaintOccurrence().PaintData().paint.SetPaintingLayerNeedsRepaint();
        }
    }

    /// LayoutObject::CollectOutlineRectsAndAdvance (layout_object.cc:5591-5634).
    /// A decoration-free inline can be culled from the fragment tree. The
    /// inline cursor then visits the actual items of that inline, while the
    /// color still comes from the link's LayoutObject.
    pub fn VisitHighlightFragments(
        &self,
        node_id: u64,
        mut visit: impl FnMut(PaintFragmentCursor<'a>, &StyleComputedStyle),
    ) {
        let Some(object) = self.tree.GetLayoutObjectForNode(node_id) else {
            return;
        };
        let root = self.PaintCursor();
        if object.IsLayoutInline()
            && object.IsInLayoutNGInlineFormattingContext()
            && !object.FragmentItemsContainer().is_null()
        {
            let mut inline = crate::inline_cursor::InlineCursor::default();
            inline.MoveToIncludingCulledInline(object);
            while inline.IsNotNull() {
                if let Some(cursor) = root.ForNativeInlineCursor(&inline) {
                    visit(cursor, object.StyleRef());
                }
                inline.MoveToNextForSameLayoutObject();
            }
        } else {
            for cursor in root.FragmentsForLayoutObject(object) {
                visit(cursor.PaintOccurrence(), object.StyleRef());
            }
        }
    }
}

impl PaintFragmentCursor<'_> {
    /// PhysicalBoxFragment::AddSelfOutlineRects includes anchor ink overflow
    /// even when the author has not set a CSS outline.
    pub fn CollectHighlightRects(self) -> Vec<PhysicalRect> {
        use crate::internal::outline_rect_collector::VectorOutlineRectCollector;
        use layout_style::style::outline_type::OutlineType;
        if let Some(fragment) = self.PaintData().ResidentBoxFragment() {
            let mut collector = VectorOutlineRectCollector::default();
            fragment.AddSelfOutlineRects(
                PhysicalOffset::default(),
                OutlineType::kIncludeBlockInkOverflow,
                &mut collector,
                None,
            );
            return collector.TakeRects().into_iter().collect();
        }
        vec![PhysicalRect {
            offset: PhysicalOffset::default(),
            size: self.Cursor().Size(),
        }]
    }
}
