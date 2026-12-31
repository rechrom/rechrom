// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_input_element.cc:2559-2569
// (the native arrow-key virtual). The rest of HTMLInputElement stays in
// interaction_default, which re-exports this.

// Source: html_input_element.cc:2559-2569. Scalar leaf also used by live DOM
// focus navigation, without constructing unrelated event-handler adapters.
pub fn NativeArrowKeyAxes(
    is_text_field: bool,
    is_steppable: bool,
    is_radio: bool,
    base: &crate::core::page::focus_navigation_owner::NativeArrowKeyElement<'_, '_>,
) -> dom_values::focusgroup_flags::FocusgroupFlags {
    use dom_values::focusgroup_flags::FocusgroupFlags as F;
    if is_text_field || is_steppable || is_radio {
        F::kInline | F::kBlock
    } else {
        crate::core::html::html_element::NativeArrowKeyAxes(base)
    }
}
