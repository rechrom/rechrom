//! Update a prepared paragraph after an edit to a retained LayoutText.
use crate::items_builder::InlineItemsBuilder;
use crate::node::{
    collect_inlines_internal, InlineNodeAssociateItemsWithInlines, InlineNodeGetOffsetMapping,
};
use crate::segmentation::InlineNodeSegmentText;
use crate::shaping::InlineNodeShapeTextIncludingFirstLine;
use foundation::{ClearCollectionScope, MakeGarbageCollected, Member, String, TextOffsetMap};
use layout_base::internal::{
    inline_item::{InlineItem, InlineItems},
    inline_node::InlineNode,
    inline_node_data::InlineNodeData,
    layout_block_flow::LayoutBlockFlow,
    layout_text::LayoutText,
    text_diff_range::TextDiffRange,
};
use style_values::ETextSecurity;

// Chromium core/layout/inline/inline_node.cc:697-1000.
// The editor lives on the stack while collection installs the new paragraph.
// Only construct it after every reason to decline the update has been checked.
struct InlineNodeDataEditor {
    data_: *mut InlineNodeData,
    block_flow_: *mut LayoutBlockFlow,
}

impl InlineNodeDataEditor {
    fn Prepare(text: &LayoutText, replacement: &String) -> Option<(Self, String)> {
        let block_flow_ = text.FragmentItemsContainer();
        let block = unsafe { block_flow_.as_ref() }?;
        if block.NeedsCollectInlines()
            || block.NeedsLayout()
            || !block.HasPreparedLayoutInput()
            || block.IsLayoutTextCombine()
            || text.StyleRef().TextSecurity() != ETextSecurity::kNone
            || text.HasVariableLengthTransform()
            || text.HasBidiControlInlineItems()
        {
            return None;
        }
        let current = unsafe { block.GetInlineNodeData().as_ref() }?;
        if current.text_content.IsNull() || current.items.is_empty() {
            return None;
        }

        // Leave the old items attached when a length-changing transform
        // requires the full collection path.
        let mut offset_map = TextOffsetMap::default();
        let transformed = text.TransformAndSecureText(replacement, &mut offset_map);
        if !offset_map.IsEmpty() || InlineNodeGetOffsetMapping(block_flow_).is_null() {
            return None;
        }
        let data_ = unsafe { &mut *block_flow_ }.TakeInlineNodeData();
        Some((Self { data_, block_flow_ }, transformed))
    }

    // cpp: layoutng_inline/inline_node.cc:783-883
    fn Run(&mut self) {
        let new_data = unsafe { &*(&*self.block_flow_).GetInlineNodeData() };
        let old_data = unsafe { &*self.data_ };
        let old_text = &old_data.text_content;
        let new_text = &new_data.text_content;
        let diff = TextDiffRange::Between(old_text, new_text);
        diff.CheckValid(old_text, new_text);
        let start_offset = diff.offset;
        let end_offset = diff.OldEndOffset();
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

            let delta = i64::from(diff.new_size) - i64::from(diff.old_size);
            let delta = i32::try_from(delta).expect("inline text length delta exceeds i32");
            let inserted_end = diff.NewEndOffset();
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
            let current = unsafe { &*(*self.block_flow_).GetInlineNodeData() };
            debug_assert_eq!(last, current.text_content.length());
        }
    }
}

// cpp: layoutng_inline/inline_node.cc:1026-1070
pub(crate) fn InlineNodeSetTextWithOffset(
    text: &mut LayoutText,
    replacement: &String,
    diff: &TextDiffRange,
) -> bool {
    if !text.HasValidInlineItems() || !text.IsInLayoutNGInlineFormattingContext() {
        return false;
    }
    if diff.offset == 0 && diff.old_size == text.TransformedTextLength() {
        return false;
    }

    let Some((mut editor, new_text)) = InlineNodeDataEditor::Prepare(text, replacement) else {
        return false;
    };
    let previous_data = editor.data_;
    text.SetTextInternal(new_text);
    text.ClearHasNoControlItems();
    text.ClearHasVariableLengthTransform();

    let node = InlineNode::new(editor.block_flow_);
    let data = node.MutableData();
    unsafe { &mut *data }
        .items
        .reserve(unsafe { &*previous_data }.items.len());
    let previous_text = unsafe { &*previous_data }.text_content.clone();
    let mut builder = InlineItemsBuilder::new(
        editor.block_flow_,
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
