#![allow(non_snake_case)]

use foundation::{DynamicTo, InitStringStatics, LayoutHeapScope, PrepareLayoutHeapForPointerQueries, UnsupportedLayout};
use foundation::{Length};
use crate::fragment_tree::LayoutResultHandle;
use crate::layout_result::EStatus;
use std::{collections::HashSet, rc::Rc, sync::Arc};

use crate::editing_state::LayoutEditingState;
use crate::internal::layout_object_builder::LayoutObjectTree;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

use crate::internal::block_node::BlockNode;
use crate::internal::boundary::layout_boundary::{
    RefreshCompatibleNodeInputCache, RefreshCompatiblePaintCache,
};
use crate::internal::layout_algorithm_set::LayoutAlgorithmSet;
use crate::internal::layout_block_flow::LayoutBlockFlow;
use crate::internal::layout_box::LayoutBox;
use crate::internal::layout_input::{FrameLayoutState, Offset};
use crate::internal::layout_invalidation_reason::kFontsChanged;
use crate::internal::layout_object::LayoutObject;
use crate::internal::layout_object_factory_set::LayoutObjectFactorySet;
use crate::internal::layout_pass_scope::{LayoutObjectFactoryScope, LayoutPassScope};
use crate::internal::layout_text::LayoutText;
use crate::internal::scroll_anchor::ScrollAnchoringAdjustmentScope;
use crate::internal::text_overflow_post_layout_snapshot::UpdateTextOverflowPostLayoutSnapshots;
use crate::layout_registry::LayoutRegistry;


mod layout_invalidation_tree_facts;
use layout_invalidation_tree_facts::{collect_layout_tree_facts, LayoutTreeFacts};

mod layout_tree_update;
pub use layout_tree_update::{LayoutTreeBuilder, LayoutTreeUpdate};
// The sequence-scoped `&dom_node::Document` lease the Layout doors, Paint
// and the synchronous readers open (LayoutObject::GetNode reads through it).
pub mod document_lease;
pub use document_lease::{
    DocumentLease, DocumentLifecycle, HasDocumentLease, HeldDocumentLease, LayoutDocument,
    LifecycleState,
};
// `impl LayoutEngine` families, grouped like the facade's `layout::views`.
// A child of this module so the families keep access to the engine's private
// state; the crate root re-exports it as `crate::engine`.
pub mod engine;
pub use self::engine::form_control::input_control_platform::FormControlMutation;
pub use self::engine::scroll::scroll_anchor_suppression::SuppressScrollAnchorScope;
pub use self::engine::selection::document_markers::DocumentMarkerInvalidationType;

mod layout_output;
pub use crate::internal::pagination_utils::PrintPageDescription;
#[cfg(feature = "translation_in_progress")]
pub use layout_output::EditingBidiRangeAdjustment;
pub use layout_output::EditingInlineContentsBlockIdentity;
pub(crate) use layout_output::LayoutPaintState;
#[cfg(feature = "translation_in_progress")]
pub use layout_output::{
    EditingAnonymousPlaceholderFacts, EditingBackwardsTextFacts, EditingBlockFlowPlaceholderFacts,
    EditingMovePageFacts, EditingParagraphLayoutFacts, EditingParagraphTextFacts,
    EditingTextIteratorObjectFacts, InnerTextLayoutFacts,
};
#[cfg(feature = "translation_in_progress")]
pub use layout_output::{
    EditingCaretDirections, EditingLinePositionResult, VisualCaretMoveDirection,
    VisualCaretMoveResult,
};
#[cfg(feature = "translation_in_progress")]
pub use layout_output::{EditingTextIteratorBehavior, EditingTextRun, EditingTextRunCursor};
pub use layout_output::{
    FragmentCursor, LayoutFocusNavigationFacts, LayoutHitTestFacts, LayoutMetric, LayoutNode,
    LayoutGeometry, LayoutOutput, LayoutRect, LayoutScrollRange, NativeHitTestChildren, NativeHitTestCursor,
    NativeHitTestInlineItem, NativeHitTestInlineItems, NativeHitTestTarget, PaintFragmentCursor,
    FragmentFacts, FragmentId, FragmentPaintAccess, FragmentQueries, FragmentWalk, PaintFragmentChildren, PaintFragmentLease, PaintFragmentView, PaintLayerClipGeometry, PaintLayoutObjectIdentity,
    PaintObjectFragmentCursors, TableFocusgroupCursor,
};
pub use layout_output::{
    MathMLOperatorGlyphRuns,
};

