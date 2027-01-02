//! Engine-neutral values exposed by the fragment ownership boundary.

use foundation::{
    AppearanceValue, BorderLineStyle, FormControlType, LayoutEdges, LayoutOffset,
    LayoutPaintWritingMode, LayoutSize, PaintColor, TransformMatrix,
};
use std::cell::Cell;
use std::ops::Deref;
use std::sync::Arc;

// The retained resource catalogs and shaped glyph runs are plain values owned
// by `paint_input_types`; this boundary re-exports them at their old path.
pub use paint_input_types::{PaintGlyph, PaintGlyphRun, PaintResources};

// A source physical ink rect, owned by `paint_input_types` (plain values).
pub use paint_input_types::FragmentPaintRect;

/// PhysicalBoxFragment::AddSelfOutlineRects output for the style actually
/// selected by BoxFragmentPainter. Rects remain fragment-local until PrePaint
/// applies the resident paint offset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelfOutlinePaintData {
    pub rects: Vec<FragmentPaintRect>,
    pub width: f64,
    pub offset: f64,
}

/// LayoutBox's saved geometry from the preceding completed Paint lifecycle.
/// These values survive in-place updates of the resident physical fragments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviousBoxGeometry {
    pub size: LayoutSize,
    pub content_box: FragmentPaintRect,
    pub self_visual_overflow: FragmentPaintRect,
    pub scrollable_overflow: FragmentPaintRect,
    pub replaced_content: Option<FragmentPaintRect>,
}

/// Root-canvas background selection, generic over the selected style (the
/// live `&ComputedStyle` of CanvasBackgroundPaintView).
#[derive(Clone, PartialEq)]
pub struct CanvasBackgroundPaintData<Style> {
    pub style: Style,
    pub effective_zoom: f32,
    /// Stable LayoutObject identity of the document element whose
    /// LocalBorderBoxProperties provide the canvas background paint state.
    /// The selected style may instead come from the body element.
    pub document_element_node_id: u64,
    pub previous_document_element_geometry: Option<PreviousBoxGeometry>,
    /// RootBox::FirstFragment().PaintOffset(), in LayoutView contents space.
    /// ViewPainter covers the canvas with the view rect but positions ordinary
    /// background images from this document-element border-box origin.
    pub document_element_paint_offset: LayoutOffset,
    pub document_element_size: LayoutSize,
    pub document_element_border: LayoutEdges,
    pub document_element_padding: LayoutEdges,
    pub document_element_content_box: FragmentPaintRect,
    pub document_element_scrollable_overflow: Option<FragmentPaintRect>,
    pub document_element_has_transform: bool,
    pub background_fill_layer_count: usize,
    pub background_any_local_attachment_image: bool,
    pub background_any_layer_uses_content_box: bool,
}

// cpp: layoutng_fragment_tree/fragment_tree.h:7
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum FragmentKind {
    #[default]
    kBox,
    kLine,
    kText,
    kGeneratedText,
}

