//! ResourcePreloader admission projected across HTML's package boundary.
//! Speculative requests borrow the document fetch context but have no element,
//! execution task or events.
#![allow(non_snake_case)]
use loader::document_loader::{ResolveUrl, ResourceLoader};
use crate::{DocumentResourceFetcher, ResponsiveImageInput, ResponsiveImageSourceInput};
use html_parser::preload_scanner::{PreloadCandidate, PreloadKind};
use loader::fetch::IResourceFetchEngine;
use loader::network::{ReferrerPolicy, RequestDestination, URLRequest};

/// PreloadHelper::StartPreload (preload_helper.cc:1101-1124) fetches a
/// streaming-capable ScriptResource for both scanner and link requests.
/// The script runner owns source decoding and compilation, never the scanner.
pub struct ClassicScriptPreload {
    pub resource: ResourceLoader,
    pub url: String,
    pub encoding: &'static str,
}

#[derive(Default)]
pub struct Preloads {
    pending: Vec<ResourceLoader>,
}

fn Attr<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}
fn Trim(value: &str) -> &str {
    value.trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
}

/// HTMLBaseElement::Process: use the first valid non-data/non-javascript base.
pub fn AcceptedBase(document_url: &str, spelling: &str) -> Option<String> {
    let resolved = ResolveUrl(document_url, Trim(spelling)).ok()?;
    let parsed = url::Url::parse(&resolved).ok()?;
    (!matches!(parsed.scheme(), "data" | "javascript")).then_some(resolved)
}

/// PreloadRequest::Start (preload_request.cc:126-140) leaves classic
/// scripts without a crossorigin attribute in no-cors mode. The display
/// check applies here. The origin restriction in BaseFetchContext is for
/// same-origin request mode (base_fetch_context.cc:232-258).
/// Until script requests carry the mixed-content and upgrade options, keep
/// cross-origin HTTP and URLs with embedded credentials off this path.
fn CanPreloadClassicScript(document: &dom::Document, url: &url::Url, nonce: &str) -> bool {
    let security = document.SecurityContext();
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && security.CanDisplay(url)
        && (url.scheme() == "https" || security.CanRequest(url.as_str()))
        && document.ContentSecurityPolicy().AllowsScriptPreload(url, nonce)
}

/// LinkLoader::LoadLink and PreloadHelper::PreloadIfNeeded
/// (link_loader.cc:111-143, preload_helper.cc:420-555,1101-1124).
/// The connected element has the actual base URL, media environment and
/// policy. This does not enable speculative scanning past a CSP boundary.
pub fn StartParserScriptPreload(
    document: &dom::Document,
    node: usize,
    engine: &dyn IResourceFetchEngine,
    media_matches: &dyn Fn(&str) -> bool,
) -> Option<ClassicScriptPreload> {
    let link = document.Node(node);
    let attr = |name| link.FindAttribute(name).map_or("", |a| a.value.as_str());
    if !attr("as").eq_ignore_ascii_case("script")
        || !attr("rel").split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("preload"))
        || attr("rel").split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("expect"))
        || link.FindAttribute("crossorigin").is_some()
        || !attr("integrity").is_empty()
        || (!attr("media").is_empty() && !media_matches(attr("media")))
    {
        return None;
    }
    let mime = Trim(attr("type").split(';').next().unwrap_or("")).to_ascii_lowercase();
    if !matches!(mime.as_str(), "" | "text/javascript" | "application/javascript"
        | "text/ecmascript" | "application/ecmascript") {
        return None;
    }
    let href = Trim(attr("href"));
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let url = document.BaseURL().CompleteURL(href)?;
    let nonce = dom::content_security_policy::DocumentContentSecurityPolicy::NonceForElement(link)?;
    if !CanPreloadClassicScript(document, &url, nonce) {
        return None;
    }
    let url = url.to_string();
    let resource = engine.StartWithLoadEventPolicy(URLRequest {
        url: url.clone(),
        destination: RequestDestination::kScript,
        referrer_policy: ReferrerPolicy::FromString(attr("referrerpolicy")),
        ..Default::default()
    }, loader::fetch::ResourceLoadEventPolicy::LinkPreload);
    Some(ClassicScriptPreload { resource, url, encoding: document.EncodingName() })
}

