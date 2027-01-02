// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Inputs for CSSOM context creation and ElementStyleResources. Borrowing
//! a resource does not retain it. Only a fetched style image keeps its owner.
use crate::{document_base_url::DocumentURLValue, ImageResourceMetadata};
use memory_allocator::MemoryAllocator;
use std::rc::Rc;

/// Borrow a request during lookup. Only a fetched image retains the read-only
/// lease. The document keeps all producer operations on its own resource.
pub trait IStyleImageContent {
    fn Retain(&self) -> Rc<dyn image_resource::ImageResourceContentLease>;
}

impl<T: image_resource::ImageResourceContentLease + 'static> IStyleImageContent for Rc<T> {
    fn Retain(&self) -> Rc<dyn image_resource::ImageResourceContentLease> {
        self.clone()
    }
}

pub enum StyleImageResource<'a> {
    Missing,
    Pending(&'a dyn IStyleImageContent),
    Failed(&'a dyn IStyleImageContent),
    Loaded {
        metadata: &'a ImageResourceMetadata,
        content: &'a dyn IStyleImageContent,
        is_document: bool,
    },
}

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
    pub base: Option<&'a DocumentURLValue>,
    pub revision: u64,
}
impl StyleURLs<'_> {
    pub fn Resolve(&self, value: &str) -> Rc<DocumentURLValue> {
        match self.base {
            Some(base) => DocumentURLValue::Resolve(base, value),
            None => DocumentURLValue::Absolute(value),
        }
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