// cpp: layoutng_fragment_tree/fragment_tree.h:19-23
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FragmentBoxSides {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

impl Default for FragmentBoxSides {
    fn default() -> Self {
        Self {
            top: true,
            right: true,
            bottom: true,
            left: true,
        }
    }
}

#[allow(non_snake_case)]
impl FragmentBoxSides {
    // cpp: layoutng_fragment_tree/fragment_tree.h:24
    pub fn HasAllSides(&self) -> bool {
        self.top && self.right && self.bottom && self.left
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct StitchedDecorationData {
    pub fragment_origin: LayoutOffset,
    pub fragment_offset: LayoutOffset,
    pub size: LayoutSize,
}

#[derive(Clone, PartialEq)]
pub struct ReplacedContentPaintData {
    pub offset: LayoutOffset,
    pub size: LayoutSize,
    /// LayoutReplaced::RespectsCSSOverflow(). This decides whether the
    /// replaced element always clips to its content box independently of the
    /// authored overflow value.
    pub respects_css_overflow: bool,
    /// LayoutReplaced::ClipsToContentBox(). Ordinary images clip regardless
    /// of computed overflow; replaced elements that opt into CSS overflow use
    /// the property-tree overflow clip instead.
    pub clips_to_content_box: bool,
    pub is_svg_root: bool,
    pub is_image: bool,
    /// LayoutHTMLCanvas identity. Paint dispatches this to HTMLCanvasPainter
    /// instead of treating every LayoutReplaced as a LayoutImage.
    pub is_canvas: bool,
    /// LayoutHTMLCanvas::DrawsBackgroundOntoContentLayer(). Layout owns the
    /// style/geometry and rendering-context eligibility decision; Paint only
    /// applies the resolved color to the resident foreign layer.
    pub draws_background_onto_content_layer: bool,
    pub is_media: bool,
    /// LayoutVideo identity. LayoutMedia also covers audio, whose
    /// PaintReplaced() is intentionally empty in Chromium.
    pub is_video: bool,
    /// LayoutVideo::GetDisplayMode(), resolved by the native video owner.
    pub video_uses_poster: bool,
    pub video_would_taint_origin: bool,
    pub is_layout_embedded_content: bool,
    pub is_embedded_object: bool,
}

impl Default for ReplacedContentPaintData {
    fn default() -> Self {
        Self {
            offset: LayoutOffset::default(),
            size: LayoutSize::default(),
            respects_css_overflow: false,
            clips_to_content_box: true,
            is_svg_root: false,
            is_image: false,
            is_canvas: false,
            draws_background_onto_content_layer: false,
            is_media: false,
            is_video: false,
            video_uses_poster: false,
            video_would_taint_origin: false,
            is_layout_embedded_content: false,
            is_embedded_object: false,
        }
    }
}
/// Chromium LayoutTextCombine emphasis state carried across the Layout/Paint
/// boundary. PrePaint owns the corresponding transform property node.
#[derive(Clone, Default, PartialEq)]
pub struct TextCombineEmphasisPaintData {
    pub glyph_runs: Vec<PaintGlyphRun>,
    pub origin: LayoutOffset,
    pub color: PaintColor,
}

#[derive(Clone, Default, PartialEq)]
pub struct TextCombinePaintData {
    pub scale_x: Option<f64>,
    pub inline_spacing: f64,
    pub text_top_offset: f64,
    pub synthetic_oblique: bool,
    pub font_size: f64,
    pub emphasis: Option<TextCombineEmphasisPaintData>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundPaintLocation {
    #[default]
    BorderBox,
    Contents,
    Both,
}

impl BackgroundPaintLocation {
    pub fn PaintsBorderBox(self) -> bool {
        matches!(self, Self::BorderBox | Self::Both)
    }

    pub fn PaintsContents(self) -> bool {
        matches!(self, Self::Contents | Self::Both)
    }
}

/// Chromium dirty-bit facts consumed by the fragment-local PrePaint tracker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrePaintInvalidation {
    pub effective_allowed_touch_action_changed: bool,
    pub blocking_wheel_event_handler_changed: bool,
    pub descendant_effective_allowed_touch_action_changed: bool,
    pub descendant_blocking_wheel_event_handler_changed: bool,
    pub needs_paint_property_update: bool,
    pub descendant_needs_paint_property_update: bool,
    /// LayoutObject::ChildPrePaintBlockedByDisplayLock(). This participates in
    /// PrePaintTreeWalk's tree-builder-context admission independently from the
    /// dirty bits above.
    pub child_pre_paint_blocked_by_display_lock: bool,
    pub should_check_for_paint_invalidation: bool,
    /// LayoutObject::BackgroundNeedsFullPaintInvalidation(). BoxPaintInvalidator
    /// consumes this independently from the object's ordinary full reason.
    pub background_needs_full_paint_invalidation: bool,
    /// LayoutObject's pending full-invalidation reason. PrePaint consumes this
    /// through ObjectPaintInvalidator; exporting it does not mutate the source
    /// DisplayItemClient.
    pub full_paint_invalidation_reason: Option<foundation::PaintInvalidationReason>,
    pub should_check_layout_for_paint_invalidation: bool,
    pub descendant_should_check_layout_for_paint_invalidation: bool,
    pub subtree_should_check_for_paint_invalidation: bool,
    /// Source: LayoutObject::SubtreeShouldDoFullPaintInvalidation(). This is
    /// distinct from subtree checking: descendants receive kSubtree rather
    /// than computing their ordinary incremental reason.
    pub subtree_should_do_full_paint_invalidation: bool,
    /// LayoutObject::ShouldDelayFullPaintInvalidation(). PaintInvalidator
    /// retains the object's full reason for a future visible frame when this
    /// pass did not produce an ordinary full client invalidation.
    pub should_delay_full_paint_invalidation: bool,
    /// Visibility state is updated by PrePaint after this snapshot is read.
    pub previous_visibility_visible: bool,
    pub visual_rect_respects_visibility: bool,
    pub should_invalidate_selection: bool,
    pub can_be_selection_leaf: bool,
}

impl PrePaintInvalidation {
    pub fn own(self) -> bool {
        self.effective_allowed_touch_action_changed
            || self.blocking_wheel_event_handler_changed
            || self.needs_paint_property_update
            || self.should_check_for_paint_invalidation
            || self.should_check_layout_for_paint_invalidation
            || self.subtree_should_check_for_paint_invalidation
            || self.subtree_should_do_full_paint_invalidation
    }

    pub fn descendants(self) -> bool {
        self.descendant_effective_allowed_touch_action_changed
            || self.descendant_blocking_wheel_event_handler_changed
            || self.descendant_needs_paint_property_update
            || self.descendant_should_check_layout_for_paint_invalidation
            || self.subtree_should_check_for_paint_invalidation
            || self.subtree_should_do_full_paint_invalidation
    }

    /// The part of `own()` that only a PrePaint walk consumes into the state
    /// a resident hit test reads: layout geometry
    /// (ShouldCheckLayoutForPaintInvalidation) and the touch-action and
    /// blocking wheel-handler regions.
    ///
    /// The other `own()` bits are not evidence of a stale resident node:
    /// the paint-invalidation bits never change hit-test state, container
    /// chains keep a bare ShouldCheckForPaintInvalidation across a walk for
    /// delayed invalidations (PaintInvalidator::
    /// ProcessPendingDelayedPaintInvalidations), and NeedsPaintPropertyUpdate
    /// stays set after the retained scroll and direct composited-animation
    /// updates, which write the resident property nodes without a walk.
    pub fn own_hit_test_inputs(self) -> bool {
        self.effective_allowed_touch_action_changed
            || self.blocking_wheel_event_handler_changed
            || self.should_check_layout_for_paint_invalidation
    }

    /// The descendant aggregate of `own_hit_test_inputs()`.
    pub fn descendant_hit_test_inputs(self) -> bool {
        self.descendant_effective_allowed_touch_action_changed
            || self.descendant_blocking_wheel_event_handler_changed
            || self.descendant_should_check_layout_for_paint_invalidation
    }
}

/// Shared immutable paint payload. The payload itself stays generic so the
/// fragment owner can retain and share it without importing LayoutNG's
/// concrete style and property graph.
#[derive(Clone, PartialEq)]
pub struct PaintPropertiesHandle<Paint>(Arc<Paint, memory_allocator::MemoryAllocator>);

impl<Paint: Default> Default for PaintPropertiesHandle<Paint> {
    fn default() -> Self {
        Paint::default().into()
    }
}

impl<Paint> From<Paint> for PaintPropertiesHandle<Paint> {
    fn from(value: Paint) -> Self {
        Self(Arc::new_in(value, Default::default()))
    }
}

impl<Paint> Deref for PaintPropertiesHandle<Paint> {
    type Target = Paint;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref()
    }
}

/// Deep copies made by [`PaintPropertiesHandle`]'s copy-on-write, so traces
/// can attribute payload clones to the phase that wrote a shared payload.
pub static PAINT_PAYLOAD_COPIES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
pub static PAINT_PAYLOAD_COPY_NS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

impl<Paint: Clone> std::ops::DerefMut for PaintPropertiesHandle<Paint> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        if Arc::get_mut(&mut self.0).is_none() {
            PAINT_PAYLOAD_COPIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if browser_tracing::enabled() {
                let started = std::time::Instant::now();
                Arc::make_mut(&mut self.0);
                PAINT_PAYLOAD_COPY_NS.fetch_add(
                    started.elapsed().as_nanos() as u64,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
        }
        Arc::make_mut(&mut self.0)
    }
}

/// PrePaint's output slot on one fragment occurrence: the paint-side state of
/// Chromium's FragmentData (PaintOffset, ObjectPaintProperties,
/// LocalBorderBoxProperties, cull rects;
/// core/paint/fragment_data.h:32-38,104-168,228-233), which Layout stores
/// and PrePaint alone writes.
///
/// Layout cannot name PrePaint's concrete state (layout_base never depends
/// on paint_artifact or prepaint), and the sidecar it lives on is fixed by the
/// LayoutObject's FragmentData, so the slot holds that state type-erased.
/// Like FragmentData::rare_data_ it is allocated on first write
/// (core/paint/fragment_data.cc:43-47) and keeps its heap address until the
/// slot is cleared or dropped with its sidecar, i.e. with the FragmentData
/// entry (FragmentDataList::Shrink) or the LayoutObject. It is never part of
/// the copy-on-write PaintProperties payload and is never cloned.
///
/// Sequence confinement: the slot is `!Send` and `!Sync`; PrePaint writes it
/// on the document sequence and Paint/Layerize read it there, under the
/// single-writer discipline of `PaintFragmentCursor::WriteFragmentPaintData`.
#[derive(Default)]
pub struct PrePaintSlot {
    owner: memory_allocator::MemoryAllocator,
    value: std::cell::UnsafeCell<Option<Box<dyn std::any::Any, memory_allocator::MemoryAllocator>>>,
}

#[allow(non_snake_case)]
impl PrePaintSlot {
    pub(crate) fn new_in(owner: memory_allocator::MemoryAllocator) -> Self {
        Self { owner, value: Default::default() }
    }


    /// Whether PrePaint has not written this occurrence yet (or cleared it).
    pub fn IsEmpty(&self) -> bool {
        unsafe { &*self.value.get() }.is_none()
    }

    /// The stored state, if PrePaint wrote one. Panics when the slot holds a
    /// different type: one PrePaint state type exists per process.
    pub fn Get<T: std::any::Any>(&self) -> Option<&T> {
        unsafe { &*self.value.get() }
            .as_deref()
            .map(|value| value.downcast_ref::<T>().expect("PrePaint slot holds another state type"))
    }

    /// The stored state for writing, if any.
    ///
    /// # Safety
    /// The caller is the sequence's single PrePaint writer and holds no
    /// other reference into this slot.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn GetMut<T: std::any::Any>(&self) -> Option<&mut T> {
        unsafe { &mut *self.value.get() }
            .as_deref_mut()
            .map(|value| value.downcast_mut::<T>().expect("PrePaint slot holds another state type"))
    }

    /// The stored state, created with `T::default()` on first use
    /// (FragmentData::EnsureRareData, core/paint/fragment_data.cc:43-47).
    ///
    /// # Safety
    /// As `GetMut`.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn Ensure<T: std::any::Any + Default>(&self) -> &mut T {
        unsafe { &mut *self.value.get() }
            .get_or_insert_with(|| Box::new_in(T::default(), self.owner.clone()))
            .downcast_mut::<T>()
            .expect("PrePaint slot holds another state type")
    }

    /// Drop the stored state (FragmentData::ClearPaintProperties /
    /// ClearLocalBorderBoxProperties together,
    /// core/paint/fragment_data.h:119-122,147-151).
    ///
    /// # Safety
    /// As `GetMut`; no reference returned by `Get`/`GetMut`/`Ensure` may
    /// outlive this call.
    pub unsafe fn Clear(&self) {
        *unsafe { &mut *self.value.get() } = None;
    }
}

