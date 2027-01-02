//! Shape inline items and reuse compatible spans. FontEngine dispatches
//! each uncached run through the shaper on the resolved font.
use layout_base::style_font::LayoutStyleFont as _;
use crate::inline_items_data::{InlineItemsData, InlineItemsDataWithOffsetMap};
use crate::layout_counter::LayoutCounter;
use crate::text_auto_space::TextAutoSpace;
use font_engine::description::Font;
#[cfg(debug_assertions)]
use font_engine::description::{FontOrientation, FontWidthVariant};
use font_engine::shaping::{
    HarfBuzzShaper, ShapeCacheKey, ShapeOptions, ShapeRange, ShapeResult, ShapeResultSpacing,
    ShaperResult, ShouldTrimStartOfParagraph,
};
use foundation::{
    g_null_atom, ClearCollectionScope, HeapVector, LayoutUnit, MakeGarbageCollected, Member,
    RuntimeEnabledFeatures, String, TextDirection, TextOffsetMap,
};
use layout_base::internal::inline_item::{InlineItem, InlineItemType, InlineItems};
use layout_base::internal::inline_item_segment::InlineItemSegments;
use layout_base::internal::inline_node::InlineNode;
use layout_base::internal::inline_node_data::InlineNodeData;
#[cfg(debug_assertions)]
use layout_base::internal::layout_text_combine::LayoutTextCombine;
use layout_base::internal::style_variant::StyleVariant;
use layout_base::internal::text_item_type::TextItemType;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::EVerticalAlign;
use text_break::character::Character;

// cpp: layoutng_inline/inline_node.cc:226-398
struct ReusingTextShaper<'a> {
    segments: Option<&'a InlineItemSegments>,
    reusable_items: Option<&'a InlineItems>,
    shaper: HarfBuzzShaper,
    allow_shape_cache: bool,
}

impl<'a> ReusingTextShaper<'a> {
    // cpp: layoutng_inline/inline_node.cc:232-238
    fn new(
        text: &String,
        segments: Option<&'a InlineItemSegments>,
        reusable_items: Option<&'a InlineItems>,
        allow_shape_cache: bool,
    ) -> Self {
        Self {
            segments,
            reusable_items,
            shaper: HarfBuzzShaper::new(text.clone()),
            allow_shape_cache,
        }
    }

    // cpp: layoutng_inline/inline_node.cc:242-257
    fn shape(
        &self,
        start_item: &InlineItem,
        font: &Font,
        end_offset: u32,
        options: ShapeOptions,
    ) -> *const ShapeResult {
        let shape_func = || self.shape_without_cache(start_item, font, end_offset, options);
        if self.allow_shape_cache {
            let locale = font.GetFontDescription().Locale();
            let locale_string = if locale.is_null() {
                &*g_null_atom
            } else {
                unsafe { &*locale }.LocaleStringValue()
            };
            let key = ShapeCacheKey::new(
                self.shaper.GetText(),
                start_item.StartOffset(),
                end_offset,
                locale_string,
                font.GetFontFeatures(),
                start_item.Direction(),
                font.ShapeCacheRevision(),
            );
            let primary_font = font.PrimaryFont();
            let cache = unsafe { &mut *(&*primary_font).GetShapeCachePtrForInline() };
            return cache.GetOrCreate(&key, &shape_func);
        }
        shape_func().shape_result
    }

