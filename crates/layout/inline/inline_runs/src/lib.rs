//! Shared run metadata and UTF-16 range shaping for paragraph preparation,
//! line breaks and text fitting. FontEngine selects the actual shaper.
#![allow(non_snake_case, non_upper_case_globals)]

use font_engine::shaping::OrientationIterator;
use font_engine::{
    description::{Font, FontOrientation},
    shaping::{
        HarfBuzzShaper, RenderOrientation, RunSegmenter, RunSegmenterRange, ShapeOptions,
        ShapeResult,
    },
};
use foundation::{HeapVector, Member, String, TextDirection, TextOffsetMap};
use layout_base::internal::inline_item::InlineItem;
use layout_base::internal::inline_item_segment::{
    InlineItemSegment, InlineItemSegments, InlineItemSegmentsIterator,
};

// cpp: layoutng_inline/inline_item_segment.cc:18-34
const SCRIPT_BITS: u32 = InlineItemSegment::kScriptBits;
const PRIORITY_BITS: u32 = InlineItemSegment::kFontFallbackPriorityBits;
const ORIENTATION_BITS: u32 = InlineItemSegment::kRenderOrientationBits;
const ORIENTATION_MASK: u32 = (1 << ORIENTATION_BITS) - 1;
const _: () =
    assert!(InlineItemSegment::kSegmentDataBits == SCRIPT_BITS + ORIENTATION_BITS + PRIORITY_BITS);

// cpp: layoutng_inline/inline_item_segment.cc:36-44
fn SetRenderOrientation(value: u32, orientation: RenderOrientation) -> u32 {
    debug_assert_ne!(orientation, RenderOrientation::kOrientationInvalid);
    (value & !ORIENTATION_MASK) | u32::from(orientation != RenderOrientation::kOrientationKeep)
}

// cpp: layoutng_inline/inline_item_segment.cc:107-110
fn InlineItemSegmentsOffsetForSegment(
    segments: &InlineItemSegments,
    segment: &InlineItemSegment,
) -> u32 {
    if std::ptr::eq(segment, segments.segments_.as_ptr()) {
        0
    } else {
        unsafe { &*(segment as *const InlineItemSegment).sub(1) }.EndOffset()
    }
}

// cpp: layoutng_inline/inline_item_segment.cc:112-120
#[cfg(debug_assertions)]
fn InlineItemSegmentsCheckOffset(
    segments: &InlineItemSegments,
    offset: u32,
    segment: *const InlineItemSegment,
) {
    debug_assert!(segment.addr() >= segments.segments_.as_ptr().addr());
    debug_assert!(segment.addr() < segments.segments_.as_ptr_range().end.addr());
    debug_assert!(offset >= InlineItemSegmentsOffsetForSegment(segments, unsafe { &*segment }));
    debug_assert!(offset < unsafe { &*segment }.EndOffset());
}

// cpp: layoutng_inline/inline_item_segment.cc:131-160
fn InlineItemSegmentsRanges(
    segments: &InlineItemSegments,
    start_offset: u32,
    end_offset: u32,
    item_index: u32,
) -> InlineItemSegmentsIterator<'_> {
    debug_assert!(start_offset < end_offset);
    debug_assert!(end_offset <= segments.EndOffset());
    let mut segment_index = segments.items_to_segments_[item_index as usize] as usize;
    let segment = &segments.segments_[segment_index];
    debug_assert!(start_offset >= InlineItemSegmentsOffsetForSegment(segments, segment));
    let span = segments.segments_.as_slice();
    if start_offset < segment.EndOffset() {
        return InlineItemSegmentsIterator::new(
            start_offset,
            end_offset,
            span,
            segment_index as u32,
        );
    }
    let end_segment_index = if (item_index as usize + 1) < segments.items_to_segments_.len() {
        segments.items_to_segments_[item_index as usize + 1] as usize
    } else {
        segments.segments_.len()
    };
    assert!(end_segment_index > segment_index);
    assert!(end_segment_index <= segments.segments_.len());
    let relative = span[segment_index..end_segment_index]
        .partition_point(|segment| segment.EndOffset() <= start_offset);
    segment_index += relative;
    #[cfg(debug_assertions)]
    InlineItemSegmentsCheckOffset(segments, start_offset, &span[segment_index]);
    InlineItemSegmentsIterator::new(start_offset, end_offset, span, segment_index as u32)
}

// cpp: layoutng_inline/inline_item_segment.cc:162-169
pub fn InlineItemSegmentsComputeSegments(
    segments: &mut InlineItemSegments,
    segmenter: *mut RunSegmenter,
    range: *mut RunSegmenterRange,
) {
    segments.segments_.truncate(0);
    loop {
        segments
            .segments_
            .push(InlineItemSegment::new_from_range(unsafe { &*range }));
        if !unsafe { &mut *segmenter }.Consume(unsafe { &mut *range }) {
            break;
        }
    }
}

// cpp: layoutng_inline/inline_item_segment.cc:171-189
pub fn InlineItemSegmentsAppendMixedFontOrientation(
    segments: &mut InlineItemSegments,
    text_content: &String,
    mut start_offset: u32,
    mut end_offset: u32,
    mut segment_index: u32,
) -> u32 {
    debug_assert!(start_offset < end_offset);
    let text = text_content.Span16().expect("text content is null");
    let mut iterator = OrientationIterator::new(
        &text[start_offset as usize..end_offset as usize],
        FontOrientation::kVerticalMixed,
    );
    let original_start_offset = start_offset;
    let mut orientation = RenderOrientation::kOrientationInvalid;
    while iterator.Consume(&mut end_offset, &mut orientation) {
        end_offset += original_start_offset;
        segment_index = InlineItemSegmentsPopulateItemsFromFontOrientation(
            segments,
            start_offset,
            end_offset,
            orientation,
            segment_index,
        );
        start_offset = end_offset;
    }
    segment_index
}

