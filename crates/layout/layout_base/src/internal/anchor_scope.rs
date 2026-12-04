#![allow(non_snake_case)]

use foundation::{MakeGarbageCollected};
use style_values::{ScopedCSSName};

use super::layout_object::LayoutObject;
use super::naming_scope::NamingScope;

// cpp: layoutng/internal/anchor_scope.h:15-15
pub type AnchorScopedName = NamingScope;

// cpp: layoutng/internal/anchor_scope.h:17-17
// cpp: layoutng/internal/naming_scope.cc:71-78
// `To<Element>(layout_object.GetNode())` is the real DOM element, read
// through the leased Document; the scope search walks its flat-tree
// ancestors.
pub fn ToAnchorScopedName(
    name: &ScopedCSSName,
    layout_object: &LayoutObject,
) -> *mut AnchorScopedName {
    let scope_element = layout_object.GetNode().and_then(|element| {
        debug_assert!(element.IsElementNode());
        AnchorScopedName::FindScopeElement(name, element, |style| style.AnchorScope())
    });
    MakeGarbageCollected(AnchorScopedName::new(name, scope_element))
}