/// Fragment-local geometry, identity, and lifecycle state parameterized by its
/// assembly-owned heavy paint payload.
// cpp: layoutng_fragment_tree/fragment_tree.h:303-322
#[derive(Clone)]
pub struct FragmentPaintData<Paint> {
    /// Fixture-only occurrence identity for hand-built slots without a
    /// resident owner. Production reads it live from the owner
    /// (ResidentBoxGeometry::ViewFragmentInstanceId); nothing writes it.
    pub fragment_instance_id: u64,
    /// Fixture-only enclosing fragmentainer of a hand-built slot. Production
    /// walks carry it as traversal context (ViewOwnFragmentainerInstanceId).
    pub fragmentainer_instance_id: u64,
    pub node_id: u64,
    pub kind: FragmentKind,
    pub offset: LayoutOffset,
    pub size: LayoutSize,
    /// Fixture-only content-box size for hand-built slots without a resident
    /// owner. Production reads it live (ResidentBoxGeometry::ViewContentSize).
    pub content_size: LayoutSize,
    pub text_start: Option<u32>,
    pub text_end: Option<u32>,
    /// Exact TextPainter paint-timing admission for this source substring.
    /// Glyph ids cannot reconstruct CSS text whitespace after shaping.
    pub text_paint_timing_non_whitespace: bool,
    /// Fixture-only document paint resources for hand-built slots that have
    /// no source result. Production never writes or reads this: Chromium
    /// reads these values from the Document / LocalFrame / LocalFrameView,
    /// and Rechrom holds them once per result (`PaintFragmentCursor::
    /// DocumentResources`, `PaintTreeNode::DocumentResources`).
    pub resources: Option<Arc<PaintResources>>,
    /// Chromium LayoutObject dirty bits snapshotted for this publication
    /// and consumed by PrePaintTreeWalk. Lifecycle state, kept beside the
    /// per-publication geometry so PrePaint can raise it without copying the
    /// shared PaintProperties payload.
    pub pre_paint_invalidation: PrePaintInvalidation,
    /// The paint-input refresh (`PaintFragmentCursor::
    /// AdvancePrePaintInvalidationEpoch`) whose LayoutObject dirty bits
    /// `pre_paint_invalidation` holds; 0 before the first visit read.
    pub pre_paint_invalidation_epoch: u64,
    /// The resident source fragment this slot was last bound to by
    /// LayoutPaintState::Bind (`None` for hand-built fixtures). Chromium
    /// painters read box geometry from the fragment they paint
    /// (BoxFragmentPainter's PhysicalBoxFragment), so exported copies of its
    /// values migrate to getters over this owner. Lifecycle state beside the
    /// per-publication geometry, never part of the shared payload.
    pub resident_owner: ResidentFragmentOwner,
    /// PrePaint's inherited GraphicsContext auto-dark pause for this
    /// occurrence (Chromium's `ScopedAutoDarkModeState` while an SVG root
    /// above the AutoDarkModeSVGSizeThreshold paints its children,
    /// svg_root_painter.cc). PrePaint writes it in place on its walk;
    /// painters read it through `AutoDarkModePaused()`. GraphicsContext
    /// paint state, not a ComputedStyle value.
    pub auto_dark_mode_paused: bool,
    pub paint: PaintPropertiesHandle<Paint>,
}

