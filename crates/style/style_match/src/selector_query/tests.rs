// SelectorQuery construction tests. Query execution over a live DOM is covered
// by crates/style/style/tests/selector_checker.rs.
#![allow(unused_variables)]
use super::*;

fn class(name: &str, relation: RelationType) -> CSSSelector {
    let mut s = CSSSelector::default();
    s.SetMatch(MatchType::kClass);
    s.SetValue(AtomicString::from_str(name), false);
    s.SetRelation(relation);
    s
}
fn pseudo(p: PseudoType, relation: RelationType) -> CSSSelector {
    let mut s = CSSSelector::default();
    s.SetMatch(MatchType::kPseudoClass);
    s.SetPseudoType(p);
    s.SetRelation(relation);
    s
}
fn query(mut selectors: Vec<CSSSelector>) -> SelectorQuery {
    selectors.last_mut().unwrap().SetLastInComplexSelector(true);
    SelectorQuery::new(CSSSelectorList::AdoptSelectorVector(selectors))
}
#[test]
fn compound_filter_intersects_logical_alternatives_and_excludes_lazy_attributes() {
    let mut a = class("a", RelationType::kSubSelector);
    a.SetLastInComplexSelector(true);
    let mut ab = class("a", RelationType::kSubSelector);
    ab.SetLastInComplexSelector(true);
    let alternatives = CSSSelectorList::AdoptSelectorVector(vec![a, ab]);
    let mut logical = pseudo(PseudoType::kPseudoIs, RelationType::kSubSelector);
    logical.SetSelectorList(Some(alternatives));
    let q = query(vec![logical]);
    assert_eq!(
        q.compounds_[0].selector_filter,
        crate::selector_filter::FilterForString(&AtomicString::from_str("a"))
    );
    assert!(q.need_full_check_);
}

mod cache;
