//! Collect inline items, prepare text and maintain editing offsets.
use crate::inline_items_data::InlineItemsData;
use crate::items_builder::{
    InlineItemsBuilder, InlineItemsBuilderForOffsetMapping, InlineItemsBuilderTemplate,
    InlineItemsMappingMode,
};
use crate::layout_counter::LayoutCounter;
use crate::offset_mapping::OffsetMapping;
use crate::segmentation::InlineNodeSegmentText;
use crate::shaping::{InlineNodeShapeText, InlineNodeShapeTextIncludingFirstLine};
use crate::text_diff_range::TextDiffRange;
use font_engine::description::{Font, FontWidthVariant};
use foundation::{
    ClearCollectionScope, DynamicTo, MakeGarbageCollected, Member, String, TextOffsetMap, To,
};
use layout_base::internal::inline_item::{InlineItem, InlineItemType, InlineItems};
use layout_base::internal::inline_node::InlineNode;
use layout_base::internal::inline_node_data::InlineNodeData;
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_inline::LayoutInline;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_text::LayoutText;
use layout_base::internal::layout_text_combine::LayoutTextCombine;
use layout_base::internal::svg_inline_node_data::SvgTextChunkOffsets;
use layout_base::internal::svg_text_attributes_request::SvgTextAttributesBuildRequest;
use style_values::ETextSecurity;

// cpp: layoutng_inline/inline_node.cc:190-205
fn calculate_width_for_text_combine(data: &InlineItemsData) -> f32 {
    data.items.iter().fold(0.0, |sum, item_ptr| {
        let item = unsafe { &*item_ptr.Get() };
        debug_assert!(matches!(
            item.Type(),
            InlineItemType::kText | InlineItemType::kBidiControl | InlineItemType::kControl
        ));
        let shape_result = item.TextShapeResult();
        if !shape_result.is_null() {
            unsafe { &*shape_result }.Width() + sum
        } else {
            0.0
        }
    })
}

// cpp: layoutng_inline/inline_node.cc:207-215
fn estimate_inline_items_count(block: &LayoutBlockFlow) -> u32 {
    let mut count = 0u32;
    let mut child = block.FirstChild();
    while !child.is_null() {
        count = count.wrapping_add(1);
        child = unsafe { &*child }.NextSibling();
    }
    count.wrapping_mul(4)
}

// cpp: layoutng_inline/inline_node.cc:217-224
fn estimate_offset_mapping_items_count(block: &LayoutBlockFlow) -> u32 {
    estimate_inline_items_count(block) / 4
}

// cpp: layoutng_inline/inline_node.cc:400-404
fn scaled_font(layout_text: &LayoutText) -> &Font {
    if layout_text.IsSVGInlineText() {
        return layout_text.ScaledFont();
    }
    unsafe { &*layout_text.StyleRef().GetFont() }
}

