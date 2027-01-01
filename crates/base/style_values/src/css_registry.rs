//! Static composition of Blink CSS capabilities. Each resolved property has one
//! owner across parsing, cascade, computed style and CSSOM. Aliases follow the
//! canonical ID. Syntax, selectors and custom properties remain
//! available independently of the built-in declaration consumers.
use crate::css_property_id::{
    kIntFirstCSSProperty, kIntLastCSSProperty, CSSPropertyID, ResolveCSSPropertyAlias,
};

/// A family of properties and a consumer are separate concepts. For example,
/// border-image and mask-box-image share a consumer but can be enabled separately.
/// General properties use each layer's own dispatch, including shorthands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSLonghand {
    General,
    Anchor,
    BorderImage,
    ColumnRule,
    Corner,
    Effects,
    FontVariant,
    GridLanes,
    InitialScope,
    Interaction,
    Line,
    ListCounter,
    Motion,
    PaletteInternal,
    Reflection,
    RenderDelay,
    RuleInset,
    SVGPresentation,
    Scroll,
    TextBox,
    Timeline,
    TimelineTrigger,
    Typography,
    ViewTransition,
    Viewport,
}

/// Shared CSS value types follow the union of their property consumers.
/// Keep this dependency separate from module registration: object-view-box
/// needs rectangular shapes without enabling clip-path or offset-path.
#[derive(Clone, Copy)]
pub enum CSSValueFamily {
    BasicShape,
    Inset,
    Rect,
    XYWH,
    Path,
    Ray,
    Grid,
    TimingFunction,
    Timeline,
    TriggerAttachment,
    Superellipse,
    DynamicRangeLimitMix,
    Reflection,
}

#[derive(Clone, Copy)]
pub struct CSSRegistry(u64);

// The same declaration generates the complete assembly, property ownership
// and shared longhand dispatch. The full and base builds never read OWNERS.
macro_rules! css_modules {
    (capabilities { $($capability:ident $capability_name:literal),+ $(,)? }
    $($module:ident $name:literal {
        General: [$($id:ident),* $(,)?]
        $($route:ident: [$($special:ident),+ $(,)?])*
    })+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum CSSModule { $($module,)+ $($capability),+ }

        impl CSSModule {
            pub const ALL: &'static [Self] = &[$(Self::$module,)+ $(Self::$capability),+];

            // Non-property selections must not change the property lookup fast paths.
            const PROPERTY_MASK: u64 = 0 $(| (1u64 << Self::$module as u8))+;

            const fn FromName(name: &[u8]) -> Self {
                match name {
                    $($name => Self::$module,)+
                    $($capability_name => Self::$capability,)+
                    _ => panic!("unknown or empty CSS module in RECHROM_CSS_MODULES"),
                }
            }
        }

        const OWNERS: [Option<CSSModule>; kIntLastCSSProperty as usize + 1] = {
            use CSSPropertyID::*;
            let mut owners = [None; kIntLastCSSProperty as usize + 1];
            $(
                let ids = &[$($id,)* $($($special,)+)*];
                let mut i = 0;
                while i < ids.len() {
                    let id = ids[i] as usize;
                    assert!(id >= kIntFirstCSSProperty as usize && owners[id].is_none(),
                        concat!("duplicate or invalid CSS property in ", stringify!($module)));
                    owners[id] = Some(CSSModule::$module);
                    i += 1;
                }
            )+
            let mut i = kIntFirstCSSProperty as usize;
            while i < owners.len() {
                assert!(owners[i].is_some(), "CSS property missing from the module registry");
                i += 1;
            }
            owners
        };

        impl CSSRegistry {
            // A consumer can serve several independently registered families.
            // Evaluate the union at its call site, even when the backend lowers
            // Longhand() to a lookup table and loses the set of possible tags.
            pub const fn HasConsumer(self, consumer: CSSLonghand) -> bool {
                $($(
                    if matches!(consumer, CSSLonghand::$route)
                        && self.Contains(CSSModule::$module)
                    {
                        return true;
                    }
                )*)+
                false
            }

            #[inline(always)]
            pub fn Longhand(self, id: CSSPropertyID) -> CSSLonghand {
                use CSSPropertyID::*;
                match id {
                    $($(
                        $($special)|+ if self.Contains(CSSModule::$module) => CSSLonghand::$route,
                    )*)+
                    _ => CSSLonghand::General,
                }
            }
        }
    };
}

