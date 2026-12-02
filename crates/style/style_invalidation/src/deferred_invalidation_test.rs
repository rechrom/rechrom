// Behavioral tests for InvalidationSet storage and combination. The
// PendingInvalidations/StyleInvalidator chain runs over the live dom::Document
// and is covered through the Style engine's invalidation tests.
use super::invalidation_set::*;
use foundation::AtomicString;

fn descendants(class: &str) -> InvalidationSetRef {
    let set = DescendantInvalidationSet::Create();
    set.borrow_mut().AddClass(&AtomicString::from_str(class));
    set
}

#[test]
fn sibling_combination_shares_the_retained_descendant_set() {
    let target = SiblingInvalidationSet::Create(Some(descendants("a")));
    let retained_child = target.borrow().Descendants().unwrap().clone();
    let source = SiblingInvalidationSet::Create(Some(descendants("b")));
    target.borrow_mut().Combine(&source.borrow());
    assert_eq!(retained_child.borrow().ToString().Utf8(), "{ .a .b }");
}

#[test]
fn whole_subtree_clears_backings_and_traversal_flags_but_preserves_self_and_nth() {
    let set = descendants("b");
    let mut value = set.borrow_mut();
    value.SetInvalidatesSelf();
    value.SetInvalidatesNth();
    value.SetTreeBoundaryCrossing();
    value.SetInvalidatesSlotted();
    value.SetInvalidatesTreeCounting();
    value.SetWholeSubtreeInvalid();
    assert_eq!(value.ToString().Utf8(), "{ $NW }");
    assert!(value.IsEmpty());
}

#[test]
fn singleton_self_combination_preserves_identity_and_combines_into_mutable_set() {
    let singleton = InvalidationSet::SelfInvalidationSet();
    InvalidationSet::CombineSets(&singleton, &InvalidationSet::SelfInvalidationSet());
    assert!(singleton.borrow().IsSelfInvalidationSet());
    let ordinary = descendants("b");
    InvalidationSet::CombineSets(&ordinary, &singleton);
    assert_eq!(ordinary.borrow().ToString().Utf8(), "{ .b $ }");
    assert_eq!(singleton.borrow().ToString().Utf8(), "{ $ }");
    let left = SiblingInvalidationSet::Create(Some(singleton.clone()));
    let right = SiblingInvalidationSet::Create(Some(singleton));
    InvalidationSet::CombineSets(&left, &right);
    assert!(left
        .borrow()
        .Descendants()
        .unwrap()
        .borrow()
        .IsSelfInvalidationSet());
}
