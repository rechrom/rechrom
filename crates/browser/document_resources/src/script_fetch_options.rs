//! ScriptLoader::PrepareScript (script_loader.cc:671–673,708–730) captures
//! the element's nonce and insertion state before starting the fetch.
use dom::content_security_policy::DocumentContentSecurityPolicy;
pub use dom::content_security_policy::ParserDisposition;
use loader::document_loader::ResourceLoader;
use loader::fetch::IResourceFetchEngine;
use loader::network::URLRequest;
use std::sync::Arc;
use weborigin::content_security_policy::CSPReportingDisposition;

#[derive(Clone)]
pub struct ScriptFetchOptions {
    policy: Arc<DocumentContentSecurityPolicy>,
    nonce: std::rc::Rc<str>,
    parser: ParserDisposition,
}

impl ScriptFetchOptions {
    pub fn ForDocument(policy: Arc<DocumentContentSecurityPolicy>) -> Self {
        Self {
            policy,
            nonce: "".into(),
            parser: ParserDisposition::ParserInserted,
        }
    }

    pub fn ForElement(document: &dom::Document, node: usize, parser: ParserDisposition) -> Self {
        Self {
            policy: document.ContentSecurityPolicy(),
            nonce: Self::Nonce(document.Node(node)).unwrap_or_default().into(),
            parser,
        }
    }

    /// ContentSecurityPolicy::IsNonceableElement (content_security_policy.cc:
    /// 225–262). Retain the preload client's conservative markup check.
    pub(crate) fn Nonce(element: &dom::persistent_document::DOMNode) -> Option<&str> {
        let nonce = element
            .FindAttribute("nonce")
            .map_or("", |a| a.value.as_str());
        if !nonce.is_empty()
            && element
                .Attributes()
                .iter()
                .any(|a| a.local_name.contains('<') || a.value.contains('<'))
        {
            return None;
        }
        Some(nonce)
    }

    /// A rejected request completes through the ordinary failure path. It
    /// must neither start a transport nor reuse a previous authorized load.
    pub fn Fetch(&self, engine: &dyn IResourceFetchEngine, request: URLRequest) -> ResourceLoader {
        if !self.policy.AllowScriptFromSource(
            &request.url,
            &self.nonce,
            self.parser,
            CSPReportingDisposition::Report,
        ) {
            return ResourceLoader::Failed("script blocked by Content Security Policy");
        }
        engine.Start(request)
    }
}