css_modules! {
    capabilities {
        PropertyRules b"property-rules",
        UserAgent b"ua-styles",
        MediaControls b"ua-media-controls",
        EditingStyle b"editing-style",
        Functions b"css-functions",
        Mixins b"mixins",
        CSSOMEditing b"cssom-editing",
        ContainerQueries b"container-queries",
    }
    Display b"display" {
        General: [
            kAll, kDisplay, kInternalUnbounded, kOriginTrialTestProperty, kOverlay, kReadingFlow,
            kReadingOrder, kVisibility,
        ]
        Interaction: [kWillChange]
        Viewport: [kZoom]
    }
    BoxModel b"box-model" {
        General: [
            kAspectRatio, kBlockSize, kBoxSizing, kHeight, kInlineSize, kInterpolateSize,
            kMarginBlockEnd, kMarginBlockStart, kMarginBottom, kMarginInlineEnd,
            kMarginInlineStart, kMarginLeft, kMarginRight, kMarginTop, kMaxBlockSize,
            kMaxContentSizing, kMaxHeight, kMaxInlineSize, kMaxWidth, kMinBlockSize, kMinHeight,
            kMinInlineSize, kMinWidth, kPaddingBlockEnd, kPaddingBlockStart, kPaddingBottom,
            kPaddingInlineEnd, kPaddingInlineStart, kPaddingLeft, kPaddingRight, kPaddingTop,
            kWidth, kMargin, kMarginBlock, kMarginInline, kPadding, kPaddingBlock, kPaddingInline,
        ]
        Interaction: [kMarginTrim]
    }
    Positioning b"positioning" {
        General: [
            kPosition, kBottom, kClear, kFloat, kInsetBlockEnd, kInsetBlockStart, kInsetInlineEnd,
            kInsetInlineStart, kLeft, kRight, kTop, kZIndex, kInset, kInsetBlock, kInsetInline,
        ]
        Viewport: [kClip]
    }
    Alignment b"alignment" {
        General: [
            kAlignContent, kAlignItems, kAlignSelf, kColumnGap, kJustifyContent, kJustifyItems,
            kJustifySelf, kOrder, kRowGap, kGap, kPlaceContent, kPlaceItems, kPlaceSelf,
        ]
        PaletteInternal: [kInternalAlignContentBlock]
    }
    Flex b"flex" {
        General: [
            kFlexBasis, kFlexDirection, kFlexGrow, kFlexLineCount, kFlexShrink, kFlexWrap,
            kWebkitBoxAlign, kWebkitBoxDirection, kWebkitBoxFlex, kWebkitBoxOrdinalGroup,
            kWebkitBoxOrient, kWebkitBoxPack, kFlex, kFlexFlow,
        ]
    }
    Grid b"grid" {
        General: [
            kGridAutoColumns, kGridAutoFlow, kGridAutoRows, kGridColumnEnd, kGridColumnStart,
            kGridLanesPack, kGridRowEnd, kGridRowStart, kGridTemplateAreas, kGridTemplateColumns,
            kGridTemplateRows, kGrid, kGridArea, kGridColumn, kGridLanes, kGridRow, kGridTemplate,
        ]
        GridLanes: [kGridLanesDirection]
        RenderDelay: [kFlowTolerance]
    }
    Containment b"containment" {
        General: [
            kContain, kContainIntrinsicBlockSize, kContainIntrinsicHeight,
            kContainIntrinsicInlineSize, kContainIntrinsicWidth, kContainerName, kContainerType,
            kContentVisibility, kContainIntrinsicSize, kContainer,
        ]
    }
    Tables b"tables" {
        General: [
            kBorderCollapse, kCaptionSide, kEmptyCells, kTableLayout,
            kWebkitBorderHorizontalSpacing, kWebkitBorderVerticalSpacing, kBorderSpacing,
        ]
    }
    Columns b"columns" {
        General: [
            kColumnCount, kColumnFill, kColumnHeight, kColumnSpan, kColumnWidth, kColumnWrap,
            kColumns,
        ]
    }
    GapDecorations b"gap-decorations" {
        General: [
            kInternalVisitedColumnRuleColor, kColumnRuleBreak, kColumnRuleVisibilityItems,
            kRowRuleBreak, kRowRuleVisibilityItems, kRuleOverlap, kColumnRule, kColumnRuleInset,
            kColumnRuleInsetCap, kColumnRuleInsetEnd, kColumnRuleInsetJunction,
            kColumnRuleInsetStart, kRowRule, kRowRuleInset, kRowRuleInsetCap, kRowRuleInsetEnd,
            kRowRuleInsetJunction, kRowRuleInsetStart, kRule, kRuleBreak, kRuleColor, kRuleInset,
            kRuleInsetCap, kRuleInsetEnd, kRuleInsetJunction, kRuleInsetStart, kRuleStyle,
            kRuleVisibilityItems, kRuleWidth,
        ]
        ColumnRule: [
            kColumnRuleColor, kColumnRuleStyle, kColumnRuleWidth, kRowRuleColor, kRowRuleStyle,
            kRowRuleWidth,
        ]
        RuleInset: [
            kColumnRuleInsetCapEnd, kColumnRuleInsetCapStart, kColumnRuleInsetJunctionEnd,
            kColumnRuleInsetJunctionStart, kRowRuleInsetCapEnd, kRowRuleInsetCapStart,
            kRowRuleInsetJunctionEnd, kRowRuleInsetJunctionStart,
        ]
    }
    Fragmentation b"fragmentation" {
        General: [
            kBoxDecorationBreak, kOrphans, kPageMarginSafety, kPageOrientation,
            kWebkitBoxDecorationBreak, kWidows, kPageBreakAfter, kPageBreakBefore,
            kPageBreakInside, kWebkitColumnBreakAfter, kWebkitColumnBreakBefore,
            kWebkitColumnBreakInside,
        ]
        Line: [kBreakAfter, kBreakBefore, kBreakInside]
        Viewport: [kPage, kSize]
    }
    Scrolling b"scrolling" {
        General: [
            kInternalOverscrollContainer, kInternalOverscrollPosition, kOverflowAnchor,
            kOverflowBlock, kOverflowClipMargin, kOverflowInline, kOverflowX, kOverflowY,
            kOverscrollBehaviorBlock, kOverscrollBehaviorInline, kOverscrollContainerType,
            kScrollAxisLock, kScrollBehavior, kScrollInitialTarget, kScrollSnapStop,
            kScrollTargetGroup, kScrollbarWidth, kOverflow, kOverscrollBehavior, kScrollMargin,
            kScrollMarginBlock, kScrollMarginInline, kScrollPadding, kScrollPaddingBlock,
            kScrollPaddingInline,
        ]
        InitialScope: [kScrollMarkerGroup]
        Scroll: [
            kOverscrollBehaviorX, kOverscrollBehaviorY, kScrollMarginBlockEnd,
            kScrollMarginBlockStart, kScrollMarginBottom, kScrollMarginInlineEnd,
            kScrollMarginInlineStart, kScrollMarginLeft, kScrollMarginRight, kScrollMarginTop,
            kScrollPaddingBlockEnd, kScrollPaddingBlockStart, kScrollPaddingBottom,
            kScrollPaddingInlineEnd, kScrollPaddingInlineStart, kScrollPaddingLeft,
            kScrollPaddingRight, kScrollPaddingTop, kScrollSnapAlign, kScrollSnapType,
            kScrollbarColor, kScrollbarGutter,
        ]
    }
    Colors b"colors" {
        General: [
            kColorScheme, kForcedColorAdjust, kInternalVisitedColor, kColor,
            kInternalForcedVisitedColor, kAccentColor, kInternalForcedColor, kPrintColorAdjust,
        ]
    }
    Backgrounds b"backgrounds" {
        General: [
            kInternalVisitedBackgroundColor, kBackgroundAttachment, kBackgroundBlendMode,
            kBackgroundClip, kBackgroundColor, kBackgroundImage, kBackgroundOrigin,
            kBackgroundPositionX, kBackgroundPositionY, kBackgroundRepeat, kBackgroundSize,
            kBoxShadow, kInternalForcedBackgroundColor, kBackground, kBackgroundPosition,
        ]
    }
    Borders b"borders" {
        General: [
            kInternalVisitedBorderBlockEndColor, kInternalVisitedBorderBlockStartColor,
            kInternalVisitedBorderBottomColor, kInternalVisitedBorderInlineEndColor,
            kInternalVisitedBorderInlineStartColor, kInternalVisitedBorderLeftColor,
            kInternalVisitedBorderRightColor, kInternalVisitedBorderTopColor,
            kInternalVisitedOutlineColor, kBorderBlockEndColor, kBorderBlockEndStyle,
            kBorderBlockEndWidth, kBorderBlockStartColor, kBorderBlockStartStyle,
            kBorderBlockStartWidth, kBorderBottomColor, kBorderBottomLeftRadius,
            kBorderBottomRightRadius, kBorderBottomStyle, kBorderBottomWidth, kBorderEndEndRadius,
            kBorderEndStartRadius, kBorderInlineEndColor, kBorderInlineEndStyle,
            kBorderInlineEndWidth, kBorderInlineStartColor, kBorderInlineStartStyle,
            kBorderInlineStartWidth, kBorderLeftColor, kBorderLeftStyle, kBorderLeftWidth,
            kBorderRightColor, kBorderRightStyle, kBorderRightWidth, kBorderStartEndRadius,
            kBorderStartStartRadius, kBorderTopColor, kBorderTopLeftRadius, kBorderTopRightRadius,
            kBorderTopStyle, kBorderTopWidth, kInternalForcedBorderColor,
            kInternalForcedOutlineColor, kOutlineColor, kOutlineOffset, kOutlineStyle,
            kOutlineWidth, kBorder, kBorderBlock, kBorderBlockColor, kBorderBlockEnd,
            kBorderBlockStart, kBorderBlockStyle, kBorderBlockWidth, kBorderBottom, kBorderColor,
            kBorderImage, kBorderInline, kBorderInlineColor, kBorderInlineEnd, kBorderInlineStart,
            kBorderInlineStyle, kBorderInlineWidth, kBorderLeft, kBorderRadius, kBorderRight,
            kBorderStyle, kBorderTop, kBorderWidth, kCorner, kCornerBlockEnd, kCornerBlockEndShape,
            kCornerBlockStart, kCornerBlockStartShape, kCornerBottom, kCornerBottomLeft,
            kCornerBottomRight, kCornerBottomShape, kCornerEndEnd, kCornerEndStart,
            kCornerInlineEnd, kCornerInlineEndShape, kCornerInlineStart, kCornerInlineStartShape,
            kCornerLeft, kCornerLeftShape, kCornerRight, kCornerRightShape, kCornerShape,
            kCornerStartEnd, kCornerStartStart, kCornerTop, kCornerTopLeft, kCornerTopRight,
            kCornerTopShape, kOutline,
        ]
        BorderImage: [
            kBorderImageOutset, kBorderImageRepeat, kBorderImageSlice, kBorderImageSource,
            kBorderImageWidth, kWebkitBorderImage,
        ]
        Corner: [
            kBorderShape, kCornerBottomLeftShape, kCornerBottomRightShape, kCornerEndEndShape,
            kCornerEndStartShape, kCornerStartEndShape, kCornerStartStartShape,
            kCornerTopLeftShape, kCornerTopRightShape,
        ]
    }
    Masks b"masks" {
        General: [
            kMaskClip, kMaskImage, kMaskMode, kMaskOrigin, kMaskRepeat, kMaskSize, kMaskType,
            kWebkitMaskPositionX, kWebkitMaskPositionY, kMaskComposite, kMask, kMaskPosition,
            kWebkitMaskBoxImage,
        ]
        BorderImage: [
            kWebkitMaskBoxImageOutset, kWebkitMaskBoxImageRepeat, kWebkitMaskBoxImageSlice,
            kWebkitMaskBoxImageSource, kWebkitMaskBoxImageWidth,
        ]
    }
    Images b"images" {
        General: [kImageAnimation, kImageRendering, kObjectFit, kObjectPosition]
        Interaction: [kImageOrientation]
        RenderDelay: [kDynamicRangeLimit]
        Viewport: [kObjectViewBox]
    }
    Effects b"effects" {
        General: [kIsolation, kMixBlendMode, kOpacity, kShapeMargin]
        Effects: [kBackdropFilter, kClipPath, kFilter, kShapeImageThreshold, kShapeOutside]
        Reflection: [kWebkitBoxReflect]
    }
    Transforms b"transforms" {
        General: [
            kBackfaceVisibility, kPerspective, kPerspectiveOrigin, kRotate, kScale, kTransform,
            kTransformBox, kTransformOrigin, kTransformStyle, kTranslate,
            kWebkitPerspectiveOriginX, kWebkitPerspectiveOriginY, kWebkitTransformOriginX,
            kWebkitTransformOriginY, kWebkitTransformOriginZ,
        ]
    }
    Motion b"motion" {
        General: [kOffsetAnchor, kOffsetPosition, kOffset]
        Motion: [kOffsetDistance, kOffsetPath, kOffsetRotate]
    }
    Animations b"animations" {
        General: [
            kAnimationComposition, kAnimationDelay, kAnimationDirection, kAnimationDuration,
            kAnimationFillMode, kAnimationIterationCount, kAnimationName, kAnimationPlayState,
            kAnimationRangeEnd, kAnimationRangeStart, kAnimationTimeline, kAnimationTimingFunction,
            kAnimationTrigger, kTransitionBehavior, kTransitionDelay, kTransitionDuration,
            kTransitionProperty, kTransitionTimingFunction, kAnimation, kAnimationRange,
            kScrollTimeline, kTimelineTrigger, kTimelineTriggerActivationRange,
            kTimelineTriggerActiveRange, kTransition, kViewTimeline,
        ]
        InitialScope: [kTriggerScope]
        Timeline: [
            kScrollTimelineAxis, kScrollTimelineName, kTimelineScope, kViewTimelineAxis,
            kViewTimelineInset, kViewTimelineName,
        ]
        TimelineTrigger: [
            kTimelineTriggerActivationRangeEnd, kTimelineTriggerActivationRangeStart,
            kTimelineTriggerActiveRangeEnd, kTimelineTriggerActiveRangeStart, kTimelineTriggerName,
            kTimelineTriggerSource,
        ]
    }
    ViewTransitions b"view-transitions" {
        General: [kViewTransitionScope]
        ViewTransition: [kViewTransitionClass, kViewTransitionGroup, kViewTransitionName]
    }
    AnchorPositioning b"anchor-positioning" {
        General: [kPositionTry]
        Anchor: [
            kPositionAnchor, kPositionArea, kAnchorName, kAnchorScope, kPositionTryFallbacks,
            kPositionTryOrder, kPositionVisibility,
        ]
    }
    Fonts b"fonts" {
        General: [
            kFontFamily, kFontFeatureSettings, kFontKerning, kFontOpticalSizing, kFontSize,
            kFontStretch, kFontStyle, kFontSynthesisSmallCaps, kFontSynthesisStyle,
            kFontSynthesisWeight, kFontVariationSettings, kFontWeight, kWebkitFontSmoothing,
            kInternalFontSizeDelta, kLineHeight, kFont, kFontSynthesis, kFontVariant,
        ]
        FontVariant: [
            kFontLanguageOverride, kFontSizeAdjust, kFontVariantAlternates, kFontVariantCaps,
            kFontVariantEastAsian, kFontVariantEmoji, kFontVariantLigatures, kFontVariantNumeric,
            kFontVariantPosition,
        ]
        PaletteInternal: [kFontPalette, kInternalEmptyLineHeight]
    }
    WritingModes b"writing-modes" {
        General: [
            kDirection, kTextOrientation, kWebkitTextOrientation, kWebkitWritingMode, kWritingMode,
            kUnicodeBidi, kWebkitRtlOrdering,
        ]
        Viewport: [kWebkitLocale]
    }
    Text b"text" {
        General: [
            kTextRendering, kHyphens, kLetterSpacing, kLineBreak, kOverflowWrap, kRubyAlign,
            kTextAlign, kTextAlignLast, kTextCombineUpright, kTextIndent, kTextJustify,
            kTextOverflow, kTextTransform, kTextWrapMode, kTextWrapStyle, kWebkitLineBreak,
            kWebkitRubyPosition, kWebkitTextCombine, kWebkitTextSecurity, kWhiteSpaceCollapse,
            kWordBreak, kWordSpacing, kAlternativeLineClampShorthand,
            kAlternativeWebkitLineClampShorthand, kTextBox, kTextSpacing, kTextWrap, kWhiteSpace,
        ]
        InitialScope: [kInitialLetter]
        Interaction: [kHangingPunctuation]
        Line: [
            kAlternativeWebkitLineClampLonghand, kBlockEllipsis, kContinue, kLineClamp, kMaxLines,
            kTabSize, kVerticalAlign, kWebkitLineClamp,
        ]
        TextBox: [kTextSpacingTrim, kTextAutospace, kTextBoxEdge, kTextBoxTrim, kTextFit]
        Typography: [
            kTextSizeAdjust, kHyphenateCharacter, kHyphenateLimitChars, kRubyOverhang,
            kRubyPosition,
        ]
    }
    TextDecoration b"text-decoration" {
        General: [
            kInternalVisitedTextDecorationColor, kInternalVisitedTextEmphasisColor,
            kInternalVisitedTextFillColor, kInternalVisitedTextStrokeColor, kTextDecorationColor,
            kTextDecorationLine, kTextDecorationSkipInk, kTextDecorationStyle,
            kTextDecorationThickness, kTextEmphasisColor, kTextShadow, kTextUnderlineOffset,
            kTextUnderlinePosition, kWebkitTextFillColor, kTextDecoration, kTextEmphasis,
            kWebkitTextStroke,
        ]
        SVGPresentation: [kWebkitTextStrokeColor, kWebkitTextStrokeWidth]
        TextBox: [kTextDecorationInset, kWebkitTextDecorationsInEffect]
        Typography: [kTextDecorationSkipSpaces, kTextEmphasisPosition, kTextEmphasisStyle]
    }
    Lists b"lists" {
        General: [kContent, kListStyle]
        ListCounter: [
            kCounterIncrement, kCounterReset, kCounterSet, kListStyleImage, kListStylePosition,
            kListStyleType, kQuotes,
        ]
    }
    Interaction b"interaction" {
        General: [
            kInternalVisitedCaretColor, kAppRegion, kCaretAnimation, kCaretColor, kCaretShape,
            kFieldSizing, kFrameSizing, kInteractivity, kPointerEvents, kResize, kSpeak,
            kUserSelect, kWebkitTapHighlightColor, kWebkitUserDrag, kWebkitUserModify, kWindowDrag,
            kInterestDelay,
        ]
        Effects: [kCursor]
        Interaction: [kAppearance, kTouchAction]
        RenderDelay: [kInterestDelayEnd, kInterestDelayStart]
    }
    SVG b"svg" {
        General: [
            kInternalVisitedFill, kInternalVisitedStroke, kAlignmentBaseline, kBaselineSource,
            kBufferedRendering, kClipRule, kColorInterpolation, kColorInterpolationFilters,
            kColorRendering, kCx, kCy, kDominantBaseline, kFill, kFillOpacity, kFillRule,
            kFloodColor, kFloodOpacity, kLightingColor, kPaintOrder, kPathLength, kR, kRx, kRy,
            kShapeRendering, kStopColor, kStopOpacity, kStroke, kStrokeDasharray,
            kStrokeDashoffset, kStrokeOpacity, kStrokeWidth, kTextAnchor, kVectorEffect, kX, kY,
            kMarker,
        ]
        SVGPresentation: [
            kBaselineShift, kD, kMarkerEnd, kMarkerMid, kMarkerStart, kStrokeLinecap,
            kStrokeLinejoin, kStrokeMiterlimit,
        ]
    }
    Math b"math" {
        General: [kMathDepth, kMathShift, kMathStyle]
    }
    DescriptorNames b"descriptor-names" {
        General: [
            kAdditiveSymbols, kAscentOverride, kBasePalette, kBaseUrl, kDescentOverride, kFallback,
            kFontDisplay, kHash, kHostname, kInherits, kInitialValue, kLineGapOverride,
            kNavigation, kNegative, kOverrideColors, kPad, kPathname, kPattern, kPort, kPrefix,
            kProtocol, kRange, kResult, kSearch, kSizeAdjust, kSpeakAs, kSrc, kSuffix, kSymbols,
            kSyntax, kSystem, kTypes, kUnicodeRange,
        ]
    }
}

