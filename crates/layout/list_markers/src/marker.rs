#![allow(non_snake_case)]

use foundation::{
    keywords, AtomicString, LayoutUnit, PhysicalRect, PhysicalSize, TextDirection,
    ToLineWritingMode, WritingDirectionMode,
};
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectFromNode};
use layout_base::layout_text_fragment::LayoutTextFragment;
use layout_geometry::geometry::{
    logical_rect::LogicalRect, writing_mode_converter::WritingModeConverter,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::PseudoId;
use layout_style::style::counter_style::CounterStyle;

/// Element::PseudoElementLayoutObject(kPseudoIdMarker) (element.cc) of a
/// list item's GetNode(): LayoutListItem::Marker and
/// LayoutInlineListItem::Marker. Null without a node or marker object.
pub(crate) fn MarkerLayoutObject(list_item: Option<LiveNode<'_>>) -> *mut LayoutObject {
    list_item
        .and_then(|node| node.GetPseudoElement(PseudoId::kPseudoIdMarker))
        .map_or(std::ptr::null_mut(), LayoutObjectFromNode)
}

use crate::inside::LayoutInsideListMarker;
use crate::item::LayoutListItem;
use crate::outside::LayoutOutsideListMarker;

// cpp: layoutng_list/list_marker.h:70-72
pub enum ListStyleCategory {
    kNone,
    kSymbol,
    kLanguage,
    kStaticString,
}

// cpp: layoutng_list/list_marker.h:75-89
#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkerTextType {
    kNotText,
    kUnresolved,
    kOrdinalValue,
    kStatic,
    kSymbolValue,
}

// cpp: layoutng_list/list_marker.h:18-25,104-104
pub struct ListMarker {
    marker_text_type_: MarkerTextType,
}

impl Default for ListMarker {
    // cpp: layoutng_list/list_marker_core.cc:17-17
    fn default() -> Self {
        Self {
            marker_text_type_: MarkerTextType::kNotText,
        }
    }
}