/// Addresses of a slot's resident source owner, valid for the LayoutResult
/// lease that published the slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResidentFragmentOwner {
    #[default]
    None,
    /// A PhysicalFragment (box or line box).
    Physical(usize),
    /// FragmentItems container address and the item index within it.
    InlineItem { items: usize, index: usize },
}

impl<Paint> FragmentPaintData<Paint> {
    pub fn new(paint: Paint) -> Self {
        Self::with_paint_handle(paint.into())
    }

    pub(crate) fn new_in(paint: Paint, owner: &memory_allocator::MemoryAllocator) -> Self {
        Self::with_paint_handle(PaintPropertiesHandle(Arc::new_in(paint, owner.clone())))
    }

    pub fn with_paint_handle(paint: PaintPropertiesHandle<Paint>) -> Self {
        Self {
            fragment_instance_id: 0,
            fragmentainer_instance_id: 0,
            node_id: 0,
            kind: FragmentKind::kBox,
            offset: LayoutOffset::default(),
            size: LayoutSize::default(),
            content_size: LayoutSize::default(),
            text_start: None,
            text_end: None,
            text_paint_timing_non_whitespace: false,
            resources: None,
            pre_paint_invalidation: PrePaintInvalidation::default(),
            pre_paint_invalidation_epoch: 0,
            resident_owner: ResidentFragmentOwner::None,
            auto_dark_mode_paused: false,
            paint,
        }
    }

