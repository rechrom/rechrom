// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Direct CSSIdentifierValue::Create(style.Getter()) source virtuals.
//! Generated from fixed Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! longhands_custom.cc and the same css_properties.json5 keyword mappings.
//! Enum matches are typed and exhaustive; no enum ordinals or CSS text are read.
use style_parser::css_value::ValueRef;
use crate::css_values as values;
use style_values::{CSSPropertyID as P, CSSValueID as V};
use layout_style::style::computed_style::ComputedStyle;
pub fn KeywordValue(property: P, style: &ComputedStyle) -> Option<ValueRef> {
    let id = style_model::match_css_property!(property, {
        // longhands_custom.cc:212-218.
        P::kAlignmentBaseline => match style.AlignmentBaseline() {
            style_values::EAlignmentBaseline::kBaseline => V::kBaseline,
            style_values::EAlignmentBaseline::kMiddle => V::kMiddle,
            style_values::EAlignmentBaseline::kAuto => V::kAuto,
            style_values::EAlignmentBaseline::kAlphabetic => V::kAlphabetic,
            style_values::EAlignmentBaseline::kBeforeEdge => V::kBeforeEdge,
            style_values::EAlignmentBaseline::kAfterEdge => V::kAfterEdge,
            style_values::EAlignmentBaseline::kCentral => V::kCentral,
            style_values::EAlignmentBaseline::kTextBeforeEdge => V::kTextBeforeEdge,
            style_values::EAlignmentBaseline::kTextAfterEdge => V::kTextAfterEdge,
            style_values::EAlignmentBaseline::kIdeographic => V::kIdeographic,
            style_values::EAlignmentBaseline::kHanging => V::kHanging,
            style_values::EAlignmentBaseline::kMathematical => V::kMathematical,
        },
        // longhands_custom.cc:1234-1240.
        P::kBaselineSource => match style.BaselineSource() {
            style_values::EBaselineSource::kAuto => V::kAuto,
            style_values::EBaselineSource::kFirst => V::kFirst,
            style_values::EBaselineSource::kLast => V::kLast,
        },
        // longhands_custom.cc:1396-1402.
        P::kBorderBottomStyle => match style.BorderBottomStyle() {
            style_values::EBorderStyle::kNone => V::kNone,
            style_values::EBorderStyle::kHidden => V::kHidden,
            style_values::EBorderStyle::kInset => V::kInset,
            style_values::EBorderStyle::kGroove => V::kGroove,
            style_values::EBorderStyle::kOutset => V::kOutset,
            style_values::EBorderStyle::kRidge => V::kRidge,
            style_values::EBorderStyle::kDotted => V::kDotted,
            style_values::EBorderStyle::kDashed => V::kDashed,
            style_values::EBorderStyle::kSolid => V::kSolid,
            style_values::EBorderStyle::kDouble => V::kDouble,
        },
        // longhands_custom.cc:1630-1636.
        P::kBorderLeftStyle => match style.BorderLeftStyle() {
            style_values::EBorderStyle::kNone => V::kNone,
            style_values::EBorderStyle::kHidden => V::kHidden,
            style_values::EBorderStyle::kInset => V::kInset,
            style_values::EBorderStyle::kGroove => V::kGroove,
            style_values::EBorderStyle::kOutset => V::kOutset,
            style_values::EBorderStyle::kRidge => V::kRidge,
            style_values::EBorderStyle::kDotted => V::kDotted,
            style_values::EBorderStyle::kDashed => V::kDashed,
            style_values::EBorderStyle::kSolid => V::kSolid,
            style_values::EBorderStyle::kDouble => V::kDouble,
        },
        // longhands_custom.cc:1717-1723.
        P::kBorderRightStyle => match style.BorderRightStyle() {
            style_values::EBorderStyle::kNone => V::kNone,
            style_values::EBorderStyle::kHidden => V::kHidden,
            style_values::EBorderStyle::kInset => V::kInset,
            style_values::EBorderStyle::kGroove => V::kGroove,
            style_values::EBorderStyle::kOutset => V::kOutset,
            style_values::EBorderStyle::kRidge => V::kRidge,
            style_values::EBorderStyle::kDotted => V::kDotted,
            style_values::EBorderStyle::kDashed => V::kDashed,
            style_values::EBorderStyle::kSolid => V::kSolid,
            style_values::EBorderStyle::kDouble => V::kDouble,
        },
        // longhands_custom.cc:1822-1828.
        P::kBorderTopStyle => match style.BorderTopStyle() {
            style_values::EBorderStyle::kNone => V::kNone,
            style_values::EBorderStyle::kHidden => V::kHidden,
            style_values::EBorderStyle::kInset => V::kInset,
            style_values::EBorderStyle::kGroove => V::kGroove,
            style_values::EBorderStyle::kOutset => V::kOutset,
            style_values::EBorderStyle::kRidge => V::kRidge,
            style_values::EBorderStyle::kDotted => V::kDotted,
            style_values::EBorderStyle::kDashed => V::kDashed,
            style_values::EBorderStyle::kSolid => V::kSolid,
            style_values::EBorderStyle::kDouble => V::kDouble,
        },
        // longhands_custom.cc:2042-2048.
        P::kBreakAfter => match style.BreakAfter() {
            style_values::EBreakBetween::kLeft => V::kLeft,
            style_values::EBreakBetween::kRight => V::kRight,
            style_values::EBreakBetween::kAuto => V::kAuto,
            style_values::EBreakBetween::kAvoid => V::kAvoid,
            style_values::EBreakBetween::kColumn => V::kColumn,
            style_values::EBreakBetween::kAvoidPage => V::kAvoidPage,
            style_values::EBreakBetween::kPage => V::kPage,
            style_values::EBreakBetween::kRecto => V::kRecto,
            style_values::EBreakBetween::kVerso => V::kVerso,
            style_values::EBreakBetween::kAvoidColumn => V::kAvoidColumn,
        },
        // longhands_custom.cc:2050-2056.
        P::kBreakBefore => match style.BreakBefore() {
            style_values::EBreakBetween::kLeft => V::kLeft,
            style_values::EBreakBetween::kRight => V::kRight,
            style_values::EBreakBetween::kAuto => V::kAuto,
            style_values::EBreakBetween::kAvoid => V::kAvoid,
            style_values::EBreakBetween::kColumn => V::kColumn,
            style_values::EBreakBetween::kAvoidPage => V::kAvoidPage,
            style_values::EBreakBetween::kPage => V::kPage,
            style_values::EBreakBetween::kRecto => V::kRecto,
            style_values::EBreakBetween::kVerso => V::kVerso,
            style_values::EBreakBetween::kAvoidColumn => V::kAvoidColumn,
        },
        // longhands_custom.cc:2058-2064.
        P::kBreakInside => match style.BreakInside() {
            style_values::EBreakInside::kAuto => V::kAuto,
            style_values::EBreakInside::kAvoid => V::kAvoid,
            style_values::EBreakInside::kAvoidPage => V::kAvoidPage,
            style_values::EBreakInside::kAvoidColumn => V::kAvoidColumn,
        },
        // longhands_custom.cc:2066-2072.
        P::kBufferedRendering => match style.BufferedRendering() {
            style_values::EBufferedRendering::kAuto => V::kAuto,
            style_values::EBufferedRendering::kStatic => V::kStatic,
            style_values::EBufferedRendering::kDynamic => V::kDynamic,
        },
        // longhands_custom.cc:2074-2080.
        P::kCaptionSide => match style.CaptionSide() {
            style_values::ECaptionSide::kTop => V::kTop,
            style_values::ECaptionSide::kBottom => V::kBottom,
        },
        // longhands_custom.cc:2082-2088.
        P::kCaretAnimation => match style.CaretAnimation() {
            style_values::ECaretAnimation::kAuto => V::kAuto,
            style_values::ECaretAnimation::kManual => V::kManual,
        },
        // longhands_custom.cc:2125-2131.
        P::kCaretShape => match style.CaretShape() {
            style_values::ECaretShape::kBlock => V::kBlock,
            style_values::ECaretShape::kAuto => V::kAuto,
            style_values::ECaretShape::kBar => V::kBar,
            style_values::ECaretShape::kUnderscore => V::kUnderscore,
        },
        // longhands_custom.cc:2191-2197.
        P::kClear => match style.Clear() {
            style_values::EClear::kNone => V::kNone,
            style_values::EClear::kLeft => V::kLeft,
            style_values::EClear::kRight => V::kRight,
            style_values::EClear::kInlineStart => V::kInlineStart,
            style_values::EClear::kInlineEnd => V::kInlineEnd,
            style_values::EClear::kBoth => V::kBoth,
        },
        // longhands_custom.cc:2343-2349.
        P::kClipRule => match style.ClipRule() {
            foundation::WindRule::RULE_NONZERO => V::kNonzero,
            foundation::WindRule::RULE_EVENODD => V::kEvenodd,
        },
        // longhands_custom.cc:2432-2438.
        P::kColorInterpolation => match style.ColorInterpolation() {
            style_values::EColorInterpolation::kAuto => V::kAuto,
            style_values::EColorInterpolation::kSRGB => V::kSRGB,
            style_values::EColorInterpolation::kLinearrgb => V::kLinearrgb,
        },
        // longhands_custom.cc:2440-2446.
        P::kColorInterpolationFilters => match style.ColorInterpolationFilters() {
            style_values::EColorInterpolation::kAuto => V::kAuto,
            style_values::EColorInterpolation::kSRGB => V::kSRGB,
            style_values::EColorInterpolation::kLinearrgb => V::kLinearrgb,
        },
        // longhands_custom.cc:2448-2454.
        P::kColorRendering => match style.ColorRendering() {
            style_values::EColorRendering::kAuto => V::kAuto,
            style_values::EColorRendering::kOptimizespeed => V::kOptimizespeed,
            style_values::EColorRendering::kOptimizequality => V::kOptimizequality,
        },
        // longhands_custom.cc:2589-2595.
        P::kColumnFill => match style.GetColumnFill() {
            style_values::EColumnFill::kAuto => V::kAuto,
            style_values::EColumnFill::kBalance => V::kBalance,
        },
        // longhands_custom.cc:2597-2603.
        P::kColumnWrap => match style.ColumnWrap() {
            style_values::EColumnWrap::kAuto => V::kAuto,
            style_values::EColumnWrap::kNowrap => V::kNowrap,
            style_values::EColumnWrap::kWrap => V::kWrap,
        },
        // longhands_custom.cc:3602-3608.
        P::kDirection => match style.Direction() {
            foundation::TextDirection::kLtr => V::kLtr,
            foundation::TextDirection::kRtl => V::kRtl,
        },
        // longhands_custom.cc:3984-3990.
        P::kDominantBaseline => match style.DominantBaseline() {
            style_values::EDominantBaseline::kMiddle => V::kMiddle,
            style_values::EDominantBaseline::kAuto => V::kAuto,
            style_values::EDominantBaseline::kAlphabetic => V::kAlphabetic,
            style_values::EDominantBaseline::kCentral => V::kCentral,
            style_values::EDominantBaseline::kTextBeforeEdge => V::kTextBeforeEdge,
            style_values::EDominantBaseline::kTextAfterEdge => V::kTextAfterEdge,
            style_values::EDominantBaseline::kIdeographic => V::kIdeographic,
            style_values::EDominantBaseline::kHanging => V::kHanging,
            style_values::EDominantBaseline::kMathematical => V::kMathematical,
            style_values::EDominantBaseline::kUseScript => V::kUseScript,
            style_values::EDominantBaseline::kNoChange => V::kNoChange,
            style_values::EDominantBaseline::kResetSize => V::kResetSize,
        },
        // longhands_custom.cc:4104-4110.
        P::kEmptyCells => match style.EmptyCells() {
            style_values::EEmptyCells::kHide => V::kHide,
            style_values::EEmptyCells::kShow => V::kShow,
        },
        // longhands_custom.cc:4154-4160.
        P::kFillRule => match style.FillRule() {
            foundation::WindRule::RULE_NONZERO => V::kNonzero,
            foundation::WindRule::RULE_EVENODD => V::kEvenodd,
        },
        // longhands_custom.cc:4210-4216.
        P::kFlexDirection => match style.FlexDirection() {
            style_values::EFlexDirection::kRow => V::kRow,
            style_values::EFlexDirection::kRowReverse => V::kRowReverse,
            style_values::EFlexDirection::kColumn => V::kColumn,
            style_values::EFlexDirection::kColumnReverse => V::kColumnReverse,
        },
        // longhands_custom.cc:4830-4836.
        P::kForcedColorAdjust => match style.ForcedColorAdjust() {
            style_values::EForcedColorAdjust::kNone => V::kNone,
            style_values::EForcedColorAdjust::kAuto => V::kAuto,
            style_values::EForcedColorAdjust::kPreserveParentColor => V::kPreserveParentColor,
        },
        // longhands_custom.cc:4838-4844.
        P::kFieldSizing => match style.FieldSizing() {
            style_values::EFieldSizing::kFixed => V::kFixed,
            style_values::EFieldSizing::kContent => V::kContent,
        },
        // longhands_custom.cc:4846-4852.
        P::kFrameSizing => match style.FrameSizing() {
            style_values::EFrameSizing::kAuto => V::kAuto,
            style_values::EFrameSizing::kContentWidth => V::kContentWidth,
            style_values::EFrameSizing::kContentHeight => V::kContentHeight,
            style_values::EFrameSizing::kContentBlockSize => V::kContentBlockSize,
            style_values::EFrameSizing::kContentInlineSize => V::kContentInlineSize,
        },
        // longhands_custom.cc:5083-5089.
        P::kGridLanesPack => match style.GridLanesPack() {
            style_values::EGridLanesPack::kNormal => V::kNormal,
            style_values::EGridLanesPack::kDense => V::kDense,
        },
        // longhands_custom.cc:5322-5328.
        P::kHyphens => match style.GetHyphens() {
            style_values::Hyphens::kNone => V::kNone,
            style_values::Hyphens::kAuto => V::kAuto,
            style_values::Hyphens::kManual => V::kManual,
        },
        // longhands_custom.cc:5349-5355.
        P::kImageAnimation => match style.ImageAnimation() {
            foundation::ImageAnimationEnum::kNormal => V::kNormal,
            foundation::ImageAnimationEnum::kRunning => V::kRunning,
            foundation::ImageAnimationEnum::kPaused => V::kPaused,
            foundation::ImageAnimationEnum::kStopped => V::kStopped,
        },
        // longhands_custom.cc:5357-5363.
        P::kImageRendering => match style.ImageRendering() {
            style_values::EImageRendering::kAuto => V::kAuto,
            style_values::EImageRendering::kPixelated => V::kPixelated,
            style_values::EImageRendering::kCrispEdges => V::kCrispEdges,
            style_values::EImageRendering::kWebkitOptimizeContrast => V::kWebkitOptimizeContrast,
        },
        // longhands_custom.cc:5624-5630.
        P::kColumnRuleBreak => match style.ColumnRuleBreak() {
            style_values::RuleBreak::kNone => V::kNone,
            style_values::RuleBreak::kNormal => V::kNormal,
            style_values::RuleBreak::kIntersection => V::kIntersection,
        },
        // longhands_custom.cc:5632-5638.
        P::kRowRuleBreak => match style.RowRuleBreak() {
            style_values::RuleBreak::kNone => V::kNone,
            style_values::RuleBreak::kNormal => V::kNormal,
            style_values::RuleBreak::kIntersection => V::kIntersection,
        },
        // longhands_custom.cc:5824-5830.
        P::kColumnRuleVisibilityItems => match style.ColumnRuleVisibilityItems() {
            style_values::RuleVisibilityItems::kAll => V::kAll,
            style_values::RuleVisibilityItems::kNormal => V::kNormal,
            style_values::RuleVisibilityItems::kAround => V::kAround,
            style_values::RuleVisibilityItems::kBetween => V::kBetween,
        },
        // longhands_custom.cc:5832-5838.
        P::kRowRuleVisibilityItems => match style.RowRuleVisibilityItems() {
            style_values::RuleVisibilityItems::kAll => V::kAll,
            style_values::RuleVisibilityItems::kNormal => V::kNormal,
            style_values::RuleVisibilityItems::kAround => V::kAround,
            style_values::RuleVisibilityItems::kBetween => V::kBetween,
        },
        // longhands_custom.cc:6140-6146.
        P::kInteractivity => match style.Interactivity() {
            style_values::EInteractivity::kAuto => V::kAuto,
            style_values::EInteractivity::kInert => V::kInert,
        },
        // longhands_custom.cc:6148-6154.
        P::kInterpolateSize => match style.InterpolateSize() {
            style_values::EInterpolateSize::kNumericOnly => V::kNumericOnly,
            style_values::EInterpolateSize::kAllowKeywords => V::kAllowKeywords,
        },
        // longhands_custom.cc:6156-6162.
        P::kIsolation => match style.Isolation() {
            style_values::EIsolation::kAuto => V::kAuto,
            style_values::EIsolation::kIsolate => V::kIsolate,
        },
        // longhands_custom.cc:6325-6331.
        P::kLineBreak => match style.GetLineBreak() {
            style_values::LineBreak::kNormal => V::kNormal,
            style_values::LineBreak::kAuto => V::kAuto,
            style_values::LineBreak::kLoose => V::kLoose,
            style_values::LineBreak::kStrict => V::kStrict,
            style_values::LineBreak::kAfterWhiteSpace => V::kAfterWhiteSpace,
            style_values::LineBreak::kAnywhere => V::kAnywhere,
        },
        // longhands_custom.cc:6333-6339.
        P::kContinue => match style.Continue() {
            style_values::EContinue::kNormal => V::kNormal,
            style_values::EContinue::kCollapse => V::kCollapse,
            style_values::EContinue::kWebkitLegacy => V::kWebkitLegacy,
        },
        // longhands_custom.cc:6396-6402.
        P::kBlockEllipsis => match style.BlockEllipsis() {
            style_values::EBlockEllipsis::kEllipsis => V::kEllipsis,
            style_values::EBlockEllipsis::kNoEllipsis => V::kNoEllipsis,
        },
        // longhands_custom.cc:6602-6608.
        P::kListStylePosition => match style.ListStylePosition() {
            style_values::EListStylePosition::kOutside => V::kOutside,
            style_values::EListStylePosition::kInside => V::kInside,
        },
        // longhands_custom.cc:7028-7034.
        P::kMaskType => match style.MaskType() {
            style_values::EMaskType::kAlpha => V::kAlpha,
            style_values::EMaskType::kLuminance => V::kLuminance,
        },
        // longhands_custom.cc:7045-7051.
        P::kMathShift => match style.MathShift() {
            style_values::EMathShift::kNormal => V::kNormal,
            style_values::EMathShift::kCompact => V::kCompact,
        },
        // longhands_custom.cc:7053-7059.
        P::kMathStyle => match style.MathStyle() {
            style_values::EMathStyle::kNormal => V::kNormal,
            style_values::EMathStyle::kCompact => V::kCompact,
        },
        // longhands_custom.cc:7095-7101.
        P::kMaxContentSizing => match style.MaxContentSizing() {
            style_values::EMaxContentSizing::kAuto => V::kAuto,
            style_values::EMaxContentSizing::kShrinkToFit => V::kShrinkToFit,
        },
        // longhands_custom.cc:7236-7242.
        P::kMixBlendMode => match style.GetBlendMode() {
            foundation::BlendMode::kNormal => V::kNormal,
            foundation::BlendMode::kMultiply => V::kMultiply,
            foundation::BlendMode::kScreen => V::kScreen,
            foundation::BlendMode::kOverlay => V::kOverlay,
            foundation::BlendMode::kDarken => V::kDarken,
            foundation::BlendMode::kLighten => V::kLighten,
            foundation::BlendMode::kColorDodge => V::kColorDodge,
            foundation::BlendMode::kColorBurn => V::kColorBurn,
            foundation::BlendMode::kHardLight => V::kHardLight,
            foundation::BlendMode::kSoftLight => V::kSoftLight,
            foundation::BlendMode::kDifference => V::kDifference,
            foundation::BlendMode::kExclusion => V::kExclusion,
            foundation::BlendMode::kHue => V::kHue,
            foundation::BlendMode::kSaturation => V::kSaturation,
            foundation::BlendMode::kColor => V::kColor,
            foundation::BlendMode::kLuminosity => V::kLuminosity,
            foundation::BlendMode::kPlusLighter => V::kPlusLighter,
        },
        // longhands_custom.cc:7244-7250.
        P::kObjectFit => match style.GetObjectFit() {
            style_values::EObjectFit::kNone => V::kNone,
            style_values::EObjectFit::kContain => V::kContain,
            style_values::EObjectFit::kCover => V::kCover,
            style_values::EObjectFit::kFill => V::kFill,
            style_values::EObjectFit::kScaleDown => V::kScaleDown,
        },
        // longhands_custom.cc:7447-7453.
        P::kOriginTrialTestProperty => match style.OriginTrialTestProperty() {
            style_values::EOriginTrialTestProperty::kNone => V::kNone,
            style_values::EOriginTrialTestProperty::kNormal => V::kNormal,
        },
        // longhands_custom.cc:7622-7628.
        P::kOverflowAnchor => match style.OverflowAnchor() {
            style_values::EOverflowAnchor::kNone => V::kNone,
            style_values::EOverflowAnchor::kAuto => V::kAuto,
            style_values::EOverflowAnchor::kVisible => V::kVisible,
        },
        // longhands_custom.cc:7722-7728.
        P::kOverflowWrap => match style.OverflowWrap() {
            style_values::EOverflowWrap::kNormal => V::kNormal,
            style_values::EOverflowWrap::kBreakWord => V::kBreakWord,
            style_values::EOverflowWrap::kAnywhere => V::kAnywhere,
        },
        // longhands_custom.cc:7730-7736.
        P::kOverflowX => match style.OverflowX() {
            style_values::EOverflow::kHidden => V::kHidden,
            style_values::EOverflow::kAuto => V::kAuto,
            style_values::EOverflow::kVisible => V::kVisible,
            style_values::EOverflow::kOverlay => V::kOverlay,
            style_values::EOverflow::kScroll => V::kScroll,
            style_values::EOverflow::kClip => V::kClip,
        },
        // longhands_custom.cc:7769-7775.
        P::kOverflowY => match style.OverflowY() {
            style_values::EOverflow::kHidden => V::kHidden,
            style_values::EOverflow::kAuto => V::kAuto,
            style_values::EOverflow::kVisible => V::kVisible,
            style_values::EOverflow::kOverlay => V::kOverlay,
            style_values::EOverflow::kScroll => V::kScroll,
            style_values::EOverflow::kClip => V::kClip,
        },
        // longhands_custom.cc:7809-7815.
        P::kOverscrollContainerType => match style.OverscrollContainerType() {
            style_values::EOverscrollContainerType::kNone => V::kNone,
            style_values::EOverscrollContainerType::kAuto => V::kAuto,
            style_values::EOverscrollContainerType::kOverlay => V::kOverlay,
            style_values::EOverscrollContainerType::kPush => V::kPush,
        },
        // longhands_custom.cc:7818-7824.
        P::kInternalOverscrollContainer => match style.InternalOverscrollContainer() {
            style_values::EInternalOverscrollContainer::kNone => V::kNone,
            style_values::EInternalOverscrollContainer::kAuto => V::kAuto,
        },
        // longhands_custom.cc:7827-7833.
        P::kInternalOverscrollPosition => match style.InternalOverscrollPosition() {
            style_values::EInternalOverscrollPosition::kNone => V::kNone,
            style_values::EInternalOverscrollPosition::kAuto => V::kAuto,
        },
        // longhands_custom.cc:7836-7842.
        P::kInternalUnbounded => match style.InternalUnbounded() {
            style_values::EInternalUnbounded::kNone => V::kNone,
            style_values::EInternalUnbounded::kActive => V::kActive,
        },
        // longhands_custom.cc:7844-7850.
        P::kOverscrollBehaviorX => match style.OverscrollBehaviorX() {
            style_values::EOverscrollBehavior::kNone => V::kNone,
            style_values::EOverscrollBehavior::kAuto => V::kAuto,
            style_values::EOverscrollBehavior::kContain => V::kContain,
            style_values::EOverscrollBehavior::kChain => V::kChain,
        },
        // longhands_custom.cc:7852-7858.
        P::kOverscrollBehaviorY => match style.OverscrollBehaviorY() {
            style_values::EOverscrollBehavior::kNone => V::kNone,
            style_values::EOverscrollBehavior::kAuto => V::kAuto,
            style_values::EOverscrollBehavior::kContain => V::kContain,
            style_values::EOverscrollBehavior::kChain => V::kChain,
        },
        // longhands_custom.cc:8159-8165.
        P::kViewTransitionScope => match style.ViewTransitionScope() {
            style_values::EViewTransitionScope::kNone => V::kNone,
            style_values::EViewTransitionScope::kAll => V::kAll,
        },
        // longhands_custom.cc:8329-8335.
        P::kPointerEvents => match style.PointerEvents() {
            style_values::EPointerEvents::kNone => V::kNone,
            style_values::EPointerEvents::kAll => V::kAll,
            style_values::EPointerEvents::kAuto => V::kAuto,
            style_values::EPointerEvents::kVisible => V::kVisible,
            style_values::EPointerEvents::kVisiblepainted => V::kVisiblepainted,
            style_values::EPointerEvents::kVisiblefill => V::kVisiblefill,
            style_values::EPointerEvents::kVisiblestroke => V::kVisiblestroke,
            style_values::EPointerEvents::kPainted => V::kPainted,
            style_values::EPointerEvents::kFill => V::kFill,
            style_values::EPointerEvents::kStroke => V::kStroke,
            style_values::EPointerEvents::kBoundingBox => V::kBoundingBox,
        },
        // longhands_custom.cc:8380-8386.
        P::kPositionTryOrder => match style.PositionTryOrder() {
            style_values::EPositionTryOrder::kNormal => V::kNormal,
            style_values::EPositionTryOrder::kMostWidth => V::kMostWidth,
            style_values::EPositionTryOrder::kMostHeight => V::kMostHeight,
            style_values::EPositionTryOrder::kMostBlockSize => V::kMostBlockSize,
            style_values::EPositionTryOrder::kMostInlineSize => V::kMostInlineSize,
        },
        // longhands_custom.cc:8455-8461.
        P::kReadingFlow => match style.ReadingFlow() {
            style_values::EReadingFlow::kNormal => V::kNormal,
            style_values::EReadingFlow::kFlexVisual => V::kFlexVisual,
            style_values::EReadingFlow::kFlexFlow => V::kFlexFlow,
            style_values::EReadingFlow::kGridRows => V::kGridRows,
            style_values::EReadingFlow::kGridColumns => V::kGridColumns,
            style_values::EReadingFlow::kGridOrder => V::kGridOrder,
            style_values::EReadingFlow::kSourceOrder => V::kSourceOrder,
        },
        // longhands_custom.cc:8472-8478.
        P::kResize => match style.Resize() {
            style_values::EResize::kNone => V::kNone,
            style_values::EResize::kInline => V::kInline,
            style_values::EResize::kBlock => V::kBlock,
            style_values::EResize::kBoth => V::kBoth,
            style_values::EResize::kHorizontal => V::kHorizontal,
            style_values::EResize::kVertical => V::kVertical,
        },
        // longhands_custom.cc:8634-8640.
        P::kRuleOverlap => match style.RuleOverlap() {
            style_values::ERuleOverlap::kRowOverColumn => V::kRowOverColumn,
            style_values::ERuleOverlap::kColumnOverRow => V::kColumnOverRow,
        },
        // longhands_custom.cc:8749-8755.
        P::kScrollTargetGroup => match style.ScrollTargetGroup() {
            style_values::EScrollTargetGroup::kNone => V::kNone,
            style_values::EScrollTargetGroup::kAuto => V::kAuto,
        },
        // longhands_custom.cc:8930-8936.
        P::kScrollAxisLock => match style.ScrollAxisLock() {
            style_values::EScrollAxisLock::kNone => V::kNone,
            style_values::EScrollAxisLock::kAuto => V::kAuto,
        },
        // longhands_custom.cc:9119-9125.
        P::kScrollSnapStop => match style.ScrollSnapStop() {
            style_values::EScrollSnapStop::kNormal => V::kNormal,
            style_values::EScrollSnapStop::kAlways => V::kAlways,
        },
        // longhands_custom.cc:9170-9176.
        P::kScrollInitialTarget => match style.ScrollInitialTarget() {
            style_values::EScrollInitialTarget::kNone => V::kNone,
            style_values::EScrollInitialTarget::kNearest => V::kNearest,
        },
        // longhands_custom.cc:9319-9325.
        P::kShapeRendering => match style.ShapeRendering() {
            style_values::EShapeRendering::kAuto => V::kAuto,
            style_values::EShapeRendering::kOptimizespeed => V::kOptimizespeed,
            style_values::EShapeRendering::kGeometricprecision => V::kGeometricprecision,
            style_values::EShapeRendering::kCrispedges => V::kCrispEdges,
        },
        // longhands_custom.cc:9486-9492.
        P::kSpeak => match style.Speak() {
            style_values::ESpeak::kNone => V::kNone,
            style_values::ESpeak::kNormal => V::kNormal,
            style_values::ESpeak::kSpellOut => V::kSpellOut,
            style_values::ESpeak::kDigits => V::kDigits,
            style_values::ESpeak::kLiteralPunctuation => V::kLiteralPunctuation,
            style_values::ESpeak::kNoPunctuation => V::kNoPunctuation,
        },
        // longhands_custom.cc:9624-9630.
        P::kStrokeLinecap => match style.CapStyle() {
            foundation::LineCap::kButtCap => V::kButt,
            foundation::LineCap::kRoundCap => V::kRound,
            foundation::LineCap::kSquareCap => V::kSquare,
        },
        // longhands_custom.cc:9632-9638.
        P::kStrokeLinejoin => match style.JoinStyle() {
            foundation::LineJoin::kMiterJoin => V::kMiter,
            foundation::LineJoin::kRoundJoin => V::kRound,
            foundation::LineJoin::kBevelJoin => V::kBevel,
        },
        // longhands_custom.cc:9688-9694.
        P::kContentVisibility => match style.ContentVisibility() {
            style_values::EContentVisibility::kHidden => V::kHidden,
            style_values::EContentVisibility::kAuto => V::kAuto,
            style_values::EContentVisibility::kVisible => V::kVisible,
        },
        // longhands_custom.cc:9725-9731.
        P::kTableLayout => match style.TableLayout() {
            style_values::ETableLayout::kAuto => V::kAuto,
            style_values::ETableLayout::kFixed => V::kFixed,
        },
        // longhands_custom.cc:9733-9739.
        P::kTextAlign => match style.GetTextAlign() {
            style_values::ETextAlign::kLeft => V::kLeft,
            style_values::ETextAlign::kRight => V::kRight,
            style_values::ETextAlign::kCenter => V::kCenter,
            style_values::ETextAlign::kJustify => V::kJustify,
            style_values::ETextAlign::kMatchParent => V::kMatchParent,
            style_values::ETextAlign::kWebkitLeft => V::kWebkitLeft,
            style_values::ETextAlign::kWebkitRight => V::kWebkitRight,
            style_values::ETextAlign::kWebkitCenter => V::kWebkitCenter,
            style_values::ETextAlign::kStart => V::kStart,
            style_values::ETextAlign::kEnd => V::kEnd,
        },
        // longhands_custom.cc:9777-9783.
        P::kTextAlignLast => match style.TextAlignLast() {
            style_values::ETextAlignLast::kLeft => V::kLeft,
            style_values::ETextAlignLast::kRight => V::kRight,
            style_values::ETextAlignLast::kCenter => V::kCenter,
            style_values::ETextAlignLast::kJustify => V::kJustify,
            style_values::ETextAlignLast::kMatchParent => V::kMatchParent,
            style_values::ETextAlignLast::kAuto => V::kAuto,
            style_values::ETextAlignLast::kStart => V::kStart,
            style_values::ETextAlignLast::kEnd => V::kEnd,
        },
        // longhands_custom.cc:9785-9791.
        P::kTextAnchor => match style.TextAnchor() {
            style_values::ETextAnchor::kMiddle => V::kMiddle,
            style_values::ETextAnchor::kStart => V::kStart,
            style_values::ETextAnchor::kEnd => V::kEnd,
        },
        // longhands_custom.cc:9793-9799.
        P::kTextAutospace => match style.TextAutospace() {
            style_values::ETextAutospace::kNormal => V::kNormal,
            style_values::ETextAutospace::kNoAutospace => V::kNoAutospace,
        },
        // longhands_custom.cc:9824-9830.
        P::kTextBoxTrim => match style.TextBoxTrim() {
            style_values::ETextBoxTrim::kNone => V::kNone,
            style_values::ETextBoxTrim::kTrimBoth => V::kTrimBoth,
            style_values::ETextBoxTrim::kTrimEnd => V::kTrimEnd,
            style_values::ETextBoxTrim::kTrimStart => V::kTrimStart,
        },
        // longhands_custom.cc:9832-9838.
        P::kTextCombineUpright => match style.TextCombine() {
            style_values::ETextCombine::kNone => V::kNone,
            style_values::ETextCombine::kAll => V::kAll,
        },
        // longhands_custom.cc:10100-10106.
        P::kTextJustify => match style.GetTextJustify() {
            foundation::TextJustify::kAuto => V::kAuto,
            foundation::TextJustify::kNone => V::kNone,
            foundation::TextJustify::kInterCharacter => V::kInterCharacter,
            foundation::TextJustify::kInterWord => V::kInterWord,
        },
        // longhands_custom.cc:10124-10130.
        P::kTextOrientation => match style.GetTextOrientation() {
            style_values::ETextOrientation::kMixed => V::kMixed,
            style_values::ETextOrientation::kSideways => V::kSideways,
            style_values::ETextOrientation::kSidewaysRight => V::kSidewaysRight,
            style_values::ETextOrientation::kUpright => V::kUpright,
        },
        // longhands_custom.cc:10462-10468.
        P::kTransformBox => match style.TransformBox() {
            style_values::ETransformBox::kBorderBox => V::kBorderBox,
            style_values::ETransformBox::kContentBox => V::kContentBox,
            style_values::ETransformBox::kFillBox => V::kFillBox,
            style_values::ETransformBox::kViewBox => V::kViewBox,
            style_values::ETransformBox::kStrokeBox => V::kStrokeBox,
        },
        // longhands_custom.cc:10752-10758.
        P::kUnicodeBidi => match style.GetUnicodeBidi() {
            foundation::UnicodeBidi::kNormal => V::kNormal,
            foundation::UnicodeBidi::kEmbed => V::kEmbed,
            foundation::UnicodeBidi::kBidiOverride => V::kBidiOverride,
            foundation::UnicodeBidi::kIsolate => V::kIsolate,
            foundation::UnicodeBidi::kPlaintext => V::kPlaintext,
            foundation::UnicodeBidi::kIsolateOverride => V::kIsolateOverride,
        },
        // longhands_custom.cc:10760-10766.
        P::kUserSelect => match style.UserSelect() {
            style_values::EUserSelect::kNone => V::kNone,
            style_values::EUserSelect::kAll => V::kAll,
            style_values::EUserSelect::kAuto => V::kAuto,
            style_values::EUserSelect::kText => V::kText,
            style_values::EUserSelect::kContain => V::kContain,
        },
        // longhands_custom.cc:10768-10774.
        P::kVectorEffect => match style.VectorEffect() {
            style_values::EVectorEffect::kNone => V::kNone,
            style_values::EVectorEffect::kNonScalingStroke => V::kNonScalingStroke,
        },
        // longhands_custom.cc:10943-10949.
        P::kVisibility => match style.Visibility() {
            style_values::EVisibility::kHidden => V::kHidden,
            style_values::EVisibility::kVisible => V::kVisible,
            style_values::EVisibility::kCollapse => V::kCollapse,
        },
        // longhands_custom.cc:11086-11092.
        P::kWebkitBoxAlign => match style.BoxAlign() {
            style_values::EBoxAlignment::kBaseline => V::kBaseline,
            style_values::EBoxAlignment::kCenter => V::kCenter,
            style_values::EBoxAlignment::kStretch => V::kStretch,
            style_values::EBoxAlignment::kStart => V::kStart,
            style_values::EBoxAlignment::kEnd => V::kEnd,
        },
        // longhands_custom.cc:11103-11109.
        P::kWebkitBoxDirection => match style.BoxDirection() {
            style_values::EBoxDirection::kNormal => V::kNormal,
            style_values::EBoxDirection::kReverse => V::kReverse,
        },
        // longhands_custom.cc:11137-11143.
        P::kWebkitBoxOrient => match style.BoxOrient() {
            style_values::EBoxOrient::kHorizontal => V::kHorizontal,
            style_values::EBoxOrient::kVertical => V::kVertical,
        },
        // longhands_custom.cc:11145-11151.
        P::kWebkitBoxPack => match style.BoxPack() {
            style_values::EBoxPack::kCenter => V::kCenter,
            style_values::EBoxPack::kJustify => V::kJustify,
            style_values::EBoxPack::kStart => V::kStart,
            style_values::EBoxPack::kEnd => V::kEnd,
        },
        // longhands_custom.cc:11245-11251.
        P::kWebkitLineBreak => match style.GetLineBreak() {
            style_values::LineBreak::kNormal => V::kNormal,
            style_values::LineBreak::kAuto => V::kAuto,
            style_values::LineBreak::kLoose => V::kLoose,
            style_values::LineBreak::kStrict => V::kStrict,
            style_values::LineBreak::kAfterWhiteSpace => V::kAfterWhiteSpace,
            style_values::LineBreak::kAnywhere => V::kAnywhere,
        },
        // longhands_custom.cc:11720-11726.
        P::kPrintColorAdjust => match style.PrintColorAdjust() {
            style_values::EPrintColorAdjust::kEconomy => V::kEconomy,
            style_values::EPrintColorAdjust::kExact => V::kExact,
        },
        // longhands_custom.cc:11738-11744.
        P::kRubyAlign => match style.RubyAlign() {
            style_values::ERubyAlign::kCenter => V::kCenter,
            style_values::ERubyAlign::kStart => V::kStart,
            style_values::ERubyAlign::kSpaceBetween => V::kSpaceBetween,
            style_values::ERubyAlign::kSpaceAround => V::kSpaceAround,
        },
        // longhands_custom.cc:11765-11771.
        P::kRubyOverhang => match style.RubyOverhang() {
            style_values::ERubyOverhang::kNone => V::kNone,
            style_values::ERubyOverhang::kAuto => V::kAuto,
            style_values::ERubyOverhang::kSpaces => V::kSpaces,
        },
        // longhands_custom.cc:11804-11810.
        P::kRubyPosition => match style.GetRubyPosition() {
            style_values::RubyPosition::kOver => V::kOver,
            style_values::RubyPosition::kUnder => V::kUnder,
        },
        // longhands_custom.cc:12158-12164.
        P::kWebkitTextSecurity => match style.TextSecurity() {
            style_values::ETextSecurity::kNone => V::kNone,
            style_values::ETextSecurity::kDisc => V::kDisc,
            style_values::ETextSecurity::kCircle => V::kCircle,
            style_values::ETextSecurity::kSquare => V::kSquare,
        },
        // longhands_custom.cc:12346-12352.
        P::kWebkitUserDrag => match style.UserDrag() {
            style_values::EUserDrag::kNone => V::kNone,
            style_values::EUserDrag::kAuto => V::kAuto,
            style_values::EUserDrag::kElement => V::kElement,
        },
        // longhands_custom.cc:12354-12360.
        P::kWebkitUserModify => match style.UserModify() {
            style_values::EUserModify::kReadOnly => V::kReadOnly,
            style_values::EUserModify::kReadWrite => V::kReadWrite,
            style_values::EUserModify::kReadWritePlaintextOnly => V::kReadWritePlaintextOnly,
        },
        // longhands_custom.cc:12362-12368.
        P::kWebkitWritingMode => match style.GetWritingMode() {
            foundation::WritingMode::kHorizontalTb => V::kHorizontalTb,
            foundation::WritingMode::kVerticalRl => V::kVerticalRl,
            foundation::WritingMode::kVerticalLr => V::kVerticalLr,
            foundation::WritingMode::kSidewaysRl => V::kSidewaysRl,
            foundation::WritingMode::kSidewaysLr => V::kSidewaysLr,
        },
        // longhands_custom.cc:12379-12385.
        P::kTextWrapMode => match style.GetTextWrapMode() {
            style_values::TextWrapMode::kNowrap => V::kNowrap,
            style_values::TextWrapMode::kWrap => V::kWrap,
        },
        // longhands_custom.cc:12387-12393.
        P::kTextWrapStyle => match style.GetTextWrapStyle() {
            style_values::TextWrapStyle::kAuto => V::kAuto,
            style_values::TextWrapStyle::kPretty => V::kPretty,
            style_values::TextWrapStyle::kBalance => V::kBalance,
            style_values::TextWrapStyle::kStable => V::kStable,
        },
        // longhands_custom.cc:12593-12599.
        P::kWordBreak => match style.WordBreak() {
            style_values::EWordBreak::kNormal => V::kNormal,
            style_values::EWordBreak::kBreakAll => V::kBreakAll,
            style_values::EWordBreak::kKeepAll => V::kKeepAll,
            style_values::EWordBreak::kAutoPhrase => V::kAutoPhrase,
            style_values::EWordBreak::kBreakWord => V::kBreakWord,
        },
        // longhands_custom.cc:12627-12633.
        P::kWritingMode => match style.GetWritingMode() {
            foundation::WritingMode::kHorizontalTb => V::kHorizontalTb,
            foundation::WritingMode::kVerticalRl => V::kVerticalRl,
            foundation::WritingMode::kVerticalLr => V::kVerticalLr,
            foundation::WritingMode::kSidewaysRl => V::kSidewaysRl,
            foundation::WritingMode::kSidewaysLr => V::kSidewaysLr,
        },
        _ => return None,
    });
    Some(values::identifier(id))
}
