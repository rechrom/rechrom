// Copyright 2019 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// cpp: third_party/blink/renderer/core/css/properties/css_exposure.h:9-28

// Describes whether a property is exposed to author/user style sheets,
// UA style sheets, or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CSSExposure {
    // The property can't be used anywhere, i.e. it's disabled.
    kNone,
    // The property may be used in UA stylesheets, but not in author and user
    // stylesheets, and is otherwise not visible to the author.
    kUA,
    // The property is web exposed and available everywhere.
    kWeb,
}

/// Rechrom capability gate shared by CSSOM and supports queries. Parsing
/// position-try descriptors is insufficient: OutOfFlowLayoutPart's style
/// iterator cannot yet resolve a second candidate via UpdateStyleForOutOfFlow.
/// Keep the parser and computed representation available to the style engine.
pub fn HasPropertyImplementation(id: style_values::CSSPropertyID) -> bool {
    use style_values::CSSPropertyID::*;
    (id == kVariable || crate::css_registry::CSS_REGISTRY.HasBuiltin(id))
        && !matches!(id, kPositionTry | kPositionTryFallbacks | kPositionTryOrder)
}

pub fn IsUAExposed(exposure: CSSExposure) -> bool {
    exposure >= CSSExposure::kUA
}

pub fn IsWebExposed(exposure: CSSExposure) -> bool {
    exposure == CSSExposure::kWeb
}

// cpp: third_party/blink/renderer/core/css/properties/css_exposure_test.cc:10-20
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn IsUAExposedTest() {
        assert!(!IsUAExposed(CSSExposure::kNone));
        assert!(IsUAExposed(CSSExposure::kUA));
        assert!(IsUAExposed(CSSExposure::kWeb));
    }

    #[test]
    fn IsWebExposedTest() {
        assert!(!IsWebExposed(CSSExposure::kNone));
        assert!(!IsWebExposed(CSSExposure::kUA));
        assert!(IsWebExposed(CSSExposure::kWeb));
    }
}