impl CSSRegistry {
    pub const fn Base() -> Self {
        Self(0)
    }

    pub const fn Register(&mut self, module: CSSModule) {
        if foundation::WEB_MODULES.svg.is_none() && matches!(module, CSSModule::SVG) {
            return;
        }
        self.0 |= 1 << module as u8;
    }

    pub const fn Full() -> Self {
        let mut registry = Self::Base();
        let mut i = 0;
        while i < CSSModule::ALL.len() {
            registry.Register(CSSModule::ALL[i]);
            i += 1;
        }
        registry
    }

    #[inline(always)]
    pub const fn Contains(self, module: CSSModule) -> bool {
        self.0 & (1 << module as u8) != 0
    }

    pub const fn HasProperties(self) -> bool {
        self.0 & CSSModule::PROPERTY_MASK != 0
    }

    // cpp: longhands_custom.cc (ClipPath, ShapeOutside, OffsetPath, D and
    // ObjectViewBox, BorderShape), basic_shape_functions.cc (computed inset and path).
    pub const fn HasValueFamily(self, family: CSSValueFamily) -> bool {
        use CSSPropertyID::*;
        let effects = self.HasCanonical(kClipPath) || self.HasCanonical(kShapeOutside);
        let borders = self.HasCanonical(kBorderShape);
        let motion = self.HasCanonical(kOffsetPath);
        let shapes = effects || borders || motion;
        let view_box = self.HasCanonical(kObjectViewBox);
        match family {
            CSSValueFamily::BasicShape => shapes,
            CSSValueFamily::Inset => shapes || view_box,
            CSSValueFamily::Rect => effects || borders || view_box,
            CSSValueFamily::XYWH => borders || view_box,
            CSSValueFamily::Path => shapes || self.HasCanonical(kD),
            CSSValueFamily::Ray => motion,
            CSSValueFamily::Grid => self.Contains(CSSModule::Grid),
            CSSValueFamily::TimingFunction => {
                self.HasCanonical(kAnimationTimingFunction) || self.HasCanonical(kTransitionTimingFunction)
            }
            CSSValueFamily::Timeline => {
                self.HasCanonical(kAnimationTimeline) || self.HasCanonical(kTimelineTriggerSource)
            }
            CSSValueFamily::TriggerAttachment => self.HasCanonical(kAnimationTrigger),
            CSSValueFamily::Superellipse => self.HasCanonical(kCornerShape),
            CSSValueFamily::DynamicRangeLimitMix => self.HasCanonical(kDynamicRangeLimit),
            CSSValueFamily::Reflection => self.HasCanonical(kWebkitBoxReflect),
        }
    }

