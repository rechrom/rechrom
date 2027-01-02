// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// cpp: third_party/blink/renderer/core/css/parser/css_parser_context.h:31-180
// cpp: third_party/blink/renderer/core/css/parser/css_parser_context.cc:25-280
// Oilpan Trace/Member storage is expressed by strong world and weak document
// ownership. KURL is the production URL value, WTF::TextEncoding an optional
// charset name, and the Document is the use-counter/execution-context facet
// CSSParserContext reads through its WeakMember<Document> (ParserDocument).

#![allow(non_camel_case_types, non_snake_case)]

use super::css_parser_mode::{CSSParserMode, IsUseCounterEnabledForMode};
use crate::css_at_rule_id::CSSAtRuleID;
use crate::execution_context::{
    CSSReferrerPolicy, DOMWrapperWorld, ExecutionContext,
    Referrer,
};
use crate::css_values::KURL;
use foundation::url_provider::IURLProvider;
use style_values::css_use_counter::{CSSParserFeature, CSSUseCounter};
use foundation::{String};
use style_values::{CSSPropertyID};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use style_model::css_resource_fetch_restriction::ResourceFetchRestriction;

// cpp: third_party/blink/renderer/core/execution_context/security_context.h:58
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecureContextMode {
    kInsecureContext,
    kSecureContext,
}

/// The WebFeature / WebDXFeature values CSSParserContext::Count* receive
/// from the parser, mapped onto the document's CSSUseCounter.
#[derive(Clone, Copy)]
pub enum Feature {
    Rule,
    Property,
    AtRule(CSSAtRuleID),
    ContainerRangeSyntax,
    ContainerStyleQuery,
}
impl Feature {
    pub fn CounterFeature(self) -> CSSParserFeature {
        use CSSParserFeature as F;
        match self {
            Self::Rule => F::Rule,
            Self::Property => F::Property,
            Self::AtRule(id) => F::AtRule(id as i32),
            Self::ContainerRangeSyntax => F::ContainerRangeSyntax,
            Self::ContainerStyleQuery => F::ContainerStyleQuery,
        }
    }
}

/// The Document facts CSSParserContext reads through its WeakMember<Document>
/// (css_parser_context.cc:220-260): the document's UseCounter, its current
/// ExecutionContext and IsForMarkupSanitization. The Style-owned CSSOM source
/// (style_sheets cssom_execution_context.rs) creates one per Document.
pub struct ParserDocument {
    execution: Rc<RefCell<Weak<ExecutionContext>>>,
    execution_attached: Rc<Cell<bool>>,
    counters: Rc<CSSUseCounter>,
    is_for_markup_sanitization: bool,
}
impl ParserDocument {
    pub fn new(
        execution: Rc<RefCell<Weak<ExecutionContext>>>,
        execution_attached: Rc<Cell<bool>>,
        counters: Rc<CSSUseCounter>,
        is_for_markup_sanitization: bool,
    ) -> Self {
        Self {
            execution,
            execution_attached,
            counters,
            is_for_markup_sanitization,
        }
    }
    pub fn CountUse(&self, feature: Feature) {
        self.counters.Count(feature.CounterFeature());
    }
    pub fn CountWebDXFeature(&self, feature: Feature) {
        self.counters.CountWebDX(feature.CounterFeature());
    }
    pub fn CountProperty(&self, property: CSSPropertyID) {
        self.counters.CountProperty(property);
    }
    pub fn GetExecutionContext(&self) -> Option<Rc<ExecutionContext>> {
        if !self.execution_attached.get() {
            return None;
        }
        self.execution
            .borrow()
            .upgrade()
            .filter(|context| !context.IsContextDestroyed())
    }
    pub fn IsForMarkupSanitization(&self) -> bool {
        self.is_for_markup_sanitization
    }
}

pub type DocumentHandle = Rc<ParserDocument>;
pub type WeakDocumentHandle = Weak<ParserDocument>;

