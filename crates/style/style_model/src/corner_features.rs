// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSSCornersShorthand runtime JSON:1589-1590 experimental stable disabled.
//! Shape longhands/shape-only shorthands have no runtime flag; CSSBorderShape
//! runtime JSON:1520-1521 is stable. No fabricated host override is installed.
#![allow(non_snake_case)]
pub const fn IsExposed(id: style_values::CSSPropertyID) -> bool {
    use style_values::CSSPropertyID::*;
    !matches!(
        id,
        kCorner
            | kCornerTopLeft
            | kCornerTopRight
            | kCornerBottomLeft
            | kCornerBottomRight
            | kCornerStartStart
            | kCornerStartEnd
            | kCornerEndStart
            | kCornerEndEnd
            | kCornerTop
            | kCornerRight
            | kCornerBottom
            | kCornerLeft
            | kCornerBlockStart
            | kCornerBlockEnd
            | kCornerInlineStart
            | kCornerInlineEnd
    )
}
