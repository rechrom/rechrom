//! Main-frame link discovery and the associated image request. Selection of a
//! tab icon, its display size and the lifetime of the result belong to the embedder.
use super::*;
use loader::network::{FetchCredentialsMode, FetchMode};
use weborigin::content_security_policy::CSPRequestContext;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconURL {
    pub url: url::Url,
    /// WebIconSizesParser represents "any" by the empty size.
    pub sizes: Vec<(u32, u32)>,
}

fn icon_sizes(value: &str) -> Vec<(u32, u32)> {
    value
        .split_ascii_whitespace()
        .filter_map(|size| {
            if size.eq_ignore_ascii_case("any") {
                return Some((0, 0));
            }
            let (w, h) = size.split_once(['x', 'X'])?;
            let edge = |s: &str| {
                if s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                s.parse::<u32>().ok()
            };
            Some((edge(w)?, edge(h)?))
        })
        .collect()
}

impl DocumentResourceFetcher {
    // Document::IconURLs (core/dom/document.cc:8187-8268), kFavicon only.
    // Direct children of head, last matching declaration first. Resolve links
    // against the document base, but the implicit icon against the site origin.
    pub fn IconURLs(&self) -> Vec<IconURL> {
        let owner = self.document.borrow();
        let doc = owner.GetDocument();
        let mut icons = Vec::new();
        let head = doc.DocumentElementOf(doc.Root()).and_then(|root| {
            doc.Node(root)
                .Children()
                .iter()
                .copied()
                .find(|&n| doc.Node(n).IsHTMLElement("head"))
        });
        if let Some(head) = head {
            for &n in doc.Node(head).Children().iter().rev() {
                let link = doc.Node(n);
                if !link.IsHTMLElement("link") {
                    continue;
                }
                let attr = |name| link.FindAttribute(name).map_or("", |a| a.value.as_str());
                if !attr("rel")
                    .split_ascii_whitespace()
                    .any(|rel| rel.eq_ignore_ascii_case("icon"))
                    || !self.PreloadMediaMatches(attr("media"))
                {
                    continue;
                }
                let href = attr("href").trim_ascii();
                if href.is_empty() {
                    continue;
                }
                if let Some(url) = self.CompleteURL(href) {
                    icons.push(IconURL {
                        url,
                        sizes: icon_sizes(attr("sizes")),
                    });
                }
            }
        }
        if icons.is_empty() {
            // IconURL::DefaultFavicon (core/dom/icon_url.cc:35-46). Never
            // inherit the page's credentials, query, or fragment.
            if let Ok(url) = url::Url::parse(doc.DocumentURL()) {
                if matches!(url.scheme(), "http" | "https") {
                    if let Ok(url) = url::Url::parse(&format!(
                        "{}/favicon.ico",
                        url.origin().ascii_serialization()
                    )) {
                        icons.push(IconURL {
                            url,
                            sizes: Vec::new(),
                        });
                    }
                }
            }
        }
        icons
    }

    // MultiResolutionImageResourceFetcher::Start (modules/image_downloader/
    // multi_resolution_image_resource_fetcher.cc:119-136,197-224). Use the
    // originating frame's CSP, mixed-content checks, cookies and loader.
    pub fn PrepareImageDownload(&self, url: &url::Url) -> Option<URLRequest> {
        if !matches!(url.scheme(), "http" | "https" | "data" | "blob") {
            return None;
        }
        self.PrepareDocumentImageRequest(url.to_string(), None)
    }

    // MixedContentChecker::UpgradeInsecureRequest (core/loader/
    // mixed_content_checker.cc:1117-1171) runs before the network load.
    pub(super) fn PrepareDocumentImageRequest(
        &self,
        url: String,
        referrer_policy: Option<ReferrerPolicy>,
    ) -> Option<URLRequest> {
        let mut request = URLRequest {
            url,
            referrer_policy,
            destination: RequestDestination::kImage,
            ..Default::default()
        };
        let security = self.html_images.security.borrow().clone()?;
        let origin = loader::fetch::DocumentRequestOrigin(self.document.borrow().GetDocument());
        self.ConfigureImageNetworkRequest(
            &mut request,
            security(),
            FetchMode::NoCors,
            FetchCredentialsMode::Include,
            CSPRequestContext::Image,
            origin,
        )
        .ok()?;
        Some(request)
    }
}