// Rust panic payloads retain the two standard C++ failure categories emitted
// by this entry point; unsupported modules use foundation::UnsupportedLayout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutEngineError {
    InvalidArgument(&'static str),
    RuntimeError(&'static str),
}

mod fragmentation;
pub use fragmentation::FragmentainerPass;
mod queries;
pub use queries::{ILayoutIntersectionEngine, LayoutRead, LayoutWrite, NativeIntersectionFrames, NativeIntersectionRoot};
pub use engine::pointer::queries::ILayoutPointerEngine;
pub use engine::selection::queries::ILayoutSelectionEngine;
pub use engine::scroll::queries::{ILayoutScrollEngine, IScrollMarkerEngine, IScrollTimelineEngine};
mod paint;
pub use paint::{
    ILayoutPaintEngine, LayoutPaintPass,
    ILayoutPublicationEngine, LayoutPublication,
    AnimatedPaintInputs, IRetainedPaintEngine, RetainedPaintInputs,
    IScrollPaintPropertyEngine, ScrollPaintUpdate, ScrollPaintMode,
    PublishLayoutResult,
};
mod layout_fragment_layout_paint_output;
mod layout_fragment_sticky_layout_commit;
mod layout_invalidation_constraint_equivalence;
use layout_invalidation_constraint_equivalence::{SameImageCatalogGeometry, SameShapeImageCatalog};
mod counters_attachment_context;
mod layout_invalidation_engine_mutation;
mod layout_commit_engine_paint_commit;
mod layout_commit_container_query_sizes;
mod layout_commit_engine_layout_publish;
mod layout_reuse_engine_output_reuse;
/// Native invalidation outcome of HTMLMediaElement::UpdateLayoutObject.
/// Page routes its existing lifecycle wake from this scalar; it does not infer
/// geometry dirtiness from DOM media flags or force a second layout algorithm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoLayoutUpdate {
    pub needs_layout: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HTMLImageResourceUpdate {
    pub needs_layout: bool,
}

// cpp: layoutng/layout_engine.h:19-31
/// Frame state, resource updates and side-engine commands, independent of attachment.
pub enum LayoutMutation<'a> {
    /// LocalFrameView::SetLayoutSizeInternal (core/frame/local_frame_view.cc:
    /// 4075-4085), reached from LocalFrameView::Resize for the local root
    /// and LayoutEmbeddedContent::UpdateGeometry -> FrameView::SetFrameRect
    /// for a child frame: the initial containing block's size and the
    /// frame's viewport facts. Rejected when unchanged; otherwise the
    /// LayoutView needs layout (Document::LayoutViewportWasResized).
    SetLayoutSize {
        available_size: crate::internal::layout_input::Size,
        viewport: Option<crate::internal::layout_input::ViewportGeometry>,
    },
    /// Page::SetDeviceScaleFactor / Settings changes fanned out over every
    /// frame of the Page (page.cc, Page::SettingsChanged -> each LocalFrame):
    /// the page-level environment, shared by one `Arc` per Page. A
    /// pointer-equal environment is rejected without a field comparison.
    SetFrameEnvironment(Arc<crate::internal::layout_input::FrameEnvironment>),
    /// LocalFrameView::ForceLayoutForPagination / DestroyPaginationLayout.
    /// The sheet and printer geometry belong to just the printed frame.
    /// Other frames can use print media with their ordinary viewport.
    SetPrintParams(Option<crate::internal::layout_input::PrintParams>),
    /// Page selectors and inherited values can change independently of
    /// the display and geometry of any element in the document.
    PageStyleChanged,
    /// Document::SetCompatibilityMode (core/dom/document.cc), sent by the
    /// DOM at its layout-tree update (`DOMLayoutMutations::
    /// UpdateLayoutTree`); Layout rejects an unchanged mode.
    CompatibilityModeChanged(crate::internal::layout_input::CompatibilityMode),
    /// Fullscreen::FullscreenElementChanged (core/fullscreen/fullscreen.cc):
    /// whether a fullscreen element other than the document element now
    /// blocks LayoutView user scrolling
    /// (PaintLayerScrollableArea::UserInputScrollable).
    FullscreenElementChanged { blocks_layout_view_scroll: bool },
    /// ImageResourceContent::NotifyObservers -> LayoutObject::ImageChanged
    /// (core/loader/resource/image_resource_content.cc,
    /// core/layout/layout_image.cc): the frame's image catalog took a new
    /// generation. The clients whose entry changed are invalidated.
    ImagesChanged(Arc<[crate::internal::layout_input::PaintImage]>),
    /// LocalFrameView::SetBaseBackgroundColor (core/frame/local_frame_view.cc,
    /// WebViewImpl::SetBaseBackgroundColor): this frame view's backdrop the
    /// painters read (BaseBackgroundColor / ShouldPaintBaseBackgroundColor;
    /// a child frame's is not painted unless its color-scheme backdrop
    /// applies). The resident result takes it in place; only the root
    /// background repaints.
    SetBaseBackgroundColor(crate::internal::layout_input::BaseBackgroundFacts),
    /// HTMLCanvasElement::DidDraw -> LayoutHTMLCanvas::InvalidatePaint
    /// (core/html/canvas/html_canvas_element.cc, core/layout/
    /// layout_html_canvas.cc:99-112): the canvas front buffers took a new
    /// generation.
    CanvasesChanged(
        Arc<[paint_input_types::paint_resources::CanvasPaintResource]>,
    ),
    /// FontCache / FontFaceCache changed the face catalog the shaping cache
    /// resolves against (FontCache::Invalidate, CSSFontSelector::
    /// FontsNeedUpdate -> Document::FontsNeedUpdate): Layout reads the
    /// current catalog from its own FontEngineHandle (the one
    /// `SetFrameEnvironment` installed); nobody copies it in. Rejected when
    /// the catalog is unchanged or no handle is installed.
    FontCatalogChanged,
    /// SVGImage::SetContainerSize / SVGImageForContainer
    /// (core/svg/graphics/svg_image.cc, svg_image_for_container.cc): the
    /// container viewport an isolated SVG image document's root lays out
    /// into. Ordinary documents never send it (None). Rejected when
    /// unchanged; otherwise the root LayoutSVGRoot is re-sized and the
    /// LayoutView needs layout.
    SetDocumentImageContainer(Option<crate::internal::layout_input::DocumentImageContainer>),
    /// ViewPainter::ShouldApplyRootBackgroundBehavior(document)
    /// (core/paint/view_painter.cc:461-463): a fact of the Document's class,
    /// fixed when the Document is created (DocumentInit). HTML and XHTML
    /// documents transfer the root/body background to the LayoutView; an
    /// isolated SVG image document paints its root background locally
    /// (`false`). Rejected when unchanged.
    SetRootBackgroundBehavior(bool),
    /// A contextual platform fallback association changed while the primary
    /// font catalog and every element's ComputedStyle binding stayed stable.
    /// Layout invalidates shaped text on its resident objects in place.
    FontFallbackChanged,
    /// Font responses completed after a layout pass (FontFaceSet load
    /// completion -> LayoutView::InvalidateSubtreeLayoutForFontUpdates,
    /// core/layout/layout_view.cc). The current result stops being current;
    /// the next layout rebinds the resident fonts and reuses what it can.
    InvalidateLayoutForFontUpdates,
    PaintStyle {
        node_id: u64,
        style: &'a StyleComputedStyle,
        resources: &'a crate::style_projection::StyleResourceBindings<'a>,
    },
    Editing {
        node_id: u64,
    },
    /// Selection/caret range paint changed while layout geometry stayed valid.
    SelectionPaint {
        node_id: u64,
    },
    EditingState(Rc<LayoutEditingState>),
    PasswordEchoTimerFired(crate::password_echo::PasswordEchoTimerToken),
    // Wave E: form_control
    /// HTML form-control invalidations routed to the resident LayoutObject.
    FormControl(FormControlMutation),
    // Wave E: event_registry
    /// EventHandlerRegistry invalidation of one resident LayoutObject.
    EventRegistry(crate::engine::event_registry::event_registry_source::EventRegistryMutation<'a>),
    // Wave E: selection
    Selection(crate::layout_selection::SelectionMutation<'a>),
    // Wave E: pointer
    /// Pointer scrollbar/resizer commands on a resident
    /// PaintLayerScrollableArea (scrollbar.cc, pointer_event_manager.cc).
    Pointer(crate::engine::pointer::pointer_scroll_controls::PointerMutation<'a>),
    /// CustomScrollbar::UpdateScrollbarParts (core/layout/custom_scrollbar.cc:
    /// 173-215) and PaintLayerScrollableArea::UpdateScrollCornerStyle: the
    /// uncached part styles Style resolved (StyleEngine::StyleForScrollbarPart /
    /// StyleForScrollCorner) for one entry of
    /// `LayoutQuery::PendingCustomScrollbarStyleRequests`, each `(part,
    /// style)` as CustomScrollbar::UpdateScrollbarPart receives it from
    /// GetScrollbarPseudoElementStyle (None: no rule styles the part). The
    /// scrollbar creates or drops its LayoutCustomScrollbarParts, recomputes
    /// its thickness and marks its box for layout when it changed
    /// (custom_scrollbar.cc:180-204); otherwise it repositions the parts.
    CustomScrollbarStyles {
        request: crate::engine::scroll::custom_scrollbar_style::CustomScrollbarStyleRequest,
        styles: &'a [(foundation::scrollbar_part::ScrollbarPart, Option<&'a StyleComputedStyle>)],
    },
}

/// Internal scroll engine commands dispatched by the facade’s `UpdateScroll`.
pub enum ScrollMutation {
    /// ScrollableArea::SetScrollbarsHiddenIfOverlay on the resident scrollable
    /// area of `node_id`. The scroll engine reports whether the state changed.
    UpdateScrollbarsHiddenIfOverlay { node_id: u64, hidden: bool },
    /// Page::GetAutoscrollController() for LayoutObject::WillBeDestroyed
    /// (layout_object.cc:4086-4091): each LayoutObject this engine destroys
    /// runs its StopAutoscrollIfNeeded. The embedding installs it once per
    /// engine; it holds no Layout owner.
    SetAutoscrollController(
        Rc<dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController>,
    ),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScrollLayoutUpdate {
    RetainedGeometry,
    RefreshedLayout,
}

/// Why a scroll lifecycle did not take the retained-geometry direct path
/// (PaintLayerScrollableArea::UpdateScrollOffset ->
/// SetNeedsPaintPropertyUpdate, core/paint/paint_layer_scrollable_area.cc
/// at Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). A scroll offset
/// alone never invalidates layout in Chromium; every value here names the
/// other input that forced the slower path. The discriminant is the
/// `scroll_layout_fallback` trace value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ScrollLayoutFallback {
    /// Admission: a pending style change affects layout or attachment.
    LayoutStyleImpact = 1,
    /// Admission: a scrolled node has no resident LayoutObject.
    ScrollerNotResident = 2,
    /// No resident root fragment (LayoutView::GetPhysicalFragment(0)).
    NoResidentResult = 3,
    /// No LayoutObject tree, or its root is not a LayoutBox.
    NoLayoutTree = 4,
    /// The root LayoutBox has no LayoutResult to retain.
    NoRootResult = 5,
    /// The root NeedsLayout (a non-scroll input, or a text-overflow
    /// post-layout snapshot changed): LocalFrameView::UpdateLayout runs.
    NeedsLayout = 6,
    /// The caller's batch carries more than scroll offsets.
    MixedInput = 7,
    /// CullRectUpdater hysteresis was crossed (cull_rect_updater.cc): the
    /// cull baseline is refreshed without layout and Paint re-records.
    CullRectRefresh = 8,
    /// The cull baseline refresh was rejected.
    CullRectRefreshRejected = 9,
}

impl ScrollLayoutFallback {
    /// The `scroll_layout_fallback` trace value (0 means no fallback).
    #[inline]
    pub fn TraceValue(self) -> f64 {
        self as u8 as f64
    }
}

/// The outcome of a retained scroll update: `update` is None when the engine
/// refused it; `fallback` names why the retained-geometry direct path was
/// not taken (None exactly when `update` is `RetainedGeometry`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScrollLayoutResult {
    pub update: Option<ScrollLayoutUpdate>,
    pub fallback: Option<ScrollLayoutFallback>,
}

