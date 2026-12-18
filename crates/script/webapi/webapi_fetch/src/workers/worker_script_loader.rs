//! WorkerClassicScriptLoader (core/workers/worker_classic_script_loader.cc
//! at 6c1d401f) on the worker thread: the top-level classic script
//! (DedicatedWorkerGlobalScope::FetchAndRunClassicScript,
//! dedicated_worker_global_scope.cc:315-363, off-main-thread fetch) and
//! importScripts' synchronous loads (LoadSynchronously, :106-133, from
//! WorkerGlobalScope::FetchClassicImportedScript).
//!
//! A `data:` URL is decoded as static data; a `blob:` top-level URL was
//! resolved by the parent (DedicatedWorker::Start's ResolveAsBlobURLToken)
//! and arrives as its bytes; http(s) loads go through the worker's own
//! transport (its WorkerFetchContext URLLoaderFactory), polled on the
//! worker thread, which blocks the worker like kRequestSynchronously.

use crate::workers::messaging_proxy::DedicatedWorkerObjectProxy;
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport,
};
use std::sync::Arc;
use std::time::Duration;

/// The largest script a worker loads (the data: decoder's limit).
const MAX_SCRIPT_BYTES: usize = 256 * 1024 * 1024;

/// How the parent hands the top-level script to the worker thread.
pub enum WorkerMainScript {
    /// Fetch the script URL on the worker thread.
    Fetch,
    /// A `blob:` URL the parent resolved in its PublicURLManager: the
    /// blob's bytes and type.
    Blob { bytes: Arc<[u8]>, content_type: String },
}

/// A loaded classic script: its decoded source text and response URL.
pub struct LoadedScript {
    pub source: String,
    pub response_url: String,
}

/// AllowedByNosniff::MimeTypeAsScript (platform/loader/fetch/
/// allowed_by_nosniff.cc) with the lax classic worker check: image, audio,
/// video and text/csv responses never run as script, and with
/// `X-Content-Type-Options: nosniff` only a JavaScript MIME type does.
fn MimeTypeAsScript(mime_type: &str, headers: &[(String, String)]) -> bool {
    let essence = mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if essence.starts_with("image/")
        || essence.starts_with("audio/")
        || essence.starts_with("video/")
        || essence == "text/csv"
    {
        return false;
    }
    let nosniff = headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("x-content-type-options")
            && value
                .split(',')
                .next()
                .is_some_and(|first| first.trim().eq_ignore_ascii_case("nosniff"))
    });
    !nosniff || IsSupportedJavaScriptMIMEType(&essence)
}

/// MIMETypeRegistry::IsSupportedJavaScriptMIMEType
/// (platform/network/mime/mime_type_registry.cc).
fn IsSupportedJavaScriptMIMEType(essence: &str) -> bool {
    matches!(
        essence,
        "application/ecmascript"
            | "application/javascript"
            | "application/x-ecmascript"
            | "application/x-javascript"
            | "text/ecmascript"
            | "text/javascript"
            | "text/javascript1.0"
            | "text/javascript1.1"
            | "text/javascript1.2"
            | "text/javascript1.3"
            | "text/javascript1.4"
            | "text/javascript1.5"
            | "text/jscript"
            | "text/livescript"
            | "text/x-ecmascript"
            | "text/x-javascript"
    )
}

/// The script's source text: UTF-8 with a leading BOM removed (classic
/// worker scripts decode as UTF-8 unless the response names another
/// charset; only UTF-8 is supported here).
fn DecodeScript(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// WorkerClassicScriptLoader's load of `url` (`top_level`: the worker's
/// main script, which also checks that a redirect stayed same-origin,
/// CheckSameOriginEnforcement). `Err` is NotifyError: a network error, a
/// non-2xx status or a blocked MIME type.
pub fn Load(
    transport: Option<&mut Box<dyn XMLHttpRequestTransport>>,
    url: &url::Url,
    referrer: &str,
    top_level: bool,
    proxy: &DedicatedWorkerObjectProxy,
) -> Result<LoadedScript, String> {
    let failed = || format!("The script at '{url}' failed to load.");
    match url.scheme() {
        "data" => {
            let (bytes, mime_type) =
                loader::network::DecodeStaticDataURL(url.as_str(), MAX_SCRIPT_BYTES)
                    .map_err(|_| failed())?;
            if !MimeTypeAsScript(&mime_type, &[]) {
                return Err(failed());
            }
            Ok(LoadedScript {
                source: DecodeScript(&bytes),
                response_url: url.as_str().to_owned(),
            })
        }
        "http" | "https" => {
            let transport = transport.ok_or_else(failed)?;
            let mut operation = transport
                .Start(&XMLHttpRequestData {
                    method: "GET".into(),
                    url: url.as_str().to_owned(),
                    referrer: referrer.to_owned(),
                    body: Vec::new(),
                    headers: Vec::new(),
                })
                .map_err(|_| failed())?;
            let response = loop {
                if proxy.IsRequestedToTerminate() {
                    return Err(failed());
                }
                match operation.Poll() {
                    Ok(Some(response)) => break response,
                    Ok(None) => std::thread::sleep(Duration::from_millis(1)),
                    Err(_) => return Err(failed()),
                }
            };
            // DidReceiveResponse (worker_classic_script_loader.cc:207-247).
            if response.status / 100 != 2 && response.status != 0 {
                return Err(failed());
            }
            if !MimeTypeAsScript(&response.mime_type, &response.headers) {
                return Err(failed());
            }
            if top_level {
                let same_origin = url::Url::parse(&response.final_url)
                    .is_ok_and(|final_url| final_url.origin() == url.origin());
                if !same_origin {
                    eprintln!(
                        "rechrom-worker-error\tScript at '{}' cannot be accessed from origin '{}'.",
                        response.final_url,
                        url.origin().ascii_serialization()
                    );
                    return Err(failed());
                }
            }
            Ok(LoadedScript {
                source: DecodeScript(&response.body),
                response_url: if response.final_url.is_empty() {
                    url.as_str().to_owned()
                } else {
                    response.final_url
                },
            })
        }
        // A blob: URL the worker did not receive from its parent: the
        // worker has no PublicURLManager of its own yet.
        _ => Err(failed()),
    }
}

/// The top-level script as the parent handed it over.
pub fn LoadTopLevel(
    transport: Option<&mut Box<dyn XMLHttpRequestTransport>>,
    url: &url::Url,
    referrer: &str,
    main_script: &WorkerMainScript,
    proxy: &DedicatedWorkerObjectProxy,
) -> Result<LoadedScript, String> {
    match main_script {
        WorkerMainScript::Blob {
            bytes,
            content_type,
        } => {
            if !MimeTypeAsScript(content_type, &[]) {
                return Err(format!("The script at '{url}' failed to load."));
            }
            Ok(LoadedScript {
                source: DecodeScript(bytes),
                response_url: url.as_str().to_owned(),
            })
        }
        WorkerMainScript::Fetch => Load(transport, url, referrer, true, proxy),
    }
}
