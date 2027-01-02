// core/layout/inline/ruby_utils.cc. Parse ruby columns and account for
// overhang while measuring the items that fit this line.
#![allow(non_snake_case)]

use layout_base::style_font::LayoutStyleFont as _;
use font_engine::shaping::HanKerning;
use font_engine::shaping::ShapeResult;
use font_engine::shaping::AdjustMidCluster;
use font_engine::shaping::ShapeResultView;
use font_engine::shaping::TextSpacingTrim;
use text_break::character::Character;
use text_break::unicode_category::Category;
use foundation::{kNotFound, unicode, HeapVector, LayoutUnit, RuntimeEnabledFeatures, String, StringView, WtfSizeT};
use style_values::{ERubyAlign, ERubyOverhang, TextEmphasisMark};
use layout_base::internal::inline_item::{InlineItem, InlineItemType, InlineItems};
use layout_base::internal::inline_item_result::{InlineItemResult, InlineItemResults};
use layout_style::style::computed_style::ComputedStyle;

use crate::ruby_column::InlineItemResultRubyColumn;
use crate::justification_utils::ComputeRubyBaseInset;
use crate::line_info::LineInfo;

const K_HAN_KERNING_HALF: f32 = 0.5;
const K_HAN_KERNING_QUARTER: f32 = 0.25;

// cpp: layoutng_inline/ruby_utils.cc:31-33
fn IsSpaceForRubyOverhang(ch: i32) -> bool {
    Category(ch) == unicode::kSeparator_Space
}

// Traverse code points while retaining UTF-16 offsets for ShapeResult
// and InlineItem, including across surrogate pairs.
fn CodePointAtAndNext(text: &StringView, index: &mut u32) -> i32 {
    let ch = text.CodePointAt(*index);
    *index += if ch > 0xffff { 2 } else { 1 };
    ch
}

fn CodePointAtAndPrevious(text: &StringView, start: u32, index: &mut u32) -> i32 {
    debug_assert!(*index > start);
    *index -= 1;
    let units = text.Span16();
    if *index > start
        && (0xdc00..=0xdfff).contains(&units[*index as usize])
        && (0xd800..=0xdbff).contains(&units[(*index - 1) as usize])
    {
        *index -= 1;
    }
    text.CodePointAt(*index)
}

fn CodePointAtOrZero(text: &StringView, index: u32) -> i32 {
    if index < text.length() {
        text.CodePointAt(index)
    } else {
        0
    }
}

// cpp: layoutng_inline/ruby_utils.cc:146-165
fn IsFullWidthGlyph(
    text_shape_result: &ShapeResult,
    font: &font_engine::description::SimpleFontData,
    text_content: &String,
    text_offset: u32,
) -> bool {
    let text_view = StringView::from(text_content);
    let character = CodePointAtOrZero(&text_view, text_offset);
    let code_unit_length = if character > 0xffff { 2 } else { 1 };
    let end_position = text_shape_result.PositionForOffset(
        text_offset + code_unit_length - text_shape_result.StartIndex(),
        AdjustMidCluster::kToEnd,
    );
    let start_position = text_shape_result.PositionForOffset(
        text_offset - text_shape_result.StartIndex(),
        AdjustMidCluster::kToEnd,
    );
    let glyph_width = (end_position - start_position).abs();
    let advance_min = font.PlatformData().size() * 0.9;
    glyph_width > advance_min
}