    // cpp: layoutng_inline/inline_node.cc:260-323
    fn shape_without_cache(
        &self,
        start_item: &InlineItem,
        font: &Font,
        end_offset: u32,
        mut options: ShapeOptions,
    ) -> ShaperResult {
        let start_offset = start_item.StartOffset();
        debug_assert!(start_offset < end_offset);
        if self.reusable_items.is_none() || self.segments.is_some() {
            return ShaperResult {
                shape_result: self.reshape(start_item, font, start_offset, end_offset, options),
                can_cache: true,
            };
        }

        let mut reusable_shape_results = self.collect_reusable_shape_results(
            start_offset,
            end_offset,
            font,
            start_item.Direction(),
        );
        let _clear_scope = unsafe { ClearCollectionScope::new(&mut reusable_shape_results) };
        if reusable_shape_results.is_empty() {
            return ShaperResult {
                shape_result: self.reshape(start_item, font, start_offset, end_offset, options),
                can_cache: true,
            };
        }

        let shape_result = ShapeResult::CreateEmpty(unsafe { &*reusable_shape_results[0].Get() });
        let mut offset = start_offset;
        for reusable_ptr in &reusable_shape_results {
            let reusable = unsafe { &*reusable_ptr.Get() };
            if offset < reusable.StartIndex() {
                let gap = self.reshape(start_item, font, offset, reusable.StartIndex(), options);
                self.append_shape_result(unsafe { &*gap }, unsafe { &mut *shape_result });
                offset = unsafe { &*shape_result }.EndIndex();
                options.han_kerning_start = false;
            }
            debug_assert!(offset < reusable.EndIndex());
            debug_assert!(
                unsafe { &*shape_result }.NumCharacters() == 0
                    || unsafe { &*shape_result }.EndIndex() == offset
            );
            reusable.CopyRange(offset, reusable.EndIndex().min(end_offset), unsafe {
                &mut *shape_result
            });
            offset = unsafe { &*shape_result }.EndIndex();
            if offset == end_offset {
                break;
            }
        }
        if offset < end_offset {
            let tail = self.reshape(start_item, font, offset, end_offset, options);
            self.append_shape_result(unsafe { &*tail }, unsafe { &mut *shape_result });
        }
        ShaperResult {
            shape_result,
            can_cache: false,
        }
    }

    // cpp: layoutng_inline/inline_node.cc:325-330
    fn append_shape_result(&self, source: &ShapeResult, target: &mut ShapeResult) {
        debug_assert!(target.NumCharacters() == 0 || target.EndIndex() == source.StartIndex());
        source.CopyRange(source.StartIndex(), source.EndIndex(), target);
    }

    // cpp: layoutng_inline/inline_node.cc:332-373
    fn collect_reusable_shape_results(
        &self,
        start_offset: u32,
        end_offset: u32,
        font: &Font,
        direction: TextDirection,
    ) -> HeapVector<Member<ShapeResult>> {
        debug_assert!(start_offset < end_offset);
        let mut shape_results = HeapVector::new();
        let Some(reusable_items) = self.reusable_items else {
            return shape_results;
        };
        let start_item_index = reusable_items
            .as_slice()
            .partition_point(|item| unsafe { &*item.Get() }.EndOffset() <= start_offset);
        for item_ptr in &reusable_items[start_item_index..] {
            let item = unsafe { &*item_ptr.Get() };
            if end_offset <= item.StartOffset() {
                break;
            }
            if item.EndOffset() < start_offset {
                continue;
            }
            let shape_result = item.TextShapeResult();
            if shape_result.is_null() || item.Direction() != direction {
                continue;
            }
            if unsafe { &*(*item.Style()).GetFont() } != font {
                continue;
            }
            if item.IsUnsafeToReuseShapeResult() || unsafe { &*shape_result }.IsAppliedSpacing() {
                continue;
            }
            shape_results.push(Member::from_ptr(shape_result.cast_mut()));
        }
        shape_results
    }

    // cpp: layoutng_inline/inline_node.cc:375-391
    fn reshape(
        &self,
        item: &InlineItem,
        font: &Font,
        start: u32,
        end: u32,
        options: ShapeOptions,
    ) -> *const ShapeResult {
        inline_runs::shape_item_range(&self.shaper, font, item, self.segments, start..end, options)
    }
}

// cpp: layoutng_inline/inline_node.cc:549-568
fn should_break_shaping_before_text(
    item: &InlineItem,
    start_item: &InlineItem,
    start_style: &ComputedStyle,
    start_font: &Font,
    start_direction: TextDirection,
) -> bool {
    debug_assert_eq!(item.Type(), InlineItemType::kText);
    debug_assert!(!item.Style().is_null());
    let style = unsafe { &*item.Style() };
    if !std::ptr::eq(style, start_style) {
        let font = style.GetFont();
        if !std::ptr::eq(font, start_font) && unsafe { &*font } != start_font {
            return true;
        }
    }
    item.Direction() != start_direction || !item.EqualsRunSegment(start_item)
}

// cpp: layoutng_inline/inline_node.cc:571-586
fn should_break_shaping_before_box(item: &InlineItem) -> bool {
    debug_assert_eq!(item.Type(), InlineItemType::kOpenTag);
    debug_assert!(!item.Style().is_null());
    let style = unsafe { &*item.Style() };
    if (style.MayHavePadding() && !style.PaddingInlineStart().IsZero())
        || (style.MayHaveMargin() && !style.MarginInlineStart().IsZero())
        || style.BorderInlineStartWidth() != 0
        || style.VerticalAlign() != EVerticalAlign::kBaseline
    {
        return true;
    }
    false
}

