//! Navigator.sendBeacon (Chromium modules/beacon/navigator_beacon.cc at
//! 6c1d401f, NavigatorBeacon::SendBeaconImpl:73-164 with CanSendBeacon:
//! 45-61, and core/loader/ping_loader.cc SendBeaconCommon:67-102) over the
//! Window's request loader.
//!
//! `sendBeacon` is a host member of the generated Navigator (webapi_window
//! navigator_beacon.idl); the facade hands its converted arguments here
//! with the Window's wrapper store, whose Blob / FormData / URLSearchParams
//! wrappers `body::ExtractBody` reads. The beacon is a keepalive POST the
//! loader sends as a native job whose completion nobody waits for
//! (`LoaderClient::Beacon`).
//!
//! Gaps: the loader's jobs are dropped with the Window on navigation
//! (`XMLHttpRequestLoader::Clear`), so a beacon sent from unload handlers
//! does not outlive its document as Blink's keepalive loads do; the
//! Content Security Policy connect-src check (ping_loader.cc:70-75) is not
//! run.

use std::cell::RefCell;

use javascript::javascript_runtime::HostValue;
use loader::fetch::xhr_transport::XMLHttpRequestData;
use webapi_bindings::idl::{IDLException, IDLResult};

use crate::body::{ExtractBody, ExtractedBody};
use crate::wrapper_store::FetchBindingsHost;
use crate::xml_http_request::XMLHttpRequestLoader;

/// ResourceFetcher's keepalive inflight quota (resource_fetcher.cc
/// kKeepaliveInflightBytesQuota): 64 KiB of keepalive request bodies in
/// flight per frame; a beacon over it fails to load, so sendBeacon answers
/// false.
pub const KEEPALIVE_INFLIGHT_BYTES_QUOTA: usize = 64 * 1024;

/// NavigatorBeacon::SendBeaconImpl: `url` is the converted USVString,
/// `data` the converted `(ReadableStream or XMLHttpRequestBodyInit)?`
/// (None / null / undefined: no body). `base_url` completes the URL
/// (ExecutionContext::CompleteURL) and `referrer` is the Document URL.
/// Answers whether the beacon was queued.
pub fn SendBeacon(
    store: &dyn FetchBindingsHost,
    loader: &RefCell<XMLHttpRequestLoader>,
    random_bytes: &dyn Fn(&mut [u8]),
    base_url: &str,
    referrer: &str,
    url: &HostValue,
    data: Option<&HostValue>,
) -> IDLResult<bool> {
    let url = match url {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        _ => String::new(),
    };
    // ExecutionContext::CompleteURL, then CanSendBeacon (45-61).
    let base = url::Url::parse(base_url).ok();
    let completed = url::Url::options().base_url(base.as_ref()).parse(&url);
    let Ok(completed) = completed else {
        return Err(IDLException::TypeError(
            "The URL argument is ill-formed or unsupported.".into(),
        ));
    };
    if !matches!(completed.scheme(), "http" | "https") {
        return Err(IDLException::TypeError(
            "Beacons are only supported over HTTP(S).".into(),
        ));
    }
    // The body (BeaconData::Serialize: the extracted bytes and their
    // Content-Type; a null `data` sends no body).
    let extracted = match data {
        None | Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => None,
        Some(value) => Some(ExtractBody(store, random_bytes, value)?),
    };
    let (body, content_type) = match extracted {
        Some(ExtractedBody { data, content_type }) => (data.ReadSync()?.to_vec(), content_type),
        None => (Vec::new(), None),
    };
    // SendBeaconCommon (67-102): a keepalive POST; over the keepalive
    // quota the load fails and the beacon is not allowed.
    let mut loader = loader.borrow_mut();
    if loader.KeepaliveInflightBytes() + body.len() > KEEPALIVE_INFLIGHT_BYTES_QUOTA {
        return Ok(false);
    }
    let mut headers = Vec::new();
    if let Some(content_type) = content_type {
        headers.push(("Content-Type".to_owned(), content_type));
    }
    loader.StartBeacon(&XMLHttpRequestData {
        method: "POST".into(),
        url: completed.as_str().to_owned(),
        referrer: referrer.to_owned(),
        body,
        headers,
    });
    Ok(true)
}