    /// Prepare the resident fragment slot for another source publication.
    /// Paint payload and lifecycle state stay in place; source-fragment
    /// geometry is rewritten by the publication walk that follows.
    pub fn prepare_for_publication(&mut self) {
        self.fragmentainer_instance_id = 0;
        self.node_id = 0;
        self.kind = FragmentKind::kBox;
        self.offset = LayoutOffset::default();
        self.size = LayoutSize::default();
        self.content_size = LayoutSize::default();
        self.text_start = None;
        self.text_end = None;
        self.text_paint_timing_non_whitespace = false;
    }
}

impl<Paint: Default> Default for FragmentPaintData<Paint> {
    fn default() -> Self {
        Self::new(Paint::default())
    }
}


// cpp: layoutng_fragment_tree/fragment_tree.h:179-184
#[derive(Clone, Default, PartialEq)]
pub struct FieldsetPaintData {
    pub border_outsets: LayoutEdges,
    pub has_legend: bool,
    pub legend_cutout_offset: LayoutOffset,
    pub legend_cutout_size: LayoutSize,
}

// cpp: layoutng_fragment_tree/fragment_tree.h:186-189
#[derive(Clone, PartialEq)]
pub struct ColumnRule {
    pub offset: LayoutOffset,
    pub size: LayoutSize,
    pub color: PaintColor,
    pub line_style: BorderLineStyle,
    pub stroke_width: f64,
}

impl Default for ColumnRule {
    fn default() -> Self {
        Self {
            offset: LayoutOffset::default(),
            size: LayoutSize::default(),
            color: PaintColor::default(),
            line_style: BorderLineStyle::kNone,
            stroke_width: 0.0,
        }
    }
}

// cpp: layoutng_fragment_tree/fragment_tree.h:185-191
#[derive(Clone, Default, PartialEq)]
pub struct ColumnRulePaintData {
    pub rules: Vec<ColumnRule>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GapRuleSide {
    #[default]
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Clone, PartialEq)]
pub struct GapRule {
    pub offset: LayoutOffset,
    pub size: LayoutSize,
    pub color: PaintColor,
    pub line_style: BorderLineStyle,
    /// Physical side selected by CSSGapDecorationUtils::BoxSideFromDirection.
    pub side: GapRuleSide,
}

impl Default for GapRule {
    fn default() -> Self {
        Self {
            offset: LayoutOffset::default(),
            size: LayoutSize::default(),
            color: PaintColor::default(),
            line_style: BorderLineStyle::kNone,
            side: GapRuleSide::Top,
        }
    }
}

/// Fully resolved CSS gap-decoration segments.  The used-value payload is the
/// same used-value shape as a legacy multicolumn rule plus the source physical
/// side needed for inset/outset lighting.
// cpp: core/paint/gap_decorations_painter.cc:222-527
#[derive(Clone, Default, PartialEq)]
pub struct GapRulePaintData {
    pub rules: Vec<GapRule>,
}

/// Immutable geometry and DisplayItemClient identity for one scrollbar axis.
/// Color/theme selection remains on the enclosing paint payload.
// cpp: layoutng_fragment_tree/fragment_tree.h:231-238
#[derive(Clone, Default, PartialEq)]
pub struct ScrollbarPaintAxis {
    pub compositor_element_id: foundation::CompositorElementId,
    pub display_item_client_invalidation_reason: Option<foundation::PaintInvalidationReason>,
    pub needs_update_display: Option<bool>,
    pub display_item_client_id: u64,
    pub display_item_client_is_cacheable: bool,
    pub display_item_client_is_just_created: Cell<bool>,
    pub track_offset: LayoutOffset,
    pub track_size: LayoutSize,
    pub thumb_offset: LayoutOffset,
    pub thumb_size: LayoutSize,
    pub horizontal: bool,
    pub left_side_vertical: bool,
    pub has_buttons: bool,
    /// ScrollbarTheme::Opacity() for painted platform scrollbars.
    pub painted_opacity: f32,
    /// Current NSScrollerImp track-box width (12/10 while unexpanded).
    pub painted_thumb_width: i32,
    /// The colors WebThemeEngine paints this scrollbar's parts with, read
    /// from Scrollbar::GetColorProvider(UsedColorScheme()) for each part's
    /// state (scrollbar_theme_aura.cc:268-364, 499-505;
    /// native_theme_fluent.cc:140-152,262-325).
    pub track_color: PaintColor,
    pub thumb_color: PaintColor,
    /// Scrollbar::IsOpaque (scrollbar.cc): a non-overlay scrollbar whose
    /// `scrollbar-color` track, if any, is opaque. ScrollbarDisplayItem sets
    /// it as the cc layer's contents_opaque.
    pub is_opaque: bool,
    /// Arrow-button background of the back (up/left) and forward
    /// (down/right) buttons (NativeThemeFluent::PaintArrowButton,
    /// native_theme_fluent.cc:225-230).
    pub back_button_color: PaintColor,
    pub forward_button_color: PaintColor,
    /// ScrollbarTheme::TrackRect (scrollbar_theme_aura.cc:177-190): the
    /// space between the buttons, in the same owner space as `track_offset`
    /// (which is the scrollbar's frame rect). cc reads it as
    /// ScrollbarLayerDelegate::TrackRect (scrollbar_layer_delegate.cc:95-99).
    pub theme_track_offset: LayoutOffset,
    pub theme_track_size: LayoutSize,
    /// The back (up/left) and forward (down/right) arrow buttons as
    /// ScrollbarThemeAura::PaintButton hands them to NativeThemeFluent
    /// (scrollbar_theme_aura.cc:308-339); empty without buttons.
    pub back_button: paint_input_types::layout_input_types::ScrollbarArrowButtonPaint,
    pub forward_button: paint_input_types::layout_input_types::ScrollbarArrowButtonPaint,
    /// Scrollbar::IsCustomScrollbar: the LayoutCustomScrollbarParts
    /// CustomScrollbar::Paint paints (scrollable_area_painter.cc:340-349)
    /// instead of a ScrollbarDisplayItem, in ScrollbarTheme::Paint's order
    /// (track and buttons first, the thumb last). None for a native
    /// scrollbar.
    pub custom_parts: Option<Arc<[CustomScrollbarPartPaint]>>,
}