// cpp: layoutng_inline/inline_node.cc:589-604
fn should_break_shaping_after_box(item: &InlineItem) -> bool {
    debug_assert_eq!(item.Type(), InlineItemType::kCloseTag);
    debug_assert!(!item.Style().is_null());
    let style = unsafe { &*item.Style() };
    if (style.MayHavePadding() && !style.PaddingInlineEnd().IsZero())
        || (style.MayHaveMargin() && !style.MarginInlineEnd().IsZero())
        || style.BorderInlineEndWidth() != 0
        || style.VerticalAlign() != EVerticalAlign::kBaseline
    {
        return true;
    }
    false
}

// cpp: layoutng_inline/inline_node.cc:606-628
fn needs_shaping(item: &InlineItem) -> bool {
    if item.Type() != InlineItemType::kText {
        return false;
    }
    if item.Length() == 0 {
        return false;
    }
    if item.IsUnsafeToReuseShapeResult() {
        return true;
    }
    let shape_result = item.TextShapeResult();
    if shape_result.is_null() {
        return true;
    }
    let shape_result = unsafe { &*shape_result };
    debug_assert_eq!(item.StartOffset(), shape_result.StartIndex());
    if !shape_result.IsStartSafeToBreak() {
        return true;
    }
    false
}

// cpp: layoutng_inline/inline_node.cc:631-636
fn first_line_needs_reshape(first_line_style: &ComputedStyle, base_style: &ComputedStyle) -> bool {
    let base_font = base_style.GetFont();
    let first_line_font = first_line_style.GetFont();
    base_font != first_line_font && unsafe { &*base_font } != unsafe { &*first_line_font }
}

// cpp: layoutng_inline/inline_node.cc:640-651
fn truncate_or_pad_text(text: &mut String, length: u32) {
    if text.length() > length {
        *text =
            String::from_utf16(&text.Span16().expect("non-null UTF-16 text")[..length as usize]);
    } else if text.length() < length {
        let mut units = text.Span16().unwrap_or_default().to_vec();
        units.reserve(length as usize - units.len());
        while units.len() < length as usize {
            units.push(0x0020);
        }
        *text = String::from_utf16(&units);
    }
}

// cpp: layoutng_inline/inline_node.cc:1489-1575
fn InlineNodeIsNGShapeCacheAllowed(
    text_content: &String,
    override_font: *const Font,
    items: &InlineItems,
    spacing: &mut ShapeResultSpacing,
) -> bool {
    if text_content.empty() {
        return false;
    }

    let mut font = override_font;
    let mut previous_text_end_offset = 0u32;
    for (index, item_ptr) in items.iter().enumerate() {
        let item = unsafe { &*item_ptr.Get() };
        match item.Type() {
            InlineItemType::kControl | InlineItemType::kText => {
                if font.is_null() && item.Type() == InlineItemType::kText {
                    font = item.FontWithSvgScaling();
                }
                if previous_text_end_offset != item.StartOffset() {
                    return false;
                }
                previous_text_end_offset = item.EndOffset();
            }
            InlineItemType::kFloating | InlineItemType::kOutOfFlowPositioned => {}
            InlineItemType::kOpenTag => {
                if index != 0 {
                    return false;
                }
            }
            InlineItemType::kCloseTag => {
                if index + 1 != items.len() {
                    return false;
                }
            }
            InlineItemType::kAtomicInline
            | InlineItemType::kBlockInInline
            | InlineItemType::kInitialLetterBox
            | InlineItemType::kListMarker
            | InlineItemType::kBidiControl
            | InlineItemType::kOpenRubyColumn
            | InlineItemType::kCloseRubyColumn
            | InlineItemType::kRubyLinePlaceholder => return false,
        }
    }

    if previous_text_end_offset != text_content.length() {
        return false;
    }
    if font.is_null() {
        return false;
    }
    let font = unsafe { &*font };
    if !font.HasSimpleFontFeatures() {
        return false;
    }
    if spacing.SetSpacingFromDescription(font.GetFontDescription()) {
        return false;
    }
    true
}

