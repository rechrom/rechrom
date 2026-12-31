// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! cpp: third_party/blink/renderer/core/layout/layout_theme.cc
// ---- LayoutTheme::AdjustStyle (layout_theme.cc:84-125,194-365,485-570) ----
// Common platform-neutral theme adjustment for retained HTML form-control
// owners, run by StyleAdjuster::AdjustStyleForAppearance
// (style_adjuster.cc:1423-1458) from StyleResolver.
#![allow(non_snake_case)]

mod engine;

pub use engine::{ControlAppearanceContext, ControlAppearanceEngine, IControlAppearanceEngine};
