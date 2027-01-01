#![allow(non_snake_case)]
mod layout_fragment_visual_rect;

pub(crate) mod layout_subtree_root_list;
use layout_subtree_root_list::LayoutSubtreeRootList;
mod frame_view_pending_property_updates;
use frame_view_pending_property_updates::FrameViewPendingPropertyUpdates;

use foundation::graphics_types;
use std::cell::Cell;
use std::ops::{Deref, DerefMut};

use foundation::{AtomicString, CompositingReasons, DynamicTo, GCedHeapHashSet, HeapVector, LayoutUnit, MakeGarbageCollected, Member, OverlayScrollbarClipBehavior, PhysicalOffset, PhysicalRect, PhysicalSize, RuntimeEnabledFeatures, ToFlooredSize, TransformState, Vector, Visitor, WeakHeapHashMap, WeakMember};
use style_values::{EOverflow};
use graphics_types::graphics::visual_rect_flags::VisualRectFlags;
use crate::layout_result::LayoutResult;
use layout_geometry::geometry::logical_size::ToLogicalSize;
use layout_style::style::computed_style::ComputedStyle;

use super::block_node::BlockNode;
use super::constraint_space_builder::ConstraintSpaceBuilder;
use super::layout_block::LayoutBlock;
use super::layout_block_flow::LayoutBlockFlow;
use super::layout_box::LayoutBox;
use super::layout_box_layout::ShouldIncludeScrollbarGutter;
use super::layout_box_model_object::{LayoutBoxModelObject, PaintLayerType};
use super::layout_input_node::MinMaxSizesFloatInput;
use super::layout_invalidation_reason;
use super::layout_object::{
    BoxQuadType, HitTestLocation, HitTestResult, LayoutObject, MarkingBehavior, PositionedState,
};
use super::layout_text::LayoutText;
use super::length_utils::SizeType;
use super::map_coordinates_flags::MapCoordinatesFlags;
use super::scroll_types::{IncludeScrollbarsInRect, ScrollOffset};
use super::scrollbar_mode::mojom::blink::ScrollbarMode;
use super::variable_length_transform_result::VariableLengthTransformResult;

mod layout_invalidation_layout_view_destruction;
use layout_invalidation_layout_view_destruction::LayoutViewWillBeDestroyed;

mod layout_invalidation_layout_view_invalidation;

mod layout_invalidation_layout_view_child_mutation;

mod layout_algo_block_layout_view_root_layout;

mod layout_algo_block_layout_view_block_queries;

mod layout_algo_svg_svg_text_descendant_index;

mod layout_algo_inline_layout_view_variable_length_transform_index;

mod layout_algo_list_layout_view_list_index;

mod layout_fragment_layout_view_geometry;

mod layout_fragment_layout_view_fragment_queries;

mod layout_fragment_layout_view_paint_policy;

mod layout_commit_layout_view_commit;

