//! Resolve bidi levels, script runs and font orientation before shaping.
//! Inline items and their optional segment table belong to the current node.
use layout_base::style_font::LayoutStyleFont as _;
use font_engine::description::FontOrientation;
use font_engine::shaping::{
    FontFallbackPriority, RenderOrientation, RunSegmenter, RunSegmenterRange,
};
use foundation::{IsLtr, MakeGarbageCollected, Member, String, UnicodeBidi};
use layout_base::internal::inline_item::InlineItemType;
use layout_base::internal::inline_item_segment::{InlineItemSegment, InlineItemSegments};
use layout_base::internal::inline_node::InlineNode;
use layout_base::internal::inline_node_data::InlineNodeData;
use layout_base::internal::layout_input::TextDirection as InputTextDirection;
use text_break::bidi_paragraph::BidiParagraph;

// cpp: layoutng_inline/inline_node.cc:1239-1246
pub(crate) fn InlineNodeSegmentText(
    this: &InlineNode,
    data: *mut InlineNodeData,
    previous_data: *mut InlineNodeData,
) {
    InlineNodeSegmentBidiRuns(this, data);
    InlineNodeSegmentScriptRuns(this, data, previous_data);
    InlineNodeSegmentFontOrientation(this, data);
    let data = unsafe { &mut *data };
    if !data.segments.Get().is_null() {
        inline_runs::InlineItemSegmentsComputeItemIndex(
            unsafe { &mut *data.segments.Get() },
            &data.items,
        );
    }
}

// cpp: layoutng_inline/inline_node.cc:1249-1313
fn InlineNodeSegmentScriptRuns(
    this: &InlineNode,
    data: *mut InlineNodeData,
    previous_data: *mut InlineNodeData,
) {
    let data = unsafe { &mut *data };
    let text_content = data.text_content.clone();
    if text_content.empty() {
        data.segments.Clear();
        return;
    }

    if !previous_data.is_null() {
        let previous_data = unsafe { &*previous_data };
        if text_content == previous_data.text_content {
            if previous_data.segments.Get().is_null() {
                if let Some(previous_item) = previous_data
                    .items
                    .iter()
                    .find(|item| unsafe { &*item.Get() }.Type() == InlineItemType::kText)
                {
                    let packed_segment = unsafe { &*previous_item.Get() }.SegmentData();
                    for item_ptr in &data.items {
                        let item = unsafe { &mut *item_ptr.Get() };
                        if item.Type() == InlineItemType::kText {
                            item.SetPackedSegmentDataForInline(packed_segment);
                        }
                    }
                    data.segments.Clear();
                    return;
                }
            } else if this.IsHorizontalTypographicMode() {
                data.segments = previous_data.segments;
                return;
            }
        }
    }

    // BlinkString stores UTF-16 regardless of whether C++ String chose its
    // Latin-1 buffer; Latin-1 representability preserves the fast-path test.
    let is_latin1 = text_content
        .Span16()
        .is_some_and(|units| units.iter().all(|unit| *unit <= 0xff));
    if (is_latin1 || !data.HasNonOrc16BitCharacters()) && !data.is_bidi_enabled_ {
        if !data.items.is_empty() {
            let range = RunSegmenterRange {
                start: 0,
                end: text_content.length(),
                script: icu_text::USCRIPT_LATIN,
                render_orientation: RenderOrientation::kOrientationKeep,
                font_fallback_priority: FontFallbackPriority::kText,
            };
            crate::item::InlineItemSetSegmentData(&range, &mut data.items);
        }
        data.segments.Clear();
        return;
    }

    let mut segmenter = RunSegmenter::new(
        text_content.Span16().expect("non-null UTF-16 text"),
        FontOrientation::kHorizontal,
    );
    let mut range = RunSegmenterRange::default();
    let consumed = segmenter.Consume(&mut range);
    debug_assert!(consumed);
    if range.end == text_content.length() {
        crate::item::InlineItemSetSegmentData(&range, &mut data.items);
        data.segments.Clear();
        return;
    }

    if data.segments.Get().is_null() {
        data.segments = Member::from_ptr(MakeGarbageCollected(InlineItemSegments::default()));
    }
    inline_runs::InlineItemSegmentsComputeSegments(
        unsafe { &mut *data.segments.Get() },
        &mut segmenter,
        &mut range,
    );
    debug_assert_eq!(range.end, text_content.length());
}

// cpp: layoutng_inline/inline_node.cc:1315-1355
fn InlineNodeSegmentFontOrientation(this: &InlineNode, data: *mut InlineNodeData) {
    if this.IsHorizontalTypographicMode() {
        return;
    }

    let data = unsafe { &mut *data };
    let items = &data.base_.items;
    if items.is_empty() {
        return;
    }
    // The Rust string stores UTF-16 units already; C++ Ensure16Bit() needs no
    // additional conversion before the orientation iterator reads it.
    let text_content = &data.base_.text_content;
    let capacity = items.len() as u32 + text_content.length() / 10;
    let segments_member = &mut data.base_.segments;
    let mut segments = segments_member.Get();
    if !segments.is_null() {
        let segments_ref = unsafe { &mut *segments };
        debug_assert!(!segments_ref.IsEmpty());
        segments_ref.ReserveCapacity(capacity);
        debug_assert_eq!(text_content.length(), segments_ref.EndOffset());
    }
    let mut segment_index = 0;

    for item_ptr in items {
        let item = unsafe { &*item_ptr.Get() };
        if item.Type() == InlineItemType::kText
            && item.Length() != 0
            && unsafe { &*(*item.Style()).GetFont() }
                .GetFontDescription()
                .Orientation()
                == FontOrientation::kVerticalMixed
        {
            if segments.is_null() {
                segments = MakeGarbageCollected(InlineItemSegments::default());
                *segments_member = Member::from_ptr(segments);
                let segments_ref = unsafe { &mut *segments };
                segments_ref.ReserveCapacity(capacity);
                segments_ref.Append(InlineItemSegment::new_from_item(
                    text_content.length(),
                    item,
                ));
                debug_assert_eq!(text_content.length(), segments_ref.EndOffset());
            }
            segment_index = inline_runs::InlineItemSegmentsAppendMixedFontOrientation(
                unsafe { &mut *segments },
                text_content,
                item.StartOffset(),
                item.EndOffset(),
                segment_index,
            );
        }
    }
}