// cpp: layoutng_inline/inline_node.cc:406-547
// Both C++ template instantiations use this traversal; MappingMode retains
// their distinct mutation and offset-mapping behavior.
fn collect_inlines_internal<MappingMode: InlineItemsMappingMode>(
    builder: &mut InlineItemsBuilderTemplate<MappingMode>,
    previous_data: *const InlineNodeData,
) {
    let block = builder.GetLayoutBlockFlow();
    builder.EnterBlock(unsafe { &*block }.StyleRef());
    let mut node = unsafe { &*block }.FirstChild();

    let symbol =
        if unsafe { &*block }.IsListItem() || unsafe { &*block }.IsLayoutOutsideListMarker() {
            let object = unsafe { &*block };
            object.ListLayout().SymbolMarkerText(object)
        } else {
            std::ptr::null()
        };
    let mut inline_list_item_marker: *const LayoutObject = std::ptr::null();
    while !node.is_null() {
        let counter = DynamicTo::<LayoutCounter>(node);
        let layout_text = DynamicTo::<LayoutText>(node);
        if !counter.is_null() {
            let counter_ref = unsafe { &*counter };
            let font = counter_ref.StyleRef().GetFont();
            if !unsafe { &*font }.PrimaryFont().is_null() {
                if counter_ref.IsDirectionalSymbolMarker() {
                    let text = counter_ref.TransformedText();
                    let units = text.Span16().unwrap_or_default();
                    if units.len() <= 1 {
                        builder.AppendText(counter.cast(), previous_data);
                        builder.SetIsSymbolMarker();
                    } else {
                        builder.AppendTextString(&String::from_utf16(&units[..1]), counter.cast());
                        builder.SetIsSymbolMarker();
                        let separator = counter_ref.Separator();
                        let separator_units = separator.Span16();
                        let mut i = 1usize;
                        while i < units.len() {
                            if !separator_units.is_empty() {
                                debug_assert_eq!(
                                    separator_units,
                                    &units[i..i + separator_units.len()]
                                );
                                builder.AppendTextString(
                                    &String::from_utf16(separator_units),
                                    counter.cast(),
                                );
                                i += separator_units.len();
                                debug_assert!(i < units.len());
                            }
                            builder.AppendTextString(
                                &String::from_utf16(&units[i..i + 1]),
                                counter.cast(),
                            );
                            builder.SetIsSymbolMarker();
                            i += 1;
                        }
                    }
                } else {
                    builder.AppendText(counter.cast(), previous_data);
                }
            }
            builder.ClearNeedsLayout(node);
        } else if !layout_text.is_null() {
            if !scaled_font(unsafe { &*layout_text })
                .PrimaryFont()
                .is_null()
            {
                builder.AppendText(layout_text, previous_data);
                if symbol == node || inline_list_item_marker == node {
                    builder.SetIsSymbolMarker();
                }
            }
            builder.ClearNeedsLayout(node);
        } else if unsafe { &*node }.IsFloating() {
            builder.AppendFloating(node);
            if builder.ShouldAbort() {
                return;
            }
            builder.ClearInlineFragment(node);
        } else if unsafe { &*node }.IsOutOfFlowPositioned() {
            builder.AppendOutOfFlowPositioned(node);
            if builder.ShouldAbort() {
                return;
            }
            builder.ClearInlineFragment(node);
        } else if unsafe { &*node }.IsAtomicInline() {
            if unsafe { &*node }.IsLayoutOutsideListMarker() {
                builder.AppendOpaqueItem(InlineItemType::kListMarker, node);
            } else if unsafe { &*node }.IsInitialLetterBox() {
                builder.AppendOpaqueCharacter(InlineItemType::kInitialLetterBox, 0xfffc, node);
                builder.SetHasInititialLetterBox();
            } else {
                builder.AppendAtomicInline(node);
            }
            builder.ClearInlineFragment(node);
        } else {
            let layout_inline = DynamicTo::<LayoutInline>(node);
            if !layout_inline.is_null() {
                if unsafe { &*node }.IsInlineListItem() {
                    let item = unsafe { &mut *node };
                    item.UpdateListMarkerText();
                    inline_list_item_marker = item.ListLayout().SymbolMarkerText(item);
                }
                builder.UpdateShouldCreateBoxFragment(layout_inline);
                builder.EnterInline(layout_inline);
                let child = unsafe { &*layout_inline }.FirstChild();
                if !child.is_null() {
                    node = child;
                    continue;
                }
                builder.ExitInline(node);
                builder.ClearNeedsLayout(node);
            } else {
                debug_assert!(!unsafe { &*node }.IsInline());
                builder.AppendBlockInInline(node);
                builder.ClearInlineFragment(node);
            }
        }

        loop {
            let next = unsafe { &*node }.NextSibling();
            if !next.is_null() {
                node = next;
                break;
            }
            node = unsafe { &*node }.Parent();
            if node == block.cast() || node.is_null() {
                node = std::ptr::null_mut();
                break;
            }
            debug_assert!(unsafe { &*node }.IsInline());
            builder.ExitInline(node);
            builder.ClearNeedsLayout(node);
        }
    }
    builder.ExitBlock();
}

// cpp: core/layout/inline/inline_node.cc:1126-1159
pub fn InlineNodeCollectInlines(
    this: &InlineNode,
    data: *mut InlineNodeData,
    mut previous_data: *mut InlineNodeData,
) {
    let data_ref = unsafe { &mut *data };
    debug_assert!(data_ref.text_content.IsNull());
    debug_assert!(data_ref.items.is_empty());
    let block = this.GetLayoutBlockFlow();
    unsafe { &mut *block }.WillCollectInlines();

    let mut chunk_offsets: *const SvgTextChunkOffsets = std::ptr::null();
    if unsafe { &*block }.IsSVGText() {
        previous_data = std::ptr::null_mut();
        data_ref.svg_node_data_ = Member::default();
        let first_child = unsafe { &*block }.FirstChild();
        let layout_text = DynamicTo::<LayoutText>(first_child);
        let empty_or_one_char = first_child.is_null()
            || (!layout_text.is_null()
                && unsafe { &*layout_text }.NextSibling().is_null()
                && unsafe { &*layout_text }.TransformedTextLength() <= 1);
        if !empty_or_one_char {
            chunk_offsets = InlineNodeFindSvgTextChunks(this, unsafe { &mut *block }, data_ref);
        }
    }

    data_ref
        .items
        .reserve(estimate_inline_items_count(unsafe { &*block }) as usize);
    let previous_text = if previous_data.is_null() {
        String::default()
    } else {
        unsafe { &*previous_data }.text_content.clone()
    };
    let mut builder =
        InlineItemsBuilder::new(block, &mut data_ref.items, &previous_text, chunk_offsets);
    collect_inlines_internal(&mut builder, previous_data);
    if unsafe { &*block }.IsSVGText() && data_ref.svg_node_data_.Get().is_null() {
        let svg = unsafe { &*block }.RequireSvgLayout();
        let text = builder.ToString();
        let request = SvgTextAttributesBuildRequest::new(this, &text, &data_ref.items);
        let result = svg.BuildTextAttributes(&request);
        data_ref.svg_node_data_ = Member::from_ptr(MakeGarbageCollected(result.data));
    }
    builder.DidFinishCollectInlines(data_ref);
}