// cpp: layoutng_inline/inline_node.cc:1577-1817
pub(crate) fn InlineNodeShapeText(
    this: &InlineNode,
    data: *mut InlineItemsData,
    previous_text: *const String,
    previous_items: *const InlineItems,
    override_font: *const Font,
) {
    let data_ref = unsafe { &mut *data };
    let text_content = data_ref.text_content.clone();
    #[cfg(feature = "expensive_dchecks")]
    InlineItem::CheckIndex(&mut data_ref.items);

    let mut spacing = ShapeResultSpacing::new(
        &text_content,
        this.IsSvgText()
            || (RuntimeEnabledFeatures::WordSpacingWhiteSpacePreEnabled()
                && this.Style().ShouldPreserveWhiteSpaces()),
    );
    let mut auto_space = TextAutoSpace::new(data_ref);
    let allow_shape_cache = InlineNodeIsNGShapeCacheAllowed(
        &text_content,
        override_font,
        &data_ref.items,
        &mut spacing,
    ) && !auto_space.MayApply();
    let reusable_items = if previous_items.is_null() {
        None
    } else {
        Some(unsafe { &*previous_items })
    };
    let segments = unsafe { data_ref.segments.Get().as_ref() };
    debug_assert!(segments.is_none_or(|s| s.EndOffset() == text_content.length()));
    let shaper = ReusingTextShaper::new(&text_content, segments, reusable_items, allow_shape_cache);
    let mut is_next_start_of_paragraph = true;

    {
        let items = &mut data_ref.items;
        let mut index = 0usize;
        while index < items.len() {
            let start_item = unsafe { &mut *items[index].Get() };
            if start_item.Type() != InlineItemType::kText || start_item.Length() == 0 {
                index += 1;
                if !start_item.IsOpaqueForTextProcessing() {
                    is_next_start_of_paragraph = start_item.IsForcedLineBreak();
                }
                continue;
            }

            let start_style = unsafe { &*start_item.Style() };
            let font = if override_font.is_null() {
                unsafe { &*start_item.FontWithSvgScaling() }
            } else {
                unsafe { &*override_font }
            };
            #[cfg(debug_assertions)]
            if !this.IsTextCombine() {
                debug_assert!(override_font.is_null());
            } else {
                debug_assert_eq!(
                    font.GetFontDescription().Orientation(),
                    FontOrientation::kHorizontal
                );
                LayoutTextCombine::AssertStyleIsValid(start_style);
                debug_assert!(
                    override_font.is_null()
                        || font.GetFontDescription().WidthVariant()
                            != FontWidthVariant::kRegularWidth
                );
            }

            let ch = text_content.Span16().expect("non-null UTF-16 text")
                [start_item.StartOffset() as usize];
            let options = ShapeOptions {
                is_line_start: is_next_start_of_paragraph,
                han_kerning_start: is_next_start_of_paragraph
                    && ShouldTrimStartOfParagraph(font.GetFontDescription().GetTextSpacingTrim())
                    && Character::MaybeHanKerningOpen(i32::from(ch)),
                ..ShapeOptions::default()
            };
            is_next_start_of_paragraph = false;
            let direction = start_item.Direction();
            let mut end_index = index + 1;
            let mut end_offset = start_item.EndOffset();

            if start_item.IsSymbolMarker() {
                let object = start_item.GetLayoutObject();
                let list_style = LayoutCounter::ListStyle(object, start_style);
                let symbol_width = unsafe { &*object }
                    .ListLayout()
                    .SymbolWidth(start_style, &list_style);
                debug_assert!(symbol_width >= LayoutUnit::default());
                start_item.SetTextShapeResultForInline(ShapeResult::CreateForSpaces(
                    font,
                    direction,
                    start_item.StartOffset(),
                    start_item.Length(),
                    symbol_width.ToFloat(),
                ));
                index += 1;
                continue;
            }

            let mut num_text_items = 1u32;
            while end_index < items.len() {
                let item = unsafe { &*items[end_index].Get() };
                if item.Type() == InlineItemType::kControl {
                    break;
                }
                if item.Type() == InlineItemType::kText {
                    if item.Length() == 0 {
                        end_index += 1;
                        continue;
                    }
                    if item.TextType() == TextItemType::kSymbolMarker {
                        break;
                    }
                    if should_break_shaping_before_text(
                        item,
                        start_item,
                        start_style,
                        font,
                        direction,
                    ) {
                        break;
                    }
                    if text_content.Span16().expect("non-null UTF-16 text")
                        [item.StartOffset() as usize]
                        == 0x200c
                    {
                        break;
                    }
                    end_offset = item.EndOffset();
                    num_text_items += 1;
                } else if item.Type() == InlineItemType::kOpenTag {
                    if should_break_shaping_before_box(item) {
                        break;
                    }
                    debug_assert_eq!(item.Length(), 0);
                } else if item.Type() == InlineItemType::kCloseTag {
                    if should_break_shaping_after_box(item) {
                        break;
                    }
                    debug_assert_eq!(item.Length(), 0);
                } else {
                    break;
                }
                end_index += 1;
            }

            if !previous_text.is_null()
                && end_offset == start_item.EndOffset()
                && !needs_shaping(start_item)
            {
                if !this.IsTextCombine() {
                    let result = unsafe { &*start_item.TextShapeResult() };
                    debug_assert_eq!(start_item.StartOffset(), result.StartIndex());
                    debug_assert_eq!(start_item.EndOffset(), result.EndIndex());
                    index += 1;
                    continue;
                }
            }

            if !previous_text.is_null() {
                let mut has_valid_shape_results = true;
                for item_index in index..end_index {
                    if needs_shaping(unsafe { &*items[item_index].Get() }) {
                        has_valid_shape_results = false;
                        break;
                    }
                }
                let text_start = start_item.StartOffset();
                debug_assert!(end_offset >= text_start);
                let previous = unsafe { &*previous_text };
                if has_valid_shape_results
                    && end_offset <= previous.length()
                    && text_content.Span16().expect("non-null UTF-16 text")
                        [text_start as usize..end_offset as usize]
                        == previous.Span16().expect("non-null UTF-16 text")
                            [text_start as usize..end_offset as usize]
                {
                    index = end_index;
                    continue;
                }
            }

            let shape_result = shaper.shape(start_item, font, end_offset, options);
            if spacing.SetSpacingFromDescription(font.GetFontDescription()) {
                debug_assert!(!this.IsTextCombine());
                debug_assert!(!allow_shape_cache);
                unsafe { &mut *shape_result.cast_mut() }.ApplySpacing(&mut spacing, 0);
            }
            if end_offset == start_item.EndOffset() {
                start_item.SetTextShapeResultForInline(shape_result);
                let result = unsafe { &*start_item.TextShapeResult() };
                debug_assert_eq!(result.StartIndex(), start_item.StartOffset());
                debug_assert_eq!(result.EndIndex(), start_item.EndOffset());
                index += 1;
                continue;
            }

            debug_assert!(num_text_items > 0);
            let mut text_item_ranges = HeapVector::<ShapeRange, 32>::new();
            text_item_ranges.ReserveInitialCapacity(num_text_items);
            let _clear_scope = unsafe { ClearCollectionScope::new(&mut text_item_ranges) };
            let result = unsafe { &*shape_result };
            let has_ligatures = result.HasLigatures();
            if has_ligatures {
                result.EnsurePositionData(true);
            }
            while index < end_index {
                let item = unsafe { &mut *items[index].Get() };
                index += 1;
                if item.Type() != InlineItemType::kText || item.Length() == 0 {
                    continue;
                }
                let item_result = ShapeResult::CreateEmpty(result);
                text_item_ranges.push(ShapeRange::new(
                    item.StartOffset(),
                    item.EndOffset(),
                    item_result,
                ));
                if has_ligatures
                    && item.EndOffset() < result.EndIndex()
                    && result.CachedNextSafeToBreakOffset(item.EndOffset()) != item.EndOffset()
                {
                    item.SetUnsafeToReuseShapeResult();
                }
                item.SetTextShapeResultForInline(item_result);
            }
            debug_assert_eq!(text_item_ranges.len(), num_text_items as usize);
            result.CopyRanges(&text_item_ranges);
        }
    }

    auto_space.ApplyIfNeeded(this, data_ref);
    #[cfg(debug_assertions)]
    for item_ptr in &data_ref.items {
        let item = unsafe { &*item_ptr.Get() };
        if item.Type() == InlineItemType::kText && item.Length() != 0 {
            let result = unsafe { &*item.TextShapeResult() };
            debug_assert_eq!(result.StartIndex(), item.StartOffset());
            debug_assert_eq!(result.EndIndex(), item.EndOffset());
        }
    }
}

