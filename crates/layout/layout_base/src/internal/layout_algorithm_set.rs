use crate::block_break_token::BlockBreakToken;
use crate::box_fragment_builder::BoxFragmentBuilder;
use crate::break_token::BreakToken;
use crate::layout_result::LayoutResult;
use crate::offset_mapping::OffsetMapping;
use crate::physical_box_fragment::PhysicalBoxFragment;
use foundation::{LayoutUnit, WritingMode};
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::natural_sizing_info::PhysicalNaturalSizingInfo;
use std::sync::Arc;

use super::algorithm_forward::{
    GridItems, GridLanesSizingSubtreeRequest, GridLanesSubgriddedItemsRequest,
};
use super::block_node::BlockNode;
use super::column_spanner_path::ColumnSpannerPath;
use super::constraint_space::ConstraintSpace;
use super::exclusions::exclusion_space::ExclusionSpace;
use super::inline_node::InlineNode;
use super::layout_object_factory_set::{IFieldsetLayoutEngine, IFlexLayoutEngine, IGridLayoutEngine, IReplacedLayoutObjectFactory};
use super::layout_algorithm::LayoutAlgorithmParams;
use super::layout_block_flow::LayoutBlockFlow;
use super::layout_box::LayoutBox;
use super::layout_input_node::{LayoutInputNode, MinMaxSizesFloatInput};
use super::min_max_sizes::MinMaxSizesResult;
use super::positioned_float::PositionedFloat;
use super::shapes::shape::Shape;
use super::table_node::TableNode;
use super::unpositioned_float::UnpositionedFloat;

// cpp: layoutng/internal/layout_algorithm_set.h:53-60
/// One package instance owns layout and intrinsic sizing for a node kind.
/// Calls may recurse into the same engine. Per-node state lives in the call.
// Kept: replaceable LayoutNG algorithm dispatch across package boundaries.
pub trait ILayoutAlgorithmEngine<L, M>: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn Layout(&self, params: L) -> *const LayoutResult;
    fn Measure(&self, params: M) -> MinMaxSizesResult;
    fn RootTraceName(&self) -> Option<&'static str> {
        None
    }
}

/// The existing block input already owns the node and fragment geometry
/// references. Borrow it for the duration of a layout or measurement call.
pub type BlockLayoutParams<'a> = &'a LayoutAlgorithmParams<'a>;

pub struct BlockMeasureParams<'a> {
    pub params: BlockLayoutParams<'a>,
    pub float_input: &'a MinMaxSizesFloatInput,
}

// cpp: layoutng_inline/text_fit_utils.h:20-27
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParagraphScale {
    pub scale: f32,
    pub additional_paint_time_scale: f32,
}

impl Default for ParagraphScale {
    fn default() -> Self {
        Self {
            scale: 1.0,
            additional_paint_time_scale: 1.0,
        }
    }
}

/// Common prefix of the inline package's stack context. The block
/// algorithm reads only the parallel-flow tokens and passes the context
/// back to the same engine for each line.
/// cpp: layoutng_inline/inline_child_layout_context.h:64-66
#[repr(C)]
#[derive(Default)]
pub struct InlineChildLayoutContext {
    pub parallel_flow_break_tokens: foundation::HeapVector<foundation::Member<BreakToken>>,
}

// Kept: BlockLayoutAlgorithm lends its builder and lays out lines while
// the inline engine owns the selected stack context.
pub trait IInlineContainer {
    fn Builder(&mut self) -> &mut BoxFragmentBuilder;
    fn LayoutLines(&mut self, context: *mut InlineChildLayoutContext) -> *const LayoutResult;
}

/// Borrow the node and constraint space only for this inline invocation.
/// The break token and child context follow Blink's nullable pointer contract.
pub struct InlineLayoutParams<'a> {
    pub node: &'a InlineNode,
    pub space: &'a ConstraintSpace,
    pub break_token: *const BreakToken,
    pub column_spanner_path: *const ColumnSpannerPath,
    pub context: *mut InlineChildLayoutContext,
}

