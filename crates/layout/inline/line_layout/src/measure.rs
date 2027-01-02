//! Intrinsic widths share the same line breaker as content layout.
use layout_base::style_font::LayoutStyleFont as _;
use crate::initial_letter_utils::CalculateInitialLetterBoxInlineSize;
use crate::inline_items_data::InlineItemsData;
use crate::leading_floats::LeadingFloats;
use crate::line_breaker::{LineBreaker, LineBreakerMode, MaxSizeCache};
use crate::line_info::LineInfo;
use crate::node::InlineNodeFontForTab;
use crate::ruby_column::InlineItemResultRubyColumn;
use foundation::blink_geometry::geometry::{InlineLayoutUnit, TextRunLayoutUnit};
use foundation::{LayoutUnit, Member, RuntimeEnabledFeatures, To, WritingMode};
use layout_base::internal::block_node::BlockNode;
use layout_base::internal::constraint_space::ConstraintSpace;
use layout_base::internal::constraint_space_builder_style::MinMaxConstraintSpaceBuilder;
use layout_base::internal::exclusions::exclusion_space::ExclusionSpace;
use layout_base::internal::exclusions::line_layout_opportunity::LineLayoutOpportunity;
use layout_base::internal::inline_item::{InlineItem, InlineItemType};
use layout_base::internal::inline_node::{FloatingObject, InlineNode};
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_input_node::MinMaxSizesFloatInput;
use layout_base::internal::length_utils::{ComputeMarginsFor, ComputeMinAndMaxContentContribution};
use layout_base::internal::min_max_sizes::{MinMaxSizes, MinMaxSizesResult};
use layout_style::style::computed_style::ComputedStyle;
use style_values::style_constants::{EClear, EFloat};

// cpp: layoutng_inline/inline_node.cc:2041-2101
struct FloatsMaxSize {
    floats_inline_size: LayoutUnit,
    floating_objects: Vec<FloatingObject>,
}

impl FloatsMaxSize {
    // cpp: layoutng_inline/inline_node.cc:2046-2050
    fn new(float_input: &MinMaxSizesFloatInput) -> Self {
        let floats_inline_size =
            float_input.float_left_inline_size + float_input.float_right_inline_size;
        debug_assert!(floats_inline_size >= LayoutUnit::default());
        Self {
            floats_inline_size,
            floating_objects: Vec::new(),
        }
    }

    // cpp: layoutng_inline/inline_node.cc:2052-2058
    fn add_float(
        &mut self,
        float_style: &ComputedStyle,
        style: &ComputedStyle,
        float_inline_max_size_with_margin: LayoutUnit,
    ) {
        self.floating_objects.push(FloatingObject {
            float_style: Member::from_ptr(float_style as *const _ as *mut _),
            style: Member::from_ptr(style as *const _ as *mut _),
            float_inline_max_size_with_margin,
        });
    }

    // cpp: layoutng_inline/inline_node.cc:2060-2096
    fn compute_max_size_for_line(
        &mut self,
        line_inline_size: LayoutUnit,
        mut max_inline_size: LayoutUnit,
    ) -> LayoutUnit {
        if self.floating_objects.is_empty() {
            return max_inline_size.max(line_inline_size);
        }

        let mut previous_float_type = EFloat::kNone;
        for floating_object in &self.floating_objects {
            let float_style = unsafe { &*floating_object.float_style.Get() };
            let style = unsafe { &*floating_object.style.Get() };
            let float_clear = float_style.ClearWithContainingStyle(style);
            if (previous_float_type == EFloat::kLeft
                && (float_clear == EClear::kBoth || float_clear == EClear::kLeft))
                || (previous_float_type == EFloat::kRight
                    && (float_clear == EClear::kBoth || float_clear == EClear::kRight))
            {
                max_inline_size = max_inline_size.max(line_inline_size + self.floats_inline_size);
                self.floats_inline_size = LayoutUnit::default();
            }

            self.floats_inline_size += floating_object
                .float_inline_max_size_with_margin
                .ClampNegativeToZero();
            previous_float_type = float_style.FloatingWithContainingStyle(style);
        }
        max_inline_size = max_inline_size.max(line_inline_size + self.floats_inline_size);
        self.floats_inline_size = LayoutUnit::default();
        self.floating_objects.clear();
        max_inline_size
    }
}

