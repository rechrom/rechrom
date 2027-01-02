#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::graphics_types;
use foundation::{Color, CompositingReasons, DynamicTo, IsFullPaintInvalidationReason, IsLayoutHeapSweepingOnOwningThread, Member, PaintInvalidationReason, PhysicalOffset, PhysicalRect, RuntimeEnabledFeatures, StringBuilder, SubtreePaintPropertyUpdateReason, ThreadAffinity, ThreadingTrait, TouchAction, TransformState, UniqueObjectId, Vector, Visitor};
use style_values::{EBackfaceVisibility, EColumnSpan, EDisplay, EOverflow, EOverscrollContainerType, EPosition, EVisibility};
use graphics_types::graphics::paint::display_item_client::DisplayItemClient;
use graphics_types::graphics::visual_rect_flags::VisualRectFlags;
use crate::fragment_data::{FragmentData, FragmentDataList};
use crate::physical_box_fragment::PhysicalBoxFragment;
use layout_geometry::geometry::axis::PhysicalAxis;
use layout_geometry::geometry::overflow_clip_axes::{
    kNoOverflowClip, kOverflowClipBothAxis, OverflowClipAxes,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::PseudoId;
use layout_style::style::cursor_list::CursorList;
use layout_style::style::fill_layer::FillLayer;
use layout_style::style::forward::Longhand;
use layout_style::style::image_resource_observer::{
    ImageResourceObserver, ImageResourceObserverVTable,
};
use layout_style::style::outline_type::OutlineType;
use layout_style::style::shape_value::ShapeValue;
use layout_style::style::style_difference::StyleDifference;
use layout_style::style::style_image::StyleImage;
use std::cell::{Cell, UnsafeCell};
use std::ffi::c_char;
use std::sync::atomic::{AtomicU32, Ordering};

static LAYOUT_OBJECT_IMAGE_OBSERVER_VTABLE: ImageResourceObserverVTable =
    ImageResourceObserverVTable {
        DebugName: |receiver| unsafe { &*receiver.cast::<LayoutObject>() }.DebugName(),
    };

use super::caret_rect::CaretShape;
use super::editing::forward::{PositionWithAffinity, TextAffinity};
use super::hit_test_phase::HitTestPhase;
use super::layout_block::LayoutBlock;
use super::layout_box::LayoutBox;
use super::layout_box_model_object::{LayoutBoxModelObject, PaintLayer};
use super::layout_input::{CompatibilityMode, NodeKind, PrintParams, ViewportGeometry};
use super::layout_input_types::ControlThemeMetrics;
use super::layout_object_child_list::LayoutObjectChildList;
use super::layout_object_factory_set::LayoutObjectFactorySet;
use super::layout_pass_scope::LayoutObjectFactoryScope;
// cpp: layoutng/internal/layout_object.h:278-278
pub use super::loader::resource::image_resource_observer::CanDeferInvalidation;
use super::map_coordinates_flags::MapCoordinatesFlags;
use super::outline_info::LayoutOutlineInfo;
use super::outline_rect_collector::OutlineRectCollector;
use super::pre_paint_subtree_walk_reasons::PrePaintSubtreeWalkReasons;
use super::scrollbar_theme_metrics::{RequireScrollbarTheme, ScrollbarThemeMetrics};
use super::selection_state::SelectionState;
use super::style_variant::StyleVariant;

mod layout_invalidation_layout_object_state_propagation;
use layout_invalidation_layout_object_state_propagation::{
    LayoutObjectDepthSlow, LayoutObjectSetDepthIncludingDescendants,
    LayoutObjectSetDescendantNeedsPaintPropertyUpdate,
    LayoutObjectSetScrollAnchorDisablingStyleChangedOnAncestor,
};

mod layout_invalidation_layout_object_image_observers;

mod layout_fragment_layout_object_fragment_queries;
mod layout_fragment_visual_rect_mapping;

mod layout_fragment_layout_object_selection_queries;

mod layout_fragment_layout_object_paint_dispatch;

mod layout_fragment_layout_object_paint_state;

mod layout_fragment_layout_object_effective_style;

mod layout_fragment_layout_object_gap_queries;

mod layout_fragment_layout_object_inline_fragment_state;

mod layout_invalidation_layout_object_paint_invalidation;

mod layout_fragment_layout_object_layer_queries;

mod layout_fragment_layout_object_coordinate_conversion;

mod layout_fragment_layout_object_bounding_geometry;

mod layout_fragment_layout_object_scroll_container_queries;

mod layout_algo_inline_layout_object_editing_queries;
pub use layout_algo_inline_layout_object_editing_queries::{
    AssociatedLayoutObjectOf, AssociatedLayoutObjectOfDefault,
};

mod layout_invalidation_layout_object_layer_mutation;

mod layout_invalidation_layout_object_style_services;

mod layout_invalidation_layout_object_prepaint_invalidation;

mod layout_invalidation_layout_object_display_lock;

// Node::layout_object_ and the core/layout-typed ElementRareData slots.
mod layout_object_dom_node;
pub use layout_object_dom_node::{
    GetAnchorPositionScrollData as GetElementAnchorPositionScrollData,
    GetOutOfFlowData as GetElementOutOfFlowData, ImplicitAnchorElement, LayoutObjectForNode,
    HitTestLayoutObject, LayoutObjectFromNode,
    SetAnchorPositionScrollData as SetElementAnchorPositionScrollData,
    SetOutOfFlowData as SetElementOutOfFlowData,
};

// These are forward declarations in the owning C++ header. Their concrete
// layouts belong to the hit-test and paint implementations.
// cpp: layoutng/internal/layout_object.h:89-91
pub enum HitTestLocation {}
pub enum HitTestRequest {}
pub enum HitTestResult {}

// cpp: layoutng/internal/layout_object.h:98-99
pub enum PaintInfo {}
pub enum PaintInvalidatorContext {}

// cpp: layoutng/internal/layout_object.h:97-97
pub enum StyleRequest {}

// cpp: layoutng/internal/layout_object.h:84-87
pub enum DisplayLockContext {}
pub enum AccompaniedFragmentIterator {}
// cpp: layoutng/internal/layout_object.h:83-83
pub enum PropertyTreeStateOrAlias {}

// cpp: layoutng/internal/layout_object.h:2700-2700
pub type OutlineInfo = LayoutOutlineInfo;

// cpp: layoutng/internal/layout_object.h:2461-2462
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IncludeDescendants(pub bool);

// This large owning header remains in progress. Independent value types and
// behaviors are mapped first; the bitfields, virtual interface, and member
// methods still require translation from layout_object.h.

// cpp: layoutng/internal/layout_object.h:105-110
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxQuadType {
    kMargin,
    kBorder,
    kPadding,
    kContent,
}

// cpp: layoutng/internal/layout_object.h:112-113
pub fn LocalRectForBoxQuad(fragment: &PhysicalBoxFragment, box_type: BoxQuadType) -> PhysicalRect {
    use layout_geometry::geometry::physical_rect::PhysicalRectExt;
    let mut rect = PhysicalRect::new(PhysicalOffset::default(), fragment.Size());
    match box_type {
        BoxQuadType::kMargin => rect.Expand(&fragment.Margins()),
        BoxQuadType::kBorder => {}
        BoxQuadType::kPadding => rect.Contract(&(fragment.Borders() + fragment.Scrollbar())),
        BoxQuadType::kContent => {
            rect.Contract(&(fragment.Borders() + fragment.Scrollbar() + fragment.Padding()))
        }
    }
    rect.size.width = rect.size.width.ClampNegativeToZero();
    rect.size.height = rect.size.height.ClampNegativeToZero();
    rect
}

// cpp: layoutng/internal/layout_object.h:115-115
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorDirective {
    kSetCursorBasedOnStyle,
    kSetCursor,
    kDoNotSetCursor,
}

pub use crate::layout_invalidation::MarkingBehavior;

// cpp: layoutng/internal/layout_object.h:122-122
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleRelayoutBehavior {
    kScheduleRelayout,
    kDontScheduleRelayout,
}

// cpp: layoutng/internal/layout_object.h:124-133
pub type BackgroundPaintLocation = u32;
pub const kBackgroundPaintInBorderBoxSpace: BackgroundPaintLocation = 1 << 0;
pub const kBackgroundPaintInContentsSpace: BackgroundPaintLocation = 1 << 1;
pub const kBackgroundPaintInBothSpaces: BackgroundPaintLocation =
    kBackgroundPaintInBorderBoxSpace | kBackgroundPaintInContentsSpace;

// cpp: layoutng/internal/layout_object.h:418-421
pub const kLayoutObjectDepthBits: u32 = 10;
pub const kMaxLayoutObjectDepth: u32 = (1u32 << kLayoutObjectDepthBits) - 1;

// cpp: layoutng/internal/layout_object.h:135-143
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DraggableRegionValue {
    pub bounds: PhysicalRect,
    pub draggable: bool,
}

// cpp: layoutng/internal/layout_object.h:149-151
#[cfg(debug_assertions)]
pub const kShowTreeCharacterOffset: i32 = 39;

// cpp: layoutng/internal/layout_object.h:165-183
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecalcScrollableOverflowResult {
    pub scrollable_overflow_changed: bool,
    pub rebuild_fragment_tree: bool,
}

impl RecalcScrollableOverflowResult {
    // cpp: layoutng/internal/layout_object.h:179-182
    pub fn Unite(&mut self, other: &Self) {
        self.scrollable_overflow_changed |= other.scrollable_overflow_changed;
        self.rebuild_fragment_tree |= other.rebuild_fragment_tree;
    }
}

// cpp: layoutng/internal/layout_object.h:1262-1265
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescendantIsolationState {
    kDescendantIsolationRequired,
    kDescendantIsolationNeedsUpdate,
}

// cpp: layoutng/internal/layout_object.h:1923-1928
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionedState {
    kIsStaticallyPositioned = 0,
    kIsRelativelyPositioned = 1,
    kIsOutOfFlowPositioned = 2,
    kIsStickyPositioned = 3,
}

// cpp: layoutng/internal/layout_object.h:2203-2203
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyStyleChanges {
    kNo,
    kYes,
}

// cpp: layoutng/internal/layout_object.h:3375-3379
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleChangeContext {
    pub did_prevent_spanner_descendants: bool,
}

// cpp: layoutng/internal/layout_object.h:2875-2878
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowRecalcType {
    kOnlyVisualOverflowRecalc,
    kLayoutAndVisualOverflowRecalc,
}

// Rust stores the source's bitfield values separately; the C++ bit packing is
// not an interop ABI in this standalone crate. Their accessors and mutation
// paths remain to be mapped before this owning header is complete.
// cpp: layoutng/internal/layout_object.h:3589-3909
pub(crate) struct LayoutObjectBitfields {
    pub(crate) layout_invalidation_: crate::layout_invalidation::LayoutInvalidationState,
    pub(crate) paint_invalidation_reason_for_pre_paint_: u8,
    positioned_state_: PositionedState,
    selection_state_: u8,
    selection_state_for_paint_: u8,
    subtree_paint_property_update_reasons_: u8,
    background_paint_location_: BackgroundPaintLocation,
    overflow_clip_axes_: u8,
    #[cfg(debug_assertions)]
    has_ax_object_: bool,
    #[cfg(debug_assertions)]
    pub(crate) set_needs_layout_forbidden_: bool,
    #[cfg(debug_assertions)]
    is_in_detached_non_dom_tree_: bool,
    #[cfg(debug_assertions)]
    as_image_observer_count_: u32,
    self_needs_scrollable_overflow_recalc_: bool,
    child_needs_scrollable_overflow_recalc_: bool,
    pub(crate) should_check_for_paint_invalidation_: bool,
    pub(crate) subtree_should_check_for_paint_invalidation_: bool,
    pub(crate) should_delay_full_paint_invalidation_: bool,
    pub(crate) subtree_should_do_full_paint_invalidation_: bool,
    may_need_paint_invalidation_animated_background_image_: bool,
    should_invalidate_selection_: bool,
    pub(crate) should_check_layout_for_paint_invalidation_: bool,
    pub(crate) descendant_should_check_layout_for_paint_invalidation_: bool,
    needs_paint_property_update_: bool,
    descendant_needs_paint_property_update_: bool,
    is_floating_: bool,
    is_anonymous_: bool,
    is_inline_: bool,
    pub(crate) is_in_layout_ng_inline_formatting_context_: bool,
    is_horizontal_writing_mode_: bool,
    has_layer_: bool,
    has_non_visible_overflow_: bool,
    has_transform_related_property_: bool,
    has_reflection_: bool,
    can_contain_absolute_position_objects_: bool,
    can_contain_fixed_position_objects_: bool,
    ever_had_layout_: bool,
    pub(crate) is_inside_multicol_: bool,
    inside_inactive_column_tab_: bool,
    pub(crate) subtree_change_listener_registered_: bool,
    pub(crate) notified_of_subtree_change_: bool,
    pub(crate) consumes_subtree_change_notification_: bool,
    children_inline_: bool,
    pub(crate) always_create_line_boxes_for_layout_inline_: bool,
    background_is_known_to_be_obscured_: bool,
    is_background_attachment_fixed_object_: bool,
    can_composite_background_attachment_fixed_: bool,
    is_scroll_anchor_object_: bool,
    scroll_anchor_disabling_style_changed_: bool,
    should_skip_layout_cache_: bool,
    pub(crate) has_box_decoration_background_: bool,
    background_needs_full_paint_invalidation_: bool,
    outline_may_be_affected_by_descendants_: bool,
    previous_outline_may_be_affected_by_descendants_: bool,
    previous_visibility_visible_: bool,
    is_truncated_: bool,
    pre_paint_subtree_walk_reasons_: u8,
    descendant_pre_paint_subtree_walk_reasons_: u8,
    inside_blocking_touch_event_handler_: bool,
    inside_blocking_wheel_event_handler_: bool,
    should_inherit_soft_navigation_context_: bool,
    should_inherit_container_timing_root_: bool,
    is_effective_root_scroller_: bool,
    is_global_root_scroller_: bool,
    registered_as_first_line_image_observer_: bool,
    being_destroyed_: bool,
    is_table_column_constraints_dirty_: bool,
    is_grid_placement_dirty_: bool,
    is_subgrid_min_max_sizes_cache_dirty_: bool,
    transform_affects_vector_effect_: bool,
    svg_descendant_may_have_transform_related_operations_: bool,
    has_viewport_dependence_: bool,
    should_skip_next_layout_shift_tracking_: bool,
    should_assume_paint_offset_translation_for_layout_shift_tracking_: bool,
    can_traverse_physical_fragments_: bool,
    whitespace_children_may_change_: bool,
    needs_devtools_info_: bool,
    may_contain_anchor_: bool,
    has_broken_spine_: bool,
    has_valid_cached_geometry_: Cell<bool>,
    scrollable_area_size_changed_: bool,
    may_be_non_contiguous_ifc_: bool,
    has_svg_text_descendants_: bool,
    pub(crate) is_multicol_container_: bool,
    contains_selection_focus_: bool,
    is_active_unbounded_element_or_descendant_: bool,
    depth_: u16,
}

impl Default for LayoutObjectBitfields {
    // cpp: layoutng/internal/layout_object.h:3589-3909
    fn default() -> Self {
        Self {
            layout_invalidation_: Default::default(),
            paint_invalidation_reason_for_pre_paint_: 0,
            positioned_state_: PositionedState::kIsStaticallyPositioned,
            selection_state_: 0,
            selection_state_for_paint_: 0,
            subtree_paint_property_update_reasons_: 0,
            background_paint_location_: kBackgroundPaintInBorderBoxSpace,
            overflow_clip_axes_: 0,
            #[cfg(debug_assertions)]
            has_ax_object_: false,
            #[cfg(debug_assertions)]
            set_needs_layout_forbidden_: false,
            #[cfg(debug_assertions)]
            is_in_detached_non_dom_tree_: false,
            #[cfg(debug_assertions)]
            as_image_observer_count_: 0,
            self_needs_scrollable_overflow_recalc_: false,
            child_needs_scrollable_overflow_recalc_: false,
            should_check_for_paint_invalidation_: true,
            subtree_should_check_for_paint_invalidation_: false,
            should_delay_full_paint_invalidation_: false,
            subtree_should_do_full_paint_invalidation_: false,
            may_need_paint_invalidation_animated_background_image_: false,
            should_invalidate_selection_: false,
            should_check_layout_for_paint_invalidation_: true,
            descendant_should_check_layout_for_paint_invalidation_: true,
            needs_paint_property_update_: true,
            descendant_needs_paint_property_update_: true,
            is_floating_: false,
            is_anonymous_: false,
            is_inline_: true,
            is_in_layout_ng_inline_formatting_context_: false,
            is_horizontal_writing_mode_: true,
            has_layer_: false,
            has_non_visible_overflow_: false,
            has_transform_related_property_: false,
            has_reflection_: false,
            can_contain_absolute_position_objects_: false,
            can_contain_fixed_position_objects_: false,
            ever_had_layout_: false,
            is_inside_multicol_: false,
            inside_inactive_column_tab_: false,
            subtree_change_listener_registered_: false,
            notified_of_subtree_change_: false,
            consumes_subtree_change_notification_: false,
            children_inline_: false,
            always_create_line_boxes_for_layout_inline_: false,
            background_is_known_to_be_obscured_: false,
            is_background_attachment_fixed_object_: false,
            can_composite_background_attachment_fixed_: false,
            is_scroll_anchor_object_: false,
            scroll_anchor_disabling_style_changed_: false,
            should_skip_layout_cache_: false,
            has_box_decoration_background_: false,
            background_needs_full_paint_invalidation_: true,
            outline_may_be_affected_by_descendants_: false,
            previous_outline_may_be_affected_by_descendants_: false,
            previous_visibility_visible_: false,
            is_truncated_: false,
            pre_paint_subtree_walk_reasons_: 0b1111,
            descendant_pre_paint_subtree_walk_reasons_: 0,
            inside_blocking_touch_event_handler_: false,
            inside_blocking_wheel_event_handler_: false,
            should_inherit_soft_navigation_context_: true,
            should_inherit_container_timing_root_: true,
            is_effective_root_scroller_: false,
            is_global_root_scroller_: false,
            registered_as_first_line_image_observer_: false,
            being_destroyed_: false,
            is_table_column_constraints_dirty_: false,
            is_grid_placement_dirty_: true,
            is_subgrid_min_max_sizes_cache_dirty_: true,
            transform_affects_vector_effect_: false,
            svg_descendant_may_have_transform_related_operations_: false,
            has_viewport_dependence_: false,
            should_skip_next_layout_shift_tracking_: true,
            should_assume_paint_offset_translation_for_layout_shift_tracking_: false,
            can_traverse_physical_fragments_: true,
            whitespace_children_may_change_: false,
            needs_devtools_info_: false,
            may_contain_anchor_: false,
            has_broken_spine_: false,
            has_valid_cached_geometry_: Cell::new(false),
            scrollable_area_size_changed_: false,
            may_be_non_contiguous_ifc_: false,
            has_svg_text_descendants_: false,
            is_multicol_container_: false,
            contains_selection_focus_: false,
            is_active_unbounded_element_or_descendant_: false,
            depth_: 0,
        }
    }
}

// LayoutObject is abstract in C++ (GetName is pure virtual). It is not given
// a standalone constructor here; concrete layout classes own its base value.
// DisplayItemClient precedes LayoutObject's own fields as the source base does.
// cpp: layoutng/internal/layout_object.h:280-280,3917-3927,3931
// C++ identifies the most-derived object through its vtable. Rust's base-first
// representation needs an explicit tag for equivalent virtual dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutObjectClass {
    Base,
    BoxModelObject,
    Box,
    Block,
    FlexibleBox,
    Grid,
    Table,
    TableCaption,
    TableCell,
    TableColumn,
    TableRow,
    TableSection,
    BlockFlow,
    ListItem,
    InlineListItem,
    InsideListMarker,
    OutsideListMarker,
    TextCombine,
    // Most-derived vtable identities from //src/layoutng_forms. The concrete
    // objects stay in that crate; this base tag drives virtual dispatch.
    TextControlSingleLine,
    TextControlMultiLine,
    TextControlInnerEditor,
    Fieldset,
    SvgGroup,
    SvgHiddenContainer,
    SvgResourceClipper,
    SvgResourceMasker,
    // One tag per most-derived Chromium resource class
    // (core/layout/svg/layout_svg_resource_*.h).
    SvgResourceLinearGradient,
    SvgResourceRadialGradient,
    SvgResourcePattern,
    SvgResourceFilter,
    SvgResourceMarker,
    SvgViewportContainer,
    SvgShape,
    // core/layout/svg/layout_svg_image.h: LayoutSVGImage.
    SvgImage,
    SvgRoot,
    SvgForeignObject,
    SvgInline,
    SvgTSpan,
    SvgText,
    SvgInlineText,
    SvgTextPath,
    Replaced,
    View,
    Inline,
    Text,
    GridLanes,
    MathMLBlock,
    MathMLBlockFlow,
}

