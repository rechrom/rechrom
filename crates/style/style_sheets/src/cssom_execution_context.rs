//! Current Document -> CSSOM/ElementSheet ownership, without a retained DOM
//! borrow or a host callback. The parser reads the original shared counters.
//! Chromium Document.cc:5069-5073,5335-5338; CSSParserContext.cc:85-136;
//! InlineCSSStyleDeclaration.cc:57-60; PropertySetCSSStyleDeclaration.h:40-45.
#![allow(non_snake_case)]
use style_contracts::style_document::StyleNodeState;
use crate::{
    parser::{css_parser_context::*, css_parser_impl::*, css_parser_mode::CSSParserMode},
    parsed_style_sheet::{Backend, SourceURL},
    style_sheet_contents::StyleSheetContents,
};
use foundation::{String};
use style_values::{CSSPropertyID};
use std::rc::{Rc, Weak};
use style_parser::execution_context::{
    CSSReferrerPolicy, DOMWrapperWorld, ExecutionContext,
};

/// The Style-owned, single-Document CSSOM source shared with native bindings.
/// Its narrow operation borrows current DOM values; no Page callback is stored.
#[derive(Default)]
pub struct DocumentCSSOMSource {
    detached: std::cell::Cell<bool>,
    retained: std::cell::RefCell<Option<DocumentCSSOMOwner>>,
    referrer_policy:
        std::cell::RefCell<Option<foundation::referrer_policy::ReferrerPolicyReadHandle>>,
}
pub struct DocumentCSSOMOwner {
    identity: style_contracts::Node,
    execution: Rc<std::cell::RefCell<Weak<ExecutionContext>>>,
    active_execution: Option<Rc<ExecutionContext>>,
    execution_attached: Rc<std::cell::Cell<bool>>,
    document: DocumentHandle,
    element_sheet: Option<(u64, Rc<StyleSheetContents>)>,
}
/// A synchronous lease of the source ElementSheet and current Window context.
/// Cloning pins their original owners, never a declaration or stylesheet copy.
#[derive(Clone)]
pub struct DocumentCSSOMContext {
    document_identity: u128,
    execution: Option<Rc<ExecutionContext>>,
    document: DocumentHandle,
    element_sheet: Rc<StyleSheetContents>,
    is_html_element: bool,
    in_quirks_mode: bool,
}
impl DocumentCSSOMContext {
    pub fn ExecutionContext(&self) -> Option<Rc<ExecutionContext>> {
        self.execution.clone()
    }
    pub fn DocumentIdentity(&self) -> u128 {
        self.document_identity
    }
    pub fn ParserContext(&self) -> &Rc<CSSParserContext> {
        self.element_sheet.ParserContext()
    }
    pub(crate) fn DeclarationAllocator(&self) -> &memory_allocator::MemoryAllocator {
        &self.element_sheet.allocator
    }
    pub fn InlineMode(&self) -> CSSParserMode {
        if self.is_html_element && !self.in_quirks_mode {
            CSSParserMode::kHTMLStandardMode
        } else {
            CSSParserMode::kHTMLQuirksMode
        }
    }
    pub fn ParseInline(
        &self,
        text: &String,
    ) -> crate::css_property_value_set::PropertySetRef {
        CSSParserImpl::ParseInlineStyleDeclarationForElement(
            text,
            &mut InlineElement {
                source: self.clone(),
                sheet: self.element_sheet.clone(),
            },
        )
    }
    pub fn EnsurePropertySetDeclaration(
        &self,
        properties: &crate::css_property_value_set::MutablePropertySetRef,
    ) -> Rc<crate::css_values::PropertySetCSSStyleDeclaration> {
        crate::css_property_value_set::MutableCSSPropertyValueSet::EnsureCSSStyleDeclaration(
            properties,
            self.execution.as_ref(),
        )
    }
    /// A PropertySetCSSStyleDeclaration has no ParentStyleSheet. Source
    /// ParseAndSetProperty forwards secure mode, while the absent context sheet
    /// selects CSSParser.cc:165-167's parser-mode context (not ElementSheet).
    pub fn SetProperty(
        &self,
        declaration: &crate::css_values::PropertySetCSSStyleDeclaration,
        id: CSSPropertyID,
        value: &String,
        important: bool,
    ) -> crate::css_property_value_set::SetResult {
        use crate::css_property_value_set::SetResult;
        assert_ne!(
            id,
            CSSPropertyID::kVariable,
            "custom properties require their actual name"
        );
        let owner = declaration.PropertySetOwner();
        let mut set = owner.borrow_mut();
        if value.empty() {
            return if set.RemoveProperty(crate::css_property_names::ResolveCSSPropertyID(id), None)
            {
                SetResult::kChangedPropertySet
            } else {
                SetResult::kUnchanged
            };
        }
        if let (Some(original), Some(current)) =
            (declaration.GetExecutionContext(), self.execution.as_ref())
        {
            assert!(
                Rc::ptr_eq(&original, current),
                "property declaration retains its original ExecutionContext"
            );
        }
        let context = CSSParserContext::FromModeWithURLs(
            set.CssParserMode(),
            self.execution
                .as_ref()
                .map_or(SecureContextMode::kInsecureContext, |context| {
                    context.GetSecureContextMode()
                }),
            None,
            self.ParserContext().URLBase().WithoutBase(),
        );
        CSSParserImpl::ParseValue(
            &mut set,
            id,
            foundation::StringView::from(value),
            important,
            Some(&context),
        )
    }
}
pub struct InlineElement {
    source: DocumentCSSOMContext,
    sheet: Rc<StyleSheetContents>,
}
// The Element facts CSSParserImpl::ParseInlineStyleDeclaration reads
// (css_parser_impl.cc:370-387): its Document, the Document's ElementSheet,
// IsA<HTMLElement> and Document::InQuirksMode.
impl InlineElement {
    pub fn GetDocument(&self) -> DocumentHandle {
        self.source.document.clone()
    }
    pub fn ElementSheetParserContext(&self) -> Rc<CSSParserContext> {
        self.sheet.ParserContext().clone()
    }
    pub fn IsHTMLElement(&self) -> bool {
        self.source.is_html_element
    }
    pub fn InQuirksMode(&self) -> bool {
        self.source.in_quirks_mode
    }
    pub fn ElementSheetContents(&mut self) -> &mut Rc<StyleSheetContents> {
        &mut self.sheet
    }
}
impl DocumentCSSOMSource {
    pub fn DidDetach(&self) {
        // Document::elem_sheet_ is not a StyleResolver member. Keep that
        // original compiled owner for later CSSOM on this detached Document.
        // Only the active Window/Style lease and fetcher binding are released.
        if let Some(owner) = self.retained.borrow_mut().as_mut() {
            owner.execution_attached.set(false);
            owner.active_execution.take();
        }
        self.referrer_policy.borrow_mut().take();
        self.detached.set(true);
    }
    /// Bind the current fetcher's original slot, without installing an updater
    /// or a second copy of the execution-context referrer policy.
    pub fn BindReferrerPolicy(
        &self,
        policy: foundation::referrer_policy::ReferrerPolicyReadHandle,
    ) {
        assert!(
            !self.detached.get(),
            "detached Style owner cannot reconnect a fetcher"
        );
        *self.referrer_policy.borrow_mut() = Some(policy);
    }
    pub fn ContextForCurrentElement(
        &self,
        document: &style_contracts::style_document::StyleDocument,
        element: usize,
    ) -> Option<DocumentCSSOMContext> {
        if self.detached.get() || !document.StyleSheets().ParserEnvironment().policy.has_window {
            return None;
        }
        let policy = self.referrer_policy.borrow().as_ref()?.Get();
        Some(self.CSSOMContextForElement(document, element, policy, None))
    }
    /// Called with the live Document before a CSSOM operation. Policy and world
    /// are typed current inputs; Page makes no parser or ownership decisions.
    pub fn CSSOMContextForElement(
        &self,
        document: &style_contracts::style_document::StyleDocument,
        element: usize,
        policy: CSSReferrerPolicy,
        world: Option<Rc<DOMWrapperWorld>>,
    ) -> DocumentCSSOMContext {
        // Pure CSSOM is also valid on an inactive Document. This entry never
        // attaches a resolver or enters the style/layout lifecycle.
        let parser = document.StyleSheets().ParserEnvironment();
        let facts = parser.policy;
        let has_execution = !self.detached.get() && facts.has_window;
        let identity = document.Query(document.Root()).DocumentInfo().handle;
        let secure = if facts.secure {
            SecureContextMode::kSecureContext
        } else {
            SecureContextMode::kInsecureContext
        };
        let mut retained = self.retained.borrow_mut();
        if retained
            .as_ref()
            .is_none_or(|owner| owner.identity != identity)
        {
            let active_execution = has_execution.then(|| {
                parser.CreateExecutionContext(identity.Identity(), secure)
            });
            let execution = Rc::new(std::cell::RefCell::new(
                active_execution
                    .as_ref()
                    .map_or_else(Weak::new, Rc::downgrade),
            ));
            let execution_attached = Rc::new(std::cell::Cell::new(has_execution));
            let parser_document: DocumentHandle = Rc::new(ParserDocument::new(
                execution.clone(),
                execution_attached.clone(),
                parser.counter.clone(),
                facts.sanitize,
            ));
            *retained = Some(DocumentCSSOMOwner {
                identity,
                execution,
                active_execution,
                execution_attached,
                document: parser_document,
                element_sheet: None,
            });
        }
        let owner = retained.as_mut().unwrap();
        if has_execution && owner.active_execution.is_none() {
            let execution = parser.CreateExecutionContext(identity.Identity(), secure);
            *owner.execution.borrow_mut() = Rc::downgrade(&execution);
            owner.execution_attached.set(true);
            owner.active_execution = Some(execution);
        }
        if let Some(execution) = owner.active_execution.as_ref() {
            execution.SynchronizeSecureContextMode(secure);
        }
        let in_quirks_mode =
            document.Query(document.Root()).DocumentInfo().mode == style_contracts::values::CompatibilityMode::kQuirks;
        let urls = parser.urls;
        let revision = urls.revision;
        // Document::ElementSheet (document.cc:5335-5339) is created once and recreated
        // only when the base URL changes; every InlineCSSStyleDeclaration
        // write reuses its contents' parser context
        // (inline_css_style_declaration.cc:57-60). Build the document parser
        // context only when that sheet is (re)created.
        if owner
            .element_sheet
            .as_ref()
            .is_none_or(|(old, _)| *old != revision)
        {
            let outgoing = if facts.opaque_origin {
                String::from("")
            } else {
                urls.provider
                    .StrippedReferrer(urls.document)
                    .map_or_else(|| String::from(""), |url| String::FromUtf8(url.as_bytes()))
            };
            let snapshot = DocumentSnapshot {
                document: owner.document.clone(),
                base_url: style_parser::css_parser_context::CSSURLBase::new(
                    SourceURL::Value(String::FromUtf8In(
                        urls.base.unwrap_or("").as_bytes(),
                        &document.StyleSheets().Allocators().strings,
                    )),
                    urls.provider.clone(),
                ),
                in_quirks_mode,
                is_html_document: document.Query(document.Root()).Has(StyleNodeState::InHTMLDocument),
                referrer_policy: policy,
                execution_context: has_execution.then_some(DocumentExecutionContextSnapshot {
                    outgoing_referrer: outgoing,
                    secure_context_mode: secure,
                    world,
                }),
            };
            let current = Rc::new(CSSParserContext::FromDocument(&snapshot));
            owner.element_sheet = Some((
                revision,
                StyleSheetContents::new_in(
                    current,
                    String::new(),
                    None,
                    document.StyleSheets().Allocators().parsed.clone(),
                ),
            ));
        }
        DocumentCSSOMContext {
            document_identity: identity.Identity(),
            execution: if has_execution {
                owner.execution.borrow().upgrade()
            } else {
                None
            },
            document: owner.document.clone(),
            element_sheet: owner.element_sheet.as_ref().unwrap().1.clone(),
            is_html_element: document.Query(element).node.Namespace()
                == style_contracts::values::DOMNamespace::kHTML,
            in_quirks_mode,
        }
    }
}