// C++ defines this helper inside ComputeContentSize. The raw float accumulator
// pointer keeps the same aliasing relationship while the enclosing loop also
// adds newly encountered floating items.
// cpp: layoutng_inline/inline_node.cc:2103-2260
struct MaxSizeFromMinSize<'a> {
    position: LayoutUnit,
    max_size: LayoutUnit,
    items_data: &'a InlineItemsData,
    next_item_index: usize,
    max_size_cache: *const MaxSizeCache,
    node: &'a InlineNode,
    floats: *mut FloatsMaxSize,
    is_after_break: bool,
    annotation_nesting_level: usize,
}

impl<'a> MaxSizeFromMinSize<'a> {
    // cpp: layoutng_inline/inline_node.cc:2121-2128
    fn new(
        items_data: &'a InlineItemsData,
        max_size_cache: *const MaxSizeCache,
        node: &'a InlineNode,
        floats: *mut FloatsMaxSize,
    ) -> Self {
        Self {
            position: LayoutUnit::default(),
            max_size: LayoutUnit::default(),
            items_data,
            next_item_index: 0,
            max_size_cache,
            node,
            floats,
            is_after_break: true,
            annotation_nesting_level: 0,
        }
    }

    // cpp: layoutng_inline/inline_node.cc:2133-2153
    fn add_text_until(&mut self, end_item_index: usize) {
        let items = &self.items_data.items[self.next_item_index..end_item_index];
        self.next_item_index = end_item_index;
        for item_ptr in items {
            let item = unsafe { &*item_ptr.Get() };
            if item.Type() == InlineItemType::kOpenTag
                && unsafe { &*item.GetLayoutObject() }.IsInlineRubyText()
            {
                self.annotation_nesting_level += 1;
            } else if item.Type() == InlineItemType::kCloseTag
                && unsafe { &*item.GetLayoutObject() }.IsInlineRubyText()
            {
                self.annotation_nesting_level -= 1;
            } else if item.Type() == InlineItemType::kText
                && item.Length() != 0
                && self.annotation_nesting_level == 0
            {
                let shape_result = item.TextShapeResult();
                debug_assert!(!shape_result.is_null());
                self.position += unsafe { &*shape_result }
                    .SnappedWidth()
                    .ClampNegativeToZero();
            }
        }
    }

    // cpp: layoutng_inline/inline_node.cc:2155-2164
    fn force_line_break(&mut self, line_info: &LineInfo) {
        assert!(line_info.EndItemIndex() as usize <= self.items_data.items.len());
        self.add_text_until(line_info.EndItemIndex() as usize);
        self.max_size = unsafe { &mut *self.floats }
            .compute_max_size_for_line(self.position.ClampNegativeToZero(), self.max_size);
        self.position = LayoutUnit::default();
        self.is_after_break = true;
    }

    // cpp: layoutng_inline/inline_node.cc:2166-2187
    fn add_tabulation_characters(&mut self, item: &InlineItem, length: u32) {
        debug_assert!(length >= 1);
        self.add_text_until(item.Index() as usize);
        let style_ptr = item.Style();
        debug_assert!(!style_ptr.is_null());
        let style = unsafe { &*style_ptr };
        let tab_size = style.GetTabSize();
        let font = if RuntimeEnabledFeatures::TabSizeAncestorEnabled() {
            unsafe { &*InlineNodeFontForTab(self.node) }
        } else {
            unsafe { &*style.GetFont() }
        };
        let font_data = font.PrimaryFontForTabSize();
        // Keep the same fixed-point rounding as ShapeResult tab shaping.
        let glyph_advance = TextRunLayoutUnit::FromFloatRound(font.TabWidthAt(
            font_data,
            tab_size,
            self.position.ToFloat(),
        ));
        let mut run_advance: InlineLayoutUnit = glyph_advance.To::<16, i64>();
        if length > 1 {
            let later_advance =
                TextRunLayoutUnit::FromFloatRound(font.TabWidth(font_data, tab_size));
            for _ in 1..length {
                run_advance += later_advance.To::<16, i64>();
            }
        }
        self.position += run_advance.ToCeil::<6, i32>().ClampNegativeToZero();
    }

    // cpp: layoutng_inline/inline_node.cc:2189-2193
    fn finish(&mut self) -> LayoutUnit {
        self.add_text_until(self.items_data.items.len());
        unsafe { &mut *self.floats }
            .compute_max_size_for_line(self.position.ClampNegativeToZero(), self.max_size)
    }

