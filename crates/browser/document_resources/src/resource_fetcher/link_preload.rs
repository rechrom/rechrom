//! HTMLLinkElement -> LinkLoader -> PreloadHelper, for the connected owner.
//! Unlike the speculative scanner, a link observes completion of the shared
//! Resource and has a lifetime independent of the network operation.
use super::{DocumentResourceFetcher, RequestList};
use dom::content_security_policy::DocumentContentSecurityPolicy;
use dom::font_loading::WEB_FONT_RESOURCES;
use dom::link_preload::{LinkPreloadMutation, LinkPreloadReason};
use dom::persistent_document::DOMNode;
use dom::Document;
use loader::document_loader::ResourceLoader;
use loader::fetch::{ResourceLoadEventPolicy, ResourceLoadStatus};
use loader::network::{
    FetchCredentialsMode, FetchMode, ReferrerPolicy, RequestDestination, URLRequest,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use weborigin::content_security_policy::{CSPRequestContext, CSPWorld};

pub(super) struct StylePreloads {
    // LinkLoader keeps its matched PendingLinkPreload even after the finish
    // observer ran. A matching -> matching media change does not load again.
    matched: RefCell<HashMap<u64, Rc<()>>>,
    pending: RefCell<RequestList<FinishObserver>>,
}
struct FinishObserver {
    node: u64,
    owner: Weak<()>,
    resource: ResourceLoader,
}
impl StylePreloads {
    pub(super) fn new(allocator: memory_allocator::MemoryAllocator) -> Self {
        Self {
            matched: Default::default(),
            pending: RefCell::new(Vec::new_in(allocator)),
        }
    }

    pub(super) fn Clear(&self) {
        self.matched.borrow_mut().clear();
        self.pending.borrow_mut().clear();
    }
}

/// A networking task must still belong to the original link load. Reconnecting
/// the very same node and URL replaces the observer (link_loader.cc:204-213).
pub struct LinkPreloadEvent {
    node: u64,
    owner: Weak<()>,
    pub loaded: bool,
}
impl LinkPreloadEvent {
    pub fn Target(&self) -> Option<u64> {
        self.owner.upgrade().map(|_| self.node)
    }
}

impl DocumentResourceFetcher {
    /// LinkLoader::LoadLink (link_loader.cc:111-143). Consume the journal
    /// once, at parser insertion or the synchronous DOM mutation boundary.
    pub fn ProcessLinkPreloadMutations(&self, document: &Document) {
        for params in document.TakeLinkPreloads() {
            self.StylePreloadIfNeeded(document, &params);
            self.ModulePreloadIfNeeded(document, &params);
            if WEB_FONT_RESOURCES {
                self.FontPreloadIfNeeded(document, params);
            }
        }
    }

    /// PreloadHelper::PreloadIfNeeded (preload_helper.cc:420-598). Only
    /// fonts register with RenderBlockingResourceManager. Neither CSSOM nor
    /// @import processing starts until a stylesheet client consumes the bytes.
    fn StylePreloadIfNeeded(&self, document: &Document, params: &LinkPreloadMutation) {
        let preloads = &self.style_preloads;
        let node = params.node;
        if !params.IsPreloadAs("style") || !self.PreloadMediaMatches(&params.media) {
            preloads.matched.borrow_mut().remove(&node);
            return;
        }
        if params.reason == LinkPreloadReason::MediaChange
            && preloads.matched.borrow().contains_key(&node)
        {
            return;
        }
        preloads.matched.borrow_mut().remove(&node);
        let Some(url) = &params.href else { return };
        // MIMETypeRegistry::IsSupportedStyleSheetMIMEType. As with script
        // preloads, never claim a successful integrity check the loader lacks.
        if !(params.type_.is_empty() || params.type_.eq_ignore_ascii_case("text/css"))
            || !params.integrity.is_empty()
        {
            return;
        }
        let request = URLRequest {
            url: url.clone(),
            destination: RequestDestination::kStyleSheet,
            referrer_policy: ReferrerPolicy::FromString(&params.referrer_policy),
            ..Default::default()
        };
        let resource = self.FetchStyleSheetResource(
            document,
            request,
            params.cross_origin.as_deref(),
            &params.nonce,
            ResourceLoadEventPolicy::LinkPreload,
        );
        let owner = Rc::new(());
        preloads.pending.borrow_mut().push(FinishObserver {
            node,
            owner: Rc::downgrade(&owner),
            resource,
        });
        preloads.matched.borrow_mut().insert(node, owner);
    }

    /// LinkStyle::LoadStylesheetIfNeeded (link_style.cc:259-317) and
    /// PreloadHelper::StartPreload (preload_helper.cc:1125-1128) both use
    /// CSSStyleSheetResource::Fetch. Each client checks policy before reuse.
    pub fn FetchLinkedStyleSheet(
        &self,
        document: &Document,
        element: &DOMNode,
        request: URLRequest,
    ) -> ResourceLoader {
        self.FetchStyleSheetResource(
            document,
            request,
            element
                .FindAttribute("crossorigin")
                .map(|a| a.value.as_str()),
            DocumentContentSecurityPolicy::NonceForElement(element).unwrap_or_default(),
            ResourceLoadEventPolicy::Regular,
        )
    }

    pub(crate) fn FetchStyleSheetResource(
        &self,
        document: &Document,
        mut request: URLRequest,
        cross_origin: Option<&str>,
        nonce: &str,
        policy: ResourceLoadEventPolicy,
    ) -> ResourceLoader {
        let (mode, credentials) = match cross_origin {
            None => (FetchMode::NoCors, FetchCredentialsMode::Include),
            Some(value) if value.eq_ignore_ascii_case("use-credentials") => {
                (FetchMode::Cors, FetchCredentialsMode::Include)
            }
            Some(_) => (FetchMode::Cors, FetchCredentialsMode::SameOrigin),
        };
        let Some(security) = self.fetch_security.borrow().clone() else {
            return ResourceLoader::Failed("stylesheet fetch requires the frame security owner");
        };
        if let Err(error) = self.ConfigureSubresourceWithPolicy(
            &mut request,
            security(document),
            mode,
            credentials,
            CSPRequestContext::Style,
            loader::fetch::DocumentRequestOrigin(document),
            CSPWorld::Main,
            document
                .ContentSecurityPolicy()
                .RequestPolicyForStyle(nonce),
        ) {
            return ResourceLoader::Failed(error);
        }
        self.engine.StartWithLoadEventPolicy(request, policy)
    }

    pub fn HasPendingStylePreloads(&self) -> bool {
        !self.style_preloads.pending.borrow().is_empty()
    }

    /// PendingLinkPreload::FinishObserver::NotifyFinished and
    /// LinkLoader::NotifyFinished (pending_link_preload.cc:29-40,86-94,
    /// link_loader.cc:87-94). Keep load/error delivery off the parser stack.
    pub fn PollPendingStylePreloadsWithBudget(&self, budget: usize) -> Vec<LinkPreloadEvent> {
        let mut finished = Vec::new();
        if budget == 0 {
            return finished;
        }
        self.style_preloads
            .pending
            .borrow_mut()
            .retain_mut(|pending| {
                if pending.owner.upgrade().is_none() {
                    return false;
                }
                if finished.len() == budget || !pending.resource.Poll() {
                    return true;
                }
                finished.push(LinkPreloadEvent {
                    node: pending.node,
                    owner: pending.owner.clone(),
                    loaded: pending.resource.Status() == ResourceLoadStatus::kComplete,
                });
                false
            });
        // Several transfers can share a transport wakeup. Advance another
        // bounded turn only after progress, never spin on pending network I/O.
        if !finished.is_empty() && self.HasPendingStylePreloads() {
            self.engine.Context().RequestWake();
        }
        finished
    }
}