// The corresponding C++ classes are only forward-declared in layout_view.h.
#[repr(C)]
pub struct HitTestCache {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct LayoutViewTransitionRoot {
    _opaque: [u8; 0],
}

// The source tree supplies declarations but no bodies for these view methods.
unsafe extern "Rust" {
    fn LayoutViewHitTestProvider(
        view: &mut LayoutView,
        location: &HitTestLocation,
        result: &mut HitTestResult,
    ) -> bool;
    fn LayoutViewHitTestNoLifecycleUpdateProvider(
        view: &mut LayoutView,
        location: &HitTestLocation,
        result: &mut HitTestResult,
    ) -> bool;
    fn LayoutViewClearHitTestCacheProvider(view: &mut LayoutView);
    fn LayoutViewUpdateHitTestResultProvider(
        view: &LayoutView,
        result: &mut HitTestResult,
        offset: &PhysicalOffset,
    );
    fn LayoutViewInvalidateLayoutForCounterStyleChangesProvider(view: &mut LayoutView);
    fn LayoutViewInvalidatePaintForViewAndDescendantsProvider(view: &mut LayoutView);
    fn LayoutViewMapAncestorToLocalProvider(
        view: &LayoutView,
        ancestor: *const LayoutBoxModelObject,
        state: &mut TransformState,
        flags: MapCoordinatesFlags,
    );
}

// cpp: layoutng/internal/layout_view.h:45-47
pub type SVGTextDescendantsMap =
    WeakHeapHashMap<LayoutBlock, Member<GCedHeapHashSet<Member<LayoutBox>>>>;

// cpp: layoutng/internal/layout_view.h:407-412
#[derive(Clone, Copy, Debug, Default)]
pub struct CachedScrollDimensions {
    pub width: LayoutUnit,
    pub height: LayoutUnit,
    pub origin: gfx::Point,
    pub offset: ScrollOffset,
}

// cpp: layoutng/internal/layout_view.h:50-68
// cpp: layoutng/internal/layout_view.h:349-434
#[repr(C)]
pub struct LayoutView {
    base_: LayoutBlockFlow,
    layout_subtree_root_list_: LayoutSubtreeRootList,
    frame_view_pending_property_updates_: FrameViewPendingPropertyUpdates,
    // Alias of the Page's canonical FrameSelection/LayoutSelection owner.
    // Replaces source GetFrame()->Selection(); no endpoints are copied.
    editing_selection_: std::rc::Weak<crate::editing_state::LayoutEditingState>,
    pub(crate) registry: Option<std::sync::Arc<crate::layout_registry::LayoutRegistry>>,
    // LocalFrame::GetPage()->GetAutoscrollController(), reached by
    // LayoutObject::WillBeDestroyed (layout_object.cc:4086-4091).
    autoscroll_controller_: Option<
        std::rc::Rc<dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController>,
    >,
    initial_containing_block_resize_handled_list_: Member<GCedHeapHashSet<Member<LayoutObject>>>,
    initial_containing_block_size_for_printing_: PhysicalSize,
    pagination_scale_factor_: f32,
    anonymous_page_objects_: HeapVector<Member<LayoutObject>>,
    layout_counter_count_: Cell<u32>,
    layout_list_item_count_: u32,
    svg_text_descendants_: SVGTextDescendantsMap,
    text_to_variable_length_transform_result_:
        WeakHeapHashMap<LayoutText, VariableLengthTransformResult>,
    hit_test_count_: u32,
    hit_test_cache_hits_: u32,
    hit_test_cache_: Member<HitTestCache>,
    autosize_h_scrollbar_mode_: ScrollbarMode,
    autosize_v_scrollbar_mode_: ScrollbarMode,
    cached_scroll_dimensions_: Option<CachedScrollDimensions>,
    previous_background_rect_: Cell<PhysicalRect>,
    vertical_scrollbar_width_for_viewport_units_: i32,
    horizontal_scrollbar_height_for_viewport_units_: i32,
    // LocalFrameView-owned meaningful-layout state represented on the
    // resident layout root in this assembly.
    visually_non_empty_pixel_count_: u64,
    is_visually_non_empty_: bool,
    contains_annotations_: bool,
    contains_non_scaling_stroke_: bool,
    // LocalFrameView::ScrollableAreas(), weak keys retain original identities.
    scrollbar_activity_queue_: std::rc::Rc<
        std::cell::RefCell<Vec<super::layout_scrollable_area::NativeScrollbarActivity>>,
    >,
    scroll_area_disposals_:
        std::rc::Rc<std::cell::RefCell<Vec<(usize, foundation::CompositorElementId)>>>,
    registered_scrollable_areas_: std::cell::RefCell<
        std::collections::HashMap<
            usize,
            WeakMember<super::layout_scrollable_area::PaintLayerScrollableArea>,
        >,
    >,
    // Blink resolves parts at the changing scrollbar (custom_scrollbar.cc:
    // 86-135). Our Layout/Style handoff indexes just those owners. Keep the
    // old address order for publication without rooting any area here.
    pending_scrollbar_style_areas_: std::cell::RefCell<std::collections::BTreeSet<usize>>,
    // The three pending sets are short-lived and usually empty or tiny.
    // FlatMap retains address order and lets each drain take ownership before
    // invoking callbacks that may queue fresh work.
    // LocalFrameView::pending_snap_updates_, same native area identities.
    pending_snap_updates_: std::cell::RefCell<
        foundation::FlatMap<
            usize,
            Member<super::layout_scrollable_area::PaintLayerScrollableArea>,
        >,
    >,
    pending_perform_snap_: std::cell::RefCell<
        foundation::FlatMap<
            usize,
            Member<super::layout_scrollable_area::PaintLayerScrollableArea>,
        >,
    >,
    // LocalFrameView::pending_sticky_updates_ (core/frame/local_frame_view.h):
    // scroll containers whose consumed sticky descendants need constraints
    // after layout, keyed by the same native area identity.
    pending_sticky_updates_: std::cell::RefCell<
        foundation::FlatMap<
            usize,
            Member<super::layout_scrollable_area::PaintLayerScrollableArea>,
        >,
    >,
    pending_snap_target_notifications_:
        std::cell::RefCell<Vec<super::layout_scrollable_area::NativeLayoutSnapPlan>>,
    // LocalFrameView::background_attachment_fixed_objects_
    // (core/frame/local_frame_view.h), keyed by the retained LayoutObject
    // identity; maintained by LayoutObject::SetIsBackgroundAttachmentFixedObject.
    background_attachment_fixed_objects_:
        std::cell::RefCell<std::collections::HashMap<usize, Member<LayoutObject>>>,
    // LocalFrameView::scroll_event_queue_ (core/frame/local_frame_view.h):
    // the scrollers whose offset a clamping or anchoring update changed
    // (LocalFrameView::SetNeedsEnqueueScrollEvent), named by their node id,
    // each with its offset before the first queued change. The Page takes
    // them after layout and enqueues the scroll events of those whose offset
    // still differs (LocalFrameView::EnqueueScrollEvents ->
    // ScrollableArea::EnqueueScrollEventIfNeeded).
    scroll_event_queue_: std::cell::RefCell<Vec<(u64, ScrollOffset)>>,
    // EventHandler::ScheduleCursorUpdate requests (event_handler.cc:2391-2399)
    // from LayoutObject::StyleWillChange when an object's cursor changed
    // (layout_object.cc:3417-3424), counted so the local root's cursor
    // update re-selects the cursor only after one.
    cursor_style_generation_: Cell<u64>,
    // The areas whose offset PaintLayerScrollableArea::UpdateScrollOffset
    // changed since the Page last took them, by scroll element id. Blink's
    // UpdateScrollOffset calls ScrollingCoordinator::
    // UpdateCompositorScrollOffset in the same call (paint_layer_scrollable_
    // area.cc:478-482), which writes the main cc ScrollTree at once
    // (PaintArtifactCompositor::DirectlySetScrollOffset). Layout sits below
    // Layerize, so the area names itself here and the Page, the
    // ScrollingCoordinator's owner, forwards it as soon as the Layout call
    // that moved the area returns (`TakeCompositorScrollOffsetUpdates`).
    compositor_scroll_offset_queue_: std::cell::RefCell<Vec<foundation::CompositorElementId>>,
    // Document::documentElement() as of the last Document::AttachLayoutTree
    // (the DOM's LayoutTreeBuilder records it with the view it attaches),
    // so readers outside a Document lease (compositor scroll commits,
    // programmatic scroll offsets) can recognise the document element's box,
    // the LayoutView's child whose scroll APIs reach the view's own
    // PaintLayerScrollableArea (LocalFrameView::LayoutViewport). Identity
    // only; the node itself is read through the lease.
    document_element_: Cell<Option<dom_node::Node>>,
    // Rechrom-only: bumped by LayoutObjectChildList whenever an object is
    // inserted into or removed from this view's tree (and so before any
    // rooted object is destroyed: LayoutObject::WillBeDestroyed -> Remove()).
    // Chromium has no document-order object index; per-object lists it does
    // keep on LocalFrameView drop their entry in WillBeDestroyed /
    // WillBeRemovedFromTree (layout_object.cc:4072-4126,4199-4235). The
    // layout boundary cache keys its LayoutObject index on this version, so a
    // removal it was not told about (anonymous wrapper cleanup on SetStyle,
    // UpdateFromElement, child normalization) rebuilds the index from the
    // live tree instead of reading a destroyed object.
    layout_tree_topology_version_: Cell<u64>,
}

// cpp: layoutng/internal/layout_view.h:437-442
impl foundation::DowncastFrom<LayoutObject> for LayoutView {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsLayoutView()
    }
}