/// One LayoutCustomScrollbarPart as CustomScrollbarTheme::PaintIntoRect
/// paints it: its border-box rect (CustomScrollbar::PositionScrollbarParts,
/// custom_scrollbar.cc:377-424) in the scrollbar's owner space (the space of
/// `ScrollbarPaintAxis::track_offset`), its background color and its
/// border radii resolved against that rect.
#[derive(Clone, Default, PartialEq)]
pub struct CustomScrollbarPartPaint {
    /// ScrollbarPart::kThumbPart: recorded as the kScrollbarThumb drawing;
    /// every other part joins kScrollbarTrackAndButtons.
    pub thumb: bool,
    pub offset: LayoutOffset,
    pub size: LayoutSize,
    /// style.VisitedDependentColor(GetCSSPropertyBackgroundColor()).
    pub background_color: PaintColor,
    /// The resolved and constrained corner radii (x, y), top-left,
    /// top-right, bottom-right, bottom-left.
    pub radii: [[f64; 2]; 4],
}

// cpp: layoutng_fragment_tree/fragment_tree.h:230-248
#[derive(Clone, Default, PartialEq)]
pub struct ScrollbarPaintData {
    pub corner_client_invalidation_reason: Option<foundation::PaintInvalidationReason>,
    pub corner_client_id: u64,
    pub corner_client_is_cacheable: bool,
    pub corner_client_is_just_created: Cell<bool>,
    pub horizontal: Option<ScrollbarPaintAxis>,
    pub vertical: Option<ScrollbarPaintAxis>,
    /// PaintLayerScrollableArea::ShouldOverflowControlsPaintAsOverlay().
    /// This is broader than platform overlay scrollbars: root/global-root
    /// scrollers and CSS overflow:overlay controls also paint above content.
    pub should_paint_as_overlay: bool,
    pub uses_overlay_scrollbars: bool,
    pub is_solid_color: bool,
    pub uses_macos_painted_scrollbars: bool,
    /// Negated ScrollbarTheme::AllowsHitTest(). The negated representation
    /// preserves the safe, hit-testable behavior of older/default payloads.
    pub theme_disallows_hit_test: bool,
    pub minimum_thumb_length: i32,
    pub corner_offset: LayoutOffset,
    pub corner_size: LayoutSize,
    /// PaintLayerScrollableArea::ResizerCornerRect(kResizerForTouch).
    /// This is deliberately distinct from the painted pointer-sized corner:
    /// Chromium records the expanded rectangle as metadata that forces main
    /// thread handling for touch resize gestures.
    pub resizer_touch_offset: LayoutOffset,
    pub resizer_touch_size: LayoutSize,
    /// Pointer-sized source resizer visual geometry.
    pub resizer_pointer_offset: LayoutOffset,
    pub resizer_pointer_size: LayoutSize,
    pub resizer_on_left: bool,
    pub resizer_paint_scale: f64,
    pub needs_scroll_corner: bool,
    pub track_color: PaintColor,
    pub thumb_color: PaintColor,
    pub button_color: PaintColor,
    pub corner_color: PaintColor,
}

/// Fully resolved source control state consumed by Paint. DOM and style
/// objects stay on the producer side of this fragment boundary.
// cpp: layoutng_fragment_tree/fragment_tree.h:252-268
#[derive(Clone, PartialEq)]
pub struct FormControlPaintData {
    pub appearance: AppearanceValue,
    pub r#type: Option<FormControlType>,
    pub checked: bool,
    pub indeterminate: bool,
    pub is_progress: bool,
    pub disabled: bool,
    pub read_only: bool,
    pub hovered: bool,
    pub active: bool,
    pub focused: bool,
    pub auto_focus_ring: bool,
    pub autofilled: bool,
    pub value_ratio: Option<f64>,
    /// WebThemeEngine::SliderExtraParams (theme_painter_default.cc:636-649).
    /// Pixel-snapped thumb origin relative to the input border box.
    pub slider_thumb_position: (i32, i32),
    /// SliderThumbElement::HostInput owns accent-color, including its
    /// color scheme for transparency (theme_painter_default.cc:692-698).
    pub slider_host_accent: Option<(PaintColor, bool)>,
    pub accent_color: PaintColor,
    /// LayoutThemeDefault::ClampedMenuListArrowPaddingSize and
    /// MenuListArrowWidthInDIP (layout_theme_default.cc:91-121), which
    /// ThemePainterDefault::SetupMenuListArrow reads
    /// (theme_painter_default.cc:545-604).
    pub menu_list_arrow_padding_size: f32,
    pub menu_list_arrow_width_in_dip: i32,
    /// WebThemeEngine::InnerSpinButtonExtraParams::spin_up
    /// (theme_painter_default.cc:732-736): the SpinButtonElement's
    /// GetUpDownState() is kUp and the element is hovered or active.
    pub spin_up: bool,
    /// The web NativeTheme's scrollbar arrow-button inputs
    /// NativeThemeBase::PaintInnerSpinButton paints its two halves with
    /// (native_theme_base.cc:652-689 through PaintArrowButton): the Fluent
    /// theme flag, the ColorProvider colors of the used color scheme and the
    /// arrow icon typeface. None for every other appearance.
    pub spin_arrow_theme: Option<InnerSpinButtonArrowTheme>,
}