// cpp: layoutng_inline/ruby_utils.cc:167-186
fn CanTrimHanKerningOpen(
    shape_result: &ShapeResult,
    style: &ComputedStyle,
    text_content: &String,
    text_offset: u32,
) -> bool {
    let text_view = StringView::from(text_content);
    let character = CodePointAtOrZero(&text_view, text_offset);
    if !Character::MaybeHanKerningOpen(character) {
        return false;
    }
    let primary_font = unsafe { &*style.GetFont() }.PrimaryFont();
    if primary_font.is_null()
        || !IsFullWidthGlyph(
            shape_result,
            unsafe { &*primary_font },
            text_content,
            text_offset,
        )
    {
        return false;
    }
    let font_description = style.GetFontDescription();
    // The font_engine owner has not yet connected LocaleOrDefault and
    // SimpleFontData::HanKerningData; preserve both source calls here.
    let font_data = unsafe { &*primary_font }.HanKerningData(
        font_description.LocaleOrDefault(),
        style.IsHorizontalTypographicMode(),
    );
    if text_offset == 0 || font_description.GetTextSpacingTrim() == TextSpacingTrim::kSpaceAll {
        return true;
    }
    let kind = HanKerning::GetCharType(character as u16, &font_data);
    let mut previous_index = text_offset;
    let previous_character = CodePointAtAndPrevious(&text_view, 0, &mut previous_index);
    let previous_type = HanKerning::GetCharType(previous_character as u16, &font_data);
    !HanKerning::ShouldKern(kind, previous_type)
}

// cpp: layoutng_inline/ruby_utils.cc:188-204
fn CanTrimHanKerningClose(
    shape_result: &ShapeResult,
    style: &ComputedStyle,
    text_content: &String,
    text_offset: u32,
) -> bool {
    let text_view = StringView::from(text_content);
    let mut next_index = text_offset;
    let character = CodePointAtAndNext(&text_view, &mut next_index);
    if !Character::MaybeHanKerningClose(character) {
        return false;
    }
    let primary_font = unsafe { &*style.GetFont() }.PrimaryFont();
    if primary_font.is_null()
        || !IsFullWidthGlyph(
            shape_result,
            unsafe { &*primary_font },
            text_content,
            text_offset,
        )
    {
        return false;
    }
    let font_description = style.GetFontDescription();
    let font_data = unsafe { &*primary_font }.HanKerningData(
        font_description.LocaleOrDefault(),
        style.IsHorizontalTypographicMode(),
    );
    if next_index >= text_view.length()
        || font_description.GetTextSpacingTrim() == TextSpacingTrim::kSpaceAll
    {
        return true;
    }
    let kind = HanKerning::GetCharType(character as u16, &font_data);
    let next_character = CodePointAtOrZero(&text_view, next_index);
    let next_type = HanKerning::GetCharType(next_character as u16, &font_data);
    !HanKerning::ShouldKernLast(next_type, kind)
}

// cpp: layoutng_inline/ruby_utils.h:27-36
#[derive(Clone, Copy, Debug)]
pub struct RubyItemIndexes {
    pub column_start: WtfSizeT,
    pub base_end: WtfSizeT,
    pub annotation_start: WtfSizeT,
    pub column_end: WtfSizeT,
}

// cpp: layoutng_inline/ruby_utils.h:44-47
#[derive(Clone, Copy, Debug, Default)]
pub struct AnnotationOverhang {
    pub start: LayoutUnit,
    pub end: LayoutUnit,
}

// cpp: layoutng_inline/ruby_utils.cc:208-227
fn FindPreviousRubyIndex(items: &InlineItemResults, index: WtfSizeT) -> WtfSizeT {
    debug_assert!(index > 0);
    let mut previous_ruby_index = index - 1;
    while !items[previous_ruby_index as usize].IsRubyColumn() {
        let item_result = &items[previous_ruby_index as usize];
        let item_type = unsafe { &*item_result.item.Get() }.Type();
        if item_type != InlineItemType::kOpenTag
            && item_type != InlineItemType::kCloseTag
            && item_type != InlineItemType::kCloseRubyColumn
            && item_type != InlineItemType::kOpenRubyColumn
            && item_type != InlineItemType::kRubyLinePlaceholder
            && item_type != InlineItemType::kText
            && item_type != InlineItemType::kControl
        {
            return kNotFound;
        }
        if previous_ruby_index == 0 {
            return kNotFound;
        }
        previous_ruby_index -= 1;
    }
    previous_ruby_index
}