// cpp: core/layout/inline/inline_node.cc:1166-1214
pub fn InlineNodeFindSvgTextChunks(
    this: &InlineNode,
    block: &mut LayoutBlockFlow,
    data: &mut InlineNodeData,
) -> *const SvgTextChunkOffsets {
    let mut items = layout_base::internal::inline_item::InlineItems::default();
    let _clear_scope = unsafe { ClearCollectionScope::new(&mut items) };
    items.reserve(estimate_inline_items_count(block) as usize);
    let mut items_builder = InlineItemsBuilderForOffsetMapping::new(
        block,
        &mut items,
        &String::default(),
        std::ptr::null(),
    );
    items_builder
        .GetOffsetMappingBuilder()
        .ReserveCapacity(estimate_offset_mapping_items_count(block));
    collect_inlines_internal(&mut items_builder, std::ptr::null());
    let ifc_text_content = items_builder.ToString();

    let svg = block.RequireSvgLayout();
    let request = SvgTextAttributesBuildRequest {
        node: this,
        text: &ifc_text_content,
        items: &items,
        include_ifc_offsets: true,
    };
    let result = svg.BuildTextAttributes(&request);
    data.svg_node_data_ = Member::from_ptr(MakeGarbageCollected(result.data));

    let mapping_builder = items_builder.GetOffsetMappingBuilder();
    assert!(mapping_builder.SetDestinationString(&ifc_text_content));
    let mapping = mapping_builder.Build();
    let svg_data = unsafe { &mut *data.svg_node_data_.Get() };
    for (index, char_data) in svg_data.character_data_list.iter().enumerate() {
        if !char_data.1.anchored_chunk || char_data.0 == 0 {
            continue;
        }
        let text_content_offset = result.ifc_text_content_offsets[index];
        let unit = unsafe { &*mapping }
            .GetLastMappingUnit(text_content_offset)
            .expect("SVG text chunk offset must map to a DOM unit");
        let layout_text = To::<LayoutText>(unit.GetLayoutObject() as *const LayoutObject);
        svg_data
            .chunk_offsets
            .entry(Member::from_ptr(layout_text))
            .or_default()
            .push(unit.ConvertTextContentToFirstDOMOffset(text_content_offset));
    }
    if svg_data.chunk_offsets.is_empty() {
        std::ptr::null()
    } else {
        &svg_data.chunk_offsets
    }
}

// cpp: layoutng_inline/inline_node.cc:1078-1089
pub fn InlineNodeComputeOffsetMappingIfNeeded(this: &InlineNode) -> *const OffsetMapping {
    debug_assert!(unsafe { &*this.GetLayoutBlockFlow() }.HasPreparedLayoutInput());
    let data = this.MutableData();
    if unsafe { &*data }.offset_mapping.Get().is_null() {
        debug_assert!(!unsafe { &*data }.text_content.IsNull());
        InlineNodeComputeOffsetMapping(this.GetLayoutBlockFlow(), data);
    }
    unsafe { &*data }.offset_mapping.Get()
}