impl ListMarker {
    // cpp: layoutng_list/list_marker.h:96-96
    pub fn OrdinalValueChanged(&mut self, marker: &mut LayoutObject) {
        debug_assert_eq!(Self::Get(marker), self as *const Self);
        if self.marker_text_type_ == MarkerTextType::kOrdinalValue {
            self.marker_text_type_ = MarkerTextType::kUnresolved;
            marker.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                std::ptr::addr_of!(
                    layout_base::internal::layout_invalidation_reason::kListValueChange
                ),
            );
        }
    }

    // cpp: layoutng_list/list_marker.h:45-45,95-95
    pub fn UpdateMarkerContentIfNeeded(&mut self, marker: &mut LayoutObject) {
        debug_assert_eq!(Self::Get(marker), self as *const Self);
        if !marker.StyleRef().ContentBehavesAsNormal() {
            self.marker_text_type_ = MarkerTextType::kNotText;
            return;
        }
        let list_item = self.ListItem(marker);
        if list_item.is_null() {
            self.marker_text_type_ = MarkerTextType::kNotText;
            return;
        }
        let style = unsafe { &*list_item }.StyleRef();
        if style.GeneratesMarkerImage() || style.ListStyleType().Get().is_null() {
            self.marker_text_type_ = MarkerTextType::kNotText;
            return;
        }
        // A subtree notification may refer to an existing text fragment.
        // Keep its resolved type until the style or ordinal changes.
        if self.marker_text_type_ == MarkerTextType::kNotText
            && !self.GetContentChild(marker).is_null()
        {
            self.marker_text_type_ = MarkerTextType::kUnresolved;
        }
    }

    // core/layout/list/layout_list_item.cc:40-62 and
    // layout_inline_list_item.cc:55-80. Inline items also recollect their run.
    pub fn ItemStyleDidChange(
        marker: *mut LayoutObject,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
    ) -> bool {
        let Some(data) = (unsafe { Self::GetMut(marker).as_mut() }) else {
            return false;
        };
        let marker = unsafe { &mut *marker };
        data.UpdateMarkerContentIfNeeded(marker);
        let Some(old_style) = (unsafe { old_style.as_ref() }) else {
            return false;
        };
        let old = old_style.ListStyleType().Get();
        let new = new_style.ListStyleType().Get();
        if old == new || unsafe { old.as_ref() == new.as_ref() } {
            return false;
        }
        data.ListStyleTypeChanged(marker);
        true
    }

    pub fn ListStyleTypeChanged(&mut self, marker: &mut LayoutObject) {
        debug_assert_eq!(Self::Get(marker), self as *const Self);
        if matches!(
            self.marker_text_type_,
            MarkerTextType::kNotText | MarkerTextType::kUnresolved
        ) {
            return;
        }
        self.marker_text_type_ = MarkerTextType::kUnresolved;
        marker.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(std::ptr::addr_of!(
            layout_base::internal::layout_invalidation_reason::kListStyleTypeChange
        ));
    }
    // cpp: layoutng_list/list_marker.h:27-28
    // cpp: layoutng_list/list_marker_core.cc:19-29
    pub fn Get(marker: *const LayoutObject) -> *const Self {
        if marker.is_null() {
            return std::ptr::null();
        }
        let object = unsafe { &*marker };
        if object.IsLayoutOutsideListMarker() {
            return unsafe { &*marker.cast::<LayoutOutsideListMarker>() }.Marker();
        }
        if object.IsLayoutInsideListMarker() {
            return unsafe { &*marker.cast::<LayoutInsideListMarker>() }.Marker();
        }
        std::ptr::null()
    }

    pub fn GetMut(marker: *mut LayoutObject) -> *mut Self {
        Self::Get(marker).cast_mut()
    }

    // cpp: layoutng_list/list_marker.h:30-30
    // cpp: layoutng_list/list_marker_core.cc:31-35
    pub fn MarkerFromListItem(list_item: *const LayoutObject) -> *mut LayoutObject {
        if list_item.is_null() || !unsafe { &*list_item }.IsLayoutListItem() {
            return std::ptr::null_mut();
        }
        unsafe { &*list_item.cast::<LayoutListItem>() }.Marker()
    }

    // cpp: layoutng_list/list_marker.h:32-32
    // cpp: layoutng_list/list_marker_core.cc:37-44
    pub fn ListItem(&self, marker: &LayoutObject) -> *mut LayoutObject {
        debug_assert_eq!(Self::Get(marker), self as *const Self);
        // marker.GetNode()->parentNode()->GetLayoutObject(): the marker
        // PseudoElement's parentNode is its originating list item.
        let list_item = marker
            .GetNode()
            .and_then(|node| node.parentNode())
            .map_or(std::ptr::null_mut(), LayoutObjectFromNode);
        debug_assert!(!list_item.is_null());
        debug_assert!(unsafe { &*list_item }.IsListItem());
        list_item
    }

    // cpp: layoutng_list/list_marker.h:101-102
    // cpp: layoutng_list/list_marker_core.cc:46-49
    fn GetContentChild(&self, marker: &LayoutObject) -> *mut LayoutObject {
        let child = marker.SlowFirstChild();
        if !child.is_null() && unsafe { &*child }.IsLayoutTextCombine() {
            unsafe { &*child }.SlowFirstChild()
        } else {
            child
        }
    }

    // cpp: layoutng_list/list_marker.h:47-47
    // cpp: layoutng_list/list_marker_core.cc:51-57
    pub fn SymbolMarkerLayoutText(&self, marker: &LayoutObject) -> *mut LayoutObject {
        debug_assert_eq!(Self::Get(marker), self as *const Self);
        if self.marker_text_type_ != MarkerTextType::kSymbolValue {
            return std::ptr::null_mut();
        }
        self.GetContentChild(marker)
    }

    // core/layout/list/list_marker.cc:159-215. The marker needs
    // the full marker including its suffix, unlike generated counter().
    pub fn MarkerText(node: LiveNode<'_>, style: &ComputedStyle) -> String {
        let Some(kind) = (unsafe { style.ListStyleType().Get().as_ref() }) else {
            return String::new();
        };
        if kind.IsString() {
            return kind.GetStringValue().Utf8();
        }
        // A cyclic author style can have multiple symbols. Only the UA
        // symbol markers are independent of the list item's ordinal.
        if let Some(counter) = unsafe { kind.CounterStyleReference().as_ref() } {
            return counter.GenerateRepresentationWithPrefixAndSuffix(crate::ordinal::ValueForMarker(node));
        }
        let Some(counter) = CounterStyle::Resolve(&kind.GetCounterStyleName().Utf8()) else {
            return String::new();
        };
        let value = if counter.IsCyclic() {
            0
        } else {
            crate::ordinal::ValueForMarker(node)
        };
        counter.GenerateRepresentationWithPrefixAndSuffix(value)
    }

    // cpp: core/layout/list/list_marker.cc:147-157
    fn UpdateMarkerText(&mut self, marker: &mut LayoutObject) {
        let Some(item) = (unsafe { self.ListItem(marker).as_ref() }) else {
            return;
        };
        let Some(node) = item.GetNode() else { return };
        let child = self.GetContentChild(marker);
        let text = foundation::DynamicTo::<LayoutTextFragment>(child) as *mut LayoutTextFragment;
        let Some(text) = (unsafe { text.as_mut() }) else { return };
        let style = item.StyleRef();
        let content = item.ListLayout().MarkerText(node, style);
        self.marker_text_type_ = Self::MarkerTextTypeFor(marker.StyleRef(), style);
        // The service supplies UTF-8. Reading its bytes as Latin-1 can
        // split a single symbol into multiple bidi runs before shaping.
        text.SetContentString(&foundation::String::FromUtf8(content.as_bytes()));
    }

    /// The MarkerTextType ListMarker::MarkerText returns for these styles
    /// (core/layout/list/list_marker.cc:159-215).
    fn MarkerTextTypeFor(
        marker_style: &ComputedStyle,
        list_item_style: &ComputedStyle,
    ) -> MarkerTextType {
        if !marker_style.ContentBehavesAsNormal() || list_item_style.GeneratesMarkerImage() {
            return MarkerTextType::kNotText;
        }
        match Self::GetListStyleCategory(list_item_style) {
            ListStyleCategory::kNone => MarkerTextType::kNotText,
            ListStyleCategory::kStaticString => MarkerTextType::kStatic,
            ListStyleCategory::kSymbol => MarkerTextType::kSymbolValue,
            ListStyleCategory::kLanguage => MarkerTextType::kOrdinalValue,
        }
    }

    // core/layout/list/list_marker.cc:267-335. Images and author-supplied
    // content are handled by the pseudo-element attachment path.
    pub fn InitializeMarkerText(
        &mut self,
        marker_style: &ComputedStyle,
        list_item_style: &ComputedStyle,
    ) {
        if marker_style.ContentBehavesAsNormal()
            && !list_item_style.GeneratesMarkerImage()
            && !list_item_style.ListStyleType().Get().is_null()
        {
            self.marker_text_type_ = MarkerTextType::kUnresolved;
        }
    }

    // cpp: core/layout/list/list_marker.cc:469-483
    // CounterStyle::RendersAsSymbolMarker is true for the predefined disc,
    // circle, square and disclosure-open/closed styles. The disclosure
    // triangles stay in the language category here until the symbol painter
    // (TextFragmentPainter PaintSymbol's disclosure path) is translated;
    // otherwise they would be laid out as spaces and painted as a disc.
    pub fn GetListStyleCategory(style: &ComputedStyle) -> ListStyleCategory {
        let list_style = style.ListStyleType().Get();
        let Some(list_style) = (unsafe { list_style.as_ref() }) else {
            return ListStyleCategory::kNone;
        };
        if list_style.IsString() {
            return ListStyleCategory::kStaticString;
        }
        let name = list_style.GetCounterStyleName();
        if *name == *keywords::kDisc || *name == *keywords::kCircle || *name == *keywords::kSquare {
            return ListStyleCategory::kSymbol;
        }
        ListStyleCategory::kLanguage
    }

    // cpp: layoutng_list/list_marker.h:40-44
    pub fn UpdateMarkerTextIfNeeded(&mut self, marker: &mut LayoutObject) {
        debug_assert_eq!(Self::Get(marker), self as *const Self);
        if self.marker_text_type_ == MarkerTextType::kUnresolved {
            self.UpdateMarkerText(marker);
        }
    }

    // cpp: layoutng_list/list_marker.h:67-68
    // cpp: layoutng_list/list_marker_core.cc:65-76
    pub fn WidthOfSymbol(style: &ComputedStyle, list_style: &AtomicString) -> LayoutUnit {
        let font = style.BoundFont();
        let font_data = if font.is_null() {
            std::ptr::null()
        } else {
            unsafe { &*font }.PrimaryFont()
        };
        if font_data.is_null() || style.SpecifiedFontSize() == 0.0 {
            return LayoutUnit::default();
        }
        if *list_style == *keywords::kDisclosureOpen || *list_style == *keywords::kDisclosureClosed
        {
            return LayoutUnit::from_f32(style.SpecifiedFontSize() * style.EffectiveZoom() * 0.66);
        }
        LayoutUnit::from_signed(
            (unsafe { &*font_data }.GetFontMetrics().Ascent() * 2 / 3 + 1) / 2 + 2,
        )
    }

    // core/layout/list/list_marker.cc:429-460. The primary font and line
    // writing mode determine the shape independently of any fallback runs.
    pub fn RelativeSymbolMarkerRect(
        style: &ComputedStyle,
        list_style: &AtomicString,
        width: LayoutUnit,
    ) -> PhysicalRect {
        let Some(font) = (unsafe { style.BoundFont().as_ref() }) else {
            return PhysicalRect::default();
        };
        let Some(data) = (unsafe { font.PrimaryFont().as_ref() }) else {
            return PhysicalRect::default();
        };
        let ascent = data.GetFontMetrics().Ascent();
        let rect = if *list_style == *keywords::kDisclosureOpen
            || *list_style == *keywords::kDisclosureClosed
        {
            let size = Self::WidthOfSymbol(style, list_style);
            LogicalRect::from_units(
                LayoutUnit::default(),
                LayoutUnit::from_signed(ascent) - size,
                size,
                size,
            )
        } else {
            let size = LayoutUnit::from_signed((ascent * 2 / 3 + 1) / 2);
            LogicalRect::from_units(
                LayoutUnit::from_signed(1),
                LayoutUnit::from_signed(3 * (ascent - ascent * 2 / 3) / 2),
                size,
                size,
            )
        };
        WritingModeConverter::new(
            WritingDirectionMode::new(
                ToLineWritingMode(style.GetWritingMode()),
                TextDirection::kLtr,
            ),
            PhysicalSize::new(width, rect.size.inline_size),
        )
        .ToPhysicalRect(rect)
    }

    // cpp: layoutng_list/list_marker.h:58-62
    // cpp: layoutng_list/list_marker_core.cc:78-113
    pub fn InlineMarginsForOutside(
        marker_style: &ComputedStyle,
        list_item_style: &ComputedStyle,
        marker_inline_size: LayoutUnit,
    ) -> (LayoutUnit, LayoutUnit) {
        const K_MARKER_PADDING: i32 = 7;
        let mut margin_start = LayoutUnit::default();
        let mut margin_end = LayoutUnit::default();
        if !marker_style.ContentBehavesAsNormal() {
            margin_start = -marker_inline_size;
        } else if list_item_style.GeneratesMarkerImage() {
            margin_start = -marker_inline_size - K_MARKER_PADDING;
            margin_end = LayoutUnit::from_signed(K_MARKER_PADDING);
        } else {
            let type_ptr = list_item_style.ListStyleType().Get();
            if let Some(list_type) = unsafe { type_ptr.as_ref() }.filter(|t| t.IsCounterStyle()) {
                let name = list_type.GetCounterStyleName();
                if *name == *keywords::kDisc
                    || *name == *keywords::kCircle
                    || *name == *keywords::kSquare
                    || *name == *keywords::kDisclosureOpen
                    || *name == *keywords::kDisclosureClosed
                {
                    let font = marker_style.GetFont();
                    assert!(!font.is_null());
                    let font_data = unsafe { &*font }.PrimaryFont();
                    assert!(!font_data.is_null());
                    let offset = if *name == *keywords::kDisclosureOpen
                        || *name == *keywords::kDisclosureClosed
                    {
                        LayoutUnit::from_f32(
                            marker_style.SpecifiedFontSize() * marker_style.EffectiveZoom() * 0.66,
                        )
                    } else {
                        LayoutUnit::from_signed(
                            unsafe { &*font_data }.GetFontMetrics().Ascent() * 2 / 3,
                        )
                    };
                    margin_start = -offset - K_MARKER_PADDING - 1;
                    margin_end = offset + K_MARKER_PADDING + 1 - marker_inline_size;
                } else {
                    margin_start = -marker_inline_size;
                }
            } else {
                margin_start = -marker_inline_size;
            }
        }
        debug_assert_eq!(-margin_start - margin_end, marker_inline_size);
        (margin_start, margin_end)
    }
}
