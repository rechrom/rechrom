#![allow(non_snake_case)]

#[cfg(debug_assertions)]
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(debug_assertions)]
use std::sync::{Mutex, OnceLock};

use super::super::algorithm_forward::CSSLayoutDefinition;
use foundation::{kIndefiniteSize, DynamicTo, IsParallelWritingMode, LayoutUnit, PhysicalRect, PhysicalSize, StrCat, String as BlinkString, TextDirection, To, WritingDirectionMode, WritingMode};
use style_values::{EAspectRatioType, EBoxSizing, EDisplay, EOverflowAnchor};
use foundation::{MinimumValueForLength};
use crate::internal::mathml_node_metadata::MathScriptType;
use crate::block_break_token::BlockBreakToken;
use crate::layout_result::EStatus;
use crate::layout_result::LayoutResult;
use crate::logical_fragment::LogicalFragment;
use crate::physical_box_fragment::PhysicalBoxFragment;
use crate::physical_fragment::PhysicalFragment;
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_geometry::geometry::fragment_geometry::FragmentGeometry;
use layout_geometry::geometry::logical_size::{LogicalSize, ToLogicalSize};
use layout_geometry::geometry::overflow_clip_axes::{
    kNoOverflowClip, kOverflowClipX, kOverflowClipY,
};
use layout_geometry::geometry::physical_rect::PhysicalRectExt;
use layout_style::style::computed_style::ComputedStyle;

use super::super::column_spanner_path::ColumnSpannerPath;
use super::super::constraint_space::{
    BaselineAlgorithmType, ConstraintSpace, LayoutResultCacheSlot,
};
use super::super::constraint_space_builder::ConstraintSpaceBuilder;
use super::super::disable_layout_side_effects_scope::DisableLayoutSideEffectsScope;
use super::super::early_break::EarlyBreak;
use super::super::fragmentation_utils::{
    FragmentIndex, InvolvedInBlockFragmentation, IsBreakInside,
};
use super::super::inline_node::InlineNode;
use super::super::layout_algorithm::LayoutAlgorithmParams;
use super::super::layout_algorithm_set::{
    BlockAlgorithm, BlockMeasureParams, LayoutAlgorithmSet, RepeatableRootParams,
};
use super::super::layout_block::LayoutBlock;
use super::super::layout_block_flow::LayoutBlockFlow;
use super::super::layout_box::LayoutBox;
use super::super::layout_box_utils::UpdateChildLayoutBoxLocations;
use super::super::layout_input_node::{
    LayoutInputNode, LayoutInputNodeType, MinMaxSizesFloatInput,
};
use super::super::layout_invalidation_reason;
use super::super::layout_object::{LayoutObject, MarkingBehavior};
use super::super::layout_pass_scope::LayoutPassScope;
use super::super::layout_utils::LayoutCacheStatus;
use super::super::length_utils::{
    AddScrollbarFreeze, CalculateInitialFragmentGeometry, ComputeMinMaxInlineSizesFromAspectRatio,
    ComputePhysicalMarginsForSpace, ComputeScrollbars, InlineSizeFromAspectRatio, SizeType,
};
use super::super::min_max_sizes::{MinMaxSizes, MinMaxSizesResult};
use super::super::scroll_layout_scope::{DelayScrollOffsetClampScope, FreezeScrollbarsRootScope};
use super::super::space_utils::SetOrthogonalFallbackInlineSizeIfNeeded;

mod layout_algo_block_block_node_traversal;
use layout_algo_block_block_node_traversal::{
    BlockNodeFirstChild, BlockNodeGetRenderedLegend, BlockNodeNextBlockSibling,
};

// cpp: layoutng/internal/block_node.h:39-44
// C++ BlockNode adds no data to LayoutInputNode; preserve its base at offset zero.
#[repr(C)]
pub struct BlockNode {
    pub base: LayoutInputNode,
}

// cpp: layoutng/internal/block_node.h:215-216
impl PartialEq for BlockNode {
    fn eq(&self, other: &Self) -> bool {
        self.GetLayoutBox() == other.GetLayoutBox()
    }
}

impl Eq for BlockNode {}

// cpp: layoutng/internal/block_node.h:256-261
impl foundation::DowncastFrom<LayoutInputNode> for BlockNode {
    fn AllowFrom(node: &LayoutInputNode) -> bool {
        node.IsBlock()
    }
}

const _: () = assert!(std::mem::offset_of!(BlockNode, base) == 0);

// Rust cannot add inherent methods to BlockNode from another package. The
// original out-of-package member definitions connect through these typed
// providers when the corresponding packages are assembled.
unsafe extern "Rust" {
    fn BlockNodeIsCustomLayoutLoadedFromCustom(node: &BlockNode) -> bool;
    fn BlockNodeGetCustomLayoutDefinitionFromCustom(node: &BlockNode) -> *mut CSSLayoutDefinition;
}

#[cfg(debug_assertions)]
struct ScrollbarChangeDebugGuard(usize);

#[cfg(debug_assertions)]
impl ScrollbarChangeDebugGuard {
    fn changed() -> &'static Mutex<HashSet<usize>> {
        static CHANGED: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
        CHANGED.get_or_init(|| Mutex::new(HashSet::new()))
    }

    fn new(box_: *mut LayoutBox) -> Self {
        let identity = box_ as usize;
        assert!(Self::changed().lock().unwrap().insert(identity));
        Self(identity)
    }
}

#[cfg(debug_assertions)]
impl Drop for ScrollbarChangeDebugGuard {
    fn drop(&mut self) {
        Self::changed().lock().unwrap().remove(&self.0);
    }
}

impl Clone for BlockNode {
    fn clone(&self) -> Self {
        Self::new(self.GetLayoutBox())
    }
}

// cpp: layoutng/internal/block_node.h:257-259
// C++ To<BlockNode>(LayoutInputNode) copies the tagged base after a checked
// downcast. Keep the base value and reject an inline node.
impl From<LayoutInputNode> for BlockNode {
    fn from(node: LayoutInputNode) -> Self {
        assert!(node.IsBlock());
        Self { base: node }
    }
}

// cpp: layoutng/internal/block_node.h:39-45
impl From<BlockNode> for LayoutInputNode {
    fn from(node: BlockNode) -> Self {
        node.base
    }
}

impl Deref for BlockNode {
    type Target = LayoutInputNode;
    fn deref(&self) -> &LayoutInputNode {
        &self.base
    }
}

impl DerefMut for BlockNode {
    fn deref_mut(&mut self) -> &mut LayoutInputNode {
        &mut self.base
    }
}

impl BlockNode {
    // cpp: layoutng/internal/block_node.h:43-46
    pub fn new(box_: *mut LayoutBox) -> Self {
        Self {
            base: LayoutInputNode::Create(box_, LayoutInputNodeType::kBlock),
        }
    }