// cpp: layoutng_inline/inline_node.cc:1357-1487
fn InlineNodeSegmentBidiRuns(this: &InlineNode, data: *mut InlineNodeData) {
    let data = unsafe { &mut *data };
    if !data.is_bidi_enabled_ {
        data.SetBaseDirection(InputTextDirection::kLtr);
        return;
    }

    let block_style = this.Style();
    let base_direction = if block_style.GetUnicodeBidi() != UnicodeBidi::kPlaintext {
        Some(block_style.Direction())
    } else {
        None
    };
    let mut bidi = BidiParagraph::default();
    // BlinkString is already backed by UTF-16; C++ Ensure16Bit() is implicit.
    let text_content = data.text_content.clone();
    if !bidi.SetParagraph(&text_content, base_direction) {
        data.DisableBidi();
        return;
    }
    data.SetBaseDirection(if IsLtr(bidi.BaseDirection()) {
        InputTextDirection::kLtr
    } else {
        InputTextDirection::kRtl
    });
    if bidi.IsUnidirectional() && IsLtr(bidi.BaseDirection()) {
        data.is_bidi_enabled_ = false;
        return;
    }

    // Out-of-flow items have zero source length. Insert U+FFFC into the
    // temporary bidi paragraph so ICU treats them as neutral characters.
    struct OutOfFlowItem {
        text_offset: u32,
        #[cfg(feature = "expensive_dchecks")]
        level: u8,
    }
    let mut out_of_flow_items = Vec::<OutOfFlowItem>::new();
    let mut text_len = text_content.length();
    if data.HasFloatingOrOutOfFlowPositioned() {
        let text_units = text_content.Span16().expect("non-null UTF-16 text");
        let mut units = Vec::<u16>::new();
        let mut last_offset = 0usize;
        for item_ptr in data.items.iter() {
            let item = unsafe { &*item_ptr.Get() };
            if item.IsFloatingOrOutOfFlowPositioned() {
                let offset = item.StartOffset() as usize;
                if units.is_empty() {
                    units.reserve(text_len as usize + 16);
                }
                units.extend_from_slice(&text_units[last_offset..offset]);
                last_offset = offset;
                out_of_flow_items.push(OutOfFlowItem {
                    text_offset: units.len() as u32,
                    #[cfg(feature = "expensive_dchecks")]
                    level: 0,
                });
                units.push(0xfffc);
            }
        }
        debug_assert_eq!(units.is_empty(), out_of_flow_items.is_empty());
        if !units.is_empty() {
            units.extend_from_slice(&text_units[last_offset..]);
            let text_content_with_out_of_flow = String::from_utf16(&units);
            if !bidi.SetParagraph(&text_content_with_out_of_flow, base_direction) {
                data.DisableBidi();
                return;
            }
            text_len = text_content_with_out_of_flow.length();
            out_of_flow_items.push(OutOfFlowItem {
                text_offset: u32::MAX,
                #[cfg(feature = "expensive_dchecks")]
                level: 0,
            });
        }
    }

    let items = &mut data.items;
    let mut out_of_flow_item_index = 0usize;
    let mut item_index = 0u32;
    let mut start = 0u32;
    while start < text_len {
        debug_assert_eq!(
            unsafe { &*items[item_index as usize].Get() }.StartOffset(),
            start - out_of_flow_item_index as u32
        );
        let mut level = 0u8;
        let end = bidi.GetLogicalRun(start, &mut level);
        if out_of_flow_items.is_empty() {
            item_index =
                crate::item::InlineItemSetBidiLevelForItems(items, item_index, end, level, 0);
        } else {
            let mut num_out_of_flow_in_this_run = 0u32;
            while end > out_of_flow_items[out_of_flow_item_index].text_offset {
                #[cfg(feature = "expensive_dchecks")]
                {
                    out_of_flow_items[out_of_flow_item_index].level = level;
                }
                out_of_flow_item_index += 1;
                num_out_of_flow_in_this_run += 1;
            }
            item_index = crate::item::InlineItemSetBidiLevelForItems(
                items,
                item_index,
                end - out_of_flow_item_index as u32,
                level,
                num_out_of_flow_in_this_run,
            );
        }
        start = end;
    }

    #[cfg(feature = "expensive_dchecks")]
    {
        if !out_of_flow_items.is_empty() {
            debug_assert_eq!(out_of_flow_item_index, out_of_flow_items.len() - 1);
            out_of_flow_item_index = 0;
            for item_ptr in items.iter() {
                let item = unsafe { &*item_ptr.Get() };
                if item.IsFloatingOrOutOfFlowPositioned() {
                    debug_assert_eq!(
                        item.BidiLevel(),
                        out_of_flow_items[out_of_flow_item_index].level
                    );
                    out_of_flow_item_index += 1;
                }
            }
        }
        while (item_index as usize) < items.len()
            && unsafe { &*items[item_index as usize].Get() }.Length() == 0
        {
            item_index += 1;
        }
        debug_assert_eq!(item_index as usize, items.len());
    }
}