impl foundation::DowncastFrom<LayoutBox> for LayoutView {
    fn AllowFrom(box_: &LayoutBox) -> bool {
        box_.IsLayoutView()
    }
}

const _: () = assert!(std::mem::offset_of!(LayoutView, base_) == 0);

impl Deref for LayoutView {
    type Target = LayoutBlockFlow;
    fn deref(&self) -> &Self::Target {
        &self.base_
    }
}

impl DerefMut for LayoutView {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base_
    }
}

impl LayoutView {
    // cpp: layoutng/internal/layout_view_layout.cc:22-33
    pub fn new(input_root: Option<dom_node::Node>) -> Self {
        // The LayoutView is created for the Document node (layout_view.cc);
        // outside a Document lease (DOM-free layout) it has none.
        let mut view = Self {
            base_: LayoutBlockFlow::new(input_root),
            frame_view_pending_property_updates_: Default::default(),
            editing_selection_: Default::default(),
            registry: None,
            autoscroll_controller_: None,
            initial_containing_block_resize_handled_list_: Member::default(),
            initial_containing_block_size_for_printing_: PhysicalSize::default(),
            pagination_scale_factor_: 1.0,
            anonymous_page_objects_: HeapVector::default(),
            layout_counter_count_: Cell::new(0),
            layout_list_item_count_: 0,
            svg_text_descendants_: SVGTextDescendantsMap::default(),
            text_to_variable_length_transform_result_: WeakHeapHashMap::default(),
            hit_test_count_: 0,
            hit_test_cache_hits_: 0,
            hit_test_cache_: Member::default(),
            autosize_h_scrollbar_mode_: ScrollbarMode::kAuto,
            autosize_v_scrollbar_mode_: ScrollbarMode::kAuto,
            cached_scroll_dimensions_: None,
            previous_background_rect_: Cell::new(PhysicalRect::default()),
            vertical_scrollbar_width_for_viewport_units_: 0,
            horizontal_scrollbar_height_for_viewport_units_: 0,
            visually_non_empty_pixel_count_: 0,
            is_visually_non_empty_: false,
            contains_annotations_: false,
            contains_non_scaling_stroke_: false,
            registered_scrollable_areas_: Default::default(),
            pending_scrollbar_style_areas_: Default::default(),
            scroll_area_disposals_: Default::default(),
            scrollbar_activity_queue_: Default::default(),
            pending_snap_updates_: Default::default(),
            pending_perform_snap_: Default::default(),
            layout_subtree_root_list_: Default::default(),
            pending_sticky_updates_: Default::default(),
            pending_snap_target_notifications_: Default::default(),
            background_attachment_fixed_objects_: Default::default(),
            scroll_event_queue_: Default::default(),
            cursor_style_generation_: Cell::new(0),
            compositor_scroll_offset_queue_: Default::default(),
            document_element_: Cell::new(None),
            layout_tree_topology_version_: Cell::new(0),
        };
        view.SetRuntimeClass(super::layout_object::LayoutObjectClass::View);
        view.SetInline(false);
        view.SetIntrinsicLogicalWidthsDirty(MarkingBehavior::kMarkOnlyThis);
        view.SetPositionState(PositionedState::kIsOutOfFlowPositioned);
        // Rechrom's LayoutView is the root of one independent Page domain.
        // Chromium's GlobalRootScrollerController sets these bits on the
        // selected root before PrePaint; keep that state on the same native
        // LayoutObject owner so Paint exports kRootScroller without guessing.
        view.SetIsEffectiveRootScroller(true);
        view.SetIsGlobalRootScroller(true);
        view
    }

