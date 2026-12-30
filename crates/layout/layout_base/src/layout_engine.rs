#![allow(non_snake_case)]

use foundation::{DynamicTo, InitStringStatics, LayoutHeapScope, PrepareLayoutHeapForPointerQueries, UnsupportedLayout};
use foundation::{Length};
use crate::fragment_tree::{FragmentPaintData, LayoutResultHandle};
use crate::layout_result::EStatus;
use std::{collections::HashSet, rc::Rc, sync::Arc};

use crate::editing_state::LayoutEditingState;
use crate::internal::layout_object_builder::LayoutObjectTree;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

use crate::internal::block_node::BlockNode;
use crate::internal::boundary::layout_boundary::{
    EnsureBoundaryStyleIndices, RefreshCompatibleNodeInputCache, RefreshCompatiblePaintCache, ScrollPaintPropertyIndex,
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
use crate::layout_boundary_support::LayoutUpdateKind;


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
pub use self::engine::observers::intersection_observer_geometry::NativeIntersectionRoot;
pub use self::engine::scroll::scroll_anchor_suppression::SuppressScrollAnchorScope;
pub use self::engine::selection::document_markers::DocumentMarkerInvalidationType;

mod layout_output;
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
    PaintFragmentLease, PaintLayerClipGeometry, PaintLayoutObjectIdentity,
    PaintObjectFragmentCursors, TableFocusgroupCursor,
};
pub use layout_output::{
    MathMLAxisHeight, MathMLFractionLineThickness, MathMLRadicalVerticalGapAndRuleThickness,
    MathMLOperatorGlyphRuns,
};

