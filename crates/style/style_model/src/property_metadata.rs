// Generated property identity, shorthand, exposure, and color metadata.
// Kept in style_model because parser, resolver, and application stages consume
// the same immutable Chromium tables. Grammar and source-location metadata stay
// in style_parser.
#![allow(non_snake_case)]
use style_values::{CSSPropertyID, CSSValueID};

pub fn UnresolvedPropertyIDFromInteger(value: i32) -> CSSPropertyID {
    if value > style_values::kIntLastCSSProperty {
        let index = (value - style_values::kIntLastCSSProperty - 1) as usize;
        crate::css_property_names::kCSSPropertyAliasList[index]
    } else {
        style_values::ConvertToCSSPropertyID(value)
    }
}

pub fn ShorthandFor(id: CSSPropertyID) -> &'static [CSSPropertyID] {
    crate::match_css_property!(id, {
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:40
        CSSPropertyID::kAlternativeLineClampShorthand => {
            if foundation::RuntimeEnabledFeatures::CSSLineClampAsShorthandEnabled() {
                &[
                    CSSPropertyID::kMaxLines,
                    CSSPropertyID::kBlockEllipsis,
                    CSSPropertyID::kContinue,
                ]
            } else {
                &[]
            }
        },
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:65
        CSSPropertyID::kAlternativeWebkitLineClampShorthand => {
            if foundation::RuntimeEnabledFeatures::CSSLineClampAsShorthandEnabled() {
                &[
                    CSSPropertyID::kMaxLines,
                    CSSPropertyID::kBlockEllipsis,
                    CSSPropertyID::kContinue,
                ]
            } else {
                &[]
            }
        },
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:90
        CSSPropertyID::kAnimation => &[
            CSSPropertyID::kAnimationDuration,
            CSSPropertyID::kAnimationTimingFunction,
            CSSPropertyID::kAnimationDelay,
            CSSPropertyID::kAnimationIterationCount,
            CSSPropertyID::kAnimationDirection,
            CSSPropertyID::kAnimationFillMode,
            CSSPropertyID::kAnimationPlayState,
            CSSPropertyID::kAnimationName,
            CSSPropertyID::kAnimationTimeline,
            CSSPropertyID::kAnimationRangeStart,
            CSSPropertyID::kAnimationRangeEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:110
        CSSPropertyID::kAnimationRange => &[
            CSSPropertyID::kAnimationRangeStart,
            CSSPropertyID::kAnimationRangeEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:121
        CSSPropertyID::kBackground => &[
            CSSPropertyID::kBackgroundImage,
            CSSPropertyID::kBackgroundPositionX,
            CSSPropertyID::kBackgroundPositionY,
            CSSPropertyID::kBackgroundSize,
            CSSPropertyID::kBackgroundRepeat,
            CSSPropertyID::kBackgroundAttachment,
            CSSPropertyID::kBackgroundOrigin,
            CSSPropertyID::kBackgroundClip,
            CSSPropertyID::kBackgroundColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:139
        CSSPropertyID::kBackgroundPosition => &[
            CSSPropertyID::kBackgroundPositionX,
            CSSPropertyID::kBackgroundPositionY,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:150
        CSSPropertyID::kBorder => &[
            CSSPropertyID::kBorderTopColor,
            CSSPropertyID::kBorderTopStyle,
            CSSPropertyID::kBorderTopWidth,
            CSSPropertyID::kBorderRightColor,
            CSSPropertyID::kBorderRightStyle,
            CSSPropertyID::kBorderRightWidth,
            CSSPropertyID::kBorderBottomColor,
            CSSPropertyID::kBorderBottomStyle,
            CSSPropertyID::kBorderBottomWidth,
            CSSPropertyID::kBorderLeftColor,
            CSSPropertyID::kBorderLeftStyle,
            CSSPropertyID::kBorderLeftWidth,
            CSSPropertyID::kBorderImageSource,
            CSSPropertyID::kBorderImageSlice,
            CSSPropertyID::kBorderImageWidth,
            CSSPropertyID::kBorderImageOutset,
            CSSPropertyID::kBorderImageRepeat,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:176
        CSSPropertyID::kBorderBlock => &[
            CSSPropertyID::kBorderBlockStartColor,
            CSSPropertyID::kBorderBlockStartStyle,
            CSSPropertyID::kBorderBlockStartWidth,
            CSSPropertyID::kBorderBlockEndColor,
            CSSPropertyID::kBorderBlockEndStyle,
            CSSPropertyID::kBorderBlockEndWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:191
        CSSPropertyID::kBorderBlockColor => &[
            CSSPropertyID::kBorderBlockStartColor,
            CSSPropertyID::kBorderBlockEndColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:202
        CSSPropertyID::kBorderBlockEnd => &[
            CSSPropertyID::kBorderBlockEndWidth,
            CSSPropertyID::kBorderBlockEndStyle,
            CSSPropertyID::kBorderBlockEndColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:214
        CSSPropertyID::kBorderBlockStart => &[
            CSSPropertyID::kBorderBlockStartWidth,
            CSSPropertyID::kBorderBlockStartStyle,
            CSSPropertyID::kBorderBlockStartColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:226
        CSSPropertyID::kBorderBlockStyle => &[
            CSSPropertyID::kBorderBlockStartStyle,
            CSSPropertyID::kBorderBlockEndStyle,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:237
        CSSPropertyID::kBorderBlockWidth => &[
            CSSPropertyID::kBorderBlockStartWidth,
            CSSPropertyID::kBorderBlockEndWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:248
        CSSPropertyID::kBorderBottom => &[
            CSSPropertyID::kBorderBottomWidth,
            CSSPropertyID::kBorderBottomStyle,
            CSSPropertyID::kBorderBottomColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:260
        CSSPropertyID::kBorderColor => &[
            CSSPropertyID::kBorderTopColor,
            CSSPropertyID::kBorderRightColor,
            CSSPropertyID::kBorderBottomColor,
            CSSPropertyID::kBorderLeftColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:273
        CSSPropertyID::kBorderImage => &[
            CSSPropertyID::kBorderImageSource,
            CSSPropertyID::kBorderImageSlice,
            CSSPropertyID::kBorderImageWidth,
            CSSPropertyID::kBorderImageOutset,
            CSSPropertyID::kBorderImageRepeat,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:287
        CSSPropertyID::kBorderInline => &[
            CSSPropertyID::kBorderInlineStartColor,
            CSSPropertyID::kBorderInlineStartStyle,
            CSSPropertyID::kBorderInlineStartWidth,
            CSSPropertyID::kBorderInlineEndColor,
            CSSPropertyID::kBorderInlineEndStyle,
            CSSPropertyID::kBorderInlineEndWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:302
        CSSPropertyID::kBorderInlineColor => &[
            CSSPropertyID::kBorderInlineStartColor,
            CSSPropertyID::kBorderInlineEndColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:313
        CSSPropertyID::kBorderInlineEnd => &[
            CSSPropertyID::kBorderInlineEndWidth,
            CSSPropertyID::kBorderInlineEndStyle,
            CSSPropertyID::kBorderInlineEndColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:325
        CSSPropertyID::kBorderInlineStart => &[
            CSSPropertyID::kBorderInlineStartWidth,
            CSSPropertyID::kBorderInlineStartStyle,
            CSSPropertyID::kBorderInlineStartColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:337
        CSSPropertyID::kBorderInlineStyle => &[
            CSSPropertyID::kBorderInlineStartStyle,
            CSSPropertyID::kBorderInlineEndStyle,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:348
        CSSPropertyID::kBorderInlineWidth => &[
            CSSPropertyID::kBorderInlineStartWidth,
            CSSPropertyID::kBorderInlineEndWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:359
        CSSPropertyID::kBorderLeft => &[
            CSSPropertyID::kBorderLeftWidth,
            CSSPropertyID::kBorderLeftStyle,
            CSSPropertyID::kBorderLeftColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:371
        CSSPropertyID::kBorderRadius => &[
            CSSPropertyID::kBorderTopLeftRadius,
            CSSPropertyID::kBorderTopRightRadius,
            CSSPropertyID::kBorderBottomRightRadius,
            CSSPropertyID::kBorderBottomLeftRadius,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:384
        CSSPropertyID::kBorderRight => &[
            CSSPropertyID::kBorderRightWidth,
            CSSPropertyID::kBorderRightStyle,
            CSSPropertyID::kBorderRightColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:396
        CSSPropertyID::kBorderSpacing => &[
            CSSPropertyID::kWebkitBorderHorizontalSpacing,
            CSSPropertyID::kWebkitBorderVerticalSpacing,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:407
        CSSPropertyID::kBorderStyle => &[
            CSSPropertyID::kBorderTopStyle,
            CSSPropertyID::kBorderRightStyle,
            CSSPropertyID::kBorderBottomStyle,
            CSSPropertyID::kBorderLeftStyle,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:420
        CSSPropertyID::kBorderTop => &[
            CSSPropertyID::kBorderTopWidth,
            CSSPropertyID::kBorderTopStyle,
            CSSPropertyID::kBorderTopColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:432
        CSSPropertyID::kBorderWidth => &[
            CSSPropertyID::kBorderTopWidth,
            CSSPropertyID::kBorderRightWidth,
            CSSPropertyID::kBorderBottomWidth,
            CSSPropertyID::kBorderLeftWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:445
        CSSPropertyID::kColumnRule => &[
            CSSPropertyID::kColumnRuleWidth,
            CSSPropertyID::kColumnRuleStyle,
            CSSPropertyID::kColumnRuleColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:457
        CSSPropertyID::kColumnRuleInset => &[
            CSSPropertyID::kColumnRuleInsetCapStart,
            CSSPropertyID::kColumnRuleInsetCapEnd,
            CSSPropertyID::kColumnRuleInsetJunctionStart,
            CSSPropertyID::kColumnRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:470
        CSSPropertyID::kColumnRuleInsetCap => &[
            CSSPropertyID::kColumnRuleInsetCapStart,
            CSSPropertyID::kColumnRuleInsetCapEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:481
        CSSPropertyID::kColumnRuleInsetEnd => &[
            CSSPropertyID::kColumnRuleInsetCapEnd,
            CSSPropertyID::kColumnRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:492
        CSSPropertyID::kColumnRuleInsetJunction => &[
            CSSPropertyID::kColumnRuleInsetJunctionStart,
            CSSPropertyID::kColumnRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:503
        CSSPropertyID::kColumnRuleInsetStart => &[
            CSSPropertyID::kColumnRuleInsetCapStart,
            CSSPropertyID::kColumnRuleInsetJunctionStart,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:514
        CSSPropertyID::kColumns => &[
            CSSPropertyID::kColumnWidth,
            CSSPropertyID::kColumnCount,
            CSSPropertyID::kColumnHeight,
            CSSPropertyID::kColumnWrap,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:527
        CSSPropertyID::kContainIntrinsicSize => &[
            CSSPropertyID::kContainIntrinsicWidth,
            CSSPropertyID::kContainIntrinsicHeight,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:538
        CSSPropertyID::kContainer => {
            &[CSSPropertyID::kContainerName, CSSPropertyID::kContainerType]
        },
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:549
        CSSPropertyID::kCorner => &[
            CSSPropertyID::kBorderTopLeftRadius,
            CSSPropertyID::kCornerTopLeftShape,
            CSSPropertyID::kBorderTopRightRadius,
            CSSPropertyID::kCornerTopRightShape,
            CSSPropertyID::kBorderBottomRightRadius,
            CSSPropertyID::kCornerBottomRightShape,
            CSSPropertyID::kBorderBottomLeftRadius,
            CSSPropertyID::kCornerBottomLeftShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:566
        CSSPropertyID::kCornerBlockEnd => &[
            CSSPropertyID::kBorderEndStartRadius,
            CSSPropertyID::kCornerEndStartShape,
            CSSPropertyID::kBorderEndEndRadius,
            CSSPropertyID::kCornerEndEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:579
        CSSPropertyID::kCornerBlockEndShape => &[
            CSSPropertyID::kCornerEndStartShape,
            CSSPropertyID::kCornerEndEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:590
        CSSPropertyID::kCornerBlockStart => &[
            CSSPropertyID::kBorderStartStartRadius,
            CSSPropertyID::kCornerStartStartShape,
            CSSPropertyID::kBorderStartEndRadius,
            CSSPropertyID::kCornerStartEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:603
        CSSPropertyID::kCornerBlockStartShape => &[
            CSSPropertyID::kCornerStartStartShape,
            CSSPropertyID::kCornerStartEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:614
        CSSPropertyID::kCornerBottom => &[
            CSSPropertyID::kBorderBottomLeftRadius,
            CSSPropertyID::kCornerBottomLeftShape,
            CSSPropertyID::kBorderBottomRightRadius,
            CSSPropertyID::kCornerBottomRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:627
        CSSPropertyID::kCornerBottomLeft => &[
            CSSPropertyID::kBorderBottomLeftRadius,
            CSSPropertyID::kCornerBottomLeftShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:638
        CSSPropertyID::kCornerBottomRight => &[
            CSSPropertyID::kBorderBottomRightRadius,
            CSSPropertyID::kCornerBottomRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:649
        CSSPropertyID::kCornerBottomShape => &[
            CSSPropertyID::kCornerBottomLeftShape,
            CSSPropertyID::kCornerBottomRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:660
        CSSPropertyID::kCornerEndEnd => &[
            CSSPropertyID::kBorderEndEndRadius,
            CSSPropertyID::kCornerEndEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:671
        CSSPropertyID::kCornerEndStart => &[
            CSSPropertyID::kBorderEndStartRadius,
            CSSPropertyID::kCornerEndStartShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:682
        CSSPropertyID::kCornerInlineEnd => &[
            CSSPropertyID::kBorderStartEndRadius,
            CSSPropertyID::kCornerStartEndShape,
            CSSPropertyID::kBorderEndEndRadius,
            CSSPropertyID::kCornerEndEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:695
        CSSPropertyID::kCornerInlineEndShape => &[
            CSSPropertyID::kCornerStartEndShape,
            CSSPropertyID::kCornerEndEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:706
        CSSPropertyID::kCornerInlineStart => &[
            CSSPropertyID::kBorderStartStartRadius,
            CSSPropertyID::kCornerStartStartShape,
            CSSPropertyID::kBorderEndStartRadius,
            CSSPropertyID::kCornerEndStartShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:719
        CSSPropertyID::kCornerInlineStartShape => &[
            CSSPropertyID::kCornerStartStartShape,
            CSSPropertyID::kCornerEndStartShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:730
        CSSPropertyID::kCornerLeft => &[
            CSSPropertyID::kBorderTopLeftRadius,
            CSSPropertyID::kCornerTopLeftShape,
            CSSPropertyID::kBorderBottomLeftRadius,
            CSSPropertyID::kCornerBottomLeftShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:743
        CSSPropertyID::kCornerLeftShape => &[
            CSSPropertyID::kCornerTopLeftShape,
            CSSPropertyID::kCornerBottomLeftShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:754
        CSSPropertyID::kCornerRight => &[
            CSSPropertyID::kBorderTopRightRadius,
            CSSPropertyID::kCornerTopRightShape,
            CSSPropertyID::kBorderBottomRightRadius,
            CSSPropertyID::kCornerBottomRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:767
        CSSPropertyID::kCornerRightShape => &[
            CSSPropertyID::kCornerTopRightShape,
            CSSPropertyID::kCornerBottomRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:778
        CSSPropertyID::kCornerShape => &[
            CSSPropertyID::kCornerTopLeftShape,
            CSSPropertyID::kCornerTopRightShape,
            CSSPropertyID::kCornerBottomRightShape,
            CSSPropertyID::kCornerBottomLeftShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:791
        CSSPropertyID::kCornerStartEnd => &[
            CSSPropertyID::kBorderStartEndRadius,
            CSSPropertyID::kCornerStartEndShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:802
        CSSPropertyID::kCornerStartStart => &[
            CSSPropertyID::kBorderStartStartRadius,
            CSSPropertyID::kCornerStartStartShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:813
        CSSPropertyID::kCornerTop => &[
            CSSPropertyID::kBorderTopLeftRadius,
            CSSPropertyID::kCornerTopLeftShape,
            CSSPropertyID::kBorderTopRightRadius,
            CSSPropertyID::kCornerTopRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:826
        CSSPropertyID::kCornerTopLeft => &[
            CSSPropertyID::kBorderTopLeftRadius,
            CSSPropertyID::kCornerTopLeftShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:837
        CSSPropertyID::kCornerTopRight => &[
            CSSPropertyID::kBorderTopRightRadius,
            CSSPropertyID::kCornerTopRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:848
        CSSPropertyID::kCornerTopShape => &[
            CSSPropertyID::kCornerTopLeftShape,
            CSSPropertyID::kCornerTopRightShape,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:859
        CSSPropertyID::kFlex => &[
            CSSPropertyID::kFlexGrow,
            CSSPropertyID::kFlexShrink,
            CSSPropertyID::kFlexBasis,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:871
        CSSPropertyID::kFlexFlow => &[CSSPropertyID::kFlexDirection, CSSPropertyID::kFlexWrap],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1015
        CSSPropertyID::kFontSynthesis => &[
            CSSPropertyID::kFontSynthesisWeight,
            CSSPropertyID::kFontSynthesisStyle,
            CSSPropertyID::kFontSynthesisSmallCaps,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1027
        CSSPropertyID::kFontVariant => &[
            CSSPropertyID::kFontVariantLigatures,
            CSSPropertyID::kFontVariantCaps,
            CSSPropertyID::kFontVariantAlternates,
            CSSPropertyID::kFontVariantNumeric,
            CSSPropertyID::kFontVariantEastAsian,
            CSSPropertyID::kFontVariantPosition,
            CSSPropertyID::kFontVariantEmoji,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1043
        CSSPropertyID::kGap => &[CSSPropertyID::kRowGap, CSSPropertyID::kColumnGap],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1054
        CSSPropertyID::kGrid => &[
            CSSPropertyID::kGridTemplateRows,
            CSSPropertyID::kGridTemplateColumns,
            CSSPropertyID::kGridTemplateAreas,
            CSSPropertyID::kGridAutoFlow,
            CSSPropertyID::kGridAutoRows,
            CSSPropertyID::kGridAutoColumns,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1069
        CSSPropertyID::kGridArea => &[
            CSSPropertyID::kGridRowStart,
            CSSPropertyID::kGridColumnStart,
            CSSPropertyID::kGridRowEnd,
            CSSPropertyID::kGridColumnEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1082
        CSSPropertyID::kGridColumn => &[
            CSSPropertyID::kGridColumnStart,
            CSSPropertyID::kGridColumnEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1109
        CSSPropertyID::kGridLanes => &[
            CSSPropertyID::kGridTemplateAreas,
            CSSPropertyID::kGridTemplateColumns,
            CSSPropertyID::kGridTemplateRows,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1126
        CSSPropertyID::kGridRow => &[CSSPropertyID::kGridRowStart, CSSPropertyID::kGridRowEnd],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1137
        CSSPropertyID::kGridTemplate => &[
            CSSPropertyID::kGridTemplateRows,
            CSSPropertyID::kGridTemplateColumns,
            CSSPropertyID::kGridTemplateAreas,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1149
        CSSPropertyID::kInset => &[
            CSSPropertyID::kTop,
            CSSPropertyID::kRight,
            CSSPropertyID::kBottom,
            CSSPropertyID::kLeft,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1162
        CSSPropertyID::kInsetBlock => &[
            CSSPropertyID::kInsetBlockStart,
            CSSPropertyID::kInsetBlockEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1173
        CSSPropertyID::kInsetInline => &[
            CSSPropertyID::kInsetInlineStart,
            CSSPropertyID::kInsetInlineEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1184
        CSSPropertyID::kInterestDelay => &[
            CSSPropertyID::kInterestDelayStart,
            CSSPropertyID::kInterestDelayEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1195
        CSSPropertyID::kListStyle => &[
            CSSPropertyID::kListStylePosition,
            CSSPropertyID::kListStyleImage,
            CSSPropertyID::kListStyleType,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1207
        CSSPropertyID::kMargin => &[
            CSSPropertyID::kMarginTop,
            CSSPropertyID::kMarginRight,
            CSSPropertyID::kMarginBottom,
            CSSPropertyID::kMarginLeft,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1220
        CSSPropertyID::kMarginBlock => &[
            CSSPropertyID::kMarginBlockStart,
            CSSPropertyID::kMarginBlockEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1231
        CSSPropertyID::kMarginInline => &[
            CSSPropertyID::kMarginInlineStart,
            CSSPropertyID::kMarginInlineEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1242
        CSSPropertyID::kMarker => &[
            CSSPropertyID::kMarkerStart,
            CSSPropertyID::kMarkerMid,
            CSSPropertyID::kMarkerEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1254
        CSSPropertyID::kMask => &[
            CSSPropertyID::kMaskImage,
            CSSPropertyID::kWebkitMaskPositionX,
            CSSPropertyID::kWebkitMaskPositionY,
            CSSPropertyID::kMaskSize,
            CSSPropertyID::kMaskRepeat,
            CSSPropertyID::kMaskOrigin,
            CSSPropertyID::kMaskClip,
            CSSPropertyID::kMaskComposite,
            CSSPropertyID::kMaskMode,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1272
        CSSPropertyID::kMaskPosition => &[
            CSSPropertyID::kWebkitMaskPositionX,
            CSSPropertyID::kWebkitMaskPositionY,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1283
        CSSPropertyID::kOffset => &[
            CSSPropertyID::kOffsetPosition,
            CSSPropertyID::kOffsetPath,
            CSSPropertyID::kOffsetDistance,
            CSSPropertyID::kOffsetRotate,
            CSSPropertyID::kOffsetAnchor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1297
        CSSPropertyID::kOutline => &[
            CSSPropertyID::kOutlineColor,
            CSSPropertyID::kOutlineStyle,
            CSSPropertyID::kOutlineWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1309
        CSSPropertyID::kOverflow => &[CSSPropertyID::kOverflowX, CSSPropertyID::kOverflowY],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1320
        CSSPropertyID::kOverscrollBehavior => &[
            CSSPropertyID::kOverscrollBehaviorX,
            CSSPropertyID::kOverscrollBehaviorY,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1331
        CSSPropertyID::kPadding => &[
            CSSPropertyID::kPaddingTop,
            CSSPropertyID::kPaddingRight,
            CSSPropertyID::kPaddingBottom,
            CSSPropertyID::kPaddingLeft,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1344
        CSSPropertyID::kPaddingBlock => &[
            CSSPropertyID::kPaddingBlockStart,
            CSSPropertyID::kPaddingBlockEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1355
        CSSPropertyID::kPaddingInline => &[
            CSSPropertyID::kPaddingInlineStart,
            CSSPropertyID::kPaddingInlineEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1366
        CSSPropertyID::kPageBreakAfter => &[CSSPropertyID::kBreakAfter],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1376
        CSSPropertyID::kPageBreakBefore => &[CSSPropertyID::kBreakBefore],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1386
        CSSPropertyID::kPageBreakInside => &[CSSPropertyID::kBreakInside],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1396
        CSSPropertyID::kPlaceContent => {
            &[CSSPropertyID::kAlignContent, CSSPropertyID::kJustifyContent]
        },
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1407
        CSSPropertyID::kPlaceItems => &[CSSPropertyID::kAlignItems, CSSPropertyID::kJustifyItems],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1418
        CSSPropertyID::kPlaceSelf => &[CSSPropertyID::kAlignSelf, CSSPropertyID::kJustifySelf],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1429
        CSSPropertyID::kPositionTry => &[
            CSSPropertyID::kPositionTryOrder,
            CSSPropertyID::kPositionTryFallbacks,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1440
        CSSPropertyID::kRowRule => &[
            CSSPropertyID::kRowRuleWidth,
            CSSPropertyID::kRowRuleStyle,
            CSSPropertyID::kRowRuleColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1452
        CSSPropertyID::kRowRuleInset => &[
            CSSPropertyID::kRowRuleInsetCapStart,
            CSSPropertyID::kRowRuleInsetCapEnd,
            CSSPropertyID::kRowRuleInsetJunctionStart,
            CSSPropertyID::kRowRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1465
        CSSPropertyID::kRowRuleInsetCap => &[
            CSSPropertyID::kRowRuleInsetCapStart,
            CSSPropertyID::kRowRuleInsetCapEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1476
        CSSPropertyID::kRowRuleInsetEnd => &[
            CSSPropertyID::kRowRuleInsetCapEnd,
            CSSPropertyID::kRowRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1487
        CSSPropertyID::kRowRuleInsetJunction => &[
            CSSPropertyID::kRowRuleInsetJunctionStart,
            CSSPropertyID::kRowRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1498
        CSSPropertyID::kRowRuleInsetStart => &[
            CSSPropertyID::kRowRuleInsetCapStart,
            CSSPropertyID::kRowRuleInsetJunctionStart,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1509
        CSSPropertyID::kRule => &[
            CSSPropertyID::kColumnRuleWidth,
            CSSPropertyID::kColumnRuleStyle,
            CSSPropertyID::kColumnRuleColor,
            CSSPropertyID::kRowRuleWidth,
            CSSPropertyID::kRowRuleStyle,
            CSSPropertyID::kRowRuleColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1524
        CSSPropertyID::kRuleBreak => &[
            CSSPropertyID::kRowRuleBreak,
            CSSPropertyID::kColumnRuleBreak,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1535
        CSSPropertyID::kRuleColor => &[
            CSSPropertyID::kColumnRuleColor,
            CSSPropertyID::kRowRuleColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1546
        CSSPropertyID::kRuleInset => &[
            CSSPropertyID::kRowRuleInsetCapStart,
            CSSPropertyID::kRowRuleInsetCapEnd,
            CSSPropertyID::kRowRuleInsetJunctionStart,
            CSSPropertyID::kRowRuleInsetJunctionEnd,
            CSSPropertyID::kColumnRuleInsetCapStart,
            CSSPropertyID::kColumnRuleInsetCapEnd,
            CSSPropertyID::kColumnRuleInsetJunctionStart,
            CSSPropertyID::kColumnRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1563
        CSSPropertyID::kRuleInsetCap => &[
            CSSPropertyID::kRowRuleInsetCapStart,
            CSSPropertyID::kRowRuleInsetCapEnd,
            CSSPropertyID::kColumnRuleInsetCapStart,
            CSSPropertyID::kColumnRuleInsetCapEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1576
        CSSPropertyID::kRuleInsetEnd => &[
            CSSPropertyID::kColumnRuleInsetCapEnd,
            CSSPropertyID::kColumnRuleInsetJunctionEnd,
            CSSPropertyID::kRowRuleInsetCapEnd,
            CSSPropertyID::kRowRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1589
        CSSPropertyID::kRuleInsetJunction => &[
            CSSPropertyID::kRowRuleInsetJunctionStart,
            CSSPropertyID::kRowRuleInsetJunctionEnd,
            CSSPropertyID::kColumnRuleInsetJunctionStart,
            CSSPropertyID::kColumnRuleInsetJunctionEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1602
        CSSPropertyID::kRuleInsetStart => &[
            CSSPropertyID::kColumnRuleInsetCapStart,
            CSSPropertyID::kColumnRuleInsetJunctionStart,
            CSSPropertyID::kRowRuleInsetCapStart,
            CSSPropertyID::kRowRuleInsetJunctionStart,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1615
        CSSPropertyID::kRuleStyle => &[
            CSSPropertyID::kColumnRuleStyle,
            CSSPropertyID::kRowRuleStyle,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1626
        CSSPropertyID::kRuleVisibilityItems => &[
            CSSPropertyID::kColumnRuleVisibilityItems,
            CSSPropertyID::kRowRuleVisibilityItems,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1637
        CSSPropertyID::kRuleWidth => &[
            CSSPropertyID::kColumnRuleWidth,
            CSSPropertyID::kRowRuleWidth,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1648
        CSSPropertyID::kScrollMargin => &[
            CSSPropertyID::kScrollMarginTop,
            CSSPropertyID::kScrollMarginRight,
            CSSPropertyID::kScrollMarginBottom,
            CSSPropertyID::kScrollMarginLeft,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1661
        CSSPropertyID::kScrollMarginBlock => &[
            CSSPropertyID::kScrollMarginBlockStart,
            CSSPropertyID::kScrollMarginBlockEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1672
        CSSPropertyID::kScrollMarginInline => &[
            CSSPropertyID::kScrollMarginInlineStart,
            CSSPropertyID::kScrollMarginInlineEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1683
        CSSPropertyID::kScrollPadding => &[
            CSSPropertyID::kScrollPaddingTop,
            CSSPropertyID::kScrollPaddingRight,
            CSSPropertyID::kScrollPaddingBottom,
            CSSPropertyID::kScrollPaddingLeft,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1696
        CSSPropertyID::kScrollPaddingBlock => &[
            CSSPropertyID::kScrollPaddingBlockStart,
            CSSPropertyID::kScrollPaddingBlockEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1707
        CSSPropertyID::kScrollPaddingInline => &[
            CSSPropertyID::kScrollPaddingInlineStart,
            CSSPropertyID::kScrollPaddingInlineEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1718
        CSSPropertyID::kScrollTimeline => &[
            CSSPropertyID::kScrollTimelineName,
            CSSPropertyID::kScrollTimelineAxis,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1729
        CSSPropertyID::kTextBox => &[CSSPropertyID::kTextBoxTrim, CSSPropertyID::kTextBoxEdge],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1740
        CSSPropertyID::kTextDecoration => &[
            CSSPropertyID::kTextDecorationLine,
            CSSPropertyID::kTextDecorationThickness,
            CSSPropertyID::kTextDecorationStyle,
            CSSPropertyID::kTextDecorationColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1753
        CSSPropertyID::kTextEmphasis => &[
            CSSPropertyID::kTextEmphasisStyle,
            CSSPropertyID::kTextEmphasisColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1764
        CSSPropertyID::kTextSpacing => &[
            CSSPropertyID::kTextAutospace,
            CSSPropertyID::kTextSpacingTrim,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1775
        CSSPropertyID::kTextWrap => &[CSSPropertyID::kTextWrapMode, CSSPropertyID::kTextWrapStyle],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1786
        CSSPropertyID::kTimelineTrigger => &[
            CSSPropertyID::kTimelineTriggerName,
            CSSPropertyID::kTimelineTriggerSource,
            CSSPropertyID::kTimelineTriggerActivationRangeStart,
            CSSPropertyID::kTimelineTriggerActivationRangeEnd,
            CSSPropertyID::kTimelineTriggerActiveRangeStart,
            CSSPropertyID::kTimelineTriggerActiveRangeEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1814
        CSSPropertyID::kTimelineTriggerActivationRange => &[
            CSSPropertyID::kTimelineTriggerActivationRangeStart,
            CSSPropertyID::kTimelineTriggerActivationRangeEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1838
        CSSPropertyID::kTimelineTriggerActiveRange => &[
            CSSPropertyID::kTimelineTriggerActiveRangeStart,
            CSSPropertyID::kTimelineTriggerActiveRangeEnd,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1862
        CSSPropertyID::kTransition => &[
            CSSPropertyID::kTransitionProperty,
            CSSPropertyID::kTransitionDuration,
            CSSPropertyID::kTransitionTimingFunction,
            CSSPropertyID::kTransitionDelay,
            CSSPropertyID::kTransitionBehavior,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1876
        CSSPropertyID::kViewTimeline => &[
            CSSPropertyID::kViewTimelineName,
            CSSPropertyID::kViewTimelineAxis,
            CSSPropertyID::kViewTimelineInset,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1888
        CSSPropertyID::kWebkitColumnBreakAfter => &[CSSPropertyID::kBreakAfter],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1898
        CSSPropertyID::kWebkitColumnBreakBefore => &[CSSPropertyID::kBreakBefore],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1908
        CSSPropertyID::kWebkitColumnBreakInside => &[CSSPropertyID::kBreakInside],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1918
        CSSPropertyID::kWebkitMaskBoxImage => &[
            CSSPropertyID::kWebkitMaskBoxImageSource,
            CSSPropertyID::kWebkitMaskBoxImageSlice,
            CSSPropertyID::kWebkitMaskBoxImageWidth,
            CSSPropertyID::kWebkitMaskBoxImageOutset,
            CSSPropertyID::kWebkitMaskBoxImageRepeat,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1932
        CSSPropertyID::kWebkitTextStroke => &[
            CSSPropertyID::kWebkitTextStrokeWidth,
            CSSPropertyID::kWebkitTextStrokeColor,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:1943
        CSSPropertyID::kWhiteSpace => &[
            CSSPropertyID::kWhiteSpaceCollapse,
            CSSPropertyID::kTextWrapMode,
        ],
        // cpp: out/Min/gen/third_party/blink/renderer/core/style_property_shorthand.cc:946
        CSSPropertyID::kFont => &[
            CSSPropertyID::kFontStyle,
            CSSPropertyID::kFontVariantLigatures,
            CSSPropertyID::kFontVariantCaps,
            CSSPropertyID::kFontVariantNumeric,
            CSSPropertyID::kFontVariantEastAsian,
            CSSPropertyID::kFontVariantAlternates,
            CSSPropertyID::kFontVariantPosition,
            CSSPropertyID::kFontVariantEmoji,
            CSSPropertyID::kFontWeight,
            CSSPropertyID::kFontStretch,
            CSSPropertyID::kFontSize,
            CSSPropertyID::kLineHeight,
            CSSPropertyID::kFontFamily,
            CSSPropertyID::kFontOpticalSizing,
            CSSPropertyID::kFontSizeAdjust,
            CSSPropertyID::kFontKerning,
            CSSPropertyID::kFontFeatureSettings,
            CSSPropertyID::kFontVariationSettings,
            CSSPropertyID::kFontLanguageOverride,
        ],
        _ => &[],
    })
}

// Exposure precedes the two-bit shorthand index in CSSPropertyValue.
// Both feature sets have const exposure checks. Keep the generated order
// and build the exposed prefix once, with no allocation per declaration.
macro_rules! exposed_shorthands {
    ($features:ident, $($id:expr),+ $(,)?) => {{
        const IDS: &[CSSPropertyID] = &[$($id),+];
        const EXPOSED: ([CSSPropertyID; IDS.len()], usize) = {
            let mut ids = [CSSPropertyID::kInvalid; IDS.len()];
            let mut i = 0;
            let mut len = 0;
            while i < IDS.len() {
                if crate::$features::IsExposed(IDS[i]) {
                    ids[len] = IDS[i];
                    len += 1;
                }
                i += 1;
            }
            (ids, len)
        };
        const { EXPOSED.0.split_at(EXPOSED.1).0 }
    }};
}

pub fn MatchingShorthands(id: CSSPropertyID) -> Vec<CSSPropertyID> {
    MatchingShorthandIds(id).to_vec()
}

pub fn MatchingShorthandIds(id: CSSPropertyID) -> &'static [CSSPropertyID] {
    crate::match_css_property!(id, {
        CSSPropertyID::kMaxLines => exposed_shorthands!(
            line_features,
            CSSPropertyID::kAlternativeLineClampShorthand,
            CSSPropertyID::kAlternativeWebkitLineClampShorthand,
        ),
        CSSPropertyID::kBlockEllipsis => exposed_shorthands!(
            line_features,
            CSSPropertyID::kAlternativeLineClampShorthand,
            CSSPropertyID::kAlternativeWebkitLineClampShorthand,
        ),
        CSSPropertyID::kContinue => exposed_shorthands!(
            line_features,
            CSSPropertyID::kAlternativeLineClampShorthand,
            CSSPropertyID::kAlternativeWebkitLineClampShorthand,
        ),
        CSSPropertyID::kAnimationDuration => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationTimingFunction => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationDelay => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationIterationCount => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationDirection => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationFillMode => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationPlayState => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationName => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationTimeline => &[CSSPropertyID::kAnimation],
        CSSPropertyID::kAnimationRangeStart => {
            &[CSSPropertyID::kAnimation, CSSPropertyID::kAnimationRange]
        },
        CSSPropertyID::kAnimationRangeEnd => {
            &[CSSPropertyID::kAnimation, CSSPropertyID::kAnimationRange]
        },
        CSSPropertyID::kBackgroundImage => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBackgroundPositionX => &[
            CSSPropertyID::kBackground,
            CSSPropertyID::kBackgroundPosition,
        ],
        CSSPropertyID::kBackgroundPositionY => &[
            CSSPropertyID::kBackground,
            CSSPropertyID::kBackgroundPosition,
        ],
        CSSPropertyID::kBackgroundSize => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBackgroundRepeat => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBackgroundAttachment => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBackgroundOrigin => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBackgroundClip => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBackgroundColor => &[CSSPropertyID::kBackground],
        CSSPropertyID::kBorderTopColor => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderColor,
            CSSPropertyID::kBorderTop,
        ],
        CSSPropertyID::kBorderTopStyle => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderStyle,
            CSSPropertyID::kBorderTop,
        ],
        CSSPropertyID::kBorderTopWidth => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderWidth,
            CSSPropertyID::kBorderTop,
        ],
        CSSPropertyID::kBorderRightColor => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderColor,
            CSSPropertyID::kBorderRight,
        ],
        CSSPropertyID::kBorderRightStyle => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderStyle,
            CSSPropertyID::kBorderRight,
        ],
        CSSPropertyID::kBorderRightWidth => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderWidth,
            CSSPropertyID::kBorderRight,
        ],
        CSSPropertyID::kBorderBottomColor => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderColor,
            CSSPropertyID::kBorderBottom,
        ],
        CSSPropertyID::kBorderBottomStyle => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderStyle,
            CSSPropertyID::kBorderBottom,
        ],
        CSSPropertyID::kBorderBottomWidth => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderWidth,
            CSSPropertyID::kBorderBottom,
        ],
        CSSPropertyID::kBorderLeftColor => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderColor,
            CSSPropertyID::kBorderLeft,
        ],
        CSSPropertyID::kBorderLeftStyle => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderStyle,
            CSSPropertyID::kBorderLeft,
        ],
        CSSPropertyID::kBorderLeftWidth => &[
            CSSPropertyID::kBorder,
            CSSPropertyID::kBorderWidth,
            CSSPropertyID::kBorderLeft,
        ],
        CSSPropertyID::kBorderImageSource => {
            &[CSSPropertyID::kBorder, CSSPropertyID::kBorderImage]
        },
        CSSPropertyID::kBorderImageSlice => {
            &[CSSPropertyID::kBorder, CSSPropertyID::kBorderImage]
        },
        CSSPropertyID::kBorderImageWidth => {
            &[CSSPropertyID::kBorder, CSSPropertyID::kBorderImage]
        },
        CSSPropertyID::kBorderImageOutset => {
            &[CSSPropertyID::kBorder, CSSPropertyID::kBorderImage]
        },
        CSSPropertyID::kBorderImageRepeat => {
            &[CSSPropertyID::kBorder, CSSPropertyID::kBorderImage]
        },
        CSSPropertyID::kBorderBlockStartColor => &[
            CSSPropertyID::kBorderBlock,
            CSSPropertyID::kBorderBlockStart,
            CSSPropertyID::kBorderBlockColor,
        ],
        CSSPropertyID::kBorderBlockStartStyle => &[
            CSSPropertyID::kBorderBlock,
            CSSPropertyID::kBorderBlockStart,
            CSSPropertyID::kBorderBlockStyle,
        ],
        CSSPropertyID::kBorderBlockStartWidth => &[
            CSSPropertyID::kBorderBlock,
            CSSPropertyID::kBorderBlockStart,
            CSSPropertyID::kBorderBlockWidth,
        ],
        CSSPropertyID::kBorderBlockEndColor => &[
            CSSPropertyID::kBorderBlock,
            CSSPropertyID::kBorderBlockEnd,
            CSSPropertyID::kBorderBlockColor,
        ],
        CSSPropertyID::kBorderBlockEndStyle => &[
            CSSPropertyID::kBorderBlock,
            CSSPropertyID::kBorderBlockEnd,
            CSSPropertyID::kBorderBlockStyle,
        ],
        CSSPropertyID::kBorderBlockEndWidth => &[
            CSSPropertyID::kBorderBlock,
            CSSPropertyID::kBorderBlockEnd,
            CSSPropertyID::kBorderBlockWidth,
        ],
        CSSPropertyID::kBorderInlineStartColor => &[
            CSSPropertyID::kBorderInline,
            CSSPropertyID::kBorderInlineStart,
            CSSPropertyID::kBorderInlineColor,
        ],
        CSSPropertyID::kBorderInlineStartStyle => &[
            CSSPropertyID::kBorderInline,
            CSSPropertyID::kBorderInlineStart,
            CSSPropertyID::kBorderInlineStyle,
        ],
        CSSPropertyID::kBorderInlineStartWidth => &[
            CSSPropertyID::kBorderInline,
            CSSPropertyID::kBorderInlineStart,
            CSSPropertyID::kBorderInlineWidth,
        ],
        CSSPropertyID::kBorderInlineEndColor => &[
            CSSPropertyID::kBorderInline,
            CSSPropertyID::kBorderInlineEnd,
            CSSPropertyID::kBorderInlineColor,
        ],
        CSSPropertyID::kBorderInlineEndStyle => &[
            CSSPropertyID::kBorderInline,
            CSSPropertyID::kBorderInlineEnd,
            CSSPropertyID::kBorderInlineStyle,
        ],
        CSSPropertyID::kBorderInlineEndWidth => &[
            CSSPropertyID::kBorderInline,
            CSSPropertyID::kBorderInlineEnd,
            CSSPropertyID::kBorderInlineWidth,
        ],
        CSSPropertyID::kBorderTopLeftRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kBorderRadius,
            CSSPropertyID::kCornerLeft,
            CSSPropertyID::kCornerTop,
            CSSPropertyID::kCornerTopLeft,
        ),
        CSSPropertyID::kBorderTopRightRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kBorderRadius,
            CSSPropertyID::kCornerRight,
            CSSPropertyID::kCornerTop,
            CSSPropertyID::kCornerTopRight,
        ),
        CSSPropertyID::kBorderBottomRightRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kBorderRadius,
            CSSPropertyID::kCornerBottom,
            CSSPropertyID::kCornerRight,
            CSSPropertyID::kCornerBottomRight,
        ),
        CSSPropertyID::kBorderBottomLeftRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kBorderRadius,
            CSSPropertyID::kCornerBottom,
            CSSPropertyID::kCornerLeft,
            CSSPropertyID::kCornerBottomLeft,
        ),
        CSSPropertyID::kWebkitBorderHorizontalSpacing => &[CSSPropertyID::kBorderSpacing],
        CSSPropertyID::kWebkitBorderVerticalSpacing => &[CSSPropertyID::kBorderSpacing],
        CSSPropertyID::kColumnRuleWidth => &[
            CSSPropertyID::kRule,
            CSSPropertyID::kColumnRule,
            CSSPropertyID::kRuleWidth,
        ],
        CSSPropertyID::kColumnRuleStyle => &[
            CSSPropertyID::kRule,
            CSSPropertyID::kColumnRule,
            CSSPropertyID::kRuleStyle,
        ],
        CSSPropertyID::kColumnRuleColor => &[
            CSSPropertyID::kRule,
            CSSPropertyID::kColumnRule,
            CSSPropertyID::kRuleColor,
        ],
        CSSPropertyID::kColumnRuleInsetCapStart => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kColumnRuleInset,
            CSSPropertyID::kRuleInsetCap,
            CSSPropertyID::kRuleInsetStart,
            CSSPropertyID::kColumnRuleInsetCap,
            CSSPropertyID::kColumnRuleInsetStart,
        ],
        CSSPropertyID::kColumnRuleInsetCapEnd => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kColumnRuleInset,
            CSSPropertyID::kRuleInsetCap,
            CSSPropertyID::kRuleInsetEnd,
            CSSPropertyID::kColumnRuleInsetCap,
            CSSPropertyID::kColumnRuleInsetEnd,
        ],
        CSSPropertyID::kColumnRuleInsetJunctionStart => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kColumnRuleInset,
            CSSPropertyID::kRuleInsetJunction,
            CSSPropertyID::kRuleInsetStart,
            CSSPropertyID::kColumnRuleInsetJunction,
            CSSPropertyID::kColumnRuleInsetStart,
        ],
        CSSPropertyID::kColumnRuleInsetJunctionEnd => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kColumnRuleInset,
            CSSPropertyID::kRuleInsetEnd,
            CSSPropertyID::kRuleInsetJunction,
            CSSPropertyID::kColumnRuleInsetEnd,
            CSSPropertyID::kColumnRuleInsetJunction,
        ],
        CSSPropertyID::kColumnWidth => &[CSSPropertyID::kColumns],
        CSSPropertyID::kColumnCount => &[CSSPropertyID::kColumns],
        CSSPropertyID::kColumnHeight => &[CSSPropertyID::kColumns],
        CSSPropertyID::kColumnWrap => &[CSSPropertyID::kColumns],
        CSSPropertyID::kContainIntrinsicWidth => &[CSSPropertyID::kContainIntrinsicSize],
        CSSPropertyID::kContainIntrinsicHeight => &[CSSPropertyID::kContainIntrinsicSize],
        CSSPropertyID::kContainerName => &[CSSPropertyID::kContainer],
        CSSPropertyID::kContainerType => &[CSSPropertyID::kContainer],
        CSSPropertyID::kCornerTopLeftShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kCornerLeft,
            CSSPropertyID::kCornerShape,
            CSSPropertyID::kCornerTop,
            CSSPropertyID::kCornerLeftShape,
            CSSPropertyID::kCornerTopLeft,
            CSSPropertyID::kCornerTopShape,
        ),
        CSSPropertyID::kCornerTopRightShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kCornerRight,
            CSSPropertyID::kCornerShape,
            CSSPropertyID::kCornerTop,
            CSSPropertyID::kCornerRightShape,
            CSSPropertyID::kCornerTopRight,
            CSSPropertyID::kCornerTopShape,
        ),
        CSSPropertyID::kCornerBottomRightShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kCornerBottom,
            CSSPropertyID::kCornerRight,
            CSSPropertyID::kCornerShape,
            CSSPropertyID::kCornerBottomRight,
            CSSPropertyID::kCornerBottomShape,
            CSSPropertyID::kCornerRightShape,
        ),
        CSSPropertyID::kCornerBottomLeftShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCorner,
            CSSPropertyID::kCornerBottom,
            CSSPropertyID::kCornerLeft,
            CSSPropertyID::kCornerShape,
            CSSPropertyID::kCornerBottomLeft,
            CSSPropertyID::kCornerBottomShape,
            CSSPropertyID::kCornerLeftShape,
        ),
        CSSPropertyID::kBorderEndStartRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockEnd,
            CSSPropertyID::kCornerInlineStart,
            CSSPropertyID::kCornerEndStart,
        ),
        CSSPropertyID::kCornerEndStartShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockEnd,
            CSSPropertyID::kCornerInlineStart,
            CSSPropertyID::kCornerBlockEndShape,
            CSSPropertyID::kCornerEndStart,
            CSSPropertyID::kCornerInlineStartShape,
        ),
        CSSPropertyID::kBorderEndEndRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockEnd,
            CSSPropertyID::kCornerInlineEnd,
            CSSPropertyID::kCornerEndEnd,
        ),
        CSSPropertyID::kCornerEndEndShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockEnd,
            CSSPropertyID::kCornerInlineEnd,
            CSSPropertyID::kCornerBlockEndShape,
            CSSPropertyID::kCornerEndEnd,
            CSSPropertyID::kCornerInlineEndShape,
        ),
        CSSPropertyID::kBorderStartStartRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockStart,
            CSSPropertyID::kCornerInlineStart,
            CSSPropertyID::kCornerStartStart,
        ),
        CSSPropertyID::kCornerStartStartShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockStart,
            CSSPropertyID::kCornerInlineStart,
            CSSPropertyID::kCornerBlockStartShape,
            CSSPropertyID::kCornerInlineStartShape,
            CSSPropertyID::kCornerStartStart,
        ),
        CSSPropertyID::kBorderStartEndRadius => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockStart,
            CSSPropertyID::kCornerInlineEnd,
            CSSPropertyID::kCornerStartEnd,
        ),
        CSSPropertyID::kCornerStartEndShape => exposed_shorthands!(
            corner_features,
            CSSPropertyID::kCornerBlockStart,
            CSSPropertyID::kCornerInlineEnd,
            CSSPropertyID::kCornerBlockStartShape,
            CSSPropertyID::kCornerInlineEndShape,
            CSSPropertyID::kCornerStartEnd,
        ),
        CSSPropertyID::kFlexGrow => &[CSSPropertyID::kFlex],
        CSSPropertyID::kFlexShrink => &[CSSPropertyID::kFlex],
        CSSPropertyID::kFlexBasis => &[CSSPropertyID::kFlex],
        CSSPropertyID::kFlexDirection => &[CSSPropertyID::kFlexFlow],
        CSSPropertyID::kFlexWrap => &[CSSPropertyID::kFlexFlow],
        CSSPropertyID::kFontStyle => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontVariantLigatures => {
            &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant]
        },
        CSSPropertyID::kFontVariantCaps => &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant],
        CSSPropertyID::kFontVariantNumeric => {
            &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant]
        },
        CSSPropertyID::kFontVariantEastAsian => {
            &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant]
        },
        CSSPropertyID::kFontVariantAlternates => {
            &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant]
        },
        CSSPropertyID::kFontVariantPosition => {
            &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant]
        },
        CSSPropertyID::kFontVariantEmoji => &[CSSPropertyID::kFont, CSSPropertyID::kFontVariant],
        CSSPropertyID::kFontWeight => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontStretch => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontSize => &[CSSPropertyID::kFont],
        CSSPropertyID::kLineHeight => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontFamily => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontOpticalSizing => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontSizeAdjust => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontKerning => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontFeatureSettings => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontVariationSettings => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontLanguageOverride => &[CSSPropertyID::kFont],
        CSSPropertyID::kFontSynthesisWeight => &[CSSPropertyID::kFontSynthesis],
        CSSPropertyID::kFontSynthesisStyle => &[CSSPropertyID::kFontSynthesis],
        CSSPropertyID::kFontSynthesisSmallCaps => &[CSSPropertyID::kFontSynthesis],
        CSSPropertyID::kRowGap => &[CSSPropertyID::kGap],
        CSSPropertyID::kColumnGap => &[CSSPropertyID::kGap],
        CSSPropertyID::kGridTemplateRows => &[
            CSSPropertyID::kGrid,
            CSSPropertyID::kGridLanes,
            CSSPropertyID::kGridTemplate,
        ],
        CSSPropertyID::kGridTemplateColumns => &[
            CSSPropertyID::kGrid,
            CSSPropertyID::kGridLanes,
            CSSPropertyID::kGridTemplate,
        ],
        CSSPropertyID::kGridTemplateAreas => &[
            CSSPropertyID::kGrid,
            CSSPropertyID::kGridLanes,
            CSSPropertyID::kGridTemplate,
        ],
        CSSPropertyID::kGridAutoFlow => &[CSSPropertyID::kGrid],
        CSSPropertyID::kGridAutoRows => &[CSSPropertyID::kGrid],
        CSSPropertyID::kGridAutoColumns => &[CSSPropertyID::kGrid],
        CSSPropertyID::kGridRowStart => &[CSSPropertyID::kGridArea, CSSPropertyID::kGridRow],
        CSSPropertyID::kGridColumnStart => {
            &[CSSPropertyID::kGridArea, CSSPropertyID::kGridColumn]
        },
        CSSPropertyID::kGridRowEnd => &[CSSPropertyID::kGridArea, CSSPropertyID::kGridRow],
        CSSPropertyID::kGridColumnEnd => &[CSSPropertyID::kGridArea, CSSPropertyID::kGridColumn],
        CSSPropertyID::kGridLanesDirection => &[CSSPropertyID::kGridLanes],
        CSSPropertyID::kTop => &[CSSPropertyID::kInset],
        CSSPropertyID::kRight => &[CSSPropertyID::kInset],
        CSSPropertyID::kBottom => &[CSSPropertyID::kInset],
        CSSPropertyID::kLeft => &[CSSPropertyID::kInset],
        CSSPropertyID::kInsetBlockStart => &[CSSPropertyID::kInsetBlock],
        CSSPropertyID::kInsetBlockEnd => &[CSSPropertyID::kInsetBlock],
        CSSPropertyID::kInsetInlineStart => &[CSSPropertyID::kInsetInline],
        CSSPropertyID::kInsetInlineEnd => &[CSSPropertyID::kInsetInline],
        CSSPropertyID::kInterestDelayStart => &[CSSPropertyID::kInterestDelay],
        CSSPropertyID::kInterestDelayEnd => &[CSSPropertyID::kInterestDelay],
        CSSPropertyID::kListStylePosition => &[CSSPropertyID::kListStyle],
        CSSPropertyID::kListStyleImage => &[CSSPropertyID::kListStyle],
        CSSPropertyID::kListStyleType => &[CSSPropertyID::kListStyle],
        CSSPropertyID::kMarginTop => &[CSSPropertyID::kMargin],
        CSSPropertyID::kMarginRight => &[CSSPropertyID::kMargin],
        CSSPropertyID::kMarginBottom => &[CSSPropertyID::kMargin],
        CSSPropertyID::kMarginLeft => &[CSSPropertyID::kMargin],
        CSSPropertyID::kMarginBlockStart => &[CSSPropertyID::kMarginBlock],
        CSSPropertyID::kMarginBlockEnd => &[CSSPropertyID::kMarginBlock],
        CSSPropertyID::kMarginInlineStart => &[CSSPropertyID::kMarginInline],
        CSSPropertyID::kMarginInlineEnd => &[CSSPropertyID::kMarginInline],
        CSSPropertyID::kMarkerStart => &[CSSPropertyID::kMarker],
        CSSPropertyID::kMarkerMid => &[CSSPropertyID::kMarker],
        CSSPropertyID::kMarkerEnd => &[CSSPropertyID::kMarker],
        CSSPropertyID::kMaskImage => &[CSSPropertyID::kMask],
        CSSPropertyID::kWebkitMaskPositionX => {
            &[CSSPropertyID::kMask, CSSPropertyID::kMaskPosition]
        },
        CSSPropertyID::kWebkitMaskPositionY => {
            &[CSSPropertyID::kMask, CSSPropertyID::kMaskPosition]
        },
        CSSPropertyID::kMaskSize => &[CSSPropertyID::kMask],
        CSSPropertyID::kMaskRepeat => &[CSSPropertyID::kMask],
        CSSPropertyID::kMaskOrigin => &[CSSPropertyID::kMask],
        CSSPropertyID::kMaskClip => &[CSSPropertyID::kMask],
        CSSPropertyID::kMaskComposite => &[CSSPropertyID::kMask],
        CSSPropertyID::kMaskMode => &[CSSPropertyID::kMask],
        CSSPropertyID::kOffsetPosition => &[CSSPropertyID::kOffset],
        CSSPropertyID::kOffsetPath => &[CSSPropertyID::kOffset],
        CSSPropertyID::kOffsetDistance => &[CSSPropertyID::kOffset],
        CSSPropertyID::kOffsetRotate => &[CSSPropertyID::kOffset],
        CSSPropertyID::kOffsetAnchor => &[CSSPropertyID::kOffset],
        CSSPropertyID::kOutlineColor => &[CSSPropertyID::kOutline],
        CSSPropertyID::kOutlineStyle => &[CSSPropertyID::kOutline],
        CSSPropertyID::kOutlineWidth => &[CSSPropertyID::kOutline],
        CSSPropertyID::kOverflowX => &[CSSPropertyID::kOverflow],
        CSSPropertyID::kOverflowY => &[CSSPropertyID::kOverflow],
        CSSPropertyID::kOverscrollBehaviorX => &[CSSPropertyID::kOverscrollBehavior],
        CSSPropertyID::kOverscrollBehaviorY => &[CSSPropertyID::kOverscrollBehavior],
        CSSPropertyID::kPaddingTop => &[CSSPropertyID::kPadding],
        CSSPropertyID::kPaddingRight => &[CSSPropertyID::kPadding],
        CSSPropertyID::kPaddingBottom => &[CSSPropertyID::kPadding],
        CSSPropertyID::kPaddingLeft => &[CSSPropertyID::kPadding],
        CSSPropertyID::kPaddingBlockStart => &[CSSPropertyID::kPaddingBlock],
        CSSPropertyID::kPaddingBlockEnd => &[CSSPropertyID::kPaddingBlock],
        CSSPropertyID::kPaddingInlineStart => &[CSSPropertyID::kPaddingInline],
        CSSPropertyID::kPaddingInlineEnd => &[CSSPropertyID::kPaddingInline],
        CSSPropertyID::kBreakAfter => &[
            CSSPropertyID::kPageBreakAfter,
            CSSPropertyID::kWebkitColumnBreakAfter,
        ],
        CSSPropertyID::kBreakBefore => &[
            CSSPropertyID::kPageBreakBefore,
            CSSPropertyID::kWebkitColumnBreakBefore,
        ],
        CSSPropertyID::kBreakInside => &[
            CSSPropertyID::kPageBreakInside,
            CSSPropertyID::kWebkitColumnBreakInside,
        ],
        CSSPropertyID::kAlignContent => &[CSSPropertyID::kPlaceContent],
        CSSPropertyID::kJustifyContent => &[CSSPropertyID::kPlaceContent],
        CSSPropertyID::kAlignItems => &[CSSPropertyID::kPlaceItems],
        CSSPropertyID::kJustifyItems => &[CSSPropertyID::kPlaceItems],
        CSSPropertyID::kAlignSelf => &[CSSPropertyID::kPlaceSelf],
        CSSPropertyID::kJustifySelf => &[CSSPropertyID::kPlaceSelf],
        CSSPropertyID::kPositionTryOrder => &[CSSPropertyID::kPositionTry],
        CSSPropertyID::kPositionTryFallbacks => &[CSSPropertyID::kPositionTry],
        CSSPropertyID::kRowRuleWidth => &[
            CSSPropertyID::kRule,
            CSSPropertyID::kRowRule,
            CSSPropertyID::kRuleWidth,
        ],
        CSSPropertyID::kRowRuleStyle => &[
            CSSPropertyID::kRule,
            CSSPropertyID::kRowRule,
            CSSPropertyID::kRuleStyle,
        ],
        CSSPropertyID::kRowRuleColor => &[
            CSSPropertyID::kRule,
            CSSPropertyID::kRowRule,
            CSSPropertyID::kRuleColor,
        ],
        CSSPropertyID::kRowRuleInsetCapStart => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kRowRuleInset,
            CSSPropertyID::kRuleInsetCap,
            CSSPropertyID::kRuleInsetStart,
            CSSPropertyID::kRowRuleInsetCap,
            CSSPropertyID::kRowRuleInsetStart,
        ],
        CSSPropertyID::kRowRuleInsetCapEnd => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kRowRuleInset,
            CSSPropertyID::kRuleInsetCap,
            CSSPropertyID::kRuleInsetEnd,
            CSSPropertyID::kRowRuleInsetCap,
            CSSPropertyID::kRowRuleInsetEnd,
        ],
        CSSPropertyID::kRowRuleInsetJunctionStart => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kRowRuleInset,
            CSSPropertyID::kRuleInsetJunction,
            CSSPropertyID::kRuleInsetStart,
            CSSPropertyID::kRowRuleInsetJunction,
            CSSPropertyID::kRowRuleInsetStart,
        ],
        CSSPropertyID::kRowRuleInsetJunctionEnd => &[
            CSSPropertyID::kRuleInset,
            CSSPropertyID::kRowRuleInset,
            CSSPropertyID::kRuleInsetEnd,
            CSSPropertyID::kRuleInsetJunction,
            CSSPropertyID::kRowRuleInsetEnd,
            CSSPropertyID::kRowRuleInsetJunction,
        ],
        CSSPropertyID::kRowRuleBreak => &[CSSPropertyID::kRuleBreak],
        CSSPropertyID::kColumnRuleBreak => &[CSSPropertyID::kRuleBreak],
        CSSPropertyID::kColumnRuleVisibilityItems => &[CSSPropertyID::kRuleVisibilityItems],
        CSSPropertyID::kRowRuleVisibilityItems => &[CSSPropertyID::kRuleVisibilityItems],
        CSSPropertyID::kScrollMarginTop => &[CSSPropertyID::kScrollMargin],
        CSSPropertyID::kScrollMarginRight => &[CSSPropertyID::kScrollMargin],
        CSSPropertyID::kScrollMarginBottom => &[CSSPropertyID::kScrollMargin],
        CSSPropertyID::kScrollMarginLeft => &[CSSPropertyID::kScrollMargin],
        CSSPropertyID::kScrollMarginBlockStart => &[CSSPropertyID::kScrollMarginBlock],
        CSSPropertyID::kScrollMarginBlockEnd => &[CSSPropertyID::kScrollMarginBlock],
        CSSPropertyID::kScrollMarginInlineStart => &[CSSPropertyID::kScrollMarginInline],
        CSSPropertyID::kScrollMarginInlineEnd => &[CSSPropertyID::kScrollMarginInline],
        CSSPropertyID::kScrollPaddingTop => &[CSSPropertyID::kScrollPadding],
        CSSPropertyID::kScrollPaddingRight => &[CSSPropertyID::kScrollPadding],
        CSSPropertyID::kScrollPaddingBottom => &[CSSPropertyID::kScrollPadding],
        CSSPropertyID::kScrollPaddingLeft => &[CSSPropertyID::kScrollPadding],
        CSSPropertyID::kScrollPaddingBlockStart => &[CSSPropertyID::kScrollPaddingBlock],
        CSSPropertyID::kScrollPaddingBlockEnd => &[CSSPropertyID::kScrollPaddingBlock],
        CSSPropertyID::kScrollPaddingInlineStart => &[CSSPropertyID::kScrollPaddingInline],
        CSSPropertyID::kScrollPaddingInlineEnd => &[CSSPropertyID::kScrollPaddingInline],
        CSSPropertyID::kScrollTimelineName => &[CSSPropertyID::kScrollTimeline],
        CSSPropertyID::kScrollTimelineAxis => &[CSSPropertyID::kScrollTimeline],
        CSSPropertyID::kTextBoxTrim => &[CSSPropertyID::kTextBox],
        CSSPropertyID::kTextBoxEdge => &[CSSPropertyID::kTextBox],
        CSSPropertyID::kTextDecorationLine => &[CSSPropertyID::kTextDecoration],
        CSSPropertyID::kTextDecorationThickness => &[CSSPropertyID::kTextDecoration],
        CSSPropertyID::kTextDecorationStyle => &[CSSPropertyID::kTextDecoration],
        CSSPropertyID::kTextDecorationColor => &[CSSPropertyID::kTextDecoration],
        CSSPropertyID::kTextEmphasisStyle => &[CSSPropertyID::kTextEmphasis],
        CSSPropertyID::kTextEmphasisColor => &[CSSPropertyID::kTextEmphasis],
        CSSPropertyID::kTextAutospace => &[CSSPropertyID::kTextSpacing],
        CSSPropertyID::kTextSpacingTrim => &[CSSPropertyID::kTextSpacing],
        CSSPropertyID::kTextWrapMode => &[CSSPropertyID::kTextWrap, CSSPropertyID::kWhiteSpace],
        CSSPropertyID::kTextWrapStyle => &[CSSPropertyID::kTextWrap],
        CSSPropertyID::kTimelineTriggerName => &[CSSPropertyID::kTimelineTrigger],
        CSSPropertyID::kTimelineTriggerSource => &[CSSPropertyID::kTimelineTrigger],
        CSSPropertyID::kTimelineTriggerActivationRangeStart => &[
            CSSPropertyID::kTimelineTrigger,
            CSSPropertyID::kTimelineTriggerActivationRange,
        ],
        CSSPropertyID::kTimelineTriggerActivationRangeEnd => &[
            CSSPropertyID::kTimelineTrigger,
            CSSPropertyID::kTimelineTriggerActivationRange,
        ],
        CSSPropertyID::kTimelineTriggerActiveRangeStart => &[
            CSSPropertyID::kTimelineTrigger,
            CSSPropertyID::kTimelineTriggerActiveRange,
        ],
        CSSPropertyID::kTimelineTriggerActiveRangeEnd => &[
            CSSPropertyID::kTimelineTrigger,
            CSSPropertyID::kTimelineTriggerActiveRange,
        ],
        CSSPropertyID::kTransitionProperty => &[CSSPropertyID::kTransition],
        CSSPropertyID::kTransitionDuration => &[CSSPropertyID::kTransition],
        CSSPropertyID::kTransitionTimingFunction => &[CSSPropertyID::kTransition],
        CSSPropertyID::kTransitionDelay => &[CSSPropertyID::kTransition],
        CSSPropertyID::kTransitionBehavior => &[CSSPropertyID::kTransition],
        CSSPropertyID::kViewTimelineName => &[CSSPropertyID::kViewTimeline],
        CSSPropertyID::kViewTimelineAxis => &[CSSPropertyID::kViewTimeline],
        CSSPropertyID::kViewTimelineInset => &[CSSPropertyID::kViewTimeline],
        CSSPropertyID::kWebkitMaskBoxImageSource => &[CSSPropertyID::kWebkitMaskBoxImage],
        CSSPropertyID::kWebkitMaskBoxImageSlice => &[CSSPropertyID::kWebkitMaskBoxImage],
        CSSPropertyID::kWebkitMaskBoxImageWidth => &[CSSPropertyID::kWebkitMaskBoxImage],
        CSSPropertyID::kWebkitMaskBoxImageOutset => &[CSSPropertyID::kWebkitMaskBoxImage],
        CSSPropertyID::kWebkitMaskBoxImageRepeat => &[CSSPropertyID::kWebkitMaskBoxImage],
        CSSPropertyID::kWebkitTextStrokeWidth => &[CSSPropertyID::kWebkitTextStroke],
        CSSPropertyID::kWebkitTextStrokeColor => &[CSSPropertyID::kWebkitTextStroke],
        CSSPropertyID::kWhiteSpaceCollapse => &[CSSPropertyID::kWhiteSpace],
        _ => &[],
    })
}

// cpp: out/Min/gen/third_party/blink/renderer/platform/color_data.cc:161-311.
// The parser already resolved the keyword. Index the two named-color ranges
// directly, leaving system colors and other intervening keywords empty.
// Transparent is a valid zero RGBA value.
const FIRST_COLOR: usize = CSSValueID::kAqua as usize;
const COLOR_COUNT: usize = CSSValueID::kYellowgreen as usize + 1 - FIRST_COLOR;
static NAMED_COLORS: [Option<u32>; COLOR_COUNT] = {
    use CSSValueID::*;
    let mut colors = [None; COLOR_COUNT];
    colors[kRed as usize - FIRST_COLOR] = Some(0xffff0000);
    colors[kDarkred as usize - FIRST_COLOR] = Some(0xff8b0000);
    colors[kTan as usize - FIRST_COLOR] = Some(0xffd2b48c);
    colors[kLinen as usize - FIRST_COLOR] = Some(0xfffaf0e6);
    colors[kSienna as usize - FIRST_COLOR] = Some(0xffa0522d);
    colors[kIndianred as usize - FIRST_COLOR] = Some(0xffcd5c5c);
    colors[kTeal as usize - FIRST_COLOR] = Some(0xff008080);
    colors[kGrey as usize - FIRST_COLOR] = Some(0xff808080);
    colors[kGreen as usize - FIRST_COLOR] = Some(0xff008000);
    colors[kGray as usize - FIRST_COLOR] = Some(0xff808080);
    colors[kDarkgrey as usize - FIRST_COLOR] = Some(0xffa9a9a9);
    colors[kDarkgreen as usize - FIRST_COLOR] = Some(0xff006400);
    colors[kBeige as usize - FIRST_COLOR] = Some(0xfff5f5dc);
    colors[kOrange as usize - FIRST_COLOR] = Some(0xffffa500);
    colors[kDarkgray as usize - FIRST_COLOR] = Some(0xffa9a9a9);
    colors[kOrangered as usize - FIRST_COLOR] = Some(0xffff4500);
    colors[kKhaki as usize - FIRST_COLOR] = Some(0xfff0e68c);
    colors[kSeagreen as usize - FIRST_COLOR] = Some(0xff2e8b57);
    colors[kGold as usize - FIRST_COLOR] = Some(0xffffd700);
    colors[kDarkorange as usize - FIRST_COLOR] = Some(0xffff8c00);
    colors[kDarkkhaki as usize - FIRST_COLOR] = Some(0xffbdb76b);
    colors[kIndigo as usize - FIRST_COLOR] = Some(0xff4b0082);
    colors[kGoldenrod as usize - FIRST_COLOR] = Some(0xffdaa520);
    colors[kMaroon as usize - FIRST_COLOR] = Some(0xff800000);
    colors[kGainsboro as usize - FIRST_COLOR] = Some(0xffdcdcdc);
    colors[kLime as usize - FIRST_COLOR] = Some(0xff00ff00);
    colors[kGreenyellow as usize - FIRST_COLOR] = Some(0xffadff2f);
    colors[kDarkgoldenrod as usize - FIRST_COLOR] = Some(0xffb8860b);
    colors[kSlategrey as usize - FIRST_COLOR] = Some(0xff708090);
    colors[kSlategray as usize - FIRST_COLOR] = Some(0xff708090);
    colors[kSalmon as usize - FIRST_COLOR] = Some(0xfffa8072);
    colors[kDarkseagreen as usize - FIRST_COLOR] = Some(0xff8fbc8f);
    colors[kSeashell as usize - FIRST_COLOR] = Some(0xfffff5ee);
    colors[kDarksalmon as usize - FIRST_COLOR] = Some(0xffe9967a);
    colors[kTomato as usize - FIRST_COLOR] = Some(0xffff6347);
    colors[kThistle as usize - FIRST_COLOR] = Some(0xffd8bfd8);
    colors[kDarkslategrey as usize - FIRST_COLOR] = Some(0xff2f4f4f);
    colors[kCyan as usize - FIRST_COLOR] = Some(0xff00ffff);
    colors[kForestgreen as usize - FIRST_COLOR] = Some(0xff228b22);
    colors[kDimgrey as usize - FIRST_COLOR] = Some(0xff696969);
    colors[kDarkslategray as usize - FIRST_COLOR] = Some(0xff2f4f4f);
    colors[kMistyrose as usize - FIRST_COLOR] = Some(0xffffe4e1);
    colors[kDimgray as usize - FIRST_COLOR] = Some(0xff696969);
    colors[kDarkcyan as usize - FIRST_COLOR] = Some(0xff008b8b);
    colors[kBlack as usize - FIRST_COLOR] = Some(0xff000000);
    colors[kMagenta as usize - FIRST_COLOR] = Some(0xffff00ff);
    colors[kLimegreen as usize - FIRST_COLOR] = Some(0xff32cd32);
    colors[kCoral as usize - FIRST_COLOR] = Some(0xffff7f50);
    colors[kDarkmagenta as usize - FIRST_COLOR] = Some(0xff8b008b);
    colors[kAzure as usize - FIRST_COLOR] = Some(0xfff0ffff);
    colors[kBlue as usize - FIRST_COLOR] = Some(0xff0000ff);
    colors[kOldlace as usize - FIRST_COLOR] = Some(0xfffdf5e6);
    colors[kCornsilk as usize - FIRST_COLOR] = Some(0xfffff8dc);
    colors[kDarkblue as usize - FIRST_COLOR] = Some(0xff00008b);
    colors[kSkyblue as usize - FIRST_COLOR] = Some(0xff87ceeb);
    colors[kFirebrick as usize - FIRST_COLOR] = Some(0xffb22222);
    colors[kOrchid as usize - FIRST_COLOR] = Some(0xffda70d6);
    colors[kLightgrey as usize - FIRST_COLOR] = Some(0xffd3d3d3);
    colors[kLightgreen as usize - FIRST_COLOR] = Some(0xff90ee90);
    colors[kLightyellow as usize - FIRST_COLOR] = Some(0xffffffe0);
    colors[kLightgray as usize - FIRST_COLOR] = Some(0xffd3d3d3);
    colors[kDarkorchid as usize - FIRST_COLOR] = Some(0xff9932cc);
    colors[kRoyalblue as usize - FIRST_COLOR] = Some(0xff4169e1);
    colors[kAqua as usize - FIRST_COLOR] = Some(0xff00ffff);
    colors[kSteelblue as usize - FIRST_COLOR] = Some(0xff4682b4);
    colors[kBisque as usize - FIRST_COLOR] = Some(0xffffe4c4);
    colors[kCrimson as usize - FIRST_COLOR] = Some(0xffdc143c);
    colors[kSlateblue as usize - FIRST_COLOR] = Some(0xff6a5acd);
    colors[kDodgerblue as usize - FIRST_COLOR] = Some(0xff1e90ff);
    colors[kBlanchedalmond as usize - FIRST_COLOR] = Some(0xffffebcd);
    colors[kLightseagreen as usize - FIRST_COLOR] = Some(0xff20b2aa);
    colors[kLightslategrey as usize - FIRST_COLOR] = Some(0xff778899);
    colors[kLightslategray as usize - FIRST_COLOR] = Some(0xff778899);
    colors[kBrown as usize - FIRST_COLOR] = Some(0xffa52a2a);
    colors[kLightsalmon as usize - FIRST_COLOR] = Some(0xffffa07a);
    colors[kSnow as usize - FIRST_COLOR] = Some(0xfffffafa);
    colors[kLightcyan as usize - FIRST_COLOR] = Some(0xffe0ffff);
    colors[kRosybrown as usize - FIRST_COLOR] = Some(0xffbc8f8f);
    colors[kSandybrown as usize - FIRST_COLOR] = Some(0xfff4a460);
    colors[kDarkslateblue as usize - FIRST_COLOR] = Some(0xff483d8b);
    colors[kYellow as usize - FIRST_COLOR] = Some(0xffffff00);
    colors[kLightcoral as usize - FIRST_COLOR] = Some(0xfff08080);
    colors[kMintcream as usize - FIRST_COLOR] = Some(0xfff5fffa);
    colors[kAquamarine as usize - FIRST_COLOR] = Some(0xff7fffd4);
    colors[kSaddlebrown as usize - FIRST_COLOR] = Some(0xff8b4513);
    colors[kHoneydew as usize - FIRST_COLOR] = Some(0xfff0fff0);
    colors[kPink as usize - FIRST_COLOR] = Some(0xffffc0cb);
    colors[kLightblue as usize - FIRST_COLOR] = Some(0xffadd8e6);
    colors[kCadetblue as usize - FIRST_COLOR] = Some(0xff5f9ea0);
    colors[kWheat as usize - FIRST_COLOR] = Some(0xfff5deb3);
    colors[kLawngreen as usize - FIRST_COLOR] = Some(0xff7cfc00);
    colors[kWhite as usize - FIRST_COLOR] = Some(0xffffffff);
    colors[kAliceblue as usize - FIRST_COLOR] = Some(0xfff0f8ff);
    colors[kChocolate as usize - FIRST_COLOR] = Some(0xffd2691e);
    colors[kYellowgreen as usize - FIRST_COLOR] = Some(0xff9acd32);
    colors[kMoccasin as usize - FIRST_COLOR] = Some(0xffffe4b5);
    colors[kNavy as usize - FIRST_COLOR] = Some(0xff000080);
    colors[kChartreuse as usize - FIRST_COLOR] = Some(0xff7fff00);
    colors[kIvory as usize - FIRST_COLOR] = Some(0xfffffff0);
    colors[kPalegreen as usize - FIRST_COLOR] = Some(0xff98fb98);
    colors[kLavender as usize - FIRST_COLOR] = Some(0xffe6e6fa);
    colors[kHotpink as usize - FIRST_COLOR] = Some(0xffff69b4);
    colors[kOlive as usize - FIRST_COLOR] = Some(0xff808000);
    colors[kFuchsia as usize - FIRST_COLOR] = Some(0xffff00ff);
    colors[kMediumseagreen as usize - FIRST_COLOR] = Some(0xff3cb371);
    colors[kSilver as usize - FIRST_COLOR] = Some(0xffc0c0c0);
    colors[kOlivedrab as usize - FIRST_COLOR] = Some(0xff6b8e23);
    colors[kDarkturquoise as usize - FIRST_COLOR] = Some(0xff00ced1);
    colors[kTurquoise as usize - FIRST_COLOR] = Some(0xff40e0d0);
    colors[kViolet as usize - FIRST_COLOR] = Some(0xffee82ee);
    colors[kDarkviolet as usize - FIRST_COLOR] = Some(0xff9400d3);
    colors[kPalegoldenrod as usize - FIRST_COLOR] = Some(0xffeee8aa);
    colors[kWhitesmoke as usize - FIRST_COLOR] = Some(0xfff5f5f5);
    colors[kSpringgreen as usize - FIRST_COLOR] = Some(0xff00ff7f);
    colors[kBurlywood as usize - FIRST_COLOR] = Some(0xffdeb887);
    colors[kPeru as usize - FIRST_COLOR] = Some(0xffcd853f);
    colors[kFloralwhite as usize - FIRST_COLOR] = Some(0xfffffaf0);
    colors[kLightpink as usize - FIRST_COLOR] = Some(0xffffb6c1);
    colors[kDarkolivegreen as usize - FIRST_COLOR] = Some(0xff556b2f);
    colors[kGhostwhite as usize - FIRST_COLOR] = Some(0xfff8f8ff);
    colors[kMediumblue as usize - FIRST_COLOR] = Some(0xff0000cd);
    colors[kMediumorchid as usize - FIRST_COLOR] = Some(0xffba55d3);
    colors[kLightsteelblue as usize - FIRST_COLOR] = Some(0xffb0c4de);
    colors[kTransparent as usize - FIRST_COLOR] = Some(0x00000000);
    colors[kDeepskyblue as usize - FIRST_COLOR] = Some(0xff00bfff);
    colors[kLightskyblue as usize - FIRST_COLOR] = Some(0xff87cefa);
    colors[kLightgoldenrodyellow as usize - FIRST_COLOR] = Some(0xfffafad2);
    colors[kPlum as usize - FIRST_COLOR] = Some(0xffdda0dd);
    colors[kMediumaquamarine as usize - FIRST_COLOR] = Some(0xff66cdaa);
    colors[kMediumslateblue as usize - FIRST_COLOR] = Some(0xff7b68ee);
    colors[kBlueviolet as usize - FIRST_COLOR] = Some(0xff8a2be2);
    colors[kMidnightblue as usize - FIRST_COLOR] = Some(0xff191970);
    colors[kDeeppink as usize - FIRST_COLOR] = Some(0xffff1493);
    colors[kLemonchiffon as usize - FIRST_COLOR] = Some(0xfffffacd);
    colors[kAntiquewhite as usize - FIRST_COLOR] = Some(0xfffaebd7);
    colors[kPaleturquoise as usize - FIRST_COLOR] = Some(0xffafeeee);
    colors[kPowderblue as usize - FIRST_COLOR] = Some(0xffb0e0e6);
    colors[kNavajowhite as usize - FIRST_COLOR] = Some(0xffffdead);
    colors[kMediumspringgreen as usize - FIRST_COLOR] = Some(0xff00fa9a);
    colors[kCornflowerblue as usize - FIRST_COLOR] = Some(0xff6495ed);
    colors[kPalevioletred as usize - FIRST_COLOR] = Some(0xffdb7093);
    colors[kMediumvioletred as usize - FIRST_COLOR] = Some(0xffc71585);
    colors[kPurple as usize - FIRST_COLOR] = Some(0xff800080);
    colors[kRebeccapurple as usize - FIRST_COLOR] = Some(0xff663399);
    colors[kLavenderblush as usize - FIRST_COLOR] = Some(0xfffff0f5);
    colors[kMediumturquoise as usize - FIRST_COLOR] = Some(0xff48d1cc);
    colors[kPeachpuff as usize - FIRST_COLOR] = Some(0xffffdab9);
    colors[kMediumpurple as usize - FIRST_COLOR] = Some(0xff9370db);
    colors[kPapayawhip as usize - FIRST_COLOR] = Some(0xffffefd5);
    colors
};

fn ColorAt(id: usize) -> Option<foundation::Color> {
    let index = id.checked_sub(FIRST_COLOR)?;
    NAMED_COLORS.get(index)?.map(foundation::Color::FromRGBA32)
}

pub fn NamedColorForID(id: CSSValueID) -> Option<foundation::Color> {
    ColorAt(id as usize)
}

pub fn NamedColor(name: &str) -> Option<foundation::Color> {
    // Two legacy spellings occur in color_data.cc without CSSValueIDs.
    match name {
        "violetred" => Some(foundation::Color::FromRGBA32(0xffd02090)),
        "lightslateblue" => Some(foundation::Color::FromRGBA32(0xff8470ff)),
        _ => ColorAt(crate::css_value_keywords::FindValue(name.as_bytes())?.id as usize),
    }
}

pub fn ExcludedFromAll(id: CSSPropertyID) -> bool {
    matches!(
        id,
        CSSPropertyID::kDirection
            | CSSPropertyID::kAll
            | CSSPropertyID::kUnicodeBidi
            | CSSPropertyID::kWebkitBorderImage
            | CSSPropertyID::kWebkitPerspectiveOriginX
            | CSSPropertyID::kWebkitPerspectiveOriginY
            | CSSPropertyID::kWebkitTransformOriginX
            | CSSPropertyID::kWebkitTransformOriginY
            | CSSPropertyID::kWebkitTransformOriginZ
            | CSSPropertyID::kWebkitUserModify
    )
}
