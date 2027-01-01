/*
 * (C) 1999-2003 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 */

/*
 * Copyright (C) 2011 Andreas Kling (kling@webkit.org)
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
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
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
 *
 */

// cpp: third_party/blink/renderer/core/css/css_value.h:40-270,275-277,281-478
//! CSSValue's complete base-level runtime logic over its concrete subclass
//! payloads. Dispatch is the source ClassType switch (css_value.cc ClassType
//! switches, e.g. operator==:191-391, CssText:393-574, Hash:576-694) as a `match` on CSSValuePayload; each payload is the subclass type
//! defined in this crate (css_values and siblings). Untranslated
//! subclasses are the uninhabited UnavailableCSSValue.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
use foundation::{HashInt, HashInts, String};
use foundation::{Length, LengthType};
use std::rc::Rc;

// cpp: third_party/blink/renderer/core/css/css_value.h:285-401
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ClassType {
    kNumericLiteralClass = 0,
    kMathFunctionClass = 1,
    kIdentifierClass = 2,
    kScopedKeywordClass = 3,
    kColorClass = 4,
    kUnresolvedColorClass = 5,
    kColorMixClass = 6,
    kAlphaColorClass = 7,
    kContrastColorClass = 8,
    kCounterClass = 9,
    kCounterContentClass = 10,
    kQuadClass = 11,
    kCustomIdentClass = 12,
    kStringClass = 13,
    kURIClass = 14,
    kURLPatternClass = 15,
    kValuePairClass = 16,
    kLightDarkValuePairClass = 17,
    kParamValuePairClass = 18,
    kScrollClass = 19,
    kViewClass = 20,
    kRatioClass = 21,
    kRelativeColorClass = 22,
    kBasicShapeCircleClass = 23,
    kBasicShapeEllipseClass = 24,
    kBasicShapePolygonClass = 25,
    kBasicShapeInsetClass = 26,
    kBasicShapeRectClass = 27,
    kBasicShapeXYWHClass = 28,
    kBasicShapePathClass = 29,
    kBasicShapeShapeClass = 30,
    kImageClass = 31,
    kCursorImageClass = 32,
    kCrossfadeClass = 33,
    kPaintClass = 34,
    kLinearGradientClass = 35,
    kRadialGradientClass = 36,
    kConicGradientClass = 37,
    kConstantGradientClass = 38,
    kColorImageClass = 39,
    kLinearTimingFunctionClass = 40,
    kCubicBezierTimingFunctionClass = 41,
    kStepsTimingFunctionClass = 42,
    kProgressClass = 43,
    kBorderImageSliceClass = 44,
    kDynamicRangeLimitMixClass = 45,
    kFontFeatureClass = 46,
    kFontFaceSrcClass = 47,
    kFontFamilyClass = 48,
    kFontStyleRangeClass = 49,
    kFontVariationClass = 50,
    kAlternateClass = 51,
    kInheritedClass = 52,
    kInitialClass = 53,
    kUnsetClass = 54,
    kRevertClass = 55,
    kRevertLayerClass = 56,
    kRevertRuleClass = 57,
    kReflectClass = 58,
    kShadowClass = 59,
    kUnicodeRangeClass = 60,
    kGridTemplateAreasClass = 61,
    kPaletteMixClass = 62,
    kRayClass = 63,
    kUnparsedDeclarationClass = 64,
    kPendingSubstitutionValueClass = 65,
    kPendingSystemFontValueClass = 66,
    kInvalidVariableValueClass = 67,
    kCyclicVariableValueClass = 68,
    kFlipRevertClass = 69,
    kLayoutFunctionClass = 70,
    kCSSContentDistributionClass = 71,
    kKeyframeShorthandClass = 72,
    kInitialColorValueClass = 73,
    kImageSetOptionClass = 74,
    kImageSetTypeClass = 75,
    kRepeatStyleClass = 76,
    kSuperellipseClass = 77,
    kSymbolsClass = 78,
    kTriggerAttachmentClass = 79,
    kRepeatClass = 80,
    kValueListClass = 81,
    kFunctionClass = 82,
    kImageSetClass = 83,
    kGridLineNamesClass = 84,
    kGridAutoRepeatClass = 85,
    kGridIntegerRepeatClass = 86,
    kAxisClass = 87,
}

// The per-subclass methods css_value.cc (operator==:191-391, CssText:393-574, Hash:576-694) dispatches to through its ClassType
// switch. Kept: Blink CSSValue is a class hierarchy (ClassType dispatch) with
// ~60 translated subclasses implementing these; the numeric and math payloads
// are layout_style types, so their methods need a trait impl here.
pub trait CSSValueSubclass {
    fn CustomCSSText(&self) -> String;
    fn Equals(&self, other: &Self) -> bool;
}
// Kept: implemented by the hashing subclasses (css_value.cc:576-694).
pub trait CSSValueCustomHash {
    fn CustomHash(&self) -> u32;
}
// Kept: implemented by the subresource-owning subclasses (css_value.cc:140-159).
pub trait CSSValueSubresources {
    fn HasFailedOrCanceledSubresources(&self) -> bool;
}
// Kept: implemented by ~40 subclasses (css_value.cc:1185-1334).
pub trait CSSValueRandom {
    fn HasRandomFunctions(&self) -> bool;
}
// Kept: CSSImageValue, CSSURIValue and CSSValueList (css_value.cc:168-182).
// The Document argument is not read by any translated subclass.
pub trait CSSValueUrl {
    fn ReResolveUrl(&self);
}
// Kept: the CSSValueList subclasses' base view (css_value_list.h:32-95).
pub trait CSSValueListSubclass {
    fn AsValueList(&self) -> &crate::css_values::CSSValueList;
}
// Blink TreeScope. Translated scoped values already carry their scope, so
// population receives no tree-scope object.
pub type TreeScope = ();
// Kept: the scoped-name subclasses (css_value.cc:696-717).
pub trait CSSValueTreeScope {
    fn PopulateWithTreeScope<'a>(&'a self, scope: Option<&'a TreeScope>) -> &'a CSSValue;
}

// Like css_module_storage!, keep the concrete payload inline when any
// consumer is registered. Zero slots remove both the payload and its drop
// glue. All subclass operations borrow through the same typed slot, so a
// disabled class cannot retain its CSS text, equality, hash or random walk.
#[repr(transparent)]
pub struct CSSValueSlot<T, const N: usize> {
    storage: [T; N],
}

impl<T, const N: usize> From<T> for CSSValueSlot<T, N> {
    #[inline]
    fn from(value: T) -> Self {
        // Only an enabled property parser or computed-value producer can
        // construct a slot. Do not silently manufacture a disabled value.
        assert!(N == 1, "CSS value has no registered consumer");
        let mut source = std::iter::once(value);
        Self { storage: std::array::from_fn(|_| source.next().unwrap()) }
    }
}

impl<T, const N: usize> std::ops::Deref for CSSValueSlot<T, N> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        &self.storage[0]
    }
}

macro_rules! value_slot {
    ($family:ident, $payload:ty) => {
        CSSValueSlot<$payload, {
            style_model::css_registry::CSS_REGISTRY.HasValueFamily(
                style_model::css_registry::CSSValueFamily::$family,
            ) as usize
        }>
    };
}