    pub fn null() -> Self {
        Self::new(std::ptr::null_mut())
    }

    // cpp: layoutng/internal/block_node.h:96
    pub fn NextSibling(&self) -> LayoutInputNode {
        self.NextBlockSibling().base
    }

    // cpp: layoutng/internal/block_node.h:215-218
    pub fn EqualsBlockNode(&self, other: &BlockNode) -> bool {
        self.GetLayoutBox() == other.GetLayoutBox()
    }

    pub fn EqualsLayoutInputNode(&self, other: &LayoutInputNode) -> bool {
        other.Type() == LayoutInputNodeType::kBlock && self.GetLayoutBox() == other.GetLayoutBox()
    }

    // cpp: layoutng/internal/block_node.h:255-258
    pub fn AllowFrom(node: &LayoutInputNode) -> bool {
        node.IsBlock()
    }

    // cpp: layoutng/internal/block_node.h:125
    // GetFieldsetContent() is forms code (layoutng_forms/layout_fieldset.cc)
    // that only the fieldset algorithm calls:
    // `fieldset_layout::object::BlockNodeGetFieldsetContent`.

    // cpp: layoutng/internal/block_node.h:177-178
    // Bodies: //src/layoutng_custom/layout_custom.cc.
    pub fn IsCustomLayoutLoaded(&self) -> bool {
        unsafe { BlockNodeIsCustomLayoutLoadedFromCustom(self) }
    }

    pub fn GetCustomLayoutDefinition(&self) -> *mut CSSLayoutDefinition {
        unsafe { BlockNodeGetCustomLayoutDefinitionFromCustom(self) }
    }

    // cpp: layoutng/internal/block_node.h:189,192
    pub fn ScriptType(&self) -> MathScriptType {
        self.GetDOMNode()
            .filter(|element| element.IsMathMLElement())
            .and_then(|element| MathScriptType::FromTag(element.LocalName()))
            .expect("MathML scripts element")
    }

    pub fn HasIndex(&self) -> bool {
        self.GetDOMNode()
            .is_some_and(|element| element.IsMathMLElement() && element.LocalName() == "mroot")
    }

    // Blink core/layout/block_node.cc:1241-1250. The detached page box
    // owns one result. Its page area carries the content continuation.
    pub fn FinishPageContainerLayout(&self, result: *const LayoutResult) {
        let page = unsafe { &*result };
        debug_assert_eq!(page.Status(), EStatus::kSuccess);
        debug_assert!(matches!(
            page.GetPhysicalFragment().GetBoxType(),
            crate::physical_fragment::BoxType::kPageContainer
                | crate::physical_fragment::BoxType::kPageBorderBox
        ));
        self.StoreResultInLayoutBox(result, std::ptr::null(), false);
    }

    // cpp: layoutng/internal/block_node.cc:250-482
    pub fn Layout(
        &self,
        constraint_space: &ConstraintSpace,
        break_token: *const BlockBreakToken,
        early_break: *const EarlyBreak,
        column_spanner_path: *const ColumnSpannerPath,
    ) -> *const LayoutResult {
        let box_ = self.GetLayoutBox();
        let mut root_trace = if browser_tracing::enabled()
            && unsafe { &*(box_ as *mut LayoutObject) }.Parent().is_null()
        {
            let algorithms = LayoutPassScope::Algorithms();
            unsafe { algorithms.as_ref() }
                .and_then(|algorithms| {
                    if self.IsPaginatedRoot() {
                        algorithms.paged.as_deref().map(|engine| engine as &BlockAlgorithm)
                    } else {
                        algorithms.block.as_deref().map(|engine| engine as &BlockAlgorithm)
                    }
                })
                .and_then(|engine| engine.RootTraceName())
                .map(|name| browser_tracing::span("layout", name))
        } else {
            None
        };
        // Root-only attribution of the work around the algorithm (fragment
        // geometry and FinishLayout); descendants stay span-free.
        let root_traced = root_trace.is_some();
        let root_phase = move |name: &'static str| {
            root_traced.then(|| browser_tracing::span("layout", name))
        };
        let previous_result = unsafe { &mut *box_ }.GetCachedLayoutResult(break_token);
        if !previous_result.is_null() {
            constraint_space.GetExclusionSpace().PreInitialize(
                unsafe { &*previous_result }
                    .GetConstraintSpaceForCaching()
                    .GetExclusionSpace(),
            );
        }

        let mut cache_status = LayoutCacheStatus::kNeedsLayout;
        let mut fragment_geometry: Option<FragmentGeometry> = None;
        let needed_layout = unsafe { &*box_ }.NeedsLayout();
        let reuse_lookup = crate::layout_reuse::LayoutReuseLookupTrace::begin();
        let lookup_phase = root_phase("LayoutEngine.RootCacheLookup");
        let mut layout_result = unsafe { &mut *box_ }.CachedLayoutResult(
            constraint_space,
            break_token,
            early_break,
            column_spanner_path,
            &mut fragment_geometry,
            &mut cache_status,
        );
        drop(lookup_phase);
        reuse_lookup.finish(cache_status);
        if let Some(trace) = root_trace.as_mut() {
            trace.set("needed_layout", needed_layout as u8 as f64);
            trace.set("cache_status", cache_status as i32 as f64);
            trace.set(
                "returned_previous_result",
                (layout_result == previous_result) as u8 as f64,
            );
        }

        if matches!(
            cache_status,
            LayoutCacheStatus::kHit | LayoutCacheStatus::kNeedsSimplifiedLayout
        ) && needed_layout
            && constraint_space.CacheSlot() == LayoutResultCacheSlot::kLayout
            && unsafe { &*box_ }.HasBrokenSpine()
            && !self.ChildLayoutBlockedByDisplayLock()
        {
            layout_result = LayoutResult::CloneWithPostLayoutFragments(unsafe { &*layout_result });
            let new_fragment = unsafe {
                &*To::<PhysicalBoxFragment>(
                    unsafe { &*layout_result }.GetPhysicalFragment() as *const _
                )
            };
            let clear_trailing_results =
                !new_fragment.GetBreakToken().is_null() && new_fragment.HasItems();
            self.StoreResultInLayoutBox(layout_result, break_token, clear_trailing_results);
            unsafe { &mut *box_ }.ClearHasBrokenSpine();
        }

        if cache_status == LayoutCacheStatus::kHit {
            debug_assert!(!layout_result.is_null());
            self.UpdateMarginPaddingInfoIfNeeded(
                constraint_space,
                unsafe { &*layout_result }.GetPhysicalFragment(),
            );
            self.UpdateShapeOutsideInfoIfNeeded(unsafe { &*layout_result }, constraint_space);
            if !unsafe { &*box_ }.NeedsLayout() {
                return layout_result;
            }
        }