// cpp: layoutng_inline/inline_item_segment.cc:191-223
fn InlineItemSegmentsPopulateItemsFromFontOrientation(
    segments: &mut InlineItemSegments,
    start_offset: u32,
    end_offset: u32,
    orientation: RenderOrientation,
    mut segment_index: u32,
) -> u32 {
    debug_assert!(start_offset < end_offset);
    debug_assert!(end_offset <= segments.segments_.last().unwrap().EndOffset());
    while start_offset >= segments.segments_[segment_index as usize].EndOffset() {
        segment_index += 1;
    }
    let previous_end = if segment_index == 0 {
        0
    } else {
        segments.segments_[(segment_index - 1) as usize].EndOffset()
    };
    if start_offset != previous_end {
        InlineItemSegmentsSplit(segments, segment_index, start_offset);
        segment_index += 1;
    }
    loop {
        let current_end = segments.segments_[segment_index as usize].EndOffset();
        let value = segments.segments_[segment_index as usize].segment_data_;
        segments.segments_[segment_index as usize].segment_data_ =
            SetRenderOrientation(value, orientation);
        if end_offset == current_end {
            segment_index += 1;
            break;
        }
        if end_offset < current_end {
            InlineItemSegmentsSplit(segments, segment_index, end_offset);
            segment_index += 1;
            break;
        }
        segment_index += 1;
    }
    segment_index
}

// cpp: layoutng_inline/inline_item_segment.cc:225-232
fn InlineItemSegmentsSplit(segments: &mut InlineItemSegments, index: u32, offset: u32) {
    let segment = &mut segments.segments_[index as usize];
    debug_assert!(offset < segment.EndOffset());
    let end_offset = segment.EndOffset();
    segment.end_offset_ = offset;
    let data = segment.segment_data_;
    segments
        .segments_
        .insert(index as usize + 1, InlineItemSegment::new(end_offset, data));
}

// cpp: layoutng_inline/inline_item_segment.cc:234-238
pub fn InlineItemSegmentsAdjustOffsets(segments: &mut InlineItemSegments, map: &TextOffsetMap) {
    for segment in segments.segments_.iter_mut() {
        segment.end_offset_ = map.MapOffset(segment.end_offset_);
    }
}

// cpp: layoutng_inline/inline_item_segment.cc:240-253
pub fn InlineItemSegmentsComputeItemIndex(
    segments: &mut InlineItemSegments,
    items: &HeapVector<Member<InlineItem>>,
) {
    debug_assert_eq!(
        unsafe { &*items.last().expect("empty inline items").Get() }.EndOffset(),
        segments.EndOffset()
    );
    let mut segment_index = 0;
    let mut item_index = 0;
    segments.items_to_segments_.resize(items.len(), 0);
    for item_ptr in items.iter() {
        let item = unsafe { &*item_ptr.Get() };
        while segment_index < segments.segments_.len()
            && item.StartOffset() >= segments.segments_[segment_index].EndOffset()
        {
            segment_index += 1;
        }
        segments.items_to_segments_[item_index] = segment_index as u32;
        item_index += 1;
    }
}

/// Use the item's packed run for a single script and orientation, or the
/// paragraph's segment table for mixed runs. Keep offsets in the original
/// UTF-16 context, even when a line break or a reused span cuts a run short.
/// Each caller applies its own spacing after shaping.
// core/layout/inline/inline_node.cc:298-314 and inline_item_segment.cc.
pub fn shape_item_range(
    shaper: &HarfBuzzShaper,
    font: &Font,
    item: &InlineItem,
    segments: Option<&InlineItemSegments>,
    range: std::ops::Range<u32>,
    options: ShapeOptions,
) -> *mut ShapeResult {
    let std::ops::Range { start, end } = range;
    debug_assert!(start < end);
    let direction = item.Direction();
    if let Some(segments) = segments {
        return InlineItemSegmentsShapeText(
            segments,
            shaper,
            font,
            direction,
            start,
            end,
            item.Index(),
            options,
        );
    }
    let segment = InlineItemSegment::UnpackSegmentData(start, end, item.SegmentData());
    shaper.ShapeSingleRange(font, direction, start, end, segment, options)
}

// cpp: layoutng_inline/inline_item_segment.cc:255-273
fn InlineItemSegmentsShapeText(
    segments: &InlineItemSegments,
    shaper: &HarfBuzzShaper,
    font: &Font,
    direction: TextDirection,
    start_offset: u32,
    end_offset: u32,
    item_index: u32,
    options: ShapeOptions,
) -> *mut ShapeResult {
    let mut ranges = Vec::<RunSegmenterRange>::new();
    let mut iterator = InlineItemSegmentsRanges(segments, start_offset, end_offset, item_index);
    while !iterator.IsDone() {
        ranges.push(*iterator.Get());
        iterator.Increment();
    }
    let result =
        shaper.ShapeWithRanges(font, direction, start_offset, end_offset, &ranges, options);
    debug_assert!(!result.is_null());
    debug_assert_eq!(unsafe { &*result }.StartIndex(), start_offset);
    debug_assert_eq!(unsafe { &*result }.EndIndex(), end_offset);
    result
}