impl ScrollLayoutResult {
    #[inline]
    pub fn Retained() -> Self {
        Self {
            update: Some(ScrollLayoutUpdate::RetainedGeometry),
            fallback: None,
        }
    }
    #[inline]
    pub fn Refreshed(reason: ScrollLayoutFallback) -> Self {
        Self {
            update: Some(ScrollLayoutUpdate::RefreshedLayout),
            fallback: Some(reason),
        }
    }
    #[inline]
    pub fn Refused(reason: ScrollLayoutFallback) -> Self {
        Self {
            update: None,
            fallback: Some(reason),
        }
    }
    /// The `scroll_layout_fallback` trace value (0 when retained).
    #[inline]
    pub fn FallbackTraceValue(&self) -> f64 {
        self.fallback.map_or(0.0, ScrollLayoutFallback::TraceValue)
    }
}

/// Immutable source content-box geometry. This layout output does not depend
/// on StyleEngine or its query AST.
#[derive(Clone, Debug, PartialEq)]
pub struct ContainerQuerySizeSnapshot {
    pub node_id: u64,
    pub width: f64,
    pub height: f64,
}

/// The borrowed root fragment of the resident layout result:
/// LayoutView::GetPhysicalFragment(0) (core/layout/layout_view.cc,
/// core/layout/layout_box.h GetPhysicalFragment). Geometry and topology come
/// directly from the LayoutResult; Paint's per-fragment state (Chromium's
/// `mutable` FragmentData, core/paint/fragment_data.h) lives in the result's
/// sequence-confined sidecar cells (`FragmentPaintSidecar`: an `UnsafeCell`
/// FragmentPaintData and the PrePaint slot, inside the `!Send` Rc/Arc paint
/// state), so PrePaint and Paint write it through this shared borrow
/// (`PaintFragmentCursor::WriteFragmentPaintData`), one writer at a time on the
/// document sequence.
///
/// The view also lends Layout's translated virtual tables for the borrow:
/// Chromium runs PrePaint and Paint in the same LocalFrameView lifecycle as
/// Layout, so virtual calls such as LayoutSVGRoot::GetNaturalDimensions
/// resolve through the owning layout implementation. Nothing is copied:
/// neither the LayoutObject tree nor the algorithm/factory tables.
pub struct LayoutPaintOutput<'a> {
    fragments: &'a LayoutResultHandle,
    tree: &'a LayoutObjectTree,
    _scope: LayoutPassScope,
}

impl std::ops::Deref for LayoutPaintOutput<'_> {
    type Target = LayoutResultHandle;

    fn deref(&self) -> &LayoutResultHandle {
        self.fragments
    }
}

impl<'a> LayoutPaintOutput<'a> {
    /// LayoutView::GetPhysicalFragment(0) for the facade's publication scope.
    pub fn from_engine(engine: &'a LayoutEngine) -> Option<Self> {
        Self::from_resident(engine.fragments.as_ref()?, engine)
    }

    /// Borrow the published fragments with their owning tree and active factory
    /// tables. The scope cannot outlive any of the three loans.
    pub fn from_resident(
        fragments: &'a LayoutResultHandle,
        geometry: &'a dyn LayoutGeometry,
    ) -> Option<Self> {
        let tree = geometry.GetLayoutTree()?;
        Some(Self { fragments, tree, _scope: geometry.NativeScrollPassScope() })
    }

    /// The resident result's lifetime handle.
    pub fn Handle(&self) -> &'a LayoutResultHandle {
        self.fragments
    }

    /// Canonical pointer-preserving LayoutNG output.
    pub fn FragmentRoot(&self) -> &'a crate::physical_fragment::PhysicalFragment {
        layout_output::RootForHandle(self.fragments)
    }

    pub fn FragmentCursor(&self) -> FragmentCursor<'a> {
        FragmentCursor::Physical {
            fragment: self.FragmentRoot(),
            offset: foundation::PhysicalOffset::default(),
        }
    }

    pub fn PaintCursor(&self) -> PaintFragmentCursor<'a> {
        PaintFragmentCursor::FromHandle(self.fragments)
    }

    pub fn PaintLease(&self) -> PaintFragmentLease {
        layout_output::PaintLeaseForHandle(self.fragments)
    }

    /// PaintLayerScrollableArea::FromNode (paint_layer_scrollable_area.cc:
    /// 188-191) -> its box's FragmentData, in O(1): the node's resident
    /// LayoutObject (Node::GetLayoutObject) when it owns a scrollable area,
    /// else the LayoutView when the node is the document element whose
    /// viewport scroller the LayoutView owns. None when `node_id` names no
    /// resident scroller in this result. This is what CullRectUpdater's
    /// HasScrolledEnough reads; no fragment walk is involved.
    pub fn ScrollerPaintCursor(&self, node_id: u64) -> Option<PaintFragmentCursor<'a>> {
        // GetScrollerObjectForNode maps the document element's box to the
        // LayoutView, its parent, which owns the viewport scroller.
        let object = self.tree.GetScrollerObjectForNode(node_id)?;
        if object.IsLayoutView() {
            let root = self.PaintCursor();
            return Some(root);
        }
        let layout_box = DynamicTo::<LayoutBox>(object as *const LayoutObject);
        if unsafe { layout_box.as_ref() }.is_some_and(|box_| !box_.GetScrollableArea().is_null()) {
            return self.PaintCursor().ForLayoutObject(object);
        }
        None
    }

    /// Node::GetLayoutObject's first fragment, in O(1): the cursor of
    /// `node_id`'s resident LayoutObject (LayoutBox::GetPhysicalFragment(0)
    /// or its first fragment item). None without a resident fragment.
    pub fn NodePaintCursor(&self, node_id: u64) -> Option<PaintFragmentCursor<'a>> {
        let object = self.tree.GetLayoutObjectForNode(node_id)?;
        self.PaintCursor().ForLayoutObject(object)
    }

    /// Node::GetLayoutObject: whether `node_id` has a resident LayoutObject.
    pub fn HasLayoutObjectForNode(&self, node_id: u64) -> bool {
        self.tree.GetLayoutObjectForNode(node_id).is_some()
    }

    pub fn PaintCullRectHasScrolledEnough(&self, id: u64, offset: Offset) -> bool {
        layout_fragment_layout_paint_output::paint_cull_rect_has_scrolled_enough(self, id, offset)
    }

    /// The document paint resources this output's fragments paint with.
    pub fn DocumentResources(&self) -> Option<&'a Arc<crate::fragment_tree::PaintResources>> {
        self.PaintCursor().DocumentResources()
    }

    /// Install the document's current paint resources on the resident
    /// result, as Document / LocalFrameView state changes without a relayout.
    /// Returns whether they differ from the resources the result painted
    /// with. The value lives in the result's interior-mutable paint state.
    pub fn SetDocumentResources(
        &self,
        resources: Arc<crate::fragment_tree::PaintResources>,
    ) -> bool {
        self.fragments
            .PaintState::<LayoutPaintState>()
            .expect("layout paint output has no paint state")
            .SetDocumentResources(resources)
    }

    /// The end of the Paint cycle on this frame's LayoutObjects:
    /// PaintController::FinishCycle validates the clients the committed
    /// display items name (platform/graphics/paint/paint_controller.cc:
    /// 127-143) and LocalFrameView::PaintTree clears the painted layers'
    /// repaint flags (core/frame/local_frame_view.cc:3220-3241). Paint calls
    /// it from its own commit with the ids its live-client directory could
    /// not resolve (the caret clients, clients without a recorded payload).
    pub fn CommitPaintClients(&self, used_clients: &HashSet<u64>) {
        layout_commit_engine_paint_commit::commit_paint_clients(self.tree, used_clients)
    }
}

