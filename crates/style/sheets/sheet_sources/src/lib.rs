// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleElement::CreateSheet and StyleEngine::FindStyleSheetContents.
//! The document retains the cache. This engine only borrows it during a parse.
#![allow(non_snake_case)]
use cssom::CSSStyleSheet;
use std::{
    cell::OnceCell,
    collections::HashMap,
    rc::{Rc, Weak},
};
use style_contracts::{
    style_document::{StyleDocument, StyleRelation},
    values::DOMNodeType,
};
pub use style_model::css_parser_mode::CSSParserMode as SheetSourceMode;
use style_parser::css_parser_context::CSSParserContext;
pub use style_sheets::parsed_style_sheet::ParsedStyleSheet;
use style_sheets::{parsed_style_sheet, style_sheet_projection, DocumentCSSOMSource};

#[derive(Default)]
pub struct InlineSheetCache {
    entries: HashMap<u64, Weak<ParsedStyleSheet>>,
}

fn InlineSheetContentsKey(source: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hash);
    hash.finish()
}

impl InlineSheetCache {
    pub fn Prune(&mut self) {
        self.entries
            .retain(|_, contents| contents.strong_count() != 0);
    }
    // cpp: StyleEngine::FindStyleSheetContents / AddStyleSheetContents. CSSOM
    // attachment identity stays distinct; only immutable parse contents share.
    pub fn Intern(&mut self, parsed: Rc<ParsedStyleSheet>) -> (Rc<ParsedStyleSheet>, bool) {
        if !parsed.contents.IsCacheableForStyleElement() {
            return (parsed, false);
        }
        let source = parsed.source.Utf8();
        let key = InlineSheetContentsKey(&source);
        if let Some(cached) = self
            .entries
            .get(&key)
            .and_then(std::rc::Weak::upgrade)
            .filter(|cached| {
                cached.contents.IsCacheableForStyleElement()
                    && cached.source.Utf8() == source
                    && cached.contents.ParserContext() == parsed.contents.ParserContext()
            })
        {
            return (cached, true);
        }
        self.entries.insert(key, Rc::downgrade(&parsed));
        (parsed, false)
    }
}

/// The parser context is lazy and shared by all candidates in one update.
pub struct StyleElementSource<'a> {
    pub document: &'a StyleDocument,
    pub index: usize,
    pub cssom: &'a DocumentCSSOMSource,
    pub parser_context: &'a OnceCell<Rc<CSSParserContext>>,
    pub cache: &'a mut InlineSheetCache,
}

