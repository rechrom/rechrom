// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! runtime_enabled_features.json5:1615-1616 stable CSSDynamicRangeLimit;
//! 1641-1643 experimental CSSGridLanesLayout. Interest delays have no gate.
#![allow(non_snake_case)]
pub fn IsExposed(id: style_values::CSSPropertyID) -> bool {
    !matches!(
        id,
        style_values::CSSPropertyID::kFlowTolerance
            | style_values::CSSPropertyID::kGridLanes
            | style_values::CSSPropertyID::kGridLanesDirection
            | style_values::CSSPropertyID::kGridLanesPack
    )
}