/// The paint-input step of the Layout lifecycle that runs without relayout
/// (`LayoutEngine::UpdatePrePaintInputs`). Each variant updates the resident
/// result's FragmentData sidecars in place; none hands a result out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrePaintInputUpdate {
    /// Export the PrePaint inputs of the settled resident LayoutResult
    /// without running layout: a paint-only style change at LayoutClean, or
    /// the last provisional pass once the font fallback queue is empty.
    Document,
    /// The pending paint-only SetStyle inputs (`LayoutTreeUpdate::SetStyle` with
    /// `retain_layout_result`), on the
    /// resident FragmentData sidecars.
    PendingNodes,
    /// Animated paint-only styles (`LayoutMutation::PaintStyle`) were
    /// already written in place; certify the resident result for PrePaint.
    AnimatedNodes,
}

/// Owns the resident source input tree, its constraints and published result.
/// DOM adapters provide mutations; Paint consumes only the fragment output.
pub struct LayoutEngine {
    /// A clean layout lives on the root LayoutBox, even without PrePaint.
    /// Frame inputs can invalidate constraints without dirtying the root.
    geometry_current_: bool,
    /// Only the optional Paint publisher creates this lease.
    fragments: Option<LayoutResultHandle>,
    /// Last committed source result after its geometry was invalidated. Keep
    /// the owner alive while LayoutNG may reuse child PhysicalFragments.
    /// This is never exposed as current output or used as paint geometry.
    invalidated_fragments_: Option<LayoutResultHandle>,
    tree_: Option<LayoutObjectTree>,
    detached_document_elements_: Vec<u64>,
    pub(crate) scrollbar_activity_queues_: std::collections::HashMap<
        usize,
        std::rc::Rc<
            std::cell::RefCell<
                Vec<crate::internal::layout_scrollable_area::NativeScrollbarActivity>,
            >,
        >,
    >,
    pub(crate) user_scroll_disposal_queues_: std::collections::HashMap<
        usize,
        std::rc::Rc<std::cell::RefCell<Vec<(usize, foundation::CompositorElementId)>>>,
    >,
    // The frame facts Layout reads (LocalFrameView layout size, Document
    // compatibility mode, Page settings, catalogs), owned here and written
    // only by the typed `LayoutMutation` doors. A layout pass borrows it
    // through a shared `Rc` (no per-pass copy); a door writes through
    // `Rc::make_mut`, which never copies outside a pass.
    frame_state_: Rc<FrameLayoutState>,
    scroll_paint_cache_: paint::ScrollPaintCache,
    pending_scroll_ids_: HashSet<u64>,
    // PaintLayerScrollableArea::UpdateScrollOffset's SetNeedsPaintProperty-
    // Update marks (paint_layer_scrollable_area.cc:427-453): scrollers whose
    // resident area took a new offset since the last publication. A scroll
    // offset is not a layout input, so these marks never invalidate layout
    // or drop the resident result; the next scroll lifecycle refreshes only
    // their paint properties, and a Paint-purpose layout that runs first
    // republishes them.
    pub(crate) scrolled_ids_: HashSet<u64>,
    pending_paint_ids_: HashSet<u64>,
    pending_inline_ink_ids_: HashSet<u64>,
    // A single Element::RebuildLayoutTree root can retain the rest of the
    // source LayoutObject tree. Multiple or unrelated mutations clear this
    // local-layout hint.
    pending_subtree_layout_id_: Option<u64>,
    // Frozen after assembly. The tree and successor documents share the
    // same stable factory addresses, even when the engine itself moves.
    registry_: Arc<LayoutRegistry>,
    boundary_cache_: crate::layout_boundary_support::LayoutBoundaryCache,
    tree_facts_: Option<LayoutTreeFacts>,
    tree_relations_dirty_: bool,
    // ShapeOutsideInfo and document-image SVG containers observe external
    // resource inputs. Chromium invalidates them when those inputs change;
    // keep the same dirty boundary instead of scanning every LayoutObject on
    // an unrelated viewport-only layout.
    shape_image_inputs_dirty_: bool,
    document_image_container_dirty_: bool,
    targeted_font_objects_: Option<Vec<*mut LayoutObject>>,
    next_password_echo_timer_serial_: u64,
    // LocalFrame::GetPage()->GetAutoscrollController() as
    // LayoutObject::WillBeDestroyed reaches it (layout_object.cc:4086-4091);
    // installed by the embedding and bound on every tree this engine owns.
    autoscroll_controller_:
        Option<Rc<dyn crate::engine::scroll::autoscroll_source::LayoutAutoscrollController>>,
    // The page-level environment `LayoutMutation::SetFrameEnvironment`
    // installed, kept for its pointer identity: a Page shares one Arc across
    // its frames, so a repeated fan-out is rejected without a field diff.
    frame_environment_: Option<Arc<crate::internal::layout_input::FrameEnvironment>>,
    // Whether the last accepted `ImagesChanged` changed image geometry (the
    // full input path, which needs layout) rather than only image content
    // (LayoutImage::ImageChanged -> paint invalidation only).
    pub(crate) last_images_change_needs_layout_: bool,
    // Whether the last accepted `CustomScrollbarStyles` changed a scrollbar's
    // thickness (CustomScrollbar::UpdateScrollbarParts marked its box for
    // layout) rather than only its part styles (paint invalidation only).
    pub(crate) last_custom_scrollbar_style_needs_layout_: bool,
    // LayoutMutation::PaintStyle wrote animated paint-only styles into the
    // resident FragmentData since the last PrePaint input step; the next
    // `PreparePaint()` certifies them (PrePaintInputUpdate::
    // AnimatedNodes) without layout.
    animated_paint_inputs_pending_: bool,
    // `Layout` ran a provisional pass that found host font queries
    // and no input reached the engine since (every `ApplyMutation` clears
    // it): the next `Layout` finishes on that resident result.
    provisional_result_settled_: bool,
}

/// What [`LayoutEngine::Layout`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettledLayoutUpdate {
    /// Geometry advanced (false: the resident result
    /// still describes the current inputs).
    pub updated: bool,
    /// The provisional pass collected system-font queries the embedding
    /// must complete before the result is final (FontCache's platform
    /// lookups, which Blink makes synchronously inside layout). Nothing was
    /// published; the caller completes the queries, applies the resulting
    /// font invalidation (`FontFallbackChanged`, `FontCatalogChanged`) or
    /// none, and calls `Layout` again.
    pub font_pending: bool,
    /// LocalFrameView::UpdateLayout ran: the LayoutView (or a pending
    /// subtree layout root) needed layout when the call began
    /// (local_frame_view.cc LocalFrameView::UpdateLayout runs only while
    /// NeedsLayout()). Publishing the PrePaint inputs of a layout-clean
    /// result, or the paint-only input refresh, is not a layout.
    pub laid_out: bool,
}

impl LayoutEngine {

    pub fn new(registry: &LayoutRegistry) -> Self {
        Self::new_in(Arc::new(registry.clone()), Default::default())
    }

    pub fn new_in(registry: Arc<LayoutRegistry>, allocator: memory_allocator::MemoryAllocator) -> Self {
        registry.validate_object_engines();
        registry.algorithms.validate_performance_ownership();
        registry.objects.validate_performance_owners();
        Self {
            fragments: None,
            invalidated_fragments_: None,
            geometry_current_: false,
            tree_: None,
            detached_document_elements_: Vec::new(),
            user_scroll_disposal_queues_: Default::default(),
            scrollbar_activity_queues_: Default::default(),
            frame_state_: Rc::new(FrameLayoutState {
                object_tree_allocator: allocator.child("ObjectTree"),
                fragment_paint_allocator: allocator.child("FragmentPaint"),
                // SetFrameEnvironment supplies the actual services before layout.
                ..FrameLayoutState::new(font_engine::embedder::FontComponents {
                    typefaces: None,
                    matching: None,
                    shaping: None,
                    raster: None,
                    outlines: None,
                })
            }),
            scroll_paint_cache_: Default::default(),
            pending_scroll_ids_: HashSet::new(),
            scrolled_ids_: HashSet::new(),
            pending_paint_ids_: HashSet::new(),
            pending_inline_ink_ids_: HashSet::new(),
            pending_subtree_layout_id_: None,
            registry_: registry,
            boundary_cache_: Default::default(),
            tree_facts_: None,
            tree_relations_dirty_: true,
            shape_image_inputs_dirty_: true,
            document_image_container_dirty_: true,
            targeted_font_objects_: None,
            next_password_echo_timer_serial_: 0,
            autoscroll_controller_: None,
            frame_environment_: None,
            last_images_change_needs_layout_: false,
            last_custom_scrollbar_style_needs_layout_: false,
            animated_paint_inputs_pending_: false,
            provisional_result_settled_: false,
        }
    }

