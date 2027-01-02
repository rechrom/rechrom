#![allow(non_snake_case)]

//! Public Layout facade.
//!
//! `layout` is the only Layout package other engines depend on, as `paint`
//! is for `prepaint`/`paint_*`. It owns no algorithm: [`LayoutEngine`] wraps
//! the core engine of the base crate `layout_base` and
//! forwards a chosen set of methods, and the modules below re-export the
//! Layout values that crossing code names. The core engine's remaining
//! methods and base's `internal` module stay private to Layout.
//!
//! # Module scheme
//!
//! Items live at `layout::<topic>::<Item>`; the topic names the boundary role,
//! not the source package that defines the item. Every item is listed
//! explicitly with the consumers that read it; an item nobody outside Layout
//! names is not re-exported.
//!
//! | Module | Contents |
//! |---|---|
//! | crate root | [`LayoutEngine`], [`LayoutRegistry`], [`CreateLayoutRegistry`], [`LayoutOptions`] |
//! | [`registry`] | the [`LayoutRegistry`] that Layout packages register their algorithms and factories into |
//! | [`mutation`] | tree edits (`LayoutTreeUpdate`), frame inputs (`FrameUpdate`) and scroll commands (`ScrollUpdate`) |
//! | [`lifecycle`] | lifecycle results and errors (`LayoutEngineError`, `ScrollLayoutUpdate`, `ScrollLayoutResult`, `ScrollLayoutFallback`, `LayoutUpdateKind`) |
//! | [`result`] | what Layout produces for Paint and Interaction: the retained `LayoutResultHandle`, the resident fragment tree, its cursors and borrowed `LayoutOutput`, and the fragment-local Paint sidecars |
//! | [`queries`] | the borrowed query views (`event_registry`, `form_control`, `hit_test`, `paint_layer`, `pointer`, `resource`, `scroll`, `selection`) and the handles and sources they lend |
//! | [`values`] | plain values crossing in either direction: DOM/Style-projected inputs, paint-input schema, editing positions and selection state, scroll values |
//! | [`object`] | resident LayoutObject-side types that Chromium code outside `core/layout` reads directly, each with its citation |
//! | `testing` | hidden: Layout internals for `#[cfg(test)]` code and integration tests only |

mod engine_lifecycle;
mod frame_update;
mod fragment_tree;
mod engine;
// The `Query()` door's borrowed view, published as `queries::LayoutQuery`.
mod query;
// Borrowed per-family query views on [`LayoutEngine`] and the command values
// their families send through `LayoutMutation`; public as `queries::<family>`.
mod views {
    pub mod event_registry;
    pub mod form_control;
    pub mod hit_test;
    pub mod paint_layer;
    pub mod pointer;
    pub mod resource;
    pub mod scroll;
    pub mod selection;
}

pub use engine::LayoutEngine;
pub use layout_base::layout_registry::LayoutRegistry;