        if fragment_geometry.is_none() {
            let _phase = root_phase("LayoutEngine.RootFragmentGeometry");
            fragment_geometry = Some(CalculateInitialFragmentGeometry(
                constraint_space,
                self,
                break_token,
                false,
            ));
        }
        self.PrepareForLayout();
        let mut params = LayoutAlgorithmParams::new(
            self.clone(),
            fragment_geometry.as_ref().expect("fragment geometry"),
            constraint_space,
        );
        params.break_token = break_token;
        params.early_break = early_break;
        params.column_spanner_path = column_spanner_path;
        let block_flow = DynamicTo::<LayoutBlockFlow>(self.GetLayoutBox());

        if cache_status == LayoutCacheStatus::kNeedsSimplifiedLayout
            && (block_flow.is_null() || !unsafe { &*block_flow }.IsFragmentationContextRoot())
        {
            debug_assert!(!layout_result.is_null());
            #[cfg(debug_assertions)]
            let previous_result = layout_result;
            layout_result = self.RunSimplifiedLayout(&params, unsafe { &*layout_result });
            #[cfg(debug_assertions)]
            if !layout_result.is_null() {
                unsafe { &*layout_result }
                    .CheckSameForSimplifiedLayout(unsafe { &*previous_result }, true);
            }
        } else if cache_status == LayoutCacheStatus::kCanReuseLines {
            params.previous_result = layout_result;
            layout_result = std::ptr::null();
        } else {
            layout_result = std::ptr::null();
        }

        let mut scrollbars_before = ComputeScrollbars(constraint_space, self);
        let inline_size_before = fragment_geometry
            .as_ref()
            .expect("fragment geometry")
            .border_box_size
            .inline_size;
        let intrinsic_logical_widths_dirty_before = unsafe { &*box_ }.IntrinsicLogicalWidthsDirty();
        if layout_result.is_null() {
            layout_result = LayoutWithAlgorithm(&params);
        }
        let _delay_clamp_scope = DelayScrollOffsetClampScope::new();
        let optional_old_box_size = if unsafe { &*layout_result }.Status() == EStatus::kSuccess
            && unsafe { &*layout_result }
                .GetPhysicalFragment()
                .GetBreakToken()
                .is_null()
        {
            Some(unsafe { &*box_ }.StitchedSize())
        } else {
            None
        };
        let finish_phase = root_phase("LayoutEngine.RootFinishLayout");
        self.FinishLayout(
            block_flow,
            constraint_space,
            break_token,
            layout_result,
            optional_old_box_size,
        );
        drop(finish_phase);

        if !intrinsic_logical_widths_dirty_before && unsafe { &*box_ }.IntrinsicLogicalWidthsDirty()
        {
            *fragment_geometry.as_mut().expect("fragment geometry") =
                CalculateInitialFragmentGeometry(constraint_space, self, break_token, false);
        }

