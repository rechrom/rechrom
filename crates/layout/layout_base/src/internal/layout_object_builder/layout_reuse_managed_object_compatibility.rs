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
    // Text::UpdateTextLayoutObject / ShouldUpdateLayoutByReattaching
    // (core/dom/text.cc:479-487,520-528). This also applies to the full
    // fragment left on a Text node after the first letter moved elsewhere.
    #[cfg(feature = "translation_in_progress")]
    if old.input.kind == NodeKind::kText && old.input.text.content != input.text.content {
        if unsafe { &*old.object }.WasDestroyedForTreeUpdate() {
            return false;
        }
        if let Some(fragment) = unsafe {
            DynamicTo::<crate::layout_text_fragment::LayoutTextFragment>(old.object).as_ref()
        } {
            if fragment.GetFirstLetterPseudoElement().is_some()
                || !fragment.IsRemainingTextLayoutObject()
            {
                return false;
            }
        }
    }
    let canonical_kind_compatible =
        match (unsafe { old.effective_computed_style.as_ref() }, unsafe { new_style.as_ref() }) {
            (Some(old_style), Some(new_style)) => {
                let old_animations = unsafe { old_style.Animations().Get().as_ref() };
                let new_animations = unsafe { new_style.Animations().Get().as_ref() };
                use layout_style::style::computed_style_constants::PseudoId;
                old_style.Display() == new_style.Display()
                    // ComputedStyle::NeedsReattachLayoutTree (computed_style.cc:316-322).
                    && old_style.HasPseudoElementStyle(PseudoId::kPseudoIdFirstLetter)
                        == new_style.HasPseudoElementStyle(PseudoId::kPseudoIdFirstLetter)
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
        // FirstLetterPseudoElement::DetachLayoutTree leaves the remaining
        // fragment on its Text node when the letter moves to another node
        // (first_letter_pseudo_element.cc:408-421). A new split still goes
        // through AttachFirstLetterTextLayoutObjects (445-520).
        && match (&old.input.text.source, &input.text.source) {
            (TextSource::Ordinary, TextSource::Ordinary) => true,
            (TextSource::FirstLetter(part), TextSource::Ordinary) => {
                part.remaining && !old.input.style_generated
            }
            // A different content declaration must construct a new
            // LayoutCounter, even if it occupies the same ordinal slot.
            _ => old.input.text == input.text,
        }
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