    // cpp: layoutng_inline/inline_node.cc:2195-2210
    fn compute_from_min_size(&mut self, line_info: &LineInfo) {
        if self.is_after_break {
            self.position += line_info.TextIndent();
            self.is_after_break = false;
        }
        self.compute_from_min_size_internal(line_info);
        if line_info.HasForcedBreak() {
            self.force_line_break(line_info);
        }
    }

    // cpp: layoutng_inline/inline_node.cc:2212-2260
    fn compute_from_min_size_internal(&mut self, line_info: &LineInfo) {
        for result in line_info.Results() {
            let item = unsafe { &*result.item.Get() };
            if item.Type() == InlineItemType::kText {
                continue;
            }
            if item.Type() == InlineItemType::kBlockInInline {
                debug_assert!(line_info.HasForcedBreak());
            }
            if item.Type() == InlineItemType::kAtomicInline
                || item.Type() == InlineItemType::kBlockInInline
            {
                self.position += unsafe { &*self.max_size_cache }[item.Index() as usize];
                continue;
            }
            if item.Type() == InlineItemType::kControl {
                let character =
                    self.items_data.text_content.Span16().unwrap()[item.StartOffset() as usize];
                if character == u16::from(b'\n') {
                    debug_assert!(line_info.HasForcedBreak());
                }
                if character == u16::from(b'\t') {
                    self.add_tabulation_characters(item, result.Length());
                    continue;
                }
            }
            if result.IsRubyColumn() {
                let column = unsafe {
                    &*result
                        .ruby_column
                        .Get()
                        .cast::<InlineItemResultRubyColumn>()
                };
                self.compute_from_min_size_internal(&column.base_line);
                continue;
            }
            self.position += result.inline_size;
        }
    }
}

