// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_select_element.cc:1576-1580
// (the native arrow-key virtual); interaction_default re-exports it.

// Source: html_select_element.cc:1576-1580.
pub fn NativeArrowKeyAxes() -> dom_values::focusgroup_flags::FocusgroupFlags {
    use dom_values::focusgroup_flags::FocusgroupFlags as F;
    F::kInline | F::kBlock
}