    /// Rechrom-only: the version of this view's object topology (see
    /// `layout_tree_topology_version_`).
    pub fn LayoutTreeTopologyVersion(&self) -> u64 {
        self.layout_tree_topology_version_.get()
    }

    /// Rechrom-only: an object was inserted into or removed from this view's
    /// tree (LayoutObjectChildList::InsertChildNode / RemoveChildNode).
    pub fn DidChangeLayoutTreeTopology(&self) {
        self.layout_tree_topology_version_
            .set(self.layout_tree_topology_version_.get().wrapping_add(1));
    }

    /// Record Document::documentElement() for this attach (see
    /// `document_element_`).
    pub fn SetDocumentElementNode(&self, element: Option<dom_node::Node>) {
        self.document_element_.set(element);
    }

    /// Document::documentElement() as of the last attach, readable without
    /// a Document lease.
    pub fn DocumentElementNode(&self) -> Option<dom_node::Node> {
        self.document_element_.get()
    }

    /// `GetDocument().documentElement()->GetLayoutObject()` when it is a
    /// child of this view: the html box, normally the first child, or a
    /// top-layer child when it is fullscreen. Readable without a lease.
    pub fn DocumentElementBox(&self) -> *mut LayoutObject {
        let Some(element) = self.DocumentElementNode() else {
            return std::ptr::null_mut();
        };
        let mut child = self.SlowFirstChild();
        while let Some(current) = unsafe { child.as_ref() } {
            if current.DOMNodeHandle() == Some(element) {
                return child;
            }
            child = current.NextSibling();
        }
        std::ptr::null_mut()
    }

