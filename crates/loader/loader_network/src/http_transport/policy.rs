//! Request and response policy for one HTTP load, including all redirect
//! hops. An exchange only sends one prepared request. It never follows a
//! redirect, stores a cookie or interprets a response policy.
use super::{request_trace::RequestTrace, transport::*, HTTPTransportOptions, NetworkFetchOptions};
use crate::{cors, FetchCredentialsMode, FetchMode};
use base64::Engine;
use bytes::Bytes;
use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use http::{Method, Request, Response};
use std::{sync::atomic::Ordering, time::Instant};
use url::Url;
use weborigin::content_security_policy::CSPRequestContext;

pub(super) type WireStart = (Response<Box<dyn HTTPTransfer>>, Option<Instant>);

/// Both the network executor and a host event loop drive this exact exchange.
/// Only the consumer polls the body, and dropping it cancels the transfer.
pub(super) async fn send_wire(
    wire: &dyn HTTPTransport,
    request: WireRequest,
) -> std::io::Result<WireStart> {
    let mut transfer = wire.start(request)?;
    let mut response = std::future::poll_fn(|cx| transfer.poll_headers(cx)).await?;
    let sent = response
        .extensions_mut()
        .remove::<network_transport::SendStart>()
        .map(|v| v.0);
    Ok((response.map(|()| transfer), sent))
}

pub(super) trait Exchange {
    // A native connection can check the actual peer before sending bytes.
    fn prepare(&self, _request: &mut Request<Bytes>, _url: &Url, _redirect: bool) {}
    async fn send(&self, request: Request<Bytes>) -> Result<WireStart, TransferError>;
}

#[derive(Debug)]
pub(crate) struct TransferError {
    pub(crate) message: String,
    pub(crate) retryable: bool,
}

impl TransferError {
    pub(crate) fn new(message: impl Into<String>, retryable: bool) -> Self {
        Self {
            message: message.into(),
            retryable,
        }
    }
}

pub(crate) fn protocol_error(error: impl std::fmt::Display) -> TransferError {
    TransferError::new(error.to_string(), false)
}

fn http_url(value: &str) -> Result<Url, TransferError> {
    let url = Url::parse(value).map_err(protocol_error)?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(protocol_error("expected HTTP(S) URL"));
    }
    Ok(url)
}

fn build_headers(
    request: &HTTPRequestData,
    options: &HTTPTransportOptions,
) -> Result<HeaderMap, TransferError> {
    let mut headers = HeaderMap::new();
    for (name, value) in &request.headers {
        headers.append(
            HeaderName::from_bytes(name.as_bytes()).map_err(protocol_error)?,
            HeaderValue::from_str(value).map_err(protocol_error)?,
        );
    }
    for (name, value) in [
        (header::USER_AGENT, &options.user_agent),
        (header::ACCEPT_LANGUAGE, &options.accept_language),
    ] {
        if !headers.contains_key(&name) {
            headers.insert(name, HeaderValue::from_str(value).map_err(protocol_error)?);
        }
    }
    // The low-entropy User-Agent Client Hints, sent by default
    // (blink::IsClientHintSentByDefault: kUA, kUAMobile, kUAPlatform) on
    // every request to a potentially trustworthy URL: the browser adds them
    // to navigations (content/browser/client_hints/client_hints.cc:501-503
    // IsValidURLForClientHints, 719-744 UpdateNavigationRequestClientUa
    // HeadersImpl) and the renderer to subresources (FrameFetchContext::
    // AddClientHintsIfNecessary), both from the embedder's metadata; the
    // ch-ua* permissions policy defaults to `*`, so third-party requests
    // carry them too. A caller-supplied value wins.
    if let Some(metadata) = &options.user_agent_metadata {
        let trustworthy = Url::parse(&request.url)
            .is_ok_and(|url| crate::sec_header_helpers::IsUrlPotentiallyTrustworthy(&url));
        if trustworthy {
            use weborigin::user_agent_metadata::{SerializeBooleanItem, SerializeStringItem};
            let platform = SerializeStringItem(&metadata.platform).unwrap_or_default();
            for (name, value) in [
                ("sec-ch-ua", metadata.SerializeBrandMajorVersionList()),
                (
                    "sec-ch-ua-mobile",
                    SerializeBooleanItem(metadata.mobile).to_owned(),
                ),
                ("sec-ch-ua-platform", platform),
            ] {
                let name = HeaderName::from_static(name);
                if !headers.contains_key(&name) {
                    headers.insert(name, HeaderValue::from_str(&value).map_err(protocol_error)?);
                }
            }
        }
    }
    if !headers.contains_key(header::ACCEPT_ENCODING) {
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("gzip, deflate, br"),
        );
    }
    if !headers.contains_key(header::ACCEPT) {
        headers.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
    }
    if !request.referrer.is_empty() && !headers.contains_key(header::REFERER) {
        headers.insert(
            header::REFERER,
            HeaderValue::from_str(&request.referrer).map_err(protocol_error)?,
        );
    }
    Ok(headers)
}