pub struct InlineMeasureParams<'a> {
    pub node: &'a InlineNode,
    pub writing_mode: WritingMode,
    pub space: &'a ConstraintSpace,
    pub float_input: &'a MinMaxSizesFloatInput,
}

/// The slot fixes the input types at compile time. Each dispatch chooses
/// its own borrow lifetime, even when an algorithm recursively calls Layout.
pub type BlockAlgorithm =
    dyn for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>;
pub type InlineAlgorithm = dyn IInlineFormattingEngine;

pub(super) fn validate_performance_owner(slot: &str, owner: &str, root_trace: Option<&str>) {
    assert!(
        super::algorithm_entry::IsLayoutPerformanceOwner(owner),
        "LayoutNG slot {slot} has non-package performance owner {owner:?}"
    );
    if let Some(name) = root_trace {
        super::algorithm_entry::AssertPackageTraceName(owner, name);
    }
}

// Kept: BlockNode::RunSimplifiedLayout reuses the installed block algorithm.
pub trait IBlockLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn LayoutSimplified(
        &self,
        params: BlockLayoutParams<'_>,
        previous: &LayoutResult,
    ) -> *const LayoutResult;
}

// Kept: InlineNode preparation and lazy editing data belong to the inline algorithm.
pub trait IInlineFormattingEngine:
    for<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
{
    fn PrepareLayoutIfNeeded(&self, node: &InlineNode);
    fn ReuseLines(
        &self,
        node: &InlineNode,
        previous: &PhysicalBoxFragment,
        builder: &mut BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<crate::fragment_items_builder::AddPreviousItemsResult>;
    fn LayoutParagraph(
        &self,
        container: &mut dyn IInlineContainer,
        node: &InlineNode,
        scale: Option<&ParagraphScale>,
    ) -> *const LayoutResult;
    fn MeasureParagraphScale(
        &self,
        node: &InlineNode,
        fragment: &crate::physical_fragment::PhysicalFragment,
        width: LayoutUnit,
    ) -> ParagraphScale;
    fn GetOffsetMapping(&self, block: *mut LayoutBlockFlow) -> *const OffsetMapping;
}

// Kept: TableNode sizing, table objects and the algorithms dispatched by BlockNode.
pub trait ITableLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    + super::layout_object_factory_set::ITableLayoutObjectEngine
{
    fn Row(&self) -> &BlockAlgorithm;
    fn Section(&self) -> &BlockAlgorithm;
    fn InlineSize(
        &self,
        node: &TableNode,
        space: &ConstraintSpace,
        padding: &BoxStrut,
    ) -> LayoutUnit;
    fn CaptionBlockSize(&self, node: &TableNode, space: &ConstraintSpace) -> LayoutUnit;
    fn Borders<'a>(&self, node: &'a TableNode) -> &'a BoxStrut;
    fn FinalizeCell(&self, size: LayoutUnit, builder: &mut BoxFragmentBuilder);
}

// Kept: the optional fragmentation package owns repeated roots and OOF continuations.
pub trait IFragmentationEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn EmptyPage(
        &self,
        node: &BlockNode,
        space: &ConstraintSpace,
        index: u32,
        previous: &PhysicalBoxFragment,
        needs_total: &mut bool,
    ) -> *const PhysicalBoxFragment;
    fn EmptyColumn(
        &self,
        node: &BlockNode,
        space: &ConstraintSpace,
        previous: &PhysicalBoxFragment,
    ) -> *const PhysicalBoxFragment;
    fn LayoutRepeatableRoot(
        &self,
        node: &BlockNode,
        space: &ConstraintSpace,
        token: *const BlockBreakToken,
    ) -> *const LayoutResult;
    fn FinishRepeatableRoot(&self, node: &BlockNode);
}

// cpp: layoutng/internal/layout_algorithm_set.h:119-123
// Kept: OutOfFlowLayoutPart::Run, implemented in layout_algo_out_of_flow.
pub trait IOutOfFlowLayoutEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn Run(&self, builder: &mut BoxFragmentBuilder);
}