impl LayoutObjectClass {
    /// These objects share LayoutBlockFlow storage for the fragment ABI.
    /// In Blink they inherit LayoutObject through LayoutSVGModelObject,
    /// unlike the SVG root, foreignObject and text (layout_svg_model_object.h:44,
    /// layout_svg_container.h:36, layout_svg_shape.h:52, layout_svg_image.h:35).
    pub fn IsSVGModelObject(self) -> bool {
        matches!(
            self,
            Self::SvgGroup
                | Self::SvgViewportContainer
                | Self::SvgHiddenContainer
                | Self::SvgResourceMasker
                | Self::SvgResourceLinearGradient
                | Self::SvgResourceRadialGradient
                | Self::SvgResourcePattern
                | Self::SvgResourceFilter
                | Self::SvgResourceMarker
                | Self::SvgResourceClipper
                | Self::SvgShape
                | Self::SvgImage
        )
    }

    /// LayoutSVGResourceContainer::IsSVGPaintServer over the most-derived
    /// class (core/layout/svg/layout_svg_resource_container.h:65-71).
    pub fn IsSVGPaintServer(self) -> bool {
        matches!(
            self,
            Self::SvgResourceLinearGradient
                | Self::SvgResourceRadialGradient
                | Self::SvgResourcePattern
        )
    }

    pub fn IsTableClass(self) -> bool {
        matches!(
            self,
            Self::Table
                | Self::TableCaption
                | Self::TableCell
                | Self::TableColumn
                | Self::TableRow
                | Self::TableSection
        )
    }
}

/// The element-type identities Blink's LayoutObject subclasses answer
/// through virtual `IsOfType` methods (layout_object.h IsBR, IsLayoutImage,
/// IsMedia, IsVideo, IsCanvas, IsLayoutIFrame, IsEmbeddedObject). Rechrom
/// shares one Rust class for several of them (LayoutBR with LayoutText,
/// LayoutImage / LayoutMedia / LayoutVideo / LayoutHTMLCanvas /
/// LayoutEmbeddedContent with LayoutReplaced), so the element's
/// CreateLayoutObject choice is recorded here once, when the object is bound
/// to its element (`LayoutObject::BindDOMNode` / `SetDOMNode`), and the
/// virtual dispatch reads it without a DOM lookup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutObjectTypeTags(u8);

#[allow(non_upper_case_globals)]
impl LayoutObjectTypeTags {
    /// HTMLBRElement::CreateLayoutObject -> LayoutBR.
    pub const kBR: u8 = 1 << 0;
    /// LayoutImage from an HTML image, an image input or generated content.
    pub const kImageElement: u8 = 1 << 1;
    /// HTMLMediaElement::CreateLayoutObject -> LayoutMedia.
    pub const kMedia: u8 = 1 << 2;
    /// HTMLVideoElement::CreateLayoutObject -> LayoutVideo.
    pub const kVideo: u8 = 1 << 3;
    /// HTMLCanvasElement::CreateLayoutObject -> LayoutHTMLCanvas.
    pub const kCanvas: u8 = 1 << 4;
    /// HTMLFrameElementBase / HTMLFencedFrameElement -> LayoutIFrame.
    pub const kFrame: u8 = 1 << 5;
    /// HTMLPlugInElement (embed, object) -> LayoutEmbeddedObject.
    pub const kEmbeddedObject: u8 = 1 << 6;
    /// QuoteContentData::CreateLayoutObject -> anonymous LayoutQuote.
    pub const kQuote: u8 = 1 << 7;

    /// The tags the element's CreateLayoutObject implies.
    pub fn FromNode(node: dom_node::LiveNode<'_>) -> Self {
        if !node.IsAnyHTMLElement() {
            return Self::default();
        }
        let mut tags = 0;
        match node.LocalName() {
            "br" => tags |= Self::kBR,
            "img" => tags |= Self::kImageElement,
            "input"
                if node.InputType()
                    == Some(dom_node::persistent_document::DOMInputType::kImage) =>
            {
                tags |= Self::kImageElement
            }
            "canvas" => tags |= Self::kCanvas,
            "frame" | "iframe" | "fencedframe" => tags |= Self::kFrame,
            "embed" | "object" => tags |= Self::kEmbeddedObject,
            _ => {}
        }
        if node.IsMediaElement() {
            tags |= Self::kMedia;
        }
        if node.IsVideoElement() {
            tags |= Self::kVideo;
        }
        Self(tags)
    }

    pub fn Has(self, tag: u8) -> bool {
        self.0 & tag != 0
    }
}

#[repr(C)]
pub struct LayoutObject {
    display_item_client_: DisplayItemClient,
    image_resource_observer_: ImageResourceObserver,
    runtime_class_: Cell<LayoutObjectClass>,
    // Rust's translated packages do not share a C++ vtable. Keep the exact
    // factory/vtable set that constructed this source object by reference so
    // later FragmentData and Paint lifecycle calls dispatch through the same
    // implementation without a thread-local adapter or copied metadata.
    factory_set_: *const LayoutObjectFactorySet,
    pub(crate) bitfields_: LayoutObjectBitfields,
    style_: Member<ComputedStyle>,
    // Blink `Member<Node> node_` (layout_object.h): the real DOM node this
    // object stands for, bound under the Document lease when the
    // LayoutTreeBuilder attaches it. None for anonymous objects and for
    // generated children with no DOM node. Read through `GetNode()`.
    node_: Option<dom_node::Node>,
    // The LayoutTreeBuilder's classification of the node this object was
    // created for (the factory's choice of LayoutObject subclass), fixed at
    // creation; None for an object created without a node. A retained
    // object always keeps its kind: the builder replaces the object when the
    // kind changes.
    source_kind_: Option<NodeKind>,
    // LayoutObjectCreation::style_generated, fixed at creation: the object
    // renders style-generated content (Blink LayoutObject::IsStyleGenerated:
    // no node, or a PseudoElement node).
    is_style_generated_: bool,
    // Blink's virtual IsOfType identities that the element's
    // CreateLayoutObject fixes (LayoutBR, LayoutImage, LayoutMedia,
    // LayoutVideo, LayoutHTMLCanvas, LayoutIFrame, LayoutEmbeddedObject),
    // set from the element when the object is bound to it.
    type_tags_: Cell<LayoutObjectTypeTags>,
    anonymous_layout_owner_: Member<LayoutObject>,
    // The LayoutTreeBuilder's attachment inputs beside the ComputedStyle
    // (document resource bindings, first-line style, font binding, the
    // detach notification); None for anonymous objects. See
    // [`LayoutObjectAttachment`].
    attachment_: Option<Box<LayoutObjectAttachment>>,
    parent_: Member<LayoutObject>,
    previous_: Member<LayoutObject>,
    next_: Member<LayoutObject>,
    // The non-moving LayoutObject owns its first fragment directly. Only
    // subsequent fragments need independent GC storage. The paint lifecycle
    // updates the list through MutableForPainting on the document sequence.
    fragment_: UnsafeCell<FragmentDataList>,
    // Rechrom's resident document-order position: the 1-based preorder index
    // among LayoutObjects with a Node (0 for anonymous objects, or before the
    // first index build). Chromium compares positions directly through the
    // LayoutObject/Node graph; Rechrom's selection endpoints and paint
    // sibling ordering carry this dense index, so the layout boundary object
    // index writes it here on every rebuild after a topology mutation instead
    // of copying it into each FragmentData slot.
    logical_tree_order_: Cell<u64>,
    #[cfg(debug_assertions)]
    is_destroyed_: bool,
}

/// What the DOM's LayoutTreeBuilder hands a LayoutObject besides its
/// ComputedStyle (core/dom/layout_tree_builder.cc CreateLayoutObject): the
/// document resource client edges Blink keeps outside ComputedStyle
/// (SVGResources, LayoutImageResource), the element's ::first-line style, the
/// resolved platform Font binding Rechrom completes before layout, the
/// generated-content hit-test owner and Element::DetachLayoutTree's identity
/// notification. The tree root also carries the frame's
/// [`DocumentLayoutFacts`] and the reusable font environment.
#[derive(Default)]
pub(crate) struct LayoutObjectAttachment {
    pub(crate) style_resources: std::sync::Arc<super::layout_input::StyleResourceData>,
    pub(crate) first_line_style: Member<ComputedStyle>,
    pub(crate) inherited_first_line: Option<Box<InheritedFirstLineStyle>>,
    pub(crate) first_line_style_resources:
        Option<std::sync::Arc<super::layout_input::StyleResourceData>>,
    // The Font last resolved for this object's style, and whether it is still
    // current (a style replacement clears it; PrepareTree rebinds).
    pub(crate) bound_font: Member<font_engine::description::Font>,
    pub(crate) font_binding_clean: bool,
    pub(crate) hit_test_node_owner: Option<u64>,
    // The id the LayoutTreeBuilder attached this object under (the DOM node
    // id, or the generated-content id of a pseudo part).
    pub(crate) source_id: u64,
    // The LayoutTreeBuilder's name for the attachment (diagnostics).
    pub(crate) debug_name: Option<std::sync::Arc<str>>,
    pub(crate) detach_sink: Option<std::rc::Rc<std::cell::RefCell<Vec<u64>>>>,
    pub(crate) document_facts: Option<Box<DocumentLayoutFacts>>,
    pub(crate) reusable_layout_environment:
        Option<std::sync::Arc<super::boundary::layout_boundary::ReusableLayoutEnvironment>>,
}

/// The cached parent override and result of an uncached first-line request
/// (layout_object.cc:4511-4548). Kept on the receiving object because its
/// platform-bound StyleRef may be replaced independently of the DOM style.
pub(crate) struct InheritedFirstLineStyle {
    pub(crate) source: Member<ComputedStyle>,
    pub(crate) style: Member<ComputedStyle>,
}

impl LayoutObjectAttachment {
    fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.first_line_style);
        if let Some(line) = &self.inherited_first_line {
            visitor.Trace(&line.source);
            visitor.Trace(&line.style);
        }
        visitor.Trace(&self.bound_font);
    }
}

/// The Document / Settings / LocalFrameView facts layout reads through
/// GetDocument() and GetFrameView() in Blink (compatibility mode, printing,
/// viewport, scrollbar and control themes, ...), installed on the root
/// before each layout from Layout's FrameLayoutState.
#[derive(Clone)]
pub struct DocumentLayoutFacts {
    pub compatibility_mode: CompatibilityMode,
    pub printing: bool,
    pub should_print_backgrounds: bool,
    /// ViewPainter::ShouldApplyRootBackgroundBehavior (view_painter.cc:461-463).
    pub should_apply_root_background_behavior: bool,
    /// Media features use the default sheet before page and printer margins.
    pub print_params: Option<PrintParams>,
    pub vertical_scroll_enforced: bool,
    pub fullscreen_element_blocks_layout_view_scroll: bool,
    pub device_pixel_ratio: f64,
    pub canvas_draw_element_enabled: bool,
    pub prefer_non_composited_scrolling_enabled: bool,
    /// Layout-zoom coordinates: the FrameLayoutState's CSS-pixel viewport
    /// scaled once by LayoutZoomFactor.
    pub viewport: Option<ViewportGeometry>,
    pub media_panel_page: Option<super::layout_input::MediaPanelPageFacts>,
    pub minimum_font_physical_size: Option<f32>,
    pub scrollbar_theme: Option<ScrollbarThemeMetrics>,
    pub control_theme: ControlThemeMetrics,
    pub text_theme: style_values::TextTheme,
    pub raster_inducing_scroll: bool,
    /// StyleEngine::UsesFirstLineRules: some attached element has a
    /// ::first-line style.
    pub has_first_line_styles: bool,
    /// Document::ViewportDefiningElement (core/dom/document.cc): the
    /// document element, or the body when the root's visible overflow lets
    /// the body's propagate to the viewport.
    pub viewport_defining_element: Option<dom_node::Node>,
    /// The facts were installed (the tree was prepared for layout).
    pub prepared: bool,
}

impl DocumentLayoutFacts {
    /// The facts before the first PrepareTree installs the frame's.
    pub fn Initial() -> &'static DocumentLayoutFacts {
        thread_local! {
            static INITIAL: &'static DocumentLayoutFacts =
                Box::leak(Box::new(DocumentLayoutFacts::default()));
        }
        INITIAL.with(|facts| *facts)
    }
}

impl Default for DocumentLayoutFacts {
    fn default() -> Self {
        Self {
            compatibility_mode: CompatibilityMode::kStandards,
            printing: false,
            should_print_backgrounds: false,
            should_apply_root_background_behavior: true,
            print_params: None,
            vertical_scroll_enforced: false,
            fullscreen_element_blocks_layout_view_scroll: false,
            device_pixel_ratio: 1.0,
            canvas_draw_element_enabled: false,
            prefer_non_composited_scrolling_enabled: false,
            viewport: None,
            media_panel_page: None,
            minimum_font_physical_size: None,
            scrollbar_theme: None,
            control_theme: ControlThemeMetrics::default(),
            text_theme: Default::default(),
            raster_inducing_scroll: false,
            has_first_line_styles: false,
            viewport_defining_element: None,
            prepared: false,
        }
    }
}

// cpp: layoutng/internal/layout_object.h:3935-3939
#[allow(non_upper_case_globals)]
impl ThreadingTrait for LayoutObject {
    const kAffinity: ThreadAffinity = ThreadAffinity::kMainThreadOnly;
}