        let mut scrollbars_after = ComputeScrollbars(constraint_space, self);
        if (scrollbars_before != scrollbars_after
            || inline_size_before
                != fragment_geometry
                    .as_ref()
                    .expect("fragment geometry")
                    .border_box_size
                    .inline_size)
            && !DisableLayoutSideEffectsScope::IsDisabled()
            && !IsBreakInside(break_token)
        {
            let mut freeze_horizontal = false;
            let mut freeze_vertical = false;
            if constraint_space.CacheSlot() == LayoutResultCacheSlot::kMeasure {
                freeze_horizontal = true;
                freeze_vertical = true;
            }
            loop {
                AddScrollbarFreeze(
                    &scrollbars_before,
                    &scrollbars_after,
                    constraint_space.GetWritingDirection(),
                    &mut freeze_horizontal,
                    &mut freeze_vertical,
                );
                scrollbars_before = scrollbars_after;
                let _freezer = FreezeScrollbarsRootScope::from_box(
                    unsafe { &*box_ },
                    freeze_horizontal,
                    freeze_vertical,
                );
                let old_box_size = unsafe { &*box_ }.StitchedSize();
                params.previous_result = std::ptr::null();
                unsafe { &mut *box_ }.SetShouldSkipLayoutCache(true);
                #[cfg(debug_assertions)]
                let _debug_guard = ScrollbarChangeDebugGuard::new(self.GetLayoutBox());
                unsafe { &mut *box_ }.SetNeedsLayoutWithMarking(
                    unsafe { &layout_invalidation_reason::kScrollbarChanged },
                    MarkingBehavior::kMarkOnlyThis,
                );
                *fragment_geometry.as_mut().expect("fragment geometry") =
                    CalculateInitialFragmentGeometry(constraint_space, self, break_token, false);
                layout_result = LayoutWithAlgorithm(&params);
                self.FinishLayout(
                    block_flow,
                    constraint_space,
                    break_token,
                    layout_result,
                    Some(old_box_size),
                );
                #[cfg(debug_assertions)]
                drop(_debug_guard);
                scrollbars_after = ComputeScrollbars(constraint_space, self);
                debug_assert!(
                    !freeze_horizontal || !freeze_vertical || scrollbars_after == scrollbars_before
                );
                if scrollbars_after == scrollbars_before {
                    break;
                }
            }
        }
        self.UpdateShapeOutsideInfoIfNeeded(unsafe { &*layout_result }, constraint_space);
        layout_result
    }

    // Blink block_node.cc:1010-1018, shared by the direct replaced
    // measurement and the general block intrinsic sizing path.
    pub fn DependsOnBlockConstraints(&self, constraint_space: &ConstraintSpace) -> bool {
        let style = self.Style();
        style.LogicalHeight().HasPercentOrStretch()
            || style.LogicalMinHeight().HasPercentOrStretch()
            || style.LogicalMaxHeight().HasPercentOrStretch()
            || (style.LogicalHeight().HasAuto() && constraint_space.IsBlockAutoBehaviorStretch())
    }

    // cpp: layoutng/internal/block_node.cc:662-841
    pub fn ComputeMinMaxSizes(
        &self,
        container_writing_mode: WritingMode,
        type_: SizeType,
        constraint_space: &ConstraintSpace,
        float_input: MinMaxSizesFloatInput,
    ) -> MinMaxSizesResult {
        let box_ = self.GetLayoutBox();
        if self.IsListItem() {
            UpdateListMarkerText(unsafe { &mut *self.GetLayoutBox().cast::<LayoutObject>() });
        }

        let mut cached_fragment_geometry: Option<FragmentGeometry> = None;
        let is_orthogonal_flow_root =
            !IsParallelWritingMode(container_writing_mode, self.Style().GetWritingMode());
        let is_in_perform_layout = LayoutPassScope::IsActive();
        if !is_in_perform_layout
            && (is_orthogonal_flow_root
                || self.IsGrid()
                || self.IsGridLanes()
                || (self.IsFlexibleBox() && self.Style().ResolvedIsColumnFlexDirection()))
        {
            let geometry =
                IntrinsicFragmentGeometry(&mut cached_fragment_geometry, constraint_space, self);
            let border_padding = geometry.border + geometry.padding;
            let inline_sum = border_padding.InlineSum();
            return MinMaxSizesResult::new(
                MinMaxSizes {
                    min_size: inline_sum,
                    max_size: inline_sum,
                },
                false,
            );
        }

        if is_orthogonal_flow_root {
            let _disable_side_effects = if !unsafe { &*box_ }.NeedsLayout() {
                Some(DisableLayoutSideEffectsScope::new())
            } else {
                None
            };
            let layout_result = self.Layout(
                constraint_space,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            );
            debug_assert!(unsafe { &*layout_result }.Status() == EStatus::kSuccess);
            let inline_size = LogicalFragment::new(
                WritingDirectionMode::new(container_writing_mode, TextDirection::kLtr),
                unsafe { &*layout_result }.GetPhysicalFragment(),
            )
            .InlineSize();
            let style = self.Style();
            let depends_on_block_constraints = style.LogicalWidth().HasAuto()
                || style.LogicalWidth().HasPercentOrStretch()
                || style.LogicalMinWidth().HasPercentOrStretch()
                || style.LogicalMaxWidth().HasPercentOrStretch();
            return MinMaxSizesResult::new(
                MinMaxSizes {
                    min_size: inline_size,
                    max_size: inline_size,
                },
                depends_on_block_constraints,
            );
        }

        // Blink block_node.cc:1020-1026. Replaced intrinsic sizes bypass
        // the general cache, content minimum and aspect-ratio corrections.
        if self.IsReplaced() {
            let geometry =
                IntrinsicFragmentGeometry(&mut cached_fragment_geometry, constraint_space, self);
            let params = LayoutAlgorithmParams::new(self.clone(), geometry, constraint_space);
            return self.base.WithReplacedEngine(|engine| {
                engine.Measure(BlockMeasureParams { params: &params, float_input: &float_input })
            });
        }

        let has_aspect_ratio = !self.Style().AspectRatio().IsAuto();
        if has_aspect_ratio && type_ == SizeType::kContent {
            let geometry =
                IntrinsicFragmentGeometry(&mut cached_fragment_geometry, constraint_space, self);
            let border_padding = geometry.border + geometry.padding;
            if geometry.border_box_size.block_size != kIndefiniteSize {
                let inline_size_from_ar = InlineSizeFromAspectRatio(
                    &border_padding,
                    &self.Style().LogicalAspectRatio(),
                    self.Style().BoxSizingForAspectRatio(),
                    geometry.border_box_size.block_size,
                );
                return MinMaxSizesResult::with_applied_aspect_ratio(
                    MinMaxSizes {
                        min_size: inline_size_from_ar,
                        max_size: inline_size_from_ar,
                    },
                    self.DependsOnBlockConstraints(constraint_space),
                    true,
                );
            }
        }

        let mut result: Option<MinMaxSizesResult> = None;
        if CanUseCachedIntrinsicInlineSizes(constraint_space, &float_input, self) {
            if !unsafe { &*box_ }.IntrinsicLogicalWidthsDependsOnBlockConstraints() {
                result = Some(unsafe { &*box_ }.CachedIndefiniteIntrinsicLogicalWidths());
            } else {
                let initial_block_size = IntrinsicFragmentGeometry(
                    &mut cached_fragment_geometry,
                    constraint_space,
                    self,
                )
                .border_box_size
                .block_size;
                let will_use_parent_percent_size = initial_block_size == kIndefiniteSize
                    && self.UseParentPercentageResolutionBlockSizeForChildren();
                if !will_use_parent_percent_size {
                    result = unsafe { &*box_ }.CachedIntrinsicLogicalWidths(initial_block_size);
                }
            }
        } else {
            unsafe { &mut *box_ }.SetIntrinsicLogicalWidthsDirty(MarkingBehavior::kMarkOnlyThis);
        }

        if result.is_none() {
            let geometry =
                IntrinsicFragmentGeometry(&mut cached_fragment_geometry, constraint_space, self);
            result = Some(ComputeMinMaxSizesWithAlgorithm(
                &LayoutAlgorithmParams::new(self.clone(), geometry, constraint_space),
                &float_input,
            ));
            let border_padding = geometry.border + geometry.padding;
            if let Some(min_size) = ContentMinimumInlineSize(self, &border_padding) {
                result.as_mut().expect("measured sizes").sizes.min_size = min_size;
            }
            unsafe { &mut *box_ }.SetIntrinsicLogicalWidths(
                geometry.border_box_size.block_size,
                result.as_ref().expect("measured sizes"),
            );
            if self.IsTableCell() {
                unsafe { &mut *box_ }
                    .SetIntrinsicLogicalWidthsBorderSizes(&constraint_space.TableCellBorders());
            }
        }

        if has_aspect_ratio {
            let geometry =
                IntrinsicFragmentGeometry(&mut cached_fragment_geometry, constraint_space, self);
            if geometry.border_box_size.block_size == kIndefiniteSize {
                let border_padding = geometry.border + geometry.padding;
                let min_max = ComputeMinMaxInlineSizesFromAspectRatio(
                    constraint_space,
                    self,
                    &border_padding,
                );
                let sizes = &mut result.as_mut().expect("measured sizes").sizes;
                sizes.min_size = min_max.ClampSizeToMinAndMax(sizes.min_size);
                sizes.max_size = min_max.ClampSizeToMinAndMax(sizes.max_size);
            }
        }

        let result = result.as_mut().expect("measured sizes");
        result.depends_on_block_constraints = (self.DependsOnBlockConstraints(constraint_space)
            || self.UseParentPercentageResolutionBlockSizeForChildren())
            && (result.depends_on_block_constraints || has_aspect_ratio);
        *result
    }

    // cpp: layoutng/internal/block_node.cc:53-64
    pub fn LayoutRepeatableRoot(
        &self,
        constraint_space: &ConstraintSpace,
        break_token: *const BlockBreakToken,
    ) -> *const LayoutResult {
        debug_assert!(!constraint_space.HasBlockFragmentation());
        debug_assert!(!IsBreakInside(break_token));
        LayoutPassScope::WithAlgorithms(|set| {
            set.RequireRepeater().LayoutRepeatableRoot(RepeatableRootParams {
                node: self,
                token: unsafe { break_token.as_ref() },
                space: constraint_space,
            })
        })
    }

    // cpp: layoutng/internal/block_node.cc:66-76
    pub fn FinishRepeatableRoot(&self) {
        LayoutPassScope::WithAlgorithms(|set| set.RequireRepeater().FinishRepeatableRoot(self))
    }

    // cpp: layoutng/internal/block_node.cc:843-868
    pub fn NextBlockSibling(&self) -> BlockNode {
        BlockNodeNextBlockSibling(self)
    }

    // cpp: layoutng/internal/block_node.cc:870-915
    pub fn FirstChild(&self) -> LayoutInputNode {
        BlockNodeFirstChild(self)
    }

    // cpp: layoutng/internal/block_node.cc:917-927
    pub fn GetRenderedLegend(&self) -> BlockNode {
        BlockNodeGetRenderedLegend(self)
    }

    // cpp: layoutng/internal/block_node.cc:929-936
    pub fn EmptyLineBlockSize(&self, incoming_break_token: *const BlockBreakToken) -> LayoutUnit {
        if IsBreakInside(incoming_break_token) {
            return LayoutUnit::default();
        }
        unsafe { &*self.GetLayoutBox() }
            .FirstLineStyleRef()
            .ComputedLineHeightAsFixed()
    }

    // cpp: layoutng/internal/block_node.cc:938-940
    pub fn ToString(&self) -> BlinkString {
        StrCat(&[
            BlinkString::from("BlockNode: "),
            unsafe { &*self.GetLayoutBox() }.ToString(),
        ])
    }

    // cpp: layoutng/internal/block_node.cc:484-540
    pub fn SimplifiedLayout(&self, previous_fragment: &PhysicalFragment) -> *const LayoutResult {
        let box_ = unsafe { &*self.GetLayoutBox() };
        let previous_result = box_.GetSingleCachedLayoutResult();
        debug_assert!(!previous_result.is_null());
        let previous_result_ref = unsafe { &*previous_result };
        if !std::ptr::eq(previous_result_ref.GetPhysicalFragment(), previous_fragment) {
            return std::ptr::null();
        }
        if !box_.NeedsLayout() {
            return previous_result;
        }
        debug_assert!(box_.NeedsSimplifiedLayoutOnly() || box_.ChildLayoutBlockedByDisplayLock());
        let space = previous_result_ref.GetConstraintSpaceForCaching();
        let result = self.Layout(space, std::ptr::null(), std::ptr::null(), std::ptr::null());
        if unsafe { &*result }.Status() != EStatus::kSuccess {
            return std::ptr::null();
        }
        let old_fragment = unsafe {
            &*To::<PhysicalBoxFragment>(previous_result_ref.GetPhysicalFragment() as *const _)
        };
        let new_fragment = unsafe {
            &*To::<PhysicalBoxFragment>(unsafe { &*result }.GetPhysicalFragment() as *const _)
        };
        if old_fragment.Size() != new_fragment.Size() {
            return std::ptr::null();
        }
        if old_fragment.FirstBaseline() != new_fragment.FirstBaseline() {
            return std::ptr::null();
        }
        if old_fragment.LastBaseline() != new_fragment.LastBaseline() {
            return std::ptr::null();
        }
        #[cfg(debug_assertions)]
        unsafe { &*result }.CheckSameForSimplifiedLayout(previous_result_ref, true);
        result
    }

    // cpp: layoutng/internal/block_node.cc:542-551
    pub fn PrepareForLayout(&self) {
        if self.IsListItem() {
            let item = self.GetLayoutBox().cast::<LayoutObject>();
            UpdateListMarkerText(unsafe { &mut *item });
        }
        // Chromium BlockNode::PrepareForLayout records the current anchor
        // before this scroll container's geometry changes. The adjustment is
        // queued and applied at the layout frame boundary.
        if !DisableLayoutSideEffectsScope::IsDisabled() {
            let box_ = self.GetLayoutBox();
            if unsafe { &*box_ }.IsScrollContainer()
                && unsafe { &*box_ }.StyleRef().OverflowAnchor() != EOverflowAnchor::kNone
            {
                let area = unsafe { &*box_ }.GetScrollableArea();
                if !area.is_null() {
                    unsafe { &mut *area }.NotifyScrollAnchorBeforeLayout();
                }
            }
        }
    }

    // cpp: layoutng/internal/block_node.cc:553-636
    pub fn FinishLayout(
        &self,
        block_flow: *mut LayoutBlockFlow,
        constraint_space: &ConstraintSpace,
        break_token: *const BlockBreakToken,
        layout_result: *const LayoutResult,
        old_box_size: Option<PhysicalSize>,
    ) {
        let box_ = self.GetLayoutBox();
        if DisableLayoutSideEffectsScope::IsDisabled() {
            unsafe { &mut *box_ }.AddMeasureLayoutResult(layout_result);
            return;
        }
        let result = unsafe { &*layout_result };
        if result.Status() != EStatus::kSuccess {
            unsafe { &mut *box_ }.SetShouldSkipLayoutCache(true);
            return;
        }
        let physical_fragment =
            unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _) };
        if unsafe { &*box_ }.IsSVGRoot() {
            let mut content_rect: PhysicalRect = physical_fragment.LocalRect();
            content_rect.Contract(&(physical_fragment.Borders() + physical_fragment.Padding()));
            if !unsafe { &*box_ }.NeedsLayout() {
                unsafe { &mut *box_ }.SetNeedsLayoutWithMarking(
                    unsafe { &layout_invalidation_reason::kSizeChanged },
                    MarkingBehavior::kMarkOnlyThis,
                );
            }
            unsafe { &mut *self.GetLayoutBox().cast::<LayoutObject>() }
                .UpdateSvg(|svg, root| svg.LayoutRoot(root, &content_rect));
        }
        let clear_trailing_results =
            !break_token.is_null() || unsafe { &*box_ }.PhysicalFragmentCount() > 1;
        self.StoreResultInLayoutBox(layout_result, break_token, clear_trailing_results);
        if !block_flow.is_null() {
            let mut has_inline_children =
                !physical_fragment.Items().is_null() || HasInlineChildren(block_flow);
            if has_inline_children && unsafe { &*box_ }.ChildLayoutBlockedByDisplayLock() {
                has_inline_children = false;
                unsafe { &mut *box_ }
                    .SetChildNeedsLayoutWithBehavior(MarkingBehavior::kMarkOnlyThis);
            }
            if !has_inline_children {
                unsafe { &mut *block_flow }.ClearInlineNodeData();
            }
        } else {
            debug_assert!(!physical_fragment.HasItems());
        }
        // Source: core/layout/block_node.cc:929-935. This must run after the
        // new result is stored and before UpdateAfterLayout consumes the bit.
        if physical_fragment.GetBreakToken().is_null() {
            let old_box_size = old_box_size.expect("final fragment requires the old box size");
            if unsafe { &*box_ }.StitchedSize() != old_box_size {
                unsafe { &mut *box_ }.SizeChanged();
            }
        }
        self.CopyFragmentDataToLayoutBox(constraint_space, result, break_token);
    }

    // cpp: layoutng/internal/block_node.cc:942-966
    pub fn CopyFragmentDataToLayoutBox(
        &self,
        constraint_space: &ConstraintSpace,
        layout_result: &LayoutResult,
        previous_break_token: *const BlockBreakToken,
    ) {
        let physical_fragment =
            unsafe { &*To::<PhysicalBoxFragment>(layout_result.GetPhysicalFragment() as *const _) };
        let is_last_fragment = physical_fragment.GetBreakToken().is_null();
        self.UpdateMarginPaddingInfoIfNeeded(constraint_space, physical_fragment);
        if !InvolvedInBlockFragmentation(constraint_space, previous_break_token) {
            UpdateChildLayoutBoxLocations(physical_fragment);
        }
        if is_last_fragment {
            unsafe { &mut *self.GetLayoutBox() }.UpdateAfterLayout();
        }
    }

    // cpp: layoutng/internal/block_node.cc:1168-1200
    pub fn UpdateMarginPaddingInfoIfNeeded(
        &self,
        space: &ConstraintSpace,
        fragment: &PhysicalFragment,
    ) {
        if space.IsTableCell() {
            return;
        }
        let style = self.Style();
        if style.MayHaveMargin() {
            let box_fragment = unsafe { &*To::<PhysicalBoxFragment>(fragment as *const _) };
            box_fragment
                .GetMutableForContainerLayout()
                .SetMargins(ComputePhysicalMarginsForSpace(space, style));
        }
        if style.MayHaveMargin() || style.MayHavePadding() {
            let box_ = unsafe { &mut *self.GetLayoutBox() };
            let containing_block = box_.ContainingBlock();
            if !containing_block.is_null()
                && unsafe { &*containing_block }.IsLayoutGridOrGridLanes()
            {
                box_.SetOverrideContainingBlockContentLogicalWidth(
                    space.MarginPaddingPercentageResolutionSize().inline_size,
                );
            }
        }
    }

    // core/layout/block_node.cc:1407-1449. The document builder already
    // populated the group, so layout may reuse the existing group result.
    pub fn HandleScrollMarkerGroup(&self) {
        let group_node = self.GetScrollMarkerGroup();
        if group_node.GetLayoutBox().is_null() {
            return;
        }
        let result = unsafe { &*group_node.GetLayoutBox() }.GetCachedLayoutResult(std::ptr::null());
        if result.is_null() {
            return;
        }
        let result_ref = unsafe { &*result };
        let fragment =
            unsafe { &*To::<PhysicalBoxFragment>(result_ref.GetPhysicalFragment() as *const _) };
        debug_assert!(fragment.IsOnlyForNode());
        let space = result_ref.GetConstraintSpaceForCaching();
        let new_result =
            group_node.Layout(space, std::ptr::null(), std::ptr::null(), std::ptr::null());
        let new_fragment = unsafe {
            &*To::<PhysicalBoxFragment>(unsafe { &*new_result }.GetPhysicalFragment() as *const _)
        };
        fragment
            .GetMutableForCloning()
            .ReplaceChildren(new_fragment);
        group_node.StoreResultInLayoutBox(result, std::ptr::null(), false);
    }

    // cpp: layoutng/internal/block_node.cc:1128-1157
    pub fn LayoutAtomicInline(
        &self,
        parent_constraint_space: &ConstraintSpace,
        parent_style: &ComputedStyle,
        use_first_line_style: bool,
        baseline_algorithm_type: BaselineAlgorithmType,
    ) -> *const LayoutResult {
        let mut builder = ConstraintSpaceBuilder::new(
            parent_constraint_space,
            self.Style().GetWritingDirection(),
            true,
        );
        SetOrthogonalFallbackInlineSizeIfNeeded(parent_style, self.base.clone(), &mut builder);
        builder.SetIsPaintedAtomically(true);
        builder.SetUseFirstLineStyle(use_first_line_style);
        builder.SetIsHiddenForPaint(parent_constraint_space.IsHiddenForPaint());
        builder.SetBaselineAlgorithmType(baseline_algorithm_type);
        builder.SetAvailableSize(parent_constraint_space.AvailableSize());
        builder.SetPercentageResolutionSize(if self.IsReplaced() {
            parent_constraint_space.ReplacedChildPercentageResolutionSize()
        } else {
            parent_constraint_space.PercentageResolutionSize()
        });
        let constraint_space = builder.ToConstraintSpace();
        let result = self.Layout(
            &constraint_space,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        if !DisableLayoutSideEffectsScope::IsDisabled() {
            unsafe { &mut *self.GetLayoutBox() }.ClearNeedsLayout();
        }
        result
    }

    // cpp: layoutng/internal/block_node.cc:638-660
    pub fn StoreResultInLayoutBox(
        &self,
        result: *const LayoutResult,
        break_token: *const BlockBreakToken,
        clear_trailing_results: bool,
    ) {
        let fragment = unsafe {
            &*To::<PhysicalBoxFragment>(unsafe { &*result }.GetPhysicalFragment() as *const _)
        };
        let mut fragment_idx = 0;
        let box_ = unsafe { &mut *self.GetLayoutBox() };
        if fragment.IsOnlyForNode() {
            box_.SetCachedLayoutResult(result, 0);
        } else {
            fragment_idx = FragmentIndex(break_token);
            box_.SetLayoutResult(result, fragment_idx);
        }
        if clear_trailing_results {
            box_.ShrinkLayoutResults(fragment_idx + 1);
        }
    }

    // cpp: layoutng/internal/block_node.cc:1159-1166
    pub fn RunSimplifiedLayout(
        &self,
        params: &LayoutAlgorithmParams,
        previous_result: &LayoutResult,
    ) -> *const LayoutResult {
        // Simplified block layout cannot recreate the page sequence.
        if self.IsPaginatedRoot() {
            return std::ptr::null();
        }
        let algorithms = LayoutPassScope::Algorithms();
        if algorithms.is_null() {
            return std::ptr::null();
        }
        let block = unsafe { &*algorithms }.block.as_deref();
        let mut trace = browser_tracing::span("layout", "LayoutEngine.SimplifiedLayout");
        let result = if let Some(engine) = block {
            engine.LayoutSimplified(params, previous_result)
        } else {
            std::ptr::null()
        };
        // 0: declined or failed; BlockNode::Layout then runs the full
        // algorithm (block_node.cc:527-545).
        trace.set("succeeded", (!result.is_null()) as u8 as f64);
        result
    }

    // cpp: layoutng/internal/block_node.cc:1202-1219
    pub fn UpdateShapeOutsideInfoIfNeeded(
        &self,
        layout_result: &LayoutResult,
        constraint_space: &ConstraintSpace,
    ) {
        let box_ = unsafe { &*self.GetLayoutBox() };
        if !box_.IsFloating() || box_.GetShapeOutsideInfo().is_null() {
            return;
        }
        if layout_result.Status() != EStatus::kSuccess {
            return;
        }
        // core/layout/block_node.cc:468,663,1536-1554. This also runs
        // on a cache hit with a new percentage resolution size.
        box_.FloatPlacement().UpdateShape(super::super::floats::FloatShapeUpdate {
            node: self,
            result: layout_result,
            space: constraint_space,
        });
    }

    // cpp: layoutng/internal/block_node.cc:968-1018
    pub fn UseParentPercentageResolutionBlockSizeForChildren(&self) -> bool {
        let block = DynamicTo::<LayoutBlock>(self.GetLayoutBox());
        if block.is_null() {
            return false;
        }
        let block = unsafe { &*block };
        let style = self.Style();
        let in_quirks_mode = unsafe { &*self.GetLayoutBox() }.InQuirksModeForLayout();
        if block.IsAnonymous() {
            let parent = block.Parent();
            if !in_quirks_mode && !parent.is_null() && unsafe { &*parent }.IsFieldset() {
                return false;
            }
            let display = style.Display();
            return display == EDisplay::kBlock
                || display == EDisplay::kInlineBlock
                || display == EDisplay::kFlowRoot;
        }
        if !in_quirks_mode || !style.LogicalHeight().IsAuto() {
            return false;
        }
        if self.IsQuirkyAndFillsViewport() {
            return false;
        }
        // A range input's UA shadow content: `node->IsInUserAgentShadowRoot()`
        // with an HTMLInputElement host of FormControlType kInputRange, on the
        // real node under the Document lease.
        if let Some(node) = block.GetNode() {
            if node.IsInUserAgentShadowRoot()
                && node
                    .OwnerShadowHost()
                    .is_some_and(|host| host.InputType() == Some(dom_node::DOMInputType::kRange))
            {
                return true;
            }
        }
        !block.IsLayoutReplaced()
            && !block.IsTableCell()
            && !block.IsOutOfFlowPositioned()
            && !block.IsLayoutGridOrGridLanes()
            && !block.IsFlexibleBox()
            && !block.IsLayoutCustom()
    }

    // cpp: layoutng/internal/block_node.cc:1020-1035
    pub fn IsInlineFormattingContextRoot(&self, first_child_out: *mut InlineNode) -> bool {
        let block = DynamicTo::<LayoutBlockFlow>(self.GetLayoutBox());
        if !block.is_null() && unsafe { &*block }.ChildrenInline() {
            let first_child = self.FirstChild();
            if first_child.IsInline() {
                if !first_child_out.is_null() {
                    unsafe { *first_child_out = InlineNode { base: first_child } };
                }
                return true;
            }
        }
        false
    }

    // cpp: layoutng/internal/block_node.cc:1037-1039
    pub fn IsInlineLevel(&self) -> bool {
        unsafe { &*self.GetLayoutBox() }.IsInline()
    }

    // cpp: layoutng/internal/block_node.cc:1041-1043
    pub fn IsInTopOrViewTransitionLayer(&self) -> bool {
        unsafe { &*self.GetLayoutBox() }.IsInTopOrViewTransitionLayer()
    }

    // cpp: layoutng/internal/block_node.cc:1045-1074
    pub fn GetReplacedAspectRatio(&self) -> LogicalSize {
        debug_assert!(self.IsReplaced());
        let ar_type = self.Style().AspectRatio().GetType();
        if ar_type == EAspectRatioType::kRatio {
            return self.Style().LogicalAspectRatio();
        }
        if !unsafe { &*self.GetLayoutBox() }.ShouldApplyAnySizeContainment() {
            let sizing_info = self.base.ReplacedNaturalSizingInfo();
            if !sizing_info.aspect_ratio.IsEmpty() {
                return ToLogicalSize(sizing_info.aspect_ratio, self.Style().GetWritingMode());
            }
        }
        if ar_type == EAspectRatioType::kAutoAndRatio {
            return self.Style().LogicalAspectRatio();
        }
        LogicalSize::default()
    }

    // cpp: layoutng/internal/block_node.cc:1076-1082
    pub fn HasNonVisibleBlockOverflow(&self) -> bool {
        let clip_axes = self.GetOverflowClipAxes();
        if self.Style().IsHorizontalWritingMode() {
            return clip_axes & kOverflowClipY != kNoOverflowClip;
        }
        clip_axes & kOverflowClipX != kNoOverflowClip
    }
}