// Values read from document.GetExecutionContext() during construction.
pub struct DocumentExecutionContextSnapshot {
    pub outgoing_referrer: String,
    pub secure_context_mode: SecureContextMode,
    pub world: Option<Rc<DOMWrapperWorld>>,
}

// All document construction inputs are explicit, including the test-only
// absence of its execution context. The handle is separately retained weakly.
pub struct DocumentSnapshot {
    pub document: DocumentHandle,
    pub base_url: CSSURLBase,
    pub in_quirks_mode: bool,
    pub is_html_document: bool,
    pub referrer_policy: CSSReferrerPolicy,
    pub execution_context: Option<DocumentExecutionContextSnapshot>,
}

// local_dom_window_document is populated only for a LocalDOMWindow context;
// worker contexts pass None, exactly as the source's IsA<LocalDOMWindow> branch.
pub struct ExecutionContextSnapshot {
    pub url: CSSURLBase,
    pub referrer_policy: CSSReferrerPolicy,
    pub secure_context_mode: SecureContextMode,
    pub world: Option<Rc<DOMWrapperWorld>>,
    pub local_dom_window_document: Option<DocumentHandle>,
}

/// Keep the URL algorithm with its base across imports, CSSOM edits and
/// deferred var() substitution. A syntax-only parser has neither.
#[derive(Clone)]
pub struct CSSURLBase {
    url: KURL,
    provider: Option<Rc<dyn IURLProvider>>,
}

impl Default for CSSURLBase {
    fn default() -> Self {
        Self { url: KURL::Null, provider: None }
    }
}

impl CSSURLBase {
    pub fn new(url: KURL, provider: Rc<dyn IURLProvider>) -> Self {
        Self { url, provider: Some(provider) }
    }

    fn with_url(&self, url: KURL) -> Self {
        Self { url, provider: self.provider.clone() }
    }

    /// Mode-only parsing has no base URL, but still canonicalizes absolute URLs.
    pub fn WithoutBase(&self) -> Self {
        self.with_url(KURL::Null)
    }

    pub fn StrippedReferrer(&self) -> String {
        self.url.AsString().and_then(|value| {
            self.provider.as_ref()?.StrippedReferrer(value.as_str())
        }).map_or_else(|| String::from(""), |value| String::from(value.as_str()))
    }
}

fn ResolveURL(base: &CSSURLBase, input: &String) -> KURL {
    if input.empty() {
        return KURL::Value(String::from(""));
    }
    let text = input.as_str();
    let url = base.provider.as_ref().and_then(|provider| {
        provider.Resolve(base.url.AsString().map(|url| url.as_str()), text)
    });
    let resolved = url.as_deref().unwrap_or(text);
    let base = &base.url;
    let mut owner = input.allocator();
    if !owner.is_enabled() {
        if let Some(base) = base.AsString() {
            owner = base.allocator();
        }
    }
    KURL::Value(String::FromUtf8In(resolved.as_bytes(), &owner))
}

// RuntimeEnabledFeatures::CSSParserIgnoreCharsetForURLsEnabled() (stable).
const CSS_PARSER_IGNORE_CHARSET_FOR_URLS_ENABLED: bool = true;

// cpp: css_parser_context.h:153-177
pub struct CSSParserContext {
    base_url: CSSURLBase,
    world: Option<Rc<DOMWrapperWorld>>,
    origin_clean: bool,
    mode: Cell<CSSParserMode>,
    referrer: Referrer,
    is_ad_related: Cell<bool>,
    is_html_document: bool,
    secure_context_mode: SecureContextMode,
    charset: Option<String>,
    document: Option<WeakDocumentHandle>,
    resource_fetch_restriction: ResourceFetchRestriction,
}

