use crate::block_break_token::BlockBreakToken;
use crate::box_fragment_builder::BoxFragmentBuilder;
use crate::break_token::BreakToken;
use crate::layout_result::LayoutResult;
use crate::offset_mapping::OffsetMapping;
use crate::physical_box_fragment::PhysicalBoxFragment;
use foundation::{LayoutUnit, WritingMode};
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::natural_sizing_info::PhysicalNaturalSizingInfo;
use std::sync::Arc;

use super::block_node::BlockNode;
use super::column_spanner_path::ColumnSpannerPath;
use super::constraint_space::ConstraintSpace;
use super::inline_node::InlineNode;
use super::layout_object_factory_set::{
    IAnonymousLayoutObjectFactory, IFieldsetLayoutEngine, IFlexLayoutEngine, IGridLayoutEngine,
    IReplacedLayoutObjectFactory,
};
use super::layout_algorithm::LayoutAlgorithmParams;
use super::layout_block::LayoutBlock;
use super::layout_block_flow::LayoutBlockFlow;
use super::layout_input_node::{LayoutInputNode, MinMaxSizesFloatInput};
use super::layout_object::LayoutObject;
use super::min_max_sizes::MinMaxSizesResult;
use super::table_node::TableNode;

// cpp: layoutng/internal/layout_algorithm_set.h:53-60
/// One package instance owns layout and intrinsic sizing. Most algorithms
/// return a fragment result. Line layout writes the borrowed LineInfo in
/// place and returns () so Inline can construct the fragment afterwards.
/// A page container measures the complete sheet and content area in one
/// pass. Other algorithms return intrinsic widths by default.
/// Calls may recurse into the same engine. Per-node state lives in the call.
// Kept: replaceable LayoutNG algorithm dispatch across package boundaries.
pub trait ILayoutAlgorithmEngine<L, M, R = *const LayoutResult, S = MinMaxSizesResult>: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn Layout(&self, params: L) -> R;
    fn Measure(&self, params: M) -> S;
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
pub type InlineAlgorithm = dyn IInlineLayoutEngine;

/// Validate both registry entries and nested algorithms owned by a package.
pub fn validate_performance_owner(slot: &str, owner: &str, root_trace: Option<&str>) {
    assert!(
        super::algorithm_entry::IsLayoutPerformanceOwner(owner),
        "LayoutNG slot {slot} has non-package performance owner {owner:?}"
    );
    if let Some(name) = root_trace {
        super::algorithm_entry::AssertPackageTraceName(owner, name);
    }
}

// Kept: the host selects one multicol engine for intrinsic sizing,
// column construction, positioned continuations and spanner invalidation.
pub trait IMulticolLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    /// Prepare the next column after in-flow layout. The positioned pass
    /// finishes the fragment synchronously while the column inputs are live.
    fn CreateEmptyColumn(
        &self,
        container: &BoxFragmentBuilder,
        previous: &PhysicalBoxFragment,
        layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const PhysicalBoxFragment,
    ) -> *const PhysicalBoxFragment;
    fn InvalidateColumnSpanners(&self, container: &mut super::layout_box::LayoutBox);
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

// The inline owner holds the paragraph context, prepares items, and builds
// fragments from each line. Block can lend the same context to successive calls.
pub trait IInlineLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>
    + IInlineFormattingEngine
    + super::layout_object_factory_set::IInlineLayoutObjectEngine
{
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
}

// Item preparation and lazy editing data belong to the same formatter.
pub trait IInlineFormattingEngine: Send + Sync {
    /// Return true after updating the text and its prepared inline items.
    /// Declining leaves both intact for LayoutText to invalidate normally.
    fn TryUpdateText(
        &self,
        _text: &mut super::layout_text::LayoutText,
        _replacement: &foundation::String,
        _diff: &super::text_diff_range::TextDiffRange,
    ) -> bool {
        false
    }

    fn PrepareLayoutIfNeeded(&self, node: &InlineNode);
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

/// Borrow the builder that owns the page sequence. Positioning consumes
/// the new page immediately and accumulates requests for a count pass.
pub struct EmptyPageParams<'a> {
    pub container: &'a BoxFragmentBuilder,
    pub index: u32,
    pub previous: &'a PhysicalBoxFragment,
    pub needs_total: &'a mut bool,
    /// Positioning lends its simplified algorithm for just this empty area.
    pub layout_area: &'a mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
}

// The same paged algorithm must handle extra pages requested by positioning.
pub trait IPagedLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn EmptyPage(&self, params: EmptyPageParams<'_>) -> *const PhysicalBoxFragment;
}

/// Table or positioning supplies the constraints. The repeater can lay
/// out the original in that space and inspect the continuation decision.
pub struct RepeatableRootParams<'a> {
    pub node: &'a BlockNode,
    pub token: Option<&'a BlockBreakToken>,
    pub(crate) space: &'a ConstraintSpace,
}

