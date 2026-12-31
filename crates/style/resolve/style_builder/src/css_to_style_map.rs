//! Translation of Chromium resolver/css_to_style_map.{h,cc}.
//! Source: /Users/zhenghuaiyu/chromium/src/third_party/blink/renderer/core/css/resolver/
//! Chromium commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The generic CSSToStyleMap<B: CSSToStyleMapBackend> had no implementation
//! and was removed; only the computed-style helpers shared with the production
//! builder (style_builder::border_image_application) remain.
#![allow(non_snake_case)]
use style_values::{CSSValueID};
use foundation::{Length};
use layout_style::style::border_image_length::BorderImageLength;
use layout_style::style::border_image_length_box::BorderImageLengthBox;
use layout_style::style::nine_piece_image::{ENinePieceImageRule, NinePieceImage};

// Shared source-local computed style conversion, css_to_style_map.cc:617-627.
pub fn BorderImageSliceSideFromResolved(value: f64, percentage: bool) -> Length {
    if percentage {
        Length::Percent(value)
    } else {
        Length::Fixed(value.round())
    }
}
// css_to_style_map.cc:669-681, with already-converted real computed style sides.
pub fn NinePieceImageQuadFromSides(sides: &[BorderImageLength; 4]) -> BorderImageLengthBox {
    BorderImageLengthBox::new(&sides[0], &sides[1], &sides[2], &sides[3])
}
// css_to_style_map.cc:684-732. Both generic and production dispatch share it.
pub fn MapNinePieceImageRepeatFromIdentifiers(
    first: CSSValueID,
    second: CSSValueID,
    image: &mut NinePieceImage,
) {
    let rule = |identifier| match identifier {
        CSSValueID::kStretch => ENinePieceImageRule::kStretchImageRule,
        CSSValueID::kRound => ENinePieceImageRule::kRoundImageRule,
        CSSValueID::kSpace => ENinePieceImageRule::kSpaceImageRule,
        _ => ENinePieceImageRule::kRepeatImageRule,
    };
    image.SetHorizontalRule(rule(first));
    image.SetVerticalRule(rule(second));
}
// css_to_style_map.cc:591-615. Preserve legacy fixed-width side effects.
pub fn ApplyLegacyBorderImageWidths(
    image: &NinePieceImage,
    builder: &mut layout_style::style::computed_style::ComputedStyleBuilder,
) {
    let slices = image.BorderSlices();
    if slices.Top().IsLength() && slices.Top().length().IsFixed() {
        builder.SetBorderTopWidthOwned(slices.Top().length().Pixels() as i32);
    }
    if slices.Right().IsLength() && slices.Right().length().IsFixed() {
        builder.SetBorderRightWidthOwned(slices.Right().length().Pixels() as i32);
    }
    if slices.Bottom().IsLength() && slices.Bottom().length().IsFixed() {
        builder.SetBorderBottomWidthOwned(slices.Bottom().length().Pixels() as i32);
    }
    if slices.Left().IsLength() && slices.Left().length().IsFixed() {
        builder.SetBorderLeftWidthOwned(slices.Left().length().Pixels() as i32);
    }
}