    /// For compile-time dispatch over canonical IDs only. Runtime lookups
    /// enter through HasBuiltin so vendor aliases resolve before selection.
    pub const fn HasCanonical(self, id: CSSPropertyID) -> bool {
        self.HasCanonicalIndex(id as usize)
    }

    const fn HasCanonicalIndex(self, index: usize) -> bool {
        if index >= OWNERS.len() {
            return false;
        }
        match OWNERS[index] {
            Some(module) => self.Contains(module),
            None => false,
        }
    }

    #[inline(always)]
    pub const fn HasBuiltin(self, id: CSSPropertyID) -> bool {
        self.HasBuiltinIndex(id as i32)
    }

    // Generated property words store the unresolved ID as an integer.
    // Resolve its owner without constructing an enum from raw bits.
    #[inline(always)]
    pub const fn HasBuiltinIndex(self, id: i32) -> bool {
        // A call to Full() in expression position can survive across
        // codegen units without LTO. Require const evaluation for this mask.
        const FULL: u64 = CSSModule::PROPERTY_MASK;
        match self.0 & FULL {
            0 => false,
            FULL => true,
            _ if id > kIntLastCSSProperty => {
                self.HasCanonicalIndex(ResolveCSSPropertyAlias(id) as usize)
            }
            _ => self.HasCanonicalIndex(id as usize),
        }
    }

