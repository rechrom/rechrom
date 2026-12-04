//! Invalidation-owned admission of retained attachment inputs.

use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

use super::AttachmentInput;

// Compare attachment inputs without constructing another owned style.
// Chromium ComputedStyle differences are checked independently by the
// caller, as in LayoutObject::SetStyle. Keep this destructuring exhaustive
// when inputs grow.
#[inline(never)]
pub(super) fn NonStyleInputsEqual(new: &AttachmentInput, old: &AttachmentInput) -> bool {
    let AttachmentInput {
        id,
        kind,
        style_generated,
        computed_style: _,
        style: _,
        resources: _,
        text,
        first_line_computed_style: _,
        first_line_style,
        first_line_resources: _,
        identity,
    } = new;
    *id == old.id
        && *kind == old.kind
        && *style_generated == old.style_generated
        && *text == old.text
        && *first_line_style == old.first_line_style
        && *identity == old.identity
}

#[inline(never)]
pub(super) fn RetainInputStyles(
    input: &AttachmentInput,
    effective_computed_style: *const StyleComputedStyle,
) -> Vec<Persistent<StyleComputedStyle>> {
    let mut roots: Vec<Persistent<StyleComputedStyle>> = Vec::new();
    for style in [
        input.computed_style,
        effective_computed_style,
        input.first_line_computed_style,
    ] {
        if !style.is_null() && !roots.iter().any(|root| root.Get().cast_const() == style) {
            roots.push(Persistent::from_ptr(style.cast_mut()));
        }
    }
    roots
}

/// In-place counterpart of RetainInputStyles for an existing record: the
/// same distinct, ordered roots, reusing the record's Persistent handles
/// (cppgc BasicPersistent::Assign reuses a non-null handle's node) rather
/// than allocating and registering a new root set for every restyle.
#[inline(never)]
pub(super) fn RefreshInputStyleRoots(
    roots: &mut Vec<Persistent<StyleComputedStyle>>,
    styles: [*const StyleComputedStyle; 3],
) {
    let mut count = 0;
    for style in styles {
        if style.is_null() || roots[..count].iter().any(|root| root.Get().cast_const() == style) {
            continue;
        }
        if count < roots.len() {
            roots[count].Assign(style.cast_mut());
        } else {
            roots.push(Persistent::from_ptr(style.cast_mut()));
        }
        count += 1;
    }
    roots.truncate(count);
}
