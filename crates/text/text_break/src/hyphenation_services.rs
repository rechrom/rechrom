//! Hyphenation::PlatformGetHyphenation (platform/text/hyphenation.h:57,
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) for the layout pass
//! that installs it: one dictionary per locale over the embedder's
//! HyphenationProvider. LayoutLocale::GetHyphenation reads the installed
//! resolver.
use std::cell::Cell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use super::hyphenation::{Hyphenation, HyphenationProvider};
use foundation::AtomicString;

pub struct HyphenationResolver {
    provider_: Option<Arc<dyn HyphenationProvider>>,
    dictionaries_: HashMap<std::string::String, Arc<Hyphenation>>,
}

#[allow(non_snake_case)]
impl HyphenationResolver {
    pub fn new(provider: Option<Arc<dyn HyphenationProvider>>) -> Self {
        Self {
            provider_: provider,
            dictionaries_: HashMap::new(),
        }
    }

    // cpp: third_party/blink/renderer/platform/text/layout_locale.cc:151-154
    pub fn Resolve(&mut self, locale: &AtomicString) -> *mut Hyphenation {
        let Some(provider) = self.provider_.as_ref() else {
            return std::ptr::null_mut();
        };
        let key = locale.Utf8();
        if let Some(dictionary) = self.dictionaries_.get(&key) {
            return Arc::as_ptr(dictionary) as *mut Hyphenation;
        }
        let dictionary = Arc::new(Hyphenation::new(Arc::clone(provider), key.clone()));
        let result = Arc::as_ptr(&dictionary) as *mut Hyphenation;
        self.dictionaries_.insert(key, dictionary);
        result
    }
}

pub type ResolverPointer = NonNull<HyphenationResolver>;

thread_local! {
    static CURRENT_HYPHENATION_RESOLVER: Cell<Option<ResolverPointer>> = const { Cell::new(None) };
}

pub struct HyphenationResolverScope<'a> {
    previous_: Option<ResolverPointer>,
    _resolver_lifetime: PhantomData<&'a mut HyphenationResolver>,
    _same_thread: PhantomData<Rc<()>>,
}

impl<'a> HyphenationResolverScope<'a> {
    pub fn new(resolver: &'a mut HyphenationResolver) -> Self {
        // SAFETY: this scope retains the resolver lifetime and is !Send.
        Self::install(NonNull::from(resolver))
    }

    // Rust-only boundary helper: the caller retains the boxed resolver and
    // drops this scope before that box, matching the C++ stack lifetime.
    pub unsafe fn new_from_raw(
        resolver: *mut HyphenationResolver,
    ) -> HyphenationResolverScope<'static> {
        let pointer = NonNull::new(resolver).expect("installed hyphenation resolver");
        HyphenationResolverScope::install(pointer)
    }

    fn install(pointer: ResolverPointer) -> Self {
        let previous_ = CURRENT_HYPHENATION_RESOLVER.with(|current| {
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

impl Drop for HyphenationResolverScope<'_> {
    fn drop(&mut self) {
        CURRENT_HYPHENATION_RESOLVER.with(|current| current.set(self.previous_));
    }
}

#[allow(non_snake_case)]
pub fn CurrentHyphenationResolver() -> Option<ResolverPointer> {
    CURRENT_HYPHENATION_RESOLVER.with(Cell::get)
}
