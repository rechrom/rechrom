//! A nested document update must never borrow the enclosing page cascade.
use dom_node::DOM;
use foundation::{AtomicString, Persistent};
use layout_base::layout_engine::document_lease::{
    DocumentLease, HasDocumentLease, StyleForPage, WithPageStyles,
};
use layout_style::style::{
    computed_style::ComputedStyle,
    page_style::{IPageStyleResolver, PageMarginsStyle},
};
use std::panic::{catch_unwind, panic_any, AssertUnwindSafe};

struct FailingResolver(usize);

impl IPageStyleResolver for FailingResolver {
    fn StyleForPage(&self, index: usize, _: &AtomicString) -> Persistent<ComputedStyle> {
        panic_any((self.0, index))
    }

    fn StyleForPageMargins(
        &self,
        _: usize,
        _: &AtomicString,
        _: &Persistent<ComputedStyle>,
    ) -> PageMarginsStyle {
        unreachable!("no page was accepted")
    }
}

#[test]
fn nested_page_styles_restore_the_previous_document_on_unwind() {
    let outer = DOM::new();
    let inner = DOM::new();
    let name = AtomicString::default();
    assert!(!HasDocumentLease());
    let failure = catch_unwind(AssertUnwindSafe(|| {
        WithPageStyles(outer.GetDocument(), &FailingResolver(1), || {
            {
                let _nested = DocumentLease::new(inner.GetDocument());
                assert!(StyleForPage(0, &name).is_none());
            }
            let nested = catch_unwind(AssertUnwindSafe(|| {
                WithPageStyles(inner.GetDocument(), &FailingResolver(2), || {
                    let _ = StyleForPage(3, &name);
                });
            }));
            assert_eq!(
                *nested.unwrap_err().downcast::<(usize, usize)>().unwrap(),
                (2, 3)
            );
            let _ = StyleForPage(4, &name);
        });
    }));
    assert_eq!(
        *failure.unwrap_err().downcast::<(usize, usize)>().unwrap(),
        (1, 4)
    );
    assert!(StyleForPage(0, &name).is_none());
    assert!(!HasDocumentLease());
}