// cpp: layoutng_inline/inline_node.cc:1092-1125
pub fn InlineNodeComputeOffsetMapping(block: *mut LayoutBlockFlow, data: *mut InlineNodeData) {
    let block_ref = unsafe { &*block };
    let data_ref = unsafe { &mut *data };
    debug_assert!(data_ref.offset_mapping.Get().is_null());
    debug_assert!(block_ref.HasPreparedLayoutInput());
    let svg_data = data_ref.svg_node_data_.Get();
    let chunk_offsets = if !svg_data.is_null() && !unsafe { &*svg_data }.chunk_offsets.is_empty() {
        &unsafe { &*svg_data }.chunk_offsets as *const SvgTextChunkOffsets
    } else {
        std::ptr::null()
    };

    let mut items = layout_base::internal::inline_item::InlineItems::default();
    let _clear_scope = unsafe { ClearCollectionScope::new(&mut items) };
    items.reserve(estimate_inline_items_count(block_ref) as usize);
    let mut builder = InlineItemsBuilderForOffsetMapping::new(
        block,
        &mut items,
        &data_ref.text_content,
        chunk_offsets,
    );
    builder
        .GetOffsetMappingBuilder()
        .ReserveCapacity(estimate_offset_mapping_items_count(block_ref));
    collect_inlines_internal(&mut builder, std::ptr::null());
    debug_assert!(!data_ref.text_content.IsNull());

    let mapping_builder = builder.GetOffsetMappingBuilder();
    data_ref.offset_mapping = Member::default();
    if mapping_builder.SetDestinationString(&data_ref.text_content) {
        data_ref.offset_mapping = Member::from_ptr(mapping_builder.Build());
        debug_assert!(!data_ref.offset_mapping.Get().is_null());
    }
}

// cpp: layoutng_inline/inline_node.cc:1128-1145
pub fn InlineNodeGetOffsetMapping(block: *mut LayoutBlockFlow) -> *const OffsetMapping {
    debug_assert!(unsafe { &*block }.HasPreparedLayoutInput());
    if unsafe { &*block }.NeedsLayout() {
        return std::ptr::null();
    }
    let node = InlineNode::new(block);
    assert!(node.IsPrepareLayoutFinished());
    InlineNodeComputeOffsetMappingIfNeeded(&node)
}

// cpp: layoutng_inline/inline_node.cc:722-1023
// The source keeps this editor on the stack. Raw owner pointers retain the
// address of the text and its old data while SetTextWithOffset mutates them.
struct InlineNodeDataEditor {
    data_: *mut InlineNodeData,
    block_flow_: *mut LayoutBlockFlow,
    layout_text_: *mut LayoutText,
}

impl InlineNodeDataEditor {
    // cpp: layoutng_inline/inline_node.cc:726-729
    fn new(layout_text: *mut LayoutText) -> Self {
        debug_assert!(unsafe { &*layout_text }.HasValidInlineItems());
        Self {
            data_: std::ptr::null_mut(),
            block_flow_: unsafe { &*layout_text }.FragmentItemsContainer(),
            layout_text_: layout_text,
        }
    }

    // cpp: layoutng_inline/inline_node.cc:733-733
    fn GetLayoutBlockFlow(&self) -> *mut LayoutBlockFlow {
        self.block_flow_
    }

    // cpp: layoutng_inline/inline_node.cc:737-781
    fn Prepare(&mut self) -> *mut InlineNodeData {
        let block = self.block_flow_;
        if block.is_null()
            || unsafe { &*block }.NeedsCollectInlines()
            || unsafe { &*block }.NeedsLayout()
            || !unsafe { &*block }.HasPreparedLayoutInput()
            || unsafe { &*block }.GetInlineNodeData().is_null()
        {
            return std::ptr::null_mut();
        }
        let current = unsafe { &*(&*block).GetInlineNodeData() };
        if current.text_content.IsNull() || current.items.is_empty() {
            return std::ptr::null_mut();
        }
        if unsafe { &*block }.IsLayoutTextCombine()
            || unsafe { &*self.layout_text_ }.StyleRef().TextSecurity() != ETextSecurity::kNone
            || unsafe { &*self.layout_text_ }.HasBidiControlInlineItems()
        {
            return std::ptr::null_mut();
        }
        let mapping = InlineNodeGetOffsetMapping(block);
        debug_assert!(!mapping.is_null());
        if !self.data_.is_null() {
            let data = unsafe { &mut *self.data_ };
            data.items.clear();
            data.text_content = String::default();
        }
        self.data_ = unsafe { &mut *block }.TakeInlineNodeData();
        self.data_
    }