// Kept: StyleElement and CSSOM source parsing service, selected by sheet_update.
pub trait IStyleSheetSourceEngine {
    fn ParseStyleElement(&self, input: StyleElementSource<'_>) -> CSSStyleSheet;
    fn ParseSource(
        &self,
        document: &StyleDocument,
        text: &str,
        mode: SheetSourceMode,
    ) -> Rc<ParsedStyleSheet>;
    fn MaterializeLiveEdits(&self, sheet: &CSSStyleSheet) -> Option<CSSStyleSheet>;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

#[derive(Default)]
pub struct StyleSheetSourceEngine;
impl StyleSheetSourceEngine {
    /// StyleElement::CreateSheet / CSSParserContext(document): keep original
    /// UTF-16 and the Document's retained parser/execution/counter owner.
    /// In particular IsForMarkupSanitization prohibits @import in the parser.
    fn ParseStyleElementSheet(
        cssom: &DocumentCSSOMSource,
        document: &style_contracts::style_document::StyleDocument,
        element: usize,
        text: &[u16],
    ) -> Option<cssom::CSSStyleSheet> {
        // StyleElement.cc:60–62,244–246: only empty/text/css is a classic
        // stylesheet. The module tag runtime feature is not admitted here.
        let node = document.Query(element).node;
        let kind = node.AttributeValueUTF16("type");
        if kind.as_deref().is_some_and(|value| {
            !value.is_empty()
                && !value.iter().copied().eq("text/css".bytes().map(u16::from))
                && !value
                    .iter()
                    .copied()
                    .map(|c| {
                        if c <= 127 {
                            (c as u8).to_ascii_lowercase() as u16
                        } else {
                            c
                        }
                    })
                    .eq("text/css".bytes().map(u16::from))
        }) {
            return None;
        }
        let context = cssom.CSSOMContextForElement(
            document,
            element,
            foundation::referrer_policy::ReferrerPolicy::default(),
            None,
        );
        let owners = document.StyleSheets().Allocators();
        let parsed = Rc::new(parsed_style_sheet::ParseStyleSheetWithContextIn(
            &foundation::String::from_utf16_in(text, &owners.strings),
            context.ParserContext().clone(),
            false,
            owners,
        ));
        let mut sheet = style_sheet_projection::ProjectStyleSheet(&parsed);
        sheet.AttachParsedBacking(&parsed.source.Utf8(), parsed.clone());
        let media = node
            .FindAttribute("media")
            .map_or_else(std::string::String::new, |a| a.value.clone());
        // StyleElement::CreateSheet/CSSStyleSheet::SetMediaQueries: keep the
        // owning element's outer media query on the canonical CSSOM sheet and
        // project it onto every parsed rule through the existing metadata API.
        sheet.SetLinkMetadata(node.Id(), false, false, std::string::String::new(), media);
        Some(sheet)
    }
}
impl IStyleSheetSourceEngine for StyleSheetSourceEngine {
    fn MaterializeLiveEdits(&self, sheet: &CSSStyleSheet) -> Option<CSSStyleSheet> {
        style_sheets::cssom_rules::MaterializeLiveEdits(sheet)
    }

    fn ParseSource(
        &self,
        document: &StyleDocument,
        text: &str,
        mode: SheetSourceMode,
    ) -> Rc<ParsedStyleSheet> {
        let owners = document.StyleSheets().Allocators();
        let source = foundation::String::FromUtf8In(text.as_bytes(), &owners.strings);
        Rc::new(parsed_style_sheet::ParseStyleSheetIn(
            &source,
            mode,
            style_parser::css_parser_context::CSSURLBase::new(
                parsed_style_sheet::SourceURL::Null,
                document
                    .StyleSheets()
                    .ParserEnvironment()
                    .urls
                    .provider
                    .clone(),
            ),
            owners,
        ))
    }
    fn ParseStyleElement(&self, input: StyleElementSource<'_>) -> CSSStyleSheet {
        let document = input.document;
        let index = input.index;
        let provider = document.StyleSheets().ParserEnvironment().urls.provider;
        if document.StyleSheets().ParserEnvironment().policy.sanitize {
            // serialization.cc:783-824's staging Document must retain its parser
            // profile: CSSParserImpl rejects @import in this context.
            // The ordinary inline-sheet cache has a different context.
            fn collect_utf16(document: &StyleDocument, index: usize, result: &mut Vec<u16>) {
                if document.Query(index).node.Type() == DOMNodeType::kText {
                    result.extend_from_slice(document.Query(index).TextUTF16());
                }
                for &child in document.Traverse(index, StyleRelation::Children).AsSlice() {
                    collect_utf16(document, child, result);
                }
            }
            let mut source_utf16 = Vec::new();
            collect_utf16(document, index, &mut source_utf16);
            return Self::ParseStyleElementSheet(input.cssom, document, index, &source_utf16)
                .unwrap_or_else(|| {
                    style_sheet_projection::ParseCSSIn(
                        provider.clone(),
                        "",
                        document.StyleSheets().Allocators(),
                    )
                });
        }
        let node = document.Query(index).node;
        fn text(document: &StyleDocument, index: usize, result: &mut String) {
            let node = document.Query(index).node;
            if node.Type() == DOMNodeType::kText {
                result.push_str(node.Data())
            }
            for &child in document.Traverse(index, StyleRelation::Children).AsSlice() {
                text(document, child, result)
            }
        }
        let mut css = String::new();
        text(document, index, &mut css);
        let valid_type = node
            .FindAttribute("type")
            .is_none_or(|a| a.value.is_empty() || a.value.eq_ignore_ascii_case("text/css"));
        let source = if valid_type { css.as_str() } else { "" };

        let context = input
            .parser_context
            .get_or_init(|| parsed_style_sheet::InlineStyleSheetParserContext(provider.clone()));
        if let Some(contents) = input
            .cache
            .entries
            .get(&InlineSheetContentsKey(source))
            .and_then(Weak::upgrade)
            .filter(|contents| {
                contents.contents.IsCacheableForStyleElement()
                    && contents.source.Utf8() == source
                    && contents.contents.ParserContext() == context
            })
        {
            let mut projection = style_sheet_projection::ProjectStyleSheet(&contents);
            projection.AttachParsedBacking(source, contents);
            return projection;
        }
        let sheet = style_sheet_projection::ParseCSSIn(
            provider.clone(),
            source,
            document.StyleSheets().Allocators(),
        );
        if let Some(contents) = sheet.ParsedBacking::<ParsedStyleSheet>() {
            input.cache.Intern(contents);
        }
        sheet
    }
}