/// The NativeThemeFluent / NativeThemeBase facts PaintArrowButton reads for
/// the inner spin button (native_theme_fluent.cc:154-260).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InnerSpinButtonArrowTheme {
    pub uses_fluent_scrollbars: bool,
    /// NativeThemeFluent::use_overlay_scrollbar(): rounded button
    /// backgrounds (native_theme_fluent.cc:163-186).
    pub uses_overlay_scrollbars: bool,
    pub colors: paint_input_types::layout_input_types::ScrollbarColors,
    pub arrow_icon_typeface:
        Option<&'static paint_input_types::layout_input_types::ScrollbarArrowIconTypeface>,
}

impl Default for FormControlPaintData {
    fn default() -> Self {
        Self {
            appearance: AppearanceValue::kNone,
            r#type: None,
            checked: false,
            indeterminate: false,
            is_progress: false,
            disabled: false,
            read_only: false,
            hovered: false,
            active: false,
            focused: false,
            auto_focus_ring: false,
            autofilled: false,
            value_ratio: None,
            slider_thumb_position: (0, 0),
            slider_host_accent: None,
            accent_color: PaintColor {
                red: 0.0,
                green: 117.0 / 255.0,
                blue: 1.0,
                alpha: 1.0,
            },
            menu_list_arrow_padding_size: 15.0,
            menu_list_arrow_width_in_dip: 15,
            spin_up: false,
            spin_arrow_theme: None,
        }
    }
}

/// SVG text geometry after textPath/rotate layout, relative to its fragment.
// cpp: layoutng_fragment_tree/fragment_tree.h:273-280
#[derive(Clone, PartialEq)]
pub struct SvgTextPaintData {
    pub visual_rect: FragmentPaintRect,
    pub glyph_origin: LayoutOffset,
    pub untransformed_size: LayoutSize,
    pub local_transform: TransformMatrix,
    pub scaling_factor: f64,
    pub has_transform: bool,
    pub hidden: bool,
}

impl Default for SvgTextPaintData {
    fn default() -> Self {
        Self {
            visual_rect: FragmentPaintRect::default(),
            glyph_origin: LayoutOffset::default(),
            untransformed_size: LayoutSize::default(),
            local_transform: TransformMatrix::default(),
            scaling_factor: 1.0,
            has_transform: false,
            hidden: false,
        }
    }
}

/// Chromium SVG viewport geometry, in SVG user coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SvgViewportGeometry {
    pub viewport: FragmentPaintRect,
    pub content_transform: TransformMatrix,
    pub clip: Option<FragmentPaintRect>,
    pub disabled: bool,
    /// Source: SVGRootPainter::TransformToPixelSnappedBorderBox. An SVG
    /// document root scales its stitched viewport to the snapped border box;
    /// an inline SVG does not while the experimental inline adjustment is off.
    pub is_document_element: bool,
    /// RuntimeEnabledFeatures::SvgInlineRootPixelSnappingScaleAdjustmentEnabled
    /// captured with the source viewport. This feature is test-only in the
    /// pinned Chromium revision and defaults to false in production.
    pub inline_root_pixel_snapping_scale_adjustment: bool,
}