    // cpp: layoutng_inline/inline_node.cc:783-883
    fn Run(&mut self) {
        let new_data = unsafe { &*(&*self.block_flow_).GetInlineNodeData() };
        let old_data = unsafe { &*self.data_ };
        let old_text = &old_data.text_content;
        let new_text = &new_data.text_content;
        let (start_offset, end_match_length) = self.MatchedLengths(old_text, new_text);
        let old_length = old_text.length();
        let new_length = new_text.length();
        debug_assert!(start_offset <= old_length - end_match_length);
        debug_assert!(start_offset <= new_length - end_match_length);
        let end_offset = old_length - end_match_length;
        debug_assert!(start_offset <= end_offset);
        let mut items = InlineItems::new();
        let _clear_scope = unsafe { ClearCollectionScope::new(&mut items) };
        let old_items = &old_data.items;
        items.reserve(old_items.len() + 3);
        let mut index = 0usize;
        while index < old_items.len()
            && unsafe { &*old_items[index].Get() }.EndOffset() < start_offset
        {
            items.push_back(old_items[index]);
            index += 1;
        }

        while index < old_items.len() {
            let old_item = unsafe { &*old_items[index].Get() };
            if old_item.StartOffset() < start_offset {
                let copied = self.CopyItemBefore(old_item, start_offset);
                items.push_back(Member::from_ptr(copied));
                let copied_end = unsafe { &*copied }.EndOffset();
                if copied_end < start_offset {
                    let gap = MakeGarbageCollected(old_item.clone_adjusted(
                        copied_end,
                        start_offset,
                        std::ptr::null(),
                    ));
                    items.push_back(Member::from_ptr(gap));
                }
            }

            while index < old_items.len()
                && unsafe { &*old_items[index].Get() }.EndOffset() < end_offset
            {
                index += 1;
            }
            if index == old_items.len() {
                break;
            }

            let delta = new_length as i64 - old_length as i64;
            let delta = i32::try_from(delta).expect("inline text length delta exceeds i32");
            let inserted_end = Self::AdjustOffset(end_offset, delta);
            let old_item = unsafe { &*old_items[index].Get() };
            if start_offset < inserted_end {
                let inserted = MakeGarbageCollected(old_item.clone_adjusted(
                    start_offset,
                    inserted_end,
                    std::ptr::null(),
                ));
                items.push_back(Member::from_ptr(inserted));
            }

            if end_offset < old_item.EndOffset() {
                let copied = self.CopyItemAfter(old_item, end_offset);
                let copied_start = unsafe { &*copied }.StartOffset();
                if end_offset < copied_start {
                    let gap = MakeGarbageCollected(old_item.clone_adjusted(
                        end_offset,
                        copied_start,
                        std::ptr::null(),
                    ));
                    items.push_back(Member::from_ptr(gap));
                    Self::ShiftItem(gap, delta);
                }
                items.push_back(Member::from_ptr(copied));
                Self::ShiftItem(copied, delta);
            }

            index += 1;
            while index < old_items.len() {
                let old_item = unsafe { &*old_items[index].Get() };
                debug_assert!(end_offset <= old_item.StartOffset());
                let copy = MakeGarbageCollected(old_item.clone());
                items.push_back(Member::from_ptr(copy));
                Self::ShiftItem(copy, delta);
                index += 1;
            }
            break;
        }

        if items.is_empty() {
            let first = unsafe { &*old_items[0].Get() };
            let item =
                MakeGarbageCollected(first.clone_adjusted(0, new_text.length(), std::ptr::null()));
            items.push_back(Member::from_ptr(item));
        } else {
            let last_end = unsafe { &*items.last().unwrap().Get() }.EndOffset();
            if last_end < new_text.length() {
                let last = unsafe { &*old_items.last().unwrap().Get() };
                let item = MakeGarbageCollected(last.clone_adjusted(
                    last_end,
                    new_text.length(),
                    std::ptr::null(),
                ));
                items.push_back(Member::from_ptr(item));
            }
        }

        self.VerifyItems(&items);
        let old_data = unsafe { &mut *self.data_ };
        old_data.items.clear();
        // C++ moves from `items` while its ClearCollectionScope remains live.
        // `take` leaves a valid empty vector for that scope's Drop.
        old_data.items = std::mem::take(&mut items);
        old_data.text_content = new_text.clone();
    }