// The enum variant and its concrete associated type are inseparable. All
// casts in the source switch therefore require the correct typed payload.
pub enum CSSValuePayload {
    kNumericLiteralClass(crate::css_numeric_literal_value::CSSNumericLiteralValue),
    kMathFunctionClass(crate::css_math_function_value::CSSMathFunctionValue),
    kIdentifierClass(crate::css_values::CSSIdentifierValue),
    kScopedKeywordClass(crate::css_values::CSSScopedKeywordValue),
    kColorClass(crate::css_values::CSSColor),
    kUnresolvedColorClass(crate::css_values::UnavailableCSSValue),
    kColorMixClass(crate::css_values::CSSColorMixValue),
    kAlphaColorClass(crate::css_values::UnavailableCSSValue),
    kContrastColorClass(crate::css_values::UnavailableCSSValue),
    kCounterClass(crate::css_values::CSSCounterValue),
    kCounterContentClass(crate::css_values::CSSCounterContentValue),
    kQuadClass(crate::css_values::CSSQuadValue),
    kCustomIdentClass(crate::css_values::CSSCustomIdentValue),
    kStringClass(crate::css_values::CSSStringValue),
    kURIClass(crate::css_values::CSSURIValue),
    kURLPatternClass(crate::css_values::UnavailableCSSValue),
    kValuePairClass(crate::css_values::CSSValuePair),
    kLightDarkValuePairClass(crate::css_values::CSSLightDarkValuePair),
    kParamValuePairClass(crate::css_values::UnavailableCSSValue),
    kScrollClass(value_slot!(Timeline, crate::css_values::CSSScrollValue)),
    kViewClass(value_slot!(Timeline, crate::css_values::CSSViewValue)),
    kRatioClass(crate::css_values::CSSRatioValue),
    kRelativeColorClass(crate::css_values::CSSRelativeColorValue),
    kBasicShapeCircleClass(value_slot!(BasicShape, crate::css_basic_shape_values::CSSBasicShapeCircleValue)),
    kBasicShapeEllipseClass(value_slot!(BasicShape, crate::css_basic_shape_values::CSSBasicShapeEllipseValue)),
    kBasicShapePolygonClass(value_slot!(BasicShape, crate::css_basic_shape_values::CSSBasicShapePolygonValue)),
    kBasicShapeInsetClass(value_slot!(Inset, crate::css_basic_shape_values::CSSBasicShapeInsetValue)),
    kBasicShapeRectClass(value_slot!(Rect, crate::css_basic_shape_values::CSSBasicShapeRectValue)),
    kBasicShapeXYWHClass(value_slot!(XYWH, crate::css_basic_shape_values::CSSBasicShapeXYWHValue)),
    kBasicShapePathClass(value_slot!(Path, crate::css_basic_shape_values::CSSPathValue)),
    kBasicShapeShapeClass(value_slot!(BasicShape, crate::css_shape_value::CSSShapeValue)),
    kImageClass(crate::css_values::CSSImageValue),
    kCursorImageClass(crate::css_values::CSSCursorImageValue),
    kCrossfadeClass(crate::css_values::UnavailableCSSValue),
    kPaintClass(crate::css_values::UnavailableCSSValue),
    kLinearGradientClass(crate::css_values::CSSLinearGradientValue),
    kRadialGradientClass(crate::css_values::CSSRadialGradientValue),
    kConicGradientClass(crate::css_values::CSSConicGradientValue),
    kConstantGradientClass(crate::css_values::UnavailableCSSValue),
    kColorImageClass(crate::css_values::UnavailableCSSValue),
    kLinearTimingFunctionClass(value_slot!(TimingFunction, crate::css_values::CSSLinearTimingFunctionValue)),
    kCubicBezierTimingFunctionClass(value_slot!(TimingFunction, crate::css_values::CSSCubicBezierTimingFunctionValue)),
    kStepsTimingFunctionClass(value_slot!(TimingFunction, crate::css_values::CSSStepsTimingFunctionValue)),
    kProgressClass(crate::css_values::UnavailableCSSValue),
    kBorderImageSliceClass(crate::css_values::CSSBorderImageSliceValue),
    kDynamicRangeLimitMixClass(value_slot!(DynamicRangeLimitMix, crate::css_dynamic_range_limit_mix_value::CSSDynamicRangeLimitMixValue)),
    kFontFeatureClass(crate::css_values::CSSFontFeatureValue),
    kFontFaceSrcClass(crate::css_values::CSSFontFaceSrcValue),
    kFontFamilyClass(crate::css_values::CSSFontFamilyValue),
    kFontStyleRangeClass(crate::css_values::CSSFontStyleRangeValue),
    kFontVariationClass(crate::css_values::CSSFontVariationValue),
    kAlternateClass(crate::css_values::CSSAlternateValue),
    kInheritedClass(crate::css_values::CSSInheritedValue),
    kInitialClass(crate::css_values::CSSInitialValue),
    kUnsetClass(crate::css_values::CSSUnsetValue),
    kRevertClass(crate::css_values::CSSRevertValue),
    kRevertLayerClass(crate::css_values::CSSRevertLayerValue),
    kRevertRuleClass(crate::css_values::CSSRevertRuleValue),
    kReflectClass(value_slot!(Reflection, crate::css_reflect_value::CSSReflectValue)),
    kShadowClass(crate::css_values::CSSShadowValue),
    kUnicodeRangeClass(crate::css_values::CSSUnicodeRangeValue),
    kGridTemplateAreasClass(value_slot!(Grid, crate::css_values::CSSGridTemplateAreasValue)),
    kPaletteMixClass(crate::css_values::UnavailableCSSValue),
    kRayClass(value_slot!(Ray, crate::css_ray_value::CSSRayValue)),
    kUnparsedDeclarationClass(crate::css_values::CSSUnparsedDeclarationValue),
    kPendingSubstitutionValueClass(crate::css_values::CSSPendingSubstitutionValue),
    kPendingSystemFontValueClass(crate::css_values::CSSPendingSystemFontValue),
    kInvalidVariableValueClass(crate::css_values::UnavailableCSSValue),
    kCyclicVariableValueClass(crate::css_values::UnavailableCSSValue),
    kFlipRevertClass(crate::css_values::UnavailableCSSValue),
    kLayoutFunctionClass(crate::css_values::UnavailableCSSValue),
    kCSSContentDistributionClass(crate::css_values::CSSContentDistributionValue),
    kKeyframeShorthandClass(crate::css_values::UnavailableCSSValue),
    kInitialColorValueClass(crate::css_values::CSSInitialColorValue),
    kImageSetOptionClass(crate::css_values::CSSImageSetOptionValue),
    kImageSetTypeClass(crate::css_values::UnavailableCSSValue),
    kRepeatStyleClass(crate::css_values::CSSRepeatStyleValue),
    kSuperellipseClass(value_slot!(Superellipse, crate::css_superellipse_value::CSSSuperellipseValue)),
    kSymbolsClass(crate::css_values::UnavailableCSSValue),
    kTriggerAttachmentClass(value_slot!(TriggerAttachment, crate::css_values::CSSTriggerAttachmentValue)),
    kRepeatClass(crate::css_repeat_value::CSSRepeatValue),
    kValueListClass(crate::css_values::CSSValueList),
    kFunctionClass(crate::css_values::CSSFunctionValue),
    kImageSetClass(crate::css_values::CSSImageSetValue),
    kGridLineNamesClass(value_slot!(Grid, crate::css_values::CSSBracketedValueList)),
    kGridAutoRepeatClass(value_slot!(Grid, crate::css_values::CSSGridAutoRepeatValue)),
    kGridIntegerRepeatClass(value_slot!(Grid, crate::css_values::CSSGridIntegerRepeatValue)),
    kAxisClass(crate::css_values::CSSAxisValue),
}
impl CSSValuePayload {
    fn GetClassType(&self) -> ClassType {
        match self {
            Self::kNumericLiteralClass(..) => ClassType::kNumericLiteralClass,
            Self::kMathFunctionClass(..) => ClassType::kMathFunctionClass,
            Self::kIdentifierClass(..) => ClassType::kIdentifierClass,
            Self::kScopedKeywordClass(..) => ClassType::kScopedKeywordClass,
            Self::kColorClass(..) => ClassType::kColorClass,
            Self::kUnresolvedColorClass(..) => ClassType::kUnresolvedColorClass,
            Self::kColorMixClass(..) => ClassType::kColorMixClass,
            Self::kAlphaColorClass(..) => ClassType::kAlphaColorClass,
            Self::kContrastColorClass(..) => ClassType::kContrastColorClass,
            Self::kCounterClass(..) => ClassType::kCounterClass,
            Self::kCounterContentClass(..) => ClassType::kCounterContentClass,
            Self::kQuadClass(..) => ClassType::kQuadClass,
            Self::kCustomIdentClass(..) => ClassType::kCustomIdentClass,
            Self::kStringClass(..) => ClassType::kStringClass,
            Self::kURIClass(..) => ClassType::kURIClass,
            Self::kURLPatternClass(..) => ClassType::kURLPatternClass,
            Self::kValuePairClass(..) => ClassType::kValuePairClass,
            Self::kLightDarkValuePairClass(..) => ClassType::kLightDarkValuePairClass,
            Self::kParamValuePairClass(..) => ClassType::kParamValuePairClass,
            Self::kScrollClass(..) => ClassType::kScrollClass,
            Self::kViewClass(..) => ClassType::kViewClass,
            Self::kRatioClass(..) => ClassType::kRatioClass,
            Self::kRelativeColorClass(..) => ClassType::kRelativeColorClass,
            Self::kBasicShapeCircleClass(..) => ClassType::kBasicShapeCircleClass,
            Self::kBasicShapeEllipseClass(..) => ClassType::kBasicShapeEllipseClass,
            Self::kBasicShapePolygonClass(..) => ClassType::kBasicShapePolygonClass,
            Self::kBasicShapeInsetClass(..) => ClassType::kBasicShapeInsetClass,
            Self::kBasicShapeRectClass(..) => ClassType::kBasicShapeRectClass,
            Self::kBasicShapeXYWHClass(..) => ClassType::kBasicShapeXYWHClass,
            Self::kBasicShapePathClass(..) => ClassType::kBasicShapePathClass,
            Self::kBasicShapeShapeClass(..) => ClassType::kBasicShapeShapeClass,
            Self::kImageClass(..) => ClassType::kImageClass,
            Self::kCursorImageClass(..) => ClassType::kCursorImageClass,
            Self::kCrossfadeClass(..) => ClassType::kCrossfadeClass,
            Self::kPaintClass(..) => ClassType::kPaintClass,
            Self::kLinearGradientClass(..) => ClassType::kLinearGradientClass,
            Self::kRadialGradientClass(..) => ClassType::kRadialGradientClass,
            Self::kConicGradientClass(..) => ClassType::kConicGradientClass,
            Self::kConstantGradientClass(..) => ClassType::kConstantGradientClass,
            Self::kColorImageClass(..) => ClassType::kColorImageClass,
            Self::kLinearTimingFunctionClass(..) => ClassType::kLinearTimingFunctionClass,
            Self::kCubicBezierTimingFunctionClass(..) => ClassType::kCubicBezierTimingFunctionClass,
            Self::kStepsTimingFunctionClass(..) => ClassType::kStepsTimingFunctionClass,
            Self::kProgressClass(..) => ClassType::kProgressClass,
            Self::kBorderImageSliceClass(..) => ClassType::kBorderImageSliceClass,
            Self::kDynamicRangeLimitMixClass(..) => ClassType::kDynamicRangeLimitMixClass,
            Self::kFontFeatureClass(..) => ClassType::kFontFeatureClass,
            Self::kFontFaceSrcClass(..) => ClassType::kFontFaceSrcClass,
            Self::kFontFamilyClass(..) => ClassType::kFontFamilyClass,
            Self::kFontStyleRangeClass(..) => ClassType::kFontStyleRangeClass,
            Self::kFontVariationClass(..) => ClassType::kFontVariationClass,
            Self::kAlternateClass(..) => ClassType::kAlternateClass,
            Self::kInheritedClass(..) => ClassType::kInheritedClass,
            Self::kInitialClass(..) => ClassType::kInitialClass,
            Self::kUnsetClass(..) => ClassType::kUnsetClass,
            Self::kRevertClass(..) => ClassType::kRevertClass,
            Self::kRevertLayerClass(..) => ClassType::kRevertLayerClass,
            Self::kRevertRuleClass(..) => ClassType::kRevertRuleClass,
            Self::kReflectClass(..) => ClassType::kReflectClass,
            Self::kShadowClass(..) => ClassType::kShadowClass,
            Self::kUnicodeRangeClass(..) => ClassType::kUnicodeRangeClass,
            Self::kGridTemplateAreasClass(..) => ClassType::kGridTemplateAreasClass,
            Self::kPaletteMixClass(..) => ClassType::kPaletteMixClass,
            Self::kRayClass(..) => ClassType::kRayClass,
            Self::kUnparsedDeclarationClass(..) => ClassType::kUnparsedDeclarationClass,
            Self::kPendingSubstitutionValueClass(..) => ClassType::kPendingSubstitutionValueClass,
            Self::kPendingSystemFontValueClass(..) => ClassType::kPendingSystemFontValueClass,
            Self::kInvalidVariableValueClass(..) => ClassType::kInvalidVariableValueClass,
            Self::kCyclicVariableValueClass(..) => ClassType::kCyclicVariableValueClass,
            Self::kFlipRevertClass(..) => ClassType::kFlipRevertClass,
            Self::kLayoutFunctionClass(..) => ClassType::kLayoutFunctionClass,
            Self::kCSSContentDistributionClass(..) => ClassType::kCSSContentDistributionClass,
            Self::kKeyframeShorthandClass(..) => ClassType::kKeyframeShorthandClass,
            Self::kInitialColorValueClass(..) => ClassType::kInitialColorValueClass,
            Self::kImageSetOptionClass(..) => ClassType::kImageSetOptionClass,
            Self::kImageSetTypeClass(..) => ClassType::kImageSetTypeClass,
            Self::kRepeatStyleClass(..) => ClassType::kRepeatStyleClass,
            Self::kSuperellipseClass(..) => ClassType::kSuperellipseClass,
            Self::kSymbolsClass(..) => ClassType::kSymbolsClass,
            Self::kTriggerAttachmentClass(..) => ClassType::kTriggerAttachmentClass,
            Self::kRepeatClass(..) => ClassType::kRepeatClass,
            Self::kValueListClass(..) => ClassType::kValueListClass,
            Self::kFunctionClass(..) => ClassType::kFunctionClass,
            Self::kImageSetClass(..) => ClassType::kImageSetClass,
            Self::kGridLineNamesClass(..) => ClassType::kGridLineNamesClass,
            Self::kGridAutoRepeatClass(..) => ClassType::kGridAutoRepeatClass,
            Self::kGridIntegerRepeatClass(..) => ClassType::kGridIntegerRepeatClass,
            Self::kAxisClass(..) => ClassType::kAxisClass,
        }
    }
}

