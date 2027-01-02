use super::{block_node::BlockNode, constraint_space::ConstraintSpace};
use layout_style::style::grid_area::GridSpan;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::style_difference::StyleDifference;
use std::sync::Arc;

use super::layout_algorithm_set::{
    BlockLayoutParams, BlockMeasureParams, IGridLanesLayoutEngine, ILayoutAlgorithmEngine,
    IMathMLLayoutEngine, IReplacedLayoutEngine,
};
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

/// FirstLetterPseudoElement::AttachFirstLetterTextLayoutObjects
/// (core/dom/first_letter_pseudo_element.cc:445-520). Both fragments refer
/// to the complete string. The split is a UTF-16 code unit offset.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FirstLetterText {
    pub pseudo: DOMNode,
    pub split: u32,
    pub remaining: bool,
}

/// core/style/content_data.cc:116-126. A generated counter has a
/// content owner and a document view, including in detached page boxes.
#[derive(Clone, Copy)]
pub struct CounterCreation<'a> {
    pub content: &'a layout_style::style::content_data::CounterContentData,
    pub view: &'a super::layout_view::LayoutView,
}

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
    pub first_letter: Option<FirstLetterText>,
    pub counter: Option<CounterCreation<'a>>,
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

/// A block may move its content to accommodate a taller marker. Columns
/// pass a local offset because their accepted fragments are already placed.
pub enum OutsideMarkerPlacement<'a> {
    Aligned {
        content_baseline: foundation::LayoutUnit,
        block_offset: &'a mut foundation::LayoutUnit,
    },
    WithoutLineBoxes {
        intrinsic_block_size: &'a mut foundation::LayoutUnit,
    },
}