// cpp: layoutng/internal/block_node.h:264-273
pub struct DevtoolsReadonlyLayoutScope;

// cpp: layoutng/internal/block_node.cc:1220-1233
static G_DEVTOOLS_LAYOUT: AtomicBool = AtomicBool::new(false);

impl DevtoolsReadonlyLayoutScope {
    pub fn InDevtoolsLayout() -> bool {
        G_DEVTOOLS_LAYOUT.load(Ordering::Relaxed)
    }

    pub fn new() -> Self {
        debug_assert!(!Self::InDevtoolsLayout());
        G_DEVTOOLS_LAYOUT.store(true, Ordering::Relaxed);
        Self
    }
}

impl Drop for DevtoolsReadonlyLayoutScope {
    fn drop(&mut self) {
        debug_assert!(Self::InDevtoolsLayout());
        G_DEVTOOLS_LAYOUT.store(false, Ordering::Relaxed);
    }
}

// cpp: layoutng/internal/block_node.cc:674-684
fn IntrinsicFragmentGeometry<'a>(
    cached: &'a mut Option<FragmentGeometry>,
    constraint_space: &ConstraintSpace,
    node: &BlockNode,
) -> &'a FragmentGeometry {
    cached.get_or_insert_with(|| {
        CalculateInitialFragmentGeometry(constraint_space, node, std::ptr::null(), true)
    })
}