    /// Apply input changes without running layout. Chromium synchronization
    /// preserves client identities and invalidates layout exactly as before.
    pub fn ApplyMutation(&mut self, mutation: LayoutMutation<'_>) -> bool {
        // Any accepted input after a provisional pass (a font invalidation,
        // a tree update) means the next settled update lays out again.
        let applied = self.apply_mutation(mutation);
        self.FinishInput(applied)
    }

    fn FinishInput(&mut self, applied: bool) -> bool {
        if applied {
            self.provisional_result_settled_ = false;
            // Source: core/paint/pre_paint_tree_walk.cc:418-436. PrePaint
            // reads each LayoutObject's dirty bits live when it reaches the
            // object; an accepted input set them in place (SetStyle ->
            // SetShouldDoFullPaintInvalidation, SetNeedsPaintPropertyUpdate,
            // ...). The per-visit read cache must not answer with the bits a
            // walk read before this input, or a paint-only change on a
            // layout-clean result (no relayout, no republication) is skipped
            // with its clean ancestors (CanSkipSubtree).
            PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        }
        applied
    }

    /// Test fixtures only (`layout::testing::ReplaceLayoutTree`): install a
    /// LayoutObjectTree the fixture built directly, without a DOM. Production
    /// trees are attached through `LayoutTreeUpdate::Attach`.
    #[doc(hidden)]
    pub fn ReplaceLayoutTreeForTesting(&mut self, mut tree: LayoutObjectTree) {
        tree.BindLayoutEngines(&self.registry_);
        if let Some(controller) = &self.autoscroll_controller_ {
            tree.SetAutoscrollController(controller);
        }
        self.boundary_cache_.Clear();
        self.tree_facts_ = None;
        self.geometry_current_ = false;
        self.fragments = None;
        self.invalidated_fragments_ = None;
        self.tree_ = Some(tree);
        self.tree_relations_dirty_ = true;
        self.targeted_font_objects_ = None;
        self.pending_paint_ids_.clear();
        self.pending_inline_ink_ids_.clear();
        self.scroll_paint_cache_.Invalidate();
        self.pending_scroll_ids_.clear();
        self.scrolled_ids_.clear();
        self.pending_subtree_layout_id_ = None;
    }

    /// Frame/viewport scalars captured after the current constraints are
    /// installed, immediately before the native layout pass. Preparing the
    /// existing tree publishes these onto its same global Node input owner.
    pub fn SetMediaPanelPageFactsForLayout(
        &mut self,
        facts: Option<crate::internal::layout_input::MediaPanelPageFacts>,
    ) {
        Rc::make_mut(&mut self.frame_state_).media_panel_page = facts;
    }

    /// MediaControlElementsHelper::GetSizeOrDefault cc:87-98. This is a
    /// native LayoutBox/frame query and never projects an interaction tree.
    pub fn MediaControlLogicalSize(&self, node: u64) -> Option<gfx::Size> {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let object = self.tree_.as_ref()?.GetLayoutObjectForNode(node)?;
        let box_ = unsafe {
            DynamicTo::<LayoutBox>(object as *const LayoutObject as *mut LayoutObject).as_ref()?
        };
        let zoom = self.frame_state_.layout_zoom_factor;
        Some(gfx::Size::new(
            (box_.LogicalWidth().ToDouble() / zoom).round() as i32,
            (box_.LogicalHeight().ToDouble() / zoom).round() as i32,
        ))
    }

    /// Original LayoutBox::LogicalRectInContainer scalar queries for the
    /// retained slider segment element; no fragment geometry is copied.
    pub fn MediaControlSegmentRect(&self, node: u64) -> Option<(i32, i32)> {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let object = self.tree_.as_ref()?.GetLayoutObjectForNode(node)?;
        let box_ = unsafe { DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref() }?;
        let rect = box_.LogicalRectInContainer();
        Some((
            rect.size.inline_size.ToInt(),
            rect.offset.inline_offset.ToInt(),
        ))
    }
    pub fn LayoutZoomFactor(&self) -> f64 {
        self.frame_state_.layout_zoom_factor
    }

    /// HTMLMediaElement::UpdateLayoutObject -> LayoutVideo::UpdateFromElement.
    /// This updates only the existing native object; no attachment or secondary
    /// geometry model is created for an element with no LayoutObject.
    pub fn UpdateVideoFromElement(&mut self, node_id: u64) -> Option<VideoLayoutUpdate> {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let Some(object) = self
            .tree_
            .as_mut()
            .and_then(|tree| tree.UpdateVideoLayoutState(node_id))
        else {
            return None;
        };
        unsafe { &mut *object }.UpdateFromElement();
        RefreshCompatiblePaintCache(&mut self.boundary_cache_);
        self.pending_paint_ids_.insert(node_id);
        self.tree_facts_ = None;
        Some(VideoLayoutUpdate {
            needs_layout: self
                .tree_
                .as_ref()
                .expect("video native tree")
                .Root()
                .FrameViewNeedsLayout(),
        })
    }

