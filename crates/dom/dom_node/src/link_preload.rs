//! HTMLLinkElement/LinkLoader's shared preload journal. The existing
//! insertion/attribute/removal walk records each original source transition;
//! ResourceFetcher consumes it at the synchronous DOM boundary or parser token.
use crate::persistent_document::PersistentDocument;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LinkPreloadReason {
    Attribute,
    MediaChange,
    Removed,
}
pub struct LinkPreloadMutation {
    pub node: u64,
    pub reason: LinkPreloadReason,
    pub active: bool,
    pub rel: String,
    pub as_: String,
    pub href: Option<String>,
    pub media: String,
    pub type_: String,
    pub cross_origin: Option<String>,
    pub referrer_policy: String,
    pub integrity: String,
    pub nonce: String,
    pub has_body: bool,
}
impl LinkPreloadMutation {
    pub fn IsPreloadAs(&self, destination: &str) -> bool {
        let has = |token| self.rel.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case(token));
        self.active && self.as_.eq_ignore_ascii_case(destination) && has("preload") && !has("expect")
    }
}
impl PersistentDocument {
    fn LinkPreloads(&self) -> &std::cell::RefCell<std::collections::VecDeque<LinkPreloadMutation>> {
        &self.document_metadata
            .get(&self.Node(self.Root()).Id())
            .expect("document root has metadata")
            .link_preloads
    }

    pub fn TakeLinkPreloads(&self) -> std::collections::VecDeque<LinkPreloadMutation> {
        self.LinkPreloads().take()
    }

    pub(super) fn LinkAttributeChanged(&mut self, node: usize, name: &str, namespace: &str) {
        if namespace.is_empty()
            && matches!(
                name,
                "rel"
                    | "as"
                    | "href"
                    | "type"
                    | "media"
                    | "crossorigin"
                    | "referrerpolicy"
                    | "integrity"
                    | "fetchpriority"
            )
            && self.IsConnectedToDocument(node)
        {
            if name == "media" && self.Node(node).IsHTMLElement("link") {
                self.LinkStyleMediaChanged(node);
            }
            self.RecordLinkPreload(
                node,
                if name == "media" {
                    LinkPreloadReason::MediaChange
                } else {
                    LinkPreloadReason::Attribute
                },
            );
        }
    }
    pub(super) fn RecordLinkPreload(&self, node: usize, reason: LinkPreloadReason) {
        let element = self.Node(node);
        if !element.IsHTMLElement("link") {
            return;
        }
        let attribute = |name| {
            element
                .FindAttribute(name)
                .map(|attribute| attribute.value.clone())
        };
        // HTMLLinkElement::ShouldLoadLink cc242-263. The preload branch only
        // loads active documents; disconnected/removal unconditionally aborts.
        let active = reason != LinkPreloadReason::Removed
            && self.IsActive()
            && self.IsConnectedToDocument(node);
        let href = attribute("href")
            .filter(|value| !value.is_empty())
            .and_then(|value| self.BaseURL().CompleteURL(&value))
            .map(|url| url.to_string());
        let has_body = self
            .GetRenderBlockingResourceManager()
            .is_some_and(|owner| owner.borrow().DocumentHasBody());
        self.LinkPreloads().borrow_mut().push_back(LinkPreloadMutation {
            node: element.Id(),
            reason,
            active,
            rel: attribute("rel").unwrap_or_default(),
            as_: attribute("as").unwrap_or_default(),
            href,
            media: attribute("media").unwrap_or_default(),
            type_: attribute("type").unwrap_or_default(),
            cross_origin: attribute("crossorigin"),
            referrer_policy: attribute("referrerpolicy").unwrap_or_default(),
            integrity: attribute("integrity").unwrap_or_default(),
            nonce: crate::content_security_policy::DocumentContentSecurityPolicy::NonceForElement(element)
                .unwrap_or_default().to_owned(),
            has_body,
        });
    }
}
