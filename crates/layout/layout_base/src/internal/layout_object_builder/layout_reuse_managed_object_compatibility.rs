//! Reuse-owned admission for retaining an existing source LayoutObject.

use super::*;

impl LayoutObjectTreeStorage {
    /// `new_style` is the ComputedStyle the object would take.
    #[inline(always)]
    pub(super) fn Compatible(
        old: &ManagedObject,
        parent: *mut LayoutObject,
        input: &AttachmentInput,
        new_style: *const StyleComputedStyle,
    ) -> bool {
        managed_object_compatible(old, parent, input, new_style)
    }

    #[inline(always)]
    pub(super) fn StyleUpdateCompatible(
        old: &ManagedObject,
        parent: *mut LayoutObject,
        input: &AttachmentInput,
        new_style: *const StyleComputedStyle,
    ) -> bool {
        managed_style_update_compatible(old, parent, input, new_style)
    }
}

// Element::CreateLayoutObject chooses the LayoutObject class from the
// element (its `kind` and [`ElementLayoutIdentity`]) and the style's display,
// initial-letter and timeline-trigger facts; a change of any of them
// reattaches the element (ComputedStyle::NeedsReattachLayoutTree,
// core/style/computed_style.cc).
#[inline(never)]
fn object_kind_compatible(
    old: &ManagedObject,
    parent: *mut LayoutObject,
    input: &AttachmentInput,
    new_style: *const StyleComputedStyle,
) -> bool {
    let canonical_kind_compatible =
        match (unsafe { old.effective_computed_style.as_ref() }, unsafe { new_style.as_ref() }) {
            (Some(old_style), Some(new_style)) => {
                let old_animations = unsafe { old_style.Animations().Get().as_ref() };
                let new_animations = unsafe { new_style.Animations().Get().as_ref() };
                old_style.Display() == new_style.Display()
                    && old_style.InitialLetter() == new_style.InitialLetter()
                    && match (old_animations, new_animations) {
                        (Some(old), Some(new)) => old.TimelineTriggerNamesMatch(new),
                        (None, None) => true,
                        (Some(old), None) | (None, Some(old)) => old
                            .TimelineTriggerNameList()
                            .iter()
                            .all(|name| name.Get().is_null()),
                    }
            }
            _ => false,
        };
    old.parent == parent
        && old.input.kind == input.kind
        // LayoutTextFragment keeps the source string and UTF-16 range.
        // Reattach a changed split instead of ForceSetText on a fragment
        // (first_letter_pseudo_element.cc:329-355,445-505).
        && ((old.input.text.first_letter.is_none() && input.text.first_letter.is_none())
            || old.input.text == input.text)
        && old.input.identity == input.identity
        && canonical_kind_compatible
}

#[inline(never)]
fn managed_object_compatible(
    old: &ManagedObject,
    parent: *mut LayoutObject,
    input: &AttachmentInput,
    new_style: *const StyleComputedStyle,
) -> bool {
    if !object_kind_compatible(old, parent, input, new_style) {
        return false;
    }
    match (unsafe { old.effective_computed_style.as_ref() }, unsafe { new_style.as_ref() }) {
        (Some(old), Some(new)) => {
            old.GetPosition() == new.GetPosition() && old.Floating() == new.Floating()
        }
        _ => false,
    }
}

// cpp: ComputedStyle::NeedsReinsertLayoutTree; Element::RecalcOwnStyle.
// Position changes do not change the LayoutObject class. Blink updates the
// resident object through SetStyle, reinserting it only when it crosses the
// in-flow/out-of-flow boundary (or changes float participation in-flow).
#[inline(never)]
fn managed_style_update_compatible(
    old: &ManagedObject,
    parent: *mut LayoutObject,
    input: &AttachmentInput,
    new_style: *const StyleComputedStyle,
) -> bool {
    if !object_kind_compatible(old, parent, input, new_style) {
        return false;
    }
    match (unsafe { old.effective_computed_style.as_ref() }, unsafe { new_style.as_ref() }) {
        (Some(old_style), Some(new_style)) => {
            !StyleComputedStyle::NeedsReinsertLayoutTree(old_style, new_style)
        }
        _ => false,
    }
}
