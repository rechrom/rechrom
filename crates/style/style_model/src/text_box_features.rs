// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium stable Exposure for text-box/spacing properties.
#![allow(non_snake_case)]
pub fn IsExposed(id: style_values::CSSPropertyID) -> bool {
    use style_values::CSSPropertyID::*;
    // runtime_enabled_features.json5:2020-2023 experimental,2048-2051 test.
    // These flags have no production ExecutionContext/host override adapter.
    (id != kTextDecorationInset
        || foundation::RuntimeEnabledFeatures::CSSTextDecorationInsetEnabled())
        && id != kTextSpacing
        && (id != kTextFit || foundation::RuntimeEnabledFeatures::CssTextFitEnabled())
}