// cpp: layoutng_inline/ruby_utils.h:38-42
// cpp: layoutng_inline/ruby_utils.cc:231-260
pub fn ParseRubyInInlineItems(items: &InlineItems, start_item_index: WtfSizeT) -> RubyItemIndexes {
    assert!(start_item_index < items.size());
    assert_eq!(
        unsafe { &*items[start_item_index as usize].Get() }.Type(),
        InlineItemType::kOpenRubyColumn
    );
    let mut indexes = RubyItemIndexes {
        column_start: start_item_index,
        base_end: kNotFound,
        annotation_start: kNotFound,
        column_end: kNotFound,
    };
    let mut index = start_item_index + 1;
    while index < items.size() {
        let item = unsafe { &*items[index as usize].Get() };
        if item.Type() == InlineItemType::kCloseRubyColumn {
            if indexes.base_end == kNotFound {
                debug_assert_eq!(indexes.annotation_start, kNotFound);
                indexes.base_end = index;
            } else {
                debug_assert_ne!(indexes.annotation_start, kNotFound);
            }
            indexes.column_end = index;
            return indexes;
        }
        if item.Type() == InlineItemType::kOpenTag
            && unsafe { &*item.GetLayoutObject() }.IsInlineRubyText()
        {
            debug_assert_eq!(indexes.base_end, kNotFound);
            debug_assert_eq!(indexes.annotation_start, kNotFound);
            indexes.base_end = index;
            indexes.annotation_start = index;
        } else if item.Type() == InlineItemType::kOpenRubyColumn {
            let sub_indexes = ParseRubyInInlineItems(items, index);
            index = sub_indexes.column_end;
        }
        index += 1;
    }
    unreachable!("ruby column must have a closing item")
}

