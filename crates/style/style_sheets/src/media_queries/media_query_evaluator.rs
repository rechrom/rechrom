/*
 * CSS Media Query Evaluator
 *
 * Copyright (C) 2006 Kimmo Kinnunen <kimmo.t.kinnunen@nokia.com>.
 * Copyright (C) 2013 Apple Inc. All rights reserved.
 * Copyright (C) 2013 Intel Corporation. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Ledger uses C++ physical / effective / mapped / omitted / pending lines.
// Effective excludes comments, blanks, preprocessor/includes, namespaces and
// lines consisting only of braces/parentheses/semicolons.
// media_query_evaluator.cc: 1964 / 1257 / 1211 / 46 / 0 (complete).
// media_query_evaluator.h: 154 / 61 / 43 / 18 / 0.
// One concrete MediaQueryEvaluator reads the MediaValues it was built with
// (MediaValuesCached over the frame's MediaValuesCachedData, or the
// document/container DocumentMediaValues). Media feature dispatch is
// EvalFeature/EvalLiteral below; container style/anchored features are the
// container branch in media_query_container.rs (cc:1570-1605,1745-1926).
// Typed enum dispatch replaces the global function map; runtime gates follow
// runtime_enabled_features.json5 stable-status defaults (MediaQueryFeatureFlags).
// Omitted .cc:109,120-124 and UseCounter statements (42 effective lines):
// global table storage, GC and telemetry only, never observable matching.
#![allow(non_snake_case)]
use super::color_space_gamut::ColorSpaceGamut;
use super::conditional_exp_node::{ConditionalExpNode, ConditionalExpNodeVisitor};
use super::device_posture_provider::DevicePostureType;
use super::display_mode::DisplayMode as DisplayModeValue;
use super::forced_colors::ForcedColors as ForcedColorsValue;
use super::media_query::{MediaQuery, RestrictorType};
use super::media_query_exp::{
    FeatureForName, MediaFeature, MediaQueryExp, MediaQueryExpValue, MediaQueryOperator,
};
use super::media_query_set::MediaQuerySet;
use super::media_values::MediaValues;
use super::navigation_controls::NavigationControls as NavigationControlsValue;
use super::preferred_color_scheme::PreferredColorScheme;
use super::preferred_contrast::PreferredContrast;
use super::scripting::Scripting as ScriptingValue;
use super::web_preferences::{HoverType, OutputDeviceUpdateAbilityType, PointerType};
use super::window_show_state::WindowShowState;
use crate::css_numeric_literal_value::CSSNumericLiteralValue;
use crate::css_primitive_value::UnitType;
use crate::kleene_value::{KleeneNot, KleeneOr, KleeneValue};
use crate::parser::media_query_parser::MediaQueryFeatureFlags;
use foundation::{AtomicString, LayoutUnit, String};
use style_values::{CSSValueID};
use std::rc::Rc;
use crate::media_query_result::MediaQueryResultFlags;

/// The media query sets the evaluator reads (media_list.h:45-68 MediaQuerySet).
pub type MediaQuerySetValue = MediaQuerySet<CSSNumericLiteralValue>;

// Custom-media cycles are removed by the rule owner before evaluation, as in
// Chromium. Entries retain the translated StyleRuleCustomMedia owners.
pub type CustomMediaRulesMap = std::collections::HashMap<
    AtomicString,
    Rc<crate::style_rule::StyleRuleCustomMedia>,
>;

fn EqualIgnoringAsciiCase(a: &String, b: &String) -> bool {
    fn lower(c: u16) -> u16 {
        if (65..=90).contains(&c) {
            c + 32
        } else {
            c
        }
    }
    a.length() == b.length()
        && (0..a.length()).all(|i| lower(a.CodeUnitAt(i)) == lower(b.CodeUnitAt(i)))
}

/// cpp: media_query_evaluator.h:48-150 (MediaQueryEvaluator).
pub struct MediaQueryEvaluator<'a> {
    media_type_: String,
    media_values_: Option<&'a dyn MediaValues>,
    // RuntimeEnabledFeatures read during evaluation (custom media).
    runtime_: MediaQueryFeatureFlags,
}
// cpp: media_query_evaluator.cc:91-97
fn ApplyRestrictor(restrictor: RestrictorType, value: KleeneValue) -> KleeneValue {
    if restrictor == RestrictorType::kNot {
        KleeneNot(value)
    } else {
        value
    }
}
impl<'a> MediaQueryEvaluator<'a> {
    // cpp: media_query_evaluator.cc:111-112. Type-only evaluator; feature
    // reads require MediaValues and are never requested from it.
    pub fn FromMediaType(media_type: String) -> Self {
        Self {
            media_type_: media_type,
            media_values_: None,
            runtime_: MediaQueryFeatureFlags::default(),
        }
    }
    // cpp: media_query_evaluator.cc:117-118 (MediaQueryEvaluator(const MediaValues*)).
    pub fn new(values: &'a dyn MediaValues) -> Self {
        Self {
            media_type_: String::default(),
            media_values_: Some(values),
            runtime_: MediaQueryFeatureFlags::default(),
        }
    }
    /// A media-type override over real MediaValues: CSSDefaultStyleSheets
    /// builds supplemental UA RuleSets (for example `ua-forced-colors`) with a
    /// dedicated media type while features still read the frame's values.
    pub fn ForMediaType(media_type: String, values: &'a dyn MediaValues) -> Self {
        Self {
            media_type_: media_type,
            media_values_: Some(values),
            runtime_: MediaQueryFeatureFlags::default(),
        }
    }
    /// The runtime feature state read during evaluation (custom media).
    pub fn WithRuntimeFeatures(mut self, runtime: MediaQueryFeatureFlags) -> Self {
        self.runtime_ = runtime;
        self
    }
    pub fn GetDocument(&self) -> Option<&style_contracts::style_document::StyleDocument> {
        self.media_values_.and_then(|values| values.GetDocument())
    }
    pub fn GetMediaValues(&self) -> &'a dyn MediaValues {
        self.media_values_
            .expect("feature evaluator requires MediaValues")
    }
    // cpp: media_query_evaluator.cc:1717-1741. Custom media retain Unknown
    // across disjunctions; the public bool set overload only admits true.
    pub fn EvalCustomMediaSet(
        &self,
        set: &MediaQuerySetValue,
        mut flags: Option<&mut MediaQueryResultFlags>,
        custom_medias: Option<&CustomMediaRulesMap>,
    ) -> KleeneValue {
        if set.QueryVector().is_empty() {
            return KleeneValue::kTrue;
        }
        let mut result = KleeneValue::kFalse;
        for query in set.QueryVector() {
            if result == KleeneValue::kTrue {
                break;
            }
            result = KleeneOr(
                result,
                self.EvalQuery(query, flags.as_deref_mut(), custom_medias),
            );
        }
        result
    }
    // cpp: media_query_evaluator.cc:133-150
    pub fn MediaType(&self) -> String {
        if !self.media_type_.empty() {
            return self.media_type_.clone();
        }
        if let Some(values) = self.media_values_ {
            return values.MediaType();
        }
        String::default()
    }
    pub fn MediaTypeMatch(&self, media_type: &String) -> bool {
        media_type.empty()
            || EqualIgnoringAsciiCase(media_type, &String::from("all"))
            || EqualIgnoringAsciiCase(media_type, &self.MediaType())
    }
    // cpp: media_query_evaluator.cc:152-174
    pub fn EvalQuery(
        &self,
        query: &MediaQuery<CSSNumericLiteralValue>,
        flags: Option<&mut MediaQueryResultFlags>,
        custom_medias: Option<&CustomMediaRulesMap>,
    ) -> KleeneValue {
        if !self.MediaTypeMatch(query.MediaType()) {
            return ApplyRestrictor(query.Restrictor(), KleeneValue::kFalse);
        }
        let Some(node) = query.ExpNode() else {
            return ApplyRestrictor(query.Restrictor(), KleeneValue::kTrue);
        };
        ApplyRestrictor(
            query.Restrictor(),
            self.EvalNode(node, flags, custom_medias),
        )
    }
    // cpp: media_query_evaluator.cc:176-197
    pub fn Eval(&self, set: &MediaQuerySetValue) -> bool {
        self.EvalSet(set, None, None)
    }
    pub fn EvalSet(
        &self,
        set: &MediaQuerySetValue,
        mut flags: Option<&mut MediaQueryResultFlags>,
        custom_medias: Option<&CustomMediaRulesMap>,
    ) -> bool {
        if set.QueryVector().is_empty() {
            return true;
        }
        let mut result = KleeneValue::kFalse;
        for query in set.QueryVector() {
            if result == KleeneValue::kTrue {
                break;
            }
            result = self.EvalQuery(query, flags.as_deref_mut(), custom_medias);
        }
        result == KleeneValue::kTrue
    }
    // cpp: media_query_evaluator.cc:199-230
    pub fn EvalNode(
        &self,
        node: &ConditionalExpNode<CSSNumericLiteralValue>,
        flags: Option<&mut MediaQueryResultFlags>,
        custom_medias: Option<&CustomMediaRulesMap>,
    ) -> KleeneValue {
        struct Handler<'e, 'a> {
            evaluator: &'e MediaQueryEvaluator<'a>,
            flags: Option<&'e mut MediaQueryResultFlags>,
            custom_medias: Option<&'e CustomMediaRulesMap>,
        }
        impl ConditionalExpNodeVisitor<CSSNumericLiteralValue> for Handler<'_, '_> {
            fn EvaluateMediaQueryFeatureExpNode(
                &mut self,
                feature: &MediaQueryExp<CSSNumericLiteralValue>,
            ) -> KleeneValue {
                self.evaluator
                    .EvalFeature(feature, self.flags.as_deref_mut(), self.custom_medias)
            }
        }
        node.Evaluate(&mut Handler {
            evaluator: self,
            flags,
            custom_medias,
        })
    }
    // cpp: media_query_evaluator.cc:232-250; the two source collections share this traversal.
    pub fn DidResultsChange<'b>(
        &self,
        results: impl IntoIterator<Item = (&'b MediaQuerySetValue, bool)>,
    ) -> bool {
        results
            .into_iter()
            .any(|(queries, result)| result != self.Eval(queries))
    }
    // cpp: media_query_evaluator.cc:1626-1715 (Eval(const MediaQueryExp&)).
    pub fn EvalFeature(
        &self,
        feature: &MediaQueryExp<CSSNumericLiteralValue>,
        flags: Option<&mut MediaQueryResultFlags>,
        custom_medias: Option<&CustomMediaRulesMap>,
    ) -> KleeneValue {
        let v = self.GetMediaValues();
        assert!(v.HasValues());
        if (feature.IsWidthDependent() && v.Width().is_none())
            || (feature.IsHeightDependent() && v.Height().is_none())
            || (feature.IsInlineSizeDependent() && v.InlineSize().is_none())
            || (feature.IsBlockSizeDependent() && v.BlockSize().is_none())
        {
            return KleeneValue::kUnknown;
        }
        // cpp: media_query_evaluator.cc:1662-1674,1717-1741.
        if self.runtime_.custom_media
            && feature.IsCustomMedia()
            && feature.MediaFeature().length() >= 3
            && feature.MediaFeature().at(0) == 45
            && feature.MediaFeature().at(1) == 45
        {
            let Some(rule) = custom_medias.and_then(|rules| rules.get(feature.MediaFeature()))
            else {
                return KleeneValue::kUnknown;
            };
            if rule.IsBooleanValue() {
                return if rule.GetBooleanValue() {
                    KleeneValue::kTrue
                } else {
                    KleeneValue::kFalse
                };
            }
            let evaluator = MediaQueryEvaluator::new(v).WithRuntimeFeatures(self.runtime_);
            return evaluator.EvalCustomMediaSet(rule.GetMediaQueryValue(), flags, custom_medias);
        }
        if feature.IsCustomMedia() {
            return KleeneValue::kUnknown;
        }
        let Some((kind, prefix)) = FeatureForName(feature.MediaFeature()) else {
            return KleeneValue::kFalse;
        };
        if matches!(
            kind,
            MediaFeature::Stuck | MediaFeature::Snapped | MediaFeature::Scrollable | MediaFeature::Scrolled
        ) && !v.HasScrollState()
        {
            return KleeneValue::kUnknown;
        }
        let bounds = feature.Bounds();
        let mut result = true;
        if !bounds.IsRange() || bounds.right.IsValid() {
            result &= EvalLiteral(
                kind,
                &bounds.right.value,
                if prefix != MediaQueryOperator::kNone {
                    prefix
                } else {
                    bounds.right.op
                },
                v,
            );
        }
        if bounds.left.IsValid() {
            result &= EvalLiteral(kind, &bounds.left.value, ReverseOperator(bounds.left.op), v);
        }
        if let Some(flags) = flags {
            flags.is_viewport_dependent |= feature.IsViewportDependent();
            flags.is_device_dependent |= feature.IsDeviceDependent();
            flags.unit_flags |= feature.GetUnitFlags();
        }
        if result {
            KleeneValue::kTrue
        } else {
            KleeneValue::kFalse
        }
    }
}
fn ResolveNumeric(
    value: &CSSNumericLiteralValue,
    values: &dyn MediaValues,
) -> Option<CSSNumericLiteralValue> {
    value
        .Resolve(&mut |number, unit| Ok(values.ComputeLength(number, unit)))
        .ok()
}
fn EvalLiteral(
    kind: MediaFeature,
    value: &MediaQueryExpValue<CSSNumericLiteralValue>,
    op: MediaQueryOperator,
    v: &dyn MediaValues,
) -> bool {
    use CSSValueID::*;
    use MediaFeature::*;
    let id = match value {
        MediaQueryExpValue::Id(id) => Some(*id),
        _ => None,
    };
    let resolved = match value {
        MediaQueryExpValue::Value(value) => ResolveNumeric(value, v),
        _ => None,
    };
    let number = resolved
        .as_ref()
        .filter(|value| value.IsNumber())
        .map(|value| value.DoubleValue());
    let boolean = !value.IsValid();
    let print = v.MediaType().Utf8().eq_ignore_ascii_case("print");
    match kind {
        Width | Height | InlineSize | BlockSize | DeviceWidth | DeviceHeight => {
            let actual = match kind {
                Width => v.Width().unwrap(),
                Height => v.Height().unwrap(),
                InlineSize => v.InlineSize().unwrap(),
                BlockSize => v.BlockSize().unwrap(),
                DeviceWidth => v.DeviceWidth() as f64,
                _ => v.DeviceHeight() as f64,
            };
            if boolean {
                return if matches!(kind, DeviceWidth | DeviceHeight) {
                    true
                } else {
                    actual != 0.0
                };
            }
            match resolved.as_ref() {
                Some(value) if value.IsLength() => CompareDoubleValue(
                    actual,
                    v.ComputeLength(value.DoubleValue(), value.GetType()),
                    op,
                ),
                Some(value) if value.IsNumber() => {
                    let query = value.DoubleValue() as i32;
                    (!v.StrictMode() || query == 0) && CompareDoubleValue(actual, query as f64, op)
                }
                _ => false,
            }
        }
        AspectRatio | DeviceAspectRatio => {
            if boolean {
                return true;
            }
            let (width, height) = if kind == AspectRatio {
                (v.Width().unwrap() as i32, v.Height().unwrap() as i32)
            } else {
                (v.DeviceWidth(), v.DeviceHeight())
            };
            match value {
                MediaQueryExpValue::Ratio(ratio) => {
                    let Some(numerator) = ResolveNumeric(&ratio.0, v) else {
                        return false;
                    };
                    let Some(denominator) = ResolveNumeric(&ratio.1, v) else {
                        return false;
                    };
                    CompareDoubleValue(
                        width as f64 * denominator.DoubleValue(),
                        height as f64
                            * if numerator.IsLength() {
                                v.ComputeLength(numerator.DoubleValue(), numerator.GetType())
                            } else if numerator.IsResolution() {
                                numerator.ComputeDotsPerPixel()
                            } else {
                                numerator.DoubleValue()
                            },
                        op,
                    )
                }
                _ => false,
            }
        }
        Orientation => {
            if let Some(id) = id {
                if v.Width().unwrap() > v.Height().unwrap() {
                    id == kLandscape
                } else {
                    id == kPortrait
                }
            } else {
                v.Width().unwrap() >= 0.0 && v.Height().unwrap() >= 0.0
            }
        }
        Resolution | DevicePixelRatio => {
            let actual = if print {
                300.0_f32 / 96.0
            } else if v.MediaType().Utf8().eq_ignore_ascii_case("screen") {
                v.DevicePixelRatio()
            } else {
                0.0
            };
            if boolean {
                return actual != 0.0;
            }
            match resolved.as_ref() {
                Some(value) if kind == DevicePixelRatio && value.IsNumber() => {
                    CompareValue(actual, value.DoubleValue() as f32, op)
                }
                Some(value) if kind == Resolution && value.IsResolution() => {
                    let query = value.ComputeDotsPerPixel() as f32;
                    if value.GetType() == UnitType::kDotsPerCentimeter {
                        CompareValue(
                            (0.5 + 100.0 * actual).floor() / 100.0,
                            (0.5 + 100.0 * query).floor() / 100.0,
                            op,
                        )
                    } else {
                        CompareValue(actual, query, op)
                    }
                }
                _ => false,
            }
        }
        Color | ColorIndex | Monochrome | Transform3d => {
            let actual = match kind {
                Color => v.ColorBitsPerComponent(),
                ColorIndex => 0,
                Monochrome => v.MonochromeBitsPerComponent(),
                _ => i32::from(v.ThreeDEnabled()),
            };
            if boolean {
                actual != 0
            } else {
                number.is_some_and(|query| CompareValue(actual, (query as f32) as i32, op))
            }
        }
        Grid => number.is_some_and(|query| CompareValue((query as f32) as i32, 0, op)),
        Hover => HoverMediaFeatureEval(value, op, v),
        AnyHover => AnyHoverMediaFeatureEval(value, op, v),
        Pointer => PointerMediaFeatureEval(value, op, v),
        AnyPointer => AnyPointerMediaFeatureEval(value, op, v),
        ColorGamut => ColorGamutMediaFeatureEval(value, op, v),
        PrefersColorScheme => PrefersColorSchemeMediaFeatureEval(value, op, v),
        PrefersContrast => PrefersContrastMediaFeatureEval(value, op, v),
        ReducedMotion => PrefersReducedMotionMediaFeatureEval(value, op, v),
        ReducedData => PrefersReducedDataMediaFeatureEval(value, op, v),
        ReducedTransparency => PrefersReducedTransparencyMediaFeatureEval(value, op, v),
        ForcedColors => ForcedColorsMediaFeatureEval(value, op, v),
        NavigationControls => NavigationControlsMediaFeatureEval(value, op, v),
        Scan => {
            v.MediaType().Utf8().eq_ignore_ascii_case("tv") && (boolean || id == Some(kProgressive))
        }
        DynamicRange | VideoDynamicRange => {
            id == Some(kStandard) || id == Some(kHigh) && v.DeviceSupportsHDR()
        }
        Stuck => StuckMediaFeatureEval(value, op, v),
        Snapped => SnappedMediaFeatureEval(value, op, v),
        Scrollable => ScrollableMediaFeatureEval(value, op, v),
        Scrolled => ScrolledMediaFeatureEval(value, op, v),
        DisplayMode => {
            boolean
                || id.is_some_and(|id| {
                    v.DisplayMode()
                        == match id {
                            kFullscreen => DisplayModeValue::kFullscreen,
                            kUnframed => DisplayModeValue::kUnframed,
                            kStandalone => DisplayModeValue::kStandalone,
                            kMinimalUi => DisplayModeValue::kMinimalUi,
                            kWindowControlsOverlay => DisplayModeValue::kWindowControlsOverlay,
                            kBrowser => DisplayModeValue::kBrowser,
                            kTabbed => DisplayModeValue::kTabbed,
                            kPictureInPicture => DisplayModeValue::kPictureInPicture,
                            _ => unreachable!(),
                        }
                })
        }
        DisplayState => {
            boolean
                || match id {
                    Some(kFullscreen) => v.WindowShowState() == WindowShowState::kFullscreen,
                    Some(kMaximized) => v.WindowShowState() == WindowShowState::kMaximized,
                    Some(kMinimized) => v.WindowShowState() == WindowShowState::kMinimized,
                    Some(kNormal) => matches!(
                        v.WindowShowState(),
                        WindowShowState::kDefault
                            | WindowShowState::kInactive
                            | WindowShowState::kNormal
                    ),
                    _ => false,
                }
        }
        Resizable => boolean || id == Some(if v.Resizable() { kTrue } else { kFalse }),
        HorizontalSegments | VerticalSegments => {
            boolean
                || number.is_some_and(|query| {
                    CompareValue(
                        if kind == HorizontalSegments {
                            v.GetHorizontalViewportSegments()
                        } else {
                            v.GetVerticalViewportSegments()
                        },
                        query as i32,
                        op,
                    )
                })
        }
        OverflowInline => {
            if boolean {
                !print
            } else {
                if print {
                    id == Some(kNone)
                } else {
                    id == Some(kScroll)
                }
            }
        }
        OverflowBlock => boolean || !print && id == Some(kScroll) || print && id == Some(kPaged),
        Update => {
            if boolean {
                !print
            } else {
                match id {
                    Some(kNone) => print,
                    Some(kFast) => {
                        !print
                            && v.OutputDeviceUpdateAbilityType()
                                == OutputDeviceUpdateAbilityType::kFastType
                    }
                    Some(kSlow) => {
                        !print
                            && v.OutputDeviceUpdateAbilityType()
                                == OutputDeviceUpdateAbilityType::kSlowType
                    }
                    _ => false,
                }
            }
        }
        DevicePosture => {
            boolean
                || id
                    == Some(if v.GetDevicePosture() == DevicePostureType::kFolded {
                        kFolded
                    } else {
                        kContinuous
                    })
        }
        Scripting => {
            if boolean {
                v.GetScripting() == ScriptingValue::kEnabled
            } else {
                id == Some(match v.GetScripting() {
                    ScriptingValue::kNone => kNone,
                    ScriptingValue::kInitialOnly => kInitialOnly,
                    ScriptingValue::kEnabled => kEnabled,
                })
            }
        }
        InvertedColors => {
            if boolean {
                v.InvertedColors()
            } else {
                id == Some(if v.InvertedColors() { kInverted } else { kNone })
            }
        }
        OriginTrial => OriginTrialTestMediaFeatureEval(value, op, v),
    }
}


// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:253-265
pub const fn HandleNegativeMediaFeatureValue(op: MediaQueryOperator) -> bool {
    matches!(op, MediaQueryOperator::kGt | MediaQueryOperator::kGe)
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:267-286
pub fn CompareValue<T: Copy + PartialOrd + From<u8>>(
    actual_value: T,
    query_value: T,
    op: MediaQueryOperator,
) -> bool {
    if query_value < T::from(0) {
        return HandleNegativeMediaFeatureValue(op);
    }
    match op {
        MediaQueryOperator::kGe => actual_value >= query_value,
        MediaQueryOperator::kLe => actual_value <= query_value,
        MediaQueryOperator::kEq | MediaQueryOperator::kNone => actual_value == query_value,
        MediaQueryOperator::kLt => actual_value < query_value,
        MediaQueryOperator::kGt => actual_value > query_value,
    }
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:288-309
pub fn CompareDoubleValue(actual_value: f64, query_value: f64, op: MediaQueryOperator) -> bool {
    if query_value < 0.0 {
        return HandleNegativeMediaFeatureValue(op);
    }
    let precision = f64::from(LayoutUnit::Epsilon());
    match op {
        MediaQueryOperator::kGe => actual_value >= query_value - precision,
        MediaQueryOperator::kLe => actual_value <= query_value + precision,
        MediaQueryOperator::kEq | MediaQueryOperator::kNone => {
            (actual_value - query_value).abs() <= precision
        }
        MediaQueryOperator::kLt => actual_value < query_value,
        MediaQueryOperator::kGt => actual_value > query_value,
    }
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1608-1624
pub const fn ReverseOperator(op: MediaQueryOperator) -> MediaQueryOperator {
    match op {
        MediaQueryOperator::kNone | MediaQueryOperator::kEq => op,
        MediaQueryOperator::kLt => MediaQueryOperator::kGt,
        MediaQueryOperator::kLe => MediaQueryOperator::kGe,
        MediaQueryOperator::kGt => MediaQueryOperator::kLt,
        MediaQueryOperator::kGe => MediaQueryOperator::kLe,
    }
}

// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:930-946
pub fn HoverMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let hover = media_values.PrimaryHoverType();
    if !value.IsValid() {
        return hover != HoverType::kHoverNone;
    }
    if !value.IsId() {
        return false;
    }
    (hover == HoverType::kHoverNone && value.Id() == CSSValueID::kNone)
        || (hover == HoverType::kHoverHoverType && value.Id() == CSSValueID::kHover)
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:948-970
pub fn AnyHoverMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let available_hover_types = media_values.AvailableHoverTypes();
    if !value.IsValid() {
        return available_hover_types & !(HoverType::kHoverNone as i32) != 0;
    }
    if !value.IsId() {
        return false;
    }
    match value.Id() {
        CSSValueID::kNone => available_hover_types & HoverType::kHoverNone as i32 != 0,
        CSSValueID::kHover => available_hover_types & HoverType::kHoverHoverType as i32 != 0,
        _ => unreachable!("invalid any-hover identifier"),
    }
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:972-979
pub fn OriginTrialTestMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    _media_values: &(impl MediaValues + ?Sized),
) -> bool {
    debug_assert!(!value.IsValid());
    true
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:981-1000
pub fn PointerMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let pointer = media_values.PrimaryPointerType();
    if !value.IsValid() {
        return pointer != PointerType::kPointerNone;
    }
    if !value.IsId() {
        return false;
    }
    (pointer == PointerType::kPointerNone && value.Id() == CSSValueID::kNone)
        || (pointer == PointerType::kPointerCoarseType && value.Id() == CSSValueID::kCoarse)
        || (pointer == PointerType::kPointerFineType && value.Id() == CSSValueID::kFine)
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1010-1021
// Omitted source lines 1006-1007: UseCounter telemetry.
pub fn PrefersReducedMotionMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    if !value.IsValid() {
        return media_values.PrefersReducedMotion();
    }
    if !value.IsId() {
        return false;
    }
    (value.Id() == CSSValueID::kNoPreference) ^ media_values.PrefersReducedMotion()
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1030-1040
// Omitted source lines 1027-1028: UseCounter telemetry.
pub fn PrefersReducedDataMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    if !value.IsValid() {
        return media_values.PrefersReducedData();
    }
    if !value.IsId() {
        return false;
    }
    (value.Id() == CSSValueID::kNoPreference) ^ media_values.PrefersReducedData()
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1049-1059
// Omitted source lines 1046-1047: UseCounter telemetry.
pub fn PrefersReducedTransparencyMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    if !value.IsValid() {
        return media_values.PrefersReducedTransparency();
    }
    if !value.IsId() {
        return false;
    }
    (value.Id() == CSSValueID::kNoPreference) ^ media_values.PrefersReducedTransparency()
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1061-1086
pub fn AnyPointerMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let available_pointers = media_values.AvailablePointerTypes();
    if !value.IsValid() {
        return available_pointers & !(PointerType::kPointerNone as i32) != 0;
    }
    if !value.IsId() {
        return false;
    }
    match value.Id() {
        CSSValueID::kCoarse => available_pointers & PointerType::kPointerCoarseType as i32 != 0,
        CSSValueID::kFine => available_pointers & PointerType::kPointerFineType as i32 != 0,
        CSSValueID::kNone => available_pointers & PointerType::kPointerNone as i32 != 0,
        _ => unreachable!("invalid any-pointer identifier"),
    }
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1111-1141
pub fn ColorGamutMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    if !value.IsValid() {
        return true;
    }
    if !value.IsId() {
        return false;
    }
    debug_assert!(matches!(
        value.Id(),
        CSSValueID::kSRGB | CSSValueID::kP3 | CSSValueID::kRec2020
    ));
    match media_values.ColorGamut() {
        ColorSpaceGamut::SRGB => value.Id() == CSSValueID::kSRGB,
        ColorSpaceGamut::P3 => value.Id() == CSSValueID::kSRGB || value.Id() == CSSValueID::kP3,
        ColorSpaceGamut::BT2020 => {
            value.Id() == CSSValueID::kSRGB
                || value.Id() == CSSValueID::kP3
                || value.Id() == CSSValueID::kRec2020
        }
    }
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1150-1164
// Omitted source lines 1147-1148: UseCounter telemetry.
pub fn PrefersColorSchemeMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let preferred_scheme = media_values.GetPreferredColorScheme();
    if !value.IsValid() {
        return true;
    }
    if !value.IsId() {
        return false;
    }
    (preferred_scheme == PreferredColorScheme::kDark && value.Id() == CSSValueID::kDark)
        || (preferred_scheme == PreferredColorScheme::kLight && value.Id() == CSSValueID::kLight)
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1172-1195
// Omitted source lines 1169-1170: UseCounter telemetry.
pub fn PrefersContrastMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let preferred_contrast = media_values.GetPreferredContrast();
    if !value.IsValid() {
        return preferred_contrast != PreferredContrast::kNoPreference;
    }
    if !value.IsId() {
        return false;
    }
    match value.Id() {
        CSSValueID::kMore => preferred_contrast == PreferredContrast::kMore,
        CSSValueID::kLess => preferred_contrast == PreferredContrast::kLess,
        CSSValueID::kNoPreference => preferred_contrast == PreferredContrast::kNoPreference,
        CSSValueID::kCustom => preferred_contrast == PreferredContrast::kCustom,
        _ => unreachable!("invalid preferred-contrast identifier"),
    }
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1203-1218
// Omitted source lines 1200-1201: UseCounter telemetry.
pub fn ForcedColorsMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let forced_colors = media_values.GetForcedColors();
    if !value.IsValid() {
        return forced_colors != ForcedColorsValue::kNone;
    }
    if !value.IsId() {
        return false;
    }
    (forced_colors == ForcedColorsValue::kNone && value.Id() == CSSValueID::kNone)
        || (forced_colors != ForcedColorsValue::kNone && value.Id() == CSSValueID::kActive)
}
// cpp: third_party/blink/renderer/core/css/media_query_evaluator.cc:1220-1239
pub fn NavigationControlsMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    media_values: &(impl MediaValues + ?Sized),
) -> bool {
    let navigation_controls = media_values.GetNavigationControls();
    if !value.IsValid() {
        return navigation_controls != NavigationControlsValue::kNone;
    }
    if !value.IsId() {
        return false;
    }
    (navigation_controls == NavigationControlsValue::kNone && value.Id() == CSSValueID::kNone)
        || (navigation_controls == NavigationControlsValue::kBackButton
            && value.Id() == CSSValueID::kBackButton)
}

// cpp: media_query_evaluator.cc:1386-1523.
pub fn StuckMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    values: &(impl MediaValues + ?Sized),
) -> bool {
    use super::container_state::{
        ContainerStuckLogical as Logical, ContainerStuckPhysical as Physical,
    };
    use CSSValueID::*;
    if !value.IsValid() {
        return values.Stuck();
    }
    match value.Id() {
        kNone => {
            values.StuckHorizontal() == Physical::kNo && values.StuckVertical() == Physical::kNo
        }
        kTop => values.StuckVertical() == Physical::kTop,
        kLeft => values.StuckHorizontal() == Physical::kLeft,
        kBottom => values.StuckVertical() == Physical::kBottom,
        kRight => values.StuckHorizontal() == Physical::kRight,
        kBlockStart => values.StuckBlock() == Logical::kStart,
        kBlockEnd => values.StuckBlock() == Logical::kEnd,
        kInlineStart => values.StuckInline() == Logical::kStart,
        kInlineEnd => values.StuckInline() == Logical::kEnd,
        _ => unreachable!("invalid stuck identifier"),
    }
}
pub fn SnappedMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    values: &(impl MediaValues + ?Sized),
) -> bool {
    use CSSValueID::*;
    if !value.IsValid() {
        return values.Snapped();
    }
    match value.Id() {
        kNone => !values.Snapped(),
        kX => values.SnappedX(),
        kY => values.SnappedY(),
        kBlock => values.SnappedBlock(),
        kInline => values.SnappedInline(),
        kBoth => values.SnappedX() && values.SnappedY(),
        _ => unreachable!("invalid snapped identifier"),
    }
}
pub fn ScrollableMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    values: &(impl MediaValues + ?Sized),
) -> bool {
    use super::container_state::ContainerScrollable;
    use CSSValueID::*;
    if !value.IsValid() {
        return values.Scrollable();
    }
    let start = ContainerScrollable::kStart as u32;
    let end = ContainerScrollable::kEnd as u32;
    match value.Id() {
        kNone => !values.Scrollable(),
        kTop => values.ScrollableVertical() & start != 0,
        kLeft => values.ScrollableHorizontal() & start != 0,
        kBottom => values.ScrollableVertical() & end != 0,
        kRight => values.ScrollableHorizontal() & end != 0,
        kBlockStart => values.ScrollableBlock() & start != 0,
        kBlockEnd => values.ScrollableBlock() & end != 0,
        kInlineStart => values.ScrollableInline() & start != 0,
        kInlineEnd => values.ScrollableInline() & end != 0,
        kX => values.ScrollableHorizontal() != 0,
        kY => values.ScrollableVertical() != 0,
        kBlock => values.ScrollableBlock() != 0,
        kInline => values.ScrollableInline() != 0,
        _ => unreachable!("invalid scrollable identifier"),
    }
}
pub fn ScrolledMediaFeatureEval<V>(
    value: &MediaQueryExpValue<V>,
    _op: MediaQueryOperator,
    values: &(impl MediaValues + ?Sized),
) -> bool {
    use super::container_state::ContainerScrolled;
    use CSSValueID::*;
    if !value.IsValid() {
        return values.Scrolled();
    }
    match value.Id() {
        kNone => !values.Scrolled(),
        kTop => values.ScrolledVertical() == ContainerScrolled::kStart,
        kLeft => values.ScrolledHorizontal() == ContainerScrolled::kStart,
        kBottom => values.ScrolledVertical() == ContainerScrolled::kEnd,
        kRight => values.ScrolledHorizontal() == ContainerScrolled::kEnd,
        kBlockStart => values.ScrolledBlock() == ContainerScrolled::kStart,
        kBlockEnd => values.ScrolledBlock() == ContainerScrolled::kEnd,
        kInlineStart => values.ScrolledInline() == ContainerScrolled::kStart,
        kInlineEnd => values.ScrolledInline() == ContainerScrolled::kEnd,
        kX => values.ScrolledHorizontal() != ContainerScrolled::kNone,
        kY => values.ScrolledVertical() != ContainerScrolled::kNone,
        kBlock => values.ScrolledBlock() != ContainerScrolled::kNone,
        kInline => values.ScrolledInline() != ContainerScrolled::kNone,
        _ => unreachable!("invalid scrolled identifier"),
    }
}

// cpp: media_query_evaluator.cc:83-88,1928-1962. Numeric coercion belongs to
// StyleCascade; this comparison receives its already resolved literal values.
pub fn EvalStyleRangeValues(
    reference: &crate::css_values::Value,
    query: &crate::css_values::Value,
    op: MediaQueryOperator,
    reverse_op: bool,
) -> KleeneValue {
    use crate::css_value::CSSValuePayload;
    match (reference.Payload(), query.Payload()) {
        (
            CSSValuePayload::kNumericLiteralClass(reference),
            CSSValuePayload::kNumericLiteralClass(query),
        ) => EvalStyleRange(reference, query, op, reverse_op),
        _ => KleeneValue::kFalse,
    }
}
pub fn EvalStyleRange(
    reference: &crate::css_numeric_literal_value::CSSNumericLiteralValue,
    query: &crate::css_numeric_literal_value::CSSNumericLiteralValue,
    mut op: MediaQueryOperator,
    reverse_op: bool,
) -> KleeneValue {
    use crate::css_numeric_literal_value::CSSNumericLiteralValue;
    use crate::css_primitive_value::UnitType::*;
    let mut reference = reference.clone();
    let mut query = query.clone();
    if reference.IsNumber() && reference.DoubleValue() == 0.0 && query.IsLength() {
        reference = CSSNumericLiteralValue::Create(0.0, query.GetType());
    }
    if query.IsNumber() && query.DoubleValue() == 0.0 && reference.IsLength() {
        query = CSSNumericLiteralValue::Create(0.0, reference.GetType());
    }
    let percentage = |v: &CSSNumericLiteralValue| v.GetType() == kPercentage;
    let angle = |v: &CSSNumericLiteralValue| {
        matches!(v.GetType(), kDegrees | kRadians | kGradians | kTurns)
    };
    let time = |v: &CSSNumericLiteralValue| matches!(v.GetType(), kMilliseconds | kSeconds);
    let types_match = reference.IsNumber() && query.IsNumber()
        || percentage(&reference) && percentage(&query)
        || reference.IsLength() && query.IsLength()
        || angle(&reference) && angle(&query)
        || time(&reference) && time(&query)
        || reference.IsResolution() && query.IsResolution();
    if !types_match {
        return KleeneValue::kFalse;
    }
    if reverse_op {
        op = ReverseOperator(op);
    }
    if CompareDoubleValue(reference.DoubleValue(), query.DoubleValue(), op) {
        KleeneValue::kTrue
    } else {
        KleeneValue::kFalse
    }
}
#[cfg(test)]
mod tests {
    use super::super::conditional_exp_node::ConditionalExpNode;
    use super::super::forced_colors::ForcedColors;
    use super::super::media_query_exp::MediaQueryOperator;
    use super::super::media_query_exp::{MediaQueryExp, MediaQueryExpValue};
    use super::super::media_values::MediaValues;
    use super::super::media_values::{
        CSSValueIDToForcedColors, CSSValueIDToPreferredColorScheme, CSSValueIDToPreferredContrast,
    };
    use super::super::media_values_cached::{MediaValuesCached, MediaValuesCachedData};
    use super::super::preferred_color_scheme::PreferredColorScheme;
    use super::super::preferred_contrast::PreferredContrast;
    use super::super::web_preferences::PointerType;
    use super::*;
    use crate::kleene_value::KleeneValue;
    use foundation::{LayoutUnit, String};
use style_values::{CSSValueID};
    #[test]
    fn negative_query_rules_precision_and_nan_match_source() {
        use MediaQueryOperator::*;
        for op in [kNone, kEq, kLt, kLe, kGt, kGe] {
            assert_eq!(CompareValue(-20_i32, -10_i32, op), matches!(op, kGt | kGe));
            assert_eq!(
                CompareDoubleValue(-20.0, -10.0, op),
                matches!(op, kGt | kGe)
            );
            assert!(!CompareDoubleValue(f64::NAN, 10.0, op));
            assert!(!CompareDoubleValue(10.0, f64::NAN, op));
            assert_eq!(ReverseOperator(ReverseOperator(op)), op);
        }
        let epsilon = f64::from(LayoutUnit::Epsilon());
        assert!(CompareDoubleValue(10.0, 10.0 + epsilon, kEq));
        assert!(!CompareDoubleValue(10.0, 10.0 + epsilon * 2.0, kEq));
        assert!(CompareDoubleValue(10.0, 10.0 + epsilon, kGe));
        assert!(CompareDoubleValue(10.0, 10.0 - epsilon, kLe));
        assert!(CompareDoubleValue(10.0, 10.0 + epsilon / 2.0, kLt));
        assert!(!CompareDoubleValue(f64::INFINITY, f64::INFINITY, kEq));
        assert!(CompareValue(f64::INFINITY, f64::INFINITY, kEq));
    }
    #[test]
    fn color_scheme_boolean_and_identifier_queries_match_source() {
        let boolean = MediaQueryExpValue::<f64>::default();
        let numeric = MediaQueryExpValue::FromValue(std::rc::Rc::new_in(1.0, Default::default()));
        let ratio = MediaQueryExpValue::FromRatio(
            std::rc::Rc::new_in(1.0, Default::default()),
            std::rc::Rc::new_in(1.0, Default::default()),
        );
        for scheme in [PreferredColorScheme::kDark, PreferredColorScheme::kLight] {
            let values = MediaValuesCached::new(&MediaValuesCachedData {
                preferred_color_scheme: scheme,
                ..Default::default()
            });
            assert!(PrefersColorSchemeMediaFeatureEval(
                &boolean,
                MediaQueryOperator::kNone,
                &values
            ));
            assert!(!PrefersColorSchemeMediaFeatureEval(
                &numeric,
                MediaQueryOperator::kNone,
                &values
            ));
            assert!(!PrefersColorSchemeMediaFeatureEval(
                &ratio,
                MediaQueryOperator::kNone,
                &values
            ));
            for id in [
                CSSValueID::kDark,
                CSSValueID::kLight,
                CSSValueID::kInvalid,
                CSSValueID::kNone,
            ] {
                let value = MediaQueryExpValue::<f64>::FromId(id);
                assert_eq!(
                    PrefersColorSchemeMediaFeatureEval(&value, MediaQueryOperator::kNone, &values),
                    (scheme == PreferredColorScheme::kDark && id == CSSValueID::kDark)
                        || (scheme == PreferredColorScheme::kLight && id == CSSValueID::kLight)
                );
            }
        }
        assert_eq!(PreferredColorScheme::kDark as i32, 0);
        assert_eq!(PreferredColorScheme::kLight as i32, 1);
        assert_eq!(
            CSSValueIDToPreferredColorScheme(CSSValueID::kLight),
            PreferredColorScheme::kLight
        );
        assert_eq!(
            CSSValueIDToPreferredContrast(CSSValueID::kCustom),
            PreferredContrast::kCustom
        );
        assert_eq!(
            CSSValueIDToForcedColors(CSSValueID::kActive),
            ForcedColors::kActive
        );
    }
    #[test]
    fn boolean_context_and_capability_masks_match_source() {
        let boolean = MediaQueryExpValue::<f64>::default();
        let values = MediaValuesCached::default();
        assert!(!PrefersContrastMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(!ForcedColorsMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(!PointerMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(!AnyPointerMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(!HoverMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(!AnyHoverMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        let values = MediaValuesCached::new(&MediaValuesCachedData {
            preferred_contrast: PreferredContrast::kMore,
            forced_colors: ForcedColors::kActive,
            prefers_reduced_motion: true,
            primary_pointer_type: PointerType::kPointerFineType,
            available_pointer_types: 1 | 2 | 4,
            available_hover_types: 1 | 2,
            ..Default::default()
        });
        assert!(PrefersContrastMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(ForcedColorsMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        assert!(PrefersReducedMotionMediaFeatureEval(
            &boolean,
            MediaQueryOperator::kNone,
            &values
        ));
        let no_preference = MediaQueryExpValue::<f64>::FromId(CSSValueID::kNoPreference);
        assert!(!PrefersReducedMotionMediaFeatureEval(
            &no_preference,
            MediaQueryOperator::kNone,
            &values
        ));
        for id in [CSSValueID::kNone, CSSValueID::kCoarse, CSSValueID::kFine] {
            assert!(AnyPointerMediaFeatureEval(
                &MediaQueryExpValue::<f64>::FromId(id),
                MediaQueryOperator::kNone,
                &values
            ));
        }
        for id in [CSSValueID::kNone, CSSValueID::kHover] {
            assert!(AnyHoverMediaFeatureEval(
                &MediaQueryExpValue::<f64>::FromId(id),
                MediaQueryOperator::kNone,
                &values
            ));
        }
    }
    struct ContainerValues {
        cached: MediaValuesCached,
        width: Option<f64>,
    }
    impl MediaValues for ContainerValues {
        fn GetDocument(&self) -> Option<&style_contracts::style_document::StyleDocument> {
            None
        }
        fn DeviceWidth(&self) -> i32 {
            self.cached.DeviceWidth()
        }
        fn DeviceHeight(&self) -> i32 {
            self.cached.DeviceHeight()
        }
        fn DevicePixelRatio(&self) -> f32 {
            self.cached.DevicePixelRatio()
        }
        fn DeviceSupportsHDR(&self) -> bool {
            self.cached.DeviceSupportsHDR()
        }
        fn ColorBitsPerComponent(&self) -> i32 {
            self.cached.ColorBitsPerComponent()
        }
        fn MonochromeBitsPerComponent(&self) -> i32 {
            self.cached.MonochromeBitsPerComponent()
        }
        fn InvertedColors(&self) -> bool {
            self.cached.InvertedColors()
        }
        fn PrimaryPointerType(&self) -> super::super::web_preferences::PointerType {
            self.cached.PrimaryPointerType()
        }
        fn AvailablePointerTypes(&self) -> i32 {
            self.cached.AvailablePointerTypes()
        }
        fn PrimaryHoverType(&self) -> super::super::web_preferences::HoverType {
            self.cached.PrimaryHoverType()
        }
        fn OutputDeviceUpdateAbilityType(
            &self,
        ) -> super::super::web_preferences::OutputDeviceUpdateAbilityType {
            self.cached.OutputDeviceUpdateAbilityType()
        }
        fn AvailableHoverTypes(&self) -> i32 {
            self.cached.AvailableHoverTypes()
        }
        fn ThreeDEnabled(&self) -> bool {
            self.cached.ThreeDEnabled()
        }
        fn MediaType(&self) -> foundation::String {
            self.cached.MediaType()
        }
        fn DisplayMode(&self) -> super::super::display_mode::DisplayMode {
            self.cached.DisplayMode()
        }
        fn WindowShowState(&self) -> super::super::window_show_state::WindowShowState {
            self.cached.WindowShowState()
        }
        fn Resizable(&self) -> bool {
            self.cached.Resizable()
        }
        fn StrictMode(&self) -> bool {
            self.cached.StrictMode()
        }
        fn HasValues(&self) -> bool {
            self.cached.HasValues()
        }
        fn ColorGamut(&self) -> super::super::color_space_gamut::ColorSpaceGamut {
            self.cached.ColorGamut()
        }
        fn GetPreferredColorScheme(
            &self,
        ) -> super::super::preferred_color_scheme::PreferredColorScheme {
            self.cached.GetPreferredColorScheme()
        }
        fn GetPreferredContrast(&self) -> super::super::preferred_contrast::PreferredContrast {
            self.cached.GetPreferredContrast()
        }
        fn PrefersReducedMotion(&self) -> bool {
            self.cached.PrefersReducedMotion()
        }
        fn PrefersReducedData(&self) -> bool {
            self.cached.PrefersReducedData()
        }
        fn PrefersReducedTransparency(&self) -> bool {
            self.cached.PrefersReducedTransparency()
        }
        fn GetForcedColors(&self) -> super::super::forced_colors::ForcedColors {
            self.cached.GetForcedColors()
        }
        fn GetNavigationControls(&self) -> super::super::navigation_controls::NavigationControls {
            self.cached.GetNavigationControls()
        }
        fn GetHorizontalViewportSegments(&self) -> i32 {
            self.cached.GetHorizontalViewportSegments()
        }
        fn GetVerticalViewportSegments(&self) -> i32 {
            self.cached.GetVerticalViewportSegments()
        }
        fn GetDevicePosture(&self) -> super::super::device_posture_provider::DevicePostureType {
            self.cached.GetDevicePosture()
        }
        fn GetScripting(&self) -> super::super::scripting::Scripting {
            self.cached.GetScripting()
        }
        fn ViewportWidth(&self) -> f64 {
            self.cached.ViewportWidth()
        }
        fn ViewportHeight(&self) -> f64 {
            self.cached.ViewportHeight()
        }
        fn ComputeLength(&self, value: f64, unit: crate::css_primitive_value::UnitType) -> f64 {
            MediaValues::ComputeLength(&self.cached, value, unit)
        }
        fn GetWritingMode(&self) -> foundation::WritingMode {
            foundation::WritingMode::kVerticalRl
        }
        fn Width(&self) -> Option<f64> {
            self.width
        }
        fn Height(&self) -> Option<f64> {
            Some(80.0)
        }
        fn StuckHorizontal(&self) -> super::super::container_state::ContainerStuckPhysical {
            super::super::container_state::ContainerStuckPhysical::kRight
        }
        fn StuckVertical(&self) -> super::super::container_state::ContainerStuckPhysical {
            super::super::container_state::ContainerStuckPhysical::kTop
        }
        fn StuckInline(&self) -> super::super::container_state::ContainerStuckLogical {
            super::super::container_state::ContainerStuckLogical::kStart
        }
        fn StuckBlock(&self) -> super::super::container_state::ContainerStuckLogical {
            super::super::container_state::ContainerStuckLogical::kEnd
        }
        fn SnappedFlags(&self) -> u32 {
            1
        }
        fn ScrollableHorizontal(&self) -> u32 {
            2
        }
        fn ScrollableVertical(&self) -> u32 {
            1
        }
        fn ScrollableInline(&self) -> u32 {
            1
        }
        fn ScrollableBlock(&self) -> u32 {
            2
        }
        fn ScrolledHorizontal(&self) -> super::super::container_state::ContainerScrolled {
            super::super::container_state::ContainerScrolled::kEnd
        }
        fn ScrolledVertical(&self) -> super::super::container_state::ContainerScrolled {
            super::super::container_state::ContainerScrolled::kStart
        }
        fn ScrolledInline(&self) -> super::super::container_state::ContainerScrolled {
            super::super::container_state::ContainerScrolled::kStart
        }
        fn ScrolledBlock(&self) -> super::super::container_state::ContainerScrolled {
            super::super::container_state::ContainerScrolled::kEnd
        }
    }
    #[test]
    fn typed_container_axes_state_and_missing_dimensions_match_source() {
        use super::super::media_query_exp::{MediaQueryExpBounds, MediaQueryExpComparison};
        use crate::css_numeric_literal_value::CSSNumericLiteralValue;
        use crate::css_primitive_value::UnitType;
        let feature = |name: &str, value: MediaQueryExpValue<CSSNumericLiteralValue>| {
            ConditionalExpNode::Feature(MediaQueryExp::CreateWithBounds(
                &foundation::AtomicString::from_str(name),
                &MediaQueryExpBounds::FromRight(&MediaQueryExpComparison::FromValue(&value)),
            ))
        };
        let values = ContainerValues {
            cached: MediaValuesCached::default(),
            width: Some(50.0),
        };
        let evaluator = MediaQueryEvaluator::new(&values);
        let px = |v| {
            MediaQueryExpValue::FromValue(std::rc::Rc::new_in(
                CSSNumericLiteralValue::Create(v, UnitType::kPixels),
                Default::default(),
            ))
        };
        assert_eq!(
            evaluator.EvalNode(&feature("inline-size", px(80.0)), None, None),
            KleeneValue::kTrue
        );
        assert_eq!(
            evaluator.EvalNode(&feature("block-size", px(50.0)), None, None),
            KleeneValue::kTrue
        );
        for (name, id, expected) in [
            ("stuck", CSSValueID::kTop, true),
            ("stuck", CSSValueID::kBottom, false),
            ("stuck", CSSValueID::kBlockEnd, true),
            ("snapped", CSSValueID::kBlock, true),
            ("snapped", CSSValueID::kInline, false),
            ("snapped", CSSValueID::kBoth, false),
            ("scrollable", CSSValueID::kRight, true),
            ("scrollable", CSSValueID::kLeft, false),
            ("scrollable", CSSValueID::kInlineStart, true),
            ("scrolled", CSSValueID::kTop, true),
            ("scrolled", CSSValueID::kBlockEnd, true),
            ("scrolled", CSSValueID::kBottom, false),
        ] {
            assert_eq!(
                evaluator.EvalNode(&feature(name, MediaQueryExpValue::FromId(id)), None, None),
                if expected {
                    KleeneValue::kTrue
                } else {
                    KleeneValue::kFalse
                },
                "{name}: {id:?}"
            );
        }
        for name in ["stuck", "snapped", "scrollable", "scrolled"] {
            assert_eq!(
                evaluator.EvalNode(&feature(name, MediaQueryExpValue::Invalid), None, None),
                KleeneValue::kTrue
            );
        }
        let absent = ContainerValues {
            cached: MediaValuesCached::default(),
            width: None,
        };
        assert_eq!(
            MediaQueryEvaluator::new(&absent).EvalNode(
                &feature("block-size", px(50.0)),
                None,
                None
            ),
            KleeneValue::kUnknown
        );
        assert_eq!(
            MediaQueryEvaluator::new(&absent).EvalNode(
                &feature("inline-size", px(80.0)),
                None,
                None
            ),
            KleeneValue::kTrue
        );
    }
    #[test]
    fn style_numeric_type_zero_coercion_and_reverse_comparisons_match_source() {
        use crate::css_numeric_literal_value::CSSNumericLiteralValue as N;
        use crate::css_primitive_value::UnitType::*;
        use MediaQueryOperator::*;
        assert_eq!(
            EvalStyleRange(
                &N::Create(0.0, kNumber),
                &N::Create(1.0, kPixels),
                kLt,
                false
            ),
            KleeneValue::kTrue
        );
        assert_eq!(
            EvalStyleRange(
                &N::Create(1.0, kPixels),
                &N::Create(0.0, kNumber),
                kLt,
                true
            ),
            KleeneValue::kTrue
        );
        assert_eq!(
            EvalStyleRange(
                &N::Create(1.0, kNumber),
                &N::Create(1.0, kPixels),
                kEq,
                false
            ),
            KleeneValue::kFalse
        );
        for unit in [kPercentage, kDegrees, kSeconds, kDotsPerPixel] {
            assert_eq!(
                EvalStyleRange(&N::Create(1.0, unit), &N::Create(1.0, unit), kEq, false),
                KleeneValue::kTrue
            );
        }
    }
    #[test]
    fn constructors_preserve_type_only_value_and_absent_reads() {
        let type_only = MediaQueryEvaluator::FromMediaType(String::from("SCREEN"));
        assert!(type_only.MediaTypeMatch(&String::from("screen")));
        assert!(type_only.GetDocument().is_none());
        let values = MediaValuesCached::new(&MediaValuesCachedData {
            media_type: String::from("print"),
            ..Default::default()
        });
        let dynamic = MediaQueryEvaluator::new(&values);
        assert!(dynamic.MediaTypeMatch(&String::from("PRINT")));
        assert!(dynamic.GetDocument().is_none());
        let overridden = MediaQueryEvaluator::ForMediaType(String::from("ua-forced-colors"), &values);
        assert!(overridden.MediaTypeMatch(&String::from("ua-forced-colors")));
        assert!(!overridden.MediaTypeMatch(&String::from("print")));
        let absent = MediaQueryEvaluator::FromMediaType(String::default());
        assert!(absent.MediaType().empty());
        assert!(absent.GetDocument().is_none());
        assert!(!absent.MediaTypeMatch(&String::from("screen")));
        assert!(absent.MediaTypeMatch(&String::from("all")));
    }
}

#[cfg(test)]
mod feature_tests {
    use super::*;
    use crate::media_queries::web_preferences::{HoverType, PointerType};
    use crate::media_queries::{MediaValuesCached, MediaValuesCachedData, PreferredColorScheme};
    use crate::media_queries::scripting::Scripting as ScriptingValue;
    use crate::parser::media_query_parser::{MediaQueryFeatureFlags, MediaQueryParser, ParseMediaQuerySet};
    use foundation::StringView;
    fn values() -> MediaValuesCached {
        MediaValuesCached::new(&MediaValuesCachedData {
            viewport_width: 800.0,
            viewport_height: 600.0,
            small_viewport_width: 800.0,
            small_viewport_height: 600.0,
            large_viewport_width: 800.0,
            large_viewport_height: 600.0,
            dynamic_viewport_width: 800.0,
            dynamic_viewport_height: 600.0,
            device_width: 1920,
            device_height: 1080,
            device_pixel_ratio: 2.0,
            media_type: foundation::String::from("screen"),
            preferred_color_scheme: PreferredColorScheme::kDark,
            primary_pointer_type: PointerType::kPointerFineType,
            available_pointer_types: PointerType::kPointerFineType as i32,
            primary_hover_type: HoverType::kHoverHoverType,
            available_hover_types: HoverType::kHoverHoverType as i32,
            scripting: ScriptingValue::kEnabled,
            ..Default::default()
        })
    }
    #[test]
    fn production_media_literals_ranges_preferences_and_unknowns() {
        let values = values();
        let evaluator = MediaQueryEvaluator::new(&values);
        for (text, expected) in [
            ("screen", true),
            ("print", false),
            ("not print", true),
            ("(min-width: 800px)", true),
            ("(max-width: 799px)", false),
            ("(799px < width <= 800px)", true),
            ("(800px < width)", false),
            ("(width >= 50em)", true),
            ("(width: 100vw)", true),
            ("(width: 100dvw)", true),
            ("(width: 100cqw)", true),
            ("(device-width: 1920px)", true),
            ("(orientation: landscape)", true),
            ("(aspect-ratio: 4/3)", true),
            ("(device-aspect-ratio: 16/9)", true),
            ("(resolution: 192dpi)", true),
            ("(-webkit-min-device-pixel-ratio: 2)", true),
            ("(prefers-color-scheme: dark)", true),
            ("(hover: hover) and (pointer: fine)", true),
            ("(any-hover: hover) and (any-pointer: coarse)", false),
            ("(scripting: enabled)", true),
            ("(color >= 8)", true),
            ("(unknown: 1)", false),
            ("not (unknown: 1)", false),
            ("not (width: 1foo)", false),
            ("(width: 2)", false),
            ("(grid: 0)", true),
            ("(grid: 1)", false),
            ("(color: 1.5)", false),
            ("(resolution: -1dppx)", false),
            ("(color-index: 0)", true),
            ("(overflow-inline: scroll)", true),
            ("(update: fast)", true),
            ("(display-mode: browser)", true),
        ] {
            assert_eq!(
                evaluator.Eval(&ParseMediaQuerySet(text)),
                expected,
                "{text}"
            );
        }
    }
    #[test]
    fn production_media_results_record_units_and_viewport_dependencies() {
        let values = values();
        let evaluator = MediaQueryEvaluator::new(&values);
        let mut flags = MediaQueryResultFlags::default();
        assert!(evaluator.EvalSet(
            &ParseMediaQuerySet("(width >= 10em) and (height: 100dvh)"),
            Some(&mut flags),
            None
        ));
        assert!(flags.is_viewport_dependent);
        assert_eq!(
            flags.unit_flags,
            MediaQueryExpValue::<()>::kFontRelative | MediaQueryExpValue::<()>::kDynamicViewport
        );
        let mut flags = MediaQueryResultFlags::default();
        assert!(evaluator.EvalSet(
            &ParseMediaQuerySet("(device-width: 1920px)"),
            Some(&mut flags),
            None
        ));
        assert!(flags.is_device_dependent);
    }
    #[test]
    fn production_media_math_keeps_typed_values_until_evaluation() {
        let values = values();
        let evaluator = MediaQueryEvaluator::new(&values);
        assert!(evaluator.Eval(&ParseMediaQuerySet("(width >= calc(10em + 640px))")));
        assert!(!evaluator.Eval(&ParseMediaQuerySet("(width > calc(10em + 640px))")));
        assert!(!evaluator.Eval(&ParseMediaQuerySet("(width: calc(50% + 400px))")));
        assert!(evaluator.Eval(&ParseMediaQuerySet("(color >= calc(4 * 2))")));
        assert!(evaluator.Eval(&ParseMediaQuerySet(
            "(-webkit-device-pixel-ratio: calc(1.5))"
        )));

        let query = ParseMediaQuerySet("(width: calc(10em + 80dvw))");
        let mut flags = MediaQueryResultFlags::default();
        assert!(evaluator.EvalSet(&query, Some(&mut flags), None));
        assert_eq!(
            flags.unit_flags,
            MediaQueryExpValue::<()>::kFontRelative | MediaQueryExpValue::<()>::kDynamicViewport
        );
        assert!(query.MediaText().Utf8().contains("calc("));
    }
    #[test]
    fn production_media_values_are_container_specific_and_updateable() {
        let mut values = values();
        let queries = ParseMediaQuerySet("(min-width: 600px)");
        assert!(MediaQueryEvaluator::new(&values).Eval(&queries));
        values.OverrideViewportDimensions(300.0, 600.0);
        assert!(!MediaQueryEvaluator::new(&values).Eval(&queries));
        assert!(
            MediaQueryEvaluator::new(&values)
                .Eval(&ParseMediaQuerySet("(orientation: portrait)"))
        );
    }
    #[test]
    fn custom_media_boolean_nested_or_unknown_and_dependency_flags_match_source() {
        use crate::style_rule::StyleRuleCustomMedia;
        let features = MediaQueryFeatureFlags {
            custom_media: true,
            ..Default::default()
        };
        let parse =
            |text: &str| MediaQueryParser::new(features).ParseMediaQuerySet(StringView::from(text));
        let values = values();
        let evaluator = MediaQueryEvaluator::new(&values).WithRuntimeFeatures(features);
        let mut rules = CustomMediaRulesMap::new();
        for (name, value) in [("--yes", true), ("--no", false)] {
            rules.insert(
                AtomicString::from_str(name),
                Rc::new(StyleRuleCustomMedia::FromBoolean(
                    AtomicString::from_str(name),
                    value,
                )),
            );
        }
        for (name, text) in [
            ("--unknown-or-false", "(--missing), (--no)"),
            ("--unknown-or-true", "(--missing), (--yes)"),
            ("--sized", "(width >= 10em)"),
        ] {
            rules.insert(
                AtomicString::from_str(name),
                Rc::new(StyleRuleCustomMedia::FromMediaQuery(
                    AtomicString::from_str(name),
                    Rc::new(parse(text)),
                )),
            );
        }
        for (text, expected) in [
            ("(--yes)", KleeneValue::kTrue),
            ("(--no)", KleeneValue::kFalse),
            ("(--missing)", KleeneValue::kUnknown),
            ("not (--missing)", KleeneValue::kUnknown),
            ("(--unknown-or-false)", KleeneValue::kUnknown),
            ("(--unknown-or-true)", KleeneValue::kTrue),
        ] {
            let query = parse(text);
            assert_eq!(
                evaluator.EvalQuery(&query.QueryVector()[0], None, Some(&rules)),
                expected,
                "{text}"
            );
        }
        let mut flags = MediaQueryResultFlags::default();
        assert!(evaluator.EvalSet(&parse("(--sized)"), Some(&mut flags), Some(&rules)));
        assert!(flags.is_viewport_dependent);
        assert_eq!(flags.unit_flags, MediaQueryExpValue::<()>::kFontRelative);
        assert_eq!(
            evaluator.EvalQuery(&parse("(--yes)").QueryVector()[0], None, None),
            KleeneValue::kUnknown
        );
    }
    #[test]
    fn video_dynamic_range_follows_source_dynamic_range_capability() {
        for hdr in [false, true] {
            let values = MediaValuesCached::new(&MediaValuesCachedData {
                device_supports_hdr: hdr,
                ..Default::default()
            });
            let evaluator = MediaQueryEvaluator::new(&values);
            assert!(evaluator.Eval(&ParseMediaQuerySet("(video-dynamic-range: standard)")));
            assert_eq!(
                evaluator.Eval(&ParseMediaQuerySet("(video-dynamic-range: high)")),
                hdr
            );
            assert_eq!(
                evaluator.Eval(&ParseMediaQuerySet("(video-dynamic-range: high)")),
                evaluator.Eval(&ParseMediaQuerySet("(dynamic-range: high)"))
            );
        }
    }
}