// cpp: third_party/blink/renderer/core/css/css_value.h:281-282
pub const kValueListSeparatorBits: usize = 2;
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueListSeparator {
    kSpaceSeparator,
    kCommaSeparator,
    kSlashSeparator,
}

// cpp: third_party/blink/renderer/core/css/css_value.h:424-443
// cpp: third_party/blink/renderer/core/css/css_value.h:446
// Four-byte base state from the original class, independent of payload size.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CSSValueState {
    pub numeric_literal_unit_type_: u8,
    pub value_list_separator_: u8,
    flags_: u8,
    class_type_: ClassType,
}
const _: () = assert!(std::mem::size_of::<CSSValueState>() == 4);
impl CSSValueState {
    // cpp: third_party/blink/renderer/core/css/css_value.h:407-410
    fn new(class_type: ClassType) -> Self {
        Self {
            numeric_literal_unit_type_: 0,
            value_list_separator_: ValueListSeparator::kSpaceSeparator as u8,
            flags_: 0,
            class_type_: class_type,
        }
    }
    // Rust accessors to the same protected one-bit subclass fields.
    pub fn AllowsNegativePercentageReference(&self) -> bool {
        self.flags_ & 1 != 0
    }
    pub fn SetAllowsNegativePercentageReference(&mut self, value: bool) {
        self.SetFlag(1, value);
    }
    pub fn NeedsTreeScopePopulation(&self) -> bool {
        self.flags_ & 2 != 0
    }
    pub fn SetNeedsTreeScopePopulation(&mut self, value: bool) {
        self.SetFlag(2, value);
    }
    pub fn WasQuirky(&self) -> bool {
        self.flags_ & 4 != 0
    }
    pub fn SetWasQuirky(&mut self, value: bool) {
        self.SetFlag(4, value);
    }
    fn SetFlag(&mut self, mask: u8, value: bool) {
        self.flags_ = (self.flags_ & !mask) | if value { mask } else { 0 };
    }
}

/// The allocation follows the value through shorthand expansion, CSSOM
/// copies and style-cache hits. Only the last reference releases it.
pub type ValueRef<V = CSSValue> = Rc<V, memory_allocator::MemoryAllocator>;

pub struct CSSValue {
    state_: CSSValueState,
    payload_: CSSValuePayload,
}

// Keep the per-value footprint within the original wasm32 budget.
#[cfg(target_arch = "wasm32")]
const _: () = assert!(std::mem::size_of::<CSSValue>() <= 64);

impl CSSValue {
    pub fn Shared(payload: CSSValuePayload) -> ValueRef {
        Self::new(payload).IntoShared()
    }

    pub fn SharedIn(payload: CSSValuePayload, owner: &memory_allocator::MemoryAllocator) -> ValueRef {
        Rc::new_in(Self::new(payload), owner.clone())
    }

    pub fn IntoShared(self) -> ValueRef {
        Rc::new_in(self, Default::default())
    }