/// The registry Layout packages register algorithms and LayoutObject
/// factories into.
pub mod registry {
    pub use layout_base::layout_engine::{
        FragmentainerPass, LayoutRead, LayoutWrite,
        ILayoutPointerEngine,
        ILayoutSelectionEngine,
        ILayoutScrollEngine, IScrollMarkerEngine, IScrollTimelineEngine,
        ILayoutIntersectionEngine,
    };
    pub use intersection_geometry::LayoutIntersectionEngine;
    pub use pointer_queries::LayoutPointerEngine;
    pub use selection_queries::LayoutSelectionEngine;
    pub use scroll_queries::{LayoutScrollEngine, ScrollMarkerEngine, ScrollTimelineEngine};
    pub use layout_paint::{
        LayoutPaintEngine, LayoutPublicationEngine, RetainedPaintEngine, ScrollPaintPropertyEngine,
    };
    pub use layout_base::layout_engine::{
        ILayoutPaintEngine, LayoutPaintPass,
        ILayoutPublicationEngine, LayoutPublication,
        AnimatedPaintInputs, IRetainedPaintEngine, RetainedPaintInputs,
        IScrollPaintPropertyEngine, ScrollPaintMode, ScrollPaintUpdate,
    };
    pub use layout_base::internal::{
        layout_algorithm::LayoutAlgorithmParams,
        exclusions::exclusion_space::ExclusionSpace,
        layout_algorithm_set::{
            BlockAlgorithm, BlockLayoutParams, BlockMeasureParams, EmptyPageParams, RepeatableRootParams,
            ILayoutAlgorithmEngine, IMulticolLayoutEngine,
            IInlineContainer, InlineChildLayoutContext, ParagraphScale,
            IBlockLayoutEngine, IInlineLayoutEngine, IInlineFormattingEngine, ITableLayoutEngine, IReplacedLayoutEngine,
            IGridLanesLayoutEngine, IMathMLLayoutEngine, IFragmentRepeaterEngine, IPagedLayoutEngine,
            InlineAlgorithm, InlineLayoutParams, InlineMeasureParams, LayoutAlgorithmSet,
        },
        block_node::BlockNode, constraint_space::ConstraintSpace,
        inline_node::InlineNode, layout_block_flow::LayoutBlockFlow,
        layout_input::LiveNode, layout_input_node::LayoutInputNode, table_node::TableNode,
        layout_box_model_object::LayoutBoxModelObject, layout_input::{SvgShapeData, SvgImagePaintData},
        layout_object_builder::{LayoutObjectTree, PaintInputUpdate, PaintResourceFacts},
        svg_character_data::SvgCharacterData,
        svg_inline_node_data::{SvgInlineNodeData, SvgTextContentRange},
        svg_layout_info::{SVGLayoutInfo, SVGLayoutResult},
        svg_text_attributes_request::{SvgTextAttributesBuildRequest, SvgTextAttributesBuildResult},
        svg_layout_engine::{
            ISvgGeometry, ISvgLayoutEngine, ISvgResourceQueries, ISvgShape, SvgPaintGeometry,
            SvgRootSizingInfo, SvgTextLayoutInput,
        },
        layout_box::LayoutBox,
        positioned_float::PositionedFloat,
        shapes::shape::Shape,
        unpositioned_float::UnpositionedFloat,
        layout_block::LayoutBlock,
        layout_input_node::MinMaxSizesFloatInput,
        layout_object::{BoxQuadType, LayoutObject, StyleChangeContext},
        layout_object_child_list::LayoutObjectChildList,
        map_coordinates_flags::MapCoordinatesFlags,
        layout_object_factory_set::{
            AnonymousLayoutBlockFactory, IAnonymousLayoutBlockFactory, ILayoutObjectFactory,
            IAnonymousLayoutObjectFactory, ICustomLayoutObjectEngine,
            IFieldsetLayoutEngine, IFlexLayoutEngine, IGridLayoutEngine, GridBaselineMargin,
            GridSubgridItemMetrics,
            GridSubgridItemsRequest, GridSubgridLayoutRequest, GridTrackMetrics, IInnerEditorLayout,
            ColumnBalancing, IInlineLayoutObjectEngine, IOutOfFlowLayoutEngine, ISvgLayoutTree, ITableLayoutObjectEngine,
            TextFragmentSelectionFacts,
            IFormLayoutEngine, IListLayoutEngine, OutsideMarkerPlacement,
            IReplacedLayoutObjectFactory, ReplacedImageResourceFacts,
            CounterCreation, LayoutObjectCreation, LayoutObjectFactory, LayoutObjectFactorySet,
        },
        min_max_sizes::MinMaxSizesResult,
    };
    pub use layout_base::internal::{layout_text::LayoutText, svg_resource_hooks::ISvgResources};
    pub use layout_base::internal::text_diff_range::TextDiffRange;
    pub use layout_style::style::grid_enums::GridTrackSizingDirection;
    pub use layout_base::inline_cursor::InlineCursor;
    pub use layout_base::layout_quote::{LayoutQuote, QuoteType};
    pub use layout_style::style::computed_style::ComputedStyleBuilder;
    pub use layout_base::physical_fragment::PhysicalFragment;
    pub use layout_base::fragment_items_builder::{
        AddPreviousItemsResult, FragmentItemWithOffset, FragmentItemsBuilder,
    };
    pub use layout_algo_svg::{
        ISvgShapePathEngine, ISvgTextAttributesEngine, ISvgTextLayoutEngine,
        SvgLayoutEngine, SvgTextAttributesEngine, SvgTextLayoutEngine,
    };
    pub use layout_base::{block_break_token::BlockBreakToken, offset_mapping::OffsetMapping, physical_box_fragment::PhysicalBoxFragment};
    pub use layout_geometry::geometry::box_sides::LogicalBoxSides;
    pub use layout_geometry::geometry::box_strut::{BoxStrut, PhysicalBoxStrut};
    pub use layout_style::style::style_difference::StyleDifference;
    pub use layout_style::style::natural_sizing_info::PhysicalNaturalSizingInfo;
    pub use layout_base::box_fragment_builder::BoxFragmentBuilder;
    pub use layout_geometry::geometry::logical_rect::LogicalRect;
    pub use layout_geometry::geometry::logical_size::LogicalSize;
    pub use foundation::LayoutUnit;
    pub use layout_base::algorithm_data::{
        ILayoutAlgorithmData, LayoutAlgorithmData, SimplifiedLayoutReuse,
    };
    pub use layout_base::layout_result::LayoutResult;
    pub use layout_style::style::computed_style::ComputedStyle;
    pub use layout_geometry::{
        LayoutGeometry,
        shape_coverage::{CoverageError, CoverageTarget, IShapeCoverageEngine},
        shape_path_measure::{IPathMeasure, IPathMeasureEngine, PathMeasureEngine},
    };
    pub use layout_base::layout_registry::LayoutRegistry;
    pub use block_layout::{BlockFlowEngine, BlockLayoutEngine, Register as RegisterBlock};
    pub use fragment_repeater::FragmentRepeaterEngine;
    pub use multicol_layout::{ColumnContentEngine, MulticolLayoutEngine, Register as RegisterMulticol};
    pub use paged_layout::{
        PageAreaEngine, PageContainerAlgorithm, PageContainerEngine, PageContainerLayoutParams,
        PageContainerMeasureParams, PageContent, PageCounters, PageGeometry, PagedLayoutEngine,
    };
    pub use flex_layout::{Register as RegisterFlex, FlexLayoutEngine};
    pub use grid_lanes_layout::GridLanesLayoutEngine;
    pub use grid_layout::{Register as RegisterGrid, GridLayoutEngine};
    pub use mathml_layout::MathMLLayoutEngine;
    pub use table_layout::{Register as RegisterTable, TableLayoutEngine, TableRowEngine, TableSectionEngine};
    pub use float_placement::{
        FloatPlacementEngine, FloatShapeUpdate, IFloatPlacementEngine, IShapeOutsideEngine,
        Register as RegisterFloat, ShapeOutsideEngine,
    };
    pub use form_controls::{FormLayoutEngine, Register as RegisterForms};
    pub use fieldset_layout::{FieldsetLayoutEngine, Register as RegisterFieldset};
    pub use replaced_layout::{Register as RegisterReplaced, ReplacedLayoutEngine};
    pub use list_markers::{ListLayoutEngine, Register as RegisterList};

    #[cfg(feature = "inline_layout")]
    pub use inline_layout::{ILineLayoutEngine, InlineFormattingEngine, InlineLayoutEngine, LineLayoutEngine, LineLayoutParams};

    pub fn RegisterGridLanes(
        registry: &mut LayoutRegistry,
        engine: std::sync::Arc<dyn IGridLanesLayoutEngine>,
    ) {
        registry.objects.grid_lanes = Some(engine.clone());
        registry.algorithms.grid_lanes = Some(engine);
    }

    pub fn RegisterMathML(
        registry: &mut LayoutRegistry,
        engine: std::sync::Arc<dyn IMathMLLayoutEngine>,
    ) {
        registry.objects.mathml = Some(engine.clone());
        registry.algorithms.mathml = Some(engine);
    }