// cpp: layoutng/internal/block_node.cc:78-80
fn HasInlineChildren(block_flow: *const LayoutBlockFlow) -> bool {
    let block_flow = unsafe { &*block_flow };
    !block_flow.FirstChild().is_null() && block_flow.ChildrenInline()
}

// cpp: layoutng/internal/block_node.cc:82-87
fn UpdateListMarkerText(item: &mut LayoutObject) {
    item.UpdateListMarkerText();
}

// cpp: layoutng/internal/block_node.cc:91-112
fn SelectAlgorithm<'a>(
    algorithms: &'a LayoutAlgorithmSet,
    params: &LayoutAlgorithmParams<'_>,
) -> Option<&'a BlockAlgorithm> {
    let box_ = unsafe { &*params.node.GetLayoutBox() };
    if box_.IsFlexibleBox() {
        return algorithms.flex.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsTable() {
        return algorithms.table.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsTableRow() {
        return algorithms.table.as_deref().map(|table| table.Row());
    }
    if box_.IsTableSection() {
        return algorithms.table.as_deref().map(|table| table.Section());
    }
    if box_.IsLayoutCustom() {
        return algorithms.custom.as_deref();
    }
    if box_.IsMathML() {
        return algorithms.mathml.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsLayoutGrid() {
        return algorithms.grid.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsLayoutGridLanes() {
        return algorithms.grid_lanes.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsLayoutReplaced() {
        return algorithms.replaced.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsFieldset() {
        return algorithms.fieldset.as_deref().map(|engine| engine as &BlockAlgorithm);
    }
    if box_.IsFrameSet() {
        return algorithms.frameset.as_deref();
    }
    if box_.IsMulticolContainer() {
        // Blink core/layout/block_node.cc:181. A multicol container must
        // use the selected column engine for both intrinsic sizing and layout.
        return Some(algorithms.RequireMulticol());
    }
    if box_.Parent().is_null() && params.node.IsPaginatedRoot() {
        return Some(algorithms.RequirePaged());
    }
    algorithms.block.as_deref().map(|engine| engine as &BlockAlgorithm)
}

// cpp: layoutng/internal/block_node.cc:114-120
fn LayoutWithAlgorithm(params: &LayoutAlgorithmParams) -> *const LayoutResult {
    LayoutPassScope::WithAlgorithms(|algorithms| {
        let algorithm = SelectAlgorithm(algorithms, params)
            .expect("LayoutNG algorithm for this node was not assembled");
        // The view can keep its cached page sequence on a clean pass.
        // A new root layout replaces it, including the return to screen.
        if params.node.IsView() && !DisableLayoutSideEffectsScope::IsDisabled() {
            let view = params.node.GetLayoutBox().cast::<super::super::layout_view::LayoutView>();
            unsafe { &mut *view }.DestroyAnonymousPageLayoutObjects();
        }
        algorithm.Layout(params)
    })
}

// cpp: layoutng/internal/block_node.cc:122-129
fn ComputeMinMaxSizesWithAlgorithm(
    params: &LayoutAlgorithmParams,
    float_input: &MinMaxSizesFloatInput,
) -> MinMaxSizesResult {
    LayoutPassScope::WithAlgorithms(|algorithms| {
        SelectAlgorithm(algorithms, params)
            .expect("LayoutNG intrinsic-size algorithm was not assembled")
            .Measure(BlockMeasureParams { params, float_input })
    })
}

// cpp: layoutng/internal/block_node.cc:131-190
fn CanUseCachedIntrinsicInlineSizes(
    constraint_space: &ConstraintSpace,
    float_input: &MinMaxSizesFloatInput,
    node: &BlockNode,
) -> bool {
    let box_ = unsafe { &*node.GetLayoutBox() };
    if box_.IntrinsicLogicalWidthsDirty() {
        return false;
    }
    if float_input.float_left_inline_size != LayoutUnit::default()
        || float_input.float_right_inline_size != LayoutUnit::default()
    {
        return false;
    }
    let style = node.Style();
    if style.MayHavePadding()
        && (style.PaddingTop().HasPercent()
            || style.PaddingRight().HasPercent()
            || style.PaddingBottom().HasPercent()
            || style.PaddingLeft().HasPercent())
    {
        return false;
    }
    if node.IsTableCell()
        && *box_.IntrinsicLogicalWidthsBorderSizes() != constraint_space.TableCellBorders()
    {
        return false;
    }
    if node.IsGrid() || node.IsGridLanes() {
        if style.LogicalMinWidth().HasPercentOrStretch()
            || style.LogicalMaxWidth().HasPercentOrStretch()
        {
            return false;
        }
        if !style.AspectRatio().IsAuto()
            && (style.LogicalMinHeight().HasPercentOrStretch()
                || style.LogicalMaxHeight().HasPercentOrStretch())
        {
            return false;
        }
    }
    if node.IsFlexibleBox()
        && style.ResolvedIsColumnFlexDirection()
        && !style.ResolvedIsFlexNowrap()
        && (style.LogicalMinHeight().HasPercentOrStretch()
            || style.LogicalMaxHeight().HasPercentOrStretch())
    {
        return false;
    }
    true
}

// cpp: layoutng/internal/block_node.cc:192-245
fn ContentMinimumInlineSize(
    block_node: &BlockNode,
    border_padding: &BoxStrut,
) -> Option<LayoutUnit> {
    if block_node.IsTable() {
        return None;
    }
    // `auto* marquee = DynamicTo<HTMLMarqueeElement>(GetDOMNode());
    // marquee && marquee->IsHorizontal()` (html_marquee_element.cc: the
    // direction attribute is neither "up" nor "down"), on the real element
    // under the Document lease.
    let horizontal_marquee = unsafe { &*block_node.GetLayoutBox() }
        .GetNode()
        .filter(|node| node.IsHTMLElement("marquee"))
        .is_some_and(|marquee| {
            let direction = marquee
                .FastGetAttribute("direction")
                .unwrap_or("left")
                .to_ascii_lowercase();
            direction != "up" && direction != "down"
        });
    if horizontal_marquee {
        return Some(border_padding.InlineSum());
    }
    let style = block_node.Style();
    let main_inline_size = style.LogicalWidth();
    if !main_inline_size.HasPercent() {
        return None;
    }
    let mut inline_size = MinimumValueForLength(main_inline_size, LayoutUnit::default());
    if style.BoxSizing() == EBoxSizing::kBorderBox {
        inline_size = std::cmp::max(border_padding.InlineSum(), inline_size);
    } else {
        inline_size += border_padding.InlineSum();
    }
    let node = unsafe { &*block_node.GetLayoutBox() }.GetNode();
    let apply_form_sizing =
        super::super::form_control_sizing_service::ApplyControlFixedSize(style, node);
    if block_node.IsTextControl() && apply_form_sizing {
        return Some(inline_size);
    }
    if node.is_some_and(|node| node.IsHTMLElement("select")) && apply_form_sizing {
        return Some(inline_size);
    }
    match node.and_then(|node| node.InputType()) {
        Some(dom_node::DOMInputType::kFile) if apply_form_sizing => Some(inline_size),
        Some(dom_node::DOMInputType::kRange) => Some(inline_size),
        _ => None,
    }
}