    pub fn Geometry(&self) -> &layout_geometry::LayoutGeometry {
        static EMPTY: layout_geometry::LayoutGeometry = layout_geometry::LayoutGeometry {
            shape_coverage: None,
            path_measure: None,
        };
        self.registry.as_ref().map_or(&EMPTY, |registry| &registry.geometry)
    }

    pub(crate) fn BindEditingSelection(
        &mut self,
        owner: &std::rc::Rc<crate::editing_state::LayoutEditingState>,
    ) {
        self.editing_selection_ = std::rc::Rc::downgrade(owner);
    }
    pub(crate) fn BindAutoscrollController(
        &mut self,
        controller: Option<
            std::rc::Rc<dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController>,
        >,
    ) {
        self.autoscroll_controller_ = controller;
    }
    /// LocalFrame::GetPage()->GetAutoscrollController(), when the embedding
    /// installed one.
    pub fn AutoscrollController(
        &self,
    ) -> Option<&dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController> {
        self.autoscroll_controller_.as_deref()
    }
    pub fn EditingSelection(&self) -> std::rc::Rc<crate::editing_state::LayoutEditingState> {
        self.editing_selection_
            .upgrade()
            .expect("same FrameSelection retained by resident tree")
    }

    // cpp: layoutng/internal/layout_view_layout.cc:36-42
    pub fn Trace(&self, visitor: &mut Visitor) {
        self.frame_view_pending_property_updates_.Trace(visitor);
        visitor.Trace(&self.anonymous_page_objects_);
        for area in self.registered_scrollable_areas_.borrow().values() {
            visitor.Trace(area);
        }
        self.layout_subtree_root_list_.Trace(visitor);
        visitor.Trace(&self.svg_text_descendants_);
        visitor.Trace(&self.text_to_variable_length_transform_result_);
        visitor.Trace(&self.initial_containing_block_resize_handled_list_);
        for area in self.pending_snap_updates_.borrow().values() {
            visitor.Trace(area);
        }
        for area in self.pending_perform_snap_.borrow().values() {
            visitor.Trace(area);
        }
        for area in self.pending_sticky_updates_.borrow().values() {
            visitor.Trace(area);
        }
        for object in self.background_attachment_fixed_objects_.borrow().values() {
            visitor.Trace(object);
        }
        self.base_.Trace(visitor);
    }

    // Source: LocalFrameView::AddBackgroundAttachmentFixedObject /
    // RemoveBackgroundAttachmentFixedObject (core/frame/local_frame_view.cc).
    pub fn AddBackgroundAttachmentFixedObject(&self, object: &LayoutObject) {
        let pointer = object as *const LayoutObject as *mut LayoutObject;
        self.background_attachment_fixed_objects_
            .borrow_mut()
            .insert(pointer as usize, Member::from_ptr(pointer));
    }

    pub fn RemoveBackgroundAttachmentFixedObject(&self, object: &LayoutObject) {
        self.background_attachment_fixed_objects_
            .borrow_mut()
            .remove(&(object as *const LayoutObject as usize));
    }

    /// Source: LocalFrameView::RequiresMainThreadScrollingForBackgroundAttachmentFixed
    /// (core/frame/local_frame_view.cc:1504-1527), read live from the
    /// view-owned fixed-background object set when PrePaint asks for it.
    pub fn RequiresMainThreadScrollingForBackgroundAttachmentFixed(&self) -> bool {
        self.background_attachment_fixed_objects_
            .borrow()
            .values()
            .any(|object| {
                let object = unsafe { &*object.Get() };
                debug_assert!(object.IsBackgroundAttachmentFixedObject());
                let model = DynamicTo::<LayoutBoxModelObject>(object as *const LayoutObject);
                debug_assert!(!model.is_null());
                debug_assert!(!unsafe { &*model }.BackgroundTransfersToViewDefault());
                if object.IsLayoutView()
                    && object.GetBackgroundPaintLocation()
                        == super::layout_object::kBackgroundPaintInBorderBoxSpace
                {
                    return false;
                }
                !object.CanCompositeBackgroundAttachmentFixed()
            })
    }