// Chromium services/network/cors/preflight_controller.cc:107-163,239-258.
// Share the connection admission gate and timeout with the real request.
// The OPTIONS request itself never carries the payload or credentials.
async fn preflight(
    exchange: &impl Exchange,
    outgoing: &Request<Bytes>,
    names: &[String],
    fetch: &NetworkFetchOptions,
    cache: &cors::PreflightCache,
    tainted: bool,
) -> Result<(), TransferError> {
    let method = outgoing.method().as_str();
    if cors::IsCorsSafelistedMethod(method) && names.is_empty() {
        return Ok(());
    }
    let credentials = fetch.credentials;
    let key = fetch
        .storage_key
        .as_ref()
        .filter(|_| !tainted && fetch.preflight_cache_mode != cors::PreflightCacheMode::NoStore)
        .map(|key| (key.clone(), outgoing.uri().clone()));
    if fetch.preflight_cache_mode == cors::PreflightCacheMode::Default
        && key
            .as_ref()
            .is_some_and(|key| cache.CanSkip(key, method, names, credentials))
    {
        return Ok(());
    }
    let origin = outgoing.headers()[header::ORIGIN]
        .to_str()
        .map_err(protocol_error)?;
    let mut builder = Request::builder()
        .method(Method::OPTIONS)
        .uri(outgoing.uri())
        .header(header::ORIGIN, origin)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, method)
        .header(header::ACCEPT, "*/*");
    if !names.is_empty() {
        builder = builder.header(header::ACCESS_CONTROL_REQUEST_HEADERS, names.join(","));
    }
    for name in [
        "user-agent",
        "referer",
        "sec-fetch-mode",
        "sec-fetch-dest",
        "sec-fetch-site",
    ] {
        if let Some(value) = outgoing.headers().get(name) {
            builder = builder.header(name, value);
        }
    }
    let mut probe = builder.body(Bytes::new()).map_err(protocol_error)?;
    *probe.extensions_mut() = outgoing.extensions().clone();
    let (response, _) = exchange.send(probe).await?;
    if !response.status().is_success()
        || !cors::CheckAccess(response.headers(), origin, credentials)
    {
        return Err(protocol_error("CORS preflight failed"));
    }
    let result = cors::PreflightResult::Parse(response.headers(), credentials)
        .filter(|result| result.Allows(method, names, credentials))
        .ok_or_else(|| protocol_error("CORS preflight permissions denied"))?;
    if let Some(key) = key {
        cache.Store(key, result);
    }
    Ok(())
}