// cpp: layoutng_inline/inline_node.cc:2009-2360
fn compute_content_size(
    node: InlineNode,
    container_writing_mode: WritingMode,
    space: &ConstraintSpace,
    float_input: &MinMaxSizesFloatInput,
    mode: LineBreakerMode,
    max_size_cache: *mut MaxSizeCache,
    max_size_out: *mut Option<LayoutUnit>,
    depends_on_block_constraints_out: *mut bool,
) -> LayoutUnit {
    let style = node.Style();
    let available_inline_size = match mode {
        LineBreakerMode::kMinContent => LayoutUnit::default(),
        LineBreakerMode::kContent => float_input.constrained_inline_size,
        LineBreakerMode::kMaxContent => LayoutUnit::Max(),
    };

    let mut empty_exclusion_space = ExclusionSpace::default();
    let empty_leading_floats = LeadingFloats::default();
    let line_opportunity = LineLayoutOpportunity::with_inline_size(available_inline_size);
    let mut result = LayoutUnit::default();
    let mut line_breaker = LineBreaker::new(
        node.clone(),
        mode,
        space,
        &line_opportunity,
        &empty_leading_floats,
        std::ptr::null(),
        std::ptr::null(),
        &mut empty_exclusion_space,
    );
    if mode != LineBreakerMode::kContent {
        line_breaker.SetIntrinsicSizeOutputs(max_size_cache, depends_on_block_constraints_out);
    }
    let items_data = line_breaker.ItemsData() as *const InlineItemsData;

    if node.IsInitialLetterBox() {
        let mut inline_size = LayoutUnit::default();
        let mut line_info = LineInfo::default();
        loop {
            line_breaker.NextLine(&mut line_info);
            if line_info.Results().is_empty() {
                break;
            }
            inline_size = inline_size.max(CalculateInitialLetterBoxInlineSize(&line_info));
            if line_breaker.IsFinished() {
                break;
            }
        }
        return inline_size;
    }

    let mut floats_max_size = FloatsMaxSize::new(float_input);
    let mut can_compute_max_size_from_min_size = true;
    // C++ constructs this helper for every mode, although it is used only
    // for min-content. Rust avoids dereferencing the null cache in content mode.
    let mut max_size_from_min_size = (mode == LineBreakerMode::kMinContent).then(|| {
        MaxSizeFromMinSize::new(
            unsafe { &*items_data },
            max_size_cache,
            &node,
            &mut floats_max_size,
        )
    });

    let mut line_info = LineInfo::default();
    loop {
        line_breaker.NextLine(&mut line_info);
        if line_info.Results().is_empty() {
            break;
        }

        let inline_size = line_info.Width();
        for item_result in line_info.Results() {
            let item = unsafe { &*item_result.item.Get() };
            if item.Type() != InlineItemType::kFloating {
                continue;
            }
            let floating_object = item.GetLayoutObject();
            debug_assert!(!floating_object.is_null() && unsafe { &*floating_object }.IsFloating());
            let float_node = BlockNode::new(To::<LayoutBox>(floating_object));

            let mut builder = MinMaxConstraintSpaceBuilder::new(space, style, &float_node, true);
            builder.SetAvailableBlockSize(space.AvailableSize().block_size);
            builder.SetPercentageResolutionBlockSize(if float_node.IsReplaced() {
                space.ReplacedChildPercentageResolutionBlockSize()
            } else {
                space.PercentageResolutionBlockSize()
            });
            let float_space = builder.ToConstraintSpace();

            let child_result = ComputeMinAndMaxContentContribution(
                style,
                &float_node,
                &float_space,
                MinMaxSizesFloatInput::default(),
            );
            let child_inline_margins =
                ComputeMarginsFor(&float_space, float_node.Style(), space).InlineSum();
            if !depends_on_block_constraints_out.is_null() {
                unsafe {
                    *depends_on_block_constraints_out |= child_result.depends_on_block_constraints;
                }
            }
            if mode == LineBreakerMode::kMinContent {
                result = result.max(child_result.sizes.min_size + child_inline_margins);
            }
            floats_max_size.add_float(
                float_node.Style(),
                style,
                child_result.sizes.max_size + child_inline_margins,
            );
        }

        if mode == LineBreakerMode::kMinContent {
            result = result.max(inline_size);
            can_compute_max_size_from_min_size = can_compute_max_size_from_min_size
                && !line_breaker.HasClonedBoxDecorations()
                && !line_info.MayHaveRubyOverhang();
            if can_compute_max_size_from_min_size {
                max_size_from_min_size
                    .as_mut()
                    .unwrap()
                    .compute_from_min_size(&line_info);
            }
        } else {
            result = floats_max_size.compute_max_size_for_line(inline_size, result);
        }
        if line_breaker.IsFinished() {
            break;
        }
    }

    if mode == LineBreakerMode::kMinContent && can_compute_max_size_from_min_size {
        if node.IsSvgText() {
            unsafe { *max_size_out = Some(result) };
            return result;
        }
        unsafe { *max_size_out = Some(max_size_from_min_size.as_mut().unwrap().finish()) };

        #[cfg(feature = "expensive_dchecks")]
        {
            let content_size = compute_content_size(
                node.clone(),
                container_writing_mode,
                space,
                float_input,
                LineBreakerMode::kMaxContent,
                max_size_cache,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            let max_size = unsafe { (*max_size_out).unwrap() };
            if !max_size.MightBeSaturated() && !content_size.MightBeSaturated() {
                debug_assert_eq!(max_size.Round(), content_size.Round());
            }
        }
    }

    let _ = container_writing_mode;
    result
}

// cpp: layoutng_inline/inline_node.cc:2362-2398
pub fn InlineNodeComputeMinMaxSizes(
    this: &InlineNode,
    container_writing_mode: WritingMode,
    space: &ConstraintSpace,
    float_input: &MinMaxSizesFloatInput,
) -> MinMaxSizesResult {
    debug_assert!(this.IsPrepareLayoutFinished());

    let mut max_size_cache = MaxSizeCache::default();
    let mut sizes = MinMaxSizes::default();
    let mut max_size = None;
    let mut depends_on_block_constraints = false;
    sizes.min_size = compute_content_size(
        this.clone(),
        container_writing_mode,
        space,
        float_input,
        LineBreakerMode::kMinContent,
        &mut max_size_cache,
        &mut max_size,
        &mut depends_on_block_constraints,
    );
    if this.Style().IsInShrinkToFitSubtree() {
        sizes.max_size = if float_input.constrained_inline_size <= sizes.min_size {
            sizes.min_size
        } else {
            compute_content_size(
                this.clone(),
                container_writing_mode,
                space,
                float_input,
                LineBreakerMode::kContent,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
    } else if let Some(cached_max_size) = max_size {
        sizes.max_size = cached_max_size;
    } else {
        sizes.max_size = compute_content_size(
            this.clone(),
            container_writing_mode,
            space,
            float_input,
            LineBreakerMode::kMaxContent,
            &mut max_size_cache,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    sizes.max_size = sizes.max_size.max(sizes.min_size);
    MinMaxSizesResult::new(sizes, depends_on_block_constraints)
}
