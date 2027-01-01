//! Invalidation-owned comparison of attached style inputs.

use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use layout_style::style::computed_style_base::ComputedStyleBase;

/// Whether replacing an attached ComputedStyle keeps the LayoutObject's
/// geometry: LayoutObject::SetStyle's StyleDifference
/// (core/layout/layout_object.cc:2991-3030, ComputedStyle::VisualInvalidationDiff,
/// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). SVG resource content
/// changes reach their clients through the resource containers
/// (SVGResourceInvalidation), not through this comparison.
/// `field_diff` is `ComputedStyleBase::FieldInvalidationDiff(old, new)` when
/// the caller already classified this replacement.
// Keep the sampled symbol package-qualified.
#[inline(never)]
pub(crate) fn AttachedStyleLayoutEquivalent(
    object: &crate::internal::layout_object::LayoutObject,
    old_style: *const StyleComputedStyle,
    new_style: *const StyleComputedStyle,
    field_diff: Option<u64>,
) -> bool {
    let (Some(old), Some(new)) = (unsafe { old_style.as_ref() }, unsafe { new_style.as_ref() })
    else {
        return old_style == new_style;
    };
    if !std::ptr::eq(old, new) {
        // Blink fragmentation_utils.cc:156-185 uses the page name to
        // choose forced breaks. Our print mode can retain the fragment
        // tree across style edits, even when the generated field diff
        // is empty (css_properties.json5:5189-5201).
        if old.Page() != new.Page() && object.DocumentLayoutFacts().print_page_area.is_some() {
            return false;
        }
        // Chromium styles are immutable and retained by the input owner for
        // the layout tree update.
        let fields =
            field_diff.unwrap_or_else(|| ComputedStyleBase::FieldInvalidationDiff(old, new));
        if old.VisualInvalidationDiffNeedsLayout(new, fields) {
            return false;
        }
    }
    true
}