    /// Store two views of the same inline engine, including in a host
    /// built without the default implementation.
    pub fn RegisterInline(
        registry: &mut LayoutRegistry,
        engine: std::sync::Arc<dyn IInlineLayoutEngine>,
    ) {
        registry.objects.inline = Some(engine.clone());
        registry.algorithms.inline = Some(engine);
    }

    #[cfg(feature = "inline_layout")]
    pub use out_of_flow::{
        OutOfFlowLayoutEngine, SimplifiedOofAlgorithm, SimplifiedOofEngine,
        SimplifiedOofLayoutParams, SimplifiedOofWork,
    };

    /// Install a positioning service independently of the bundled Inline engine.
    pub fn RegisterOutOfFlow(
        registry: &mut LayoutRegistry,
        engine: std::sync::Arc<dyn IOutOfFlowLayoutEngine>,
    ) {
        registry.objects.out_of_flow = Some(engine);
    }
}

/// Inputs to `UpdateTree`, `UpdateFrame` and `UpdateScroll`.
pub mod mutation {
    pub use crate::frame_update::{FrameUpdate, ScrollIntoView, ScrollResult, ScrollUpdate, ScrollbarUpdate};
    // Read by browser and browser tests, dom (the LayoutTreeBuilder
    // transaction), interaction_editing and interaction_focus (scroll and
    // selection commands).
    pub use layout_base::layout_engine::{
        LayoutMutation, LayoutTreeBuilder, LayoutTreeUpdate, ScrollMutation,
    };
    // Read by browser (pointer family commands).
    pub use layout_base::engine::pointer::pointer_scroll_controls::PointerMutation;
    // Read by browser: the custom scrollbar part-style requests
    // (`LayoutQuery::PendingCustomScrollbarStyleRequests`) it answers with
    // `LayoutMutation::CustomScrollbarStyles` (custom_scrollbar.cc:137-288).
    pub use layout_base::engine::scroll::custom_scrollbar_style::{
        CustomScrollbarSlot, CustomScrollbarStyleRequest, CUSTOM_SCROLLBAR_PARTS,
    };
}

/// Lifecycle results and errors.
pub mod lifecycle {
    pub use crate::engine_lifecycle::ILayoutEngine;
    pub use crate::fragment_tree::{PaintInputScope, WithChildPaintInputs, WithNativeFragments};
    // Layout results and paginated document scope. Read by browser, dom,
    // document_image and tests.
    pub use crate::engine::LayoutUpdateResult;
    pub use layout_base::layout_engine::document_lease::WithPageStyles;
    // Read by browser.
    pub use layout_base::layout_boundary_support::LayoutUpdateKind;
    // Read by browser and document_image.
    pub use layout_base::layout_engine::{
        LayoutEngineError, PrePaintInputUpdate, ScrollLayoutFallback, ScrollLayoutResult,
        ScrollLayoutUpdate,
    };
    // The Document the doors take, and the lease Paint's Update and the
    // synchronous readers over `Query` / `Fragments` open so
    // LayoutObject::GetNode reads the live node (Blink's GetNode on the
    // document's sequence). Read by paint, browser and document_image.
    pub use layout_base::layout_engine::{
        DocumentLease, HasDocumentLease, HeldDocumentLease, LayoutDocument,
    };
    // The leased Document's lifecycle states. Read by paint, which advances
    // the Document through PrePaint and Paint itself
    // (LocalFrameView::RunPrePaintLifecyclePhase / RunPaintLifecyclePhase).
    pub use layout_base::layout_engine::{DocumentLifecycle, LifecycleState};
}

