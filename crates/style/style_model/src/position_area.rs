// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSS keywords shared by anchored() matching and position-try conversion.
// cpp: css_parsing_utils.cc:10351-10372, style_builder_converter.cc
// ExtractPositionAreaSpan. Both consumers use the same physical regions.
use layout_style::style::position_area::PositionAreaRegion;
use style_values::CSSValueID;

pub fn IsRepeatedPositionAreaValue(id: CSSValueID) -> bool {
    matches!(
        id,
        CSSValueID::kSpanAll
            | CSSValueID::kCenter
            | CSSValueID::kStart
            | CSSValueID::kEnd
            | CSSValueID::kSpanStart
            | CSSValueID::kSpanEnd
            | CSSValueID::kSelfStart
            | CSSValueID::kSelfEnd
            | CSSValueID::kSpanSelfStart
            | CSSValueID::kSpanSelfEnd
            | CSSValueID::kAny
    )
}

pub fn ExtractPositionAreaSpan(id: CSSValueID) -> (PositionAreaRegion, PositionAreaRegion) {
    match id {
        CSSValueID::kSpanAll => (PositionAreaRegion::kAll, PositionAreaRegion::kAll),
        CSSValueID::kCenter => (PositionAreaRegion::kCenter, PositionAreaRegion::kCenter),
        CSSValueID::kLeft => (PositionAreaRegion::kLeft, PositionAreaRegion::kLeft),
        CSSValueID::kRight => (PositionAreaRegion::kRight, PositionAreaRegion::kRight),
        CSSValueID::kSpanLeft => (PositionAreaRegion::kLeft, PositionAreaRegion::kCenter),
        CSSValueID::kSpanRight => (PositionAreaRegion::kCenter, PositionAreaRegion::kRight),
        CSSValueID::kXStart => (PositionAreaRegion::kXStart, PositionAreaRegion::kXStart),
        CSSValueID::kXEnd => (PositionAreaRegion::kXEnd, PositionAreaRegion::kXEnd),
        CSSValueID::kSpanXStart => (PositionAreaRegion::kXStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanXEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kXEnd),
        CSSValueID::kSelfXStart => (
            PositionAreaRegion::kSelfXStart,
            PositionAreaRegion::kSelfXStart,
        ),
        CSSValueID::kSelfXEnd => (PositionAreaRegion::kSelfXEnd, PositionAreaRegion::kSelfXEnd),
        CSSValueID::kSpanSelfXStart => {
            (PositionAreaRegion::kSelfXStart, PositionAreaRegion::kCenter)
        }
        CSSValueID::kSpanSelfXEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kSelfXEnd),
        CSSValueID::kTop => (PositionAreaRegion::kTop, PositionAreaRegion::kTop),
        CSSValueID::kBottom => (PositionAreaRegion::kBottom, PositionAreaRegion::kBottom),
        CSSValueID::kSpanTop => (PositionAreaRegion::kTop, PositionAreaRegion::kCenter),
        CSSValueID::kSpanBottom => (PositionAreaRegion::kCenter, PositionAreaRegion::kBottom),
        CSSValueID::kYStart => (PositionAreaRegion::kYStart, PositionAreaRegion::kYStart),
        CSSValueID::kYEnd => (PositionAreaRegion::kYEnd, PositionAreaRegion::kYEnd),
        CSSValueID::kSpanYStart => (PositionAreaRegion::kYStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanYEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kYEnd),
        CSSValueID::kSelfYStart => (
            PositionAreaRegion::kSelfYStart,
            PositionAreaRegion::kSelfYStart,
        ),
        CSSValueID::kSelfYEnd => (PositionAreaRegion::kSelfYEnd, PositionAreaRegion::kSelfYEnd),
        CSSValueID::kSpanSelfYStart => {
            (PositionAreaRegion::kSelfYStart, PositionAreaRegion::kCenter)
        }
        CSSValueID::kSpanSelfYEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kSelfYEnd),
        CSSValueID::kBlockStart => (
            PositionAreaRegion::kBlockStart,
            PositionAreaRegion::kBlockStart,
        ),
        CSSValueID::kBlockEnd => (PositionAreaRegion::kBlockEnd, PositionAreaRegion::kBlockEnd),
        CSSValueID::kSpanBlockStart => {
            (PositionAreaRegion::kBlockStart, PositionAreaRegion::kCenter)
        }
        CSSValueID::kSpanBlockEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kBlockEnd),
        CSSValueID::kSelfBlockStart => (
            PositionAreaRegion::kSelfBlockStart,
            PositionAreaRegion::kSelfBlockStart,
        ),
        CSSValueID::kSelfBlockEnd => (
            PositionAreaRegion::kSelfBlockEnd,
            PositionAreaRegion::kSelfBlockEnd,
        ),
        CSSValueID::kSpanSelfBlockStart => (
            PositionAreaRegion::kSelfBlockStart,
            PositionAreaRegion::kCenter,
        ),
        CSSValueID::kSpanSelfBlockEnd => (
            PositionAreaRegion::kCenter,
            PositionAreaRegion::kSelfBlockEnd,
        ),
        CSSValueID::kInlineStart => (
            PositionAreaRegion::kInlineStart,
            PositionAreaRegion::kInlineStart,
        ),
        CSSValueID::kInlineEnd => (
            PositionAreaRegion::kInlineEnd,
            PositionAreaRegion::kInlineEnd,
        ),
        CSSValueID::kSpanInlineStart => (
            PositionAreaRegion::kInlineStart,
            PositionAreaRegion::kCenter,
        ),
        CSSValueID::kSpanInlineEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kInlineEnd),
        CSSValueID::kSelfInlineStart => (
            PositionAreaRegion::kSelfInlineStart,
            PositionAreaRegion::kSelfInlineStart,
        ),
        CSSValueID::kSelfInlineEnd => (
            PositionAreaRegion::kSelfInlineEnd,
            PositionAreaRegion::kSelfInlineEnd,
        ),
        CSSValueID::kSpanSelfInlineStart => (
            PositionAreaRegion::kSelfInlineStart,
            PositionAreaRegion::kCenter,
        ),
        CSSValueID::kSpanSelfInlineEnd => (
            PositionAreaRegion::kCenter,
            PositionAreaRegion::kSelfInlineEnd,
        ),
        CSSValueID::kStart => (PositionAreaRegion::kStart, PositionAreaRegion::kStart),
        CSSValueID::kEnd => (PositionAreaRegion::kEnd, PositionAreaRegion::kEnd),
        CSSValueID::kSpanStart => (PositionAreaRegion::kStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kEnd),
        CSSValueID::kSelfStart => (
            PositionAreaRegion::kSelfStart,
            PositionAreaRegion::kSelfStart,
        ),
        CSSValueID::kSelfEnd => (PositionAreaRegion::kSelfEnd, PositionAreaRegion::kSelfEnd),
        CSSValueID::kSpanSelfStart => (PositionAreaRegion::kSelfStart, PositionAreaRegion::kCenter),
        CSSValueID::kSpanSelfEnd => (PositionAreaRegion::kCenter, PositionAreaRegion::kSelfEnd),
        CSSValueID::kAny => (PositionAreaRegion::kAny, PositionAreaRegion::kAny),
        _ => unreachable!("position area keyword"),
    }
}
