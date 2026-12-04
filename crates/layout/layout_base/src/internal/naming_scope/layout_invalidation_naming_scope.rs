//! Scoped-name identity and ancestor resolution for style invalidation.

#![allow(non_snake_case, non_upper_case_globals)]

use std::hash::{Hash, Hasher};

use foundation::{AddIntToHash, AtomicString, HashInt64, Member, ValuesEquivalent, Visitor};
use style_values::{ScopedCSSName, StyleNameScope};
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng/internal/naming_scope.h:36-70
pub struct NamingScope {
    name_: Member<ScopedCSSName>,
    // Blink `Member<const Element> scope_element_`: the real DOM element
    // (dom_node::Node identity), or None for the document scope.
    scope_element_: Option<dom_node::Node>,
}

impl NamingScope {
    // cpp: layoutng/internal/naming_scope.h:38-39
    pub fn new(name: &ScopedCSSName, scope_element: Option<dom_node::Node>) -> Self {
        Self {
            name_: Member::from_ptr(name as *const ScopedCSSName as *mut ScopedCSSName),
            scope_element_: scope_element,
        }
    }

    pub fn GetScopeElement(&self) -> Option<dom_node::Node> {
        self.scope_element_
    }

    // cpp: layoutng/internal/naming_scope.h:41-42
    pub fn GetName(&self) -> &AtomicString {
        unsafe { &*self.name_.Get() }.GetName()
    }

    pub fn GetScopedName(&self) -> *const ScopedCSSName {
        self.name_.Get()
    }

    // cpp: layoutng/internal/naming_scope.h:49-53
    pub fn GetHash(&self) -> u32 {
        let mut hash = unsafe { &*self.name_.Get() }.GetHash();
        // WTF::GetHash(scope_element_.Get()): the element's identity.
        let element_hash = self.scope_element_.map_or(0, |element| {
            let identity = element.Identity();
            HashInt64(identity as u64 ^ (identity >> 64) as u64)
        });
        AddIntToHash(&mut hash, element_hash);
        hash
    }

    // cpp: layoutng/internal/naming_scope.cc:40-43
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.name_);
    }

    // cpp: layoutng/internal/naming_scope.cc:45-69 over the live DOM: the
    // inclusive flat-tree ancestor element (LayoutTreeBuilderTraversal::
    // ParentElement) whose ComputedStyle scope covers `name`.
    #[inline(never)]
    pub fn FindScopeElement<F>(
        name: &ScopedCSSName,
        start_element: dom_node::LiveNode<'_>,
        get_scope: F,
    ) -> Option<dom_node::Node>
    where
        F: for<'a> Fn(&'a ComputedStyle) -> &'a StyleNameScope,
    {
        let mut element = Some(start_element);
        while let Some(current) = element {
            if current.IsElementNode() {
                if let Some(style) = current.GetComputedStyle() {
                    if IsWithinScope(name, get_scope(style)) {
                        return Some(current.Handle());
                    }
                }
            }
            element = current.LayoutTreeBuilderParent();
        }
        None
    }
}

// cpp: layoutng/internal/naming_scope.h:44-47
impl PartialEq for NamingScope {
    fn eq(&self, other: &Self) -> bool {
        ValuesEquivalent(&self.name_, &other.name_) && self.scope_element_ == other.scope_element_
    }
}

// cpp: layoutng/internal/naming_scope.cc:19-36
fn IsWithinScope(lookup_name: &ScopedCSSName, scope: &StyleNameScope) -> bool {
    if scope.IsNone() {
        return false;
    }
    if scope.IsAll() {
        return scope.AllTreeScope() == lookup_name.GetTreeScope();
    }
    let scoped_names = scope.Names();
    assert!(!scoped_names.is_null());
    for scoped_name in unsafe { &*scoped_names }.GetNames() {
        if unsafe { &*scoped_name.Get() } == lookup_name {
            return true;
        }
    }
    false
}

// C++ specializes HashTraits<Member<NamingScope>> for value-based lookup.
// A newtype makes that choice explicit without changing the pointer identity
// behavior of Member<T> elsewhere. Const and mutable Member specializations
// share this Rust wrapper because Rust borrows carry constness.
// cpp: layoutng/internal/naming_scope.h:72-88
pub struct NamingScopeKey(pub Member<NamingScope>);

impl NamingScopeKey {
    pub const kSafeToCompareToEmptyOrDeleted: bool = false;
}

impl PartialEq for NamingScopeKey {
    fn eq(&self, other: &Self) -> bool {
        ValuesEquivalent(&self.0, &other.0)
    }
}

impl Eq for NamingScopeKey {}

impl Hash for NamingScopeKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        if self.0.Get().is_null() {
            0u32.hash(state);
        } else {
            unsafe { &*self.0.Get() }.GetHash().hash(state);
        }
    }
}