    // cpp: layoutng/internal/layout_view_layout.cc:194-202
    pub fn WillBeDestroyed(&mut self) {
        LayoutViewWillBeDestroyed(self)
    }

    // cpp: core/frame/local_frame_view.h:1426-1435
    pub fn IncrementVisuallyNonEmptyPixelCount(&mut self, size: &gfx::Size) {
        if self.is_visually_non_empty_ {
            return;
        }
        self.visually_non_empty_pixel_count_ = self
            .visually_non_empty_pixel_count_
            .wrapping_add(size.Area64());
        if self.visually_non_empty_pixel_count_ > 32 * 32 {
            self.is_visually_non_empty_ = true;
        }
    }

    pub fn VisuallyNonEmptyPixelCount(&self) -> u64 {
        self.visually_non_empty_pixel_count_
    }

    pub fn IsVisuallyNonEmpty(&self) -> bool {
        self.is_visually_non_empty_
    }

    // cpp: layoutng/internal/layout_view.h:102-115
    pub fn GetName(&self) -> &'static str {
        self.CheckIsNotDestroyed();
        "LayoutView"
    }
    pub fn IsLayoutView(&self) -> bool {
        self.CheckIsNotDestroyed();
        true
    }
    // cpp: layoutng/internal/layout_view.h:437-442
    pub fn AllowFromLayoutObject(object: &LayoutObject) -> bool {
        object.IsLayoutView()
    }
}

impl LayoutView {
    // LocalFrameView::AddPendingSnapUpdate/RemovePendingSnapUpdate, cc:5764-5776.
    pub(crate) fn AddPendingSnapUpdate(
        &self,
        area: *mut super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.pending_snap_updates_
            .borrow_mut()
            .insert(area as usize, Member::from_ptr(area));
    }
    pub(crate) fn RemovePendingSnapUpdate(
        &self,
        area: *mut super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.pending_snap_updates_
            .borrow_mut()
            .remove(&(area as usize));
        self.pending_perform_snap_
            .borrow_mut()
            .remove(&(area as usize));
    }
    // LocalFrameView::ExecutePendingSnapUpdates, cc:5778-5801. Performing the
    // selected post-layout scroll is a separate programmatic-animator stage.
    pub(crate) fn ExecutePendingSnapDataUpdates(&self) {
        let pending = std::mem::take(&mut *self.pending_snap_updates_.borrow_mut());
        for (_, area) in pending {
            let Some(owner) = (unsafe { area.Get().as_mut() }) else {
                continue;
            };
            if owner.HasBeenDisposed() {
                continue;
            }
            let changed = owner
                .UpdateSnapContainerData()
                .expect("native snap-area geometry owner required");
            if let Some(notification) = owner.TakeSnapTargetRemovalNotification() {
                self.pending_snap_target_notifications_
                    .borrow_mut()
                    .push(notification);
            }
            if changed {
                self.pending_perform_snap_
                    .borrow_mut()
                    .insert(area.Get() as usize, area);
            }
        }
    }
}

impl LayoutView {
    // LocalFrameView::AddPendingStickyUpdate/RemovePendingStickyUpdate,
    // core/frame/local_frame_view.cc:5542-5556.
    pub(crate) fn AddPendingStickyUpdate(
        &self,
        area: *mut super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.pending_sticky_updates_
            .borrow_mut()
            .insert(area as usize, Member::from_ptr(area));
    }
    pub(crate) fn RemovePendingStickyUpdate(
        &self,
        area: *mut super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.pending_sticky_updates_
            .borrow_mut()
            .remove(&(area as usize));
    }
    // LocalFrameView::HasPendingStickyUpdate, local_frame_view.cc:5557-5563.
    pub(crate) fn HasPendingStickyUpdate(
        &self,
        area: &super::layout_scrollable_area::PaintLayerScrollableArea,
    ) -> bool {
        self.pending_sticky_updates_
            .borrow()
            .contains_key(&(std::ptr::from_ref(area) as usize))
    }