// cpp: layoutng/internal/layout_object.h:3941-3943
impl PartialEq for LayoutObject {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for LayoutObject {}

// C++ also defines reference/pointer and pointer/reference overloads. Rust
// names them explicitly while retaining address comparison.
// cpp: layoutng/internal/layout_object.h:3941-3943
pub fn LayoutObjectReferenceEqualsPointer(
    object: &LayoutObject,
    other: *const LayoutObject,
) -> bool {
    std::ptr::eq(object, other)
}

// cpp: layoutng/internal/layout_object.h:3941-3943
pub fn LayoutObjectPointerEqualsReference(
    object: *const LayoutObject,
    other: &LayoutObject,
) -> bool {
    std::ptr::eq(object, other)
}

// Destroy() is invoked through the base pointer but WillBeDestroyed() is a
// virtual call. The concrete layout-object family must provide this dispatch
// when its owners are connected; a base-only call would skip derived cleanup.
// cpp: layoutng/internal/layout_object_fragment_data.cc:89-102
use crate::block_virtual_dispatch::{
    DispatchLayoutObjectAddOutlineRects,
    DispatchLayoutObjectCanHaveChildren,
    DispatchLayoutObjectClearFirstInlineFragmentItemIndex,
    DispatchLayoutObjectFirstInlineFragmentItemIndex,
    DispatchLayoutObjectHasInlineFragments,
    DispatchLayoutObjectIsBR,
    DispatchLayoutObjectIsBox,
    DispatchLayoutObjectIsBoxModelObject,
    DispatchLayoutObjectIsCanvas,
    DispatchLayoutObjectIsChildAllowed,
    DispatchLayoutObjectIsCounter,
    DispatchLayoutObjectIsCustomLayoutLoaded,
    DispatchLayoutObjectIsEligibleForPaintOrLayoutContainment,
    DispatchLayoutObjectIsEmbeddedObject,
    DispatchLayoutObjectIsFieldset,
    DispatchLayoutObjectIsFlexibleBox,
    DispatchLayoutObjectIsFragmentLessBox,
    DispatchLayoutObjectIsFrameSet,
    DispatchLayoutObjectIsImage,
    DispatchLayoutObjectIsInitialLetterBox,
    DispatchLayoutObjectIsInlineListItem,
    DispatchLayoutObjectIsLayoutBlock,
    DispatchLayoutObjectIsLayoutBlockFlow,
    DispatchLayoutObjectIsLayoutCustom,
    DispatchLayoutObjectIsLayoutEmbeddedContent,
    DispatchLayoutObjectIsLayoutGrid,
    DispatchLayoutObjectIsLayoutGridLanes,
    DispatchLayoutObjectIsLayoutIFrame,
    DispatchLayoutObjectIsLayoutImage,
    DispatchLayoutObjectIsLayoutInline,
    DispatchLayoutObjectIsLayoutInsideListMarker,
    DispatchLayoutObjectIsLayoutListItem,
    DispatchLayoutObjectIsLayoutOutsideListMarker,
    DispatchLayoutObjectIsLayoutReplaced,
    DispatchLayoutObjectIsLayoutTableCol,
    DispatchLayoutObjectIsLayoutTextCombine,
    DispatchLayoutObjectIsLayoutView,
    DispatchLayoutObjectIsMathML,
    DispatchLayoutObjectIsMathMLRoot,
    DispatchLayoutObjectIsMedia,
    DispatchLayoutObjectIsQuote,
    DispatchLayoutObjectIsReplacedNormalFlowStackingContext,
    DispatchLayoutObjectIsRuby,
    DispatchLayoutObjectIsSVG,
    DispatchLayoutObjectIsSVGContainer,
    DispatchLayoutObjectIsSVGHiddenContainer,
    DispatchLayoutObjectIsSVGImage,
    DispatchLayoutObjectIsSVGInlineText,
    DispatchLayoutObjectIsSVGResourceContainer,
    DispatchLayoutObjectIsSVGRoot,
    DispatchLayoutObjectIsSVGShape,
    DispatchLayoutObjectIsSVGTSpan,
    DispatchLayoutObjectIsSVGTextPath,
    DispatchLayoutObjectIsSVGTransformableContainer,
    DispatchLayoutObjectIsSVGViewportContainer,
    DispatchLayoutObjectIsTable,
    DispatchLayoutObjectIsTableCaption,
    DispatchLayoutObjectIsTableCell,
    DispatchLayoutObjectIsTableRow,
    DispatchLayoutObjectIsTableSection,
    DispatchLayoutObjectIsText,
    DispatchLayoutObjectIsTextArea,
    DispatchLayoutObjectIsTextControlInnerEditor,
    DispatchLayoutObjectIsTextField,
    DispatchLayoutObjectIsValidColumnSpannerInTree,
    DispatchLayoutObjectIsVideo,
    DispatchLayoutObjectIsViewTransitionRoot,
    DispatchLayoutObjectLocalToSVGParentTransform,
    DispatchLayoutObjectOffsetFromContainerInternal,
    DispatchLayoutObjectQuadsInAncestorInternal,
    DispatchLayoutObjectRespectsCSSOverflow,
    DispatchLayoutObjectSetFirstInlineFragmentItemIndex,
    DispatchLayoutObjectSetNeedsTextMetricsUpdate,
    DispatchLayoutObjectStitchedRowGapIndex,
    DispatchLayoutObjectUpdateFromElement,
    DispatchLayoutObjectVirtualChildren,
    DispatchLayoutObjectVisualRectRespectsVisibility,
    DispatchLayoutObjectWillBeDestroyed,
    LayoutObjectAdditionalCompositingReasonsProvider,
    LayoutObjectCanHaveAdditionalCompositingReasonsProvider,
    LayoutObjectIsEligibleForSizeContainmentProvider,
};
unsafe extern "Rust" {
    fn LayoutObjectGetCachedPseudoElementStyleProvider(
        object: &LayoutObject,
        pseudo_id: PseudoId,
    ) -> *const ComputedStyle;
    fn LayoutObjectDumpLayoutObjectProvider(
        object: &LayoutObject,
        output: &mut StringBuilder,
        dump_address: bool,
        show_tree_character_offset: u32,
    );
    fn LayoutObjectShowTreeForThisProvider(object: &LayoutObject);
    fn LayoutObjectShowLayoutObjectProvider(object: &LayoutObject);
    fn LayoutObjectDumpLayoutTreeAndMarkProvider(
        object: &LayoutObject,
        output: &mut StringBuilder,
        marked_object1: *const LayoutObject,
        marked_label1: *const c_char,
        marked_object2: *const LayoutObject,
        marked_label2: *const c_char,
        depth: u32,
    );
    fn LayoutObjectAssertFragmentTreeProvider(object: &LayoutObject, display_locked: bool);
    fn LayoutObjectSetLayoutNeededForbiddenScopeConstructProvider(
        object: *mut LayoutObject,
    ) -> SetLayoutNeededForbiddenScope;
    fn LayoutObjectSetLayoutNeededForbiddenScopeDestructProvider(
        scope: &mut SetLayoutNeededForbiddenScope,
    );
    fn ShowTreeProvider(object: *const LayoutObject);
    fn ShowLayoutTreeProvider(object: *const LayoutObject);
    fn ShowLayoutTreeWithSecondProvider(object1: *const LayoutObject, object2: *const LayoutObject);
    fn LayoutObjectPaintProvider(object: &LayoutObject, info: &PaintInfo);
    fn LayoutObjectAddDraggableRegionsProvider(
        object: &mut LayoutObject,
        regions: &mut Vector<DraggableRegionValue>,
    );
    fn LayoutObjectHitTestAllPhasesProvider(
        object: &mut LayoutObject,
        result: &mut HitTestResult,
        location: &HitTestLocation,
        accumulated_offset: &PhysicalOffset,
    ) -> bool;
    fn LayoutObjectUpdateHitTestResultProvider(
        object: &LayoutObject,
        result: &mut HitTestResult,
        offset: &PhysicalOffset,
    );
    fn LayoutObjectNodeAtPointProvider(
        object: &mut LayoutObject,
        result: &mut HitTestResult,
        location: &HitTestLocation,
        accumulated_offset: &PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool;
    fn LayoutObjectInvalidatePaintProvider(
        object: &LayoutObject,
        context: &PaintInvalidatorContext,
    );
    fn LayoutObjectDebugRectProvider(object: &LayoutObject) -> PhysicalRect;
    fn DispatchLayoutObjectHasNonIsolatedBlendingDescendants(object: *const LayoutObject) -> bool;
    fn LayoutObjectAssertClearedPaintInvalidationFlagsProvider(object: *const LayoutObject);
    fn LayoutObjectSetShouldInheritContainerTimingRootProvider(
        object: *mut LayoutObject,
        inherit: bool,
    );
    fn LayoutObjectIsMenuListProvider(object: *const LayoutObject) -> bool;
    fn LayoutObjectVisibleToHitTestRequestProvider(
        object: *const LayoutObject,
        request: &HitTestRequest,
    ) -> bool;
    fn MutableForPaintingSetShouldDoFullPaintInvalidationProvider(
        object: *mut LayoutObject,
        reason: PaintInvalidationReason,
    );
    fn MutableForPaintingSetShouldDoFullPaintInvalidationWithoutLayoutChangeProvider(
        object: *mut LayoutObject,
        reason: PaintInvalidationReason,
    );
    fn LayoutObjectSetCanCompositeBackgroundAttachmentFixedProvider(
        object: *mut LayoutObject,
        value: bool,
    );
    fn LayoutObjectFirstLineStyleWithoutFallbackProvider(
        object: *const LayoutObject,
    ) -> *const ComputedStyle;
    fn LayoutObjectAddAsImageObserverProvider(object: *mut LayoutObject, image: *mut StyleImage);
    fn LayoutObjectRemoveAsImageObserverProvider(object: *mut LayoutObject, image: *mut StyleImage);
    fn LayoutObjectUpdateImageProvider(
        object: *mut LayoutObject,
        old_image: *mut StyleImage,
        new_image: *mut StyleImage,
    );
    fn LayoutObjectUpdateShapeImageProvider(
        object: *mut LayoutObject,
        old_shape: *const ShapeValue,
        new_shape: *const ShapeValue,
    );
    fn LayoutObjectUpdateFillImagesProvider(
        object: *mut LayoutObject,
        old_layers: *const FillLayer,
        new_layers: *const FillLayer,
    );
    fn LayoutObjectUpdateCursorImagesProvider(
        object: *mut LayoutObject,
        old_cursors: *const CursorList,
        new_cursors: *const CursorList,
    );
    fn LayoutObjectInvalidateSelectedChildrenOnStyleChangeProvider(object: *mut LayoutObject);
    fn LayoutObjectAdjustStyleDifferenceProvider(
        object: *const LayoutObject,
        difference: StyleDifference,
    ) -> StyleDifference;
    fn LayoutObjectUpdateImageObserversProvider(
        object: *mut LayoutObject,
        old_style: *const ComputedStyle,
        new_style: *const ComputedStyle,
    );
    fn LayoutObjectUpdateFirstLineImageObserversProvider(
        object: *mut LayoutObject,
        new_style: *const ComputedStyle,
    );
    fn LayoutObjectApplyPseudoElementStyleChangesProvider(
        object: *mut LayoutObject,
        old_style: *const ComputedStyle,
    );
    fn LayoutObjectApplyFirstLineChangesProvider(
        object: *mut LayoutObject,
        old_style: *const ComputedStyle,
    );
}

// cpp: layoutng/internal/layout_object_fragment_data.cc:76-76
static ALLOW_DESTROYING_IN_FINALIZER: AtomicU32 = AtomicU32::new(0);

// cpp: layoutng/internal/layout_object.h:157-163
pub struct AllowDestroyingLayoutObjectInFinalizerScope;

impl AllowDestroyingLayoutObjectInFinalizerScope {
    // cpp: layoutng/internal/layout_object_fragment_data.cc:78-81
    pub fn new() -> Self {
        ALLOW_DESTROYING_IN_FINALIZER.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for AllowDestroyingLayoutObjectInFinalizerScope {
    // cpp: layoutng/internal/layout_object_fragment_data.cc:83-87
    fn drop(&mut self) {
        assert!(ALLOW_DESTROYING_IN_FINALIZER.load(Ordering::Relaxed) > 0);
        ALLOW_DESTROYING_IN_FINALIZER.fetch_sub(1, Ordering::Relaxed);
    }
}

// cpp: layoutng/internal/layout_object.h:489-499
pub struct SetLayoutNeededForbiddenScope {
    pub(crate) layout_object_: *mut LayoutObject,
    pub(crate) preexisting_forbidden_: bool,
}

impl SetLayoutNeededForbiddenScope {
    // cpp: layoutng/internal/layout_object.h:493-493
    pub fn new(object: &mut LayoutObject) -> Self {
        unsafe { LayoutObjectSetLayoutNeededForbiddenScopeConstructProvider(object) }
    }
}

impl Drop for SetLayoutNeededForbiddenScope {
    // cpp: layoutng/internal/layout_object.h:494-494
    fn drop(&mut self) {
        unsafe { LayoutObjectSetLayoutNeededForbiddenScopeDestructProvider(self) }
    }
}

// The source creates this short-lived mutator from a const LayoutObject and
// explicitly const_casts its owner; the raw pointer preserves that boundary.
// cpp: layoutng/internal/layout_object.h:2967-2970,3068-3072
pub struct MutableForPainting {
    layout_object_: *mut LayoutObject,
}

impl MutableForPainting {
    // cpp: layoutng/internal/layout_object.h:3071-3072
    fn new(layout_object: &LayoutObject) -> Self {
        Self {
            layout_object_: layout_object as *const LayoutObject as *mut LayoutObject,
        }
    }

    // cpp: layoutng/internal/layout_object.h:2973-2973
    pub fn ClearPaintFlags(&mut self) {
        unsafe { &mut *self.layout_object_ }.ClearPaintFlags();
    }

    // cpp: layoutng/internal/layout_object.h:2986-2988
    pub fn EnsureIsReadyForPaintInvalidation(&mut self) {
        unsafe { &mut *self.layout_object_ }.EnsureIsReadyForPaintInvalidation();
    }

    // cpp: core/layout/layout_object.h:3089-3095
    pub fn SetShouldCheckForPaintInvalidation(&mut self) {
        let object = unsafe { &mut *self.layout_object_ };
        object.CheckIsNotDestroyed();
        object
            .bitfields_
            .should_check_layout_for_paint_invalidation_ = true;
        object.bitfields_.should_check_for_paint_invalidation_ = true;
    }

    // cpp: layoutng/internal/layout_object.h:2979-2979
    pub fn SetShouldDoFullPaintInvalidation(&mut self, reason: PaintInvalidationReason) {
        unsafe {
            MutableForPaintingSetShouldDoFullPaintInvalidationProvider(self.layout_object_, reason)
        }
    }

    // cpp: layoutng/internal/layout_object.h:2980-2981
    pub fn SetShouldDoFullPaintInvalidationWithoutLayoutChange(
        &mut self,
        reason: PaintInvalidationReason,
    ) {
        unsafe {
            MutableForPaintingSetShouldDoFullPaintInvalidationWithoutLayoutChangeProvider(
                self.layout_object_,
                reason,
            )
        }
    }

    // cpp: layoutng/internal/layout_object.h:3001-3001
    pub fn SetOnlyThisNeedsPaintPropertyUpdate(&mut self) {
        // Source: core/layout/layout_object.h:3132-3138. This mutator lives in
        // the same owner as LayoutObject's bitfield, so no external provider or
        // ancestor propagation is involved.
        let object = unsafe { &mut *self.layout_object_ };
        object.CheckIsNotDestroyed();
        object.bitfields_.needs_paint_property_update_ = true;
    }

    // cpp: layoutng/internal/layout_object.h:2990-2992
    pub fn SetBackgroundPaintLocation(&mut self, location: BackgroundPaintLocation) {
        unsafe { &mut *self.layout_object_ }.SetBackgroundPaintLocation(location);
    }

    // cpp: layoutng/internal/layout_object.h:2983-2985
    pub fn SetShouldDelayFullPaintInvalidation(&mut self) {
        unsafe { &mut *self.layout_object_ }.SetShouldDelayFullPaintInvalidation();
    }

    // cpp: layoutng/internal/layout_object.h:3003-3006
    pub fn AddSubtreePaintPropertyUpdateReason(
        &mut self,
        reason: SubtreePaintPropertyUpdateReason,
    ) {
        unsafe { &mut *self.layout_object_ }.AddSubtreePaintPropertyUpdateReason(reason);
    }

    // cpp: layoutng/internal/layout_object.h:2994-2997
    pub fn UpdatePreviousVisibilityVisible(&mut self) {
        let owner = unsafe { &mut *self.layout_object_ };
        let visible = owner.StyleRef().Visibility() == EVisibility::kVisible;
        owner.bitfields_.previous_visibility_visible_ = visible;
    }

    // cpp: layoutng/internal/layout_object.h:3008-3010
    pub fn UpdateInsideBlockingTouchEventHandler(&mut self, inside: bool) {
        unsafe { &mut *self.layout_object_ }.UpdateInsideBlockingTouchEventHandler(inside);
    }

    // cpp: layoutng/internal/layout_object.h:3012-3014
    pub fn UpdateInsideBlockingWheelEventHandler(&mut self, inside: bool) {
        unsafe { &mut *self.layout_object_ }.UpdateInsideBlockingWheelEventHandler(inside);
    }

    // cpp: layoutng/internal/layout_object.h:3016-3018
    pub fn UpdateIsActiveUnboundedElementOrDescendant(&mut self, inside: bool) {
        unsafe { &mut *self.layout_object_ }.UpdateIsActiveUnboundedElementOrDescendant(inside);
    }

    #[cfg(debug_assertions)]
    // cpp: layoutng/internal/layout_object.h:3021-3023
    pub fn ClearNeedsPaintPropertyUpdateForTesting(&mut self) {
        unsafe { &mut *self.layout_object_ }
            .bitfields_
            .needs_paint_property_update_ = false;
    }

    // cpp: layoutng/internal/layout_object.h:3026-3028
    pub fn SetShouldSkipNextLayoutShiftTracking(&mut self, skip: bool) {
        unsafe { &mut *self.layout_object_ }.SetShouldSkipNextLayoutShiftTracking(skip);
    }

    // cpp: layoutng/internal/layout_object.h:3030-3033
    pub fn SetShouldAssumePaintOffsetTranslationForLayoutShiftTracking(&mut self, assume: bool) {
        unsafe { &mut *self.layout_object_ }
            .SetShouldAssumePaintOffsetTranslationForLayoutShiftTracking(assume);
    }

    // cpp: layoutng/internal/layout_object.h:3035-3037
    pub fn SetShouldInheritSoftNavigationContext(&mut self, inherit: bool) {
        unsafe { &mut *self.layout_object_ }.SetShouldInheritSoftNavigationContext(inherit);
    }

    // cpp: layoutng/internal/layout_object.h:3039-3041
    pub fn SetShouldInheritContainerTimingRoot(&mut self, inherit: bool) {
        unsafe { &mut *self.layout_object_ }.SetShouldInheritContainerTimingRoot(inherit);
    }

    // cpp: layoutng/internal/layout_object.h:3043-3048
    pub fn FragmentCountChanged(&mut self) {
        unsafe { &mut *self.layout_object_ }
            .SetShouldDoFullPaintInvalidationWithReason(PaintInvalidationReason::kLayout);
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:72-72
    pub fn FirstFragment(&mut self) -> &mut FragmentData {
        let owner = unsafe { &*self.layout_object_ };
        unsafe { &mut *owner.fragment_.get() }
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:74-74
    pub fn EnsureId(&mut self) {
        let owner = unsafe { &*self.layout_object_ };
        unsafe { &mut *owner.fragment_.get() }.EnsureId();
    }

    // cpp: layoutng/internal/layout_object.h:3051-3051
    pub fn FragmentList(&mut self) -> &mut FragmentDataList {
        let owner = unsafe { &*self.layout_object_ };
        unsafe { &mut *owner.fragment_.get() }
    }
}

impl Drop for LayoutObject {
    // cpp: layoutng/internal/layout_object_fragment_data.cc:45-50
    fn drop(&mut self) {
        debug_assert!(self.bitfields_.being_destroyed_);
        #[cfg(debug_assertions)]
        debug_assert!(self.is_destroyed_);
    }
}

impl LayoutObject {
    // cpp: layoutng/internal/layout_object.h:3250-3253
    pub fn VisualRectRespectsVisibilityBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        true
    }

    pub fn VisualRectRespectsVisibility(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectVisualRectRespectsVisibility(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1828-1835,1868-1870,2272-2280
    pub fn CanContainAbsolutePositionObjects(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_contain_absolute_position_objects_
    }

    pub fn CanContainFixedPositionObjects(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_contain_fixed_position_objects_
    }

    pub fn CanContainOutOfFlowPositionedElement(&self, position: EPosition) -> bool {
        self.CheckIsNotDestroyed();
        debug_assert!(position == EPosition::kAbsolute || position == EPosition::kFixed);
        (position == EPosition::kAbsolute && self.CanContainAbsolutePositionObjects())
            || (position == EPosition::kFixed && self.CanContainFixedPositionObjects())
    }

    pub fn ClearNeedsCollectInlines(&mut self) {
        self.CheckIsNotDestroyed();
        self.SetNeedsCollectInlinesFlag(false);
    }

    // cpp: layoutng/internal/layout_object.h:542-550
    pub fn CanHaveChildrenBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        !self.VirtualChildren().is_null()
    }

    pub fn CanHaveChildren(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectCanHaveChildren(self) }
    }

    pub fn IsChildAllowedBase(&self, _child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        true
    }

    pub fn IsChildAllowed(&self, child: *mut LayoutObject, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsChildAllowed(self, child, style) }
    }

    // cpp: layoutng/internal/layout_object.h:2729-2745,2762-2766,2806-2811
    pub fn PaintInvalidationReasonForPrePaint(&self) -> PaintInvalidationReason {
        self.CheckIsNotDestroyed();
        PaintInvalidationReasonFromBits(self.bitfields_.paint_invalidation_reason_for_pre_paint_)
    }

    pub fn ShouldDoFullPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        if self.ShouldDelayFullPaintInvalidation() {
            debug_assert!(!self.bitfields_.subtree_should_do_full_paint_invalidation_);
            return false;
        }
        if IsFullPaintInvalidationReason(self.PaintInvalidationReasonForPrePaint()) {
            debug_assert!(self.ShouldCheckForPaintInvalidation());
            return true;
        }
        false
    }

    pub fn ShouldInvalidatePaintForHitTestOnly(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.PaintInvalidationReasonForPrePaint() == PaintInvalidationReason::kHitTest
    }

    pub fn SubtreeShouldDoFullPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        debug_assert!(
            !self.bitfields_.subtree_should_do_full_paint_invalidation_
                || self.ShouldDoFullPaintInvalidation()
        );
        self.bitfields_.subtree_should_do_full_paint_invalidation_
    }

    // cpp: layoutng/internal/layout_object.h:3097-3113
    pub fn AddSubtreePaintPropertyUpdateReason(
        &mut self,
        reason: SubtreePaintPropertyUpdateReason,
    ) {
        self.CheckIsNotDestroyed();
        let reason_bits = reason as u32;
        debug_assert!(reason_bits <= (1u32 << (4 - 1)));
        self.bitfields_.subtree_paint_property_update_reasons_ |= reason_bits as u8;
        self.SetNeedsPaintPropertyUpdate();
    }

    pub fn SubtreePaintPropertyUpdateReasons(&self) -> u32 {
        self.CheckIsNotDestroyed();
        self.bitfields_.subtree_paint_property_update_reasons_ as u32
    }

    pub fn DescendantNeedsPaintPropertyUpdate(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.descendant_needs_paint_property_update_
    }

    // cpp: layoutng/internal/layout_object.h:1166-1173,1178-1185,1194-1201,1214-1217
    pub fn IsSVGBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVG(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVG(self) }
    }

    pub fn IsSVGRootBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGRoot(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGRoot(self) }
    }

