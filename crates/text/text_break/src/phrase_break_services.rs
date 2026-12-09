//! Phrase breaking for `word-break: auto-phrase` (LineBreakType::kPhrase in
//! platform/text/text_break_iterator.cc, Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Chromium segments phrases in
//! platform/text; here the embedder supplies the segmenter as a
//! PhraseBreakProvider and the layout pass installs a resolver over it.
#![allow(non_snake_case)]

use std::cell::Cell;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use foundation::{AtomicString, String};

// Kept: embedder service (platform phrase segmentation) supplied through the
// layout input.
pub trait PhraseBreakProvider {
    fn NextBreakLocation(
        &self,
        locale: &str,
        text: &[u16],
        from_index: usize,
        range_end: usize,
    ) -> usize;
}

pub struct PhraseBreakResolver {
    provider_: Option<Arc<dyn PhraseBreakProvider>>,
}

impl PhraseBreakResolver {
    pub fn new(provider: Option<Arc<dyn PhraseBreakProvider>>) -> Self {
        Self {
            provider_: provider,
        }
    }

    // The next phrase boundary in [from_index, range_end]. The provider's
    // answer must be a UTF-16 boundary inside that range.
    #[inline(never)]
    pub fn NextBreak(
        &self,
        locale: &AtomicString,
        text: &String,
        from_index: u32,
        range_end: u32,
    ) -> u32 {
        let Some(provider) = self.provider_.as_deref() else {
            panic!("word-break:auto-phrase requires FrameEnvironment.phrase_break");
        };
        let text: Vec<u16> = text.Span16().unwrap_or_default().to_vec();
        if from_index > range_end || range_end as usize > text.len() {
            panic!("Invalid source phrase-break range");
        }
        let result = provider.NextBreakLocation(
            &locale.Utf8(),
            &text,
            from_index as usize,
            range_end as usize,
        );
        if result < from_index as usize
            || result > range_end as usize
            || (result > 0
                && result < text.len()
                && (0xdc00..=0xdfff).contains(&text[result])
                && (0xd800..=0xdbff).contains(&text[result - 1]))
        {
            panic!("PhraseBreakProvider returned an invalid UTF-16 boundary");
        }
        result as u32
    }
}

type ResolverPointer = NonNull<PhraseBreakResolver>;

thread_local! {
    static CURRENT_PHRASE_BREAK_RESOLVER: Cell<Option<ResolverPointer>> = const { Cell::new(None) };
}

pub struct PhraseBreakResolverScope<'a> {
    previous_: Option<ResolverPointer>,
    _resolver_lifetime: PhantomData<&'a mut PhraseBreakResolver>,
    _same_thread: PhantomData<Rc<()>>,
}

impl<'a> PhraseBreakResolverScope<'a> {
    pub fn new(resolver: &'a mut PhraseBreakResolver) -> Self {
        // This scope retains the resolver lifetime and is !Send.
        Self::install(NonNull::from(resolver))
    }

    // The layout boundary owns the boxed resolver through this scope.
    pub unsafe fn new_from_raw(
        resolver: *mut PhraseBreakResolver,
    ) -> PhraseBreakResolverScope<'static> {
        let pointer = NonNull::new(resolver).expect("installed phrase-break resolver");
        PhraseBreakResolverScope::install(pointer)
    }

    fn install(pointer: ResolverPointer) -> Self {
        let previous_ = CURRENT_PHRASE_BREAK_RESOLVER.with(|current| {
            let previous = current.get();
            current.set(Some(pointer));
            previous
        });
        Self {
            previous_,
            _resolver_lifetime: PhantomData,
            _same_thread: PhantomData,
        }
    }
}

impl Drop for PhraseBreakResolverScope<'_> {
    fn drop(&mut self) {
        CURRENT_PHRASE_BREAK_RESOLVER.with(|current| current.set(self.previous_));
    }
}

pub fn CurrentPhraseBreakResolver() -> Option<NonNull<PhraseBreakResolver>> {
    CURRENT_PHRASE_BREAK_RESOLVER.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_scopes_restore_the_prior_resolver() {
        let mut outer = PhraseBreakResolver::new(None);
        let mut inner = PhraseBreakResolver::new(None);
        let outer_pointer: *mut PhraseBreakResolver = &mut outer;
        let inner_pointer: *mut PhraseBreakResolver = &mut inner;
        let _outer = PhraseBreakResolverScope::new(&mut outer);
        assert_eq!(CurrentPhraseBreakResolver().map(NonNull::as_ptr), Some(outer_pointer));
        {
            let _inner = PhraseBreakResolverScope::new(&mut inner);
            assert_eq!(CurrentPhraseBreakResolver().map(NonNull::as_ptr), Some(inner_pointer));
        }
        assert_eq!(CurrentPhraseBreakResolver().map(NonNull::as_ptr), Some(outer_pointer));
    }
}