impl Preloads {
    pub fn Poll(&mut self) {
        self.pending.retain_mut(|load| !load.Poll());
    }
    /// Return a script client to its scheduler. Keep other resource clients here.
    pub fn Start(
        &mut self,
        document: &dom::Document,
        candidate: &PreloadCandidate,
        engine: &dyn IResourceFetchEngine,
        page: Option<&DocumentResourceFetcher>,
        document_url: &str,
        current_base: &str,
        base_seen: bool,
        scripting: bool,
        supports_modules: bool,
    ) -> Option<ClassicScriptPreload> {
        let has_policy = document.ContentSecurityPolicy().IsActive();
        // Uncommitted bases need base-uri admission. Other destinations
        // still need their own speculative, non-reporting policy clients.
        if has_policy && (candidate.kind != PreloadKind::Script
            || (!base_seen && !candidate.base_hrefs.is_empty()))
        {
            return None;
        }
        let attributes = &candidate.attributes;
        // Let the authoritative consumer discover them; never reuse bytes from
        // an incompatible speculative credentials/CORS or integrity request.
        if Attr(attributes, "crossorigin").is_some() || Attr(attributes, "integrity").is_some() {
            return None;
        }
        let predicted_base = if base_seen {
            None
        } else {
            candidate
                .base_hrefs
                .iter()
                .find_map(|href| AcceptedBase(document_url, href))
        };
        let base = predicted_base.as_deref().unwrap_or(current_base);
        let source = match candidate.kind {
            PreloadKind::Image => {
                if Attr(attributes, "loading").is_some_and(|s| s.eq_ignore_ascii_case("lazy")) {
                    return None;
                }
                let page = page?;
                let input = ResponsiveImageInput {
                    src: Attr(attributes, "src").map(str::to_owned),
                    srcset: Attr(attributes, "srcset").map(str::to_owned),
                    sizes: Attr(attributes, "sizes").map(str::to_owned),
                    picture_sources: candidate
                        .picture_sources
                        .iter()
                        .map(|source| ResponsiveImageSourceInput {
                            element: None,
                            srcset: Attr(source, "srcset").map(str::to_owned),
                            sizes: Attr(source, "sizes").map(str::to_owned),
                            media: Attr(source, "media").map(str::to_owned),
                            image_type: Attr(source, "type").map(str::to_owned),
                        })
                        .collect(),
                    ..Default::default()
                };
                page.SelectPreloadImage(&input, base)?.source
            }
            PreloadKind::StyleSheet => {
                let disposition = html_parser::link_style::ClassifyStyleSheetLink(
                    Attr(attributes, "rel").unwrap_or(""),
                    Attr(attributes, "type").unwrap_or(""),
                    Attr(attributes, "disabled").is_some(),
                );
                if !disposition.is_style_sheet || disposition.disabled || disposition.alternate {
                    return None;
                }
                let media = Attr(attributes, "media").unwrap_or("");
                if !Trim(media).is_empty()
                    && !page.is_some_and(|page| page.PreloadMediaMatches(media))
                {
                    return None;
                }
                Attr(attributes, "href").unwrap_or("").to_owned()
            }
            PreloadKind::Script => {
                if !scripting {
                    return None;
                }
                let kind = Trim(Attr(attributes, "type").unwrap_or("")).to_ascii_lowercase();
                let module = kind == "module";
                if (module && !supports_modules)
                    || (!module && Attr(attributes, "nomodule").is_some() && supports_modules)
                    || (!module
                        && !matches!(
                            kind.as_str(),
                            "" | "text/javascript"
                                | "application/javascript"
                                | "text/ecmascript"
                                | "application/ecmascript"
                        ))
                {
                    return None;
                }
                // Module fetch identity also includes its credentials mode;
                // leave it with ModuleResources until that typed contract exists.
                if module {
                    return None;
                }
                Attr(attributes, "src").unwrap_or("").to_owned()
            }
        };
        let source = Trim(&source);
        if source.is_empty() || source.starts_with('#') {
            return None;
        }
        let url = ResolveUrl(base, source).ok()?;
        let parsed = url::Url::parse(&url).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        // PreloadRequest::Start (preload_request.cc:139-159). As for link
        // preloads, admit only a compatible default-mode script under CSP.
        // The actual parser element must independently authorize any reuse.
        if has_policy && !CanPreloadClassicScript(
            document,
            &parsed,
            Attr(attributes, "nonce").unwrap_or_default(),
        ) {
            return None;
        }
        let policy = Attr(attributes, "referrerpolicy")
            .and_then(ReferrerPolicy::FromString)
            .or_else(|| {
                candidate
                    .referrer_policy
                    .as_deref()
                    .and_then(ReferrerPolicy::FromString)
            })
            .unwrap_or_else(|| engine.Context().ReferrerPolicy());
        let destination = match candidate.kind {
            PreloadKind::Image => RequestDestination::kImage,
            PreloadKind::StyleSheet => RequestDestination::kStyleSheet,
            PreloadKind::Script => RequestDestination::kScript,
        };
        browser_tracing::instant_with_text(
            "loading",
            "PreloadRequest",
            &url,
            &[
                ("destination", destination as u8 as f64),
                ("source_utf16_end", candidate.source_utf16_end as f64),
                ("from_insertion", candidate.from_insertion as u8 as f64),
            ],
        );
        let request = URLRequest {
            url,
            destination,
            defer: if candidate.kind == PreloadKind::Script
                && (Attr(attributes, "async").is_some() || Attr(attributes, "defer").is_some())
            {
                loader::network::RequestDefer::Lazy
            } else {
                loader::network::RequestDefer::None
            },
            referrer: document_url.to_owned(),
            referrer_policy: Some(policy),
            ..Default::default()
        };
        // HTMLResourcePreloader::Preload and PreloadRequest::Start
        // (html_resource_preloader.cc:161, preload_request.cc:94-183).
        // A later scan can encounter the stylesheet consumer after the
        // parser already started its link preload. Build the same typed
        // origin/mode/credentials in either order. Keep the scanner's
        // ordinary stylesheet load policy and never attach a link observer.
        let load = match (candidate.kind, page) {
            (PreloadKind::StyleSheet, Some(page)) => page.FetchStyleSheetResource(
                document,
                request,
                None,
                Attr(attributes, "nonce").unwrap_or_default(),
                loader::fetch::ResourceLoadEventPolicy::Regular,
            ),
            (PreloadKind::Script, _) => {
                let encoding = crate::ScriptFetchOptions::ClassicEncoding(
                    document,
                    Attr(attributes, "charset"),
                );
                return Some(ClassicScriptPreload {
                    url: request.url.clone(),
                    resource: engine.Start(request),
                    encoding,
                });
            }
            _ => engine.Start(request),
        };
        self.pending.push(load);
        None
    }
}