/// What Layout produces for Paint and Interaction (boundary 4 and the
/// fragment queries): the retained source result, the resident fragment tree
/// and the borrowed cursors that walk it, and the fragment-local Paint
/// sidecars those cursors lend out. Nothing here copies the tree.
pub mod result {
    pub use layout_style::style::{
        computed_grid_track_list::UsedGridTracks, grid_enums::GridTrackSizingDirection,
    };
    pub use crate::fragment_tree::FragmentTree;
    pub use layout_base::layout_engine::{FragmentFacts, FragmentId, FragmentPaintAccess, FragmentWalk, PaintFragmentChildren};
    pub use layout_base::internal::layout_algorithm_set::LayoutAlgorithmSet;
    pub use layout_base::internal::layout_object_factory_set::LayoutObjectFactorySet;
    pub use layout_base::internal::layout_object_builder::LayoutObjectTree;
    pub use layout_base::layout_engine::LayoutGeometry;
    pub use layout_base::boundary_types::PrePaintSlot;
    // Fragment walkers the interaction hit-test core reads directly
    // (core/layout/hit_testing over PhysicalFragment and InlineCursor).
    pub use layout_base::inline_cursor::{InlineBackwardCursor, InlineCursor};
    pub use layout_base::layout_engine::{
        NativeHitTestCursor, NativeHitTestInlineItem, NativeHitTestTarget,
    };
    pub use layout_base::physical_fragment::PhysicalFragment;
    pub use layout_base::fragment_tree::FragmentPaintRect;
    // The retained result and its resident fragments. Read by browser (Page
    // and persistent layout), paint_painter_box, paint and prepaint.
    pub use layout_base::fragment_item::FragmentItem;
    pub use layout_base::layout_result::LayoutResult;
    pub use layout_base::physical_box_fragment::PhysicalBoxFragment;
    // Boundary 4: the published paint output, its fragment cursor, the lease
    // that keeps borrowed fragments alive, the LayoutObject identity Paint
    // keys display-item clients by, and the receipt Paint hands back. Read by
    // browser, paint, paint_walk, prepaint and the painter families.
    // Borrowed `LayoutOutput` and its cursors: read by browser and every
    // interaction package (hit testing, editing, focus, cursor selection).
    // Query results read by browser and webapi through the Page.
    pub use layout_base::layout_engine::{
        ContainerQuerySizeSnapshot, EditingTextRunCursor, FragmentCursor,
        LayoutFocusNavigationFacts, LayoutMetric, LayoutNode, LayoutOutput, LayoutPaintOutput,
        LayoutRect, NativeIntersectionFrames, NativeIntersectionRoot,
        PaintFragmentCursor, PaintFragmentLease, PaintFragmentView, PaintLayoutObjectIdentity,
        PrintPageContent, PrintPageDescription, TableFocusgroupCursor,
    };
    // Fragment views and fragment-local Paint sidecars. Read by browser,
    // paint, paint_walk, prepaint, the painter families and rechrom_app.
    pub use layout_base::fragment_tree::{
        BackgroundPaintLocation, CanvasBackgroundPaintView,
        FieldsetPaintData, FormControlPaintData, InnerSpinButtonArrowTheme,
        FragmentBoxSides, FragmentKind, FragmentPaintData, GapRule, GapRulePaintData, GapRuleSide,
        LayoutResultHandle, PageBackgroundPaintData,
        PageContainerBackgroundPaintData, PaintResources, PrePaintSourceObject, PreviousBoxGeometry,
        ReplacedContentPaintData, ResidentPaintSourceScope, ScrollbarPaintAxis,
        ScrollbarPaintData, ScrollContainerPaintData, ScrollSnapAxisPaintData,
        ScrollSnapStrictnessPaintData, SelfOutlinePaintData, StickyPositionPaintData,
        DocumentStyleResources, SvgTextDecorationSource, SvgTextPaintData, SvgViewportGeometry,
        TextCombineEmphasisPaintData,
        TextCombinePaintData,
    };
    // Borrowed painter views: HighlightStyleUtils::HighlightPaintingStyle for
    // ::selection (core/highlight/highlight_style_utils.cc) and the
    // overflow controls ScrollableAreaPainter reads off the box's
    // PaintLayerScrollableArea (core/paint/scrollable_area_painter.cc). Read
    // by paint_painter_box.
    pub use layout_base::fragment_tree::{
        OverflowControlsPaintView, SelectionPaintingStyle,
    };
    // Read by prepaint (paint-resource invalidation).
    pub use layout_base::fragment_tree::paint_resource_usage::{
        SamePaintResourcesFor, RESOURCE_USAGE_FOR_ROOT_PREPAINT, RESOURCE_USAGE_WITHOUT_IMAGE_CLIENTS,
    };
    // Layout-computed paint data Chromium's painters read off the painted
    // fragment's rare data, borrowed through PaintFragmentCursor
    // (TableCollapsedBorders, TableCollapsedBordersGeometry,
    // TableColumnGeometries, GetMathMLPaintInfo, GetFrameSetLayoutData;
    // core/paint/table_painters.cc, mathml_painter.cc, frame_set_painter.cc),
    // and the MathML metrics MathMLPainter computes from the fragment's style
    // at paint time (core/layout/mathml/math_layout_utils.h). Read by the
    // painter families.
    pub use layout_base::internal::frame_set_layout_data::FrameSetLayoutData;
    pub use layout_base::internal::mathml_paint_info::MathMLPaintInfo;
    pub use layout_base::internal::table_borders::TableBorders;
    pub use layout_base::internal::table_fragment_data::{
        CollapsedTableBordersGeometry, GCedTableColumnGeometries, TableColumnGeometry,
    };
    // The operator text MathMLPainter::PaintStretchyOrLargeOperator draws
    // from the MathMLPaintInfo shape result (mathml_painter.cc:34-49). Read
    // by paint_painter_mathml.
    pub use layout_base::layout_engine::MathMLOperatorGlyphRuns;
    // The break-token helpers TablePainter::PaintCollapsedBorders reads to
    // skip collapsed borders at a fragmented row (table_painters.cc:490-513,
    // IsStartRowFragmented / IsEndRowFragmented). Read by
    // paint_painter_table.
    pub use layout_base::block_break_token::BlockBreakToken;
    pub use layout_base::internal::fragmentation_utils::{FindPreviousBreakToken, IsBreakInside};
    // A LayoutObject's selection state as painters and selection bounds
    // recording read it (core/layout/selection_state.h:13-33). Read by
    // paint_painter_base and paint_painter_box.
    pub use layout_base::internal::selection_state::SelectionState;
    // Paint-owned sources compiled in layout_base. Read by paint_painter_base,
    // paint_painter_box and paint_painter_inline.
    pub use layout_base::line_relative_rect;
    pub use layout_base::text_decoration_info::{
        CurrentSpellingGrammarLineStyle, CurrentSpellingGrammarThickness,
    };
}

/// Borrowed query views over the live engine, one per family, and the
/// LayoutObject-backed handles and sources they lend.
pub mod queries {
    // The `Query()` door view. Read by browser, interaction and webapi.
    pub use crate::query::{LayoutQueries, LayoutQuery, LayoutQueryRequest};
    pub use layout_base::engine::scroll::page_scale_geometry::NativePageScaleGeometry;
    pub use layout_base::engine::scroll::scroll_source::NativeCompositorScrollArea;
    pub use layout_base::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal;
    pub use paint_input_types::paint_resources::CanvasPaintResource;
    pub use crate::views::{
        event_registry, form_control, hit_test, paint_layer, pointer, resource, scroll, selection,
    };
    // Handles and sources the `scroll` view lends. Read by browser,
    // interaction, interaction_editing, interaction_event_handling and
    // interaction_scrolling.
    pub use layout_base::engine::scroll::autoscroll_source::{
        LayoutAutoscrollController, NativeAutoscrollLayout, NativeAutoscrollSource,
        NativeLogicalScrollArea, NativeLogicalScrollingArea,
    };
    pub use layout_base::engine::scroll::user_scroll_source::NativeUserScrollSource;
    pub use layout_base::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableArea;
    pub use layout_base::layout_engine::SuppressScrollAnchorScope;
    // Handles the `pointer` view lends. Read by browser, interaction,
    // interaction_event_dispatch and interaction_event_handling.
    pub use layout_base::engine::pointer::mouse_coordinates::{
        NativeMouseCoordinateLayout, NativeRegisteredScrollableArea,
    };
    pub use layout_base::engine::pointer::pointer_scroll_controls::NativePointerResizeArea;
}