// Kept: LayoutListItem and ListMarker virtuals share their construction and ordinal owner.
pub trait IListLayoutEngine: ILayoutObjectFactory {
    fn PerformanceOwner(&self) -> &'static str;
    /// Called after the base insertion or removal notification, while the
    /// item still belongs to the tree that supplied its factory.
    fn ItemInsertedOrRemoved(&self, item: &LayoutObject);
    /// Read numeric attributes on a retained item or ordered list, and
    /// an explicit value when an item is first attached.
    fn UpdateFromElement(&self, node: LiveNode<'_>);
    /// HTML's implicit list-item directive when CSS supplied none.
    fn ListItemCounter(
        &self,
        node: LiveNode<'_>,
    ) -> Option<layout_style::style::counter_directives::CounterDirectives>;
    /// Dispatch the list item's base style change and refresh its marker.
    fn StyleDidChange(
        &self,
        item: &mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
    fn SubtreeDidChange(&self, object: &mut LayoutObject);
    /// Generate default marker text for an attached list item. Ordinals
    /// and editing queries see the same live siblings, including in reversed lists.
    fn MarkerText(&self, node: LiveNode<'_>, style: &ComputedStyle) -> String;
    fn UpdateMarkerText(&self, object: &mut LayoutObject);
    fn MarkerOccupiesWholeLine(&self, marker: &LayoutObject) -> bool;
    fn SymbolMarkerText(&self, item: &LayoutObject) -> *const LayoutObject;
    fn SymbolWidth(
        &self,
        style: &ComputedStyle,
        list_style: &foundation::AtomicString,
    ) -> foundation::LayoutUnit;
    fn RelativeSymbolMarkerRect(
        &self,
        style: &ComputedStyle,
        list_style: &foundation::AtomicString,
        width: foundation::LayoutUnit,
    ) -> foundation::PhysicalRect;
    fn OutsideMarkerInlineOffset(
        &self,
        object: &LayoutObject,
        width: foundation::LayoutUnit,
    ) -> foundation::LayoutUnit;
    /// An empty line with a continuation defers the marker to later content.
    fn OutsideMarkerBaseline(
        &self,
        direction: foundation::WritingDirectionMode,
        content: &crate::physical_fragment::PhysicalFragment,
    ) -> Option<foundation::LayoutUnit>;
    fn PositionOutsideMarker(
        &self,
        marker: &LayoutObject,
        result: &crate::layout_result::LayoutResult,
        builder: &mut crate::box_fragment_builder::BoxFragmentBuilder,
        placement: OutsideMarkerPlacement<'_>,
    );
    fn ListItemValue(&self, object: &LayoutObject) -> Option<i32>;
}

// Kept: the package constructing a control supplies LayoutBox intrinsic sizes.
pub trait IFormLayoutEngine: ILayoutObjectFactory + IInnerEditorLayout {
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
#[derive(Clone, Copy)]
pub struct TextFragmentSelectionFacts {
    pub node_length: Option<u32>,
    pub state: super::selection_state::SelectionState,
    pub start: u32,
    pub length: u32,
}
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

// Kept: LayoutTable and its subclasses, impl in table_layout.
pub trait ITableLayoutObjectEngine: ILayoutObjectFactory {
    fn FocusgroupFacts(
        &self,
        object: &LayoutObject,
    ) -> Option<dom_values::table_focusgroup::TableFocusgroupFacts<*const LayoutObject>>;
    fn QuadsInAncestor(
        &self,
        object: &LayoutObject,
        quads: &mut foundation::Vector<gfx::QuadF>,
        ancestor: *const super::layout_box_model_object::LayoutBoxModelObject,
        mode: super::map_coordinates_flags::MapCoordinatesFlags,
        box_type: super::layout_object::BoxQuadType,
    );
    fn AddChild(
        &self,
        object: &mut LayoutObject,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    );
    fn RemoveChild(&self, object: &mut LayoutObject, child: *mut LayoutObject);
    fn StyleDidChange(
        &self,
        object: &mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
    fn InsertedIntoTree(&self, object: &mut LayoutObject);
    fn WillBeRemovedFromTree(&self, object: &mut LayoutObject);
    fn VirtualChildren(
        &self,
        object: &LayoutObject,
    ) -> *mut super::layout_object_child_list::LayoutObjectChildList;
    fn CreateAnonymous(&self, object: &LayoutBox, parent: *const LayoutObject) -> *mut LayoutBox;
    fn BorderOutsets(
        &self,
        object: &LayoutBox,
    ) -> layout_geometry::geometry::box_strut::PhysicalBoxStrut;
    fn PaddingOutsets(
        &self,
        object: &LayoutBox,
    ) -> layout_geometry::geometry::box_strut::PhysicalBoxStrut;
    fn StickyContainer(&self, object: &LayoutBox) -> *mut LayoutBlock;
    fn InvalidateAfterMeasure(&self, object: &LayoutBox);
    fn IntrinsicBorders(
        &self,
        object: &LayoutBox,
    ) -> *const layout_geometry::geometry::box_strut::BoxStrut;
    fn SetIntrinsicBorders(
        &self,
        object: &mut LayoutBox,
        borders: &layout_geometry::geometry::box_strut::BoxStrut,
    );
    fn StitchedSize(&self, object: &LayoutBox) -> foundation::PhysicalSize;
    fn PhysicalLocation(&self, object: &LayoutBox) -> foundation::PhysicalOffset;
    fn OverflowClipRect(
        &self,
        object: &LayoutBox,
        behavior: foundation::OverlayScrollbarClipBehavior,
    ) -> foundation::PhysicalRect;
    fn ColSpan(&self, object: &LayoutBox) -> u32;
    fn ComputedRowSpan(&self, object: &LayoutBox) -> u32;
    fn UpdateFromElement(&self, object: &mut LayoutObject);
    fn InnerTextRowNeedsNewline(&self, object: &LayoutObject) -> bool;
    fn TextIteratorTableFacts(&self, object: &LayoutObject) -> (bool, bool, bool);
    fn InsertTableChild(
        &self,
        parent: &mut LayoutObject,
        child: &mut LayoutObject,
        before: *mut LayoutObject,
    );
}

// Kept: LayoutFlexibleBox, impl in flex_layout.
pub trait IFlexLayoutEngine:
    ILayoutObjectFactory
    + IAnonymousLayoutBlockFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    /// Select one overflow side on each logical axis. The box maps the
    /// result to physical sides using its own writing direction.
    fn OverflowSides(
        &self,
        style: &ComputedStyle,
    ) -> layout_geometry::geometry::box_sides::LogicalBoxSides;

    fn StitchedRowGapIndex(
        &self,
        o: *const LayoutObject,
        fragment: &crate::physical_box_fragment::PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize;
}

/// Blink grid_layout_utils.cc:144-163. The local Grid item selects the
/// margin edge. Only the measuring engine has the child's resolved margins.
#[derive(Clone, Copy, Default)]
pub struct GridBaselineMargin {
    pub extra: foundation::LayoutUnit,
    pub is_last: bool,
}

impl GridBaselineMargin {
    pub fn Resolve(
        self,
        margins: &layout_geometry::geometry::box_strut::BoxStrut,
    ) -> foundation::LayoutUnit {
        let edge = if self.is_last {
            margins.block_end
        } else {
            margins.block_start
        };
        self.extra + edge
    }
}

/// The descendant's available size across the stack, plus the edge
/// adjustments accumulated by Grid along the inherited axis.
#[derive(Clone, Copy)]
pub struct GridSubgridItemMetrics {
    pub stacking_size: foundation::LayoutUnit,
    pub contribution: foundation::LayoutUnit,
    pub baseline: GridBaselineMargin,
}

/// The visitor receives each contributing descendant of a Grid child of
/// Grid Lanes, its immediate parent's style, projected span and metrics.
pub struct GridSubgridItemsRequest<'a> {
    pub space: &'a ConstraintSpace,
    pub visit: &'a mut dyn FnMut(&BlockNode, &ComputedStyle, GridSpan, GridSubgridItemMetrics),
}

/// Grid Lanes lends the resolved parent axis for one child. Grid may
/// publish its finalized subtree once, preserving the other constraints.
pub struct GridSubgridLayoutRequest<'a> {
    space: &'a mut ConstraintSpace,
}

impl<'a> GridSubgridLayoutRequest<'a> {
    pub fn new(space: &'a mut ConstraintSpace) -> Self {
        Self { space }
    }

    pub fn Space(&self) -> &ConstraintSpace {
        self.space
    }

    pub fn SetSubtree<T: super::constraint_space::ILayoutConstraintData>(self, subtree: T) {
        self.space.SetResolvedAlgorithmConstraint(subtree);
    }
}

/// Used values for one axis. The selected engine supplies sizes in layout
/// units and the placement facts needed to index the style's line names.
#[derive(Default)]
pub struct GridTrackMetrics {
    pub sizes: Vec<foundation::LayoutUnit>,
    pub start_offset: u32,
    pub auto_repeat_tracks: u32,
    pub subgrid_span: Option<u32>,
}

// Kept: LayoutGrid, impl in grid_layout.
pub trait IGridLayoutEngine:
    ILayoutObjectFactory
    + IAnonymousLayoutBlockFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn AddChild(&self, o: *mut LayoutObject, child: *mut LayoutObject, before: *mut LayoutObject);
    fn RemoveChild(&self, o: *mut LayoutObject, child: *mut LayoutObject);
    fn StyleDidChange(
        &self,
        o: *mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
    fn StitchedRowGapIndex(
        &self,
        o: *const LayoutObject,
        fragment: &crate::physical_box_fragment::PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize;
    fn AdjustAnchorContainingBlock(
        &self,
        o: &LayoutBox,
        data: crate::algorithm_data::LayoutAlgorithmData,
        style: &ComputedStyle,
        padding: &layout_geometry::geometry::logical_rect::LogicalRect,
        query: &LayoutBox,
    ) -> layout_geometry::geometry::logical_rect::LogicalRect;
    /// Grid Lanes needs descendant positions for track sizing and baselines.
    /// The selected Grid engine owns two-dimensional placement.
    fn VisitSubgridItems(&self, _request: GridSubgridItemsRequest<'_>) {
        std::panic::panic_any(foundation::UnsupportedLayout::new("Grid subgrid item placement"))
    }
    /// Resolve a whole Grid Lanes child before the block layout cache lookup.
    /// A Grid implementation that consumes the inherited axis directly can
    /// keep the original constraint. The result belongs to the same document.
    fn FinalizeSubgridConstraints(&self, _request: GridSubgridLayoutRequest<'_>) {}
    fn TrackMetricsForComputedStyle(
        &self,
        result: &crate::layout_result::LayoutResult,
        direction: layout_style::style::grid_enums::GridTrackSizingDirection,
    ) -> Option<GridTrackMetrics>;
}

// Kept: LayoutTextControlInnerEditor, impl in form_controls.
pub trait IInnerEditorLayout: Send + Sync {
    fn RemoveInnerEditorChild(&self, editor: &mut LayoutBlockFlow, child: &mut LayoutObject);
    fn InnerEditorAllowsInlineChildren(&self, editor: &LayoutBlockFlow) -> bool;
    fn InnerEditorAddChild(
        &self,
        editor: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    );
    fn InnerEditorStyleDidChange(
        &self,
        editor: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
}

// Kept: the fieldset algorithm operates on the box created by this factory.
pub trait IFieldsetLayoutEngine:
    ILayoutObjectFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn FieldsetAddChild(
        &self,
        fieldset: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    );
    fn FieldsetInsertedIntoTree(&self, fieldset: &mut LayoutBlockFlow);
    fn FieldsetUpdateAnonymousChildStyle(
        &self,
        fieldset: &LayoutBlockFlow,
        child: *const LayoutObject,
        builder: &mut ComputedStyleBuilder,
    );
    fn FieldsetContentLayoutBox(&self, fieldset: &LayoutBlockFlow) -> *mut LayoutBox;
    fn FieldsetScrollWidth(&self, fieldset: &LayoutBlockFlow) -> foundation::LayoutUnit;
    fn FieldsetScrollHeight(&self, fieldset: &LayoutBlockFlow) -> foundation::LayoutUnit;
}

// Kept: LayoutInline and LayoutText subclasses, impl in inline_layout.
pub trait IInlineLayoutObjectEngine: ILayoutObjectFactory {
    /// core/style/content_data.cc:189-194. Create the anonymous inline
    /// before its pseudo style is set and the parent accepts it.
    fn CreateQuote(&self, kind: crate::layout_quote::QuoteType) -> *mut crate::layout_quote::LayoutQuote;
    /// Called after a style change and when a margin assigns the depth.
    fn UpdateQuoteText(&self, quote: &mut crate::layout_quote::LayoutQuote);
    fn InsertInlineTextChild(
        &self,
        parent: &mut LayoutObject,
        child: &mut LayoutObject,
        before: *mut LayoutObject,
    ) -> bool;
    fn UpdateInlineStyle(
        &self,
        block: &mut LayoutBlockFlow,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
    );
    fn UpdateAnonymousTextCombineStyle(
        &self,
        child: &mut LayoutObject,
        builder: &mut ComputedStyleBuilder,
    );
    fn AdjustCombinedTextStyle(&self, builder: &mut ComputedStyleBuilder);
    fn IsTextFragmentSelected(&self, text: &super::layout_text::LayoutText) -> bool;
    fn TextFragmentSelectionFacts(
        &self,
        text: &super::layout_text::LayoutText,
    ) -> TextFragmentSelectionFacts;
    fn AdjustTextCombineBoundingBox(
        &self,
        object: &LayoutObject,
        rect: &foundation::PhysicalRect,
    ) -> foundation::PhysicalRect;
    fn RecalcTextCombineContentsInkOverflow(
        &self,
        object: &LayoutObject,
        cursor: &crate::inline_cursor::InlineCursor,
    ) -> foundation::PhysicalRect;
}

// Kept: LayoutSVG root, container and text overrides, impl in layout_algo_svg.
pub trait ISvgLayoutTree: Send + Sync {
    fn SvgQuadsInAncestor(
        &self,
        object: &LayoutObject,
        quads: &mut foundation::Vector<gfx::QuadF>,
        ancestor: *const super::layout_box_model_object::LayoutBoxModelObject,
        mode: super::map_coordinates_flags::MapCoordinatesFlags,
        box_type: super::layout_object::BoxQuadType,
    );
    fn SvgBlockTextScale(&self, block: &LayoutBlock) -> f64;
    fn UpdateSvgBlockStyle(
        &self,
        block: &mut LayoutBlock,
        scale: f64,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
    );
    fn SvgGroupAddChild(
        &self,
        group: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    );
    fn SvgShapeStyleDidChange(
        &self,
        shape: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
    fn SvgImageStyleDidChange(
        &self,
        image: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
    fn SvgContainerStyleDidChange(
        &self,
        container: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &super::layout_object::StyleChangeContext,
    );
    fn SvgIsChildAllowed(
        &self,
        object: &LayoutObject,
        child: *mut LayoutObject,
        style: &ComputedStyle,
    ) -> bool;
    fn SvgTextAddChild(
        &self,
        text: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    );
    fn SvgTextRemoveChild(&self, text: &mut LayoutBlockFlow, child: *mut LayoutObject);
    fn SvgTextInsertedIntoTree(&self, text: &mut LayoutBlockFlow);
    fn SvgTextWillBeRemovedFromTree(&self, text: &mut LayoutBlockFlow);
    fn SvgTextNeedsMetricsUpdate(&self, object: &mut LayoutObject);
    fn SvgTextPositioningValuesChanged(&self, object: &mut LayoutObject);
    fn SvgInlineTextUpdateScaledFont(&self, object: &mut LayoutObject);
    fn SvgInlineTextScaledFont(
        &self,
        object: &LayoutObject,
    ) -> *const font_engine::description::Font;
    fn SvgInlineTextScalingFactor(&self, object: &LayoutObject) -> f32;
    fn SvgRootAddChild(
        &self,
        root: &mut LayoutObject,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    );
    fn SvgRootRemoveChild(&self, root: &mut LayoutObject, child: *mut LayoutObject);
    fn SvgRootChildren(
        &self,
        root: &LayoutObject,
    ) -> *mut super::layout_object_child_list::LayoutObjectChildList;
    fn SvgMarkerPaints(
        &self,
        object: &LayoutObject,
    ) -> Vec<(super::paint_input::SvgMarkerPaint, *const LayoutObject)>;
}

// Kept: LayoutCustom, supplied by the embedding.
pub trait ICustomLayoutObjectEngine: ILayoutObjectFactory {
    fn CreateCustomChild(&self, child: &mut LayoutBox);
}

/// Trial fragments for one line and the feedback used to stretch it.
/// The positioning service may add trial columns here. Only the multicol
/// engine commits the accepted line to the real builder.
/// Blink column_layout_algorithm.cc:1086-1131.
#[derive(Default)]
pub struct ColumnBalancing {
    pub columns: crate::logical_fragment_link::LogicalFragmentLinkVector,
    pub containing_block_adjustment: foundation::LayoutUnit,
    pub additional_columns: u32,
    pub minimal_space_shortage: Option<foundation::LayoutUnit>,
    pub has_violating_break: bool,
}

// Kept: embedder service for Blink OutOfFlowLayoutPart.
// Run receives the final size and anchor data. Child sizing and layout
// still dispatch through the child's own algorithm.
pub trait IOutOfFlowLayoutEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    /// Some supplies a trial column line. None finishes real descendants
    /// before a spanner. Neither call requires the container's final size.
    fn HandleFragmentation(
        &self,
        builder: &mut crate::box_fragment_builder::BoxFragmentBuilder,
        balancing: Option<&mut ColumnBalancing>,
    );
    fn Run(&self, builder: &mut crate::box_fragment_builder::BoxFragmentBuilder);
}

// Kept: LayoutBlock anonymous child and element constructors.
pub trait IAnonymousLayoutObjectFactory:
    ILayoutObjectFactory + IAnonymousLayoutBlockFactory
{
}
impl<T: ILayoutObjectFactory + IAnonymousLayoutBlockFactory> IAnonymousLayoutObjectFactory for T {}

/// One instance per family owns construction and every override for that
/// concrete representation. The registry owns the handles, never each object.
#[derive(Clone, Default)]
pub struct LayoutObjectFactorySet {
    pub inline: Option<Arc<dyn IInlineLayoutObjectEngine>>,
    pub replaced: Option<Arc<dyn IReplacedLayoutEngine>>,
    pub flex: Option<Arc<dyn IFlexLayoutEngine>>,
    pub grid: Option<Arc<dyn IGridLayoutEngine>>,
    pub grid_lanes: Option<Arc<dyn IGridLanesLayoutEngine>>,
    pub table: Option<Arc<dyn ITableLayoutObjectEngine>>,
    pub custom: Option<Arc<dyn ICustomLayoutObjectEngine>>,
    pub forms: Option<Arc<dyn IFormLayoutEngine>>,
    pub fieldset: Option<Arc<dyn IFieldsetLayoutEngine>>,
    pub frameset: Option<LayoutObjectFactory>,
    pub out_of_flow: Option<Arc<dyn IOutOfFlowLayoutEngine>>,
    pub floats: Option<Arc<dyn super::floats::IFloatPlacementEngine>>,
    pub list: Option<Arc<dyn IListLayoutEngine>>,
    pub mathml: Option<Arc<dyn IMathMLLayoutEngine>>,
    pub svg: Option<Arc<dyn super::svg_layout_engine::ISvgLayoutEngine>>,
    pub multicol: Option<Arc<dyn super::layout_algorithm_set::IMulticolLayoutEngine>>,
}

impl LayoutObjectFactorySet {
    pub fn Inline(&self) -> &dyn IInlineLayoutObjectEngine {
        self.inline.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "inline layout module is not installed",
            ))
        })
    }
    pub(crate) fn List(&self) -> &dyn IListLayoutEngine {
        self.list.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "list layout module is not installed",
            ))
        })
    }
    pub(crate) fn GridLanes(&self) -> &dyn IGridLanesLayoutEngine {
        self.grid_lanes.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "grid-lanes layout module is not installed",
            ))
        })
    }
    pub(crate) fn Custom(&self) -> &dyn ICustomLayoutObjectEngine {
        self.custom
            .as_deref()
            .expect("custom layout module is not installed")
    }
    pub(crate) fn MathML(&self) -> &dyn IMathMLLayoutEngine {
        self.mathml.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "mathml layout module is not installed",
            ))
        })
    }
    pub(crate) fn FrameSet(&self) -> &dyn ILayoutObjectFactory {
        self.frameset
            .as_deref()
            .expect("frameset layout module is not installed")
    }
    pub(crate) fn Flex(&self) -> &dyn IFlexLayoutEngine {
        self.flex
            .as_deref()
            .expect("flex layout module is not installed")
    }
    pub(crate) fn Grid(&self) -> &dyn IGridLayoutEngine {
        self.grid
            .as_deref()
            .expect("grid layout module is not installed")
    }
    pub(crate) fn Table(&self) -> &dyn ITableLayoutObjectEngine {
        self.table
            .as_deref()
            .expect("table layout module is not installed")
    }
    pub(crate) fn Fieldset(&self) -> &dyn IFieldsetLayoutEngine {
        self.fieldset
            .as_deref()
            .expect("fieldset layout module is not installed")
    }
    pub(crate) fn Forms(&self) -> &dyn IFormLayoutEngine {
        self.forms
            .as_deref()
            .expect("forms layout module is not installed")
    }
    pub(crate) fn Replaced(&self) -> &dyn IReplacedLayoutEngine {
        self.replaced
            .as_deref()
            .expect("replaced layout module is not installed")
    }
    pub(crate) fn Svg(&self) -> &dyn super::svg_layout_engine::ISvgLayoutEngine {
        self.svg
            .as_deref()
            .expect("svg layout module is not installed")
    }
    pub fn validate_performance_owners(&self) {
        for (slot, owner) in [
            ("out_of_flow", self.out_of_flow.as_ref().map(|e| e.PerformanceOwner())),
            ("floats", self.floats.as_ref().map(|e| e.PerformanceOwner())),
            ("shape_outside", self.floats.as_ref().and_then(|e| e.ShapePerformanceOwner())),
            ("list", self.list.as_ref().map(|e| e.PerformanceOwner())),
            ("forms", self.forms.as_ref().map(|e| e.PerformanceOwner())),
            ("svg", self.svg.as_ref().map(|e| e.PerformanceOwner())),
        ] {
            if let Some(owner) = owner {
                super::layout_algorithm_set::validate_performance_owner(slot, owner, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::internal::layout_pass_scope::LayoutObjectFactoryScope;
    use foundation::{LayoutHeapScope, MakeGarbageCollected};

    #[test]
    fn resident_object_keeps_its_constructor_during_another_document_pass() {
        let mut heap = LayoutHeapScope::new();
        heap.DeferCollection();
        let first = LayoutObjectFactorySet::default();
        let second = LayoutObjectFactorySet::default();
        let style = MakeGarbageCollected(ComputedStyle::default());
        let mut object = {
            let _scope = LayoutObjectFactoryScope::new(&first);
            LayoutBox::new(None)
        };
        object.SetStyleInternal(style);
        let original = std::ptr::eq(object.ObjectEngines(), &first);
        let _other = LayoutObjectFactoryScope::new(&second);
        let nested = std::ptr::eq(object.ObjectEngines(), &first);
        object.Destroy();
        assert!(original && nested);
    }
}