// cpp: layoutng_inline/ruby_utils.h:59-68
// cpp: layoutng_inline/ruby_utils.cc:262-438
pub fn GetOverhangForLines(
    ruby_size: LayoutUnit,
    base_line: &LineInfo,
    annotation_line_list: &HeapVector<LineInfo, 1>,
    line_info: &LineInfo,
    ruby_index: WtfSizeT,
) -> AnnotationOverhang {
    let mut overhang = AnnotationOverhang::default();
    let base_line_style = base_line.LineStyle();
    let ruby_align = base_line_style.RubyAlign();
    if ruby_align == ERubyAlign::kSpaceBetween {
        return overhang;
    }

    let mut half_width_of_annotation_font = LayoutUnit::default();
    for annotation_line in annotation_line_list {
        if annotation_line.Width() == ruby_size {
            half_width_of_annotation_font =
                LayoutUnit::from_f32(annotation_line.LineStyle().FontSize() as f32 / 2.0);
            break;
        }
    }
    if half_width_of_annotation_font == LayoutUnit::default() {
        return overhang;
    }
    let space = ruby_size - base_line.Width();
    if space <= LayoutUnit::default() {
        return overhang;
    }

    let ruby_base_inset = ComputeRubyBaseInset(space, base_line);
    if base_line_style.RubyOverhang() != ERubyOverhang::kSpaces {
        if ruby_align == ERubyAlign::kStart {
            overhang.end = space.min(half_width_of_annotation_font);
            return overhang;
        }
        let Some(inset) = ruby_base_inset else {
            return overhang;
        };
        overhang.start = inset.min(half_width_of_annotation_font);
        overhang.end = overhang.start;
        return overhang;
    }

    if ruby_index == 0 {
        let Some(inset) = ruby_base_inset else {
            return overhang;
        };
        overhang.end = if ruby_align == ERubyAlign::kStart {
            space.min(half_width_of_annotation_font)
        } else {
            inset
        };
        return overhang;
    }

    let items = line_info.Results();
    let mut previous_index = ruby_index - 1;
    while previous_index > 0
        && matches!(
            unsafe { &*items[previous_index as usize].item.Get() }.Type(),
            InlineItemType::kOpenTag | InlineItemType::kCloseTag
        )
    {
        previous_index -= 1;
    }

    let mut previous_ruby_overhang_end = LayoutUnit::default();
    let previous_ruby_index = FindPreviousRubyIndex(items, ruby_index);
    if previous_ruby_index != kNotFound {
        let column = items[previous_ruby_index as usize].ruby_column.Get()
            as *const InlineItemResultRubyColumn;
        previous_ruby_overhang_end = unsafe { &*column }.end_overhang;
    }

    let mut space_overhang = LayoutUnit::default();
    let mut previous_item_inline_size_sum = LayoutUnit::default();
    let mut space_start_offset = 0;
    let text_content = &line_info.ItemsData().text_content;
    let text_view = StringView::from(text_content);
    loop {
        let previous_item = &items[previous_index as usize];
        previous_item_inline_size_sum += previous_item.inline_size;
        let previous_item_text_offset = previous_item.TextOffset();
        let item = unsafe { &*previous_item.item.Get() };
        if item.Type() == InlineItemType::kControl {
            space_overhang += previous_item.inline_size;
            space_start_offset = previous_item_text_offset.start;
        } else if item.Type() == InlineItemType::kText {
            space_start_offset = previous_item_text_offset.end;
            while space_start_offset > previous_item_text_offset.start {
                let mut previous_space_start_offset = space_start_offset;
                let previous_character = CodePointAtAndPrevious(
                    &text_view,
                    previous_item_text_offset.start,
                    &mut previous_space_start_offset,
                );
                if !IsSpaceForRubyOverhang(previous_character) {
                    break;
                }
                space_start_offset = previous_space_start_offset;
            }
            if space_start_offset == previous_item_text_offset.end {
                break;
            }
            if space_start_offset == previous_item_text_offset.start {
                space_overhang += previous_item.inline_size;
            } else if !item.TextShapeResult().is_null() {
                let space_shape_result = ShapeResultView::CreateFromResultRange(
                    item.TextShapeResult(),
                    space_start_offset,
                    previous_item_text_offset.end,
                );
                space_overhang += LayoutUnit::from_f32(unsafe { &*space_shape_result }.Width());
                break;
            } else {
                break;
            }
        } else {
            break;
        }

        if previous_index == 0 {
            previous_index = kNotFound;
            break;
        }
        previous_index -= 1;
    }

    let mut kerning_overhang = LayoutUnit::default();
    if previous_index != kNotFound {
        let previous_item = &items[previous_index as usize];
        let item = unsafe { &*previous_item.item.Get() };
        if item.Type() == InlineItemType::kText
            && space_start_offset > previous_item.TextOffset().start
        {
            let previous_item_style = unsafe { &*item.Style() };
            let mut last_non_space_index = space_start_offset;
            let last_non_space_character =
                CodePointAtAndPrevious(&text_view, 0, &mut last_non_space_index);
            let font_size = LayoutUnit::from_f32(previous_item_style.FontSize() as f32);
            if CanTrimHanKerningClose(
                unsafe { &*item.TextShapeResult() },
                previous_item_style,
                text_content,
                last_non_space_index,
            ) {
                kerning_overhang = LayoutUnit::from_f32(font_size.ToFloat() * K_HAN_KERNING_HALF);
            } else if Character::MaybeHanKerningMiddle(last_non_space_character) {
                kerning_overhang =
                    LayoutUnit::from_f32(font_size.ToFloat() * K_HAN_KERNING_QUARTER);
            }
        }
    }

    let Some(inset) = ruby_base_inset else {
        return overhang;
    };
    if ruby_align == ERubyAlign::kStart {
        overhang.end = space.min(inset * 2);
        return overhang;
    }
    overhang.start = inset.min(space_overhang + kerning_overhang);
    overhang.start =
        (previous_item_inline_size_sum - previous_ruby_overhang_end).min(overhang.start);
    overhang.end = inset;
    overhang
}