// cpp: layoutng_inline/inline_node.cc:1819-1910
fn InlineNodeShapeTextForFirstLineIfNeeded(this: &InlineNode, data: *mut InlineNodeData) {
    let data = unsafe { &mut *data };
    debug_assert!(data.first_line_items_.Get().is_null());
    let layout_object = this.GetLayoutBox();
    if !unsafe { &*layout_object }.HasFirstLineStylesForLayout() {
        return;
    }

    let block_style = unsafe { &*layout_object }.StyleRef();
    let first_line_style = unsafe { &*layout_object }.FirstLineStyleRef();
    if std::ptr::eq(block_style, first_line_style) {
        return;
    }

    let mut text_content = data.text_content.clone();
    let mut needs_reshape = false;
    let mut offset_map = TextOffsetMap::default();
    if first_line_style.TextTransform() != block_style.TextTransform() {
        if RuntimeEnabledFeatures::FirstLineTextTransformEnabled() {
            text_content = first_line_style.ApplyTextTransform(
                &text_content,
                b' ' as u16,
                Some(&mut offset_map),
            );
            if text_content != data.text_content {
                needs_reshape = true;
            }
        } else {
            text_content = first_line_style.ApplyTextTransform(&text_content, b' ' as u16, None);
            if text_content != data.text_content {
                truncate_or_pad_text(&mut text_content, data.text_content.length());
                needs_reshape = true;
            }
        }
    }
    let with_offset_map = !offset_map.IsEmpty();
    let first_line_items: *mut InlineItemsData = if with_offset_map {
        MakeGarbageCollected(InlineItemsDataWithOffsetMap::default()).cast()
    } else {
        MakeGarbageCollected(InlineItemsData::default())
    };
    let first_line_items_ref = unsafe { &mut *first_line_items };
    first_line_items_ref.text_content = text_content;

    first_line_items_ref.items.reserve(data.items.len());
    for item_ptr in &data.items {
        let item = unsafe { &*item_ptr.Get() };
        let first_line_item = MakeGarbageCollected(item.clone());
        let first_line_item_ref = unsafe { &mut *first_line_item };
        first_line_item_ref.SetStyleVariant(StyleVariant::kFirstLine);
        if RuntimeEnabledFeatures::FirstLineTextTransformEnabled()
            && needs_reshape
            && !offset_map.IsEmpty()
        {
            let new_start = offset_map.MapOffset(first_line_item_ref.StartOffset());
            let new_end = offset_map.MapOffset(first_line_item_ref.EndOffset());
            first_line_item_ref.SetOffset(new_start, new_end);
        }
        first_line_items_ref
            .items
            .push(Member::from_ptr(first_line_item));
    }
    let segments = data.segments.Get();
    if !segments.is_null() {
        let cloned_segments = unsafe { &*segments }.Clone();
        first_line_items_ref.segments = Member::from_ptr(cloned_segments);
        if RuntimeEnabledFeatures::FirstLineTextTransformEnabled()
            && needs_reshape
            && !offset_map.IsEmpty()
        {
            inline_runs::InlineItemSegmentsAdjustOffsets(
                unsafe { &mut *cloned_segments },
                &offset_map,
            );
        }
    }

    #[cfg(feature = "expensive_dchecks")]
    InlineItem::CheckIndex(&mut first_line_items_ref.items);

    if needs_reshape || first_line_needs_reshape(first_line_style, block_style) {
        InlineNodeShapeText(
            this,
            first_line_items,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    if with_offset_map {
        unsafe { &mut *first_line_items.cast::<InlineItemsDataWithOffsetMap>() }.offset_map =
            Some(offset_map);
    }

    data.first_line_items_ = Member::from_ptr(first_line_items);
    data.is_score_line_break_disabled_ = true;
}

// cpp: layoutng_inline/inline_node.cc:1912-1919
pub(crate) fn InlineNodeShapeTextIncludingFirstLine(
    this: &InlineNode,
    data: *mut InlineNodeData,
    previous_text: *const String,
    previous_items: *const InlineItems,
) {
    let data_ref = unsafe { &mut *data };
    InlineItem::UpdateIndex(&mut data_ref.items);
    InlineNodeShapeText(
        this,
        data.cast(),
        previous_text,
        previous_items,
        std::ptr::null(),
    );
    InlineNodeShapeTextForFirstLineIfNeeded(this, data);
}
// cpp: layoutng_inline/inline_node.cc:2497-2499
fn InlineNodeNeedsShapingForTesting(item: &InlineItem) -> bool {
    needs_shaping(item)
}