    // LocalFrameView's pending_sticky_updates_ is non-empty.
    pub(crate) fn HasPendingStickyUpdates(&self) -> bool {
        !self.pending_sticky_updates_.borrow().is_empty()
    }
    // LocalFrameView::ExecutePendingStickyUpdates, cc:5566-5578, run from
    // PerformPostLayoutTasks (cc:1916). Iteration order of the areas does not
    // matter: sticky objects are contained within each scrollable area.
    pub(crate) fn ExecutePendingStickyUpdates(&self) {
        let pending = std::mem::take(&mut *self.pending_sticky_updates_.borrow_mut());
        for (_, area) in pending {
            let Some(owner) = (unsafe { area.Get().as_ref() }) else {
                continue;
            };
            if owner.HasBeenDisposed() {
                continue;
            }
            owner.UpdateAllStickyConstraints();
        }
    }
}

impl LayoutView {
    pub(crate) fn PendingPostLayoutSnapTargets(
        &self,
    ) -> Vec<super::layout_scrollable_area::NativePendingSnapTarget> {
        self.pending_perform_snap_
            .borrow()
            .values()
            .filter_map(|area| {
                let area = unsafe { area.Get().as_ref()? };
                (!area.HasBeenDisposed()).then(|| area.PendingSnapTarget())
            })
            .collect()
    }
    // LocalFrameView::ExecutePendingSnapUpdates, cc:5780-5808. Animator facts
    // belong to the same source owner, supplied before consuming this queue.
    pub(crate) fn ResolvePendingPostLayoutSnaps(
        &self,
        animation_states: &[super::layout_scrollable_area::NativeSnapAnimationState],
        should_defer_layout_snap: bool,
    ) -> Vec<super::layout_scrollable_area::NativeLayoutSnapPlan> {
        let pending = std::mem::take(&mut *self.pending_perform_snap_.borrow_mut());
        let mut plans = std::mem::take(&mut *self.pending_snap_target_notifications_.borrow_mut());
        for (_, area) in pending {
            let Some(owner) = (unsafe { area.Get().as_mut() }) else {
                continue;
            };
            if owner.HasBeenDisposed() {
                continue;
            }
            let state = *animation_states
                .iter()
                .find(|state| state.scroll_element_id == owner.GetScrollElementId())
                .expect("every queued native snap owner requires its live animator state");
            if state.has_running_animation {
                self.AddPendingSnapUpdate(area.Get());
            } else if should_defer_layout_snap {
                self.pending_perform_snap_
                    .borrow_mut()
                    .insert(area.Get() as usize, area);
            } else {
                plans.push(owner.PlanSnapAfterLayout(state));
            }
        }
        plans
    }
}

impl LayoutView {
    // LocalFrameView.cc AddScrollableArea/RemoveScrollableArea: membership is
    // produced at native area creation/disposal, never inferred by a tree walk.
    pub fn RegisterScrollableArea(
        &self,
        area: *mut super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.registered_scrollable_areas_
            .borrow_mut()
            .insert(area as usize, WeakMember::from_ptr(area));
    }
    pub fn UnregisterScrollableArea(
        &self,
        area: *const super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.pending_scrollbar_style_areas_.borrow_mut().remove(&(area as usize));
        if self
            .registered_scrollable_areas_
            .borrow_mut()
            .remove(&(area as usize))
            .is_some()
        {
            let element = unsafe { &*area }.GetScrollElementId();
            self.scroll_area_disposals_
                .borrow_mut()
                .push((area as usize, element));
        }
    }
    pub(crate) fn ScrollAreaDisposalQueue(
        &self,
    ) -> std::rc::Rc<std::cell::RefCell<Vec<(usize, foundation::CompositorElementId)>>> {
        self.scroll_area_disposals_.clone()
    }
    pub(crate) fn SetNeedsScrollbarStyleUpdate(
        &self,
        area: &super::layout_scrollable_area::PaintLayerScrollableArea,
    ) {
        self.pending_scrollbar_style_areas_.borrow_mut().insert(area as *const _ as usize);
    }
    // LocalFrameView::AddScrollableArea / RemoveScrollableArea
    // (local_frame_view.cc:3946-3959). Resolve an identity only through the
    // live weak registry, including when Style returns a previously read request.
    pub(crate) fn RegisteredScrollableArea(
        &self,
        identity: usize,
    ) -> Option<foundation::Persistent<super::layout_scrollable_area::PaintLayerScrollableArea>> {
        let area = self.registered_scrollable_areas_.borrow().get(&identity)?.Get();
        (!area.is_null()).then(|| foundation::Persistent::from_ptr(area))
    }
    pub(crate) fn PendingScrollbarStyleAreas(
        &self,
    ) -> Vec<foundation::Persistent<super::layout_scrollable_area::PaintLayerScrollableArea>> {
        let mut areas = Vec::new();
        // Reading a request does not consume it. Failed resolution, or a
        // second slot on the same area, must survive until publication.
        self.pending_scrollbar_style_areas_.borrow_mut().retain(|&identity| {
            let Some(owner) = self.RegisteredScrollableArea(identity) else {
                return false;
            };
            let area = unsafe { &*owner.Get() };
            if area.HasBeenDisposed() || !area.HasPendingScrollbarStyleUpdate() {
                return false;
            }
            areas.push(owner);
            true
        });
        areas
    }
    pub fn RegisteredScrollableAreas(
        &self,
    ) -> Vec<foundation::Persistent<super::layout_scrollable_area::PaintLayerScrollableArea>> {
        // Registration and disposal stay O(1) on average. Only the consumer
        // requesting a snapshot needs the stable order of live areas.
        let mut areas: Vec<_> = self.registered_scrollable_areas_
            .borrow()
            .values()
            .filter_map(|area| {
                let pointer = area.Get();
                (!pointer.is_null()).then(|| foundation::Persistent::from_ptr(pointer))
            })
            .collect();
        areas.sort_unstable_by_key(|area| area.Get() as usize);
        areas
    }
}

