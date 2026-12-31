use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::style_difference::StyleDifference;

use super::layout_block::LayoutBlock;
use super::layout_block_flow::LayoutBlockFlow;
use super::layout_box::LayoutBox;
use super::layout_input::{LiveNode, NodeKind};
use super::layout_object::LayoutObject;
use super::layout_replaced::LayoutReplaced;

/// The DOM node handle a LayoutObject is constructed over (Blink `Node*`,
/// `LayoutObject::node_`). The constructors take `Option<DOMNode>`; None
/// constructs an anonymous object.
pub use dom_node::Node as DOMNode;

/// What `LayoutTreeBuilderForElement::CreateLayoutObject` /
/// `LayoutTreeBuilderForText::CreateLayoutObject`
/// (core/dom/layout_tree_builder.cc) hand to `Element::CreateLayoutObject` /
/// `Text::CreateTextLayoutObject`: the real node plus the attachment facts the
/// DOM's LayoutTreeBuilder decided. Factories take it with the
/// `ComputedStyle` (Blink `LayoutObject::CreateObject(Element*, const
/// ComputedStyle&)`).
#[derive(Clone, Copy)]
pub struct LayoutObjectCreation<'a> {
    /// The real DOM node (`Element*` / `Text*`). None for generated content
    /// the DOM keeps no node for.
    pub node: Option<DOMNode>,
    /// The element class the DOM's LayoutTreeBuilder selected: the
    /// `Element::CreateLayoutObject` override its element dispatches to
    /// (HTMLImageElement → LayoutImage, SVG element classes, ...).
    pub kind: NodeKind,
    /// Style-generated content (ImageContentData / generated ::marker
    /// content), as `LayoutImage::SetIsGeneratedContent` records it.
    pub style_generated: bool,
    /// `Text::data()` (or the generated string) for a LayoutText.
    pub text: &'a foundation::String,
    /// The LayoutObject the new one attaches under (LayoutTreeBuilder's
    /// parent); null for the LayoutView.
    pub parent: *const LayoutObject,
}

impl<'a> LayoutObjectCreation<'a> {
    /// The node read live under the TreeUpdate lease, as Blink's
    /// `CreateLayoutObject` overrides read their element.
    pub fn LiveNode(&self) -> Option<LiveNode<'a>> {
        ConstructionLiveNode(self.node)
    }
}

/// The live node a constructor reads under the TreeUpdate lease (Blink
/// constructors read their `Element*` directly). None outside a lease or for
/// an anonymous object.
pub fn ConstructionLiveNode<'a>(node: Option<DOMNode>) -> Option<LiveNode<'a>> {
    node.and_then(crate::layout_engine::document_lease::LeasedNode)
}

// cpp: layoutng/internal/layout_object_factory_set.h:19-43
/// The selected package constructs its own LayoutObject subtype using the
/// active layout heap. Its virtual overrides must match the returned subtype.
// Kept: Element::CreateLayoutObject and Text::CreateTextLayoutObject.
pub trait ILayoutObjectFactory: Send + Sync {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject;
}

/// A stateless package can install its existing constructor directly.
impl<F> ILayoutObjectFactory for F
where
    F: Fn(&LayoutObjectCreation<'_>, &ComputedStyle) -> *mut LayoutObject + Send + Sync,
{
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        self(creation, style)
    }
}

/// Anonymous block construction has no DOM node or computed style input.
// Kept: LayoutBlock::CreateAnonymousWithParentAndDisplay.
pub trait IAnonymousLayoutBlockFactory: Send + Sync {
    fn CreateAnonymous(&self) -> *mut LayoutBlock;
}

impl<F: Fn() -> *mut LayoutBlock + Send + Sync> IAnonymousLayoutBlockFactory for F {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        self()
    }
}

