//! Invalidation-owned comparison of attached style inputs.

use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use layout_style::style::computed_style_base::ComputedStyleBase;

use super::StyleResourceData;

/// Whether replacing an attached ComputedStyle and its document resource
/// bindings keeps the LayoutObject's geometry: LayoutObject::SetStyle's
/// StyleDifference (core/layout/layout_object.cc:2991-3030,
/// ComputedStyle::VisualInvalidationDiff, Chromium
/// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) plus the SVG resource client
/// edge, which changes geometry only for a style that references a resource.
/// `field_diff` is `ComputedStyleBase::FieldInvalidationDiff(old, new)` when
/// the caller already classified this replacement.
// Keep the sampled symbol package-qualified.
#[inline(never)]
pub(crate) fn AttachedStyleLayoutEquivalent(
    old_style: *const StyleComputedStyle,
    old_resources: &StyleResourceData,
    new_style: *const StyleComputedStyle,
    new_resources: &StyleResourceData,
    field_diff: Option<u64>,
) -> bool {
    let (Some(old), Some(new)) = (unsafe { old_style.as_ref() }, unsafe { new_style.as_ref() })
    else {
        return old_style == new_style
            && old_resources.svg_clip_resources == new_resources.svg_clip_resources;
    };
    if !std::ptr::eq(old, new) {
        // Chromium styles are immutable and retained by the input owner for
        // the layout tree update.
        let fields =
            field_diff.unwrap_or_else(|| ComputedStyleBase::FieldInvalidationDiff(old, new));
        if old.VisualInvalidationDiffNeedsLayout(new, fields) {
            return false;
        }
    }
    // Every element carries its native scoped resource identity, including
    // resource definitions. A resource generation affects geometry only for
    // actual reference clients; ordinary elements must not relayout because
    // another SVG resource changed elsewhere in the document.
    !(StyleReferencesSvgResource(old) || StyleReferencesSvgResource(new))
        || old_resources.svg_clip_resources == new_resources.svg_clip_resources
}

/// Chromium invalidates SVG resources through explicit client edges.  The
/// document snapshot is carried by every attached style's resource bindings
/// so definitions keep stable scope/generation identity, but a generation
/// change only affects a style which can actually consume an SVG resource.
pub(crate) fn StyleReferencesSvgResource(style: &StyleComputedStyle) -> bool {
    style.HasMarkers()
        || style.HasMask()
        || style.FillPaint().HasUrl()
        || style.StrokePaint().HasUrl()
        || style.ClipPath().is_some()
        || style.Filter().HasReferenceFilter()
        || style.BackdropFilter().HasReferenceFilter()
}