/// The computed `scroll-snap-type` values retained by Layout for Paint.
/// Source: layout_style/style/scroll_snap_data.h:8-49.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollSnapAxisPaintData {
    #[default]
    Both,
    X,
    Y,
    Block,
    Inline,
    Pair,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollSnapStrictnessPaintData {
    #[default]
    Proximity,
    Mandatory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollSnapTypePaintData {
    pub is_none: bool,
    pub axis: ScrollSnapAxisPaintData,
    pub strictness: ScrollSnapStrictnessPaintData,
}

impl Default for ScrollSnapTypePaintData {
    fn default() -> Self {
        Self {
            is_none: true,
            axis: ScrollSnapAxisPaintData::Both,
            strictness: ScrollSnapStrictnessPaintData::Proximity,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollContainerPaintData {
    pub compositor_element_id: foundation::CompositorElementId,
    pub scrollable_axes: [bool; 2],
    /// LayoutScrollableArea::ScrollOrigin(). Chromium keeps this separate
    /// from the public scroll offset when building paint properties.
    pub scroll_origin: LayoutOffset,
    /// LayoutScrollableArea::ScrollPosition() (origin + scroll offset). This
    /// is the exact translation input used by PaintPropertyTreeBuilder.
    pub scroll_position: LayoutOffset,
    pub background_needs_repaint_on_scroll: Option<bool>,
    pub prefers_non_composited_scrolling: Option<bool>,
    /// `None` means that this producer did not query the source scroll area.
    /// `Some` carries the actual computed type, including explicit `none`.
    pub scroll_snap_type: Option<ScrollSnapTypePaintData>,
    pub container_rect: FragmentPaintRect,
    /// PaintLayerScrollableArea::ScrollingBackgroundVisualRect(), stored
    /// fragment-local after source pixel snapping. This is the display-item
    /// visual rect, not the enlarged background paint rect.
    pub scrolling_background_visual_rect: FragmentPaintRect,
    pub minimum_scroll_offset: LayoutOffset,
    pub maximum_scroll_offset: LayoutOffset,
    pub user_scrollable_horizontal: bool,
    pub user_scrollable_vertical: bool,
    pub scrolling_background_client_id: u64,
    pub scrolling_background_client_invalidation_reason:
        Option<foundation::PaintInvalidationReason>,
    pub scrolling_background_client_is_cacheable: bool,
    pub scrolling_background_client_is_just_created: Cell<bool>,
}

pub use paint_input_types::layout_input::{StickyAxisPaintData, StickyPositionPaintData};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_paint_slot_charges_once_and_releases_on_clear_or_drop() {
        let owner = memory_allocator::MemoryAllocator::new("FragmentPaint");
        let slot = PrePaintSlot::new_in(owner.clone());
        let live = || owner.stats().unwrap().live_bytes;
        assert_eq!(live(), 0);
        unsafe {
            slot.Ensure::<[u64; 8]>()[0] = 17;
            assert_eq!(slot.Ensure::<[u64; 8]>()[0], 17);
            assert_eq!(live(), 64);
            slot.Clear();
            assert_eq!(live(), 0);
            slot.Ensure::<u32>();
        }
        assert_eq!(live(), 4);
        drop(slot);
        assert_eq!(live(), 0);
    }

    #[test]
    fn fragment_paint_copy_on_write_keeps_the_original_allocator() {
        let owner = memory_allocator::MemoryAllocator::new("FragmentPaint");
        let live = || owner.stats().unwrap().live_bytes;
        let first = FragmentPaintData::new_in([0u8; 256], &owner);
        let initial = live();
        assert!(initial >= 256);
        let mut second = first.clone();
        assert_eq!(live(), initial);
        second.paint[0] = 7;
        assert_eq!(first.paint[0], 0);
        assert_eq!(live(), initial * 2);
        drop(first);
        assert_eq!(live(), initial);
        drop(second);
        assert_eq!(live(), 0);
    }

    #[test]
    fn boundary_defaults_match_source_fragment_semantics() {
        assert_eq!(FragmentKind::default(), FragmentKind::kBox);
        assert!(FragmentBoxSides::default().HasAllSides());
        assert_eq!(FragmentPaintRect::default().size, LayoutSize::default());
        assert_eq!(PaintResources::default().ArtifactToDeviceScale(), 1.0);
        assert!(PaintResources::default().images.is_empty());
        assert_eq!(FragmentPaintData::<u8>::default().kind, FragmentKind::kBox);
        assert_eq!(*FragmentPaintData::<u8>::default().paint, 0);
        assert!(PaintGlyphRun::default().glyphs.is_empty());
        assert_eq!(
            PaintGlyphRun::default().writing_mode,
            LayoutPaintWritingMode::kHorizontalTb
        );
        assert!(TextCombinePaintData::default().emphasis.is_none());
        assert_eq!(ColumnRule::default().line_style, BorderLineStyle::kNone);
        assert!(GapRulePaintData::default().rules.is_empty());
        assert_eq!(GapRule::default().side, GapRuleSide::Top);
        assert_eq!(
            FieldsetPaintData::default().border_outsets,
            LayoutEdges::default()
        );
        assert!(!ScrollbarPaintAxis::default()
            .display_item_client_is_just_created
            .get());
        assert!(ScrollbarPaintData::default().horizontal.is_none());
        assert_eq!(
            FormControlPaintData::default().appearance,
            AppearanceValue::kNone
        );
        assert_eq!(SvgTextPaintData::default().scaling_factor, 1.0);
        assert_eq!(
            SvgViewportGeometry::default().content_transform.values[0],
            1.0
        );
    }

    #[test]
    fn sticky_geometry_ignores_only_resolved_scroll_offsets() {
        let mut before = StickyPositionPaintData::default();
        before.horizontal = Some(StickyAxisPaintData {
            constraining_size: 20.0,
            current_sticky_offset: 4.0,
            ..Default::default()
        });
        let mut after = before;
        after.horizontal.as_mut().unwrap().current_sticky_offset = 9.0;
        assert!(before.same_geometry(&after));
        after.horizontal.as_mut().unwrap().constraining_size = 21.0;
        assert!(!before.same_geometry(&after));
    }

    #[test]
    fn prepaint_invalidation_preserves_own_and_descendant_causes() {
        let descendant = PrePaintInvalidation {
            descendant_needs_paint_property_update: true,
            ..Default::default()
        };
        assert!(!descendant.own());
        assert!(descendant.descendants());

        let subtree = PrePaintInvalidation {
            subtree_should_check_for_paint_invalidation: true,
            ..Default::default()
        };
        assert!(subtree.own());
        assert!(subtree.descendants());
    }
}
