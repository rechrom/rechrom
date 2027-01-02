// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Inputs for CSSOM context creation and ElementStyleResources. Borrowing
//! a resource does not retain it. Only a fetched style image keeps its owner.
use crate::{
    document_base_url::DocumentURLValue, persistent_document::DOMImageResourceContent,
    ImageResourceMetadata,
};
use memory_allocator::MemoryAllocator;
use std::rc::Rc;

pub enum StyleImageResource<'a> {
    Missing,
    Pending(&'a Rc<DOMImageResourceContent>),
    Failed(&'a Rc<DOMImageResourceContent>),
    Loaded {
        metadata: &'a ImageResourceMetadata,
        content: &'a Rc<DOMImageResourceContent>,
        is_document: bool,
    },
}

pub struct StyleCacheAllocators<'a> {
    pub selectors: &'a MemoryAllocator,
    pub properties: &'a MemoryAllocator,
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
    pub lifetime: &'a std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub counter: &'a Rc<style_values::css_use_counter::CSSUseCounter>,
}