impl LayoutView {
    /// LocalFrameView::SetNeedsEnqueueScrollEvent
    /// (core/frame/local_frame_view.cc): a clamping or anchoring offset
    /// change of the scroller over `node_id` fires its scroll event at the
    /// next lifecycle, not now. `before` is the offset the change replaced;
    /// the first one queued is kept.
    pub(crate) fn SetNeedsEnqueueScrollEvent(&self, node_id: u64, before: ScrollOffset) {
        let mut queue = self.scroll_event_queue_.borrow_mut();
        if !queue.iter().any(|(id, _)| *id == node_id) {
            queue.push((node_id, before));
        }
    }
    /// LayoutObject::StyleWillChange's frame->LocalFrameRoot().GetEventHandler()
    /// .ScheduleCursorUpdate() (layout_object.cc:3417-3424).
    pub(crate) fn ScheduleCursorUpdate(&self) {
        self.cursor_style_generation_.set(self.cursor_style_generation_.get().wrapping_add(1));
    }
    /// The number of cursor update requests so far.
    pub(crate) fn CursorStyleGeneration(&self) -> u64 {
        self.cursor_style_generation_.get()
    }
    /// LocalFrameView::EnqueueScrollEvents: the queued scrollers with their
    /// offsets before the queued changes, handed to the Page once.
    pub(crate) fn TakeScrollEventQueue(&self) -> Vec<(u64, ScrollOffset)> {
        std::mem::take(&mut *self.scroll_event_queue_.borrow_mut())
    }
    /// ScrollingCoordinator::UpdateCompositorScrollOffset's request
    /// (paint_layer_scrollable_area.cc:478-482): the area with scroll element
    /// `element` moved; the Page writes its ScrollPosition into the main cc
    /// ScrollTree as soon as the Layout call returns.
    pub(crate) fn SetNeedsCompositorScrollOffsetUpdate(
        &self,
        element: foundation::CompositorElementId,
    ) {
        let mut queue = self.compositor_scroll_offset_queue_.borrow_mut();
        if !queue.contains(&element) {
            queue.push(element);
        }
    }
    /// The areas queued by `SetNeedsCompositorScrollOffsetUpdate`, once.
    pub(crate) fn TakeCompositorScrollOffsetQueue(&self) -> Vec<foundation::CompositorElementId> {
        std::mem::take(&mut *self.compositor_scroll_offset_queue_.borrow_mut())
    }
    pub(crate) fn ScrollbarActivityQueue(
        &self,
    ) -> std::rc::Rc<std::cell::RefCell<Vec<super::layout_scrollable_area::NativeScrollbarActivity>>>
    {
        self.scrollbar_activity_queue_.clone()
    }
}
