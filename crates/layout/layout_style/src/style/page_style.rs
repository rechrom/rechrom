//! Computed page styles for one print layout. The selected resolver borrows
//! the active rule sets and inherited style for the duration of the call.
use super::computed_style::ComputedStyle;
use foundation::{AtomicString, Persistent};

/// Blink core/css/resolver/style_resolver.cc:2182-2270. The caller supplies
/// the zero-based page index and the name resolved from the content.
pub trait IPageStyleResolver {
    fn StyleForPage(&self, index: usize, name: &AtomicString) -> Persistent<ComputedStyle>;
}