/// Plain values crossing the boundary in either direction.
pub mod values {
    pub use scroll_snap::scroll_source_type::ScrollSourceType;
    // DOM and Style projected inputs. Read by browser, document,
    // document_image, document_resources, dom, interaction, paint, prepaint,
    // the painter families, rechrom_app and tests.
    pub use layout_base::internal::layout_input::{
        BaseBackgroundFacts, BoxDecorationBreak, CompatibilityMode, ContentLockState,
        Display, DocumentImageContainer, DocumentRole, EmbeddedContentKind,
        FloatSide, FocusedImageMapArea, FontFace, FontFallbackRole, FontUnicodeRange, FrameEnvironment,
        FontVariation, FrameDimension, FrameDimensionType, ImageMapAreaShape, ListStyleType,
        MathTokenKind, MediaChildKind, NodeKind, Offset, Overflow, OverscrollType, PaintImage,
        PaintPathCommand, PaintPathVerb, Position, PrintParams, PrintScalingOption, Size, SvgLengthAdjust, SvgMarkerData,
        SvgMarkerOrient, SvgShapeData, SvgShapeGeometry, SvgTextPathData, SvgUseData,
        SvgViewBoxData, SvgViewportData, SvgViewportLength, TextAreaSizing, TextFieldSizing,
        TrackedElementFrameToken, TrackedElementRelativeRect, TrackedElementSubRect,
        TrackedElementSubRectType, TransformMatrix, VideoLayoutState, ViewportGeometry, WhiteSpace,
    };
    // Read by browser, document_image, dom, rechrom_app and tests.
    pub use layout_base::internal::layout_input_types::{
        Color, ControlThemeMetrics, IntSize, ScrollbarArrowIconTypeface, ScrollbarArrowPart,
        ScrollbarColors, ScrollbarPartState, ScrollbarThemeMetrics,
    };
    // Read by dom (LayoutTreeBuilder style and resource bindings).
    pub use layout_style_paint::style_paint_values::{ComputeGeneratedImageShader, StyleColor};
    pub use layout_base::internal::form_control_types::FormControlType;
    pub use layout_base::style_projection::{ProjectListMarkerImage, StyleResourceBindings};
    // Read by browser (fragmentation in layout tests).
    pub use layout_base::internal::constraint_space::FragmentationType;
    pub use layout_base::internal::constraint_space_builder::ConstraintSpaceBuilder;
    // Read by browser tests.
    pub use layout_base::internal::loader::fetch::resource_priority::VisibilityStatus;

    // Paint-input schema. Read by paint_painter_base, paint_painter_box,
    // paint_painter_forms, dom, interaction_event_handling (ECursor) and tests.
    pub use layout_base::internal::background_bleed_avoidance::{
        BackgroundBleedAvoidance, BleedAvoidanceIsClipping,
    };
    pub use layout_base::internal::paint_input::{
        ClipPathPaint, ECursor, PaintShader, PaintShaderKind, PaintSpreadMethod, SvgBlendMode,
        SvgClipGeometry, SvgClipLength, SvgClipPathChild, SvgClipPathGraph, SvgClipPathUnits,
        SvgClipText, SvgClipTextAnchor, SvgClipTextPath, SvgClipTransform,
        SvgClipTransformStep, SvgColorMatrixType, SvgCompositeOperator, SvgFilterChannel,
        SvgFilterEdgeMode, SvgFilterGraph, SvgFilterInput, SvgFilterLength, SvgFilterPrimitive,
        SvgFilterPrimitiveKind, SvgFilterRegion, SvgFilterUnits, SvgLightingType, SvgLightSource,
        SvgMaskGraph, SvgMaskReference, SvgMeetOrSlice, SvgMorphologyOperator,
        SvgPaintServer, SvgPatternCommand, SvgPreserveAspectRatio, SvgPreserveAspectRatioAlign,
        SvgStrokeLineCap, SvgTransferFunction, SvgTurbulenceType,
    };

    // Editing positions, selection and caret state. Read by browser, dom,
    // interaction, interaction_editing, interaction_event_handling and
    // paint_painter_base.
    pub use layout_base::{
        EditingNodeFacts, EditingPosition, EditingPositionAnchorType, EditingPositionOptions,
        EditingPositionWithAffinity, EditingTextAffinity,
    };
    pub use layout_base::caret::geometry::LocalCaretRect;
    pub use layout_base::caret::{CaretPaintState, TextCaret};
    pub use layout_base::editing_state::{
        DocumentCompositionMarker, DocumentSelection, DocumentSelectionPosition, DOMSelection, EditingPaintState,
        CaretUpdate, EditingMutation, EditingOutput, LayoutEditingState, Selection, SelectionMutation, SelectionState, TextControlSelectionPaintState,
    };
    pub use layout_base::layout_engine::{
        EditingBidiRangeAdjustment, EditingInlineContentsBlockIdentity, EditingLinePositionResult,
        EditingTextIteratorBehavior, VisualCaretMoveDirection,
    };
    pub use layout_base::layout_selection::LayoutSelectionRange;

    pub use crate::views::scroll::PendingScrollUpdate;

    // Scroll and scrollbar values. Read by browser, interaction,
    // interaction_event_handling, interaction_focus and interaction_scrolling.
    pub use layout_base::engine::pointer::pointer_scroll_controls::NativeScrollbarInteraction;
    pub use layout_base::engine::scroll::autoscroll_source::{
        NativeAutoscrollSearch, NativeLogicalScrollBoxFacts, NativeLogicalScrollNodeFacts,
    };
    pub use layout_base::engine::scroll::scroll_source::{
        NativeLayoutSnapPlan, NativeScrollBubble, NativeScrollFrameGeometry,
        NativeScrollMarkerScroller, NativeScrollResult, NativeScrollTimelineOffsets, NativeViewTimelineOffsets,
        NativeSnapAnimationState, ScrollAlignment, ScrollAlignmentBehavior, ScrollIntoViewOptions,
        ScrollIntoViewParams, ScrollLogicalPosition,
    };
    pub use layout_base::engine::scroll::user_scroll_source::{
        NativeScrollCompletionMode, NativeScrollConsumption, NativeScrollFinishedPlan,
        NativeUserScrollAnimationRequest, NativeUserScrollAnimationState, NativeUserScrollAreaFacts,
        NativeUserScrollGranularity, NativeUserScrollPlan,
    };
    pub use layout_base::internal::layout_scrollable_area::{
        NativeScrollbarActivity, NativeScrollbarActivityKind, NativeUserSnapScrollKind,
        OverflowControlHit, ResizerHitTestType,
    };
    pub use layout_base::internal::scrollbar_orientation::ScrollbarOrientation;
    pub use layout_base::internal::scrollbar_part::ScrollbarPart;
}