    // Interpreted only during const evaluation. No module names, string
    // comparisons or mutable registration state are needed per declaration.
    const fn FromNames(names: &str) -> Self {
        let mut registry = Self::Base();
        let mut rest = names.as_bytes();
        loop {
            let mut end = 0;
            while end < rest.len() && rest[end] != b',' {
                end += 1;
            }
            let (name, suffix) = rest.split_at(end);
            registry.Register(CSSModule::FromName(name));
            if suffix.is_empty() {
                return registry;
            }
            rest = suffix.split_at(1).1;
        }
    }
}

impl Default for CSSRegistry {
    fn default() -> Self {
        CreateCSSRegistry()
    }
}

pub const fn CreateCSSRegistry() -> CSSRegistry {
    match (
        option_env!("RECHROM_CSS_CORE"),
        option_env!("RECHROM_CSS_MODULES"),
    ) {
        (None, None) => CSSRegistry::Full(),
        (Some(_), None) => CSSRegistry::Base(),
        (None, Some(names)) => CSSRegistry::FromNames(names),
        (Some(_), Some(_)) => panic!("select either RECHROM_CSS_CORE or RECHROM_CSS_MODULES"),
    }
}

pub const CSS_REGISTRY: CSSRegistry = CreateCSSRegistry();

/// Give the owning layer one inline slot for an enabled capability, or
/// zero slots (no payload or drop work) in a build without it. Use first()
/// and first_mut() so absent modules need no dummy state or runtime flag.
#[macro_export]
macro_rules! css_module_storage {
    ($module:ident, $state:ty) => {
        [$state; $crate::css_registry::CSS_REGISTRY
            .Contains($crate::css_registry::CSSModule::$module) as usize]
    };
}