    pub fn IsSVGContainerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGContainer(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGContainer(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1190-1193
    pub fn IsSVGHiddenContainerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGHiddenContainer(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGHiddenContainer(self) }
    }

    pub fn IsSVGShapeBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGShape(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGShape(self) }
    }

    pub fn IsSVGImageBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGImage(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGImage(self) }
    }

    /// The image a LayoutSVGImage's LayoutImageResource holds: the
    /// SVGImageLoader's ImageResourceContent for the element's href
    /// (SVGURIReference::href, then xlink:href; svg_image_element.cc
    /// ImageSourceURL), which the Document's image catalog keys by that
    /// source string. `None` while the image has not loaded (HasImage false)
    /// or for any other object.
    pub fn SVGImageResource(&self) -> Option<&dom_node::ImageResourceMetadata> {
        if !self.IsSVGImage() {
            return None;
        }
        let node = self.GetNode()?;
        let href = node
            .FastGetAttribute("href")
            .or_else(|| node.FastGetAttribute("xlink:href"))
            .map(str::trim)
            .filter(|href| !href.is_empty())?;
        node.GetDocument().ImageResourceFor(href)
    }

    // cpp: layoutng/internal/layout_object.h:1247-1254
    pub fn IsBlendingAllowed(&self) -> bool {
        self.CheckIsNotDestroyed();
        !self.IsSVG()
            || self.IsSVGShape()
            || self.IsSVGImage()
            || self.IsSVGInline()
            || self.IsSVGRoot()
            || self.IsSVGForeignObject()
            || self.IsSVGText()
            || (self.IsSVGContainer() && !self.IsSVGHiddenContainer())
    }

    // cpp: layoutng/internal/layout_object.h:1239-1241,1255-1272,1329-1332,1334-1337
    pub fn SetNeedsTransformUpdateBase(&mut self) {
        self.CheckIsNotDestroyed();
    }

    pub fn SetNeedsBoundariesUpdateBase(&mut self) {
        self.CheckIsNotDestroyed();
    }

    pub fn SetNeedsTextMetricsUpdateBase(&mut self) {
        self.CheckIsNotDestroyed();
        std::process::abort();
    }

    pub fn SetNeedsTextMetricsUpdate(&mut self) {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectSetNeedsTextMetricsUpdate(self) }
    }

    pub fn HasNonIsolatedBlendingDescendantsBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        debug_assert!(self.IsSVG());
        false
    }

    pub fn HasNonIsolatedBlendingDescendants(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectHasNonIsolatedBlendingDescendants(self) }
    }

    pub fn DescendantIsolationRequirementsChangedBase(&mut self, _state: DescendantIsolationState) {
        self.CheckIsNotDestroyed();
    }

    // cpp: layoutng/internal/layout_object.h:1312-1315
    pub fn LocalToSVGParentTransformBase(&self) -> AffineTransform {
        self.CheckIsNotDestroyed();
        self.LocalSVGTransform()
    }

    pub fn LocalToSVGParentTransform(&self) -> AffineTransform {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectLocalToSVGParentTransform(self) }
    }

    pub fn IsInitialLetterBoxBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsInitialLetterBox(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsInitialLetterBox(self) }
    }

    // cpp: core/layout/layout_object.h ClearNode (`node_ = nullptr`).
    pub fn ClearNode(&mut self) {
        self.CheckIsNotDestroyed();
        self.node_ = None;
    }

    /// LayoutObject::NonPseudoNode (layout_object.h:1726-1752) over the real
    /// DOM node; see [`Self::GetNode`].
    pub fn NonPseudoDOMNode(&self) -> Option<dom_node::LiveNode<'_>> {
        self.CheckIsNotDestroyed();
        if self.IsPseudoElement() {
            None
        } else {
            self.GetNode()
        }
    }

    /// The `NonPseudoNode()` handle (Blink's `Node*` identity), readable
    /// without a lease; see [`Self::DOMNodeHandle`].
    pub fn NonPseudoDOMNodeHandle(&self) -> Option<dom_node::Node> {
        self.CheckIsNotDestroyed();
        if self.IsPseudoElement() {
            None
        } else {
            self.DOMNodeHandle()
        }
    }

    pub fn IsValidColumnSpannerInTreeBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsValidColumnSpannerInTree(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsValidColumnSpannerInTree(self) }
    }

    pub fn IsColumnSpanAll(&self) -> bool {
        self.CheckIsNotDestroyed();
        let style = self.Style();
        !style.is_null()
            && unsafe { &*style }.GetColumnSpan() == EColumnSpan::kAll
            && self.IsValidColumnSpannerInTree()
    }

    pub fn BehavesLikeBlockContainer(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsLayoutBlockFlow() && self.StyleRef().IsDisplayBlockContainer()
    }

    // cpp: layoutng/internal/layout_object.h:1454-1477
    pub fn IntrinsicLogicalWidthsDependsOnBlockConstraints(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .intrinsic_logical_widths_depends_on_block_constraints()
    }

    pub fn SetIntrinsicLogicalWidthsDependsOnBlockConstraints(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .set_intrinsic_logical_widths_depends_on_block_constraints(value);
    }

    pub fn IndefiniteIntrinsicLogicalWidthsDirty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .indefinite_intrinsic_logical_widths_dirty()
    }

    pub fn SetIndefiniteIntrinsicLogicalWidthsDirty(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .set_indefinite_intrinsic_logical_widths_dirty(value);
    }

    pub fn DefiniteIntrinsicLogicalWidthsDirty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .definite_intrinsic_logical_widths_dirty()
    }

    pub fn SetDefiniteIntrinsicLogicalWidthsDirty(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .set_definite_intrinsic_logical_widths_dirty(value);
    }

    // cpp: layoutng/internal/layout_object.h:591-626
    pub fn RespectsCSSOverflowBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn RespectsCSSOverflow(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectRespectsCSSOverflow(self) }
    }

    pub fn ShouldApplyOverflowClipMargin(&self) -> bool {
        self.CheckIsNotDestroyed();
        if self.IsScrollContainer() {
            return false;
        }
        let style = self.StyleRef();
        if !style.OverflowClipMarginHasAnEffect() {
            return false;
        }
        let is_overflow_clip = if self.IsLayoutReplaced() {
            style.OverflowX() != EOverflow::kVisible && style.OverflowY() != EOverflow::kVisible
        } else {
            style.OverflowX() == EOverflow::kClip && style.OverflowY() == EOverflow::kClip
        };
        (is_overflow_clip || self.ShouldApplyPaintContainment()) && self.RespectsCSSOverflow()
    }

    // cpp: layoutng/internal/layout_object.h:628-647
    pub fn IsEligibleForPaintOrLayoutContainmentBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsEligibleForPaintOrLayoutContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsEligibleForPaintOrLayoutContainment(self) }
    }

    pub fn IsEligibleForSizeContainmentBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsEligibleForSizeContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { LayoutObjectIsEligibleForSizeContainmentProvider(self) }
    }

    pub fn ShouldApplyPaintContainmentWithStyle(&self, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        style.ContainsPaint() && self.IsEligibleForPaintOrLayoutContainment()
    }

    pub fn ShouldApplyPaintContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.ShouldApplyPaintContainmentWithStyle(self.StyleRef())
    }

    // cpp: layoutng/internal/layout_object.h:649-691
    pub fn ShouldApplyLayoutContainmentWithStyle(&self, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        style.ContainsLayout() && self.IsEligibleForPaintOrLayoutContainment()
    }

    pub fn ShouldApplyLayoutContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.ShouldApplyLayoutContainmentWithStyle(self.StyleRef())
    }

    pub fn ShouldApplyInlineSizeContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().ContainsInlineSize() && self.IsEligibleForSizeContainment()
    }

    pub fn ShouldApplyBlockSizeContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().ContainsBlockSize() && self.IsEligibleForSizeContainment()
    }

    pub fn ShouldApplyAnySizeContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().ContainsAnySize() && self.IsEligibleForSizeContainment()
    }

    pub fn ShouldApplyStyleContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().ContainsStyle()
    }

    pub fn ShouldApplyContentContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.ShouldApplyStyleContainment()
            && self.ShouldApplyPaintContainment()
            && self.ShouldApplyLayoutContainment()
    }

    pub fn ShouldApplyStrictContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.ShouldApplyStyleContainment()
            && self.ShouldApplyPaintContainment()
            && self.ShouldApplyLayoutContainment()
            && self.ShouldApplySizeContainment()
    }

    pub fn ShouldApplyAnyContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.ShouldApplyPaintContainment()
            || self.ShouldApplyLayoutContainment()
            || self.ShouldApplyStyleContainment()
            || self.ShouldApplyBlockSizeContainment()
            || self.ShouldApplyInlineSizeContainment()
    }

    // cpp: layoutng/internal/layout_object.h:698-739
    pub fn IsStackingContext(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsStackingContextWithStyle(self.StyleRef())
    }

    pub fn IsStackingContextWithStyle(&self, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        style.IsStackingContextWithoutContainment()
            || ((style.ContainsLayout() || style.ContainsPaint())
                && self.IsEligibleForPaintOrLayoutContainment())
            || self.IsOverscrollAreaParent()
    }

    pub fn IsReplacedNormalFlowStackingContextBase(&self, _style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsReplacedNormalFlowStackingContext(&self, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsReplacedNormalFlowStackingContext(self, style) }
    }

    pub fn IsStacked(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsStackedWithStyle(self.StyleRef())
    }

    pub fn IsStackedWithStyle(&self, style: &ComputedStyle) -> bool {
        self.CheckIsNotDestroyed();
        if style.IsUnboundedElementActive() {
            debug_assert!(RuntimeEnabledFeatures::UnboundedElementEnabled());
            return true;
        }
        style.GetPosition() != EPosition::kStatic
            || (self.IsStackingContextWithStyle(style)
                && (!RuntimeEnabledFeatures::StackingContextIsNotStackedEnabled()
                    || !self.IsReplacedNormalFlowStackingContext(style)))
    }

    // The C++ const StitchedSize path updates this cached-geometry bit.
    // Cell preserves the same interior mutability without aliasing a &mut.
    // cpp: layoutng/internal/layout_object.h:3510-3518
    pub fn SetHasValidCachedGeometry(&self, valid: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_valid_cached_geometry_.set(valid);
    }

    pub fn HasValidCachedGeometry(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_valid_cached_geometry_.get()
    }
    // cpp: layoutng/internal/layout_object.h:424-427
    pub fn Depth(&self) -> u32 {
        self.CheckIsNotDestroyed();
        if u32::from(self.bitfields_.depth_) < kMaxLayoutObjectDepth {
            u32::from(self.bitfields_.depth_)
        } else {
            self.DepthSlow()
        }
    }

    // cpp: layoutng/internal/layout_object_tree.cc:146-160
    pub fn DepthSlow(&self) -> u32 {
        LayoutObjectDepthSlow(self)
    }

    // cpp: layoutng/internal/layout_object_tree.cc:162-180
    pub fn SetDepthIncludingDescendants(&mut self, depth: u32) {
        LayoutObjectSetDepthIncludingDescendants(self, depth)
    }

    // cpp: layoutng/internal/layout_object.h:3122-3129
    pub fn ScrollAnchorDisablingStyleChanged(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.scroll_anchor_disabling_style_changed_
    }

    // cpp: layoutng/internal/layout_object.h:3131-3138
    pub fn ShouldSkipLayoutCache(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_skip_layout_cache_
    }

    pub fn SetShouldSkipLayoutCache(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_skip_layout_cache_ = value;
    }

    pub fn SetScrollAnchorDisablingStyleChanged(&mut self, changed: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.scroll_anchor_disabling_style_changed_ = changed;
    }

    // cpp: layoutng/internal/layout_node_data.cc:33-48
    pub fn SetScrollAnchorDisablingStyleChangedOnAncestor(&mut self) {
        LayoutObjectSetScrollAnchorDisablingStyleChangedOnAncestor(self)
    }

    /// HTMLCanvasElement::layoutSubtree() (core/html/canvas/
    /// html_canvas_element.h: `FastHasAttribute(kLayoutsubtreeAttr)`) on the
    /// real node that owns this object's layout input: the object's own node,
    /// or for an anonymous object the nearest ancestor's.
    pub fn InputCanvasLayoutSubtree(&self) -> bool {
        self.CheckIsNotDestroyed();
        let mut object: *const LayoutObject = self;
        while let Some(current) = unsafe { object.as_ref() } {
            if let Some(node) = current
                .node_
                .and_then(crate::layout_engine::document_lease::LeasedNode)
            {
                return node.IsHTMLElement("canvas") && node.FastHasAttribute("layoutsubtree");
            }
            object = current.Parent();
        }
        false
    }

    // cpp: layoutng/internal/layout_node_data.cc:78-83
    // An anonymous object created before it joins the tree reads the frame's
    // facts through the object it was created for (Blink: the anonymous
    // object's `node_` is the Document).
    pub fn SetInputOwnerForAnonymous(&mut self, parent: &LayoutObject) {
        self.CheckIsNotDestroyed();
        assert!(self.IsAnonymous());
        self.anonymous_layout_owner_ =
            Member::from_ptr(parent as *const LayoutObject as *mut LayoutObject);
    }

    // LayoutImage::CreateAnonymous has no element to supply the class tag.
    pub(crate) fn SetIsAnonymousImage(&self) {
        debug_assert!(self.IsAnonymous() && self.IsLayoutReplaced());
        self.type_tags_.set(LayoutObjectTypeTags(LayoutObjectTypeTags::kImageElement));
    }

    pub(crate) fn SetIsQuote(&mut self) {
        debug_assert!(self.IsAnonymous() && self.IsLayoutInline());
        self.type_tags_.set(LayoutObjectTypeTags(LayoutObjectTypeTags::kQuote));
    }

    /// The frame facts installed on the tree root (see
    /// [`Self::DocumentLayoutFacts`]), reached through the creating object
    /// for an anonymous object that has not joined the tree yet.
    fn FrameLayoutFacts(&self) -> &DocumentLayoutFacts {
        self.DocumentLayoutFacts()
    }

    // cpp: layoutng/internal/layout_node_data.cc:85-89
    pub fn HasPreparedLayoutInput(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().prepared
    }

    // cpp: layoutng/internal/layout_node_data.cc:91-94
    pub fn HasFirstLineStylesForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().has_first_line_styles
    }

    // cpp: layoutng/internal/layout_node_data.cc:96-99
    pub fn InQuirksModeForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().compatibility_mode == CompatibilityMode::kQuirks
    }

    // cpp: layoutng/internal/layout_node_data.cc:101-104
    pub fn InLineHeightQuirksModeForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().compatibility_mode != CompatibilityMode::kStandards
    }

    // cpp: layoutng/internal/layout_node_data.cc:106-109
    pub fn MinimumFontPhysicalSizeForLayout(&self) -> Option<f32> {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().minimum_font_physical_size
    }

    pub(crate) fn RasterInducingScrollEnabled(&self) -> bool {
        self.FrameLayoutFacts().raster_inducing_scroll
    }
    pub(crate) fn TextTheme(&self) -> crate::internal::layout_theme::LayoutTheme {
        crate::internal::layout_theme::LayoutTheme(self.FrameLayoutFacts().text_theme)
    }

    // cpp: layoutng/internal/layout_node_data.cc:111-114
    pub fn DevicePixelRatioForLayout(&self) -> f64 {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().device_pixel_ratio
    }

    // cpp: layoutng/internal/layout_node_data.cc:116-119
    pub fn CanvasDrawElementEnabledForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().canvas_draw_element_enabled
    }

    // cpp: layoutng/internal/layout_node_data.cc:121-127
    pub fn ViewportGeometryForLayout(&self) -> &ViewportGeometry {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts()
            .viewport
            .as_ref()
            .expect("LayoutView scroll geometry requires viewport input")
    }

    // cpp: layoutng/internal/layout_node_data.cc:129-132
    /// Document::ViewportDefiningElement (core/dom/document.cc), resolved by
    /// PrepareTree on the real document and installed with the frame facts.
    pub fn ViewportDefiningElementForLayout(&self) -> Option<dom_node::Node> {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().viewport_defining_element
    }

    /// `GetNode() == GetDocument().ViewportDefiningElement()`: this object's
    /// real node is the document's viewport-defining element.
    pub fn IsViewportDefiningElementForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        let Some(viewport) = self.ViewportDefiningElementForLayout() else {
            return false;
        };
        self.DOMNodeHandle() == Some(viewport)
    }

    // cpp: layoutng/internal/layout_node_data.cc:134-137
    pub fn IsPrintingForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().printing
    }

    pub fn ShouldPrintBackgroundsForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().should_print_backgrounds
    }

    /// ViewPainter::ShouldApplyRootBackgroundBehavior(document)
    /// (core/paint/view_painter.cc:461-463), carried as the document-global
    /// ConstraintSpace fact; false for isolated SVG document images.
    pub fn ShouldApplyRootBackgroundBehaviorForLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FrameLayoutFacts().should_apply_root_background_behavior
    }

    // cpp: layoutng/internal/layout_node_data.cc:139-142
    pub fn ScrollbarThemeForLayout(&self) -> &ScrollbarThemeMetrics {
        self.CheckIsNotDestroyed();
        RequireScrollbarTheme(&self.FrameLayoutFacts().scrollbar_theme)
    }

    // cpp: layoutng/internal/layout_node_data.cc:144-147
    pub fn ControlThemeForLayout(&self) -> &ControlThemeMetrics {
        self.CheckIsNotDestroyed();
        &self.FrameLayoutFacts().control_theme
    }

    // cpp: core/layout/layout_object.h IsDocumentElement:
    // `GetDocument().documentElement() == node_`, read on the real node
    // under the Document lease.
    pub fn IsDocumentElement(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.node_
            .and_then(crate::layout_engine::document_lease::LeasedNode)
            .is_some_and(|node| node.IsDocumentElement())
    }

    // cpp: core/layout/layout_object.h IsBody:
    // `IsA<HTMLBodyElement>(GetNode())`, read on the real node under the
    // Document lease.
    pub fn IsBody(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.GetNode()
            .is_some_and(|node| node.IsHTMLBodyElement())
    }

    // cpp: layoutng/internal/layout_node_data.cc:166-175
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.style_);
        visitor.Trace(&self.anonymous_layout_owner_);
        if let Some(attachment) = self.attachment_.as_deref() {
            attachment.Trace(visitor);
        }
        visitor.Trace(&self.parent_);
        visitor.Trace(&self.previous_);
        visitor.Trace(&self.next_);
        visitor.Trace(unsafe { &*self.fragment_.get() });
        self.display_item_client_.Trace(visitor);
    }

    // cpp: layoutng/internal/layout_object.h:835-838
    pub fn IsBoxModelObjectBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsBoxModelObject(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsBoxModelObject(self) }
    }

    // cpp: layoutng/internal/layout_object.h:839-842
    pub fn IsBoxBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsBox(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsBox(self) }
    }

    // cpp: layoutng/internal/layout_object.h:875-878
    pub fn IsFlexibleBoxBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsFlexibleBox(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsFlexibleBox(self) }
    }

    // cpp: layoutng/internal/layout_object.h:907-910
    pub fn IsMathMLBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsMathML(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsMathML(self) }
    }

    // cpp: layoutng/internal/layout_object.h:935-947
    pub fn IsLayoutGridBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutGrid(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutGrid(self) }
    }

    pub fn IsLayoutGridLanesBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutGridLanes(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutGridLanes(self) }
    }

    pub fn IsLayoutGridOrGridLanes(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsLayoutGrid() || self.IsLayoutGridLanes()
    }

    // cpp: layoutng/internal/layout_object.h:843-846
    pub fn IsTextBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsText(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsText(self) }
    }

    // cpp: layoutng/internal/layout_object.h:899-902
    pub fn IsLayoutTableColBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutTableCol(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutTableCol(self) }
    }

    // cpp: layoutng/internal/layout_object.h:981-996
    pub fn IsTableCaptionBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsTableCaption(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTableCaption(self) }
    }

    pub fn IsTableCellBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsTableCell(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTableCell(self) }
    }

    pub fn IsTableRowBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsTableRow(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTableRow(self) }
    }

    pub fn IsTableSectionBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsTableSection(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTableSection(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1056-1060
    pub fn IsTablePart(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsTableCell()
            || self.IsLayoutTableCol()
            || self.IsTableCaption()
            || self.IsTableRow()
            || self.IsTableSection()
    }

    // cpp: layoutng/internal/layout_object.h:1210-1213
    pub fn IsSVGInlineTextBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGInlineText(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGInlineText(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1029-1032
    pub fn IsLayoutBlockFlowBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutBlockFlow(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutBlockFlow(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1025-1028
    pub fn IsLayoutBlockBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutBlock(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutBlock(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1323-1327
    pub fn IsAnonymousBlockFlow(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsAnonymous()
            && self.IsLayoutBlockFlow()
            && self.StyleRef().Display() == EDisplay::kBlock
    }

    // cpp: layoutng/internal/layout_object.h:959-962
    pub fn IsLayoutReplacedBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutReplaced(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutReplaced(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1009-1012,1037-1040
    pub fn IsVideoBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsVideo(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsVideo(self) }
    }

    pub fn IsLayoutEmbeddedContentBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutEmbeddedContent(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutEmbeddedContent(self) }
    }

    // cpp: layoutng/internal/layout_object.h:967-970
    pub fn IsLayoutViewBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutView(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutView(self) }
    }

    // cpp: layoutng/internal/layout_object.h:947-950
    pub fn IsLayoutIFrameBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutIFrame(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutIFrame(self) }
    }

    // cpp: layoutng/internal/layout_object.h:931-934
    pub fn IsCustomLayoutLoadedBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsCustomLayoutLoaded(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsCustomLayoutLoaded(self) }
    }

    // cpp: layoutng/internal/layout_object.h:863-866
    pub fn IsFieldsetBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsFieldset(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsFieldset(self) }
    }

    // cpp: layoutng/internal/layout_object.h:871-874
    pub fn IsFrameSetBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsFrameSet(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsFrameSet(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1374-1377
    pub fn IsAtomicInline(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsInline() && self.IsBox()
    }

    // cpp: layoutng/internal/layout_object.h:1352-1356
    pub fn IsFixedPositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsOutOfFlowPositioned() && self.StyleRef().GetPosition() == EPosition::kFixed
    }

    // cpp: layoutng/internal/layout_object.h:1033-1036
    pub fn IsLayoutInlineBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutInline(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutInline(self) }
    }

    // The default C++ virtual body returns nullptr. Actual tree traversal
    // dispatches to the concrete subclass's child-list owner.
    // cpp: layoutng/internal/layout_object.h:390-398
    pub fn VirtualChildrenBase(&self) -> *mut LayoutObjectChildList {
        self.CheckIsNotDestroyed();
        std::ptr::null_mut()
    }

    pub fn VirtualChildren(&self) -> *mut LayoutObjectChildList {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectVirtualChildren(self) }
    }

    // cpp: layoutng/internal/layout_object.h:377-388
    pub fn SlowFirstChild(&self) -> *mut LayoutObject {
        self.CheckIsNotDestroyed();
        let children = self.VirtualChildren();
        if children.is_null() {
            std::ptr::null_mut()
        } else {
            unsafe { &*children }.FirstChild()
        }
    }

    pub fn SlowLastChild(&self) -> *mut LayoutObject {
        self.CheckIsNotDestroyed();
        let children = self.VirtualChildren();
        if children.is_null() {
            std::ptr::null_mut()
        } else {
            unsafe { &*children }.LastChild()
        }
    }

    // cpp: layoutng/internal/layout_object.h:1073-1081
    pub fn MayContainAnchor(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.may_contain_anchor_
    }

    pub fn SetSelfMayContainAnchor(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.may_contain_anchor_ = true;
    }

    // cpp: layoutng/internal/layout_object.h:1110-1117
    #[inline]
    pub fn ChildrenInline(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.children_inline_
    }

    pub fn SetChildrenInline(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.children_inline_ = value;
    }

    // cpp: layoutng/internal/layout_object.h:1420-1442
    #[inline]
    pub fn NeedsSimplifiedLayoutOnly(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .needs_simplified_layout_only()
    }

    #[inline]
    pub fn SelfNeedsFullLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .self_needs_full_layout()
    }

    #[inline]
    pub fn ChildNeedsFullLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .child_needs_full_layout()
    }

    pub fn NeedsSimplifiedLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .needs_simplified_layout()
    }

    // cpp: layoutng/internal/layout_object.h:1478-1507
    pub fn NeedsScrollableOverflowRecalc(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.self_needs_scrollable_overflow_recalc_
            || self.bitfields_.child_needs_scrollable_overflow_recalc_
    }

    pub fn SelfNeedsScrollableOverflowRecalc(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.self_needs_scrollable_overflow_recalc_
    }

    pub fn ChildNeedsScrollableOverflowRecalc(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.child_needs_scrollable_overflow_recalc_
    }

    pub fn SetSelfNeedsScrollableOverflowRecalc(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.self_needs_scrollable_overflow_recalc_ = true;
    }

    pub fn SetChildNeedsScrollableOverflowRecalc(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.child_needs_scrollable_overflow_recalc_ = true;
    }

    pub fn ClearSelfNeedsScrollableOverflowRecalc(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.self_needs_scrollable_overflow_recalc_ = false;
    }

    pub fn ClearChildNeedsScrollableOverflowRecalc(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.child_needs_scrollable_overflow_recalc_ = false;
    }

    // cpp: layoutng/internal/layout_object.h:3911-3914
    pub fn SetSelfNeedsFullLayout(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .set_self_needs_full_layout(value);
    }

    // cpp: layoutng/internal/layout_tree_invalidation.cc:259-266
    pub fn SetChildNeedsFullLayout(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .set_child_needs_full_layout(value);
        if value {
            self.bitfields_.is_subgrid_min_max_sizes_cache_dirty_ = true;
            self.bitfields_.is_table_column_constraints_dirty_ = true;
        }
    }

    // cpp: layoutng/internal/layout_tree_invalidation.cc:254-257
    pub fn SetNeedsSimplifiedLayout(&mut self, value: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .layout_invalidation_
            .set_needs_simplified_layout(value);
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:262-269
    pub fn SetNeedsPaintPropertyUpdate(&mut self) {
        self.CheckIsNotDestroyed();
        if self.bitfields_.needs_paint_property_update_ {
            return;
        }
        self.bitfields_.needs_paint_property_update_ = true;
        let parent = self.Parent();
        if !parent.is_null() {
            unsafe { &mut *parent }.SetDescendantNeedsPaintPropertyUpdate();
        }
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:271-279
    pub fn SetDescendantNeedsPaintPropertyUpdate(&mut self) {
        LayoutObjectSetDescendantNeedsPaintPropertyUpdate(self)
    }

    // cpp: layoutng/internal/layout_object.h:2472-2477
    pub fn StylePtr(&self) -> *const ComputedStyle {
        self.CheckIsNotDestroyed();
        self.style_.Get()
    }

    // cpp: layoutng/internal/layout_object.h:3357-3361
    pub(crate) fn SetStyleInternal(&mut self, style: *const ComputedStyle) {
        self.CheckIsNotDestroyed();
        if style.is_null() {
            std::process::abort();
        }
        self.style_ = Member::from_ptr(style as *mut ComputedStyle);
    }

    /// SVGResources::ClearEffects / ClearPaints / ClearMarkers and
    /// PaintLayer's resource-info teardown (svg_resources.cc:133-205,
    /// paint_layer.cc:225-243), plus LayoutSVGResourceContainer::
    /// WillBeDestroyed for a resource (layout_svg_resource_container.cc:
    /// 189-194), through the installed SVG resource hooks: the element
    /// leaves the `(TreeScope, id)` resources its style names.
    fn SVGResourceClientWillBeDestroyed(&self) {
        if self.IsText() || self.IsAnonymous() || self.StylePtr().is_null() {
            return;
        }
        if let Some(hooks) = self.SvgLayout() {
            hooks.ClientWillBeDestroyed(self);
        }
    }

    // cpp: layoutng/internal/layout_object.h:3366-3371
    pub fn ResetStyle(&mut self) {
        self.CheckIsNotDestroyed();
        self.SVGResourceClientWillBeDestroyed();
        self.UpdateMaskImageObservers(self.StylePtr(), std::ptr::null());
        self.style_ = Member::default();
    }

    pub fn ImageResourceObserver(&self) -> &ImageResourceObserver {
        &self.image_resource_observer_
    }

    // cpp: layoutng/internal/layout_object.h:3073-3080
    pub fn GetMutableForPainting(&self) -> MutableForPainting {
        self.CheckIsNotDestroyed();
        MutableForPainting::new(self)
    }

    // This is the abstract base constructor used by concrete layout classes:
    // Blink's `LayoutObject::LayoutObject(Node* node)` (layout_object.cc:
    // `node_(node)`, `bitfields_(node)` marking a null node anonymous).
    // `node` is the real DOM node the LayoutTreeBuilder creates the object
    // for; None constructs an anonymous object.
    // cpp: layoutng/internal/layout_object_fragment_data.cc:35-43
    pub(crate) fn new_base(node: Option<dom_node::Node>) -> Self {
        let mut bitfields = LayoutObjectBitfields::default();
        bitfields.is_anonymous_ = node.is_none();
        Self {
            display_item_client_: DisplayItemClient::default(),
            image_resource_observer_: ImageResourceObserver::new_for_derived(
                &LAYOUT_OBJECT_IMAGE_OBSERVER_VTABLE,
            ),
            runtime_class_: Cell::new(LayoutObjectClass::Base),
            factory_set_: LayoutObjectFactoryScope::Objects(),
            bitfields_: bitfields,
            style_: Member::default(),
            node_: node,
            // Set by the builder right after the factory creates the object
            // (SetSourceKind).
            source_kind_: None,
            // Set by the builder with the kind (SetIsStyleGenerated).
            is_style_generated_: false,
            // Set when the object binds to its element (BindDOMNode).
            type_tags_: Cell::new(LayoutObjectTypeTags::default()),
            anonymous_layout_owner_: Member::default(),
            attachment_: None,
            parent_: Member::default(),
            previous_: Member::default(),
            next_: Member::default(),
            fragment_: UnsafeCell::new(FragmentDataList::default()),
            logical_tree_order_: Cell::new(0),
            #[cfg(debug_assertions)]
            is_destroyed_: false,
        }
    }

    pub fn SetRuntimeClass(&self, class: LayoutObjectClass) {
        self.runtime_class_.set(class);
    }

    #[inline]
    pub fn RuntimeClass(&self) -> LayoutObjectClass {
        self.runtime_class_.get()
    }

    /// Post-layout queries follow the document that owns the object, even
    /// when another document has run a nested pass on this thread.
    pub(crate) fn LayoutAlgorithms(&self) -> Option<&super::layout_algorithm_set::LayoutAlgorithmSet> {
        let view = unsafe { self.View().as_ref() }?;
        Some(&view.registry.as_deref()?.algorithms)
    }

    pub fn ListLayout(&self) -> &dyn super::layout_object_factory_set::IListLayoutEngine {
        self.ObjectEngines().List()
    }

    pub fn UpdateListMarkerText(&mut self) {
        let factories = unsafe { self.FactorySet().as_ref() }.expect("list item factory");
        factories.List().UpdateMarkerText(self);
    }

    /// The owning tree keeps this immutable set alive through object destruction.
    /// The current thread may be servicing a different document.
    pub(crate) fn ObjectEngines(&self) -> &LayoutObjectFactorySet {
        unsafe { self.factory_set_.as_ref() }
            .expect("a package object must retain its construction registry")
    }

    pub fn FactorySet(&self) -> *const LayoutObjectFactorySet {
        self.factory_set_
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:52-55
    pub fn EnsureIdForTesting(&mut self) {
        self.CheckIsNotDestroyed();
        self.fragment_.get_mut().EnsureId();
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:57-60
    /// The opaque counterpart of PaintTimingRecord's WeakMember<LayoutObject>.
    /// Reuse FragmentData's native monotonic id so allocator address reuse
    /// cannot make a reattached object look like the recorded object.
    pub fn PaintTimingIdentity(&self) -> UniqueObjectId {
        self.CheckIsNotDestroyed();
        let fragment = unsafe { &mut *self.fragment_.get() };
        fragment.EnsureId();
        fragment.UniqueId()
    }

    pub fn UniqueId(&self) -> UniqueObjectId {
        self.CheckIsNotDestroyed();
        unsafe { &*self.fragment_.get() }.UniqueId()
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:62-65
    pub fn FirstFragment(&self) -> &FragmentData {
        self.CheckIsNotDestroyed();
        unsafe { &*self.fragment_.get() }
    }

    // cpp: layoutng/internal/layout_object.h:2868-2871
    pub fn FragmentList(&self) -> &FragmentDataList {
        self.CheckIsNotDestroyed();
        unsafe { &*self.fragment_.get() }
    }

    /// Rust-only: the FragmentData list carrying this object's fragment Paint
    /// sidecars. Readable after Destroy too: a retained LayoutResult's
    /// fragments still reach the object through their Member edges, so its
    /// managed memory (and this list) lives until no such result remains.
    pub(crate) fn PaintSidecarFragments(&self) -> &FragmentDataList {
        unsafe { &*self.fragment_.get() }
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:67-70
    pub fn IsFragmented(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.FragmentList().size() > 1
    }

    // cpp: layoutng/internal/layout_object_fragment_data.cc:89-102
    pub fn Destroy(&mut self) {
        self.CheckIsNotDestroyed();
        // Element::DetachLayoutTree's identity notification: only an
        // element's own (non-generated) LayoutObject carries a sink.
        let detached = self.attachment_.as_deref().and_then(|attachment| {
            attachment
                .detach_sink
                .clone()
                .zip(self.node_.map(dom_node::Node::Id))
        });
        debug_assert!(
            ALLOW_DESTROYING_IN_FINALIZER.load(Ordering::Relaxed) != 0
                || !IsLayoutHeapSweepingOnOwningThread()
        );
        // cpp: core/layout/layout_object.cc:4249-4252
        self.UpdateMaskImageObservers(self.StylePtr(), std::ptr::null());
        self.SVGResourceClientWillBeDestroyed();
        self.bitfields_.being_destroyed_ = true;
        unsafe { DispatchLayoutObjectWillBeDestroyed(self) };
        // Element::DetachLayoutTree's subclass tail follows the native base
        // destruction, including child teardown. Emit only its identity; the
        // assembly consumes these facts after releasing Layout/DOM borrows.
        if let Some((sink, id)) = detached {
            sink.borrow_mut().push(id);
        }
        // Node::DetachLayoutTree: `layout_object->Destroy();
        // SetLayoutObject(nullptr)` (core/dom/node.cc).
        self.UnbindDOMNodeLayoutObject();
        #[cfg(debug_assertions)]
        {
            debug_assert!(!self.bitfields_.has_ax_object_);
            self.is_destroyed_ = true;
        }
    }

    // cpp: layoutng/internal/layout_object.h:312-317
    #[inline]
    pub fn CheckIsNotDestroyed(&self) {
        #[cfg(debug_assertions)]
        debug_assert!(!self.is_destroyed_);
    }

    // cpp: layoutng/internal/layout_object.h:1083-1094
    pub fn SetHasBrokenSpine(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_broken_spine_ = true;
    }

    pub fn ClearHasBrokenSpine(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_broken_spine_ = false;
    }

    pub fn HasBrokenSpine(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_broken_spine_
    }

    // cpp: layoutng/internal/layout_object.h:3172-3175
    // Tree reconciliation holds Persistent handles until pruning. A parent
    // teardown may already have destroyed a retained child; inspect only the
    // lifetime bit, without invoking a live-object accessor on that child.
    pub(crate) fn WasDestroyedForTreeUpdate(&self) -> bool {
        self.bitfields_.being_destroyed_
    }

    pub fn BeingDestroyed(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.being_destroyed_
    }

    // cpp: layoutng/internal/layout_object.h:659-662
    pub fn ShouldApplySizeContainment(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().ContainsSize() && self.IsEligibleForSizeContainment()
    }

    // cpp: layoutng/internal/layout_object.h:1931-1950
    pub fn ToPositionedState(&self, position: EPosition) -> PositionedState {
        self.CheckIsNotDestroyed();
        debug_assert!(
            (position != EPosition::kAbsolute && position != EPosition::kFixed) || self.IsBox()
        );
        match position {
            EPosition::kStatic => PositionedState::kIsStaticallyPositioned,
            EPosition::kRelative => PositionedState::kIsRelativelyPositioned,
            EPosition::kAbsolute | EPosition::kFixed => PositionedState::kIsOutOfFlowPositioned,
            EPosition::kSticky => PositionedState::kIsStickyPositioned,
            _ => unreachable!("unsupported positioned state"),
        }
    }

    // cpp: layoutng/internal/layout_object.h:1952-1955
    pub fn ToPositionedStateCurrentStyle(&self) -> PositionedState {
        self.CheckIsNotDestroyed();
        self.ToPositionedState(self.StyleRef().GetPosition())
    }

    /// The resident document-order position written by the layout boundary
    /// object index (see `logical_tree_order_`): 1-based preorder among
    /// LayoutObjects with a Node, 0 for an object without one.
    pub fn LogicalTreeOrder(&self) -> u64 {
        self.logical_tree_order_.get()
    }

    pub(crate) fn SetLogicalTreeOrder(&self, order: u64) {
        self.logical_tree_order_.set(order);
    }

    // cpp: layoutng/internal/layout_object.h:358-375
    pub fn Parent(&self) -> *mut LayoutObject {
        self.CheckIsNotDestroyed();
        self.parent_.Get()
    }

    pub fn PreviousSibling(&self) -> *mut LayoutObject {
        self.CheckIsNotDestroyed();
        self.previous_.Get()
    }

    pub fn NextSibling(&self) -> *mut LayoutObject {
        self.CheckIsNotDestroyed();
        self.next_.Get()
    }

    // cpp: layoutng/internal/layout_object.h:1105-1108
    pub fn EverHadLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.ever_had_layout_
    }

    // cpp: layoutng/internal/layout_object.h:1319-1322,1329-1332
    pub fn IsAnonymous(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_anonymous_
    }

    pub fn IsFloating(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_floating_
    }

    // cpp: layoutng/internal/layout_object.h:1340-1374
    pub fn IsOutOfFlowPositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.positioned_state_ == PositionedState::kIsOutOfFlowPositioned
    }

    pub fn IsRelPositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.positioned_state_ == PositionedState::kIsRelativelyPositioned
    }

    pub fn IsStickyPositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.positioned_state_ == PositionedState::kIsStickyPositioned
    }

    pub fn IsPositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.positioned_state_ != PositionedState::kIsStaticallyPositioned
    }

    #[inline]
    pub fn IsInline(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_inline_
    }

    pub fn IsInLayoutNGInlineFormattingContext(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_in_layout_ng_inline_formatting_context_
    }

    // cpp: layoutng/internal/layout_object.h:1515-1518
    pub fn HasNonVisibleOverflow(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_non_visible_overflow_
    }

    // cpp: layoutng/internal/layout_object.h:1511-1514
    pub fn HasCSSClip(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsOutOfFlowPositioned() && !self.StyleRef().HasAutoClip()
    }

    // cpp: layoutng/internal/layout_object.h:1624-1627
    pub fn IsEffectiveRootScroller(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_effective_root_scroller_
    }

    // cpp: layoutng/internal/layout_object.h:2041-2058
    pub fn SetOverflowClipAxes(&mut self, axes: OverflowClipAxes) {
        self.CheckIsNotDestroyed();
        self.bitfields_.overflow_clip_axes_ = axes as u8;
    }

    pub fn GetOverflowClipAxes(&self) -> OverflowClipAxes {
        self.CheckIsNotDestroyed();
        self.bitfields_.overflow_clip_axes_ as OverflowClipAxes
    }

    pub fn ShouldClipOverflowAlongEitherAxis(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.GetOverflowClipAxes() != kNoOverflowClip
    }

    pub fn ShouldClipOverflowAlongBothAxis(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.GetOverflowClipAxes() == kOverflowClipBothAxis
    }

    /// Blink `LayoutObject::GetNode()` (layout_object.h:1677-1680) over the
    /// real DOM node: `IsAnonymous() ? nullptr : node_`, read in place
    /// through the Document leased to the current Layout door (Apply, the
    /// TreeUpdate transaction, Update). None for anonymous objects, outside
    /// a lease, or when the node is gone. The LiveNode must not outlive the
    /// door call (crate::layout_engine::document_lease).
    pub fn GetNode(&self) -> Option<dom_node::LiveNode<'_>> {
        self.CheckIsNotDestroyed();
        if self.IsAnonymous() {
            return None;
        }
        crate::layout_engine::document_lease::LeasedNode(self.node_?)
    }

    /// The `node_` handle itself (Blink's `Node*` identity), readable
    /// without a lease. None for anonymous objects.
    pub fn DOMNodeHandle(&self) -> Option<dom_node::Node> {
        self.CheckIsNotDestroyed();
        if self.IsAnonymous() {
            None
        } else {
            self.node_
        }
    }

    /// LayoutTreeBuilder::CreateLayoutObject's binding
    /// (core/dom/layout_tree_builder.cc: `node_->SetLayoutObject(new_layout_object)`
    /// with the object constructed over `node_`): point Node::layout_object_
    /// at this object. The constructor (`new_base`) set `node_` to the node
    /// the attachment created the object for; generated children the DOM
    /// keeps no node for carry none. Runs under the TreeUpdate lease.
    pub(crate) fn BindDOMNode(&mut self) {
        if self.IsAnonymous() {
            return;
        }
        if let Some(node) = self
            .node_
            .and_then(crate::layout_engine::document_lease::LeasedNode)
        {
            node.LayoutObjectSlot()
                .Set(self as *mut Self as *mut ());
            self.type_tags_.set(LayoutObjectTypeTags::FromNode(node));
        }
    }

    /// The LayoutTreeBuilder creates every attached object for a source
    /// node, including generated content (a PseudoElement's box and its
    /// ContentData children) the DOM arena keeps no node for. Blink gives
    /// those objects their PseudoElement as `node_`, so they are not
    /// anonymous (layout_object.cc `bitfields_(node)`); mark them the same.
    pub(crate) fn SetIsAttachedForTreeUpdate(&mut self) {
        self.bitfields_.is_anonymous_ = false;
    }

    /// The builder's attachment inputs, created on first use.
    pub(crate) fn AttachmentMut(&mut self) -> &mut LayoutObjectAttachment {
        self.attachment_.get_or_insert_with(Default::default)
    }

    pub(crate) fn Attachment(&self) -> Option<&LayoutObjectAttachment> {
        self.attachment_.as_deref()
    }

    /// The document resource bindings (image resource, SVG filter, clip,
    /// mask, paint-server and marker resources) the LayoutTreeBuilder bound
    /// with this object's ComputedStyle: Blink keeps these as client edges
    /// outside ComputedStyle (SVGResources, LayoutImageResource). None for
    /// anonymous objects without their own generated image.
    pub fn AttachedStyleResources(&self) -> Option<&super::layout_input::StyleResourceData> {
        self.CheckIsNotDestroyed();
        self.attachment_
            .as_deref()
            .map(|attachment| attachment.style_resources.as_ref())
    }

    /// The ::first-line ComputedStyle the LayoutTreeBuilder attached with
    /// this element (Blink caches it on the element's style,
    /// ComputedStyle::GetCachedPseudoElementStyle(kPseudoIdFirstLine)).
    /// Null when the element has none.
    pub fn AttachedFirstLineStyle(&self) -> *const ComputedStyle {
        self.attachment_
            .as_deref()
            .map_or(std::ptr::null(), |attachment| attachment.first_line_style.Get())
    }

    /// The resource bindings of [`Self::AttachedFirstLineStyle`].
    pub fn AttachedFirstLineStyleResources(
        &self,
    ) -> Option<&std::sync::Arc<super::layout_input::StyleResourceData>> {
        self.attachment_
            .as_deref()
            .and_then(|attachment| attachment.first_line_style_resources.as_ref())
    }

    /// The id the LayoutTreeBuilder attached this object under: its DOM
    /// node's id, or the generated-content id of a pseudo part the DOM arena
    /// keeps no node for. None for anonymous objects.
    pub fn SourceId(&self) -> Option<u64> {
        self.attachment_
            .as_deref()
            .map(|attachment| attachment.source_id)
    }

    /// The LayoutTreeBuilder's diagnostic name for this attachment.
    pub fn AttachedDebugName(&self) -> Option<&str> {
        self.attachment_
            .as_deref()
            .and_then(|attachment| attachment.debug_name.as_deref())
    }

    /// The generated PseudoElement owner a generated content object hit
    /// tests as (LayoutObject::NodeForHitTest, layout_object.cc:4547-4590).
    pub fn HitTestNodeOwner(&self) -> Option<u64> {
        self.attachment_
            .as_deref()
            .and_then(|attachment| attachment.hit_test_node_owner)
    }

    /// Document / LocalFrameView / Settings facts of the frame this object
    /// lays out in, installed on the tree root before each layout
    /// (layout_invalidation_prepare_tree). Every object reaches them through
    /// its root, as Blink reaches them through GetDocument() / GetFrameView().
    pub fn DocumentLayoutFacts(&self) -> &DocumentLayoutFacts {
        let mut object: *const LayoutObject = self;
        loop {
            let current = unsafe { &*object };
            let parent = current.Parent();
            if parent.is_null() {
                if let Some(facts) = current
                    .attachment_
                    .as_deref()
                    .and_then(|attachment| attachment.document_facts.as_deref())
                {
                    return facts;
                }
                // An anonymous object created before it joins the tree reads
                // the frame's facts through the object it was created for.
                if let Some(owner) = unsafe { current.anonymous_layout_owner_.Get().as_ref() } {
                    if !std::ptr::eq(owner, current) {
                        return owner.DocumentLayoutFacts();
                    }
                }
                return DocumentLayoutFacts::Initial();
            }
            object = parent;
        }
    }

    /// LayoutTreeBuilder's explicit form of [`Self::BindDOMNode`]: bind
    /// `node_` to `node` (the handle the DOM builder is attaching) and point
    /// its Node::layout_object_ here when the lease reaches it.
    pub(crate) fn SetDOMNode(&mut self, node: dom_node::Node) {
        self.node_ = Some(node);
        if self.IsAnonymous() {
            return;
        }
        if let Some(node) = crate::layout_engine::document_lease::LeasedNode(node) {
            node.LayoutObjectSlot()
                .Set(self as *mut Self as *mut ());
            self.type_tags_.set(LayoutObjectTypeTags::FromNode(node));
        }
    }

    /// The element-type identities fixed when the object was bound to its
    /// element ([`LayoutObjectTypeTags`]); the virtual IsOfType dispatch
    /// reads them instead of the DOM.
    pub fn TypeTags(&self) -> LayoutObjectTypeTags {
        self.CheckIsNotDestroyed();
        self.type_tags_.get()
    }

    /// The LayoutTreeBuilder's classification of this object's node, fixed
    /// at creation (the factory's subclass choice). None for an anonymous
    /// object, as `GetNode()` is null for it.
    pub fn SourceKind(&self) -> Option<NodeKind> {
        self.CheckIsNotDestroyed();
        if self.IsAnonymous() {
            None
        } else {
            self.source_kind_
        }
    }

    /// Record the LayoutTreeBuilder's classification when it creates the
    /// object (`LayoutObjectCreation::kind`, the factory's subclass choice).
    pub(crate) fn SetSourceKind(&mut self, kind: NodeKind) {
        self.source_kind_ = Some(kind);
    }

    /// Record `LayoutObjectCreation::style_generated` when the builder
    /// creates the object; read by [`Self::IsStyleGenerated`].
    pub(crate) fn SetIsStyleGenerated(&mut self, style_generated: bool) {
        self.is_style_generated_ = style_generated;
    }

    /// The creation-time style-generated fact.
    pub(crate) fn IsStyleGeneratedAtCreation(&self) -> bool {
        self.is_style_generated_
    }

    /// Node::DetachLayoutTree (core/dom/node.cc:1981-1984) clears the slot
    /// after Destroy. A tree dropped outside a document lease cannot reach
    /// that slot. Clear the reverse binding so LayoutObjectFromNode rejects
    /// the old address even while the destroyed object awaits collection.
    fn UnbindDOMNodeLayoutObject(&mut self) {
        let Some(node) = self
            .node_
            .and_then(crate::layout_engine::document_lease::LeasedNode)
        else {
            self.ClearNode();
            return;
        };
        let slot = node.LayoutObjectSlot();
        if slot.Get() == self as *const Self as *mut () {
            slot.Set(std::ptr::null_mut());
        }
    }

    // cpp: layoutng/internal/layout_object.h:2480-2484
    #[inline]
    pub fn StyleRef(&self) -> &ComputedStyle {
        self.CheckIsNotDestroyed();
        let style = self.style_.Get();
        debug_assert!(!style.is_null());
        unsafe { &*style }
    }

    // cpp: layoutng/internal/layout_object.h:2577-2580
    pub fn HasReflection(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_reflection_
    }

    // cpp: layoutng/internal/layout_object.h:3092-3095
    pub fn NeedsPaintPropertyUpdate(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.needs_paint_property_update_
    }

    // cpp: layoutng/internal/layout_object.h:1605-1612
    pub fn HasFilterInducingProperty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().HasNonInitialFilter() || self.HasReflection()
    }
}

