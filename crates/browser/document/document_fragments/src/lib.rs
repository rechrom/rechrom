//! Synchronous Document side of editing fragment requests.
//! Chromium serialization.cc:468-685,783-949, drag_controller.cc:175-218.
#![allow(non_snake_case)]

mod clipboard;
mod fragment;
mod staging;
mod text;

pub use clipboard::CreateClipboardWriterMarkup;
pub use staging::CreateStrictlyProcessedMarkupWithContext;

use dom::{persistent_document::DOMAttribute, DOMNamespace, DOM};
use html_parser::parser::parser_content_policy::ParserContentPolicy;
use interaction::{
    embedder::{
        components::MarkupSource,
        editing::{FragmentError, TextFragmentContext},
    },
    output::{FragmentMutation, FragmentSource},
};
use std::cell::RefCell;

type InteractionDocument = RefCell<DOM>;

pub struct DocumentFragmentEngine;

impl DocumentFragmentEngine {
    pub fn Apply(&self, document: &InteractionDocument, mutation: FragmentMutation<'_>) {
        *mutation.result = self.Create(document, mutation.identity, mutation.source);
    }

    fn Create(
        &self,
        document: &InteractionDocument,
        identity: u128,
        source: FragmentSource<'_>,
    ) -> Result<Option<dom::Node>, FragmentError> {
        let mut owner = document.borrow_mut();
        let native = owner.GetDocumentMut();
        if !native.IsActive() || native.RootHandle().Identity() != identity {
            return Err(FragmentError::DocumentChanged);
        }
        let root = match source {
            FragmentSource::Markup {
                markup,
                source,
                exporter,
            } => match source {
                MarkupSource::InsertHTML => {
                    fragment::Parse(native, markup, ParserContentPolicy::AllowScriptingContent)?
                }
                MarkupSource::ClipboardImage => fragment::Parse(
                    native,
                    markup,
                    ParserContentPolicy::DisallowScriptingAndPluginContent,
                )?,
                MarkupSource::Sanitized {
                    host,
                    offsets,
                    base_url,
                } => {
                    let Some(exporter) = exporter else {
                        return Ok(None);
                    };
                    // The staging lifecycle may reenter or navigate. Recheck the
                    // original root before parsing into the live document.
                    drop(owner);
                    return staging::Import(
                        exporter,
                        *host,
                        document,
                        identity,
                        markup,
                        offsets.start,
                        offsets.end,
                        base_url,
                    );
                }
            },
            FragmentSource::Text { context, text } => {
                let context = TextFragmentContext {
                    richly_editable: context.richly_editable,
                    preserve_newlines: context.preserve_newlines,
                    default_paragraph_separator: context.default_paragraph_separator,
                    enclosing_block_to_clone: context
                        .enclosing_block_to_clone
                        .map(|node| {
                            native
                                .FindNodeById(node)
                                .ok_or(FragmentError::InvalidSelection)
                        })
                        .transpose()?,
                };
                text::CreateFragmentFromText(native, &context, text)
            }
            FragmentSource::Image(value) => element(native, "img", "src", value),
            FragmentSource::HorizontalRule(value) => element(native, "hr", "id", value),
            FragmentSource::Link { url, label } => {
                let root = native.CreateDocumentFragment();
                let anchor = native.CreateElement(
                    DOMNamespace::kHTML,
                    "a".into(),
                    vec![DOMAttribute {
                        local_name: "href".into(),
                        value: url,
                        ..Default::default()
                    }],
                );
                let text = native.CreateTextUTF16(label);
                native.AppendChild(anchor, text);
                native.AppendChild(root, anchor);
                root
            }
        };
        Ok(Some(native.NodeHandle(root)))
    }
}

// InsertCommands::ExecuteInsertElement: attribute values are never parsed as HTML.
fn element(native: &mut dom::Document, tag: &str, attribute: &str, value: &str) -> usize {
    let root = native.CreateDocumentFragment();
    let element = native.CreateElement(DOMNamespace::kHTML, tag.into(), Vec::new());
    if !value.is_empty() {
        native.SetAttribute(
            element,
            DOMAttribute {
                local_name: attribute.into(),
                value: value.into(),
                ..Default::default()
            },
        );
    }
    native.AppendChild(root, element);
    root
}