// Rust panic payloads retain the two standard C++ failure categories emitted
// by this entry point; unsupported modules use foundation::UnsupportedLayout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutEngineError {
    InvalidArgument(&'static str),
    RuntimeError(&'static str),
}

mod layout_fragment_prepaint_input_update;
use layout_fragment_prepaint_input_update::{
    UpdateFragmentPaintStyle, VisitMutablePaintInputs,
};
mod layout_fragment_engine_paint_update;
mod layout_fragment_layout_paint_output;
mod layout_fragment_retained_scroll_refresh;
mod layout_fragment_sticky_layout_commit;
mod layout_invalidation_constraint_equivalence;
use layout_invalidation_constraint_equivalence::{SameImageCatalogGeometry, SameShapeImageCatalog};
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
/// Mutations of the engine-owned input tree.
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
    /// The DOM's synchronous layout-tree work. Blink's DOM calls Layout
    /// directly inside Document::UpdateStyleAndLayoutTree
    /// (core/dom/document.cc:2625-2672; StyleEngine::RebuildLayoutTree ->
    /// Element::RebuildLayoutTree -> Element::ReattachLayoutTree, which runs
    /// Node::DetachLayoutTree then Element::AttachLayoutTree through
    /// LayoutTreeBuilderForElement / LayoutTreeBuilderForText,
    /// core/dom/layout_tree_builder.cc) and Document::Shutdown
    /// (core/dom/document.cc:3315-3428, DetachLayoutTree at 3428). This lends
    /// the engine's resident tree to the callback for one synchronous
    /// transaction; [`LayoutTreeUpdate`] carries those operations under their
    /// Blink names.
    TreeUpdate(&'a mut dyn FnMut(&mut LayoutTreeUpdate<'_>)),
    /// Element::RecalcOwnStyle / Text::RecalcTextStyle -> LayoutObject::SetStyle
    /// (core/dom/element.cc, core/dom/text.cc, core/layout/layout_object.cc:
    /// 2991-3030): the element's new ComputedStyle, borrowed from its DOM
    /// owner, installed on its resident LayoutObjects and the LayoutTexts that
    /// take it, with the document resource bindings Blink keeps beside the
    /// style. `retain_layout_result` names the paint-only lifecycle
    /// (LocalFrameView::UpdateLifecyclePhases without layout): only a
    /// StyleDifference that keeps geometry is admitted, on the resident
    /// result.
    SetStyle {
        node_id: u64,
        style: &'a StyleComputedStyle,
        resources: &'a crate::style_projection::StyleResourceBindings<'a>,
        retain_layout_result: bool,
    },
    /// LayoutObject::UpdateFromElement (core/layout/layout_object.h, the
    /// LayoutImage / LayoutVideo / form-control overrides) with the
    /// Element::AttributeChanged / resource-observer layout invalidation
    /// (SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
    /// kAttributeChanged)): element state the LayoutObject reads from its
    /// node changed without a ComputedStyle change.
    UpdateFromElement {
        node_id: u64,
    },
    PaintStyle {
        node_id: u64,
        style: &'a StyleComputedStyle,
        resources: &'a crate::style_projection::StyleResourceBindings<'a>,
    },
    ScrollOffset {
        node_id: u64,
        offset: crate::internal::layout_input::Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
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
    // Wave E: scroll
    /// Scroll-family commands. `apply_mutation` runs them before any generic
    /// mutation bookkeeping, exactly as their former direct entry points did.
    Scroll(ScrollMutation),
    // Wave E: selection
    Selection(crate::layout_selection::SelectionMutation<'a>),
    // Wave E: pointer
    /// Pointer scrollbar/resizer commands on a resident
    /// PaintLayerScrollableArea (scrollbar.cc, pointer_event_manager.cc).
    Pointer(crate::engine::pointer::pointer_scroll_controls::PointerMutation<'a>),
    /// Document::InvalidatePendingSVGResources (core/dom/document.cc:
    /// 3279-3285) for one entry the DOM scheduled, with the SVGElement
    /// notifications Blink's DOM sends straight to a resource LayoutObject
    /// (SVG{ClipPath,Mask,Gradient,Pattern}Element::SvgAttributeChanged /
    /// ChildrenChanged -> LayoutSVGResourceContainer::InvalidateCache,
    /// SVGStopElement::DidRecalcStyle, SVGFilterElement::
    /// InvalidateFilterChain / PrimitiveAttributeChanged,
    /// InvalidateAncestorChainResources) and LocalSVGResource::TargetChanged
    /// (svg_resource.cc:217-228). Unlike `UpdateFromElement` it never marks
    /// the resource for layout: InvalidateCache only drops the resource's
    /// caches and invalidates its clients.
    SVGResourceInvalidation(&'a crate::internal::svg_resource_hooks::SVGResourceInvalidation),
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

/// Scroll-family commands carried by [`LayoutMutation::Scroll`].
pub enum ScrollMutation {
    /// ScrollableArea::SetScrollbarsHiddenIfOverlay on the resident scrollable
    /// area of `node_id`; `ApplyMutation` returns whether the state changed.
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
/// (`PaintFragmentCursor::PaintDataMut`), one writer at a time on the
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

    /// Visit every fragment's Paint sidecar for writing. The sidecars are
    /// FragmentData's `mutable` members, written through this shared borrow.
    pub fn VisitPaintInputsMut(&self, visitor: impl FnMut(&mut FragmentPaintData)) {
        layout_fragment_layout_paint_output::visit_paint_inputs_mut(self, visitor)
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
    /// The pending paint-only SetStyle inputs (`LayoutMutation::SetStyle` with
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
    /// Rust boundary output, populated by a successful Layout(). The source
    /// layout algorithm and LayoutObject lifetime remain unchanged.
    fragments: Option<LayoutResultHandle>,
    /// Last committed source result after its geometry was invalidated. Keep
    /// the owner alive while LayoutNG may reuse child PhysicalFragments.
    /// This is never exposed as current output or used as paint geometry.
    invalidated_fragments_: Option<LayoutResultHandle>,
    /// A measurement-only layout replaced the root LayoutResult after the
    /// last publication. No published handle (resident or Page-owned) may be
    /// adopted as current until the next paint lifecycle publishes again.
    published_result_stale_: bool,
    output_kind: LayoutUpdateKind,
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
    scroll_paint_index_: Option<ScrollPaintPropertyIndex>,
    // A Paint publication defers its scroll directory until a scroll asks for
    // it from the publication's fragment cursor, valid for that result until
    // the next publication or invalidating mutation.
    pub(crate) scroll_paint_index_replay_pending_: bool,
    // Chromium retains FragmentData/property directories across lifecycle
    // updates. A stale directory is never queried, but its allocation storage
    // can seed the replacement built after the next successful layout.
    scroll_paint_index_spare_: Option<ScrollPaintPropertyIndex>,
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
    shape_coverage_:
        Option<&'static dyn layout_geometry::shape_coverage::ShapeCoverageRasterizer>,
    algorithms_: LayoutAlgorithmSet,
    objects_: LayoutObjectFactorySet,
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
    // `UpdateSettled(Paint)` certifies them (PrePaintInputUpdate::
    // AnimatedNodes) without layout.
    animated_paint_inputs_pending_: bool,
    // `UpdateSettled` ran a provisional pass that found host font queries
    // and no input reached the engine since (every `ApplyMutation` clears
    // it): the next `UpdateSettled` finishes on that resident result.
    provisional_result_settled_: bool,
}

/// What [`LayoutEngine::UpdateSettled`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettledLayoutUpdate {
    /// Layout or its published output advanced (false: the resident result
    /// still describes the current inputs).
    pub updated: bool,
    /// The provisional pass collected system-font queries the embedding
    /// must complete before the result is final (FontCache's platform
    /// lookups, which Blink makes synchronously inside layout). Nothing was
    /// published; the caller completes the queries, applies the resulting
    /// font invalidation (`FontFallbackChanged`, `FontCatalogChanged`) or
    /// none, and calls `UpdateSettled` again.
    pub font_pending: bool,
    /// LocalFrameView::UpdateLayout ran: the LayoutView (or a pending
    /// subtree layout root) needed layout when the call began
    /// (local_frame_view.cc LocalFrameView::UpdateLayout runs only while
    /// NeedsLayout()). Publishing the PrePaint inputs of a layout-clean
    /// result, or the paint-only input refresh, is not a layout.
    pub laid_out: bool,
}

impl LayoutEngine {

    fn CachedScrollIndexObjects(
        &mut self,
    ) -> Option<(Arc<Vec<*mut LayoutObject>>, Arc<Vec<*mut LayoutObject>>)> {
        // An index built before an object left the tree names destroyed
        // objects: drop it so the scroll index walks the live tree instead.
        if let Some(tree) = self.tree_.as_mut() {
            self.boundary_cache_.ValidateTopology(tree.RootMut());
        }
        EnsureBoundaryStyleIndices(&mut self.boundary_cache_);
        (!self.boundary_cache_.source_objects.is_empty()).then(|| {
            (
                Arc::clone(&self.boundary_cache_.source_objects),
                Arc::clone(&self.boundary_cache_.sticky_objects),
            )
        })
    }

    // cpp: layoutng/layout_engine.h:21-23
    /// The selected algorithms, independent of resident document state.
    pub fn Registry(&self) -> LayoutRegistry {
        LayoutRegistry {
            algorithms: self.algorithms_,
            objects: self.objects_,
            shape_coverage: self.shape_coverage_,
        }
    }

    pub fn new(registry: &LayoutRegistry) -> Self {
        Self::new_in(registry, Default::default())
    }

    pub fn new_in(registry: &LayoutRegistry, allocator: memory_allocator::MemoryAllocator) -> Self {
        registry.algorithms.validate_performance_ownership();
        registry.objects.validate_virtual_overrides();
        Self {
            fragments: None,
            invalidated_fragments_: None,
            published_result_stale_: false,
            output_kind: LayoutUpdateKind::Paint,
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
            scroll_paint_index_: None,
            scroll_paint_index_replay_pending_: false,
            scroll_paint_index_spare_: None,
            pending_scroll_ids_: HashSet::new(),
            scrolled_ids_: HashSet::new(),
            pending_paint_ids_: HashSet::new(),
            pending_inline_ink_ids_: HashSet::new(),
            pending_subtree_layout_id_: None,
            shape_coverage_: registry.shape_coverage,
            algorithms_: registry.algorithms,
            objects_: registry.objects,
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
    /// trees are attached through `LayoutMutation::TreeUpdate`.
    #[doc(hidden)]
    pub fn ReplaceLayoutTreeForTesting(&mut self, mut tree: LayoutObjectTree) {
        if let Some(controller) = &self.autoscroll_controller_ {
            tree.SetAutoscrollController(controller);
        }
        self.boundary_cache_.Clear();
        self.tree_facts_ = None;
        self.fragments = None;
        self.invalidated_fragments_ = None;
        self.tree_ = Some(tree);
        self.tree_relations_dirty_ = true;
        self.targeted_font_objects_ = None;
        self.pending_paint_ids_.clear();
        self.pending_inline_ink_ids_.clear();
        if let Some(index) = self.scroll_paint_index_.take() {
            self.scroll_paint_index_spare_ = Some(index);
        }
        self.pending_scroll_ids_.clear();
        self.scrolled_ids_.clear();
        self.scroll_paint_index_replay_pending_ = false;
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
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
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
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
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
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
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
                .NeedsLayout(),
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
        Some((root.SlowFirstChild().is_null(), root.NeedsLayout()))
    }
    pub fn ForceInitialLayoutForEmptyView(&mut self) -> bool {
        let Some(tree) = self.tree_.as_mut() else {
            return false;
        };
        let root = tree.RootMut();
        if !root.SlowFirstChild().is_null() || root.NeedsLayout() {
            return false;
        }
        root.SetNeedsLayoutWithMarking(
            std::ptr::addr_of!(crate::internal::layout_invalidation_reason::kAddedToLayout),
            crate::internal::layout_object::MarkingBehavior::kMarkOnlyThis,
        );
        true
    }
    /// ImageLoader::UpdateLayoutObject on the resident native LayoutImage.
    /// The LayoutImageResource callback owns the completed-candidate swap;
    /// DOM's ordinary geometry mutation still owns lifecycle invalidation.
    pub fn UpdateHTMLImageResource(
        &mut self,
        node_id: u64,
        update: image_resource::ImageResourceContentUpdate,
    ) -> Option<HTMLImageResourceUpdate> {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(object) = self
            .tree_
            .as_mut()
            .and_then(|tree| tree.GetLayoutObjectForNodeMut(node_id))
            .map(std::ptr::from_mut)
        else {
            return None;
        };
        // ImageLoader is shared by image-like HTML elements (including video
        // poster handling), while this entry point is specifically
        // ImageLoader::UpdateLayoutObject for LayoutImage. Keep the native
        // type admission ahead of the LayoutImageResource facts query and
        // downcast; specialized media objects use their own updater below.
        if !unsafe { &*object }.IsLayoutImage() {
            return None;
        }
        let query = self
            .objects_
            .replaced_image_resource_facts
            .expect("LayoutImageResource facts query is not installed");
        let replaced = object.cast::<crate::internal::layout_replaced::LayoutReplaced>();
        let before = query(unsafe { &*replaced });
        if !LayoutTreeBuilder::UpdateHTMLImageResource(unsafe { &mut *object }, update) {
            return None;
        }
        let after = query(unsafe { &*replaced });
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
        RefreshCompatiblePaintCache(&mut self.boundary_cache_);
        self.pending_paint_ids_.insert(node_id);
        self.tree_facts_ = None;
        Some(HTMLImageResourceUpdate { needs_layout })
    }
    /// HTMLVideoElement's poster ImageLoader installs its same retained
    /// ImageResourceContent on LayoutVideo's inherited LayoutImageResource.
    pub fn UpdateVideoPosterResource(
        &mut self,
        node_id: u64,
        update: image_resource::ImageResourceContentUpdate,
    ) -> Option<VideoLayoutUpdate> {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let object = self
            .tree_
            .as_mut()
            .and_then(|tree| tree.GetLayoutObjectForNodeMut(node_id))
            .map(std::ptr::from_mut)?;
        if !LayoutTreeBuilder::UpdateVideoPosterResource(unsafe { &mut *object }, update) {
            return None;
        }
        let needs_layout = self
            .tree_
            .as_ref()
            .expect("video native tree")
            .Root()
            .NeedsLayout();
        RefreshCompatiblePaintCache(&mut self.boundary_cache_);
        self.pending_paint_ids_.insert(node_id);
        self.tree_facts_ = None;
        Some(VideoLayoutUpdate { needs_layout })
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
        LayoutPassScope::new(&self.algorithms_, &self.objects_)
    }

    /// Commit the canonical FrameSelection's borrowed flat-tree projection.
    /// Layout owns SelectionPaintRange and the resident SelectionState bits.
    pub fn CommitLayoutSelection<I: Iterator<Item = u64> + Clone>(
        &mut self,
        range: Option<crate::layout_selection::LayoutSelectionRange<I>>,
        hidden: bool,
    ) -> bool {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(tree) = self.tree_.as_mut() else {
            return false;
        };
        let editing = tree.EditingState();
        let changed = editing
            .selections
            .layout_selection
            .borrow_mut()
            .Commit(tree, range, hidden);
        self.RefreshSelectionPaintInputs(&changed.paint_objects);
        changed.committed
    }
    /// Read the original committed LayoutSelection. The Page adapter runs
    /// Commit against canonical raw positions before entering this query.
    /// selection_controller.cc145-160: only the two original endpoint
    /// objects/layers are queried; no full-tree scan or DOM dirty flag.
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
    pub fn MarkSelectionEndpointPaintingLayerNeedsRepaint(&mut self, node_id: u64) {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(tree) = self.tree_.as_ref() else {
            return;
        };
        let Some(object) = tree.GetLayoutObjectForNode(node_id) else {
            return;
        };
        if let Some(layer) = unsafe { object.PaintingLayerDefault().as_mut() } {
            layer.SetNeedsRepaint();
        }
    }
    pub fn AbsoluteLayoutSelectionBounds(&self) -> gfx::Rect {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(tree) = self.tree_.as_ref() else {
            return gfx::Rect::default();
        };
        let editing = tree.EditingState();
        let bounds = editing
            .selections
            .layout_selection
            .borrow()
            .AbsoluteSelectionBounds(tree);
        bounds
    }
    pub fn InvalidateStyleAndPaintForSelection(
        &mut self,
    ) -> crate::layout_selection::SelectionStyleAndPaintInvalidation {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(tree) = self.tree_.as_mut() else {
            return Default::default();
        };
        let editing = tree.EditingState();
        let mut effects = editing
            .selections
            .layout_selection
            .borrow()
            .InvalidateStyleAndPaintForSelection(tree);
        self.RefreshSelectionPaintInputs(&effects.paint_objects);
        effects.paint_objects.clear();
        effects
    }

    pub(crate) fn RefreshSelectionPaintInputs(&mut self, objects: &[*mut LayoutObject]) {
        let Some(fragments) = self.fragments.as_ref() else {
            return;
        };
        let root = PaintFragmentCursor::FromHandle(fragments);
        let mut seen_objects = std::collections::HashSet::new();
        let mut seen_fragments = std::collections::HashSet::new();
        for &object in objects {
            let mut current = object;
            while let Some(object) = unsafe { current.as_ref() } {
                if !seen_objects.insert(current) {
                    break;
                }
                root.VisitSelectionInputsForObject(object,&mut|cursor|{
                    if cursor.PaintDataOption().is_none()||!seen_fragments.insert(cursor.FragmentInstanceId()){return;}
                    let source=cursor.Cursor().GetLayoutObject();
                    let data=unsafe{cursor.PaintDataMut()};
                    data.pre_paint_invalidation=crate::internal::boundary::layout_boundary::ExportSelectionPrePaintInvalidation(source);
                });
                current = object.Parent();
            }
        }
    }

    /// CaretDisplayItemClient::UpdateStyleAndLayout, cc:272-299. Page routes
    /// only the previous/current anchor ids; Layout retains native ownership,
    /// kCaret invalidation and targeted resident PrePaint input publication.
    pub fn InvalidateBlockCaretText(&mut self, anchors: &[u64]) {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(tree) = self.tree_.as_mut() else {
            return;
        };
        let mut objects = Vec::new();
        for &anchor in anchors {
            objects.extend(tree.InvalidateCaretTextPaint(anchor));
        }
        self.RefreshSelectionPaintInputs(&objects);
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

    /// The frame's initial state, installed before any tree exists
    /// (LocalFrameView construction: the Page's settings and the frame's
    /// first layout size). No client is notified: nothing is resident yet.
    pub fn InitializeFrameState(
        &mut self,
        environment: Arc<crate::internal::layout_input::FrameEnvironment>,
        available_size: crate::internal::layout_input::Size,
        viewport: Option<crate::internal::layout_input::ViewportGeometry>,
    ) {
        debug_assert!(self.tree_.is_none(), "initial frame state precedes the tree");
        let state = Rc::make_mut(&mut self.frame_state_);
        state.ApplyFrameEnvironment(&environment);
        state.available_size = available_size;
        state.viewport = viewport;
        if let Some(handle) = &state.font_engine {
            state.fonts = handle.with_mut(|engine| engine.ResolvedFaces());
        }
        self.frame_environment_ = Some(environment);
    }

    fn RootPointer(&mut self) -> *mut LayoutObject {
        self.tree_
            .as_mut()
            .expect("apply a tree mutation before Layout")
            .RootMut() as *mut LayoutObject
    }

    /// Publish the source result only after layout and Paint-data population
    /// succeed. A rejected pass cannot leave the previous result visible.
    pub fn Layout(&mut self) {
        self.UpdateLayoutOutput(LayoutUpdateKind::Paint);
    }

    /// Advance Paint layout when source inputs are dirty. The boolean mirrors
    /// LayoutView::UpdateLayout's lifecycle result for the host: `false` means
    /// the resident source result and its committed Paint artifact still
    /// describe the current inputs.
    pub fn LayoutIfNeeded(&mut self) -> bool {
        self.UpdateLayoutOutput(LayoutUpdateKind::Paint)
    }

    /// Flush source layout and publish only CSSOM geometry. This output has
    /// no paint population and cannot enter retained paint update paths.
    pub fn UpdateLayout(&mut self) {
        self.UpdateLayoutOutput(LayoutUpdateKind::Layout);
    }

    /// Flush CSSOM geometry and report whether source layout/output advanced.
    pub fn UpdateLayoutIfNeeded(&mut self) -> bool {
        self.UpdateLayoutOutput(LayoutUpdateKind::Layout)
    }
    /// A borrow of resident output. Consumers receive values and scoped
    /// fragment access, never the engine's source object ownership.
    pub fn Output(&self) -> Option<LayoutOutput<'_>> {
        LayoutOutput::from_resident(self)
    }

    fn UpdateLayoutOutput(&mut self, purpose: LayoutUpdateKind) -> bool {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.Layout");
        // LayoutView::UpdateLayout returns immediately once Blink's lifecycle
        // is layout-clean. Keep the same boundary here: a coalesced resize can
        // deliver the already-active constraints again, and a TreeUpdate that
        // finds its LayoutView resident (HasLayoutView, no attach) leaves
        // both the source result and its fragment-local Paint data current.
        // Paint output is a strict superset of layout-only output, while the
        // reverse still requires Paint-data population.
        let has_current_output =
            layout_reuse_engine_output_reuse::has_current_output(self, purpose);
        if has_current_output && purpose == LayoutUpdateKind::Paint && !self.scrolled_ids_.is_empty()
        {
            // A layout-clean tree whose scrollers carry only
            // SetNeedsPaintPropertyUpdate (PaintLayerScrollableArea::
            // UpdateScrollOffset, paint_layer_scrollable_area.cc:427-453):
            // LocalFrameView::UpdateLayout has nothing to do, and the paint
            // property update runs on the resident result in place.
            let scroll = self.UpdateScrollLayout(true, false);
            trace.set("scroll_properties_refreshed", 1.0);
            trace.set("scroll_layout_fallback", scroll.FallbackTraceValue());
            if scroll.update.is_some() {
                return true;
            }
        } else if has_current_output {
            layout_fragment_sticky_layout_commit::execute_pending_sticky_updates_for_clean_layout(
                self,
            );
            trace.set("clean_output_reused", 1.0);
            return false;
        }
        // Publishing the scroll property index lazily allocates FragmentData
        // for the newly laid out fragments. Keep the heap active through
        // publication, including when an embedder calls Layout directly.
        let mut publication_scope = LayoutHeapScope::new();
        publication_scope.AllowUnchangedReuse();
        let preparation = layout_commit_engine_layout_publish::begin_layout_output(self, purpose);
        trace.set(
            "measurement",
            (purpose == LayoutUpdateKind::Layout) as u8 as f64,
        );
        // Chromium republishes the LayoutResult owner and keeps paint-local
        // data on FragmentData. A targeted relayout cannot splice a copied
        // Rust fragment subtree because no such tree exists.
        trace.set("targeted_layout", preparation.targeted_layout as u8 as f64);
        let constraints = self.frame_state_.clone();
        let layout_result = self.RunPaintLayoutLifecycle(
            unsafe { &mut *preparation.root },
            &constraints,
            true,
            purpose,
        );
        if let Some(fragments) = layout_result {
            layout_commit_engine_layout_publish::publish_layout_output(
                self,
                preparation.root,
                purpose,
                fragments,
            );
            trace.set("published", 1.0);
        }
        true
    }

    /// Refresh Paint inputs on the resident layout result without running
    /// layout. Blink's paint-only style path updates ObjectPaintProperties from
    /// the existing layout geometry; transform/opacity animation samples must
    /// not turn into a full layout solely to refresh the fragment snapshot.
    ///
    /// The DOM adapter may conservatively classify an update as paint-only.
    /// The source tree is the final guard: if synchronization marked any
    /// layout object dirty, reject this path and let the caller run Layout().
    /// Finish a measurement-only update on a settled LayoutResult without
    /// exporting fragment-local Paint data. Document::UpdateStyleAndLayoutFor
    /// Node stops at LayoutClean: geometry queries read the resident
    /// LayoutObjects, and FragmentData is only brought up to date by the next
    /// PrePaint. If layout replaced the published result, retire that
    /// publication so the paint lifecycle republishes from the current one.
    /// Returns false when the root has no settled result.
    pub fn FinishLayoutWithoutPaintPublication(&mut self) -> bool {
        let Some(tree) = self.tree_.as_ref() else {
            return false;
        };
        let root = tree.Root();
        let root_box = DynamicTo::<LayoutBox>(root as *const LayoutObject);
        if root_box.is_null() || root.NeedsLayout() {
            return false;
        }
        let root_box = unsafe { &*root_box };
        if root_box.GetLayoutResults().is_empty() || root_box.GetLayoutResult(0).is_null() {
            return false;
        }
        let current = root_box.GetLayoutResult(0) as usize;
        if self.boundary_cache_.fragment_identity_result != current {
            // Keep the superseded owner alive like any invalidated result,
            // but never expose it, or a Page-held copy, as current output.
            if let Some(published) = self.fragments.take() {
                self.invalidated_fragments_ = Some(published);
            }
            self.published_result_stale_ = true;
        }
        true
    }

    /// Build the deferred scroll directory of the current Paint publication
    /// from its fragment cursor. Publications no longer pay for it every
    /// frame; only a scroll that needs the targeted refresh does.
    pub(crate) fn EnsureScrollPaintIndex(&mut self, fragments: &LayoutResultHandle) {
        if !self.scroll_paint_index_replay_pending_ || self.scroll_paint_index_.is_some() {
            return;
        }
        self.scroll_paint_index_replay_pending_ = false;
        if self.tree_.is_none() {
            return;
        }
        let root = self.RootPointer();
        let reuse = self.scroll_paint_index_spare_.take();
        let cached_objects = self.CachedScrollIndexObjects();
        let _pass = crate::internal::layout_pass_scope::LayoutPassScope::new(
            &self.algorithms_,
            &self.objects_,
        );
        let index = ScrollPaintPropertyIndex::new(
            unsafe { &mut *root },
            fragments,
            cached_objects,
            reuse,
        );
        self.scroll_paint_index_ = Some(index);
    }

    /// The paint-input step of the Layout lifecycle that needs no relayout
    /// (see `PrePaintInputUpdate`). It changes the resident FragmentData
    /// sidecars in place and reports whether the resident result is current
    /// for PrePaint; false means the caller must run layout. PrePaint then
    /// borrows the result through `GetLayoutResult`.
    pub fn UpdatePrePaintInputs(&mut self, update: PrePaintInputUpdate) -> bool {
        match update {
            PrePaintInputUpdate::Document => self.publish_paint_data(),
            PrePaintInputUpdate::PendingNodes => {
                self.refresh_targeted_paint_inputs()
            }
            PrePaintInputUpdate::AnimatedNodes => {
                self.refresh_targeted_paint_data()
            }
        }
    }

    /// Deliver the resource-observer notification for document images whose
    /// embedding environment changed while source geometry stayed resident.
    pub fn NotifyDocumentImageEnvironmentChanged(
        &mut self,
        images: &[crate::internal::layout_input::PaintImage],
    ) -> usize {
        let invalidated = self
            .tree_
            .as_mut()
            .map_or(0, |tree| tree.InvalidateDocumentImageClients(images));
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
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        let Some(tree) = self.tree_.as_mut() else {
            return 0;
        };
        let current =
            crate::internal::layout_object_builder::PaintResourceFacts::FromPaintResources(current);
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        previous
            .iter()
            .map(|previous| {
                tree.InvalidatePaintResourceClients(
                    &crate::internal::layout_object_builder::PaintResourceFacts::FromPaintResources(
                        previous,
                    ),
                    &current,
                )
            })
            .sum()
    }

    /// LayoutView::GetPhysicalFragment(0): the borrowed root fragment of the
    /// resident layout result (core/layout/layout_view.cc). Paint and
    /// Interaction borrow it for the duration of their step; reading it does
    /// not clone fragments or run layout. None before the first Paint-ready
    /// layout, or after a measurement-only layout replaced the result, until
    /// the next paint lifecycle publishes it.
    pub fn GetLayoutResult(&self) -> Option<LayoutPaintOutput<'_>> {
        LayoutPaintOutput::from_resident(self.fragments.as_ref()?, self)
    }

    /// Internal retained-scroll path. The caller must already own fragments and
    /// prove that styles are unchanged. It compares the stored source result
    /// before/after layout, then publishes a changed result or refreshes the
    /// retained result's scroll paint properties. This method publishes no
    /// result and is not the ordinary Page layout entry point.
    #[doc(hidden)]
    pub fn RunLayoutWithoutPublication(&mut self) {
        layout_commit_engine_layout_publish::run_layout_without_publication(self)
    }

    /// Run the host-effect/font discovery pass without publishing a result.
    /// The final pass publishes into the preceding committed FragmentData,
    /// matching Chromium's retained PrePaint lifecycle.
    pub fn RunProvisionalLayoutWithoutPublication(&mut self) {
        layout_commit_engine_layout_publish::run_provisional_layout_without_publication(self)
    }

    /// LocalFrameView::UpdateLayout for `purpose` with Layout choosing its
    /// own scope (local_frame_view.cc:854; the lifecycle target is
    /// kLayoutClean for `LayoutUpdateKind::Layout`, Document::
    /// UpdateStyleAndLayout, and the PrePaint input step for
    /// `LayoutUpdateKind::Paint`, RunStyleAndLayoutLifecyclePhases):
    /// - a layout-clean result with paint-only inputs updates the resident
    ///   FragmentData in place: the pending paint-only SetStyle inputs
    ///   (LayoutObject::SetStyle with diff.NeedsPaintInvalidationOnly ->
    ///   SetNeedsPaintPropertyUpdate) or the animated paint styles
    ///   (`PaintStyle`), with no layout;
    /// - a current result returns at once (LayoutView::UpdateLayout's clean
    ///   early return), refreshing only scrolled areas' paint properties;
    /// - otherwise a provisional pass runs first. When it collected
    ///   system-font queries the result reports `font_pending` and publishes
    ///   nothing (Rechrom gap: Blink's FontCache answers synchronously
    ///   inside layout); the next call, with no input in between, finishes
    ///   on that same resident result without laying out again.
    pub fn UpdateSettled(&mut self, purpose: LayoutUpdateKind) -> SettledLayoutUpdate {
        let laid_out = self.pending_subtree_layout_id_.is_some()
            || self.tree_.as_ref().is_some_and(|tree| tree.Root().NeedsLayout());
        // LocalFrameView::PerformLayout. A clean result can still publish
        // PrePaint inputs. It must not generate a Layout interval.
        let mut trace = (laid_out && browser_tracing::enabled())
            .then(|| browser_tracing::span(browser_tracing::timeline::TIMELINE, "Layout"))
            .filter(|trace| trace.is_recording());
        let subtree = self.pending_subtree_layout_id_;
        let begin = trace.as_ref().map(|_| self.TraceLayoutBegin(subtree));
        let result = self.UpdateSettledResult(purpose);
        if let (Some(trace), Some(begin)) = (trace.as_mut(), begin) {
            trace.set_args(&|| self.TraceLayoutEnd(subtree, &begin));
        }
        SettledLayoutUpdate { laid_out, ..result }
    }

    // inspector_trace_events.cc:631-724. The tree is leased by Update.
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
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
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

    fn UpdateSettledResult(&mut self, purpose: LayoutUpdateKind) -> SettledLayoutUpdate {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.UpdateSettled");
        if self.tree_.is_none() {
            return SettledLayoutUpdate::default();
        }
        if std::mem::take(&mut self.provisional_result_settled_) {
            trace.set("finish_provisional", 1.0);
            return SettledLayoutUpdate {
                updated: self.FinishSettledLayout(purpose),
                font_pending: false,
                laid_out: false,
            };
        }
        if purpose == LayoutUpdateKind::Paint
            && self.fragments.is_some()
            && self.invalidated_fragments_.is_none()
            && !self.published_result_stale_
            && self.output_kind == LayoutUpdateKind::Paint
            && self.tree_.as_ref().is_some_and(|tree| !tree.Root().NeedsLayout())
        {
            if !self.pending_paint_ids_.is_empty() || !self.pending_inline_ink_ids_.is_empty() {
                trace.set("pending_nodes", 1.0);
                if self.refresh_targeted_paint_inputs() {
                    self.animated_paint_inputs_pending_ = false;
                    return SettledLayoutUpdate {
                        updated: true,
                        font_pending: false,
                        laid_out: false,
                    };
                }
            } else if std::mem::take(&mut self.animated_paint_inputs_pending_) {
                trace.set("animated_nodes", 1.0);
                if self.refresh_targeted_paint_data() {
                    return SettledLayoutUpdate {
                        updated: true,
                        font_pending: false,
                        laid_out: false,
                    };
                }
            }
        }
        if layout_reuse_engine_output_reuse::has_current_output(self, purpose) {
            if purpose == LayoutUpdateKind::Paint {
                self.animated_paint_inputs_pending_ = false;
            }
            return SettledLayoutUpdate {
                updated: self.UpdateLayoutOutput(purpose),
                font_pending: false,
                laid_out: false,
            };
        }
        self.RunProvisionalLayoutWithoutPublication();
        if self.FontQueriesPending() {
            trace.set("font_pending", 1.0);
            self.provisional_result_settled_ = true;
            return SettledLayoutUpdate {
                updated: true,
                font_pending: true,
                laid_out: false,
            };
        }
        SettledLayoutUpdate {
            updated: self.FinishSettledLayout(purpose),
            font_pending: false,
            laid_out: false,
        }
    }

    /// The settled provisional result becomes current for `purpose`: at
    /// kLayoutClean without exporting FragmentData, or with the PrePaint
    /// inputs exported. A root that needs layout again (an input arrived)
    /// runs the ordinary layout and publication.
    fn FinishSettledLayout(&mut self, purpose: LayoutUpdateKind) -> bool {
        let finished = match purpose {
            LayoutUpdateKind::Layout => self.FinishLayoutWithoutPaintPublication(),
            LayoutUpdateKind::Paint => self.publish_paint_data(),
        };
        if purpose == LayoutUpdateKind::Paint {
            self.animated_paint_inputs_pending_ = false;
        }
        if !finished {
            self.UpdateLayoutOutput(purpose);
        }
        true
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
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
        self.tree_
            .as_ref()
            .and_then(|tree| tree.OutputNode(id))
            .is_some_and(|object| object.StyleRef().HasEffectiveAppearance())
    }

    /// Source: Node::InvalidateIfHasEffectiveAppearance, node.cc:2605-2614.
    /// The owning engine marks its canonical subtree flag; the embedding only
    /// schedules the ordinary PrePaint/Paint lifecycle when this returns true.
    pub fn InvalidateIfHasEffectiveAppearance(&mut self, id: u64) -> bool {
        let _scope = LayoutPassScope::new(&self.algorithms_, &self.objects_);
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

    pub fn UpdateScrollbarsHiddenIfOverlay(&mut self, id: u64, hidden: bool) -> bool {
        let changed = self
            .tree_
            .as_mut()
            .is_some_and(|tree| tree.UpdateScrollbarsHiddenIfOverlay(id, hidden));
        if changed {
            self.pending_scroll_ids_.insert(id);
        }
        changed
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
    /// (`scrolled_ids_`); this refreshes only their paint properties unless
    /// another input forced layout. The result names the reason whenever
    /// the retained-geometry path was not taken.
    #[doc(hidden)]
    pub fn UpdateScrollLayout(
        &mut self,
        scroll_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.UpdateScrollLayout");
        trace.set("offset_only", scroll_only as u8 as f64);
        trace.set("refresh_cull_rect", refresh_cull_rect as u8 as f64);
        trace.set("scrolled_scrollers", self.scrolled_ids_.len() as f64);
        // The PaintLayerScrollableArea marks become this update's targeted
        // scroll-property refresh set.
        let scrolled = std::mem::take(&mut self.scrolled_ids_);
        self.pending_scroll_ids_.extend(scrolled);
        trace.set("pending_scrolls", self.pending_scroll_ids_.len() as f64);
        // The resident result is lent to the update for this call only (a
        // relayout below replaces `self.fragments` while it runs) and always
        // returned; a scroll never discards it.
        let result = match self.fragments.take() {
            None => ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult),
            Some(mut fragments) => {
                let result = self.UpdateScrollLayoutOn(
                    &mut fragments,
                    scroll_only,
                    refresh_cull_rect,
                    &mut trace,
                );
                // The scroll update keeps (or replaces) the resident Paint result.
                self.output_kind = LayoutUpdateKind::Paint;
                self.invalidated_fragments_ = None;
                self.published_result_stale_ = false;
                self.fragments = Some(fragments);
                result
            }
        };
        trace.set("scroll_layout_fallback", result.FallbackTraceValue());
        result
    }

    fn UpdateScrollLayoutOn(
        &mut self,
        fragments: &mut LayoutResultHandle,
        scroll_only: bool,
        refresh_cull_rect: bool,
        trace: &mut browser_tracing::Span,
    ) -> ScrollLayoutResult {
        if self.tree_.is_none() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoLayoutTree);
        }
        let root = self.RootPointer();
        let box_ptr = DynamicTo::<LayoutBox>(root);
        if box_ptr.is_null() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoLayoutTree);
        }
        let before = unsafe { &*box_ptr }.GetLayoutResult(0);
        trace.set("needs_layout", unsafe { &*root }.NeedsLayout() as u8 as f64);
        let registry = self.Registry();
        // LocalFrame runs snapshot post-layout state steps after reaching a
        // clean layout.  A retained scroll has no pending layout pass, so
        // service its resident clean tree before admitting the geometry-only
        // path.  A changed inline-axis state marks the box/ancestors dirty and
        // naturally falls through to the repeat-layout path below.
        if scroll_only && !unsafe { &*root }.NeedsLayout() {
            let invalid = UpdateTextOverflowPostLayoutSnapshots(unsafe { &mut *root });
            trace.set("text_overflow_snapshot_invalid", invalid as u8 as f64);
        }
        if scroll_only && !unsafe { &*root }.NeedsLayout() && !before.is_null() {
            let Some(refreshed) =
                layout_fragment_retained_scroll_refresh::refresh_retained_scroll_geometry(
                    self,
                    root,
                    fragments,
                    refresh_cull_rect,
                )
            else {
                return ScrollLayoutResult::Refused(ScrollLayoutFallback::CullRectRefreshRejected);
            };
            if let Some(indexed) = refreshed.indexed_refresh {
                trace.set("indexed_refresh", indexed as u8 as f64);
            } else {
                trace.set("scroll_cull_data_refreshed", 1.0);
            }
            trace.set("retained_geometry", 1.0);
            return match refreshed.update {
                ScrollLayoutUpdate::RetainedGeometry => ScrollLayoutResult::Retained(),
                ScrollLayoutUpdate::RefreshedLayout => {
                    ScrollLayoutResult::Refreshed(ScrollLayoutFallback::CullRectRefresh)
                }
            };
        }
        let reason = if !scroll_only {
            ScrollLayoutFallback::MixedInput
        } else if unsafe { &*root }.NeedsLayout() {
            ScrollLayoutFallback::NeedsLayout
        } else {
            ScrollLayoutFallback::NoRootResult
        };
        self.RunLayoutWithoutPublication();
        let after = unsafe { &*box_ptr }.GetLayoutResult(0);
        trace.set("layout_result_changed", (before != after) as u8 as f64);
        if before != after {
            *fragments = registry.PublishLayoutResult(
                unsafe { &mut *root },
                &self.frame_state_,
                &mut self.boundary_cache_,
            );
        } else {
            registry.RefreshScrollPaintProperties(unsafe { &mut *root }, fragments, false);
        }
        ScrollLayoutResult::Refreshed(reason)
    }

    /// Commit Blink's main-thread CullRectUpdater scroll baseline without
    /// changing source layout geometry or republishing the fragment graph.
    /// Page uses this both at a phased wheel boundary and as the correctness
    /// fallback when retained Paint coverage is spent.
    pub(crate) fn RefreshScrollCullData(&mut self, fragments: &mut LayoutResultHandle) -> bool {
        self.refresh_scroll_cull_data(fragments)
    }

    // cpp: layoutng/layout_engine.h:24-25
    // cpp: layoutng/layout_engine.cc:20-73
    fn RunLayout(
        &mut self,
        root: &mut LayoutObject,
        space: &FrameLayoutState,
        publish: bool,
    ) -> Option<LayoutResultHandle> {
        let _coverage =
            layout_geometry::shape_coverage::ShapeCoverageScope::new(self.shape_coverage_);
        let mut trace = browser_tracing::span("layout", "LayoutEngine.RunLayout");
        trace.set("publish", publish as u8 as f64);
        let mut heap_scope = LayoutHeapScope::new();
        let reuse_candidate = !root.NeedsLayout();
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
        let missing_forms = self
            .algorithms_
            .forms_support
            .intrinsic_inline_size
            .is_none()
            || self
                .algorithms_
                .forms_support
                .intrinsic_block_size
                .is_none();
        let missing_float = self
            .algorithms_
            .float_support
            .margin_box_inline_size
            .is_none()
            || self.algorithms_.float_support.position.is_none()
            || self.algorithms_.float_support.create_shape.is_none();

        // These facts change with LayoutObject topology or style ownership,
        // both of which invalidate tree_facts_ at the mutation boundary. A
        // viewport constraint update keeps that ownership stable, so do not
        // walk the entire resident tree before every incremental layout.
        let facts = *self
            .tree_facts_
            .get_or_insert_with(|| collect_layout_tree_facts(root, &self.objects_));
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
        let _layout_pass = LayoutPassScope::new(&self.algorithms_, &self.objects_);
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
        let fragments = if publish {
            Some(transaction.Publish(
                root,
                unsafe { &*result },
                space,
                &mut self.boundary_cache_,
            ))
        } else {
            transaction.Commit(root);
            None
        };
        self.shape_image_inputs_dirty_ = false;
        self.document_image_container_dirty_ = false;
        if reuse_candidate && result == previous_result {
            heap_scope.AllowUnchangedReuse();
        }
        fragments
    }

    /// Run one Paint layout and then the source's post-layout snapshot step.
    /// Snapshot clients are serviced at most once per lifecycle.  If the
    /// freshly observed inline scroll state invalidates text-overflow layout,
    /// run the one repeat pass required by LocalFrameView before publication.
    fn RunPaintLayoutLifecycle(
        &mut self,
        root: &mut LayoutObject,
        space: &FrameLayoutState,
        publish: bool,
        purpose: LayoutUpdateKind,
    ) -> Option<LayoutResultHandle> {
        let mut result = self.RunLayout(root, space, publish);
        if purpose == LayoutUpdateKind::Paint && UpdateTextOverflowPostLayoutSnapshots(root) {
            result = self.RunLayout(root, space, publish);
        }
        result
    }
}

mod layout_algo_inline_engine_password_echo;

mod layout_algo_forms_slider_track_geometry;

mod layout_algo_forms_spin_button_geometry;

#[cfg(feature = "translation_in_progress")]
pub use layout_output::{EditingFindBlockIdentity, EditingFindMapping, EditingFindStyleFacts};
