// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleEngine entries over the Document's retained CSSOM source
//! (`crate::cssom_execution_context`): the source accessor and
//! StyleElement::CreateSheet. Chromium Document.cc:5069-5073,5335-5338.
#![allow(non_snake_case)]
use super::DocumentStyleEngine;
use crate::cssom_execution_context::{DocumentCSSOMContext, DocumentCSSOMSource};
use foundation::String;
use std::rc::Rc;
use style_parser::execution_context::{
    CSSReferrerPolicy, DOMWrapperWorld,
};

impl DocumentStyleEngine {
    pub(crate) fn CSSOMSource(&self) -> Rc<DocumentCSSOMSource> {
        self.cssom_document.clone()
    }
    pub(crate) fn CSSOMContextForElement(
        &self,
        document: &style_contracts::style_document::StyleDocument,
        element: usize,
        policy: CSSReferrerPolicy,
        world: Option<Rc<DOMWrapperWorld>>,
    ) -> DocumentCSSOMContext {
        self.cssom_document
            .CSSOMContextForElement(document, element, policy, world)
    }
}

impl DocumentStyleEngine {
    /// StyleElement::CreateSheet / CSSParserContext(document): keep original
    /// UTF-16 and the Document's retained parser/execution/counter owner.
    /// In particular IsForMarkupSanitization prohibits @import in the parser.
    pub(crate) fn ParseStyleElementSheet(
        &self,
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
        let context = self.CSSOMContextForElement(
            document,
            element,
            foundation::referrer_policy::ReferrerPolicy::default(),
            None,
        );
        let owners = document.StyleSheets().Allocators();
        let parsed = Rc::new(crate::parsed_style_sheet::ParseStyleSheetWithContextIn(
            &String::from_utf16_in(text, &owners.strings),
            context.ParserContext().clone(),
            false,
            owners,
        ));
        let mut sheet = crate::style_sheet_projection::ProjectStyleSheet(&parsed);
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