pub(super) async fn fetch_response<E: Exchange>(
    request: &HTTPRequestData,
    options: &HTTPTransportOptions,
    exchange: &E,
    trace: RequestTrace,
    attempt: usize,
) -> Result<ResponseStart, TransferError> {
    let mut url = http_url(&request.url)?;
    let mut method = Method::from_bytes(request.method.as_bytes()).map_err(protocol_error)?;
    let mut body = Bytes::copy_from_slice(&request.body);
    let mut headers = build_headers(request, options)?;
    let mut referrer_policy = request
        .referrer_policy
        .unwrap_or(crate::http_transport::ReferrerPolicy::UnsafeUrl);
    let mut referrer = headers
        .get(header::REFERER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let implicit_content_type =
        (!body.is_empty() || method == Method::POST) && !headers.contains_key(header::CONTENT_TYPE);
    if implicit_content_type
        && !request
            .fetch
            .as_ref()
            .is_some_and(NetworkFetchOptions::IsScriptRequest)
    {
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
    }
    let mut tainted_origin = false;
    // Whether the current hop's Cookie header came from the cookie store
    // (each hop's URLRequestHttpJob builds its own).
    let mut store_cookie_header = false;
    // The redirects followed inside this request (URLLoader's
    // OnReceiveRedirect chain), returned with the final response.
    let mut redirect_chain: Vec<RedirectInfo> = Vec::new();
    // net/url_request/url_request.h, URLRequest::kMaxRedirects.
    const MAX_REDIRECTS: usize = 20;
    for redirects in 0..=MAX_REDIRECTS {
        let mut cors_origin = None;
        let mut credentials_allowed = options.backend.credentials();
        if let Some(fetch) = &request.fetch {
            // FetchContext::CanRequest and KeepAliveURLLoader's retained
            // PolicyContainer check each redirect without a DOM callback.
            use weborigin::content_security_policy::CSPRedirectStatus;
            if redirects != 0 || fetch.IsScriptRequest() {
                let prepared = fetch.policy.PrepareRequestURL(url.as_str());
                url = http_url(&prepared.url)?;
                if fetch.upgrade_if_insecure {
                    if let Some(upgraded) =
                        crate::fetch_policy::UpgradeInsecureURL(fetch.policy.as_ref(), url.as_str())
                    {
                        url = http_url(&upgraded)?;
                    }
                }
                // The followed redirect's URL is the one actually requested
                // (ResourceRequest::SetUrl after the upgrade in
                // ResourceLoader::WillFollowRedirect).
                if let Some(last) = redirect_chain.last_mut() {
                    last.new_url = url.to_string();
                }
                if !fetch.AllowsCSP(url.as_str(), &request.url, redirects != 0) {
                    return Err(protocol_error("request blocked by Content Security Policy"));
                }
                if !fetch.context_detached.load(Ordering::Acquire) {
                    let mixed = if redirects > 0 && fetch.keepalive {
                        crate::fetch_policy::CheckRawKeepaliveRedirectMixedContent(
                            fetch.security.as_ref(),
                            fetch.policy.as_ref(),
                            url.as_str(),
                            &request.url,
                            fetch.context,
                            prepared.block_all_mixed_content,
                        )
                    } else {
                        crate::fetch_policy::CheckRawMixedContent(
                            &fetch.security,
                            fetch.policy.as_ref(),
                            url.as_str(),
                            &request.url,
                            fetch.context,
                            if redirects == 0 {
                                CSPRedirectStatus::NoRedirect
                            } else {
                                CSPRedirectStatus::FollowedRedirect
                            },
                            prepared.block_all_mixed_content,
                        )
                    };
                    if let Some(effect) = mixed.effect {
                        fetch
                            .mixed_content_effects
                            .lock()
                            .expect("mixed content effect queue poisoned")
                            .push(effect);
                        if let Some(wake) = &fetch.policy_effect_wake {
                            wake();
                        }
                    }
                    if let Some(reason) = mixed.blocked {
                        fetch.access_check_failed.store(true, Ordering::Release);
                        return Err(protocol_error(format!(
                            "mixed-content admission: {reason:?}"
                        )));
                    }
                }
            }
            if fetch.IsScriptRequest() {
                crate::sec_header_helpers::SetScriptMetadata(
                    fetch,
                    &url,
                    &redirect_chain,
                    &mut headers,
                );
            }
            // CorsURLLoader::StartRequest (cors_url_loader.cc:988-1048).
            // The CORS flag, unlike Request.mode, is not set for a same-origin GET.
            let cross_origin = tainted_origin || !fetch.requestor_origin.IsSameOrigin(url.as_str());
            if fetch.mode == FetchMode::SameOrigin && cross_origin {
                fetch.access_check_failed.store(true, Ordering::Release);
                return Err(protocol_error(
                    "same-origin Fetch mode rejects cross-origin URL",
                ));
            }
            let cors_flag = fetch.mode == FetchMode::Cors && cross_origin;
            headers.remove(header::ORIGIN);
            if cors_flag
                || (fetch.mode != FetchMode::Navigate
                    && method != Method::GET
                    && method != Method::HEAD)
            {
                let origin = if tainted_origin {
                    "null".to_owned()
                } else {
                    fetch.requestor_origin.Serialize()
                };
                headers.insert(
                    header::ORIGIN,
                    HeaderValue::from_str(&origin).map_err(protocol_error)?,
                );
                if cors_flag {
                    cors_origin = Some(origin);
                }
            }
            credentials_allowed &= match fetch.credentials {
                FetchCredentialsMode::Include => true,
                FetchCredentialsMode::SameOrigin => !cross_origin,
                FetchCredentialsMode::Omit => false,
            };
        }
        if redirects == 0 {
            referrer = referrer_policy.GenerateReferrer(&referrer, url.as_str());
        }
        headers.remove(header::REFERER);
        if !referrer.is_empty() {
            headers.insert(
                header::REFERER,
                HeaderValue::from_str(&referrer).map_err(protocol_error)?,
            );
        }
        // Fragments and URL userinfo are not part of the HTTP request target.
        let mut target = url.clone();
        target.set_fragment(None);
        // URLRequestHttpJob::AddCookieHeaderAndStart / SetCookieHeaderAndStart
        // (url_request_http_job.cc:799-871): each hop asks the context's
        // cookie store for the URL's cookies and sets the Cookie header,
        // unless the request may not carry credentials
        // (LOAD_DO_NOT_SEND_COOKIES). The same-site context compares the URL
        // with the requestor's site; a request without fetch options (a
        // navigation or document-initiated load) is treated as same-site,
        // since its SiteForCookies is not carried here.
        let cookie_options = crate::cookies::CookieOptions::ForHTTP(
            match request.fetch.as_ref().map(|fetch| &fetch.requestor_origin) {
                Some(crate::http_transport::FetchOrigin::Tuple { scheme, host, .. }) => {
                    crate::cookies::ComputeSameSiteContext(
                        url.as_str(),
                        Some((scheme.as_str(), host.as_str())),
                    )
                }
                Some(crate::http_transport::FetchOrigin::Opaque(_)) => {
                    crate::cookies::SameSiteCookieContext::CrossSite
                }
                None => crate::cookies::SameSiteCookieContext::SameSiteStrict,
            },
        );
        if store_cookie_header || !credentials_allowed {
            headers.remove(header::COOKIE);
            store_cookie_header = false;
        }
        if credentials_allowed {
            if let Some(store) = &options.cookie_store {
                let cookies = store.GetCookieListWithOptions(&url, &cookie_options);
                if !cookies.is_empty() {
                    let cookie_line = crate::cookies::CanonicalCookie::BuildCookieLine(&cookies);
                    if let Ok(value) = HeaderValue::from_bytes(cookie_line.as_bytes()) {
                        headers.insert(header::COOKIE, value);
                        store_cookie_header = true;
                    }
                }
            }
        }
        if !options.backend.credentials()
            && (!url.username().is_empty()
                || url.password().is_some()
                || headers.contains_key(header::AUTHORIZATION))
        {
            return Err(protocol_error(
                "host transport does not support credentials",
            ));
        }
        if credentials_allowed
            && !url.username().is_empty()
            && !headers.contains_key(header::AUTHORIZATION)
        {
            let credentials = format!("{}:{}", url.username(), url.password().unwrap_or_default());
            let decoded = percent_encoding::percent_decode_str(&credentials).collect::<Vec<u8>>();
            let value = format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(decoded)
            );
            headers.insert(
                header::AUTHORIZATION,
                HeaderValue::from_str(&value).map_err(protocol_error)?,
            );
        }
        target
            .set_username("")
            .map_err(|_| protocol_error("invalid URL username"))?;
        target
            .set_password(None)
            .map_err(|_| protocol_error("invalid URL password"))?;
        let mut outgoing = Request::builder()
            .method(method.clone())
            .uri(target.as_str())
            .body(body.clone())
            .map_err(protocol_error)?;
        *outgoing.headers_mut() = headers.clone();
        // Chromium net/http/http_network_transaction.cc:1404-1412. Recompute after
        // the redirect policy has selected the method for this hop.
        if outgoing.body().is_empty()
            && matches!(*outgoing.method(), Method::POST | Method::PUT)
            && !outgoing.headers().contains_key(header::TRANSFER_ENCODING)
        {
            outgoing.headers_mut().insert(
                header::CONTENT_LENGTH,
                header::HeaderValue::from_static("0"),
            );
        }
        exchange.prepare(&mut outgoing, &url, redirects != 0);
        if let (Some(fetch), Some(_)) = (&request.fetch, &cors_origin) {
            if matches!(
                fetch.context,
                CSPRequestContext::Fetch
                    | CSPRequestContext::XMLHttpRequest
                    | CSPRequestContext::Beacon
            ) {
                let names = cors::UnsafeNames(&request.headers, &headers);
                if let Err(error) = preflight(
                    exchange,
                    &outgoing,
                    &names,
                    fetch,
                    &options.preflight_cache,
                    tainted_origin,
                )
                .await
                {
                    fetch.access_check_failed.store(true, Ordering::Release);
                    return Err(error);
                }
            }
        }
        if options.trace_requests {
            eprintln!("HTTP {} {}", method, url);
        }
        trace.event(
            "HTTPRequestStart",
            &[("attempt", attempt as f64), ("redirect", redirects as f64)],
        );
        let (mut response, send_start) = exchange.send(outgoing).await?;
        let headers_end = Some(std::time::Instant::now());
        // URLRequestHttpJob::SaveCookiesAndNotifyHeadersComplete
        // (url_request_http_job.cc:1001-1129): every Set-Cookie line of this
        // response, redirects included, is created against the request URL
        // with the Date header as the server time and stored, unless the
        // request may not carry credentials (LOAD_DO_NOT_SAVE_COOKIES).
        if credentials_allowed {
            if let Some(store) = &options.cookie_store {
                let server_time = response
                    .headers()
                    .get(header::DATE)
                    .and_then(|value| value.to_str().ok())
                    .and_then(crate::cookies::ParseCookieExpirationTime);
                for value in response.headers().get_all(header::SET_COOKIE) {
                    let cookie_line = String::from_utf8_lossy(value.as_bytes());
                    if let Some(cookie) = crate::cookies::CanonicalCookie::Create(
                        &url,
                        &cookie_line,
                        store.CurrentTime(),
                        server_time,
                        crate::cookies::CookieSourceType::HTTP,
                    ) {
                        store.SetCanonicalCookie(cookie, &url, &cookie_options);
                    }
                }
            }
        }
        if options.trace_requests {
            eprintln!(
                "HTTP headers {:?} {} {}",
                response.version(),
                response.status(),
                url
            );
        }
        let response_address_space = response
            .extensions()
            .get::<network_transport::Peer>()
            .copied()
            .map(crate::fetch_policy::RawNetworkConnection::from)
            .map(|connection| match connection.transport {
                crate::fetch_policy::RawNetworkTransport::Proxied => {
                    crate::http_transport::IPAddressSpace::Unknown
                }
                crate::fetch_policy::RawNetworkTransport::Direct => request
                    .fetch
                    .as_ref()
                    .map(|fetch| connection.AddressSpace(fetch.security.as_ref()))
                    .unwrap_or_else(|| {
                        crate::fetch_policy::AddressSpaceFromIP(connection.peer.ip())
                    }),
            })
            .unwrap_or(crate::http_transport::IPAddressSpace::Unknown);
        if let (Some(fetch), Some(origin)) = (&request.fetch, cors_origin.as_deref()) {
            if !cors::CheckAccess(response.headers(), origin, fetch.credentials) {
                fetch.access_check_failed.store(true, Ordering::Release);
                return Err(protocol_error("CORS response denied"));
            }
        }
        let status = response.status();
        let (protocol, version) = match response.version() {
            http::Version::HTTP_09 => ("http/0.9", 9.0),
            http::Version::HTTP_10 => ("http/1.0", 10.0),
            http::Version::HTTP_11 => ("http/1.1", 11.0),
            http::Version::HTTP_2 => ("h2", 20.0),
            http::Version::HTTP_3 => ("h3", 30.0),
            _ => ("", 0.0),
        };
        trace.event(
            "HTTPResponseHeaders",
            &[
                ("attempt", attempt as f64),
                ("redirect", redirects as f64),
                ("status_code", status.as_u16() as f64),
                ("protocol", version),
                (
                    "content_length",
                    response
                        .headers()
                        .get(header::CONTENT_LENGTH)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.parse::<u64>().ok())
                        .map_or(-1.0, |length| length as f64),
                ),
            ],
        );
        let redirect_mode = request
            .fetch
            .as_ref()
            .map_or(crate::http_transport::FetchRedirectMode::Follow, |fetch| {
                fetch.redirect
            });
        if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
            && response.headers().contains_key(header::LOCATION)
            && redirect_mode == crate::http_transport::FetchRedirectMode::Error
        {
            return Err(protocol_error("Fetch redirect mode is error"));
        }
        if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
            && redirect_mode == crate::http_transport::FetchRedirectMode::Follow
        {
            if let Some(location) = response.headers().get(header::LOCATION) {
                if redirects == MAX_REDIRECTS {
                    return Err(protocol_error("HTTP redirect limit exceeded"));
                }
                let mut next = url
                    // HttpResponseHeaders::IsRedirect hands the raw Location
                    // bytes to GURL, which reads them as UTF-8 (an invalid
                    // sequence is canonicalized, never a failed redirect).
                    .join(&String::from_utf8_lossy(location.as_bytes()))
                    .map_err(protocol_error)?;
                // Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
                // net/url_request/redirect_info.cc:88-99 and
                // net/url_request/url_request_http_job.cc:1571-1576.
                // Ordinary HTTP redirects inherit the current fragment only
                // when Location omits it. An explicit trailing '#' clears it.
                // For an empty old fragment GURL::ComponentStringView returns
                // a null view, so SetRefStr makes no replacement (url/gurl.h:
                // 472-476, url/url_canon.h:1065-1080). The wire target above
                // still excludes fragments.
                if next.fragment().is_none() {
                    next.set_fragment(url.fragment().filter(|value| !value.is_empty()));
                }
                http_url(next.as_str())?;
                if let Some(fetch) = &request.fetch {
                    if fetch.mode == crate::http_transport::FetchMode::Cors
                        && (!next.username().is_empty() || next.password().is_some())
                    {
                        fetch.access_check_failed.store(true, Ordering::Release);
                        return Err(protocol_error("CORS redirect URL contains credentials"));
                    }
                    if next.origin() != url.origin()
                        && !fetch.requestor_origin.IsSameOrigin(url.as_str())
                    {
                        tainted_origin = true;
                    }
                }
                if next.origin() != url.origin() {
                    headers.remove(header::AUTHORIZATION);
                    headers.remove(header::COOKIE);
                }
                headers.remove(header::HOST);
                // RedirectInfo::ComputeRedirectInfo updates policy from this
                // response and further reduces the current request referrer.
                // Never recover a path already stripped on an earlier hop.
                let policy_header =
                    response_header_values(response.headers(), "referrer-policy").join(",");
                if let Some(policy) =
                    crate::http_transport::ReferrerPolicy::FromHeader(&policy_header)
                {
                    referrer_policy = policy;
                }
                referrer = referrer_policy.GenerateReferrer(&referrer, next.as_str());
                // net/url_request/redirect_info.cc:ComputeMethod. Fetch
                // converts POST on 301/302 and non-GET/HEAD on 303 to GET.
                if status.as_u16() == 303 && method != Method::GET && method != Method::HEAD
                    || matches!(status.as_u16(), 301 | 302) && method == Method::POST
                {
                    method = Method::GET;
                    body.clear();
                    headers.remove(header::CONTENT_LENGTH);
                    headers.remove(header::TRANSFER_ENCODING);
                    headers.remove(header::CONTENT_TYPE);
                    headers.remove(header::CONTENT_LANGUAGE);
                    headers.remove(header::CONTENT_ENCODING);
                    headers.remove(header::CONTENT_LOCATION);
                }
                redirect_chain.push(RedirectInfo {
                    headers_end,
                    status_code: i64::from(status.as_u16()),
                    url_before_redirect: url.to_string(),
                    new_url: next.to_string(),
                    new_method: method.as_str().to_owned(),
                    new_referrer: referrer.clone(),
                });
                url = next;
                drop(response);
                continue;
            }
        }
        if let Some(fetch) = &request.fetch {
            if fetch.keepalive && !fetch.succeeded.swap(true, Ordering::AcqRel) {
                fetch.metrics.Record(
                    fetch.context,
                    crate::http_transport::FetchKeepaliveRequestState::Succeeded,
                    fetch.context_detached.load(Ordering::Acquire),
                );
            }
        }
        let mime_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let encodings = response_header_values(response.headers(), "content-encoding").join(",");
        let referrer_policy =
            response_header_values(response.headers(), "referrer-policy").join(",");
        let content_security_policy =
            response_header_values(response.headers(), "content-security-policy");
        let content_security_policy_report_only =
            response_header_values(response.headers(), "content-security-policy-report-only");
        let permissions_policy =
            response_header_values(response.headers(), "permissions-policy").join(",");
        let feature_policy = response_header_values(response.headers(), "feature-policy").join(",");
        let document_policy =
            response_header_values(response.headers(), "document-policy").join(",");
        let document_policy_report_only =
            response_header_values(response.headers(), "document-policy-report-only").join(",");
        let require_document_policy =
            response_header_values(response.headers(), "require-document-policy").join(",");
        let content_dpr = response_content_dpr(response.headers());
        // ResourceResponse's combined HTTP Content-Language field. Preserve
        // the original octets as Latin-1, as for other HTTP field values.
        let content_language = response
            .headers()
            .get_all(header::CONTENT_LANGUAGE)
            .iter()
            .map(|value| {
                value
                    .as_bytes()
                    .iter()
                    .copied()
                    .map(char::from)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(",");
        let content_disposition = response
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .map(|value| value.as_bytes().iter().copied().map(char::from).collect())
            .unwrap_or_default();
        // Chromium 6c1d401fcca5 net/filter/filter_source_stream.cc:90-135
        // and net/url_request/url_request_job.cc:510-531. Only a fully
        // recognized coding chain installs a decoder. Content-Length still
        // describes the wire bytes, but cannot predict the decoded length.
        let decodes_content = !encodings.is_empty()
            && encodings.split(',').all(|coding| {
                matches!(
                    coding.trim().to_ascii_lowercase().as_str(),
                    "br" | "deflate" | "gzip" | "x-gzip" | "zstd"
                )
            });
        let expected_content_length = if decodes_content {
            None
        } else {
            response
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
        };
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.as_bytes().iter().copied().map(char::from).collect(),
                )
            })
            .collect();
        let status_text = response
            .extensions_mut()
            .remove::<network_transport::WireStatusText>()
            .map(|text| text.0)
            .unwrap_or_default();
        return Ok(ResponseStart {
            incoming: response.into_body(),
            response: HTTPResponseData {
                protocol,
                encoded_body_length: None,
                redirects: redirect_chain,
                send_start,
                headers_end,
                expected_content_length,
                headers,
                status: i64::from(status.as_u16()),
                status_text,
                final_url: url.to_string(),
                mime_type,
                content_dpr,
                content_disposition,
                content_language,
                request_referrer: Some(referrer),
                referrer_policy,
                content_security_policy,
                content_security_policy_report_only,
                response_address_space,
                permissions_policy,
                feature_policy,
                document_policy,
                document_policy_report_only,
                require_document_policy,
                response_end: None,
                body: Vec::new(),
            },
            encodings,
            head_only: method == Method::HEAD,
        });
    }
    unreachable!("redirect limit checked above")
}