// cpp: layoutng/internal/layout_object.h:1755-1796
pub struct AncestorSkipInfo {
    ancestor_: *const LayoutObject,
    check_for_filters_: bool,
    ancestor_skipped_: bool,
    filter_skipped_: bool,
}

impl AncestorSkipInfo {
    // cpp: layoutng/internal/layout_object.h:1759-1761
    pub fn new(ancestor: *const LayoutObject) -> Self {
        Self::new_with_filters(ancestor, false)
    }

    pub fn new_with_filters(ancestor: *const LayoutObject, check_for_filters: bool) -> Self {
        Self {
            ancestor_: ancestor,
            check_for_filters_: check_for_filters,
            ancestor_skipped_: false,
            filter_skipped_: false,
        }
    }

    // cpp: layoutng/internal/layout_object.h:1764-1768
    pub fn Update(&mut self, object: &LayoutObject) {
        if std::ptr::eq(object, self.ancestor_) {
            self.ancestor_skipped_ = true;
        }
        if self.check_for_filters_ && object.HasFilterInducingProperty() {
            self.filter_skipped_ = true;
        }
    }

    // cpp: layoutng/internal/layout_object.h:1771-1775
    #[cfg(debug_assertions)]
    pub fn AssertClean(&self) {
        debug_assert!(!self.ancestor_skipped_);
        debug_assert!(!self.filter_skipped_);
    }