    pub fn new(payload: CSSValuePayload) -> Self {
        Self {
            state_: CSSValueState::new(payload.GetClassType()),
            payload_: payload,
        }
    }
    pub fn State(&self) -> &CSSValueState {
        &self.state_
    }
    pub fn StateMut(&mut self) -> &mut CSSValueState {
        &mut self.state_
    }
    pub fn Payload(&self) -> &CSSValuePayload {
        &self.payload_
    }
    /// Move a uniquely owned temporary parser value into its retained engine
    /// owner. Payload transfer preserves the same compiled expression tree.
    pub fn IntoPayload(self) -> CSSValuePayload {
        self.payload_
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:403
    pub fn GetClassType(&self) -> ClassType {
        self.state_.class_type_
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:48-50
    pub fn IsNumericLiteralValue(&self) -> bool {
        self.GetClassType() == ClassType::kNumericLiteralClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:51-51
    pub fn IsMathFunctionValue(&self) -> bool {
        self.GetClassType() == ClassType::kMathFunctionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:52-54
    pub fn IsPrimitiveValue(&self) -> bool {
        self.IsNumericLiteralValue() || self.IsMathFunctionValue()
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:55-55
    pub fn IsIdentifierValue(&self) -> bool {
        self.GetClassType() == ClassType::kIdentifierClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:56-58
    pub fn IsScopedKeywordValue(&self) -> bool {
        self.GetClassType() == ClassType::kScopedKeywordClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:59-59
    pub fn IsValuePair(&self) -> bool {
        self.GetClassType() == ClassType::kValuePairClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:60-60
    pub fn IsValueList(&self) -> bool {
        self.GetClassType() >= ClassType::kValueListClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:62-62
    pub fn IsBaseValueList(&self) -> bool {
        self.GetClassType() == ClassType::kValueListClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:66-69
    pub fn IsBasicShapeValue(&self) -> bool {
        self.GetClassType() >= ClassType::kBasicShapeCircleClass
            && self.GetClassType() <= ClassType::kBasicShapeShapeClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:70-72
    pub fn IsBasicShapeCircleValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapeCircleClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:73-75
    pub fn IsBasicShapeEllipseValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapeEllipseClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:76-78
    pub fn IsBasicShapePolygonValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapePolygonClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:79-81
    pub fn IsBasicShapeInsetValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapeInsetClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:82-84
    pub fn IsBasicShapeRectValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapeRectClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:85-87
    pub fn IsBasicShapeXYWHValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapeXYWHClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:89-91
    pub fn IsBorderImageSliceValue(&self) -> bool {
        self.GetClassType() == ClassType::kBorderImageSliceClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:92-92
    pub fn IsAlphaColorValue(&self) -> bool {
        self.GetClassType() == ClassType::kAlphaColorClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:93-93
    pub fn IsColorValue(&self) -> bool {
        self.GetClassType() == ClassType::kColorClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:94-94
    pub fn IsColorMixValue(&self) -> bool {
        self.GetClassType() == ClassType::kColorMixClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:95-97
    pub fn IsContrastColorValue(&self) -> bool {
        self.GetClassType() == ClassType::kContrastColorClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:98-98
    pub fn IsCounterValue(&self) -> bool {
        self.GetClassType() == ClassType::kCounterClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:99-101
    pub fn IsCounterContentValue(&self) -> bool {
        self.GetClassType() == ClassType::kCounterContentClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:102-102
    pub fn IsCursorImageValue(&self) -> bool {
        self.GetClassType() == ClassType::kCursorImageClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:103-103
    pub fn IsCrossfadeValue(&self) -> bool {
        self.GetClassType() == ClassType::kCrossfadeClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:104-106
    pub fn IsDynamicRangeLimitMixValue(&self) -> bool {
        self.GetClassType() == ClassType::kDynamicRangeLimitMixClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:107-107
    pub fn IsPaintValue(&self) -> bool {
        self.GetClassType() == ClassType::kPaintClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:108-108
    pub fn IsFontFeatureValue(&self) -> bool {
        self.GetClassType() == ClassType::kFontFeatureClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:109-109
    pub fn IsFontFamilyValue(&self) -> bool {
        self.GetClassType() == ClassType::kFontFamilyClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:110-110
    pub fn IsFontFaceSrcValue(&self) -> bool {
        self.GetClassType() == ClassType::kFontFaceSrcClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:111-113
    pub fn IsFontStyleRangeValue(&self) -> bool {
        self.GetClassType() == ClassType::kFontStyleRangeClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:114-116
    pub fn IsFontVariationValue(&self) -> bool {
        self.GetClassType() == ClassType::kFontVariationClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:117-117
    pub fn IsFunctionValue(&self) -> bool {
        self.GetClassType() == ClassType::kFunctionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:118-118
    pub fn IsCustomIdentValue(&self) -> bool {
        self.GetClassType() == ClassType::kCustomIdentClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:119-121
    pub fn IsImageGeneratorValue(&self) -> bool {
        self.GetClassType() >= ClassType::kCrossfadeClass
            && self.GetClassType() <= ClassType::kColorImageClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:122-125
    pub fn IsGradientValue(&self) -> bool {
        self.GetClassType() >= ClassType::kLinearGradientClass
            && self.GetClassType() <= ClassType::kColorImageClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:126-128
    pub fn IsImageSetOptionValue(&self) -> bool {
        self.GetClassType() == ClassType::kImageSetOptionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:129-129
    pub fn IsImageSetTypeValue(&self) -> bool {
        self.GetClassType() == ClassType::kImageSetTypeClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:130-130
    pub fn IsImageSetValue(&self) -> bool {
        self.GetClassType() == ClassType::kImageSetClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:131-131
    pub fn IsImageValue(&self) -> bool {
        self.GetClassType() == ClassType::kImageClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:132-132
    pub fn IsInheritedValue(&self) -> bool {
        self.GetClassType() == ClassType::kInheritedClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:133-133
    pub fn IsInitialValue(&self) -> bool {
        self.GetClassType() == ClassType::kInitialClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:134-134
    pub fn IsUnsetValue(&self) -> bool {
        self.GetClassType() == ClassType::kUnsetClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:135-135
    pub fn IsRevertValue(&self) -> bool {
        self.GetClassType() == ClassType::kRevertClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:136-136
    pub fn IsRevertLayerValue(&self) -> bool {
        self.GetClassType() == ClassType::kRevertLayerClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:137-137
    pub fn IsRevertRuleValue(&self) -> bool {
        self.GetClassType() == ClassType::kRevertRuleClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:139-141
    pub fn IsCascadeDependentKeyword(&self) -> bool {
        self.IsRevertValue() || self.IsRevertLayerValue() || self.IsRevertRuleValue()
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:142-144
    pub fn IsCSSWideKeyword(&self) -> bool {
        self.GetClassType() >= ClassType::kInheritedClass
            && self.GetClassType() <= ClassType::kRevertRuleClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:145-147
    pub fn IsLayoutFunctionValue(&self) -> bool {
        self.GetClassType() == ClassType::kLayoutFunctionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:148-148
    pub fn IsParamValuePair(&self) -> bool {
        self.GetClassType() == ClassType::kParamValuePairClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:149-151
    pub fn IsLinearGradientValue(&self) -> bool {
        self.GetClassType() == ClassType::kLinearGradientClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:152-152
    pub fn IsPaletteMixValue(&self) -> bool {
        self.GetClassType() == ClassType::kPaletteMixClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:153-153
    pub fn IsPathValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapePathClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:154-154
    pub fn IsShapeValue(&self) -> bool {
        self.GetClassType() == ClassType::kBasicShapeShapeClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:155-155
    pub fn IsQuadValue(&self) -> bool {
        self.GetClassType() == ClassType::kQuadClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:156-156
    pub fn IsRayValue(&self) -> bool {
        self.GetClassType() == ClassType::kRayClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:157-159
    pub fn IsRadialGradientValue(&self) -> bool {
        self.GetClassType() == ClassType::kRadialGradientClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:160-162
    pub fn IsConicGradientValue(&self) -> bool {
        self.GetClassType() == ClassType::kConicGradientClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:163-166
    pub fn IsConstantGradientValue(&self) -> bool {
        self.GetClassType() == ClassType::kConstantGradientClass
            || self.GetClassType() == ClassType::kColorImageClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:167-167
    pub fn IsColorImageValue(&self) -> bool {
        self.GetClassType() == ClassType::kColorImageClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:168-168
    pub fn IsProgressValue(&self) -> bool {
        self.GetClassType() == ClassType::kProgressClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:169-169
    pub fn IsReflectValue(&self) -> bool {
        self.GetClassType() == ClassType::kReflectClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:170-170
    pub fn IsShadowValue(&self) -> bool {
        self.GetClassType() == ClassType::kShadowClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:171-171
    pub fn IsStringValue(&self) -> bool {
        self.GetClassType() == ClassType::kStringClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:172-172
    pub fn IsSuperellipseValue(&self) -> bool {
        self.GetClassType() == ClassType::kSuperellipseClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:173-173
    pub fn IsSymbolsValue(&self) -> bool {
        self.GetClassType() == ClassType::kSymbolsClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:174-174
    pub fn IsURIValue(&self) -> bool {
        self.GetClassType() == ClassType::kURIClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:175-175
    pub fn IsURLPatternValue(&self) -> bool {
        self.GetClassType() == ClassType::kURLPatternClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:176-178
    pub fn IsLinearTimingFunctionValue(&self) -> bool {
        self.GetClassType() == ClassType::kLinearTimingFunctionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:179-181
    pub fn IsCubicBezierTimingFunctionValue(&self) -> bool {
        self.GetClassType() == ClassType::kCubicBezierTimingFunctionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:182-184
    pub fn IsStepsTimingFunctionValue(&self) -> bool {
        self.GetClassType() == ClassType::kStepsTimingFunctionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:185-187
    pub fn IsGridTemplateAreasValue(&self) -> bool {
        self.GetClassType() == ClassType::kGridTemplateAreasClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:188-190
    pub fn IsContentDistributionValue(&self) -> bool {
        self.GetClassType() == ClassType::kCSSContentDistributionClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:191-191
    pub fn IsUnicodeRangeValue(&self) -> bool {
        self.GetClassType() == ClassType::kUnicodeRangeClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:192-194
    pub fn IsGridLineNamesValue(&self) -> bool {
        self.GetClassType() == ClassType::kGridLineNamesClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:195-197
    pub fn IsUnparsedDeclaration(&self) -> bool {
        self.GetClassType() == ClassType::kUnparsedDeclarationClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:198-200
    pub fn IsGridAutoRepeatValue(&self) -> bool {
        self.GetClassType() == ClassType::kGridAutoRepeatClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:201-203
    pub fn IsGridIntegerRepeatValue(&self) -> bool {
        self.GetClassType() == ClassType::kGridIntegerRepeatClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:204-206
    pub fn IsGridRepeatValue(&self) -> bool {
        self.IsGridAutoRepeatValue() || self.IsGridIntegerRepeatValue()
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:207-209
    pub fn IsPendingSubstitutionValue(&self) -> bool {
        self.GetClassType() == ClassType::kPendingSubstitutionValueClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:210-212
    pub fn IsPendingSystemFontValue(&self) -> bool {
        self.GetClassType() == ClassType::kPendingSystemFontValueClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:213-216
    pub fn IsInvalidVariableValue(&self) -> bool {
        self.GetClassType() == ClassType::kInvalidVariableValueClass
            || self.GetClassType() == ClassType::kCyclicVariableValueClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:217-219
    pub fn IsCyclicVariableValue(&self) -> bool {
        self.GetClassType() == ClassType::kCyclicVariableValueClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:220-220
    pub fn IsFlipRevertValue(&self) -> bool {
        self.GetClassType() == ClassType::kFlipRevertClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:221-221
    pub fn IsAlternateValue(&self) -> bool {
        self.GetClassType() == ClassType::kAlternateClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:222-222
    pub fn IsAxisValue(&self) -> bool {
        self.GetClassType() == ClassType::kAxisClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:223-225
    pub fn IsShorthandWrapperValue(&self) -> bool {
        self.GetClassType() == ClassType::kKeyframeShorthandClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:226-228
    pub fn IsInitialColorValue(&self) -> bool {
        self.GetClassType() == ClassType::kInitialColorValueClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:229-231
    pub fn IsLightDarkValuePair(&self) -> bool {
        self.GetClassType() == ClassType::kLightDarkValuePairClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:233-233
    pub fn IsScrollValue(&self) -> bool {
        self.GetClassType() == ClassType::kScrollClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:234-234
    pub fn IsViewValue(&self) -> bool {
        self.GetClassType() == ClassType::kViewClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:235-235
    pub fn IsRatioValue(&self) -> bool {
        self.GetClassType() == ClassType::kRatioClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:237-237
    pub fn IsRepeatStyleValue(&self) -> bool {
        self.GetClassType() == ClassType::kRepeatStyleClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:239-241
    pub fn IsRelativeColorValue(&self) -> bool {
        self.GetClassType() == ClassType::kRelativeColorClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:245-247
    pub fn IsUnresolvedColorValue(&self) -> bool {
        self.GetClassType() == ClassType::kUnresolvedColorClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:249-249
    pub fn IsRepeatValue(&self) -> bool {
        self.GetClassType() == ClassType::kRepeatClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:265-265
    pub fn IsScopedValue(&self) -> bool {
        !self.state_.NeedsTreeScopePopulation()
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:267-269
    pub fn IsTriggerAttachmentValue(&self) -> bool {
        self.GetClassType() == ClassType::kTriggerAttachmentClass
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:119-138
    pub fn Create(value: &Length, zoom: f32) -> ValueRef {
        match value.GetType() {
            LengthType::kAuto
            | LengthType::kMinContent
            | LengthType::kMaxContent
            | LengthType::kStretch
            | LengthType::kFitContent
            | LengthType::kContent => crate::css_values::CreateIdentifierFromLength(value),
            LengthType::kPercent
            | LengthType::kFixed
            | LengthType::kCalculated
            | LengthType::kFlex => crate::css_values::CreatePrimitiveFromLength(value, zoom),
            LengthType::kMinIntrinsic | LengthType::kNone | LengthType::kOverlapJoin => {
                unreachable!("NOTREACHED: length type has no CSSValue representation")
            }
        }
    }
    /// Source To<CSSValueList> view of this original native subclass. The
    /// caller must establish IsValueList; no list/value owner is copied.
    pub fn ValueListView(&self) -> &crate::css_values::CSSValueList {
        match &self.payload_ {
            CSSValuePayload::kValueListClass(v) => v,
            CSSValuePayload::kFunctionClass(v) => v.AsValueList(),
            CSSValuePayload::kImageSetClass(v) => v.AsValueList(),
            CSSValuePayload::kGridLineNamesClass(v) => v.AsValueList(),
            CSSValuePayload::kGridAutoRepeatClass(v) => v.AsValueList(),
            CSSValuePayload::kGridIntegerRepeatClass(v) => v.AsValueList(),
            CSSValuePayload::kAxisClass(v) => v.AsValueList(),
            _ => unreachable!("CSSValueList cast requires IsValueList"),
        }
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:140-159
    pub fn HasFailedOrCanceledSubresources(&self) -> bool {
        if self.IsValueList() {
            return self.ValueListView().HasFailedOrCanceledSubresources();
        }
        match &self.payload_ {
            CSSValuePayload::kFontFaceSrcClass(v) => v.HasFailedOrCanceledSubresources(),
            CSSValuePayload::kImageClass(v) => v.HasFailedOrCanceledSubresources(),
            CSSValuePayload::kCrossfadeClass(v) => v.HasFailedOrCanceledSubresources(),
            CSSValuePayload::kImageSetClass(v) => v.HasFailedOrCanceledSubresources(),
            _ => false,
        }
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:161-166
    pub fn MayContainUrl(&self) -> bool {
        if self.IsValueList() {
            return self.ValueListView().MayContainUrl();
        }
        self.IsImageValue() || self.IsURIValue()
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:168-182
    pub fn ReResolveUrl(&self) {
        match &self.payload_ {
            // The image adapter binds source ReResolveURL (uppercase URL).
            CSSValuePayload::kImageClass(v) => v.ReResolveUrl(),
            CSSValuePayload::kURIClass(v) => v.ReResolveUrl(),
            _ if self.IsValueList() => self.ValueListView().ReResolveUrl(),
            _ => {}
        }
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:393-574
    pub fn CssText(&self) -> String {
        match &self.payload_ {
            CSSValuePayload::kAxisClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapeCircleClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapeEllipseClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapePolygonClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapeInsetClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapeRectClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapeXYWHClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBorderImageSliceClass(v) => v.CustomCSSText(),
            CSSValuePayload::kAlphaColorClass(v) => v.CustomCSSText(),
            CSSValuePayload::kColorClass(v) => v.CustomCSSText(),
            CSSValuePayload::kColorMixClass(v) => v.CustomCSSText(),
            CSSValuePayload::kContrastColorClass(v) => v.CustomCSSText(),
            CSSValuePayload::kUnresolvedColorClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCounterClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCounterContentClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCursorImageClass(v) => v.CustomCSSText(),
            CSSValuePayload::kDynamicRangeLimitMixClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFontFaceSrcClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFontFamilyClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFontFeatureClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFontStyleRangeClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFontVariationClass(v) => v.CustomCSSText(),
            CSSValuePayload::kAlternateClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFunctionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kLayoutFunctionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kLinearGradientClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRadialGradientClass(v) => v.CustomCSSText(),
            CSSValuePayload::kConicGradientClass(v) => v.CustomCSSText(),
            CSSValuePayload::kConstantGradientClass(v) => v.CustomCSSText(),
            CSSValuePayload::kColorImageClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCrossfadeClass(v) => v.CustomCSSText(),
            CSSValuePayload::kPaintClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCustomIdentClass(v) => v.CustomCSSText(),
            CSSValuePayload::kImageClass(v) => v.CustomCSSText(),
            CSSValuePayload::kInheritedClass(v) => v.CustomCSSText(),
            CSSValuePayload::kUnsetClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRevertClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRevertLayerClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRevertRuleClass(v) => v.CustomCSSText(),
            CSSValuePayload::kInitialClass(v) => v.CustomCSSText(),
            CSSValuePayload::kGridAutoRepeatClass(v) => v.CustomCSSText(),
            CSSValuePayload::kGridIntegerRepeatClass(v) => v.CustomCSSText(),
            CSSValuePayload::kGridLineNamesClass(v) => v.CustomCSSText(),
            CSSValuePayload::kGridTemplateAreasClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapePathClass(v) => v.CustomCSSText(),
            CSSValuePayload::kBasicShapeShapeClass(v) => v.CustomCSSText(),
            CSSValuePayload::kSuperellipseClass(v) => v.CustomCSSText(),
            CSSValuePayload::kNumericLiteralClass(v) => v.CustomCSSText(),
            CSSValuePayload::kMathFunctionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRayClass(v) => v.CustomCSSText(),
            CSSValuePayload::kIdentifierClass(v) => v.CustomCSSText(),
            CSSValuePayload::kScopedKeywordClass(v) => v.CustomCSSText(),
            CSSValuePayload::kKeyframeShorthandClass(v) => v.CustomCSSText(),
            CSSValuePayload::kInitialColorValueClass(v) => v.CustomCSSText(),
            CSSValuePayload::kQuadClass(v) => v.CustomCSSText(),
            CSSValuePayload::kReflectClass(v) => v.CustomCSSText(),
            CSSValuePayload::kShadowClass(v) => v.CustomCSSText(),
            CSSValuePayload::kStringClass(v) => v.CustomCSSText(),
            CSSValuePayload::kSymbolsClass(v) => v.CustomCSSText(),
            CSSValuePayload::kProgressClass(v) => v.CustomCSSText(),
            CSSValuePayload::kLinearTimingFunctionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCubicBezierTimingFunctionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kStepsTimingFunctionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kUnicodeRangeClass(v) => v.CustomCSSText(),
            CSSValuePayload::kURIClass(v) => v.CustomCSSText(),
            CSSValuePayload::kURLPatternClass(v) => v.CustomCSSText(),
            CSSValuePayload::kValuePairClass(v) => v.CustomCSSText(),
            CSSValuePayload::kValueListClass(v) => v.CustomCSSText(),
            CSSValuePayload::kImageSetTypeClass(v) => v.CustomCSSText(),
            CSSValuePayload::kImageSetOptionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kImageSetClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCSSContentDistributionClass(v) => v.CustomCSSText(),
            CSSValuePayload::kUnparsedDeclarationClass(v) => v.CustomCSSText(),
            CSSValuePayload::kPendingSubstitutionValueClass(v) => v.CustomCSSText(),
            CSSValuePayload::kPendingSystemFontValueClass(v) => v.CustomCSSText(),
            CSSValuePayload::kInvalidVariableValueClass(v) => v.CustomCSSText(),
            CSSValuePayload::kCyclicVariableValueClass(v) => v.CustomCSSText(),
            CSSValuePayload::kFlipRevertClass(v) => v.CustomCSSText(),
            CSSValuePayload::kLightDarkValuePairClass(v) => v.CustomCSSText(),
            CSSValuePayload::kParamValuePairClass(v) => v.CustomCSSText(),
            CSSValuePayload::kScrollClass(v) => v.CustomCSSText(),
            CSSValuePayload::kViewClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRatioClass(v) => v.CustomCSSText(),
            CSSValuePayload::kPaletteMixClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRepeatStyleClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRelativeColorClass(v) => v.CustomCSSText(),
            CSSValuePayload::kRepeatClass(v) => v.CustomCSSText(),
            CSSValuePayload::kTriggerAttachmentClass(v) => v.CustomCSSText(),
        }
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:576-694
    pub fn Hash(&self) -> u32 {
        match &self.payload_ {
            CSSValuePayload::kColorClass(v) => HashInts(self.GetClassType() as u32, v.CustomHash()),
            CSSValuePayload::kCSSContentDistributionClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kCustomIdentClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kIdentifierClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kNumericLiteralClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kBasicShapePathClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kStringClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kUnparsedDeclarationClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kValueListClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kValuePairClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kSuperellipseClass(v) => {
                HashInts(self.GetClassType() as u32, v.CustomHash())
            }
            CSSValuePayload::kInheritedClass(..)
            | CSSValuePayload::kInitialClass(..)
            | CSSValuePayload::kUnsetClass(..)
            | CSSValuePayload::kRevertClass(..)
            | CSSValuePayload::kRevertLayerClass(..)
            | CSSValuePayload::kRevertRuleClass(..) => HashInt(self.GetClassType() as u32),
            CSSValuePayload::kMathFunctionClass(..)
            | CSSValuePayload::kScopedKeywordClass(..)
            | CSSValuePayload::kAlphaColorClass(..)
            | CSSValuePayload::kColorMixClass(..)
            | CSSValuePayload::kContrastColorClass(..)
            | CSSValuePayload::kCounterClass(..)
            | CSSValuePayload::kCounterContentClass(..)
            | CSSValuePayload::kSymbolsClass(..)
            | CSSValuePayload::kQuadClass(..)
            | CSSValuePayload::kURIClass(..)
            | CSSValuePayload::kURLPatternClass(..)
            | CSSValuePayload::kLightDarkValuePairClass(..)
            | CSSValuePayload::kParamValuePairClass(..)
            | CSSValuePayload::kScrollClass(..)
            | CSSValuePayload::kViewClass(..)
            | CSSValuePayload::kRatioClass(..)
            | CSSValuePayload::kRelativeColorClass(..)
            | CSSValuePayload::kBasicShapeCircleClass(..)
            | CSSValuePayload::kBasicShapeEllipseClass(..)
            | CSSValuePayload::kBasicShapePolygonClass(..)
            | CSSValuePayload::kBasicShapeInsetClass(..)
            | CSSValuePayload::kBasicShapeRectClass(..)
            | CSSValuePayload::kBasicShapeXYWHClass(..)
            | CSSValuePayload::kImageClass(..)
            | CSSValuePayload::kCursorImageClass(..)
            | CSSValuePayload::kCrossfadeClass(..)
            | CSSValuePayload::kPaintClass(..)
            | CSSValuePayload::kLinearGradientClass(..)
            | CSSValuePayload::kRadialGradientClass(..)
            | CSSValuePayload::kConicGradientClass(..)
            | CSSValuePayload::kConstantGradientClass(..)
            | CSSValuePayload::kColorImageClass(..)
            | CSSValuePayload::kProgressClass(..)
            | CSSValuePayload::kLinearTimingFunctionClass(..)
            | CSSValuePayload::kCubicBezierTimingFunctionClass(..)
            | CSSValuePayload::kStepsTimingFunctionClass(..)
            | CSSValuePayload::kBorderImageSliceClass(..)
            | CSSValuePayload::kDynamicRangeLimitMixClass(..)
            | CSSValuePayload::kFontFeatureClass(..)
            | CSSValuePayload::kFontFaceSrcClass(..)
            | CSSValuePayload::kFontFamilyClass(..)
            | CSSValuePayload::kFontStyleRangeClass(..)
            | CSSValuePayload::kFontVariationClass(..)
            | CSSValuePayload::kAlternateClass(..)
            | CSSValuePayload::kReflectClass(..)
            | CSSValuePayload::kShadowClass(..)
            | CSSValuePayload::kBasicShapeShapeClass(..)
            | CSSValuePayload::kUnicodeRangeClass(..)
            | CSSValuePayload::kGridTemplateAreasClass(..)
            | CSSValuePayload::kPaletteMixClass(..)
            | CSSValuePayload::kRayClass(..)
            | CSSValuePayload::kPendingSubstitutionValueClass(..)
            | CSSValuePayload::kPendingSystemFontValueClass(..)
            | CSSValuePayload::kInvalidVariableValueClass(..)
            | CSSValuePayload::kCyclicVariableValueClass(..)
            | CSSValuePayload::kFlipRevertClass(..)
            | CSSValuePayload::kLayoutFunctionClass(..)
            | CSSValuePayload::kKeyframeShorthandClass(..)
            | CSSValuePayload::kInitialColorValueClass(..)
            | CSSValuePayload::kImageSetOptionClass(..)
            | CSSValuePayload::kImageSetTypeClass(..)
            | CSSValuePayload::kRepeatStyleClass(..)
            | CSSValuePayload::kFunctionClass(..)
            | CSSValuePayload::kImageSetClass(..)
            | CSSValuePayload::kGridLineNamesClass(..)
            | CSSValuePayload::kGridAutoRepeatClass(..)
            | CSSValuePayload::kGridIntegerRepeatClass(..)
            | CSSValuePayload::kAxisClass(..)
            | CSSValuePayload::kRepeatClass(..)
            | CSSValuePayload::kUnresolvedColorClass(..)
            | CSSValuePayload::kTriggerAttachmentClass(..) => self as *const Self as usize as u32,
        }
    }
    // cpp: third_party/blink/renderer/core/css/css_value.h:259-264
    pub fn EnsureScopedValue<'a>(&'a self, tree_scope: Option<&'a TreeScope>) -> &'a Self {
        if !self.state_.NeedsTreeScopePopulation() {
            return self;
        }
        self.PopulateWithTreeScope(tree_scope)
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:696-717
    pub fn PopulateWithTreeScope<'a>(&'a self, scope: Option<&'a TreeScope>) -> &'a Self {
        match &self.payload_ {
            CSSValuePayload::kScopedKeywordClass(v) => v.PopulateWithTreeScope(scope),
            CSSValuePayload::kCounterContentClass(v) => v.PopulateWithTreeScope(scope),
            CSSValuePayload::kCustomIdentClass(v) => v.PopulateWithTreeScope(scope),
            CSSValuePayload::kMathFunctionClass(v) => v.PopulateWithTreeScope(scope),
            CSSValuePayload::kValueListClass(v) => v.PopulateWithTreeScope(scope),
            CSSValuePayload::kTriggerAttachmentClass(v) => v.PopulateWithTreeScope(scope),
            _ => unreachable!("NOTREACHED: class cannot populate with tree scope"),
        }
    }
    // cpp: third_party/blink/renderer/core/css/css_value.cc:1185-1334
    pub fn HasRandomFunctions(&self) -> bool {
        match &self.payload_ {
            CSSValuePayload::kMathFunctionClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kUnresolvedColorClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kColorMixClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kRelativeColorClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kAlphaColorClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kContrastColorClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kPaletteMixClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kCustomIdentClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kValueListClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kAxisClass(v) => v.AsValueList().HasRandomFunctions(),
            CSSValuePayload::kFunctionClass(v) => v.AsValueList().HasRandomFunctions(),
            CSSValuePayload::kGridLineNamesClass(v) => v.AsValueList().HasRandomFunctions(),
            CSSValuePayload::kRepeatClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kValuePairClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kLightDarkValuePairClass(v) => v.AsValuePair().HasRandomFunctions(),
            CSSValuePayload::kParamValuePairClass(v) => v.AsValuePair().HasRandomFunctions(),
            CSSValuePayload::kGridIntegerRepeatClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kFontFeatureClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kFontStyleRangeClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kFontVariationClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kLayoutFunctionClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kAlternateClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kTriggerAttachmentClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kSuperellipseClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kPaintClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kCounterClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kCounterContentClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kQuadClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kScrollClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kViewClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kRatioClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kCrossfadeClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBorderImageSliceClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kReflectClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kImageSetOptionClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kImageSetClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kRepeatStyleClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kDynamicRangeLimitMixClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapeCircleClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapeEllipseClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapePolygonClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapeInsetClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapeRectClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapeXYWHClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kBasicShapeShapeClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kLinearGradientClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kRadialGradientClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kConicGradientClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kConstantGradientClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kColorImageClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kStepsTimingFunctionClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kShadowClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kRayClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kUnparsedDeclarationClass(v) => v.HasRandomFunctions(),
            CSSValuePayload::kInheritedClass(..) => false,
            CSSValuePayload::kInitialClass(..) => false,
            CSSValuePayload::kUnsetClass(..) => false,
            CSSValuePayload::kRevertClass(..) => false,
            CSSValuePayload::kRevertLayerClass(..) => false,
            CSSValuePayload::kRevertRuleClass(..) => false,
            CSSValuePayload::kURIClass(..) => false,
            CSSValuePayload::kURLPatternClass(..) => false,
            CSSValuePayload::kColorClass(..) => false,
            CSSValuePayload::kStringClass(..) => false,
            CSSValuePayload::kBasicShapePathClass(..) => false,
            CSSValuePayload::kCSSContentDistributionClass(..) => false,
            CSSValuePayload::kImageClass(..) => false,
            CSSValuePayload::kCursorImageClass(..) => false,
            CSSValuePayload::kProgressClass(..) => false,
            CSSValuePayload::kLinearTimingFunctionClass(..) => false,
            CSSValuePayload::kCubicBezierTimingFunctionClass(..) => false,
            CSSValuePayload::kFontFaceSrcClass(..) => false,
            CSSValuePayload::kFontFamilyClass(..) => false,
            CSSValuePayload::kUnicodeRangeClass(..) => false,
            CSSValuePayload::kGridTemplateAreasClass(..) => false,
            CSSValuePayload::kPendingSubstitutionValueClass(..) => false,
            CSSValuePayload::kPendingSystemFontValueClass(..) => false,
            CSSValuePayload::kInvalidVariableValueClass(..) => false,
            CSSValuePayload::kCyclicVariableValueClass(..) => false,
            CSSValuePayload::kFlipRevertClass(..) => false,
            CSSValuePayload::kKeyframeShorthandClass(..) => false,
            CSSValuePayload::kInitialColorValueClass(..) => false,
            CSSValuePayload::kImageSetTypeClass(..) => false,
            CSSValuePayload::kGridAutoRepeatClass(..) => false,
            CSSValuePayload::kScopedKeywordClass(..) => false,
            CSSValuePayload::kNumericLiteralClass(..) => false,
            CSSValuePayload::kSymbolsClass(..) => false,
            CSSValuePayload::kIdentifierClass(..) => false,
        }
    }
}
// cpp: third_party/blink/renderer/core/css/css_value.cc:183-391
impl PartialEq for CSSValue {
    fn eq(&self, other: &Self) -> bool {
        if self.GetClassType() != other.GetClassType() {
            return false;
        }
        // CSSCustomIdentValue::Equals (cc118-126) reads its CSSValue base
        // scope-population bit before comparing original TreeScope identity.
        if matches!(self.payload_, CSSValuePayload::kCustomIdentClass(_))
            && self.IsScopedValue() != other.IsScopedValue()
        {
            return false;
        }
        match (&self.payload_, &other.payload_) {
            (CSSValuePayload::kAxisClass(a), CSSValuePayload::kAxisClass(b)) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapeCircleClass(a),
                CSSValuePayload::kBasicShapeCircleClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapeEllipseClass(a),
                CSSValuePayload::kBasicShapeEllipseClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapePolygonClass(a),
                CSSValuePayload::kBasicShapePolygonClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapeInsetClass(a),
                CSSValuePayload::kBasicShapeInsetClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapeRectClass(a),
                CSSValuePayload::kBasicShapeRectClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapeXYWHClass(a),
                CSSValuePayload::kBasicShapeXYWHClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBorderImageSliceClass(a),
                CSSValuePayload::kBorderImageSliceClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kAlphaColorClass(a), CSSValuePayload::kAlphaColorClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kColorClass(a), CSSValuePayload::kColorClass(b)) => a.Equals(b),
            (CSSValuePayload::kColorMixClass(a), CSSValuePayload::kColorMixClass(b)) => a.Equals(b),
            (CSSValuePayload::kContrastColorClass(a), CSSValuePayload::kContrastColorClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kUnresolvedColorClass(a),
                CSSValuePayload::kUnresolvedColorClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kCounterClass(a), CSSValuePayload::kCounterClass(b)) => a.Equals(b),
            (
                CSSValuePayload::kCounterContentClass(a),
                CSSValuePayload::kCounterContentClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kCursorImageClass(a), CSSValuePayload::kCursorImageClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kDynamicRangeLimitMixClass(a),
                CSSValuePayload::kDynamicRangeLimitMixClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kFontFaceSrcClass(a), CSSValuePayload::kFontFaceSrcClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kFontFamilyClass(a), CSSValuePayload::kFontFamilyClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kFontFeatureClass(a), CSSValuePayload::kFontFeatureClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kFontStyleRangeClass(a),
                CSSValuePayload::kFontStyleRangeClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kFontVariationClass(a), CSSValuePayload::kFontVariationClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kAlternateClass(a), CSSValuePayload::kAlternateClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kFunctionClass(a), CSSValuePayload::kFunctionClass(b)) => a.Equals(b),
            (
                CSSValuePayload::kLayoutFunctionClass(a),
                CSSValuePayload::kLayoutFunctionClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kLinearGradientClass(a),
                CSSValuePayload::kLinearGradientClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kRadialGradientClass(a),
                CSSValuePayload::kRadialGradientClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kConicGradientClass(a), CSSValuePayload::kConicGradientClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kCrossfadeClass(a), CSSValuePayload::kCrossfadeClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kConstantGradientClass(a),
                CSSValuePayload::kConstantGradientClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kColorImageClass(a), CSSValuePayload::kColorImageClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kPaintClass(a), CSSValuePayload::kPaintClass(b)) => a.Equals(b),
            (CSSValuePayload::kCustomIdentClass(a), CSSValuePayload::kCustomIdentClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kImageClass(a), CSSValuePayload::kImageClass(b)) => a.Equals(b),
            (CSSValuePayload::kInheritedClass(a), CSSValuePayload::kInheritedClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kInitialClass(a), CSSValuePayload::kInitialClass(b)) => a.Equals(b),
            (CSSValuePayload::kUnsetClass(a), CSSValuePayload::kUnsetClass(b)) => a.Equals(b),
            (CSSValuePayload::kRevertClass(a), CSSValuePayload::kRevertClass(b)) => a.Equals(b),
            (CSSValuePayload::kRevertLayerClass(a), CSSValuePayload::kRevertLayerClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kRevertRuleClass(a), CSSValuePayload::kRevertRuleClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kGridAutoRepeatClass(a),
                CSSValuePayload::kGridAutoRepeatClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kGridIntegerRepeatClass(a),
                CSSValuePayload::kGridIntegerRepeatClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kGridLineNamesClass(a), CSSValuePayload::kGridLineNamesClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kGridTemplateAreasClass(a),
                CSSValuePayload::kGridTemplateAreasClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapePathClass(a),
                CSSValuePayload::kBasicShapePathClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kBasicShapeShapeClass(a),
                CSSValuePayload::kBasicShapeShapeClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kSuperellipseClass(a), CSSValuePayload::kSuperellipseClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kNumericLiteralClass(a),
                CSSValuePayload::kNumericLiteralClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kMathFunctionClass(a), CSSValuePayload::kMathFunctionClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kRayClass(a), CSSValuePayload::kRayClass(b)) => a.Equals(b),
            (CSSValuePayload::kIdentifierClass(a), CSSValuePayload::kIdentifierClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kScopedKeywordClass(a), CSSValuePayload::kScopedKeywordClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kKeyframeShorthandClass(a),
                CSSValuePayload::kKeyframeShorthandClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kInitialColorValueClass(a),
                CSSValuePayload::kInitialColorValueClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kQuadClass(a), CSSValuePayload::kQuadClass(b)) => a.Equals(b),
            (CSSValuePayload::kReflectClass(a), CSSValuePayload::kReflectClass(b)) => a.Equals(b),
            (CSSValuePayload::kShadowClass(a), CSSValuePayload::kShadowClass(b)) => a.Equals(b),
            (CSSValuePayload::kStringClass(a), CSSValuePayload::kStringClass(b)) => a.Equals(b),
            (CSSValuePayload::kSymbolsClass(a), CSSValuePayload::kSymbolsClass(b)) => a.Equals(b),
            (CSSValuePayload::kProgressClass(a), CSSValuePayload::kProgressClass(b)) => a.Equals(b),
            (
                CSSValuePayload::kLinearTimingFunctionClass(a),
                CSSValuePayload::kLinearTimingFunctionClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kCubicBezierTimingFunctionClass(a),
                CSSValuePayload::kCubicBezierTimingFunctionClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kStepsTimingFunctionClass(a),
                CSSValuePayload::kStepsTimingFunctionClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kUnicodeRangeClass(a), CSSValuePayload::kUnicodeRangeClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kURIClass(a), CSSValuePayload::kURIClass(b)) => a.Equals(b),
            (CSSValuePayload::kURLPatternClass(a), CSSValuePayload::kURLPatternClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kValueListClass(a), CSSValuePayload::kValueListClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kValuePairClass(a), CSSValuePayload::kValuePairClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kImageSetTypeClass(a), CSSValuePayload::kImageSetTypeClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kImageSetOptionClass(a),
                CSSValuePayload::kImageSetOptionClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kImageSetClass(a), CSSValuePayload::kImageSetClass(b)) => a.Equals(b),
            (
                CSSValuePayload::kCSSContentDistributionClass(a),
                CSSValuePayload::kCSSContentDistributionClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kUnparsedDeclarationClass(a),
                CSSValuePayload::kUnparsedDeclarationClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kPendingSubstitutionValueClass(a),
                CSSValuePayload::kPendingSubstitutionValueClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kPendingSystemFontValueClass(a),
                CSSValuePayload::kPendingSystemFontValueClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kInvalidVariableValueClass(a),
                CSSValuePayload::kInvalidVariableValueClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kCyclicVariableValueClass(a),
                CSSValuePayload::kCyclicVariableValueClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kFlipRevertClass(a), CSSValuePayload::kFlipRevertClass(b)) => {
                a.Equals(b)
            }
            (
                CSSValuePayload::kLightDarkValuePairClass(a),
                CSSValuePayload::kLightDarkValuePairClass(b),
            ) => a.Equals(b),
            (
                CSSValuePayload::kParamValuePairClass(a),
                CSSValuePayload::kParamValuePairClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kScrollClass(a), CSSValuePayload::kScrollClass(b)) => a.Equals(b),
            (
                CSSValuePayload::kTriggerAttachmentClass(a),
                CSSValuePayload::kTriggerAttachmentClass(b),
            ) => a.Equals(b),
            (CSSValuePayload::kViewClass(a), CSSValuePayload::kViewClass(b)) => a.Equals(b),
            (CSSValuePayload::kRatioClass(a), CSSValuePayload::kRatioClass(b)) => a.Equals(b),
            (CSSValuePayload::kPaletteMixClass(a), CSSValuePayload::kPaletteMixClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kRepeatStyleClass(a), CSSValuePayload::kRepeatStyleClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kRelativeColorClass(a), CSSValuePayload::kRelativeColorClass(b)) => {
                a.Equals(b)
            }
            (CSSValuePayload::kRepeatClass(a), CSSValuePayload::kRepeatClass(b)) => a.Equals(b),
            _ => unreachable!("same ClassType must contain matching typed payloads"),
        }
    }
}

fn ValuesEquivalent<V: PartialEq>(first: Option<&V>, second: Option<&V>) -> bool {
    match (first, second) {
        (Some(a), Some(b)) => std::ptr::eq(a, b) || a == b,
        (None, None) => true,
        _ => false,
    }
}
// cpp: third_party/blink/renderer/core/css/css_value.h:449-464
pub fn CompareCSSValueVector<V: PartialEq>(
    first: &[Option<Rc<V>>],
    second: &[Option<Rc<V>>],
) -> bool {
    if first.len() != second.len() {
        return false;
    }
    for (a, b) in first.iter().zip(second) {
        if !ValuesEquivalent(a.as_deref(), b.as_deref()) {
            return false;
        }
    }
    true
}
// cpp: third_party/blink/renderer/core/css/css_value.h:467-478
// Source implementation skips leading nulls, despite its stronger comment.
// Once a non-null first value exists, any subsequent null is unequal.
pub fn AllCSSValuesEqual<'a>(
    values: impl IntoIterator<Item = Option<&'a CSSValue>>,
) -> bool {
    let mut first = None;
    for value in values {
        if first.is_none() {
            first = value;
        } else if !ValuesEquivalent(first, value) {
            return false;
        }
    }
    first.is_some()
}

