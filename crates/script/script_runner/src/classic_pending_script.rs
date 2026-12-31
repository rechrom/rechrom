//! The encoding is part of a classic script fetch. A later DOM mutation
//! must not change how the fetched bytes are interpreted.
use dom::Document;
use foundation::text_codec::TextEncoding;
use loader::document_loader::{RequireResponse, ResourceLoader};
use std::io;
use std::sync::Arc;

// Blink core/script/classic_pending_script.cc:519-534,633-643 retains
// one ClassicScript from load completion through readiness and execution.
pub(crate) type ClassicSource = (Arc<String>, String);

pub(crate) struct ClassicPendingScript {
    pub resource: ResourceLoader,
    pub encoding: &'static str,
}

impl ClassicPendingScript {
    // core/script/script_loader.cc:841-865, classic_pending_script.cc:98-105.
    pub fn EncodingFor(tree: &Document, node: usize) -> &'static str {
        let element = tree.Node(node);
        if element.IsHTMLElement("script") {
            if let Some(encoding) = element
                .FindAttribute("charset")
                .and_then(|a| TextEncoding::for_label(a.value.as_bytes()))
            {
                return encoding.name();
            }
        }
        tree.EncodingName()
    }

    pub fn ConsumeSource(
        self,
        started: &crate::dynamic_scripts::StartedScripts,
        fallback_url: impl FnOnce() -> io::Result<String>,
    ) -> io::Result<ClassicSource> {
        let key = (self.resource.Identity(), self.encoding);
        if let Some(source) = started.borrow_mut().preloads.remove(&key) {
            return Ok(source);
        }
        self.TakeSource(fallback_url)
    }

    // platform/loader/fetch/resource.cc:658-660 and
    // core/loader/resource/script_resource.cc:548-552. The response can
    // override the fetch encoding, and the resource decoder handles BOMs.
    pub fn TakeSource(
        mut self,
        fallback_url: impl FnOnce() -> io::Result<String>,
    ) -> io::Result<ClassicSource> {
        let response = RequireResponse(self.resource.TakeResult())?;
        let name = if response.final_url.is_empty() {
            fallback_url()?
        } else {
            response.final_url
        };
        let label = TextEncoding::resource_label(&response.text_encoding)
            .map_or(self.encoding, TextEncoding::name);
        Ok((
            Arc::new(html_parser::DecodeTextResource(label, &response.body)?),
            name,
        ))
    }
}