    // cpp: layoutng/internal/layout_object.h:1778-1782
    pub fn AncestorSkipped(&self) -> bool {
        self.ancestor_skipped_
    }

    pub fn FilterSkipped(&self) -> bool {
        debug_assert!(self.check_for_filters_);
        self.filter_skipped_
    }
}

// cpp: layoutng/internal/layout_object.h:3945-3948
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutObjectSide {
    kRemainingTextIfOnBoundary,
    kFirstLetterIfOnBoundary,
}

// The source stores SelectionState in a three-bit field. Keep conversion
// defined even if an invalid bit pattern is observed, rather than constructing
// an invalid Rust enum value.
// cpp: layoutng/internal/layout_object.h:2585-2602
fn SelectionStateFromBits(bits: u8) -> SelectionState {
    match bits {
        0 => SelectionState::kNone,
        1 => SelectionState::kStart,
        2 => SelectionState::kInside,
        3 => SelectionState::kEnd,
        4 => SelectionState::kStartAndEnd,
        5 => SelectionState::kContain,
        _ => std::process::abort(),
    }
}

// The C++ five-bit field can represent more values than the source enum.
// Match every declared value without constructing an invalid Rust enum.
// cpp: layoutng/internal/layout_object.h:2729-2732
fn PaintInvalidationReasonFromBits(bits: u8) -> PaintInvalidationReason {
    match bits {
        0 => PaintInvalidationReason::kNone,
        1 => PaintInvalidationReason::kIncremental,
        2 => PaintInvalidationReason::kHitTest,
        3 => PaintInvalidationReason::kStyle,
        4 => PaintInvalidationReason::kOutline,
        5 => PaintInvalidationReason::kImage,
        6 => PaintInvalidationReason::kBackplate,
        7 => PaintInvalidationReason::kBackground,
        8 => PaintInvalidationReason::kSelection,
        9 => PaintInvalidationReason::kCaret,
        10 => PaintInvalidationReason::kLayout,
        11 => PaintInvalidationReason::kAppeared,
        12 => PaintInvalidationReason::kDisappeared,
        13 => PaintInvalidationReason::kScrollControl,
        14 => PaintInvalidationReason::kSubtree,
        15 => PaintInvalidationReason::kSVGResource,
        16 => PaintInvalidationReason::kDocumentMarker,
        17 => PaintInvalidationReason::kJustCreated,
        18 => PaintInvalidationReason::kReordered,
        19 => PaintInvalidationReason::kChunkAppeared,
        20 => PaintInvalidationReason::kChunkDisappeared,
        21 => PaintInvalidationReason::kChunkUncacheable,
        22 => PaintInvalidationReason::kChunkReordered,
        23 => PaintInvalidationReason::kPaintProperty,
        24 => PaintInvalidationReason::kFullLayer,
        25 => PaintInvalidationReason::kUncacheable,
        _ => std::process::abort(),
    }
}