impl RepeatableRootParams<'_> {
    pub fn ShouldRepeat(&self) -> bool {
        self.space.ShouldRepeat()
    }

    pub fn LayoutOriginal(&self) -> *const LayoutResult {
        debug_assert!(!self.token.is_some_and(BlockBreakToken::IsRepeated));
        self.node.Layout(
            self.space,
            self.token.map_or(std::ptr::null(), std::ptr::from_ref),
            std::ptr::null(),
            std::ptr::null(),
        )
    }
}

// Table sections can repeat across columns even when there is no paged
// layout. Positioned roots may also be finalized separately by their caller.
pub trait IFragmentRepeaterEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn LayoutRepeatableRoot(&self, params: RepeatableRootParams<'_>) -> *const LayoutResult;
    fn FinishRepeatableRoot(&self, node: &BlockNode);
}

// Kept: LayoutReplaced::GetNaturalDimensions during intrinsic sizing.
pub trait IReplacedLayoutEngine:
    IReplacedLayoutObjectFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    fn NaturalSizingInfo(&self, node: &LayoutInputNode) -> PhysicalNaturalSizingInfo;
}

// Kept: math_layout_utils metrics shared by table layout and MathMLPainter.
/// Named blocks may use MathMLBlockFlow for token content. Anonymous
/// blocks always use the MathMLBlock class.
pub trait IMathMLLayoutEngine:
    IAnonymousLayoutObjectFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    /// Block insertion normally uses the direct children. A math engine
    /// can group them in an anonymous row before measurement and layout.
    fn AddChild(
        &self,
        parent: &mut LayoutBlock,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        parent.AddChildBase(child, before);
    }

    /// Called after the normal block style update when math-style changed.
    fn NeedsLayoutOnMathStyleChange(&self, _block: &LayoutBlock) -> bool {
        false
    }

    fn AxisHeight(&self, style: &ComputedStyle) -> LayoutUnit;
    fn FractionRuleThickness(&self, style: &ComputedStyle) -> LayoutUnit;
    fn RadicalMetrics(&self, style: &ComputedStyle, has_index: bool) -> (LayoutUnit, LayoutUnit);
    fn TableBaseline(&self, style: &ComputedStyle, offset: LayoutUnit) -> LayoutUnit;
}

/// Both constructors return a LayoutBlock with the GridLanes runtime class.
pub trait IGridLanesLayoutEngine:
    IAnonymousLayoutObjectFactory
    + for<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
{
    /// Select one overflow side on each logical axis. The box maps the
    /// result to physical sides using its own writing direction.
    fn OverflowSides(
        &self,
        style: &ComputedStyle,
    ) -> layout_geometry::geometry::box_sides::LogicalBoxSides;

    /// A host with no retained geometry leaves the computed value intact.
    fn TrackMetricsForComputedStyle(
        &self,
        _result: &LayoutResult,
        _direction: layout_style::style::grid_enums::GridTrackSizingDirection,
    ) -> Option<super::layout_object_factory_set::GridTrackMetrics> {
        None
    }

    /// Hosts without track geometry use the ordinary padding box.
    fn AdjustAnchorContainingBlock(
        &self,
        _object: &super::layout_box::LayoutBox,
        _data: crate::algorithm_data::LayoutAlgorithmData,
        padding: &layout_geometry::geometry::logical_rect::LogicalRect,
        _query: &super::layout_box::LayoutBox,
    ) -> layout_geometry::geometry::logical_rect::LogicalRect {
        *padding
    }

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
    pub multicol: Option<Arc<dyn IMulticolLayoutEngine>>,
    pub paged: Option<Arc<dyn IPagedLayoutEngine>>,
    pub repeater: Option<Arc<dyn IFragmentRepeaterEngine>>,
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

    pub fn RequireMulticol(&self) -> &(dyn IMulticolLayoutEngine + 'static) {
        self.multicol.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "multicol layout module is not installed",
            ))
        })
    }

    pub fn RequirePaged(&self) -> &(dyn IPagedLayoutEngine + 'static) {
        self.paged.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "paged layout module is not installed",
            ))
        })
    }

    pub fn RequireRepeater(&self) -> &dyn IFragmentRepeaterEngine {
        self.repeater.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "fragment repetition module is not installed",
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
            ("multicol", self.multicol.as_deref().map(|e| e as &BlockAlgorithm)),
            ("paged", self.paged.as_deref().map(|e| e as &BlockAlgorithm)),
        ] {
            if let Some(engine) = entry {
                validate_performance_owner(slot, engine.PerformanceOwner(), engine.RootTraceName());
            }
        }
        if let Some(engine) = &self.inline {
            validate_performance_owner("inline", engine.PerformanceOwner(), engine.RootTraceName());
        }

        if let Some(engine) = &self.repeater {
            validate_performance_owner("repeater", engine.PerformanceOwner(), None);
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
