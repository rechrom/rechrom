#![allow(non_snake_case)]

use foundation::{MakeGarbageCollected, Member};
use style_values::{ScopedCSSName};

use super::super::naming_scope::NamingScope;

pub type TriggerScopedName = NamingScope;

// The originating element is the real DOM element (dom_node), read through
// the leased Document.
pub fn ToTriggerScopedName(
    name: &ScopedCSSName,
    originating_element: dom_node::LiveNode<'_>,
) -> *mut TriggerScopedName {
    let scope_element = TriggerScopedName::FindScopeElement(name, originating_element, |style| {
        style.TriggerScope()
    });
    MakeGarbageCollected(TriggerScopedName::new(name, scope_element))
}

/// `GCedHeapHashMap<Member<TriggerScopedName>, Member<Element>>`: the owner
/// is the real DOM element (dom_node::Node identity).
pub type TriggerScopedNameMap = foundation::GCedHeapHashMap<Member<TriggerScopedName>, dom_node::Node>;