impl LayoutObject {
    // cpp: layoutng/internal/layout_object.h:879-898,2585-2602,2630-2660
    pub fn IsLayoutListItemBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutListItem(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutListItem(self) }
    }

    pub fn IsInlineListItemBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsInlineListItem(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsInlineListItem(self) }
    }

    pub fn IsLayoutInsideListMarkerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutInsideListMarker(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutInsideListMarker(self) }
    }

    pub fn IsLayoutOutsideListMarkerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutOutsideListMarker(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutOutsideListMarker(self) }
    }

    pub fn GetSelectionState(&self) -> SelectionState {
        self.CheckIsNotDestroyed();
        SelectionStateFromBits(self.bitfields_.selection_state_)
    }

    pub fn SetSelectionState(&mut self, state: SelectionState) {
        self.CheckIsNotDestroyed();
        self.bitfields_.selection_state_ = state as u8;
    }

    pub fn GetSelectionStateForPaint(&self) -> SelectionState {
        self.CheckIsNotDestroyed();
        SelectionStateFromBits(self.bitfields_.selection_state_for_paint_)
    }

    pub fn SetSelectionStateForPaint(&mut self, state: SelectionState) {
        self.CheckIsNotDestroyed();
        self.bitfields_.selection_state_for_paint_ = state as u8;
    }

    pub fn IsListItem(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsLayoutListItem() || self.IsInlineListItem()
    }

    pub fn IsListMarker(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsLayoutInsideListMarker() || self.IsLayoutOutsideListMarker()
    }

    pub fn Remove(&mut self) {
        self.CheckIsNotDestroyed();
        let parent = self.Parent();
        if !parent.is_null() {
            unsafe { &mut *parent }.RemoveChild(self);
        }
    }

    pub fn VisibleToHitTesting(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().VisibleToHitTesting()
    }

    pub fn AffectsWhitespaceSiblings(&self) -> bool {
        self.CheckIsNotDestroyed();
        !self.IsFloatingOrOutOfFlowPositioned() && !self.IsLayoutOutsideListMarker()
    }

    // cpp: layoutng/internal/layout_object.h:750-771,1140-1152,3320-3327
    pub(crate) fn SetPreviousSibling(&mut self, previous: *mut LayoutObject) {
        self.CheckIsNotDestroyed();
        self.previous_ = Member::from_ptr(previous);
    }

    pub(crate) fn SetNextSibling(&mut self, next: *mut LayoutObject) {
        self.CheckIsNotDestroyed();
        self.next_ = Member::from_ptr(next);
    }

    pub(crate) fn SetParent(&mut self, parent: *mut LayoutObject) {
        self.CheckIsNotDestroyed();
        self.parent_ = Member::from_ptr(parent);
        let inside_multicol = !parent.is_null()
            && (unsafe { &*parent }.IsInsideMulticol()
                || unsafe { &*parent }.IsMulticolContainer());
        if inside_multicol != self.IsInsideMulticol() {
            self.SetIsInsideMulticolIncludingDescendants(inside_multicol);
        }
        if !parent.is_null() {
            self.SetDepthIncludingDescendants(unsafe { &*parent }.Depth() + 1);
        }
    }

    // cpp: layoutng/internal/layout_object.h:479-486,776-783
    #[cfg(debug_assertions)]
    pub fn SetHasAXObject(&mut self, has_object: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_ax_object_ = has_object;
    }

    #[cfg(debug_assertions)]
    pub fn HasAXObject(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_ax_object_
    }

    #[cfg(debug_assertions)]
    pub fn IsSetNeedsLayoutForbidden(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.set_needs_layout_forbidden_
    }

    #[cfg(debug_assertions)]
    pub fn SetNeedsLayoutIsForbidden(&mut self, forbidden: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.set_needs_layout_forbidden_ = forbidden;
    }

    // cpp: layoutng/internal/layout_object.h:1957-1984,2033-2099
    pub fn SetPositionState(&mut self, position: PositionedState) {
        self.CheckIsNotDestroyed();
        self.bitfields_.positioned_state_ = position;
    }

    pub fn ClearPositionedState(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.positioned_state_ = PositionedState::kIsStaticallyPositioned;
    }

    pub fn SetFloating(&mut self, floating: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_floating_ = floating;
    }

    pub fn SetInline(&mut self, inline: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_inline_ = inline;
    }

    pub fn CanTraversePhysicalFragments(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_traverse_physical_fragments_
    }

    pub fn SetIsHorizontalWritingMode(&mut self, horizontal: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_horizontal_writing_mode_ = horizontal;
    }

    pub fn SetHasNonVisibleOverflow(&mut self, non_visible: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_non_visible_overflow_ = non_visible;
    }

    pub fn SetHasLayer(&mut self, has_layer: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_layer_ = has_layer;
    }

    pub fn SetHasTransformRelatedProperty(&mut self, has_transform: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_transform_related_property_ = has_transform;
    }

    pub fn SetHasReflection(&mut self, has_reflection: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_reflection_ = has_reflection;
    }

    pub fn SetCanContainAbsolutePositionObjects(&mut self, can_contain: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_contain_absolute_position_objects_ = can_contain;
    }

    pub fn SetCanContainFixedPositionObjects(&mut self, can_contain: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_contain_fixed_position_objects_ = can_contain;
    }

    pub fn SetIsEffectiveRootScroller(&mut self, effective: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_effective_root_scroller_ = effective;
    }

    pub fn SetIsGlobalRootScroller(&mut self, global: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_global_root_scroller_ = global;
    }

    pub fn SetWhitespaceChildrenMayChange(&mut self, may_change: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.whitespace_children_may_change_ = may_change;
    }

    pub fn WhitespaceChildrenMayChange(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.whitespace_children_may_change_
    }

    pub fn SetNeedsDevtoolsInfo(&mut self, needs_info: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.needs_devtools_info_ = needs_info;
    }

    pub fn NeedsDevtoolsInfo(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.needs_devtools_info_
    }

    // cpp: layoutng/internal/layout_object.h:3114-3165,3177-3205
    pub fn SetIsScrollAnchorObject(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_scroll_anchor_object_ = true;
    }

    pub fn IsBackgroundAttachmentFixedObject(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_background_attachment_fixed_object_
    }

    pub fn CanCompositeBackgroundAttachmentFixed(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_composite_background_attachment_fixed_
    }

    pub fn SetOutlineMayBeAffectedByDescendants(&mut self, affected: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.outline_may_be_affected_by_descendants_ = affected;
    }

    pub fn IsTableColumnConstraintsDirty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_table_column_constraints_dirty_
    }

    pub fn SetTableColumnConstraintsDirty(&mut self, dirty: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_table_column_constraints_dirty_ = dirty;
    }

    pub fn IsGridPlacementDirty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_grid_placement_dirty_
    }

    pub fn SetGridPlacementDirty(&mut self, dirty: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_grid_placement_dirty_ = dirty;
    }

    pub fn IsSubgridMinMaxSizesCacheDirty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_subgrid_min_max_sizes_cache_dirty_
    }

    pub fn SetSubgridMinMaxSizesCacheDirty(&mut self, dirty: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_subgrid_min_max_sizes_cache_dirty_ = dirty;
    }

    // cpp: layoutng/internal/layout_object.h:3215-3232
    #[cfg(debug_assertions)]
    pub fn IsInDetachedNonDomTree(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_in_detached_non_dom_tree_
    }

    pub fn SetIsDetachedNonDomRoot(&mut self, detached: bool) {
        self.CheckIsNotDestroyed();
        #[cfg(debug_assertions)]
        {
            debug_assert!(self.Parent().is_null());
            self.bitfields_.is_in_detached_non_dom_tree_ = detached;
        }
        #[cfg(not(debug_assertions))]
        let _ = detached;
    }

    pub fn InheritIsInDetachedNonDomTree(&mut self, parent: &LayoutObject) {
        self.CheckIsNotDestroyed();
        #[cfg(debug_assertions)]
        {
            self.bitfields_.is_in_detached_non_dom_tree_ = parent.IsInDetachedNonDomTree();
        }
        #[cfg(not(debug_assertions))]
        let _ = parent;
    }

    // cpp: layoutng/internal/layout_object.h:3235-3345
    pub fn PreviousVisibilityVisible(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.previous_visibility_visible_
    }

    pub fn IsInclusiveDescendantOfUnboundedElement(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_active_unbounded_element_or_descendant_
    }

    pub fn UpdateIsActiveUnboundedElementOrDescendant(&mut self, inside: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_active_unbounded_element_or_descendant_ = inside;
    }

    pub fn TransformAffectsVectorEffect(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.transform_affects_vector_effect_
    }

    pub fn SVGDescendantMayHaveTransformRelatedOperations(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .svg_descendant_may_have_transform_related_operations_
    }

    pub fn HasViewportDependence(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_viewport_dependence_
    }

    pub fn SetHasViewportDependence(&mut self, dependent: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_viewport_dependence_ = dependent;
    }

    pub fn ShouldSkipNextLayoutShiftTracking(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_skip_next_layout_shift_tracking_
    }

    pub fn SetShouldSkipNextLayoutShiftTracking(&mut self, skip: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_skip_next_layout_shift_tracking_ = skip;
    }

    pub fn ShouldAssumePaintOffsetTranslationForLayoutShiftTracking(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .should_assume_paint_offset_translation_for_layout_shift_tracking_
    }

    pub fn SetShouldAssumePaintOffsetTranslationForLayoutShiftTracking(&mut self, assume: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .should_assume_paint_offset_translation_for_layout_shift_tracking_ = assume;
    }

    pub fn ScrollableAreaSizeChanged(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.scrollable_area_size_changed_
    }

    pub fn SetScrollableAreaSizeChanged(&mut self, changed: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.scrollable_area_size_changed_ = changed;
    }

    pub fn MayBeNonContiguousIfc(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.may_be_non_contiguous_ifc_
    }

    pub fn SetMayBeNonContiguousIfc(&mut self, may_be: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.may_be_non_contiguous_ifc_ = may_be;
    }

    pub fn HasSVGTextDescendants(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_svg_text_descendants_
    }

    pub fn SetHasSVGTextDescendants(&mut self, has_descendants: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_svg_text_descendants_ = has_descendants;
    }

    pub fn ContainsSelectionFocus(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.contains_selection_focus_
    }

    pub fn SetContainsSelectionFocus(&mut self, contains: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.contains_selection_focus_ = contains;
    }

    // cpp: layoutng/internal/layout_object.h:3449-3452,3493-3524
    pub fn SetEverHadLayout(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.ever_had_layout_ = true;
    }

    pub fn SetTransformAffectsVectorEffect(&mut self, affects: bool) {
        self.CheckIsNotDestroyed();
        debug_assert!(self.IsSVGChild());
        self.bitfields_.transform_affects_vector_effect_ = affects;
    }

    pub fn ClearSVGDescendantMayHaveTransformRelatedOperations(&mut self) {
        self.CheckIsNotDestroyed();
        debug_assert!(self.IsSVGChild());
        self.bitfields_
            .svg_descendant_may_have_transform_related_operations_ = false;
    }

    pub fn SetCanTraversePhysicalFragments(&mut self, can_traverse: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.can_traverse_physical_fragments_ = can_traverse;
    }

    pub fn GetBackgroundPaintLocation(&self) -> BackgroundPaintLocation {
        self.CheckIsNotDestroyed();
        debug_assert!(self.IsBox());
        self.bitfields_.background_paint_location_
    }

    // cpp: layoutng/internal/layout_object.h:3149-3158,3525-3533
    pub fn BackgroundNeedsFullPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        !self.bitfields_.should_delay_full_paint_invalidation_
            && self.bitfields_.background_needs_full_paint_invalidation_
    }

    pub fn SetBackgroundNeedsFullPaintInvalidation(&mut self) {
        self.CheckIsNotDestroyed();
        self.SetShouldDoFullPaintInvalidationWithoutLayoutChangeInternal(
            PaintInvalidationReason::kBackground,
        );
        self.bitfields_.background_needs_full_paint_invalidation_ = true;
    }

    pub fn SetBackgroundPaintLocation(&mut self, location: BackgroundPaintLocation) {
        self.CheckIsNotDestroyed();
        debug_assert!(self.IsBox());
        if self.GetBackgroundPaintLocation() != location {
            self.SetBackgroundNeedsFullPaintInvalidation();
            self.bitfields_.background_paint_location_ = location;
            debug_assert_eq!(location, self.GetBackgroundPaintLocation());
        }
    }

    // cpp: layoutng/internal/layout_object.h:2128-2151
    pub fn SetConsumesSubtreeChangeNotification(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.consumes_subtree_change_notification_ = true;
    }

    pub fn WasNotifiedOfSubtreeChange(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.notified_of_subtree_change_
    }

    pub fn HasSubtreeChangeListenerRegistered(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.subtree_change_listener_registered_
    }

    // cpp: layoutng/internal/layout_object.h:2762-2765,2770-2829
    pub fn ShouldCheckForPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_check_for_paint_invalidation_
    }

    pub fn SubtreeShouldCheckForPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.subtree_should_check_for_paint_invalidation_
    }

    pub fn ShouldCheckLayoutForPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_check_layout_for_paint_invalidation_
    }

    pub fn DescendantShouldCheckLayoutForPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .descendant_should_check_layout_for_paint_invalidation_
    }

    pub fn MayNeedPaintInvalidationAnimatedBackgroundImage(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_
            .may_need_paint_invalidation_animated_background_image_
    }

    pub fn ShouldDelayFullPaintInvalidation(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_delay_full_paint_invalidation_
    }

    pub fn ShouldInvalidateSelection(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_invalidate_selection_
    }

    // cpp: layoutng/internal/layout_object.h:2891-2901,2919-2966
    pub fn GetPrePaintSubtreeWalkReasons(&self) -> PrePaintSubtreeWalkReasons {
        self.CheckIsNotDestroyed();
        PrePaintSubtreeWalkReasons::from_bits(self.bitfields_.pre_paint_subtree_walk_reasons_)
    }

    pub fn GetDescendantPrePaintSubtreeWalkReasons(&self) -> PrePaintSubtreeWalkReasons {
        self.CheckIsNotDestroyed();
        PrePaintSubtreeWalkReasons::from_bits(
            self.bitfields_.descendant_pre_paint_subtree_walk_reasons_,
        )
    }

    pub fn InsideBlockingTouchEventHandler(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.inside_blocking_touch_event_handler_
    }

    pub fn UpdateInsideBlockingTouchEventHandler(&mut self, inside: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.inside_blocking_touch_event_handler_ = inside;
    }

    pub fn InsideBlockingWheelEventHandler(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.inside_blocking_wheel_event_handler_
    }

    pub fn UpdateInsideBlockingWheelEventHandler(&mut self, inside: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.inside_blocking_wheel_event_handler_ = inside;
    }

    pub fn ShouldInheritSoftNavigationContext(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_inherit_soft_navigation_context_
    }

    pub fn SetShouldInheritSoftNavigationContext(&mut self, inherit: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_inherit_soft_navigation_context_ = inherit;
    }

    pub fn ShouldInheritContainerTimingRoot(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.should_inherit_container_timing_root_
    }

    // cpp: layoutng/internal/layout_object.h:1096-1159,1378-1513
    pub fn IsTruncated(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_truncated_
    }

    pub fn SetIsTruncated(&mut self, truncated: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_truncated_ = truncated;
    }

    pub fn InsideInactiveColumnTab(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.inside_inactive_column_tab_
    }

    pub fn SetInsideInactiveColumnTab(&mut self, inside: bool) {
        self.CheckIsNotDestroyed();
        self.bitfields_.inside_inactive_column_tab_ = inside;
    }

    pub fn IsNonAtomicInline(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsInline() && !self.IsBox()
    }

    pub fn IsHorizontalWritingMode(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_horizontal_writing_mode_
    }

    pub fn IsHorizontalTypographicMode(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsHorizontalWritingMode() || self.StyleRef().IsHorizontalTypographicMode()
    }

    pub fn HasFlippedBlocksWritingMode(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().IsFlippedBlocksWritingMode()
    }

    pub fn HasLayer(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_layer_
    }

    pub fn HasBoxDecorationBackground(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_box_decoration_background_
    }

    #[inline]
    pub fn NeedsLayout(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.layout_invalidation_.needs_layout()
    }

    // cpp: layoutng/internal/layout_object.h:1563-1566
    pub fn HasTransformRelatedProperty(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.has_transform_related_property_
    }

    pub fn IsTransformApplicable(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsBox() || self.IsSVG()
    }

    // cpp: layoutng/internal/layout_object.h:1572-1620
    pub fn Preserves3D(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.HasTransformRelatedProperty() && self.StyleRef().Preserves3D() && !self.IsSVGChild()
    }

    pub fn HasPerspective(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().HasPerspective() && self.HasLayer() && self.IsTransformApplicable()
    }

    pub fn HasMask(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().HasMask()
    }

    pub fn HasClipPath(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().HasClipPath()
    }

    pub fn HasHiddenBackface(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().BackfaceVisibility() == EBackfaceVisibility::kHidden
    }

    pub fn HasNonInitialBackdropFilter(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().HasNonInitialBackdropFilter()
    }

    pub fn HasShapeOutside(&self) -> bool {
        self.CheckIsNotDestroyed();
        !self.StyleRef().ShapeOutside().is_null()
    }

    // cpp: layoutng/internal/layout_object.h:2468-2484,2561-2580,2607-2610
    pub fn HasStyle(&self) -> bool {
        self.CheckIsNotDestroyed();
        !self.style_.Get().is_null()
    }

    pub fn Style(&self) -> *const ComputedStyle {
        self.CheckIsNotDestroyed();
        self.style_.Get()
    }

    // cpp: layoutng/internal/layout_object.h:2847-2850,3353-3364
    pub fn GetSelectionDisplayItemClient(&self) -> *const DisplayItemClient {
        self.CheckIsNotDestroyed();
        std::ptr::null()
    }

    pub fn IsFloatingOrOutOfFlowPositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsFloating() || self.IsOutOfFlowPositioned()
    }

    // Source virtual LayoutObject::LocalSelectionVisualRect with the existing
    // concrete native text/replaced owners, and the source empty base case.
    pub fn LocalSelectionVisualRect(&self) -> PhysicalRect {
        self.CheckIsNotDestroyed();
        if self.IsText() {
            return unsafe { &*(self as *const Self).cast::<super::layout_text::LayoutText>() }
                .LocalSelectionVisualRect();
        }
        if self.IsLayoutReplaced() {
            return unsafe {
                &*(self as *const Self).cast::<super::layout_replaced::LayoutReplaced>()
            }
            .LocalSelectionVisualRect();
        }
        PhysicalRect::default()
    }

    // cpp: layoutng/internal/layout_object.h:3344-3349,3398-3405,3567-3570
    pub fn SetDestroyedForTesting(&mut self) {
        self.CheckIsNotDestroyed();
        self.bitfields_.being_destroyed_ = true;
        #[cfg(debug_assertions)]
        {
            self.is_destroyed_ = true;
        }
    }

    pub fn IsTextOrSVGChild(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsText() || self.IsSVGChild()
    }

    // cpp: layoutng/internal/layout_object.h:1631-1634
    pub fn IsGlobalRootScroller(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.bitfields_.is_global_root_scroller_
    }
}