// Kept: LayoutListItem and ListMarker virtuals share their construction and ordinal owner.
pub trait IListLayoutEngine: ILayoutObjectFactory {
    fn PerformanceOwner(&self) -> &'static str;
    fn SubtreeDidChange(&self, object: &mut LayoutObject);
    fn UpdateMarkerText(&self, object: &mut LayoutObject);
    fn MarkerOccupiesWholeLine(&self, marker: &LayoutObject) -> bool;
    fn SymbolMarkerText(&self, item: &LayoutObject) -> *const LayoutObject;
    fn SymbolWidth(
        &self,
        style: &ComputedStyle,
        list_style: &foundation::AtomicString,
    ) -> foundation::LayoutUnit;
    fn OutsideMarkerInlineOffset(
        &self,
        object: &LayoutObject,
        width: foundation::LayoutUnit,
    ) -> foundation::LayoutUnit;
    fn ListItemValue(&self, object: &LayoutObject) -> Option<i32>;
}

// Kept: the package constructing a control supplies LayoutBox intrinsic sizes.
pub trait IFormLayoutEngine: ILayoutObjectFactory {
    fn PerformanceOwner(&self) -> &'static str;
    fn IntrinsicInlineSize(&self, control: &LayoutBox) -> foundation::LayoutUnit;
    fn IntrinsicBlockSize(
        &self,
        control: &LayoutBox,
        children_have_geometry: bool,
    ) -> foundation::LayoutUnit;
}

pub type LayoutObjectFactory = std::sync::Arc<dyn ILayoutObjectFactory>;
pub type AnonymousLayoutBlockFactory = std::sync::Arc<dyn IAnonymousLayoutBlockFactory>;
pub type TableChildInserter = fn(&mut LayoutObject, &mut LayoutObject, *mut LayoutObject);
pub type InlineTextChildInserter =
    fn(&mut LayoutObject, &mut LayoutObject, *mut LayoutObject) -> bool;
pub type InnerEditorChildRemoval = fn(&mut LayoutBlockFlow, &mut LayoutObject);
// Rust's base-first object representation dispatches these out-of-package
// virtual overrides through the installed forms module.
pub type InnerEditorAllowsInlineChildren = fn(&LayoutBlockFlow) -> bool;
pub type InnerEditorChildInserter = fn(&mut LayoutBlockFlow, *mut LayoutObject, *mut LayoutObject);
pub type InnerEditorStyleUpdater = fn(
    &mut LayoutBlockFlow,
    StyleDifference,
    *const ComputedStyle,
    &ComputedStyle,
    &super::layout_object::StyleChangeContext,
);
pub type FieldsetChildInserter = fn(&mut LayoutBlockFlow, *mut LayoutObject, *mut LayoutObject);
pub type FieldsetTreeInserter = fn(&mut LayoutBlockFlow);
pub type FieldsetAnonymousStyleUpdater =
    fn(&LayoutBlockFlow, *const LayoutObject, &mut ComputedStyleBuilder);
pub type FieldsetContentBox = fn(&mut LayoutBlockFlow) -> *mut LayoutBox;
pub type FieldsetScrollExtent = fn(&LayoutBlockFlow) -> foundation::LayoutUnit;
pub type CustomLayoutChildFactory = fn(&mut LayoutBox);
pub type InlineObjectStyleUpdater = fn(&mut LayoutBlockFlow, *const ComputedStyle, &ComputedStyle);
pub type AnonymousTextCombineStyleUpdater = fn(&mut LayoutObject, &mut ComputedStyleBuilder);
pub type CombinedTextStyleAdjuster = fn(&mut ComputedStyleBuilder);
#[derive(Clone, Copy)]
pub struct TextFragmentSelectionFacts {
    pub node_length: Option<u32>,
    pub state: super::selection_state::SelectionState,
    pub start: u32,
    pub length: u32,
}
pub type TextFragmentSelectionFactsQuery =
    fn(&super::layout_text::LayoutText) -> TextFragmentSelectionFacts;
pub type TextFragmentSelectionQuery = fn(&super::layout_text::LayoutText) -> bool;
pub type TextCombineBoundingBoxAdjuster =
    fn(&LayoutObject, &foundation::PhysicalRect) -> foundation::PhysicalRect;
// InlineCursor belongs to the reciprocal fragment package, so the factory
// boundary carries its borrowed pointer opaquely and the inline owner restores
// the concrete type without moving or retaining it.
pub type TextCombineContentsInkOverflowRecalculator =
    fn(&LayoutObject, *const ()) -> foundation::PhysicalRect;