impl CSSParserContext {
    // cpp: css_parser_context.cc:138-161
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        base_url: CSSURLBase,
        origin_clean: bool,
        charset: Option<String>,
        mode: CSSParserMode,
        referrer: Referrer,
        is_html_document: bool,
        secure_context_mode: SecureContextMode,
        world: Option<Rc<DOMWrapperWorld>>,
        document: Option<&DocumentHandle>,
        resource_fetch_restriction: ResourceFetchRestriction,
    ) -> Self {
        let charset = if CSS_PARSER_IGNORE_CHARSET_FOR_URLS_ENABLED {
            None
        } else {
            charset
        };
        Self {
            base_url,
            world,
            origin_clean,
            mode: Cell::new(mode),
            referrer,
            is_ad_related: Cell::new(false),
            is_html_document,
            secure_context_mode,
            charset,
            document: document.map(Rc::downgrade),
            resource_fetch_restriction,
        }
    }
    // cpp: css_parser_context.cc:25-35. The sheet's SingleOwnerDocument is
    // resolved by the caller (StyleSheetContents lives in style_sheets).
    pub fn FromStyleSheetOwner(other: &Self, single_owner_document: Option<&DocumentHandle>) -> Self {
        Self::CopyWithDocument(other, single_owner_document)
    }
    // cpp: css_parser_context.cc:37-50
    pub fn CopyWithDocument(other: &Self, document: Option<&DocumentHandle>) -> Self {
        let copy = Self::new(
            other.base_url.clone(),
            other.origin_clean,
            other.charset.clone(),
            other.Mode(),
            other.referrer.clone(),
            other.is_html_document,
            other.secure_context_mode,
            other.world.clone(),
            document,
            other.resource_fetch_restriction,
        );
        copy.is_ad_related.set(other.IsAdRelated());
        copy
    }
    // cpp: css_parser_context.cc:52-69
    pub fn CopyForImport(
        other: &Self,
        base_url: KURL,
        origin_clean: bool,
        referrer: Referrer,
        charset: Option<String>,
        document: Option<&DocumentHandle>,
    ) -> Self {
        let copy = Self::new(
            other.base_url.with_url(base_url),
            origin_clean,
            charset,
            other.Mode(),
            referrer,
            other.is_html_document,
            other.secure_context_mode,
            other.world.clone(),
            document,
            other.resource_fetch_restriction,
        );
        copy.is_ad_related.set(other.IsAdRelated());
        copy
    }
    // cpp: css_parser_context.cc:71-83
    pub fn FromMode(
        mode: CSSParserMode,
        secure: SecureContextMode,
        document: Option<&DocumentHandle>,
    ) -> Self {
        Self::FromModeWithURLs(mode, secure, document, CSSURLBase::default())
    }

    pub fn FromModeWithURLs(
        mode: CSSParserMode,
        secure: SecureContextMode,
        document: Option<&DocumentHandle>,
        urls: CSSURLBase,
    ) -> Self {
        Self::new(
            urls,
            true,
            None,
            mode,
            Referrer::Empty(),
            false,
            secure,
            None,
            document,
            ResourceFetchRestriction::kNone,
        )
    }
    // cpp: css_parser_context.cc:85-98
    pub fn FromDocument(document: &DocumentSnapshot) -> Self {
        Self::FromDocumentWithBaseURL(document, document.base_url.clone())
    }
    pub fn FromDocumentWithBaseURL(document: &DocumentSnapshot, base_url: CSSURLBase) -> Self {
        let outgoing = document
            .execution_context
            .as_ref()
            .map_or_else(String::default, |context| context.outgoing_referrer.clone());
        let referrer = Referrer {
            referrer: outgoing,
            policy: document.referrer_policy,
        };
        Self::FromDocumentWithOptions(
            document,
            base_url,
            true,
            referrer,
            None,
            ResourceFetchRestriction::kNone,
        )
    }
    // cpp: css_parser_context.cc:100-121
    pub fn FromDocumentWithOptions(
        document: &DocumentSnapshot,
        base_url: CSSURLBase,
        origin_clean: bool,
        referrer: Referrer,
        charset: Option<String>,
        restriction: ResourceFetchRestriction,
    ) -> Self {
        let (secure, world) = match &document.execution_context {
            Some(context) => (context.secure_context_mode, context.world.clone()),
            None => (SecureContextMode::kInsecureContext, None),
        };
        Self::new(
            base_url,
            origin_clean,
            charset,
            if document.in_quirks_mode {
                CSSParserMode::kHTMLQuirksMode
            } else {
                CSSParserMode::kHTMLStandardMode
            },
            referrer,
            document.is_html_document,
            secure,
            world,
            Some(&document.document),
            restriction,
        )
    }
    // cpp: css_parser_context.cc:123-136
    pub fn FromExecutionContext(context: &ExecutionContextSnapshot) -> Self {
        Self::new(
            context.url.clone(),
            true,
            None,
            CSSParserMode::kHTMLStandardMode,
            Referrer {
                referrer: context.url.StrippedReferrer(),
                policy: context.referrer_policy,
            },
            true,
            context.secure_context_mode,
            context.world.clone(),
            context.local_dom_window_document.as_ref(),
            ResourceFetchRestriction::kNone,
        )
    }
    // cpp: css_parser_context.h:81-109
    pub fn Mode(&self) -> CSSParserMode {
        self.mode.get()
    }
    pub fn BaseURL(&self) -> &KURL {
        &self.base_url.url
    }
    pub fn URLBase(&self) -> &CSSURLBase {
        &self.base_url
    }
    pub fn Charset(&self) -> &Option<String> {
        &self.charset
    }
    pub fn GetReferrer(&self) -> &Referrer {
        &self.referrer
    }
    pub fn IsAdRelated(&self) -> bool {
        self.is_ad_related.get()
    }
    pub fn IsHTMLDocument(&self) -> bool {
        self.is_html_document
    }
    pub fn ResourceFetchRestriction(&self) -> ResourceFetchRestriction {
        self.resource_fetch_restriction
    }
    pub fn SetMode(&self, mode: CSSParserMode) {
        self.mode.set(mode);
    }
    pub fn GetMode(&self) -> CSSParserMode {
        self.Mode()
    }
    pub fn SetIsAdRelated(&self) {
        self.is_ad_related.set(true);
    }
    pub fn GetSecureContextMode(&self) -> SecureContextMode {
        self.secure_context_mode
    }
    // cpp: css_parser_context.cc:195-201
    pub fn IsOriginClean(&self) -> bool {
        self.origin_clean
    }
    pub fn IsSecureContext(&self) -> bool {
        self.secure_context_mode == SecureContextMode::kSecureContext
    }
    // cpp: css_parser_context.cc:203-218
    pub fn CompleteURL(&self, url: &String) -> KURL {
        if url.IsNull() {
            return KURL::Null;
        }
        ResolveURL(&self.base_url, url)
    }
    pub fn CompleteNonEmptyURL(&self, url: &String) -> KURL {
        if url.empty() && !url.IsNull() {
            return KURL::Value(String::from(""));
        }
        self.CompleteURL(url)
    }
    // cpp: css_parser_context.h:115-117
    pub fn IsUseCounterRecordingEnabled(&self) -> bool {
        self.GetDocument().is_some() && IsUseCounterEnabledForMode(self.Mode())
    }
    // cpp: css_parser_context.cc:220-242
    pub fn CountWebFeature(&self, feature: Feature) {
        if self.IsUseCounterRecordingEnabled() {
            if let Some(document) = self.GetDocument() {
                document.CountUse(feature);
            }
        }
    }
    pub fn CountWebDXFeature(&self, feature: Feature) {
        if self.IsUseCounterRecordingEnabled() {
            if let Some(document) = self.GetDocument() {
                document.CountWebDXFeature(feature);
            }
        }
    }
    // Deprecation::CountDeprecation(execution_context, feature).
    pub fn CountDeprecation(&self, feature: Feature) {
        if self.IsUseCounterRecordingEnabled() {
            if let Some(context) = self
                .GetExecutionContext()
                .filter(|context| !context.IsContextDestroyed())
            {
                context
                    .UseCounter()
                    .CountDeprecation(feature.CounterFeature());
            }
        }
    }
    pub fn CountProperty(&self, property: CSSPropertyID) {
        if self.IsUseCounterRecordingEnabled() {
            if let Some(document) = self.GetDocument() {
                document.CountProperty(property);
            }
        }
    }
    // cpp: css_parser_context.cc:244-260
    pub fn IsDocumentHandleEqual(&self, other: Option<&DocumentHandle>) -> bool {
        match (self.GetDocument().as_ref(), other) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn GetDocument(&self) -> Option<DocumentHandle> {
        self.document.as_ref().and_then(Weak::upgrade)
    }
    pub fn GetExecutionContext(&self) -> Option<Rc<ExecutionContext>> {
        self.GetDocument()
            .and_then(|document| document.GetExecutionContext())
    }
    pub fn IsForMarkupSanitization(&self) -> bool {
        self.GetDocument()
            .is_some_and(|document| document.IsForMarkupSanitization())
    }
    // cpp: css_parser_context.h:123
    pub fn JavascriptWorld(&self) -> Option<&Rc<DOMWrapperWorld>> {
        self.world.as_ref()
    }
    // cpp: css_parser_context.cc:262-280
    pub fn InElementContext(&self) -> bool {
        use CSSParserMode::*;
        match self.Mode() {
            kCSSFontFaceRuleMode
            | kCSSPropertyRuleMode
            | kCSSFontPaletteValuesRuleMode
            | kCSSCounterStyleRuleMode => false,
            kHTMLStandardMode
            | kHTMLQuirksMode
            | kSVGAttributeMode
            | kCSSKeyframeRuleMode
            | kCSSPositionTryRuleMode
            | kCSSFunctionDescriptorsMode
            | kUASheetMode => true,
            kNumCSSParserModes => panic!("NOTREACHED: parser mode sentinel"),
        }
    }
}