/// Resident LayoutObject-side types that Chromium code outside `core/layout`
/// reads directly. Each item cites the reader.
pub mod object {
    // Chromium's LayoutTreeBuilder (core/dom/layout_tree_builder.h,
    // dom_to_layout/layout_object_tree_builder.cc) holds the parent
    // LayoutObject* it attaches under and checks its class
    // (LayoutSVGInline::IsChildAllowed). Read by dom's builder inside the
    // boundary-3 `LayoutTreeUpdate` transaction. PrePaint and hit testing
    // read `object_`'s type and style facts directly
    // (core/paint/paint_property_tree_builder.cc, pre_paint_tree_walk.cc,
    // box_fragment_painter.cc NodeAtPoint), lent by
    // `FragmentPaintData::GetLayoutObject`; read by prepaint and
    // interaction_hit_testing.
    pub use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
    // PrePaint reads `object_` and `To<LayoutBox>(object_)` directly
    // (core/paint/paint_property_tree_builder.cc, e.g. :1180-1185
    // IsFixedToView / NeedsAnchorPositionScrollAdjustment;
    // pre_paint_tree_walk.cc; compositing_reason_finder.cc), lent by
    // `FragmentPaintData::GetLayoutObject`. Read by prepaint and
    // interaction_hit_testing.
    pub use layout_base::internal::layout_box::LayoutBox;
    // PaintPropertyTreeBuilder resolves the motion-path offset matrix with
    // `style.ApplyTransform(matrix, &box, ComputeReferenceBox(box), ...)`
    // (core/paint/paint_property_tree_builder.cc UpdateOffset,
    // core/layout/transform_utils.h ComputeReferenceBox). Read by prepaint.
    pub use layout_base::internal::transform_utils::ComputeReferenceBoxForLayoutBox;
    // PaintInvalidator::UpdateLayoutShiftTracking reads `To<LayoutText>`
    // (LogicalStartingPointAndHeight, Previous/SetPreviousLogicalStartingPoint)
    // and `DynamicTo<LayoutBlockFlow>` (IsFragmentationContextRoot,
    // ChildrenInline) of the visited object (core/paint/
    // paint_invalidator.cc:77-205). Read by prepaint.
    pub use layout_base::internal::layout_block_flow::LayoutBlockFlow;
    pub use layout_base::internal::layout_text::LayoutText;
    // EventHandler reads the hit layer's PaintLayerScrollableArea for the
    // resize control (core/input/event_handler.cc:540-542, 978-979). Read by
    // interaction_event_handling.
    pub use layout_base::internal::layout_scrollable_area::PaintLayerScrollableArea;
    // EventHandler keeps `last_scrollbar_under_mouse_` and forwards mouse
    // events to it (core/input/event_handler.cc:1118-1139, 1304-1306). Read
    // by browser, interaction and interaction_event_handling.
    pub use layout_base::internal::scrollbar::Scrollbar;
    // Painters branch on LayoutObject::IsLayoutTextCombine
    // (core/paint/text_fragment_painter.cc, box_fragment_painter.cc). Read by
    // paint_painter_box, paint_painter_inline, paint_painter_replaced and
    // paint_painter_svg.
    pub use layout_base::internal::layout_text_combine::layout_text_combine_members::DispatchIsLayoutTextCombine;
    // HTMLCanvasPainter and VideoPainter take the LayoutReplaced /
    // LayoutVideo and read ReplacedContentRect, DrawsBackgroundOntoContentLayer
    // and the video display mode (core/paint/html_canvas_painter.cc:34-79,
    // video_painter.cc:20-99), lent by PaintFragmentCursor::GetLayoutReplaced
    // / GetLayoutVideo. Read by paint_painter_replaced.
    pub use layout_base::internal::layout_replaced::{LayoutReplaced, LayoutVideo, VideoDisplayMode};
    // Text decoration painting reads LayoutTheme's platform spelling/grammar
    // marker colours (core/paint/text_decoration_info.cc:637-656); this
    // stateless colour theme is the only LayoutTheme surface Paint names.
    // Read by paint_painter_inline.
    pub use layout_base::internal::layout_theme::LayoutTheme;
}

/// Layout internals for test fixtures and diagnostics only.
///
/// `#[cfg(test)]` code and integration tests (`crates/*/tests`) that build or
/// inspect the resident LayoutObject tree directly name these items here.
/// Production code must not use this module: it reaches Layout through
/// [`LayoutEngine`], the topic modules and the [`queries`] views.
#[doc(hidden)]
pub mod testing {
    pub fn ResidentLayoutTree(
        query: crate::queries::LayoutQuery<'_>,
    ) -> Option<&layout_base::internal::layout_object_builder::LayoutObjectTree> {
        query.native?.engine.GetLayoutTree()
    }