/// Dispatch specialized longhands in both Style layers. Keep the match
/// exhaustive, and drop the call itself when no module uses that consumer.
/// The final pattern lists the cases deferred to the layer's general path.
#[macro_export]
macro_rules! dispatch_css_longhand {
    ($value:expr, { $($case:path => $call:expr,)+ }, $deferred:pat) => {
        match $value {
            $($case => {
                if const { $crate::css_registry::CSS_REGISTRY.HasConsumer($case) } {
                    return $call;
                }
            },)+
            $deferred => {}
        }
    };
}

/// Dispatch on canonical IDs in generated metadata, serializers and setters.
/// Test the literal IDs at compile time so inactive arms cannot keep their
/// handlers or data linked. Shared arms survive for any registered owner.
/// Callers check the actual ID before dispatching to a shared arm.
#[macro_export]
macro_rules! match_css_property {
    // Generated longhand setters use block arms without trailing commas.
    (setters $property:expr, { $($ty:ident :: $id:ident => $body:block)+ _ => $fallback:expr, }) => {
        $crate::match_css_property!($property, { $($ty::$id => $body,)+ _ => $fallback, })
    };
    ($property:expr, {
        $($($ty:ident :: $id:ident)|+ $(if $condition:expr)? => $body:expr,)+
        _ => $fallback:expr $(,)?
    }) => {
        match $property {
            $($($ty::$id)|+ if const {
                $($crate::css_registry::CSS_REGISTRY.HasCanonical($ty::$id))||+
            } $(&& ($condition))? => $body,)+
            _ => $fallback,
        }
    };
}