    /// Read-only access for source lifecycle consumers. The engine keeps sole
    /// ownership; callers cannot retain an Rc that extends the tree lifetime.
    pub fn GetLayoutTree(&self) -> Option<&LayoutObjectTree> {
        self.tree_.as_ref()
    }
    pub(crate) fn GetLayoutTreeMut(&mut self) -> Option<&mut LayoutObjectTree> {
        self.tree_.as_mut()
    }
    /// LocalFrameView.cc:5171-5177. These facts come from the resident
    /// LayoutView; a clean empty root still requires its first layout pass.
    pub fn FrameViewLifecycleFacts(&self) -> Option<(bool, bool)> {
        let root = self.tree_.as_ref()?.Root();
        Some((root.SlowFirstChild().is_null(), root.FrameViewNeedsLayout()))
    }
    pub fn ForceInitialLayoutForEmptyView(&mut self) -> bool {
        let Some(tree) = self.tree_.as_mut() else {
            return false;
        };
        let root = tree.RootMut();
        if !root.SlowFirstChild().is_null() || root.FrameViewNeedsLayout() {
            return false;
        }
        root.SetNeedsLayoutWithMarking(
            std::ptr::addr_of!(crate::internal::layout_invalidation_reason::kAddedToLayout),
            crate::internal::layout_object::MarkingBehavior::kMarkOnlyThis,
        );
        true
    }
    /// ImageLoader::UpdateLayoutObject on the resident LayoutImage or LayoutVideo.
    /// The LayoutImageResource callback owns the completed-candidate swap;
    /// DOM's ordinary geometry mutation still owns lifecycle invalidation.
    pub fn UpdateHTMLImageResource(
        &mut self,
        node_id: u64,
        update: image_resource::ImageResourceContentUpdate,
    ) -> Option<HTMLImageResourceUpdate> {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let Some(object) = self
            .tree_
            .as_mut()
            .and_then(|tree| tree.GetLayoutObjectForNodeMut(node_id))
            .map(std::ptr::from_mut)
        else {
            return None;
        };
        // core/loader/image_loader.cc:836-854,896-909. A poster uses
        // LayoutVideo's inherited image resource. LayoutVideo::ImageChanged
        // owns its size invalidation, including the active display mode.
        let needs_layout = if unsafe { &*object }.IsVideo() {
            if !LayoutTreeBuilder::UpdateVideoPosterResource(unsafe { &mut *object }, update) {
                return None;
            }
            self.tree_.as_ref()?.Root().FrameViewNeedsLayout()
        } else if unsafe { &*object }.IsLayoutImage() {
            let factory = self.registry_.objects.Replaced();
            let replaced = object.cast::<crate::internal::layout_replaced::LayoutReplaced>();
            let before = factory.ImageResourceFacts(unsafe { &*replaced });
            if !LayoutTreeBuilder::UpdateHTMLImageResource(unsafe { &mut *object }, update) {
                return None;
            }
            let after = factory.ImageResourceFacts(unsafe { &*replaced });
            let natural =
                |facts: crate::internal::layout_object_factory_set::ReplacedImageResourceFacts| {
                    facts.metadata.map(|metadata| {
                        let size = metadata.NaturalSize(true);
                        (
                            size.0 * facts.device_pixel_ratio as f64,
                            size.1 * facts.device_pixel_ratio as f64,
                        )
                    })
                };
            let needs_layout = natural(before) != natural(after);
            if needs_layout {
                unsafe { &mut *object }.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                    &raw const crate::internal::layout_invalidation_reason::kSizeChanged,
                );
            } else {
                unsafe { &mut *object }.SetShouldDoFullPaintInvalidationWithoutLayoutChange(
                    foundation::PaintInvalidationReason::kImage,
                );
            }
            needs_layout
        } else {
            return None;
        };
        RefreshCompatiblePaintCache(&mut self.boundary_cache_);
        self.pending_paint_ids_.insert(node_id);
        self.tree_facts_ = None;
        Some(HTMLImageResourceUpdate { needs_layout })
    }
    pub fn TakeDetachedLayoutParent(
        &mut self,
    ) -> Option<crate::layout_detach::LayoutDetachedParent> {
        self.tree_
            .as_mut()
            .and_then(|tree| tree.TakeDetachedParent())
    }
    pub fn LayoutDetachParentFlags(
        &self,
        node: u64,
    ) -> Option<crate::layout_detach::LayoutDetachParentFlags> {
        let object = self.tree_.as_ref()?.GetLayoutObjectForNode(node)?;
        Some(crate::layout_detach::LayoutDetachParentFlags {
            whitespace_children_may_change: object.WhitespaceChildrenMayChange(),
            was_notified_of_subtree_change: object.WasNotifiedOfSubtreeChange(),
        })
    }
    pub fn ApplyLayoutDetachParentMutation(
        &mut self,
        node: u64,
        update: crate::layout_detach::LayoutDetachParentMutation,
    ) -> Option<bool> {
        let _scope = self.NativeScrollPassScope();
        let object = self.tree_.as_mut()?.GetLayoutObjectForNodeMut(node)?;
        if update.set_whitespace_children_may_change {
            object.SetWhitespaceChildrenMayChange(true);
        }
        Some(update.notify_of_subtree_change && object.NotifyOfSubtreeChange())
    }
    pub fn TakeDetachedElements(&mut self) -> Vec<u64> {
        let mut detached = std::mem::take(&mut self.detached_document_elements_);
        if let Some(tree) = self.tree_.as_mut() {
            detached.extend(tree.TakeDetachedElements());
        }
        detached
    }

    // Native synchronous queries use the same original virtual owners as layout.
    pub(crate) fn NativeScrollPassScope(&self) -> LayoutPassScope {
        LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects)
    }

    /// PickerIndicatorElement open/close, picker_indicator_element.cc109,127.
    pub fn InvalidateTemporalPickerOwnerPaint(&self, node_id: u64) {
        let _scope = self.NativeScrollPassScope();
        if let Some(object) = self
            .tree_
            .as_ref()
            .and_then(|tree| tree.GetLayoutObjectForNode(node_id))
        {
            object
                .GetMutableForPainting()
                .SetShouldDoFullPaintInvalidation(foundation::PaintInvalidationReason::kLayout);
        }
    }
    pub(crate) fn RefreshSelectionPaintInputs(&mut self, objects: &[*mut LayoutObject]) {
        if let (Some(paint), Some(fragments)) = (&self.registry_.paint, &self.fragments) {
            // Each pointer belongs to this tree for the current selection walk.
            let mut live = objects.iter().filter_map(|object| unsafe { object.as_ref() });
            paint.UpdateSelection(fragments, &mut live);
        }
    }

    /// Chromium supplies laid-out content sizes to SizeContainerChanged.
    /// Chromium content boxes exclude borders, padding and scrollbars;
    /// FragmentPaintData::content_size instead describes scrollable overflow.
    pub fn ContainerQuerySizes(&self) -> Vec<ContainerQuerySizeSnapshot> {
        layout_commit_container_query_sizes::collect_container_query_sizes(self)
    }

    /// Layout's own frame facts (see [`FrameLayoutState`]); read inside
    /// Layout only. The facade lends single facts through `LayoutQuery`.
    pub fn FrameState(&self) -> &FrameLayoutState {
        &self.frame_state_
    }

    fn RootPointer(&mut self) -> *mut LayoutObject {
        self.tree_
            .as_mut()
            .expect("apply a tree mutation before Layout")
            .RootMut() as *mut LayoutObject
    }

    /// A borrow of resident output. Consumers receive values and scoped
    /// fragment access, never the engine's source object ownership.
    pub fn Output(&self) -> Option<LayoutOutput<'_>> {
        LayoutOutput::from_resident(self)
    }

    /// RunPrePaintLifecyclePhase consumes the settled result. This step
    /// never runs layout, even when a retained update is rejected.
    pub fn PreparePaint(&mut self) -> bool {
        if self.registry_.paint.is_none()
            || self.provisional_result_settled_
            || !layout_reuse_engine_output_reuse::has_current_geometry(self)
        {
            return false;
        }
        let animated = std::mem::take(&mut self.animated_paint_inputs_pending_);
        if self.fragments.is_some() && self.invalidated_fragments_.is_none() {
            if !self.pending_paint_ids_.is_empty() || !self.pending_inline_ink_ids_.is_empty() {
                if self.UpdatePrePaintInputs(PrePaintInputUpdate::PendingNodes) {
                    return true;
                }
            } else if animated {
                if self.UpdatePrePaintInputs(PrePaintInputUpdate::AnimatedNodes) {
                    return true;
                }
            } else if self.pending_scroll_ids_.is_empty() {
                if self.scrolled_ids_.is_empty() {
                    return false;
                }
                return self.UpdateScrollLayout(true, false).update.is_some();
            }
        }
        self.UpdatePrePaintInputs(PrePaintInputUpdate::Document)
    }

    /// Finish layout on a settled LayoutResult without
    /// exporting fragment-local Paint data. Document::UpdateStyleAndLayoutFor
    /// Node stops at LayoutClean: geometry queries read the resident
    /// LayoutObjects, and FragmentData is only brought up to date by the next
    /// PrePaint. If layout replaced the published result, retire that
    /// publication so the paint lifecycle republishes from the current one.
    /// Returns false when the root has no settled result.
    fn FinishLayoutWithoutPaintPublication(&mut self) -> bool {
        let Some(tree) = self.tree_.as_ref() else {
            return false;
        };
        let root = tree.Root();
        let root_box = DynamicTo::<LayoutBox>(root as *const LayoutObject);
        if root_box.is_null() || root.FrameViewNeedsLayout() {
            return false;
        }
        let root_box = unsafe { &*root_box };
        if root_box.GetLayoutResults().is_empty() || root_box.GetLayoutResult(0).is_null() {
            return false;
        }
        self.geometry_current_ = true;
        self.pending_subtree_layout_id_ = None;
        let current = root_box.GetLayoutResult(0) as usize;
        if self.boundary_cache_.fragment_identity_result != current {
            // Keep the superseded owner alive like any invalidated result,
            // but never expose it, or a Page-held copy, as current output.
            if let Some(published) = self.fragments.take() {
                self.invalidated_fragments_ = Some(published);
            }
        }
        true
    }

    /// The paint-input step of the Layout lifecycle that needs no relayout
    /// (see `PrePaintInputUpdate`). It changes the resident FragmentData
    /// sidecars in place and reports whether the resident result is current
    /// for PrePaint; false means the caller must run layout. PrePaint then
    /// borrows the result through `WithPaintInput`.
    pub fn UpdatePrePaintInputs(&mut self, update: PrePaintInputUpdate) -> bool {
        let Some(paint) = self.registry_.paint.as_ref().map(Arc::clone) else {
            return false;
        };
        paint.Update(LayoutPaintPass(self), update)
    }

    /// Deliver the resource-observer notification for document images whose
    /// embedding environment changed while source geometry stayed resident.
    pub fn NotifyDocumentImageEnvironmentChanged(
        &mut self,
        images: &[crate::internal::layout_input::PaintImage],
    ) -> usize {
        let (Some(paint), Some(tree)) = (&self.registry_.paint, &mut self.tree_) else {
            return 0;
        };
        let invalidated = paint.InvalidateDocumentImages(tree, images);
        let mut trace =
            crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::ImageInvalidation);
        trace.set("document_image_clients", invalidated as f64);
        // The notifications set dirty bits on the resident LayoutObjects; the
        // next PrePaint reads them at each visit (pre_paint_tree_walk.cc:
        // 418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        invalidated
    }

    /// Deliver the resource-observer notifications for a document
    /// paint-resource catalog that the host installed on resident fragments
    /// after population (document-image container fulfillment, catalog
    /// rebinding). Each `previous` catalog is one distinct catalog the
    /// fragments carried before. The next PrePaint reads the dirty bits the
    /// notifications set at each visited object (pre_paint_tree_walk.cc:
    /// 418-436).
    pub fn NotifyPaintResourcesChanged(
        &mut self,
        previous: &[Arc<crate::fragment_tree::PaintResources>],
        current: &crate::fragment_tree::PaintResources,
    ) -> usize {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let (Some(paint), Some(tree)) = (&self.registry_.paint, &mut self.tree_) else {
            return 0;
        };
        let current =
            crate::internal::layout_object_builder::PaintResourceFacts::FromPaintResources(current);
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        previous
            .iter()
            .map(|previous| {
                paint.InvalidateResources(
                    tree,
                    &crate::internal::layout_object_builder::PaintResourceFacts::FromPaintResources(
                        previous,
                    ),
                    &current,
                )
            })
            .sum()
    }

    /// LocalFrameView::UpdateLayout (local_frame_view.cc:854,2786).
    /// Both script reads and the rendering lifecycle reach kLayoutClean
    /// through this call. A pending font lookup suspends publication.
    pub fn Layout(&mut self) -> SettledLayoutUpdate {
        if !self.scrolled_ids_.is_empty()
            && layout_reuse_engine_output_reuse::has_current_geometry(self)
        {
            let root = self.RootPointer();
            UpdateTextOverflowPostLayoutSnapshots(unsafe { &mut *root });
        }
        self.UpdateCounters();
        let laid_out = self.pending_subtree_layout_id_.is_some()
            || self.tree_.as_ref().is_some_and(|tree| tree.Root().FrameViewNeedsLayout());
        // LocalFrameView::PerformLayout. A clean result can still publish
        // PrePaint inputs. It must not generate a Layout interval.
        let mut trace = (laid_out && browser_tracing::enabled())
            .then(|| browser_tracing::span(browser_tracing::timeline::TIMELINE, "Layout"))
            .filter(|trace| trace.is_recording());
        let subtree = self.pending_subtree_layout_id_;
        let begin = trace.as_ref().map(|_| self.TraceLayoutBegin(subtree));
        let result = self.SettleGeometry();
        if let (Some(trace), Some(begin)) = (trace.as_mut(), begin) {
            trace.set_args(&|| self.TraceLayoutEnd(subtree, &begin));
        }
        SettledLayoutUpdate { laid_out, ..result }
    }

    // inspector_trace_events.cc:631-724. The tree is leased by Layout.
    fn TraceLayoutBegin(&self, subtree: Option<u64>) -> browser_tracing::timeline::Value {
        use browser_tracing::timeline as tl;
        let mut total = 0;
        let mut dirty = 0;
        if let Some(tree) = self.tree_.as_ref() {
            let root = subtree.and_then(|id| tree.GetLayoutObjectForNode(id)).unwrap_or(tree.Root());
            let mut current = Some(root);
            while let Some(object) = current {
                total += 1;
                dirty += object.NeedsLayout() as i32;
                // The immutable tree owns every object visited by this walk.
                current = unsafe { object.NextInPreOrder(root).as_ref() };
            }
        }
        tl::json!({"frame":tl::frame().id.to_string(),"dirtyObjects":dirty,
            "totalObjects":total,"partialLayout":subtree.is_some()})
    }

    fn TraceLayoutEnd(&self, subtree: Option<u64>, begin: &browser_tracing::timeline::Value)
        -> browser_tracing::timeline::Value {
        use browser_tracing::timeline as tl;
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let mut roots = Vec::new();
        if let Some(tree) = self.tree_.as_ref() {
            let root = subtree.and_then(|id| tree.GetLayoutObjectForNode(id)).unwrap_or(tree.Root());
            let mut quads = Vec::new();
            root.AbsoluteQuads(&mut quads, crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
                crate::internal::layout_object::BoxQuadType::kBorder);
            let quads: Vec<_> = quads.iter().take(10).map(|q| [
                q.p1().x(),q.p1().y(),q.p2().x(),q.p2().y(),
                q.p3().x(),q.p3().y(),q.p4().x(),q.p4().y()
            ]).collect();
            let mut data = tl::json!({"depth":root.Depth(),"quads":quads});
            if let Some(node) = root.GetNode() {
                data["nodeId"] = node.Id().into();
                data["nodeName"] = if node.IsDocumentNode() { "#document".into() }
                    else { node.LocalName().to_ascii_uppercase().into() };
            }
            roots.push(data);
        }
        tl::json!({"beginData":begin,"endData":{"layoutRoots":roots}})
    }

    fn SettleGeometry(&mut self) -> SettledLayoutUpdate {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.Layout");
        if self.tree_.is_none() {
            return SettledLayoutUpdate::default();
        }
        if !std::mem::take(&mut self.provisional_result_settled_) {
            if layout_reuse_engine_output_reuse::has_current_geometry(self) {
                layout_fragment_sticky_layout_commit::execute_pending_sticky_updates_for_clean_layout(self);
                trace.set("clean_output_reused", 1.0);
                return SettledLayoutUpdate::default();
            }
            trace.set("targeted_layout", self.pending_subtree_layout_id_.is_some() as u8 as f64);
            layout_commit_engine_layout_publish::run_layout_without_publication(self);
            if self.FontQueriesPending() {
                trace.set("font_pending", 1.0);
                self.provisional_result_settled_ = true;
                return SettledLayoutUpdate {
                    updated: true,
                    font_pending: true,
                    laid_out: false,
                };
            }
        }
        SettledLayoutUpdate {
            updated: self.FinishLayoutWithoutPaintPublication(),
            ..Default::default()
        }
    }

    /// Whether the last pass left system-font queries in the FontCache
    /// outbox for the embedding to complete. The outbox has no read-only
    /// probe, so pending queries are put back in their order (the collector
    /// keeps each query once).
    fn FontQueriesPending(&self) -> bool {
        let Some(collector) = &self.frame_state_.font_queries else {
            return false;
        };
        let queries = collector.Drain();
        if queries.is_empty() {
            return false;
        }
        for query in queries {
            collector.Push(query);
        }
        true
    }

    /// Read-only admission for Node::InvalidateIfHasEffectiveAppearance
    /// (node.cc:2605-2614). Read the live native LayoutObject, including its
    /// current style after attachment; fragment publication is not required.
    pub fn HasEffectiveAppearance(&self, id: u64) -> bool {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        self.tree_
            .as_ref()
            .and_then(|tree| tree.OutputNode(id))
            .is_some_and(|object| object.StyleRef().HasEffectiveAppearance())
    }

    /// Source: Node::InvalidateIfHasEffectiveAppearance, node.cc:2605-2614.
    /// The owning engine marks its canonical subtree flag; the embedding only
    /// schedules the ordinary PrePaint/Paint lifecycle when this returns true.
    pub fn InvalidateIfHasEffectiveAppearance(&mut self, id: u64) -> bool {
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let Some(object) = self.tree_.as_mut().and_then(|tree| tree.OutputNodeMut(id)) else {
            return false;
        };
        if !object.StyleRef().HasEffectiveAppearance() {
            return false;
        }
        object
            .SetSubtreeShouldDoFullPaintInvalidation(foundation::PaintInvalidationReason::kSubtree);
        true
    }

    /// The caller admits only unchanged styles and known scroll owners. Keep
    /// the resident scroll fast path and its result-identity fallback inside
    /// the engine that owns the source objects.
    ///
    /// The update runs on the resident result, which stays published
    /// (PaintLayerScrollableArea::UpdateScrollOffset on the live LayoutBox);
    /// no result leaves the engine.
    ///
    /// A scroll offset is not a layout input: the scrollers' areas already
    /// hold their offsets and carry SetNeedsPaintPropertyUpdate
    /// (`scrolled_ids_`); this refreshes only their paint properties. A dirty tree returns
    /// to the caller for the ordinary Layout pass. The result names the reason whenever
    /// the retained-geometry path was not taken.
    #[doc(hidden)]
    pub fn UpdateScrollLayout(
        &mut self,
        scroll_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        let Some(paint) = self.registry_.paint.as_ref().map(Arc::clone) else {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
        };
        paint.UpdateScroll(LayoutPaintPass(self), scroll_only, refresh_cull_rect)
    }

    // cpp: layoutng/layout_engine.h:24-25
    // cpp: layoutng/layout_engine.cc:20-73
    fn RunLayout(
        &mut self,
        root: &mut LayoutObject,
        space: &FrameLayoutState,
    ) {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.RunLayout");
        self.geometry_current_ = false;
        let mut heap_scope = LayoutHeapScope::new();
        let reuse_candidate = !root.FrameViewNeedsLayout();
        let perform_layout =
            crate::internal::layout_view::layout_subtree_root_list::PerformLayoutScope::new(root);
        InitStringStatics();
        Length::Initialize();

        let transaction = crate::layout_commit::LayoutCommitTransaction::Begin(root, space);
        let root_box = DynamicTo::<LayoutBox>(root as *mut LayoutObject);
        if root_box.is_null() {
            std::panic::panic_any(LayoutEngineError::InvalidArgument(
                "LayoutObject root must be a LayoutBox",
            ));
        }

        let previous_result = if unsafe { &*root_box }.GetLayoutResults().is_empty() {
            std::ptr::null()
        } else {
            unsafe { &*root_box }.GetLayoutResult(0)
        };
        let missing_forms = self.registry_.objects.forms.is_none();
        let missing_float = self.registry_.objects.floats.is_none();

        // These facts change with LayoutObject topology or style ownership,
        // both of which invalidate tree_facts_ at the mutation boundary. A
        // viewport constraint update keeps that ownership stable, so do not
        // walk the entire resident tree before every incremental layout.
        let facts = *self
            .tree_facts_
            .get_or_insert_with(|| collect_layout_tree_facts(root, &self.registry_.objects));
        trace.set("objects", facts.object_count as f64);
        if missing_float && facts.has_floating_object {
            std::panic::panic_any(UnsupportedLayout::new(
                "float layout module is not installed",
            ));
        }
        if missing_forms && facts.has_form_control {
            std::panic::panic_any(UnsupportedLayout::new(
                "forms layout module is not installed",
            ));
        }

        let constraints = {
            let _constraints = crate::layout_invalidation::trace_span(
                crate::layout_invalidation::TracePhase::PrepareConstraints,
            );
            crate::internal::boundary::input::PrepareConstraints(
                root.StyleRef(),
                space,
                facts.contains_annotations,
            )
        };
        let _layout_pass = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let _svg_resource_tree =
            crate::internal::layout_pass_scope::SVGResourceTreeScope::new(self.tree_.as_ref());
        let reuses_prepared_fonts = transaction.Environment().ReusesPreparedFonts();
        trace.set("reuses_prepared_fonts", reuses_prepared_fonts as u8 as f64);
        trace.set(
            "tree_relations_dirty",
            self.tree_relations_dirty_ as u8 as f64,
        );
        {
            let _prepare =
                crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::PrepareTree);
            crate::internal::boundary::layout_boundary::PrepareLayoutObjectTree(
                root,
                space,
                &constraints,
                reuses_prepared_fonts,
                self.tree_relations_dirty_,
                self.shape_image_inputs_dirty_,
                self.document_image_container_dirty_,
                self.targeted_font_objects_.as_deref(),
            );
        }
        self.tree_relations_dirty_ = false;
        self.targeted_font_objects_ = Some(Vec::new());
        let block_node = BlockNode::new(root_box);
        trace.set(
            "root_cached_results",
            unsafe { &*root_box }.GetLayoutResults().len() as f64,
        );
        trace.set(
            "root_skips_layout_cache",
            unsafe { &*root_box }.ShouldSkipLayoutCache() as u8 as f64,
        );
        let mut algorithm = browser_tracing::span("layout", "LayoutEngine.AlgorithmDispatch");
        let reuse_trace = crate::layout_reuse::LayoutReuseTraceSession::begin(browser_tracing::enabled());
        let mut scroll_anchor_adjustments = ScrollAnchoringAdjustmentScope::new();
        // The extracted host publishes one complete root layout transaction.
        // Delay provisional scrollbar clamps until all nested relayouts settle,
        // then resolve them before sticky properties and the result are published.
        let clamp_scope = crate::internal::scroll_layout_scope::DelayScrollOffsetClampScope::new();
        // LocalFrameView::PerformLayout (local_frame_view.cc:767-826).
        // A subtree pass replaces the clean ancestor results. The normal
        // root cache lookup below also checks this frame's constraints.
        let subtree_count = perform_layout.LayoutSubtrees();
        algorithm.set("subtree_layout_roots", subtree_count as f64);
        let result = block_node.Layout(
            &constraints,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        drop(clamp_scope);
        let reuse_stats = reuse_trace.finish();
        algorithm.set("reuse_lookups", reuse_stats.lookups as f64);
        algorithm.set("reuse_hits", reuse_stats.hits as f64);
        algorithm.set("reuse_needs_layout", reuse_stats.needs_layout as f64);
        algorithm.set("reuse_simplified", reuse_stats.simplified_layouts as f64);
        algorithm.set("reuse_lines", reuse_stats.line_reuses as f64);
        algorithm.set("reuse_lookup_us", reuse_stats.lookup_ns as f64 / 1_000.0);
        drop(algorithm);
        PrepareLayoutHeapForPointerQueries();
        // LocalFrameView performs this queue at the end of the animation-frame
        // layout phase in Chromium. Do it before publishing fragments so the
        // one canonical scroll owner feeds PrePaint and the compositor.
        scroll_anchor_adjustments.Perform();
        trace.set(
            "layout_result_reused",
            (result == previous_result) as u8 as f64,
        );
        if result.is_null() || unsafe { &*result }.Status() != EStatus::kSuccess {
            std::panic::panic_any(LayoutEngineError::RuntimeError(
                "BlockNode::Layout did not produce a successful result",
            ));
        }
        // LocalFrameView::PerformPostLayoutTasks runs ExecutePendingStickyUpdates
        // once after layout; scroll clamps and anchoring above have settled the
        // scroll positions the sticky offsets read.
        layout_fragment_sticky_layout_commit::execute_pending_sticky_updates_after_layout(root);
        // BlockNode stores the result on the LayoutBox; the tree owns its lifetime.
        // Publication uses the same font bindings and layout pass as the
        // source result, before committing the environment.
        transaction.Commit(root);
        // FrameSelection::DidLayout recomputes offsets against OffsetMapping,
        // independently of whether an embedder requests paint inputs.
        if let Some(tree) = self.tree_.as_ref() {
            tree.EditingState().selections.layout_selection.borrow_mut().SetHasPendingSelection();
        }
        self.shape_image_inputs_dirty_ = false;
        self.document_image_container_dirty_ = false;
        if reuse_candidate && result == previous_result {
            heap_scope.AllowUnchangedReuse();
        }
    }
}

mod layout_algo_inline_engine_password_echo;

mod layout_algo_forms_slider_track_geometry;

mod layout_algo_forms_spin_button_geometry;

#[cfg(feature = "translation_in_progress")]
pub use layout_output::{EditingFindBlockIdentity, EditingFindMapping, EditingFindStyleFacts};