pub struct FloatShapeUpdate<'a> {
    pub node: &'a BlockNode,
    pub result: &'a LayoutResult,
    pub space: &'a ConstraintSpace,
}

// cpp: layoutng/internal/layout_algorithm_set.h:125-137
// Kept: float positioning and shape-outside operations in layout_algo_float.
pub trait IFloatLayoutEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn MarginBoxInlineSize(&self, float: *mut UnpositionedFloat) -> LayoutUnit;
    fn Position(
        &self,
        float: *mut UnpositionedFloat,
        space: *mut ExclusionSpace,
    ) -> PositionedFloat;
    fn CreateShape(
        &self,
        layout_box: &LayoutBox,
        size: LogicalSize,
        basis: LayoutUnit,
    ) -> Option<Box<dyn Shape>>;
    fn UpdateShapeOutside(&self, update: FloatShapeUpdate<'_>);
}

// Kept: LayoutReplaced::GetNaturalDimensions during intrinsic sizing.
pub trait IReplacedLayoutEngine:
    IReplacedLayoutObjectFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn NaturalSizingInfo(&self, node: &LayoutInputNode) -> PhysicalNaturalSizingInfo;
}

// Kept: math_layout_utils metrics shared by table layout and MathMLPainter.
pub trait IMathMLLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn AxisHeight(&self, style: &ComputedStyle) -> LayoutUnit;
    fn FractionRuleThickness(&self, style: &ComputedStyle) -> LayoutUnit;
    fn RadicalMetrics(&self, style: &ComputedStyle, has_index: bool) -> (LayoutUnit, LayoutUnit);
    fn TableBaseline(&self, style: &ComputedStyle, offset: LayoutUnit) -> LayoutUnit;
}

// Kept: Grid lanes shares the two recursive subgrid operations with Grid.
pub trait IGridLanesLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn BuildSizingSubtree(&self, request: *const GridLanesSizingSubtreeRequest);
    fn ConstructSubgriddedItems(
        &self,
        request: *const GridLanesSubgriddedItemsRequest,
    ) -> *mut GridItems;
}

// cpp: layoutng/internal/layout_algorithm_set.h:227-256
#[derive(Clone, Default)]
pub struct LayoutAlgorithmSet {
    pub block: Option<Arc<dyn IBlockLayoutEngine>>,
    pub inline: Option<Arc<InlineAlgorithm>>,
    pub flex: Option<Arc<dyn IFlexLayoutEngine>>,
    pub table: Option<Arc<dyn ITableLayoutEngine>>,
    pub custom: Option<Arc<BlockAlgorithm>>,
    pub mathml: Option<Arc<dyn IMathMLLayoutEngine>>,
    pub grid: Option<Arc<dyn IGridLayoutEngine>>,
    pub grid_lanes: Option<Arc<dyn IGridLanesLayoutEngine>>,
    pub replaced: Option<Arc<dyn IReplacedLayoutEngine>>,
    pub fieldset: Option<Arc<dyn IFieldsetLayoutEngine>>,
    pub frameset: Option<Arc<BlockAlgorithm>>,
    pub multicol: Option<Arc<BlockAlgorithm>>,
    pub paged: Option<Arc<BlockAlgorithm>>,
    pub fragmentation: Option<Arc<dyn IFragmentationEngine>>,
    pub out_of_flow: Option<Arc<dyn IOutOfFlowLayoutEngine>>,
    pub float: Option<Arc<dyn IFloatLayoutEngine>>,
}