pub type SvgBlockTextScale = fn(&LayoutBlock) -> f64;
pub type SvgBlockStyleUpdater = fn(&mut LayoutBlock, f64, *const ComputedStyle, &ComputedStyle);
// Rust callback for LayoutSVGGroup::AddChild's C++ virtual override.
pub type SvgGroupChildInserter = fn(&mut LayoutBlockFlow, *mut LayoutObject, *mut LayoutObject);
pub type SvgChildAllowed = fn(&LayoutObject, *mut LayoutObject, &ComputedStyle) -> bool;
pub type SvgTextChildChange = fn(&mut LayoutBlockFlow, *mut LayoutObject, *mut LayoutObject);
pub type SvgTextChildRemoval = fn(&mut LayoutBlockFlow, *mut LayoutObject);
pub type SvgTextTreeChange = fn(&mut LayoutBlockFlow);
pub type SvgTextMetricsInvalidator = fn(&mut LayoutObject);
pub type SvgInlineTextFontUpdater = fn(&mut LayoutObject);
pub type SvgInlineTextScaledFont = fn(&LayoutObject) -> *const font_engine::description::Font;
pub type SvgInlineTextScalingFactor = fn(&LayoutObject) -> f32;
pub type SvgRootChildInserter = fn(&mut LayoutObject, *mut LayoutObject, *mut LayoutObject);
pub type SvgRootChildRemover = fn(&mut LayoutObject, *mut LayoutObject);
pub type SvgRootChildren =
    fn(&LayoutObject) -> *mut super::layout_object_child_list::LayoutObjectChildList;
