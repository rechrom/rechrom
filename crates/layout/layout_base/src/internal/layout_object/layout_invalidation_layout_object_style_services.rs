//! LayoutObject element refresh and pseudo-style services.

use super::*;

impl LayoutObject {
    // cpp: layoutng/internal/layout_object.h:2155-2155
    pub fn UpdateFromElementBase(&mut self) {
        self.CheckIsNotDestroyed();
    }

    #[inline(never)]
    pub fn UpdateFromElement(&mut self) {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectUpdateFromElement(self) }
    }

    // cpp: layoutng/internal/layout_object.h:3491-3491
    pub(crate) fn FirstLineStyleWithoutFallback(&self) -> *const ComputedStyle {
        unsafe { LayoutObjectFirstLineStyleWithoutFallbackProvider(self) }
    }

    // cpp: layoutng/internal/layout_object.h:1671-1671
    pub fn GetCachedPseudoElementStyle(&self, pseudo_id: PseudoId) -> *const ComputedStyle {
        unsafe { LayoutObjectGetCachedPseudoElementStyleProvider(self, pseudo_id) }
    }

    // cpp: layoutng/internal/layout_object.h:2218-2219
    #[inline(never)]
    pub fn SetModifiedStyleOutsideStyleRecalc(
        &mut self,
        style: *const ComputedStyle,
        apply_changes: ApplyStyleChanges,
    ) {
        // Chromium layout_object.cc:5646-5657 installs the same ComputedStyle
        // owner on the LayoutObject and on its Element. Here the Element's
        // style is owned by the DOM (StyleEngine stores it on the node), and
        // the caller that modifies the style outside recalc writes it there.
        self.CheckIsNotDestroyed();
        self.SetStyleWithChanges(style, apply_changes);
    }
}
