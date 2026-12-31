//! SVGResourceDocumentContent fetches for structurally external SVG <use>
//! references on the Document's fetcher (core/svg/svg_use_element.cc:241-259
//! UpdateTargetReference, core/svg/svg_resource_document_content.cc:277-301
//! Fetch, core/loader/resource/svg_document_resource.cc:41-150). The DOM
//! owner records which document URLs its use elements requested; this
//! fetcher starts each request and returns the decoded response or a
//! failure to the document engine. It owns the static resource Document
//! and rebuilds use shadow trees at the next style update.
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
            // A blocked request completes as a failure on this same pass.
            let resource = match self.StartSVGResourceDocument(&url) {
                Ok(resource) => {
                    started += 1;
                    resource
                }
                Err(error) => ResourceLoader::Failed(error),
            };
            self.pending_svg_resource_documents
                .borrow_mut()
                .push(PendingSVGResourceDocument { url, resource });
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

    /// SVGDocumentResource::UpdateContent (svg_document_resource.cc:
    /// 125-150). Release the queue borrow before the owner parses a response.
    /// Each failed request still completes once, with no markup.
    pub fn PollPendingSVGResourceDocuments(
        &self,
    ) -> impl ExactSizeIterator<Item = (String, Option<String>)> {
        let mut finished = Vec::new();
        if foundation::SVG_DOCUMENTS.is_some() {
            self.pending_svg_resource_documents
                .borrow_mut()
                .retain_mut(|pending| {
                    if !pending.resource.Poll() {
                        return true;
                    }
                    finished.push((
                        std::mem::take(&mut pending.url),
                        pending.resource.TakeResult(),
                    ));
                    false
                });
        }
        finished.into_iter().map(|(url, result)| {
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
            (url, markup.ok())
        })
    }
}
