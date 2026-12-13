//! Element::checkVisibility (core/dom/element.cc:13411-13498 at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the element's committed
//! ComputedStyle owners, its LayoutObject slot and the flat-tree
//! DisplayLockContexts. The caller ran Document::UpdateStyleAndLayoutTree
//! (the binding's style door) first.
use super::*;

/// CheckVisibilityOptions (element.idl): `check_opacity` is checkOpacity or
/// opacityProperty, `check_visibility_css` is checkVisibilityCSS or
/// visibilityProperty (CheckVisibilityExtraProperties ships as stable at
/// the pinned revision, so the aliases always count).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckVisibilityOptions {
    pub check_opacity: bool,
    pub check_visibility_css: bool,
    pub content_visibility_auto: bool,
}

impl PersistentDocument {
    /// Element::checkVisibility after its style update. `element` is an
    /// element of this arena.
    pub fn CheckVisibility(&self, element: usize, options: CheckVisibilityOptions) -> bool {
        // content-visibility: auto. A locked flat-tree ancestor preventing
        // paint (DisplayLockUtilities::IsDisplayLockedPreventingPaint)
        // means invisible, whatever the lock's reason.
        if options.content_visibility_auto && self.LockedAncestorPreventingPaintForEditing(element) {
            return false;
        }
        // !GetLayoutObject().
        if self.Node(element).LayoutObjectSlot().Get().is_null() {
            return false;
        }
        let style = |node: usize| {
            self.ResolvedStyleFor(node)
                .and_then(|resolved| resolved.ComputedStyle())
        };
        let Some(own) = style(element) else {
            return false;
        };
        if options.check_visibility_css
            && own.Visibility() != style_values::style_constants::EVisibility::kVisible
        {
            return false;
        }
        // FlatTreeTraversal::InclusiveAncestorsOf(*this), elements only.
        let mut ancestor = Some(element);
        while let Some(current) = ancestor {
            if self.Node(current).Type() == DOMNodeType::kElement {
                // content-visibility: hidden (a lock the viewport cannot
                // activate).
                if current != element
                    && self.DisplayLockIsLocked(current)
                    && !self.DisplayLockIsActivatable(current, DisplayLockActivationReason::Viewport)
                {
                    return false;
                }
                if options.check_opacity && style(current).is_some_and(|style| style.Opacity() == 0.0) {
                    return false;
                }
            }
            ancestor = self.FlatTreeParent(current);
        }
        true
    }
}
