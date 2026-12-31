//! SVGResourceDocumentContent fetches for structurally external SVG <use>
//! references on the Document's fetcher (core/svg/svg_use_element.cc:241-259
//! UpdateTargetReference, core/svg/svg_resource_document_content.cc:277-301
//! Fetch, core/loader/resource/svg_document_resource.cc:41-150). The DOM
//! owner records which document URLs its use elements requested; this
//! fetcher starts each request, and on completion parses the response into
//! a resource Document and hands it back to the DOM owner, whose use
//! elements rebuild their shadow trees at the next style update.
use super::DocumentResourceFetcher;
use loader::document_loader::{DecodeText, RequireResponse, ResourceLoader};
use loader::network::{FetchCredentialsMode, FetchMode, RequestDestination, URLRequest};
use std::io;
use weborigin::content_security_policy::{CSPRequestContext, CSPWorld};

pub(super) struct PendingSVGResourceDocument {
    url: String,
    resource: ResourceLoader,
}

/// SVGDocumentResource's MimeTypeAllowed (svg_document_resource.cc:41-48).
fn MimeTypeAllowed(mime_type: &str) -> bool {
    matches!(
        mime_type.trim().to_ascii_lowercase().as_str(),
        "image/svg+xml" | "text/xml" | "application/xml" | "application/xhtml+xml"
    )
}

impl DocumentResourceFetcher {
    /// Start the SVGResourceDocumentContent fetches the Document's use
    /// elements requested since the last pass. Returns how many started.
    pub fn QueueSVGResourceDocuments(&self) -> usize {
        if foundation::SVG_DOCUMENTS.is_none() {
            return 0;
        }
        let urls = self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .TakePendingSVGResourceDocumentFetches();
        let mut started = 0;
        for url in urls {
            match self.StartSVGResourceDocument(&url) {
                Ok(resource) => {
                    self.pending_svg_resource_documents
                        .borrow_mut()
                        .push(PendingSVGResourceDocument { url, resource });
                    started += 1;
                }
                // A blocked or invalid request finishes as an error
                // (SVGResourceDocumentContent::Fetch returns null).
                Err(_) => self
                    .document
                    .borrow_mut()
                    .GetDocumentMut()
                    .DidLoadSVGResourceDocument(&url, None),
            }
        }
        started
    }

    /// SVGResourceDocumentContent::Fetch: a same-origin request
    /// (SVGUseElement::UpdateTargetReference sets RequestMode::kSameOrigin)
    /// with the image request context and destination.
    fn StartSVGResourceDocument(&self, url: &str) -> io::Result<ResourceLoader> {
        let mut request = URLRequest {
            url: url.to_owned(),
            referrer: self.engine.Context().DocumentURL(),
            destination: RequestDestination::kImage,
            ..Default::default()
        };
        let document = self.document.borrow();
        let document = document.GetDocument();
        let origin = loader::fetch::DocumentRequestOrigin(document);
        let security = self.fetch_security.borrow().clone().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "SVG resource document fetch requires the frame security owner",
            )
        })?;
        self.ConfigureSubresourceNetworkRequest(
            &mut request,
            security(document),
            FetchMode::SameOrigin,
            FetchCredentialsMode::Include,
            CSPRequestContext::Image,
            origin,
            CSPWorld::Main,
        )
        .map_err(io::Error::other)?;
        Ok(self.engine.Start(request))
    }

    pub fn HasPendingSVGResourceDocuments(&self) -> bool {
        if foundation::SVG_DOCUMENTS.is_none() {
            return false;
        }
        !self.pending_svg_resource_documents.borrow().is_empty()
    }

    /// SVGDocumentResource::NotifyFinished (svg_document_resource.cc:
    /// 120-150): an allowed MIME type with data becomes the resource
    /// Document; anything else is a decode error, and a failed load a load
    /// error. Returns the number of completions; each invalidates style so
    /// the observing use elements rebuild their instance trees.
    pub fn PollPendingSVGResourceDocuments(
        &self,
        client: &mut dyn super::DocumentResourceFetcherClient,
    ) -> usize {
        if foundation::SVG_DOCUMENTS.is_none() {
            return 0;
        }
        let mut finished = Vec::new();
        self.pending_svg_resource_documents
            .borrow_mut()
            .retain_mut(|pending| {
                if !pending.resource.Poll() {
                    return true;
                }
                finished.push((pending.url.clone(), pending.resource.TakeResult()));
                false
            });
        let completed = finished.len();
        for (url, result) in finished {
            let markup = RequireResponse(result).and_then(|response| {
                // ResourceLoader::DidReceiveResponse fails a subresource on
                // an HTTP error status.
                if response.status_code >= 400 {
                    return Err(io::Error::other("HTTP error status"));
                }
                if !MimeTypeAllowed(&response.mime_type) || response.body.is_empty() {
                    return Err(io::Error::other("SVG resource document decode error"));
                }
                DecodeText(&response)
            });
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let parsed = markup
                .ok()
                .and_then(|markup| html_parser::dom_parser::ParseSVGResourceDocument(document, &markup));
            document.DidLoadSVGResourceDocument(&url, parsed);
            drop(owner);
            client.Host().InvalidateLifecycle(foundation::LifecycleInvalidation::STYLE);
        }
        completed
    }
}