// cpp: css_parser_context.cc:163-171
impl PartialEq for CSSParserContext {
    fn eq(&self, other: &Self) -> bool {
        let world_equal = match (&self.world, &other.world) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        self.BaseURL() == other.BaseURL()
            && self.origin_clean == other.origin_clean
            && self.charset == other.charset
            && self.Mode() == other.Mode()
            && self.IsAdRelated() == other.IsAdRelated()
            && self.is_html_document == other.is_html_document
            && self.secure_context_mode == other.secure_context_mode
            && world_equal
            && self.referrer == other.referrer
            && self.resource_fetch_restriction == other.resource_fetch_restriction
    }
}
impl Eq for CSSParserContext {}

// cpp: css_parser_context.h:136-146
pub struct ParserModeOverridingScope<'a> {
    context: &'a CSSParserContext,
    previous: CSSParserMode,
}
impl<'a> ParserModeOverridingScope<'a> {
    pub fn new(context: &'a CSSParserContext, mode: CSSParserMode) -> Self {
        let previous = context.mode.replace(mode);
        Self { context, previous }
    }
}
impl Drop for ParserModeOverridingScope<'_> {
    fn drop(&mut self) {
        self.context.mode.set(self.previous);
    }
}

// cpp: css_parser_context.cc:175-193
thread_local! {
    static STRICT_CONTEXT_POOL: RefCell<[Option<Rc<CSSParserContext>>; 2]> =
        const { RefCell::new([None, None]) };
}
pub fn StrictCSSParserContext(secure: SecureContextMode) -> Rc<CSSParserContext> {
    STRICT_CONTEXT_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        pool[(secure == SecureContextMode::kSecureContext) as usize]
            .get_or_insert_with(|| {
                Rc::new(CSSParserContext::FromMode(
                    CSSParserMode::kHTMLStandardMode,
                    secure,
                    None,
                ))
            })
            .clone()
    })
}
