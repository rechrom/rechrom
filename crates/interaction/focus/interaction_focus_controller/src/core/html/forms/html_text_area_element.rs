// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_text_area_element.cc:893-896
// (the native arrow-key virtual); interaction_default re-exports it.

// Source: html_text_area_element.cc:893-896.
pub fn NativeArrowKeyAxes() -> dom_values::focusgroup_flags::FocusgroupFlags {
    use dom_values::focusgroup_flags::FocusgroupFlags as F;
    F::kInline | F::kBlock
}