pub(super) struct ResponseStart {
    pub response: HTTPResponseData,
    pub incoming: Box<dyn HTTPTransfer>,
    pub encodings: String,
    pub head_only: bool,
}

fn response_header_values(headers: &HeaderMap, name: &'static str) -> Vec<String> {
    headers
        .get_all(name)
        .iter()
        // Preserve even invalid/empty enforced CSP headers as a policy
        // boundary. Their presence must not disappear from preload admission.
        .map(|value| value.to_str().unwrap_or_default().to_owned())
        .collect()
}

fn response_content_dpr(headers: &HeaderMap) -> Option<f64> {
    // cpp: core/layout/layout_image.cc:177-185. Preserve the response-owned
    // DPR fact until the selected HTML image use applies the override.
    headers
        .get("content-dpr")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
}

#[cfg(test)]
mod response_header_tests {
    use super::*;

    #[test]
    fn content_dpr_accepts_only_positive_finite_numbers() {
        for (header, expected) in [
            ("2.5", Some(2.5)),
            (" 4 ", Some(4.0)),
            ("0", None),
            ("-1", None),
            ("NaN", None),
            ("invalid", None),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-dpr", HeaderValue::from_str(header).unwrap());
            assert_eq!(response_content_dpr(&headers), expected, "{header}");
        }
    }
}