// cpp: layoutng_inline/ruby_utils.h:51-56
// cpp: layoutng_inline/ruby_utils.cc:440-447
pub fn GetOverhangForColumn(
    item: &InlineItemResult,
    line_info: &LineInfo,
    ruby_index: WtfSizeT,
) -> AnnotationOverhang {
    debug_assert!(item.IsRubyColumn());
    let column = unsafe { &*(item.ruby_column.Get() as *const InlineItemResultRubyColumn) };
    GetOverhangForLines(
        item.inline_size,
        &column.base_line,
        &column.annotation_line_list,
        line_info,
        ruby_index,
    )
}

// cpp: layoutng_inline/ruby_utils.h:70-75
// cpp: layoutng_inline/ruby_utils.cc:449-505
pub fn CanApplyStartOverhang(
    line_info: &LineInfo,
    ruby_index: WtfSizeT,
    ruby_style: &ComputedStyle,
    start_overhang: &mut LayoutUnit,
) -> bool {
    if *start_overhang <= LayoutUnit::default() {
        return false;
    }
    let items = line_info.Results();
    if ruby_index < 1 {
        return false;
    }
    let mut previous_index = ruby_index - 1;
    while previous_index > 0
        && matches!(
            unsafe { &*items[previous_index as usize].item.Get() }.Type(),
            InlineItemType::kOpenTag | InlineItemType::kCloseTag
        )
    {
        previous_index -= 1;
    }
    let previous_item = &items[previous_index as usize];
    let item = unsafe { &*previous_item.item.Get() };
    if ruby_style.RubyOverhang() == ERubyOverhang::kSpaces
        && item.Type() == InlineItemType::kControl
    {
        return true;
    }
    if item.Type() != InlineItemType::kText {
        return false;
    }
    let previous_item_style = unsafe { &*item.Style() };
    if previous_item_style.FontSize() > ruby_style.FontSize() {
        return false;
    }
    if RuntimeEnabledFeatures::TextEmphasisWithRubyEnabled()
        && previous_item_style.GetTextEmphasisMark() != TextEmphasisMark::kNone
        && previous_item_style.GetTextEmphasisLineLogicalSide() == ruby_style.GetRubyPosition()
    {
        return false;
    }
    if ruby_style.RubyOverhang() == ERubyOverhang::kSpaces {
        let text_content = &line_info.ItemsData().text_content;
        let text_view = StringView::from(text_content);
        let mut previous_character_index = previous_item.TextOffset().end;
        let previous_character = CodePointAtAndPrevious(
            &text_view,
            previous_item.TextOffset().start,
            &mut previous_character_index,
        );
        if !IsSpaceForRubyOverhang(previous_character)
            && !CanTrimHanKerningClose(
                unsafe { &*item.TextShapeResult() },
                previous_item_style,
                text_content,
                previous_character_index,
            )
            && !Character::MaybeHanKerningMiddle(previous_character)
        {
            return false;
        }
        return true;
    }
    *start_overhang = (*start_overhang).min(previous_item.inline_size / 2);
    true
}