impl LayoutObject {
    // cpp: layoutng/internal/layout_object.h:847-850
    pub fn IsBRBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsBR(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsBR(self) }
    }

    // cpp: layoutng/internal/layout_object.h:851-854
    pub fn IsCanvasBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsCanvas(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsCanvas(self) }
    }

    // cpp: layoutng/internal/layout_object.h:855-858
    pub fn IsCounterBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsCounter(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsCounter(self) }
    }

    // cpp: layoutng/internal/layout_object.h:859-862
    pub fn IsEmbeddedObjectBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsEmbeddedObject(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsEmbeddedObject(self) }
    }

    // cpp: layoutng/internal/layout_object.h:867-870
    pub fn IsFrameBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:903-906
    pub fn IsListMarkerImageBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:911-914
    pub fn IsMathMLRootBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsMathMLRoot(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsMathMLRoot(self) }
    }

    // cpp: layoutng/internal/layout_object.h:919-922
    pub fn IsProgressBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:923-926
    pub fn IsQuoteBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsQuote(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsQuote(self) }
    }

    // cpp: layoutng/internal/layout_object.h:927-930
    pub fn IsLayoutCustomBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutCustom(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutCustom(self) }
    }

    // cpp: layoutng/internal/layout_object.h:951-954
    pub fn IsLayoutImageBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsLayoutImage(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutImage(self) }
    }

    // cpp: layoutng/internal/layout_object.h:955-958
    pub fn IsLayoutImageReplacementBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:963-966
    pub fn IsLayoutCustomScrollbarPartBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:971-974
    pub fn IsRubyBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsRuby(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsRuby(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1001-1004
    pub fn IsTextControlInnerEditorBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsTextControlInnerEditor(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTextControlInnerEditor(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1017-1020
    pub fn IsViewTransitionContentBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:1021-1024
    pub fn IsViewTransitionRootBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsViewTransitionRoot(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsViewTransitionRoot(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1182-1185
    pub fn IsSVGTransformableContainerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGTransformableContainer(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGTransformableContainer(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1186-1189
    pub fn IsSVGViewportContainerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGViewportContainer(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGViewportContainer(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1198-1201
    pub fn IsSVGTextPathBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGTextPath(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGTextPath(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1202-1205
    pub fn IsSVGTSpanBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGTSpan(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGTSpan(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1222-1225
    pub fn IsSVGResourceContainerBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    pub fn IsSVGResourceContainer(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsSVGResourceContainer(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1226-1229
    pub fn IsSVGFilterPrimitiveBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }
}

impl LayoutObject {
    #[cfg(debug_assertions)]
    // cpp: layoutng/internal/layout_object.h:501-506
    pub fn AssertLaidOut(&self) {
        self.CheckIsNotDestroyed();
        if self.NeedsLayout() && !self.ChildLayoutBlockedByDisplayLock() {
            self.ShowLayoutTreeForThis();
        }
        debug_assert!(!self.NeedsLayout() || self.ChildLayoutBlockedByDisplayLock());
    }

    #[cfg(debug_assertions)]
    // cpp: layoutng/internal/layout_object.h:508-516
    pub fn AssertSubtreeIsLaidOut(&self) {
        self.CheckIsNotDestroyed();
        let mut object: *const LayoutObject = self;
        while !object.is_null() {
            let current = unsafe { &*object };
            current.AssertLaidOut();
            object = if current.ChildLayoutBlockedByDisplayLock() {
                current.NextInPreOrderAfterChildren(self)
            } else {
                current.NextInPreOrder(self)
            };
        }
    }

    #[cfg(all(debug_assertions, feature = "expensive_dchecks"))]
    // cpp: layoutng/internal/layout_object.h:528-536
    pub fn AssertSubtreeClearedPaintInvalidationFlags(&self) {
        self.CheckIsNotDestroyed();
        let mut object: *const LayoutObject = self;
        while !object.is_null() {
            let current = unsafe { &*object };
            current.AssertClearedPaintInvalidationFlags();
            object = if current.ChildPrePaintBlockedByDisplayLock() {
                current.NextInPreOrderAfterChildren(self)
            } else {
                current.NextInPreOrder(self)
            };
        }
    }

    #[cfg(all(debug_assertions, feature = "expensive_dchecks"))]
    // cpp: layoutng/internal/layout_object.h:526-526
    pub fn AssertClearedPaintInvalidationFlags(&self) {
        self.CheckIsNotDestroyed();
        unsafe { LayoutObjectAssertClearedPaintInvalidationFlagsProvider(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1357-1361
    pub fn IsAbsolutePositioned(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsOutOfFlowPositioned() && self.StyleRef().GetPosition() == EPosition::kAbsolute
    }

    // cpp: core/layout/layout_object.h IsHR: `IsA<HTMLHRElement>(GetNode())`.
    pub fn IsHR(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.GetNode()
            .is_some_and(|node| node.IsHTMLElement("hr"))
    }

    // cpp: layoutng/internal/layout_object.h:1054-1054
    pub fn IsMenuList(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { LayoutObjectIsMenuListProvider(self) }
    }
}

impl LayoutObject {
    // cpp: layoutng/internal/layout_object.h:791-793
    #[cfg(debug_assertions)]
    pub fn DumpLayoutObject(
        &self,
        output: &mut StringBuilder,
        dump_address: bool,
        show_tree_character_offset: u32,
    ) {
        unsafe {
            LayoutObjectDumpLayoutObjectProvider(
                self,
                output,
                dump_address,
                show_tree_character_offset,
            )
        }
    }

    // cpp: layoutng/internal/layout_object.h:794-794
    #[cfg(debug_assertions)]
    pub fn ShowTreeForThis(&self) {
        unsafe { LayoutObjectShowTreeForThisProvider(self) }
    }

    // cpp: layoutng/internal/layout_object.h:796-796
    #[cfg(debug_assertions)]
    pub fn ShowLayoutObject(&self) {
        unsafe { LayoutObjectShowLayoutObjectProvider(self) }
    }

    // cpp: layoutng/internal/layout_object.h:803-808
    #[cfg(debug_assertions)]
    pub fn DumpLayoutTreeAndMark(
        &self,
        output: &mut StringBuilder,
        marked_object1: *const LayoutObject,
        marked_label1: *const c_char,
        marked_object2: *const LayoutObject,
        marked_label2: *const c_char,
        depth: u32,
    ) {
        unsafe {
            LayoutObjectDumpLayoutTreeAndMarkProvider(
                self,
                output,
                marked_object1,
                marked_label1,
                marked_object2,
                marked_label2,
                depth,
            )
        }
    }

    // cpp: layoutng/internal/layout_object.h:803-808
    #[cfg(debug_assertions)]
    pub fn DumpLayoutTreeAndMarkDefault(&self, output: &mut StringBuilder) {
        self.DumpLayoutTreeAndMark(
            output,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    }

    // cpp: layoutng/internal/layout_object.h:524-524
    #[cfg(all(debug_assertions, feature = "expensive_dchecks"))]
    pub fn AssertFragmentTree(&self, display_locked: bool) {
        unsafe { LayoutObjectAssertFragmentTreeProvider(self, display_locked) }
    }

    // cpp: layoutng/internal/layout_object.h:524-524
    #[cfg(all(debug_assertions, feature = "expensive_dchecks"))]
    pub fn AssertFragmentTreeDefault(&self) {
        self.AssertFragmentTree(false)
    }
}

impl LayoutObject {
    // cpp: layoutng/internal/layout_object.h:895-898
    pub fn IsLayoutTextCombineBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:895-898
    pub fn IsLayoutTextCombine(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsLayoutTextCombine(self) }
    }

    // cpp: layoutng/internal/layout_object.h:915-918
    pub fn IsMediaBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:915-918
    pub fn IsMedia(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsMedia(self) }
    }

    // cpp: layoutng/internal/layout_object.h:977-980
    pub fn IsTableBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:977-980
    pub fn IsTable(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTable(self) }
    }

    // cpp: layoutng/internal/layout_object.h:997-1000
    pub fn IsTextAreaBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:997-1000
    pub fn IsTextArea(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTextArea(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1005-1008
    pub fn IsTextFieldBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:1005-1008
    pub fn IsTextField(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsTextField(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1013-1016
    pub fn IsImageBase(&self) -> bool {
        self.CheckIsNotDestroyed();
        false
    }

    // cpp: layoutng/internal/layout_object.h:1013-1016
    pub fn IsImage(&self) -> bool {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectIsImage(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1042-1045
    pub fn IsTextControl(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsTextArea() || self.IsTextField()
    }

    // cpp: layoutng/internal/layout_object.h:1382-1386
    pub fn IsBlockInInline(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsAnonymous() && !self.IsInline() && !self.IsFloatingOrOutOfFlowPositioned() && {
            let parent = self.Parent();
            !parent.is_null() && unsafe { &*parent }.IsLayoutInline()
        }
    }

    // cpp: layoutng/internal/layout_object.h:1644-1651
    pub fn IsRenderedLegend(&self) -> bool {
        self.CheckIsNotDestroyed();
        if !self.IsRenderedLegendCandidate() {
            return false;
        }
        self.IsRenderedLegendInternal()
    }
}

// cpp: layoutng/internal/layout_object.h:3961-3961
#[cfg(debug_assertions)]
pub fn ShowTree(object: *const LayoutObject) {
    unsafe { ShowTreeProvider(object) }
}

// cpp: layoutng/internal/layout_object.h:3962-3962
#[cfg(debug_assertions)]
pub fn ShowLayoutTree(object: *const LayoutObject) {
    unsafe { ShowLayoutTreeProvider(object) }
}

// cpp: layoutng/internal/layout_object.h:3965-3966
#[cfg(debug_assertions)]
pub fn ShowLayoutTreeWithSecond(object1: *const LayoutObject, object2: *const LayoutObject) {
    unsafe { ShowLayoutTreeWithSecondProvider(object1, object2) }
}

#[cfg(test)]
mod mutable_for_painting_tests {
    use super::*;

    #[test]
    fn local_paint_invalidation_sets_only_the_source_inline_bits() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut object = LayoutObject::new_base(None);
        object
            .bitfields_
            .should_check_layout_for_paint_invalidation_ = false;
        object.bitfields_.should_check_for_paint_invalidation_ = false;

        object
            .GetMutableForPainting()
            .SetShouldCheckForPaintInvalidation();

        assert!(
            object
                .bitfields_
                .should_check_layout_for_paint_invalidation_
        );
        assert!(object.bitfields_.should_check_for_paint_invalidation_);
        object.SetDestroyedForTesting();
    }
}

impl LayoutObject {
    /// Source: core/layout/layout_object.cc:5115-5119. Every currently
    /// constructed native LayoutObject subclass inherits this source virtual.
    /// Specialized frame/plugin classes must override this at their own
    /// construction/dispatch boundary when those classes are admitted.
    pub fn CursorForLocalPoint(&self, _point: gfx::PointF) -> CursorDirective {
        self.CheckIsNotDestroyed();
        CursorDirective::kSetCursorBasedOnStyle
    }
}

impl LayoutObject {
    // Source: core/layout/layout_object.h:2720-2725. The request contributes
    // only this source fact across the independent hit-test package boundary.
    pub fn VisibleToHitTestRequestWithIgnorePointerEventsNone(
        &self,
        ignore_pointer_events_none: bool,
    ) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().Visibility() == style_values::EVisibility::kVisible
            && (ignore_pointer_events_none
                || self.StyleRef().UsedPointerEvents() != style_values::EPointerEvents::kNone)
    }
}