    pub use grid_layout::LayoutGrid;
    // The base boundary steps of one layout pass, for fixtures that lay out
    // a subtree by hand.
    pub use layout_base::internal::boundary::input::PrepareConstraints;
    // Layout's own frame state, which those hand-run boundary steps borrow;
    // production code never names it (it reaches Layout through the doors).
    pub use layout_base::internal::layout_input::{FrameLayoutState, StyleResourceData};
    pub use layout_base::internal::boundary::layout_boundary::{
        LayoutEnvironment, PrepareLayoutObjectTree,
    };
    pub use layout_base::layout_engine::PublishLayoutResult;
    pub use layout_base::layout_boundary_support::LayoutBoundaryCache;
    pub use layout_base::internal::block_node::BlockNode;
    pub use layout_base::internal::hit_test_phase::HitTestPhase;
    pub use layout_base::internal::layout_block_flow::LayoutBlockFlow;
    pub use layout_base::internal::layout_box::LayoutBox;
    pub use layout_base::internal::layout_box_model_object::LayoutBoxModelObject;
    pub use layout_base::internal::layout_object::{LayoutObject, StyleChangeContext};
    pub use layout_base::internal::layout_object_builder::LayoutObjectTree;
    pub use layout_base::internal::layout_pass_scope::{
        LayoutObjectFactoryScope, LayoutPassScope,
    };
    pub use layout_base::internal::layout_replaced::{LayoutInputReplaced, LayoutReplaced};
    pub use layout_base::internal::layout_view::LayoutView;
    pub use layout_base::internal::layout_block_flow::text_overflow_members::LayoutBlockFlowShouldTruncateOverflowingTextFromInline;
    pub use layout_base::style_projection::ProjectListMarkerImage;

    /// Borrow the built-in engine's state for hand-run layout passes.
    pub fn FrameState(engine: &crate::LayoutEngine) -> &FrameLayoutState {
        engine.engine.FrameState()
    }

    /// Install a LayoutObjectTree a fixture built directly, without a DOM
    /// (the former `LayoutMutation::ReplaceTree`, which only tests sent).
    pub fn ReplaceLayoutTree(engine: &mut crate::LayoutEngine, tree: LayoutObjectTree) {
        engine.engine.ReplaceLayoutTreeForTesting(tree);
    }
}

/// Block layout and optional layout capabilities. The embedding supplies geometry services
/// so Layout can use them without depending on the paint implementation.
#[derive(Clone)]
pub struct LayoutOptions {
    /// Required for the root, ordinary blocks and simplified layout attempts.
    pub block: std::sync::Arc<dyn registry::IBlockLayoutEngine>,
    /// One instance creates inline objects, formats lines and serves editing queries.
    pub inline: Option<std::sync::Arc<dyn registry::IInlineLayoutEngine>>,
    /// Each query service is optional. Omission leaves the resident tree
    /// available for geometry and does not install a fallback implementation.
    pub pointer: Option<std::sync::Arc<dyn registry::ILayoutPointerEngine>>,
    pub selection: Option<std::sync::Arc<dyn registry::ILayoutSelectionEngine>>,
    pub scroll: Option<std::sync::Arc<dyn registry::ILayoutScrollEngine>>,
    pub intersection: Option<std::sync::Arc<dyn registry::ILayoutIntersectionEngine>>,
    /// None leaves only geometry. The default includes PrePaint publication.
    pub paint: Option<std::sync::Arc<dyn registry::ILayoutPaintEngine>>,
    /// One multicol engine owns intrinsic widths, column layout and spanner invalidation.
    pub multicol: Option<std::sync::Arc<dyn registry::IMulticolLayoutEngine>>,
    /// Table header/footer and fixed-position repeats share one fragment owner.
    pub repeater: Option<std::sync::Arc<dyn registry::IFragmentRepeaterEngine>>,
    /// The host can supply a paged root algorithm including extra page creation.
    pub paged: Option<std::sync::Arc<dyn registry::IPagedLayoutEngine>>,
    /// One instance creates flex boxes, measures them and lays them out.
    pub flex: Option<std::sync::Arc<dyn registry::IFlexLayoutEngine>>,
    /// One instance creates grid boxes, measures them and lays them out.
    pub grid: Option<std::sync::Arc<dyn registry::IGridLayoutEngine>>,
    /// Opt in to registry::GridLanesLayoutEngine for definite tracks
    /// or supply a host engine. Style controls author CSS exposure.
    pub grid_lanes: Option<std::sync::Arc<dyn registry::IGridLanesLayoutEngine>>,
    /// Opt in to registry::MathMLLayoutEngine or supply another implementation.
    /// The bundled engine supports rows, spaces, padded content, fractions,
    /// radicals, scripts, text and operators.
    pub mathml: Option<std::sync::Arc<dyn registry::IMathMLLayoutEngine>>,
    /// Absolute and fixed positioning. None rejects pending positioning work.
    pub out_of_flow: Option<std::sync::Arc<dyn registry::IOutOfFlowLayoutEngine>>,
    /// Float placement and its optional CSS shape-outside engine.
    pub floats: Option<std::sync::Arc<dyn registry::IFloatPlacementEngine>>,
    /// List items, their markers and the ordinals read by editing.
    pub list: Option<std::sync::Arc<dyn registry::IListLayoutEngine>>,
    /// Text controls, their inner editors and intrinsic control sizes.
    pub forms: Option<std::sync::Arc<dyn registry::IFormLayoutEngine>>,
    /// Fieldset boxes, legend placement, measurement and layout.
    pub fieldset: Option<std::sync::Arc<dyn registry::IFieldsetLayoutEngine>>,
    /// One instance creates replaced boxes and owns their resource updates and sizing.
    pub replaced: Option<std::sync::Arc<dyn registry::IReplacedLayoutEngine>>,
    /// One table instance supplies the object factory, sizing, row and section algorithms.
    pub table: Option<std::sync::Arc<dyn registry::ITableLayoutEngine>>,
    /// An assembled SVG engine. None leaves the SVG object slot absent.
    pub svg: Option<std::sync::Arc<dyn registry::ISvgLayoutEngine>>,
    /// Host instances for compiled shape coverage and motion path measurement.
    pub geometry: layout_geometry::LayoutGeometry,
}

