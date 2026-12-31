//! Blink core/html/parser/html_meta_charset_parser.cc:38-138.
use loader_html_tokenizer::idioms::EncodingFromMetaAttributes;
use loader_html_tokenizer::options::HTMLParserOptions;
use loader_html_tokenizer::token::TokenType;
use loader_html_tokenizer::tokenizer::HTMLTokenizer;
use loader_html_tokenizer::segmented_string::SegmentedString;
use crate::html_tag_names::{html_names::HTMLTag, LookupHtmlTag};
use foundation::{text_codec::TextEncoding, BlinkString};
use std::{ops::ControlFlow, pin::Pin};

pub(crate) struct HTMLMetaCharsetParser {
    tokenizer: Pin<Box<HTMLTokenizer>>,
    input: SegmentedString,
    in_head: bool,
}

impl HTMLMetaCharsetParser {
    pub fn new() -> Self {
        Self {
            tokenizer: HTMLTokenizer::new(HTMLParserOptions::default()),
            input: SegmentedString::default(),
            in_head: true,
        }
    }

    // Use one code unit per byte until the actual encoding is known. Only
    // the tokenizer's unfinished input survives across network reads.
    pub fn CheckForMetaCharset(&mut self, data: &[u8]) -> ControlFlow<Option<TextEncoding>> {
        use HTMLTag::*;
        const MIN_BYTES: i32 = 1024;
        self.input
            .Append(&SegmentedString::from_string(&BlinkString::from_latin1(
                data,
            )));
        while let Some(token) = self.tokenizer.as_mut().NextToken(&mut self.input) {
            if matches!(token.GetType(), TokenType::kStartTag | TokenType::kEndTag) {
                let start = token.GetType() == TokenType::kStartTag;
                let tag = LookupHtmlTag(token.GetName().as_slice());
                if start {
                    if tag == kMeta {
                        if let Some(encoding) = EncodingFromMetaAttributes(token.Attributes()) {
                            return ControlFlow::Break(Some(encoding));
                        }
                    }
                    self.tokenizer.as_mut().UpdateStateForTag(tag);
                }
                if !matches!(
                    tag,
                    kScript | kNoscript | kStyle | kLink | kMeta | kObject | kTitle | kBase
                ) && !(start && matches!(tag, kHTML | kHead))
                {
                    self.in_head = false;
                }
            }
            if !self.in_head && self.input.NumberOfCharactersConsumed() >= MIN_BYTES {
                return ControlFlow::Break(None);
            }
            self.tokenizer.as_mut().ClearToken();
        }
        ControlFlow::Continue(())
    }
}
