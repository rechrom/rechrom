// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/html_element.cc:4163-4169
// (HTMLElement's native arrow-key virtual, read by focusgroup navigation).
// HTMLElement's default-action ranges stay in interaction_default's
// core/html/html_element.rs, which re-exports this.

// Source: html_element.cc:4163-4169.
pub fn NativeArrowKeyAxes(
    state: &crate::core::page::focus_navigation_owner::NativeArrowKeyElement<'_, '_>,
) -> dom_values::focusgroup_flags::FocusgroupFlags {
    use dom_values::focusgroup_flags::FocusgroupFlags as F;
    if state.IsContentEditableForBinding() {
        F::kInline | F::kBlock
    } else {
        crate::core::dom::element::NativeArrowKeyAxes(state)
    }
}