impl LayoutAlgorithmSet {
    #[inline]
    pub fn RequireInline(&self) -> &InlineAlgorithm {
        self.inline.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "inline layout module is not installed",
            ))
        })
    }

    pub fn RequireTable(&self) -> &dyn ITableLayoutEngine {
        self.table.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "table layout module is not installed",
            ))
        })
    }

    pub fn RequireFragmentation(&self) -> &dyn IFragmentationEngine {
        self.fragmentation.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "fragmentation module is not installed",
            ))
        })
    }

    /// Check package ownership before a layout pass can
    /// produce samples with no package owner. Empty slots are supported: they
    /// represent capabilities that this host intentionally did not assemble.
    pub fn validate_performance_ownership(&self) {
        for (slot, entry) in [
            (
                "block",
                self.block
                    .as_deref()
                    .map(|engine| engine as &BlockAlgorithm),
            ),
            (
                "flex",
                self.flex.as_deref().map(|engine| engine as &BlockAlgorithm),
            ),
            (
                "table",
                self.table
                    .as_deref()
                    .map(|engine| engine as &BlockAlgorithm),
            ),
            ("table_row", self.table.as_deref().map(|table| table.Row())),
            ("table_section", self.table.as_deref().map(|table| table.Section())),
            ("custom", self.custom.as_deref()),
            (
                "mathml",
                self.mathml
                    .as_deref()
                    .map(|engine| engine as &BlockAlgorithm),
            ),
            (
                "grid",
                self.grid.as_deref().map(|engine| engine as &BlockAlgorithm),
            ),
            (
                "grid_lanes",
                self.grid_lanes
                    .as_deref()
                    .map(|engine| engine as &BlockAlgorithm),
            ),
            (
                "replaced",
                self.replaced
                    .as_deref()
                    .map(|engine| engine as &BlockAlgorithm),
            ),
            (
                "fieldset",
                self.fieldset.as_deref().map(|engine| engine as &BlockAlgorithm),
            ),
            ("frameset", self.frameset.as_deref()),
            ("multicol", self.multicol.as_deref()),
            ("paged", self.paged.as_deref()),
        ] {
            if let Some(engine) = entry {
                validate_performance_owner(slot, engine.PerformanceOwner(), engine.RootTraceName());
            }
        }
        if let Some(engine) = &self.inline {
            validate_performance_owner("inline", engine.PerformanceOwner(), engine.RootTraceName());
        }
        if let Some(engine) = &self.float {
            validate_performance_owner("float", engine.PerformanceOwner(), None);
        }
        if let Some(engine) = &self.out_of_flow {
            validate_performance_owner("out_of_flow", engine.PerformanceOwner(), None);
        }

        if let Some(engine) = &self.fragmentation {
            validate_performance_owner("fragmentation", engine.PerformanceOwner(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_algorithm_slots_are_explicitly_unsupported() {
        LayoutAlgorithmSet::default().validate_performance_ownership();
    }

    struct TestAlgorithm(&'static str, Option<&'static str>);

    impl<L, M> ILayoutAlgorithmEngine<L, M> for TestAlgorithm {
        fn PerformanceOwner(&self) -> &'static str {
            self.0
        }
        fn RootTraceName(&self) -> Option<&'static str> {
            self.1
        }
        fn Layout(&self, _: L) -> *const LayoutResult {
            unreachable!()
        }
        fn Measure(&self, _: M) -> MinMaxSizesResult {
            unreachable!()
        }
    }

    #[test]
    #[should_panic(expected = "non-package performance owner")]
    fn rejects_an_unattributed_algorithm_instance() {
        let mut algorithms = LayoutAlgorithmSet::default();
        algorithms.custom = Some(Arc::new(TestAlgorithm("custom", None)));
        algorithms.validate_performance_ownership();
    }

    #[test]
    #[should_panic(expected = "must be owned by package")]
    fn rejects_foreign_trace_names() {
        let mut algorithms = LayoutAlgorithmSet::default();
        algorithms.custom = Some(Arc::new(TestAlgorithm(
            "layout_algo_custom",
            Some("layout_algo_foreign_test.RootLayout"),
        )));
        algorithms.validate_performance_ownership();
    }
}

// cpp: layoutng/internal/layout_algorithm_set.h:258-259
// FullLayoutAlgorithms is defined in //src/main, outside the selected packages.