    // cpp: layoutng_inline/inline_node.cc:151-189,886-902
    // C++ branches on 8-bit/16-bit storage to compare code units; the Rust
    // string always retains UTF-16 units, so one comparison covers all cases.
    fn MatchedLengths(&self, old_text: &String, new_text: &String) -> (u32, u32) {
        let old = old_text.Span16().unwrap_or_default();
        let new = new_text.Span16().unwrap_or_default();
        let start = old
            .iter()
            .zip(new.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let max_end = old.len().min(new.len()) - start;
        let end = old[old.len() - max_end..]
            .iter()
            .rev()
            .zip(new[new.len() - max_end..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        debug_assert!(start <= old.len() - end && start <= new.len() - end);
        (start as u32, end as u32)
    }

    // cpp: layoutng_inline/inline_node.cc:904-908
    fn AdjustOffset(offset: u32, delta: i32) -> u32 {
        if delta > 0 {
            offset + delta as u32
        } else {
            offset - (-delta) as u32
        }
    }

    // cpp: layoutng_inline/inline_node.cc:910-930
    fn CopyItemAfter(&self, item: &InlineItem, start_offset: u32) -> *mut InlineItem {
        debug_assert!(item.StartOffset() <= start_offset && start_offset < item.EndOffset());
        let safe_start = self.GetFirstSafeToReuse(item, start_offset);
        let end = item.EndOffset();
        if end == safe_start {
            return MakeGarbageCollected(item.clone_adjusted(start_offset, end, std::ptr::null()));
        }
        debug_assert!(safe_start < end);
        let shape = unsafe { &*item.TextShapeResult() }.SubRange(safe_start, end);
        MakeGarbageCollected(item.clone_adjusted(safe_start, end, shape))
    }

    // cpp: layoutng_inline/inline_node.cc:932-950
    fn CopyItemBefore(&self, item: &InlineItem, end_offset: u32) -> *mut InlineItem {
        debug_assert!(item.StartOffset() < end_offset && end_offset <= item.EndOffset());
        let safe_end = self.GetLastSafeToReuse(item, end_offset);
        let start = item.StartOffset();
        if safe_end <= start {
            return MakeGarbageCollected(item.clone_adjusted(start, end_offset, std::ptr::null()));
        }
        debug_assert!(safe_end < item.EndOffset());
        let shape = unsafe { &*item.TextShapeResult() }.SubRange(start, safe_end);
        MakeGarbageCollected(item.clone_adjusted(start, safe_end, shape))
    }

    // cpp: layoutng_inline/inline_node.cc:952-969
    fn GetFirstSafeToReuse(&self, item: &InlineItem, start_offset: u32) -> u32 {
        debug_assert!(item.StartOffset() <= start_offset && start_offset <= item.EndOffset());
        let end = item.EndOffset();
        let skip = 1;
        let shape = item.TextShapeResult();
        if shape.is_null() || unsafe { &*shape }.IsAppliedSpacing() || start_offset + skip >= end {
            return end;
        }
        unsafe { &*shape }.EnsurePositionData(true);
        unsafe { &*shape }.CachedNextSafeToBreakOffset(start_offset + skip)
    }

    // cpp: layoutng_inline/inline_node.cc:971-991
    fn GetLastSafeToReuse(&self, item: &InlineItem, end_offset: u32) -> u32 {
        debug_assert!(item.StartOffset() < end_offset && end_offset <= item.EndOffset());
        let start = item.StartOffset();
        let max_context = if unsafe { &*self.data_ }.text_content.Is8Bit() {
            2
        } else {
            10
        };
        let skip = max_context - 1;
        let shape = item.TextShapeResult();
        if shape.is_null() || unsafe { &*shape }.IsAppliedSpacing() || end_offset <= start + skip {
            return start;
        }
        unsafe { &*shape }.EnsurePositionData(true);
        unsafe { &*shape }.CachedPreviousSafeToBreakOffset(end_offset - skip)
    }

    // cpp: layoutng_inline/inline_node.cc:993-1003
    fn ShiftItem(item: *mut InlineItem, delta: i32) {
        if delta == 0 {
            return;
        }
        let item_ref = unsafe { &mut *item };
        let shape = item_ref.TextShapeResult();
        let start = Self::AdjustOffset(item_ref.StartOffset(), delta);
        let end = Self::AdjustOffset(item_ref.EndOffset(), delta);
        item_ref.SetOffset(start, end);
        if !shape.is_null() {
            item_ref.SetTextShapeResultForInline(unsafe { &*shape }.CopyAdjustedOffset(start));
        }
    }

    // cpp: layoutng_inline/inline_node.cc:1005-1020
    #[cfg_attr(not(debug_assertions), allow(unused_variables))]
    fn VerifyItems(&self, items: &InlineItems) {
        #[cfg(debug_assertions)]
        {
            if items.is_empty() {
                return;
            }
            let mut last = unsafe { &*items[0].Get() }.StartOffset();
            for member in items {
                let item = unsafe { &*member.Get() };
                debug_assert!(item.StartOffset() <= item.EndOffset());
                debug_assert_eq!(last, item.StartOffset());
                last = item.EndOffset();
                let shape = item.TextShapeResult();
                if !shape.is_null() {
                    debug_assert!(item.StartOffset() < item.EndOffset());
                    debug_assert_eq!(unsafe { &*shape }.StartIndex(), item.StartOffset());
                    debug_assert_eq!(unsafe { &*shape }.EndIndex(), item.EndOffset());
                }
            }
            let current = unsafe { &*unsafe { &*self.block_flow_ }.GetInlineNodeData() };
            debug_assert_eq!(last, current.text_content.length());
        }
    }
}

// cpp: layoutng_inline/inline_node.cc:1026-1070
pub fn InlineNodeSetTextWithOffset(
    layout_text: *mut LayoutText,
    mut new_text: String,
    diff: &TextDiffRange,
) -> bool {
    let text = unsafe { &mut *layout_text };
    if !text.HasValidInlineItems() || !text.IsInLayoutNGInlineFormattingContext() {
        return false;
    }
    let old_text = text.TransformedText().clone();
    if diff.offset == 0 && diff.old_size == old_text.length() {
        return false;
    }

    let mut editor = InlineNodeDataEditor::new(layout_text);
    let previous_data = editor.Prepare();
    if previous_data.is_null() {
        return false;
    }
    let mut offset_map = TextOffsetMap::default();
    new_text = text.TransformAndSecureText(&new_text, &mut offset_map);
    if !offset_map.IsEmpty() {
        return false;
    }
    text.SetTextInternal(new_text);
    text.ClearHasNoControlItems();
    text.ClearHasVariableLengthTransform();

    let node = InlineNode::new(editor.GetLayoutBlockFlow());
    let data = node.MutableData();
    unsafe { &mut *data }
        .items
        .reserve(unsafe { &*previous_data }.items.len());
    let previous_text = unsafe { &*previous_data }.text_content.clone();
    let mut builder = InlineItemsBuilder::new(
        editor.GetLayoutBlockFlow(),
        &mut unsafe { &mut *data }.items,
        &previous_text,
        std::ptr::null(),
    );
    text.ClearInlineItems();
    collect_inlines_internal(&mut builder, previous_data);
    builder.DidFinishCollectInlines(unsafe { &mut *data });
    editor.Run();
    InlineNodeSegmentText(&node, data, std::ptr::null_mut());
    InlineNodeShapeTextIncludingFirstLine(
        &node,
        data,
        &unsafe { &*previous_data }.text_content,
        &unsafe { &*previous_data }.items,
    );
    InlineNodeAssociateItemsWithInlines(&node, data);
    true
}

// cpp: layoutng_inline/inline_node.cc:80-83
pub fn InlineNodeInvalidatePrepareLayoutForTest(this: &mut InlineNode) {
    let block = this.GetLayoutBlockFlow();
    unsafe { &mut *block }.ResetInlineNodeData();
    debug_assert!(!this.IsPrepareLayoutFinished());
}

// cpp: layoutng_inline/inline_node.cc:131-135
pub fn InlineNodeMaybeDirtyData(this: &InlineNode) -> *const InlineNodeData {
    debug_assert!(this.IsPrepareLayoutFinished());
    unsafe { &*this.GetLayoutBlockFlow() }.GetInlineNodeData()
}

// cpp: layoutng_inline/inline_node.cc:662-686
pub fn InlineNodePrepareLayoutIfNeeded(this: &InlineNode) {
    let mut previous_data: *mut InlineNodeData = std::ptr::null_mut();
    let block_flow = unsafe { &mut *this.GetLayoutBlockFlow() };
    if this.IsPrepareLayoutFinished() {
        if !block_flow.NeedsCollectInlines() {
            return;
        }
        // Text-combine calculates its font from the current text width, so
        // the previous inline data cannot be reused for that path.
        if !this.IsTextCombine() {
            previous_data = block_flow.TakeInlineNodeData();
        }
        block_flow.ResetInlineNodeData();
    }

    InlineNodePrepareLayout(this, previous_data);

    if !previous_data.is_null() {
        // The old GC allocation survives until collection; release its large
        // vectors and UTF-16 contents as soon as the new data is prepared.
        let previous_data = unsafe { &mut *previous_data };
        previous_data.items.clear();
        previous_data.text_content = String::default();
    }
}

// cpp: layoutng_inline/inline_node.cc:688-720
pub fn InlineNodePrepareLayout(this: &InlineNode, previous_data: *mut InlineNodeData) {
    let data = this.MutableData();
    debug_assert!(!data.is_null());
    InlineNodeCollectInlines(this, data, previous_data);
    InlineNodeSegmentText(this, data, previous_data);
    let previous_text = if previous_data.is_null() {
        std::ptr::null()
    } else {
        unsafe { &(&*previous_data).text_content }
    };
    InlineNodeShapeTextIncludingFirstLine(this, data, previous_text, std::ptr::null());
    InlineNodeAssociateItemsWithInlines(this, data);
    debug_assert_eq!(data, this.MutableData());

    let block_flow = unsafe { &mut *this.GetLayoutBlockFlow() };
    block_flow.ClearNeedsCollectInlines();
    if this.IsTextCombine() {
        InlineNodeAdjustFontForTextCombineUprightAll(this);
    }

    #[cfg(feature = "expensive_dchecks")]
    {
        let data = unsafe { &mut *data };
        debug_assert!(data.offset_mapping.Get().is_null());
        InlineNodeComputeOffsetMappingIfNeeded(this);
        debug_assert!(!data.offset_mapping.Get().is_null());
        data.offset_mapping.Clear();
    }
}

// cpp: layoutng_inline/inline_node.cc:1921-1953
pub fn InlineNodeAssociateItemsWithInlines(_this: &InlineNode, data: *mut InlineNodeData) {
    #[cfg(debug_assertions)]
    let mut associated_objects = std::collections::HashSet::new();
    let data = unsafe { &mut *data };
    let data_ptr = data as *mut InlineNodeData;
    let items = &data.items;
    let size = items.len();
    let mut i = 0usize;
    while i != size {
        let object = unsafe { &*items[i].Get() }.GetLayoutObject();
        let layout_text = DynamicTo::<LayoutText>(object);
        if !layout_text.is_null() && !unsafe { &*layout_text }.IsBR() {
            #[cfg(debug_assertions)]
            debug_assert!(associated_objects.insert(object));
            let layout_text = unsafe { &mut *layout_text };
            layout_text.ClearHasBidiControlInlineItems();
            let mut has_bidi_control = false;
            let begin = i;
            i += 1;
            while i != size {
                let item = unsafe { &*items[i].Get() };
                if item.GetLayoutObject() != object {
                    break;
                }
                if item.Type() == InlineItemType::kBidiControl {
                    has_bidi_control = true;
                }
                i += 1;
            }
            layout_text.SetInlineItems(data_ptr.cast::<InlineItemsData>(), begin, i - begin);
            if has_bidi_control {
                layout_text.SetHasBidiControlInlineItems();
            }
            continue;
        }
        i += 1;
    }
}

// cpp: layoutng_inline/inline_node.cc:1073-1076
pub fn InlineNodeEnsureData(this: &InlineNode) -> *const InlineNodeData {
    InlineNodePrepareLayoutIfNeeded(this);
    this.Data()
}

// cpp: layoutng_inline/inline_node.cc:2406-2415
#[cfg_attr(not(debug_assertions), allow(unused_variables))]
pub fn InlineNodeCheckConsistency(this: &InlineNode) {
    #[cfg(debug_assertions)]
    for item_ptr in &this.Data().items {
        let item = unsafe { &*item_ptr.Get() };
        let object = item.GetLayoutObject();
        let style = item.Style();
        debug_assert!(
            object.is_null()
                || style.is_null()
                || std::ptr::eq(style, unsafe { &*object }.StyleRef())
        );
    }
}

// cpp: layoutng_inline/inline_node.cc:2449-2495
pub fn InlineNodeAdjustFontForTextCombineUprightAll(this: &InlineNode) {
    debug_assert!(this.IsTextCombine());
    debug_assert!(this.IsPrepareLayoutFinished());
    let content_width = calculate_width_for_text_combine(this.ItemsData(false));
    if content_width == 0.0 {
        return;
    }
    let text_combine = To::<LayoutTextCombine>(this.GetLayoutBlockFlow());
    let text_combine_ref = unsafe { &mut *text_combine };
    let desired_width = text_combine_ref.DesiredWidth();
    text_combine_ref.ResetLayout();
    if desired_width == 0.0 || content_width <= desired_width {
        return;
    }

    let font = unsafe { &*this.Style().GetFont() };
    let font_selector = font.GetFontSelector();
    let mut description = font.GetFontDescription().clone();
    for width_variant in [
        FontWidthVariant::kHalfWidth,
        FontWidthVariant::kThirdWidth,
        FontWidthVariant::kQuarterWidth,
    ] {
        // cpp: font_engine/fonts/font_description.h:423-425
        description.SetWidthVariant(width_variant);
        let compressed_font =
            MakeGarbageCollected(Font::new_with_selector(description.clone(), font_selector));
        if unsafe { &*compressed_font }.PrimaryFont().is_null() {
            continue;
        }
        InlineNodeShapeText(
            this,
            this.MutableData().cast(),
            std::ptr::null(),
            std::ptr::null(),
            compressed_font,
        );
        if calculate_width_for_text_combine(this.ItemsData(false)) <= desired_width {
            text_combine_ref.SetCompressedFont(compressed_font);
            return;
        }
    }

    InlineNodeShapeText(
        this,
        this.MutableData().cast(),
        std::ptr::null(),
        std::ptr::null(),
        std::ptr::null(),
    );
    debug_assert_eq!(
        content_width,
        calculate_width_for_text_combine(this.ItemsData(false))
    );
    debug_assert_ne!(content_width, 0.0);
    text_combine_ref.SetScaleX(desired_width / content_width);
}
