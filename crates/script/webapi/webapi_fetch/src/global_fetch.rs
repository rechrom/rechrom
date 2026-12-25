//! fetch() (window_or_worker_global_scope_fetch.idl; Chromium
//! core/fetch/global_fetch.cc:65-170 ScopedFetcher::Fetch and
//! fetch_manager.cc's loader over the Window's request loader).
//!
//! The facade binds `fetch` as a host member of the generated Window: it
//! creates the Request by invoking the initial value of Request as
//! constructor with `input` and `init` (global_fetch.cc:79-85), creates the
//! promise and hands the native [`Request`] here. [`StartFetch`] answers a
//! `blob:` URL from the Document's PublicURLManager (FetchManager's
//! BlobURL loader) or prepares the network request the Window's loader
//! sends (`XMLHttpRequestLoader::StartFetch`); [`NetworkResponse`] is the
//! Response the promise resolves with once the loader completes
//! (Response::Create over the loader's FetchResponseData). A failed load
//! rejects with a TypeError ("Failed to fetch"), an abort with the
//! signal's reason (FetchManager::Loader::Abort).

use crate::body::BodyData;
use crate::headers::FetchHeaderList;
use crate::idl::{RequestCredentials, RequestMode, RequestRedirect, ResponseType};
use crate::request::Request;
use crate::response::Response;
use crate::wrapper_store::FetchBindingsHost;
use loader::fetch::xhr_transport::{FetchResponseType, XMLHttpRequestData, XMLHttpResponseData};
use loader::network::{FetchCredentialsMode, FetchMode, FetchRedirectMode, ReferrerPolicy};
use std::{rc::Rc, sync::Arc};
use webapi_bindings::idl::{IDLException, IDLResult};
use weborigin::content_security_policy::CSPRequestContext;

/// How a fetch proceeds once its Request exists.
pub enum FetchStart {
    /// Completed without the network: a `blob:` URL's Response.
    Response(Rc<Response>),
    /// The request the Window's loader sends.
    Network(XMLHttpRequestData),
}

fn Failed() -> IDLException {
    IDLException::TypeError("Failed to fetch".into())
}

/// The request data of `request` (FetchRequestData passed to the
/// FetchManager, global_fetch.cc:88-89): method, URL, the Document URL as
/// referrer, header list and body bytes. A `blob:` URL resolves in the
/// Document's PublicURLManager (only GET; an unregistered URL is a network
/// error).
pub fn StartFetch(
    store: &dyn FetchBindingsHost,
    request: &Request,
    referrer: &str,
) -> IDLResult<FetchStart> {
    let url = request.url.as_str().to_owned();
    if request.url.scheme() == "blob" {
        if request.method != "GET" {
            return Err(Failed());
        }
        let document = store.Document().ok_or_else(Failed)?;
        let blob = {
            let document = document.borrow();
            let manager = document.GetDocument().SecurityContext().PublicURLManager();
            manager.Read(&url)
        };
        let blob = blob.ok_or_else(Failed)?;
        let mut headers = FetchHeaderList::default();
        headers.Append("Content-Length", &blob.bytes.len().to_string());
        headers.Append("Content-Type", &blob.content_type);
        return Ok(FetchStart::Response(Response::FromNetwork(
            200,
            "OK".into(),
            vec![url],
            &headers,
            Some(blob.bytes.clone()),
            ResponseType::Basic,
        )));
    }
    let body = match request.body.Buffer() {
        Some(BodyData::Bytes(bytes)) => bytes.to_vec(),
        Some(data) => data.ReadSync()?.to_vec(),
        None => Vec::new(),
    };
    let headers = request.headers.header_list.borrow().SortAndCombine();
    // FetchManager::Loader::PerformHTTPFetch (fetch_manager.cc:1129-1156).
    // An explicit referrer (including "") never changes the request initiator.
    let settings = store.FetchSettings().ok_or_else(Failed)?;
    let mut fetch = settings.Request(
        CSPRequestContext::Fetch,
        match request.mode {
            RequestMode::Cors => FetchMode::Cors,
            RequestMode::SameOrigin => FetchMode::SameOrigin,
            RequestMode::NoCors => FetchMode::NoCors,
            RequestMode::Navigate => return Err(Failed()),
        },
        match request.credentials {
            RequestCredentials::Omit => FetchCredentialsMode::Omit,
            RequestCredentials::SameOrigin => FetchCredentialsMode::SameOrigin,
            RequestCredentials::Include => FetchCredentialsMode::Include,
        },
        match request.redirect {
            RequestRedirect::Follow => FetchRedirectMode::Follow,
            RequestRedirect::Error => FetchRedirectMode::Error,
            RequestRedirect::Manual => FetchRedirectMode::Manual,
        },
        request.keepalive,
    );
    fetch.preflight_cache_mode =
        loader::network::cors::PreflightCacheMode::FromRequestCache(request.cache.AsStr());
    let referrer = match request.referrer.as_str() {
        "about:client" => referrer,
        other => other,
    };
    Ok(FetchStart::Network(XMLHttpRequestData {
        method: request.method.clone(),
        url,
        referrer: referrer.to_owned(),
        referrer_policy: Some(
            ReferrerPolicy::FromString(request.referrer_policy.AsStr())
                .unwrap_or(settings.referrer_policy),
        ),
        fetch: Some(fetch),
        body,
        headers,
        ..Default::default()
    }))
}

pub(crate) fn ResponseKind(kind: FetchResponseType) -> ResponseType {
    match kind {
        FetchResponseType::Basic => ResponseType::Basic,
        FetchResponseType::Cors => ResponseType::Cors,
        FetchResponseType::Opaque => ResponseType::Opaque,
        FetchResponseType::OpaqueRedirect => ResponseType::Opaqueredirect,
    }
}

/// Response::Create over the loader's filtered response. The MIME type
/// the transport resolved is the Content-Type when the header list has
/// none.
pub fn NetworkResponse(response: XMLHttpResponseData) -> Rc<Response> {
    let mut headers = FetchHeaderList::default();
    for (name, value) in &response.headers {
        headers.Append(name, value);
    }
    if !headers.Has("content-type") && !response.mime_type.is_empty() {
        headers.Append("Content-Type", &response.mime_type);
    }
    // FetchResponseData's URL list (fetch_manager.cc:762): every URL the
    // request was redirected through, so Response.redirected and
    // Response.url read the chain (response.cc:477-493).
    let response_type = ResponseKind(response.response_type);
    let null_body = response.HasNullBody();
    let url_list = if response.url_list.is_empty() && !response.final_url.is_empty() {
        vec![response.final_url]
    } else {
        response.url_list
    };
    Response::FromNetwork(
        u16::try_from(response.status).unwrap_or(0),
        response.status_text,
        url_list,
        &headers,
        (!null_body).then(|| Arc::from(response.body)),
        response_type,
    )
}