impl LayoutOptions {
    /// The embedding supplies path construction and shape coverage. Layout
    /// owns SVG text and path measurement, including the SVG feature gate.
    pub fn with_geometry(
        paths: Box<dyn registry::ISvgShapePathEngine>,
        coverage: std::sync::Arc<dyn registry::IShapeCoverageEngine>,
    ) -> Self {
        Self {
            svg: foundation::WEB_MODULES.svg.map(|_| {
                std::sync::Arc::new(registry::SvgLayoutEngine::new(
                    paths,
                    Box::new(registry::SvgTextAttributesEngine),
                    Box::new(registry::SvgTextLayoutEngine),
                )) as std::sync::Arc<dyn registry::ISvgLayoutEngine>
            }),
            geometry: registry::LayoutGeometry {
                shape_coverage: Some(coverage),
                path_measure: Some(std::sync::Arc::new(registry::PathMeasureEngine)),
            },
            ..Self::default()
        }
    }
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            block: std::sync::Arc::new(registry::BlockLayoutEngine::default()),
            #[cfg(feature = "inline_layout")]
            inline: Some(std::sync::Arc::new(registry::InlineLayoutEngine::default())),
            #[cfg(not(feature = "inline_layout"))]
            inline: None,
            pointer: Some(std::sync::Arc::new(registry::LayoutPointerEngine)),
            selection: Some(std::sync::Arc::new(registry::LayoutSelectionEngine)),
            scroll: Some(std::sync::Arc::new(registry::LayoutScrollEngine::default())),
            intersection: Some(std::sync::Arc::new(registry::LayoutIntersectionEngine)),
            paint: Some(std::sync::Arc::new(registry::LayoutPaintEngine::default())),
            multicol: Some(std::sync::Arc::new(registry::MulticolLayoutEngine::default())),
            repeater: Some(std::sync::Arc::new(registry::FragmentRepeaterEngine)),
            paged: Some(std::sync::Arc::new(registry::PagedLayoutEngine::default())),
            flex: Some(std::sync::Arc::new(registry::FlexLayoutEngine)),
            grid: Some(std::sync::Arc::new(registry::GridLayoutEngine)),
            mathml: None,
            grid_lanes: None,
            #[cfg(feature = "inline_layout")]
            out_of_flow: Some(std::sync::Arc::new(registry::OutOfFlowLayoutEngine::default())),
            #[cfg(not(feature = "inline_layout"))]
            out_of_flow: None,
            floats: Some(std::sync::Arc::new(registry::FloatPlacementEngine::default())),
            list: Some(std::sync::Arc::new(registry::ListLayoutEngine)),
            forms: Some(std::sync::Arc::new(registry::FormLayoutEngine)),
            fieldset: Some(std::sync::Arc::new(registry::FieldsetLayoutEngine)),
            replaced: Some(std::sync::Arc::new(registry::ReplacedLayoutEngine)),
            table: Some(std::sync::Arc::new(registry::TableLayoutEngine::default())),
            svg: None,
            geometry: Default::default(),
        }
    }
}

/// Build the registry the core [`LayoutEngine`] is constructed from: every
/// linked Layout package registers its algorithms and LayoutObject factories
/// into one [`LayoutRegistry`]. Source package slots that are not linked keep
/// their source capability errors and are not replaced with generic boxes.
///
/// Registration order (a later registration may overwrite a slot an earlier
/// one filled, so the order is part of the contract):
///
/// 1. the required `IBlockLayoutEngine` instance
/// 2. the optional `IMulticolLayoutEngine` instance
/// 3. the optional `IFlexLayoutEngine` instance
/// 4. the optional `IGridLayoutEngine` instance
/// 5. the optional `ITableLayoutEngine` instance
/// 6. the optional `IFloatPlacementEngine` and its selected shape engine
/// 7. the optional `IFormLayoutEngine` and `IFieldsetLayoutEngine` instances
/// 8. the optional `IReplacedLayoutEngine` instance
/// 9. the optional `IListLayoutEngine` instance
/// 10. the embedding's optional `ISvgLayoutEngine` instance
/// 11. the embedding's geometry services
/// 12. the optional `IInlineLayoutEngine` instance
/// 13. the optional `IOutOfFlowLayoutEngine` instance
/// 14. the optional `IFragmentRepeaterEngine` and `IPagedLayoutEngine` instances
///
/// Layout owns its environment, constraint and tree preparation, and result
/// leases. The selected paint engine supplies the PrePaint work.
pub fn CreateLayoutRegistry(options: LayoutOptions) -> LayoutRegistry {
    let mut registry = LayoutRegistry {
        pointer: options.pointer,
        selection: options.selection,
        scroll: options.scroll,
        intersection: options.intersection,
        paint: options.paint,
        ..Default::default()
    };
    registry.algorithms.repeater = options.repeater;
    registry.algorithms.paged = options.paged;
    registry::RegisterBlock(&mut registry, options.block);
    if let Some(multicol) = options.multicol {
        registry::RegisterMulticol(&mut registry, multicol);
    }
    if let Some(flex) = options.flex {
        registry::RegisterFlex(&mut registry, flex);
    }
    if let Some(grid) = options.grid {
        registry::RegisterGrid(&mut registry, grid);
    }
    if let Some(grid_lanes) = options.grid_lanes {
        registry::RegisterGridLanes(&mut registry, grid_lanes);
    }
    if let Some(mathml) = options.mathml {
        registry::RegisterMathML(&mut registry, mathml);
    }
    if let Some(table) = options.table {
        registry::RegisterTable(&mut registry, table);
    }
    if let Some(floats) = options.floats {
        registry::RegisterFloat(&mut registry, floats);
    }
    if let Some(forms) = options.forms {
        registry::RegisterForms(&mut registry, forms);
    }
    if let Some(fieldset) = options.fieldset {
        registry::RegisterFieldset(&mut registry, fieldset);
    }
    if let Some(replaced) = options.replaced {
        registry::RegisterReplaced(&mut registry, replaced);
    }
    if let Some(list) = options.list {
        registry::RegisterList(&mut registry, list);
    }
    registry.objects.svg = options.svg;
    registry.geometry = options.geometry;
    if let Some(inline) = options.inline {
        registry::RegisterInline(&mut registry, inline);
    }
    if let Some(engine) = options.out_of_flow {
        registry::RegisterOutOfFlow(&mut registry, engine);
    }
    registry
}
