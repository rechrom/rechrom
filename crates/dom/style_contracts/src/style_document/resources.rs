// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Inputs for CSSOM context creation and ElementStyleResources.
//! The document owns live requests and frames throughout style resolution.
use foundation::url_provider::IURLProvider;
use memory_allocator::MemoryAllocator;
use std::rc::Rc;

pub use image_values::{ImageNaturalSizing, ImageOrientation, ImageRequestId, ImageResourceMetadata};

/// The node query borrows the canonical metadata. Neither the live request
/// nor its drawable frame crosses the style boundary.
pub enum StyleImageResource<'a> {
    Missing,
    Pending(ImageRequestId),
    Failed(ImageRequestId),
    Loaded {
        metadata: &'a ImageResourceMetadata,
        request: ImageRequestId,
        is_document: bool,
        frame: Option<StyleImageFrame>,
    },
}

pub use layout_style::style::style_fetched_image::StyleImageFrame;

pub struct StyleCacheAllocators {
    pub selectors: MemoryAllocator,
    pub properties: MemoryAllocator,
}

/// DocumentCSSOMContext needs these facts, never the full SecurityContext.
#[derive(Clone, Copy)]
pub struct StylePolicy {
    pub has_window: bool,
    pub secure: bool,
    pub opaque_origin: bool,
    pub sanitize: bool,
}

pub struct StyleURLs<'a> {
    pub document: &'a str,
    pub base: Option<&'a str>,
    pub provider: &'a Rc<dyn IURLProvider>,
    pub revision: u64,
}
impl StyleURLs<'_> {
    pub fn Resolve(&self, value: &str) -> String {
        self.provider.Resolve(self.base, value).unwrap_or_else(|| value.to_owned())
    }
}

#[derive(Clone, Copy, Default)]
pub struct StyleFocus {
    pub visible: Option<bool>,
    pub always_visible: bool,
    pub mouse: bool,
    pub keyboard: bool,
}

/// Creation data for a stylesheet parser. The parser retains the counter and
/// lifetime only when it creates a new execution context.
pub struct CSSParserEnvironment<'a> {
    pub policy: StylePolicy,
    pub urls: StyleURLs<'a>,
    pub(crate) lifetime: &'a std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub counter: &'a Rc<style_values::css_use_counter::CSSUseCounter>,
}

impl<'a> CSSParserEnvironment<'a> {
    pub fn new(
        policy: StylePolicy,
        urls: StyleURLs<'a>,
        lifetime: &'a std::sync::Arc<std::sync::atomic::AtomicBool>,
        counter: &'a Rc<style_values::css_use_counter::CSSUseCounter>,
    ) -> Self {
        Self {
            policy,
            urls,
            lifetime,
            counter,
        }
    }

    /// Only the document can end its lifetime. A retained parser can observe it.
    pub fn CreateExecutionContext(
        &self,
        identity: u128,
        mode: style_parser::css_parser_context::SecureContextMode,
    ) -> Rc<style_parser::execution_context::ExecutionContext> {
        style_parser::execution_context::ExecutionContext::new(
            identity,
            self.lifetime.clone(),
            mode,
            self.counter.clone(),
        )
    }
}