// cpp: layoutng_inline/ruby_utils.h:77-84
// cpp: layoutng_inline/ruby_utils.cc:507-630
pub fn CommitPendingEndOverhang(
    text_item: &InlineItem,
    shape_result: &ShapeResult,
    line_info: &mut LineInfo,
) -> LayoutUnit {
    let text_content = line_info.ItemsData().text_content.clone();
    let items = line_info.MutableResults();
    if items.size() < 1 {
        return LayoutUnit::default();
    }
    debug_assert!(matches!(
        text_item.Type(),
        InlineItemType::kText | InlineItemType::kControl
    ));
    let mut index = items.size() - 1;
    let mut has_previous_text_or_control = false;
    while !items[index as usize].IsRubyColumn() {
        let item_type = unsafe { &*items[index as usize].item.Get() }.Type();
        if !matches!(
            item_type,
            InlineItemType::kOpenTag
                | InlineItemType::kCloseTag
                | InlineItemType::kCloseRubyColumn
                | InlineItemType::kOpenRubyColumn
                | InlineItemType::kRubyLinePlaceholder
                | InlineItemType::kText
                | InlineItemType::kControl
        ) {
            return LayoutUnit::default();
        }
        if matches!(item_type, InlineItemType::kText | InlineItemType::kControl) {
            has_previous_text_or_control = true;
        }
        if index == 0 {
            return LayoutUnit::default();
        }
        index -= 1;
    }
    let column_item = &mut items[index as usize];
    if column_item.pending_end_overhang <= LayoutUnit::default() {
        return LayoutUnit::default();
    }
    let column =
        unsafe { &mut *(column_item.ruby_column.Get() as *mut InlineItemResultRubyColumn) };
    let column_base_line_style = column.base_line.LineStyle() as *const ComputedStyle;
    let column_base_line_style = unsafe { &*column_base_line_style };
    if column_base_line_style.RubyOverhang() != ERubyOverhang::kSpaces
        && (has_previous_text_or_control || text_item.Type() == InlineItemType::kControl)
    {
        return LayoutUnit::default();
    }
    let text_style = unsafe { &*text_item.Style() };
    if column_base_line_style.FontSize() < text_style.FontSize() {
        return LayoutUnit::default();
    }
    if RuntimeEnabledFeatures::TextEmphasisWithRubyEnabled()
        && text_style.GetTextEmphasisMark() != TextEmphasisMark::kNone
        && text_style.GetTextEmphasisLineLogicalSide() == column_base_line_style.GetRubyPosition()
    {
        return LayoutUnit::default();
    }

    let end_item = column.base_line.MutableResults().last_mut().unwrap();
    if column_base_line_style.RubyOverhang() != ERubyOverhang::kSpaces {
        let text_inline_size = LayoutUnit::from_f32(shape_result.Width());
        let end_overhang = column_item.pending_end_overhang.min(text_inline_size / 2);
        end_item.margins.inline_end -= end_overhang;
        column_item.pending_end_overhang = LayoutUnit::default();
        return end_overhang;
    }

    let item_inline_size = LayoutUnit::from_f32(shape_result.Width());
    let end_overhang;
    let mut is_exhausted = false;
    if text_item.Type() == InlineItemType::kControl {
        end_overhang = item_inline_size.min(column_item.pending_end_overhang);
        column_item.pending_end_overhang -= end_overhang;
    } else {
        debug_assert_eq!(text_item.Type(), InlineItemType::kText);
        let text_view = StringView::from(&text_content);
        let mut space_end = text_item.StartOffset();
        while space_end < text_item.EndOffset() {
            let mut next_space_end = space_end;
            let character = CodePointAtAndNext(&text_view, &mut next_space_end);
            if !IsSpaceForRubyOverhang(character) {
                break;
            }
            space_end = next_space_end;
        }

        let space_overhang = if space_end == text_item.EndOffset() {
            item_inline_size
        } else {
            let space_view = ShapeResultView::CreateFromResultRange(
                shape_result,
                text_item.StartOffset(),
                space_end,
            );
            LayoutUnit::from_f32(unsafe { &*space_view }.Width())
        };
        let mut kerning_overhang = LayoutUnit::default();
        if space_end < text_item.EndOffset() {
            let font_size = text_style.FontSize() as f32;
            if CanTrimHanKerningOpen(shape_result, text_style, &text_content, space_end) {
                kerning_overhang = LayoutUnit::from_f32(font_size * K_HAN_KERNING_HALF);
            } else if Character::MaybeHanKerningMiddle(text_view.CodePointAt(space_end)) {
                kerning_overhang = LayoutUnit::from_f32(font_size * K_HAN_KERNING_QUARTER);
            }
        }
        end_overhang = column_item
            .pending_end_overhang
            .min(space_overhang + kerning_overhang);
        if space_end < text_item.EndOffset() {
            is_exhausted = true;
        } else {
            column_item.pending_end_overhang -= end_overhang;
        }
    }

    column.end_overhang += end_overhang;
    if is_exhausted {
        column_item.pending_end_overhang = LayoutUnit::default();
    }
    end_item.margins.inline_end -= end_overhang;
    end_overhang
}