pub type ColumnSpannerInvalidator = fn(&mut LayoutBox);
/// The factory owns every downcast to its concrete image and video objects.
// Kept: LayoutReplaced virtuals must match the installed object constructor.
pub trait IReplacedLayoutObjectFactory: ILayoutObjectFactory {
    fn RespectsCSSOverflow(&self, replaced: &LayoutReplaced) -> bool;
    fn ImageResourceFacts(&self, replaced: &LayoutReplaced) -> ReplacedImageResourceFacts;
    fn UpdateImageState(&self, replaced: &mut LayoutReplaced) -> ReplacedImageResourceFacts;
    fn UpdateImageResource(
        &self,
        replaced: &mut LayoutReplaced,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool;
    fn UpdateVideoPosterResource(
        &self,
        replaced: &mut LayoutReplaced,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool;
    fn UseBrokenImageResource(
        &self,
        replaced: &mut LayoutReplaced,
        variants: image_resource::platform_resources::BrokenImageResourceVariants,
        device_scale_factor: f64,
    ) -> bool;
    fn UpdateVideoState(&self, replaced: &mut LayoutReplaced);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReplacedImageResourceFacts {
    pub metadata: Option<image_resource::ImageResourceMetadata>,
    pub error: bool,
    pub device_pixel_ratio: f32,
}

/// Source quad virtual on an out-of-package SVG object. The override is
/// supplied by the object's existing factory owner, never synthesized as a CSS box.
pub type ObjectQuadEnumerator = fn(
    &LayoutObject,
    &mut foundation::Vector<gfx::QuadF>,
    *const super::layout_box_model_object::LayoutBoxModelObject,
    super::map_coordinates_flags::MapCoordinatesFlags,
    super::layout_object::BoxQuadType,
);

// C++ derived table vtables live in the table package. This typed callback
// record preserves those overrides without a Cargo dependency cycle. Every
// entry is required when the table object owner is installed.
#[derive(Clone, Copy)]
pub struct TableObjectVirtuals {
    pub focusgroup_facts: fn(
        &LayoutObject,
    ) -> Option<
        dom_values::table_focusgroup::TableFocusgroupFacts<*const LayoutObject>,
    >,
    pub quads_in_ancestor: ObjectQuadEnumerator,
    pub add_child: fn(&mut LayoutObject, *mut LayoutObject, *mut LayoutObject),
    pub remove_child: fn(&mut LayoutObject, *mut LayoutObject),
    pub style_did_change: fn(
        &mut LayoutObject,
        StyleDifference,
        *const ComputedStyle,
        &ComputedStyle,
        &super::layout_object::StyleChangeContext,
    ),
    pub inserted_into_tree: fn(&mut LayoutObject),
    pub will_be_removed_from_tree: fn(&mut LayoutObject),
    pub virtual_children:
        fn(&LayoutObject) -> *mut super::layout_object_child_list::LayoutObjectChildList,
    pub create_anonymous: fn(&LayoutBox, *const LayoutObject) -> *mut LayoutBox,
    pub border_outsets: fn(&LayoutBox) -> layout_geometry::geometry::box_strut::PhysicalBoxStrut,
    pub padding_outsets: fn(&LayoutBox) -> layout_geometry::geometry::box_strut::PhysicalBoxStrut,
    pub sticky_container: fn(&LayoutBox) -> *mut LayoutBlock,
    pub invalidate_after_measure: fn(&LayoutBox),
    pub intrinsic_borders: fn(&LayoutBox) -> *const layout_geometry::geometry::box_strut::BoxStrut,
    pub set_intrinsic_borders: fn(&mut LayoutBox, &layout_geometry::geometry::box_strut::BoxStrut),
    pub stitched_size: fn(&LayoutBox) -> foundation::PhysicalSize,
    pub physical_location: fn(&LayoutBox) -> foundation::PhysicalOffset,
    pub overflow_clip_rect:
        fn(&LayoutBox, foundation::OverlayScrollbarClipBehavior) -> foundation::PhysicalRect,
    pub computed_row_span: fn(&LayoutBox) -> u32,
    pub update_from_element: fn(&mut LayoutObject),
    // cpp: core/editing/element_inner_text.cc:180-211
    // Whether a LayoutTableRow is followed by another row of its table (next
    // row, or a later section with rows). Base editing (InnerTextLayoutFacts)
    // calls it on a table row after layout; the object's own FactorySet()
    // carries the record, so no layout pass needs to be active.
    pub inner_text_row_needs_newline: fn(&LayoutObject) -> bool,
    // cpp: core/editing/iterators/text_iterator.cc:628-640,689-695
    // For a LayoutTableCell / LayoutTableRow: (has table, is the table's
    // first cell, table is inline). Called by base editing's
    // EditingTextIteratorObjectFacts like `inner_text_row_needs_newline`.
    pub text_iterator_table_facts: fn(&LayoutObject) -> (bool, bool, bool),
}

// C++ LayoutGrid overrides these LayoutObject/LayoutBox virtuals; the class
// lives in the grid package. Filled by `layout_algo_grid::registration::Register`
// and read through the object's own factory set (`LayoutObject::FactorySet()`).
// cpp: layoutng_grid/layout_grid.h:87-96,108-109
#[derive(Clone, Copy)]
pub struct GridObjectVirtuals {
    pub add_child: fn(*mut LayoutObject, *mut LayoutObject, *mut LayoutObject),
    pub remove_child: fn(*mut LayoutObject, *mut LayoutObject),
    pub style_did_change: fn(
        *mut LayoutObject,
        StyleDifference,
        *const ComputedStyle,
        &ComputedStyle,
        &super::layout_object::StyleChangeContext,
    ),
    pub stitched_row_gap_index: StitchedRowGapIndex,
    pub adjust_anchor_containing_block: fn(
        &LayoutBox,
        *const super::grid_layout_data::GridLayoutData,
        &ComputedStyle,
        &layout_geometry::geometry::logical_rect::LogicalRect,
        &LayoutBox,
    )
        -> layout_geometry::geometry::logical_rect::LogicalRect,
    /// LayoutGrid::TrackSizesForComputedStyle (layout_grid.cc:281-320) for
    /// columns (`true`) or rows; `None` without grid layout data.
    pub track_sizes_for_computed_style:
        fn(*const LayoutObject, bool) -> Option<Vec<foundation::LayoutUnit>>,
}

// LayoutObject::StitchedRowGapIndex, overridden by LayoutFlexibleBox and
// LayoutGrid. cpp: layoutng/internal/layout_object.h:2023-2029
pub type StitchedRowGapIndex = fn(
    *const LayoutObject,
    &crate::physical_box_fragment::PhysicalBoxFragment,
    usize,
    Option<usize>,
) -> usize;

// cpp: layoutng/internal/layout_object_factory_set.h:45-85
#[derive(Clone, Default)]
pub struct LayoutObjectFactorySet {
    /// SVG resource access (SVGResources, LayoutSVGResource* classes) for base
    /// readers that cannot name the SVG package; see `svg_resource_hooks`.
    pub svg_resources: Option<super::svg_resource_hooks::SvgResourceHooks>,
    /// Each painted marker with its LayoutSVGResourceMarker (svg_shape_painter.cc:256-280).
    pub svg_marker_paints:
        Option<fn(&LayoutObject) -> Vec<(super::paint_input::SvgMarkerPaint, *const LayoutObject)>>,
    /// Injected platform Path construction; SVG Layout owns the returned path.
    pub svg_shape_path: Option<
        fn(
            &super::layout_input::SvgShapeData,
        ) -> std::sync::Arc<dyn foundation::native_path::NativePath>,
    >,

    pub table_virtuals: Option<TableObjectVirtuals>,
    pub svg_quads_in_ancestor: Option<ObjectQuadEnumerator>,
    pub block_ruby: Option<LayoutObjectFactory>,
    pub inline_box: Option<LayoutObjectFactory>,
    pub inline_line_break: Option<LayoutObjectFactory>,
    pub inline_text: Option<LayoutObjectFactory>,
    pub inline_word_break: Option<LayoutObjectFactory>,
    pub replaced: Option<std::sync::Arc<dyn IReplacedLayoutObjectFactory>>,
    pub flex: Option<LayoutObjectFactory>,
    /// LayoutFlexibleBox::StitchedRowGapIndex (layoutng_flex/layout_flexible_box.h:33-37).
    pub flex_stitched_row_gap_index: Option<StitchedRowGapIndex>,
    pub grid: Option<LayoutObjectFactory>,
    pub grid_virtuals: Option<GridObjectVirtuals>,
    pub grid_lanes: Option<LayoutObjectFactory>,
    pub table: Option<LayoutObjectFactory>,
    pub custom: Option<LayoutObjectFactory>,
    pub forms: Option<std::sync::Arc<dyn IFormLayoutEngine>>,
    pub frameset: Option<LayoutObjectFactory>,
    pub list: Option<std::sync::Arc<dyn IListLayoutEngine>>,
    pub mathml: Option<LayoutObjectFactory>,
    pub svg: Option<std::sync::Arc<dyn super::svg_layout_engine::ISvgLayoutEngine>>,

    pub anonymous_flex: Option<AnonymousLayoutBlockFactory>,
    pub anonymous_grid: Option<AnonymousLayoutBlockFactory>,
    pub anonymous_grid_lanes: Option<AnonymousLayoutBlockFactory>,
    pub anonymous_mathml: Option<AnonymousLayoutBlockFactory>,
    pub insert_table_child: Option<TableChildInserter>,
    pub insert_inline_text_child: Option<InlineTextChildInserter>,
    pub remove_inner_editor_child: Option<InnerEditorChildRemoval>,
    pub inner_editor_allows_inline_children: Option<InnerEditorAllowsInlineChildren>,
    pub inner_editor_add_child: Option<InnerEditorChildInserter>,
    pub inner_editor_style_did_change: Option<InnerEditorStyleUpdater>,
    pub fieldset_add_child: Option<FieldsetChildInserter>,
    pub fieldset_inserted_into_tree: Option<FieldsetTreeInserter>,
    pub fieldset_update_anonymous_child_style: Option<FieldsetAnonymousStyleUpdater>,
    pub fieldset_content_layout_box: Option<FieldsetContentBox>,
    pub fieldset_scroll_width: Option<FieldsetScrollExtent>,
    pub fieldset_scroll_height: Option<FieldsetScrollExtent>,
    pub create_custom_child: Option<CustomLayoutChildFactory>,
    pub update_inline_style: Option<InlineObjectStyleUpdater>,
    pub update_anonymous_text_combine_style: Option<AnonymousTextCombineStyleUpdater>,
    pub adjust_combined_text_style: Option<CombinedTextStyleAdjuster>,
    pub is_text_fragment_selected: Option<TextFragmentSelectionQuery>,
    pub text_fragment_selection_facts: Option<TextFragmentSelectionFactsQuery>,
    pub adjust_text_combine_bounding_box: Option<TextCombineBoundingBoxAdjuster>,
    pub recalc_text_combine_contents_ink_overflow:
        Option<TextCombineContentsInkOverflowRecalculator>,
    pub svg_block_text_scale: Option<SvgBlockTextScale>,
    pub update_svg_block_style: Option<SvgBlockStyleUpdater>,
    pub svg_group_add_child: Option<SvgGroupChildInserter>,
    pub svg_container_style_did_change: Option<InnerEditorStyleUpdater>,
    pub svg_shape_style_did_change: Option<InnerEditorStyleUpdater>,
    /// LayoutSVGImage::StyleDidChange (core/layout/svg/layout_svg_image.cc:62-85).
    pub svg_image_style_did_change: Option<InnerEditorStyleUpdater>,
    pub svg_is_child_allowed: Option<SvgChildAllowed>,
    pub svg_text_add_child: Option<SvgTextChildChange>,
    pub svg_text_remove_child: Option<SvgTextChildRemoval>,
    pub svg_text_inserted_into_tree: Option<SvgTextTreeChange>,
    pub svg_text_will_be_removed_from_tree: Option<SvgTextTreeChange>,
    pub svg_text_needs_metrics_update: Option<SvgTextMetricsInvalidator>,
    pub svg_inline_text_update_scaled_font: Option<SvgInlineTextFontUpdater>,
    pub svg_inline_text_scaled_font: Option<SvgInlineTextScaledFont>,
    pub svg_inline_text_scaling_factor: Option<SvgInlineTextScalingFactor>,
    pub svg_root_add_child: Option<SvgRootChildInserter>,
    pub svg_root_remove_child: Option<SvgRootChildRemover>,
    pub svg_root_children: Option<SvgRootChildren>,
    pub invalidate_column_spanners: Option<ColumnSpannerInvalidator>,
}

impl LayoutObjectFactorySet {
    pub(crate) fn Replaced(&self) -> &dyn IReplacedLayoutObjectFactory {
        self.replaced.as_deref().expect("resident LayoutReplaced requires its factory")
    }

    /// Reject an object factory installed without the virtual overrides its
    /// objects dispatch to. A missing override would otherwise surface only
    /// when the first such object reaches that virtual call.
    pub fn validate_virtual_overrides(&self) {
        for (slot, owner) in [
            ("list", self.list.as_ref().map(|e| e.PerformanceOwner())),
            ("forms", self.forms.as_ref().map(|e| e.PerformanceOwner())),
            ("svg", self.svg.as_ref().map(|e| e.PerformanceOwner())),
        ] {
            if let Some(owner) = owner {
                super::layout_algorithm_set::validate_algorithm(slot, owner, None);
            }
        }
        let grid_objects = self.grid.is_some() || self.anonymous_grid.is_some();
        assert_eq!(
            grid_objects,
            self.grid_virtuals.is_some(),
            "LayoutGrid factories and grid_virtuals must be installed together"
        );
        let flex_objects = self.flex.is_some() || self.anonymous_flex.is_some();
        assert_eq!(
            flex_objects,
            self.flex_stitched_row_gap_index.is_some(),
            "LayoutFlexibleBox factories and flex_stitched_row_gap_index must be installed together"
        );
        if self.svg.is_some() {
            assert!(
                self.svg_root_children.is_some()
                    && self.svg_inline_text_scaled_font.is_some()
                    && self.svg_inline_text_scaling_factor.is_some(),
                "the SVG factory requires svg_root_children and the SVG inline text font overrides"
            );
            assert!(
                self.svg_resources.is_some(),
                "the SVG factory requires the svg_resources hooks"
            );
        }
    }
}
