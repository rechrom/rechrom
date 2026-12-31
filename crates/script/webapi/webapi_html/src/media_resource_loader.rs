//! ResourceMultiBufferDataProvider (third_party/blink/renderer/platform/
//! media/resource_multi_buffer_data_provider.cc at 6c1d401f): the document
//! thread's loads of one media resource, writing into the `media` engine's
//! MultiBufferDataSource the demuxer reads on the media thread.
//!
//! Each load is a streamed request through the frame's URL loader (the
//! Window's transport) with a `Range: bytes=<first>-` header, as
//! ResourceMultiBufferDataProvider::Start sends; a 206 answer marks the
//! server range-capable (UrlData::set_range_supported) and its
//! Content-Range gives the resource length. On a 200 or an overlapping
//! 206 the provider skips bytes preceding the requested position. When
//! the data source asks for another position (the demuxer read outside
//! the running load), the load is cancelled and a new one starts there.
//! A scheme the transport cannot stream (the transport refuses StartStream)
//! is loaded whole.
//!
//! The transport wakes the Window's media task source on the network
//! thread; [`MediaResourceLoader::Poll`] runs from that task (the URL
//! loader client's messages on the frame's loading task runner).

use std::sync::Arc;

use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpStreamEvent, XMLHttpStreamOperation};
use media::{MultiBufferDataSource, Wake};

use crate::html_media_element::MediaElementHost;

/// Bytes taken from the stream per poll step (the data pipe's read size).
const MAX_BYTES_PER_POLL: usize = 64 * 1024;
/// Bytes one task moves before it yields to the Window's other tasks.
const MAX_BYTES_PER_TASK: usize = 4 * 1024 * 1024;

pub(crate) struct MediaResourceLoader {
    url: String,
    referrer: String,
    source: Arc<MultiBufferDataSource>,
    stream: Option<Box<dyn XMLHttpStreamOperation>>,
    whole: Option<Box<dyn XMLHttpRequestOperation>>,
    /// The first byte the running load asked for.
    offset: u64,
    /// The response may start earlier than the provider's byte position.
    bytes_to_discard: u64,
    /// The element's CORS mode (its crossorigin attribute): None for no
    /// CORS, Some(true) for use-credentials.
    cors: Option<bool>,
    /// MultiBufferDataSource::IsCorsCrossOrigin of the responses so far.
    would_taint: bool,
}

impl MediaResourceLoader {
    pub(crate) fn new(url: String, referrer: String, source: Arc<MultiBufferDataSource>, cors: Option<bool>) -> Self {
        Self {
            url,
            referrer,
            source,
            stream: None,
            whole: None,
            offset: 0,
            bytes_to_discard: 0,
            cors,
            would_taint: false,
        }
    }

    /// WebMediaPlayer::WouldTaintOrigin: a response came from another
    /// origin without passing a CORS check.
    pub(crate) fn WouldTaintOrigin(&self) -> bool {
        self.would_taint
    }

    // The response's CORS outcome (ResourceMultiBufferDataProvider::
    // DidReceiveResponse with UrlData's CORS mode): false when the
    // element asked for CORS and the check failed (the load fails, as
    // Chromium's CORS-enabled fetch does); otherwise records whether the
    // response taints.
    fn CheckAccess(&mut self, final_url: &str, headers: &[(String, String)]) -> bool {
        let response_url = if final_url.is_empty() { self.url.as_str() } else { final_url };
        let Ok(response) = url::Url::parse(response_url) else {
            return true;
        };
        // data: and blob: media are the document's own.
        if matches!(response.scheme(), "data" | "blob") {
            return true;
        }
        let document = url::Url::parse(&self.referrer).ok();
        let same_origin = document.as_ref().is_some_and(|document| document.origin() == response.origin());
        if same_origin {
            return true;
        }
        let Some(credentials) = self.cors else {
            self.would_taint = true;
            return true;
        };
        let document_origin = document.map(|document| document.origin().ascii_serialization()).unwrap_or_default();
        let allowed = Header(headers, "access-control-allow-origin").is_some_and(|value| {
            (value == "*" && !credentials) || value == document_origin
        });
        allowed
    }

    /// ResourceMultiBufferDataProvider::Start for `offset`.
    fn Start(&mut self, offset: u64, host: &MediaElementHost, wake: &Wake) {
        self.stream = None;
        self.whole = None;
        self.offset = offset;
        self.bytes_to_discard = 0;
        let mut headers = vec![("Range".to_owned(), format!("bytes={offset}-"))];
        // A CORS request names its origin (the server's Access-Control-
        // Allow-Origin answers it).
        if self.cors.is_some() {
            if let Ok(document) = url::Url::parse(&self.referrer) {
                let origin = document.origin();
                if origin.is_tuple() {
                    headers.push(("Origin".to_owned(), origin.ascii_serialization()));
                }
            }
        }
        let request = XMLHttpRequestData {
            method: "GET".into(),
            url: self.url.clone(),
            referrer: self.referrer.clone(),
            body: Vec::new(),
            headers,
            ..Default::default()
        };
        match (host.start_stream)(&request) {
            Ok(mut stream) => {
                stream.SetWakeCallback(wake.clone());
                self.stream = Some(stream);
            }
            Err(_) => {
                let whole_request = XMLHttpRequestData {
                    headers: Vec::new(),
                    ..request
                };
                match (host.start_request)(&whole_request) {
                    Ok(mut operation) => {
                        operation.SetWakeCallback(wake.clone());
                        self.offset = 0;
                        self.whole = Some(operation);
                    }
                    Err(_) => self.source.DidFail(),
                }
            }
        }
    }

    /// Start the load the data source asked for and move the arrived
    /// response events into it.
    pub(crate) fn Poll(&mut self, host: &MediaElementHost, wake: &Wake) {
        if let Some(offset) = self.source.TakeLoadRequest() {
            self.Start(offset, host, wake);
        }
        let mut moved = 0usize;
        while let Some(stream) = &mut self.stream {
            if moved >= MAX_BYTES_PER_TASK {
                // Continue in the next task.
                wake();
                break;
            }
            match stream.Poll(MAX_BYTES_PER_POLL) {
                Ok(Some(XMLHttpStreamEvent::Response {
                    status,
                    final_url,
                    headers,
                    ..
                })) => {
                    if !(status == 0 || (200..300).contains(&status)) {
                        self.stream = None;
                        self.source.DidFail();
                        break;
                    }
                    if !self.CheckAccess(&final_url, &headers) {
                        self.stream = None;
                        self.source.DidFail();
                        break;
                    }
                    // resource_multi_buffer_data_provider.cc:285-315,380-383.
                    // Keep the provider at the requested position while skipping
                    // an earlier prefix. Otherwise a waiting reader can replace
                    // this very load on every arrival of an out-of-window byte.
                    let Some(range) = ResponseRange(status, self.offset, &headers) else {
                        self.stream = None;
                        self.source.Fail();
                        break;
                    };
                    self.bytes_to_discard = range.bytes_to_discard;
                    self.source.DidReceiveResponse(
                        self.offset,
                        range.total,
                        range.range_supported,
                        Some(final_url).filter(|url| !url.is_empty()),
                    );
                }
                Ok(Some(XMLHttpStreamEvent::Data(bytes))) => {
                    moved += bytes.len();
                    // resource_multi_buffer_data_provider.cc:414-429. Count
                    // skipped input towards the per-task budget, not the cache.
                    let discard = self.bytes_to_discard.min(bytes.len() as u64);
                    self.bytes_to_discard -= discard;
                    let data = &bytes[discard as usize..];
                    if !data.is_empty() {
                        self.source.DidReceiveData(data);
                    }
                }
                Ok(Some(XMLHttpStreamEvent::Finished)) => {
                    self.stream = None;
                    self.source.DidFinishLoading();
                }
                Ok(None) => break,
                Err(_) => {
                    self.stream = None;
                    self.source.DidFail();
                }
            }
        }
        if let Some(operation) = &mut self.whole {
            match operation.Poll() {
                Ok(Some(response)) => {
                    self.whole = None;
                    let headers = response.headers.clone();
                    if (response.status == 0 || (200..300).contains(&response.status))
                        && self.CheckAccess(&response.final_url, &headers)
                    {
                        let total = response.body.len() as u64;
                        self.source.DidReceiveResponse(0, Some(total), false, Some(response.final_url).filter(|url| !url.is_empty()));
                        self.source.DidReceiveData(&response.body);
                        self.source.DidFinishLoading();
                    } else {
                        self.source.DidFail();
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    self.whole = None;
                    self.source.DidFail();
                }
            }
        }
    }

    /// ResourceMultiBufferDataProvider's destruction: the loads stop.
    pub(crate) fn Cancel(&mut self) {
        self.stream = None;
        self.whole = None;
    }
}

fn Header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}

struct MediaResponseRange {
    bytes_to_discard: u64,
    total: Option<u64>,
    range_supported: bool,
}

// ResourceMultiBufferDataProvider::ParseContentRange and VerifyPartialResponse
// (resource_multi_buffer_data_provider.cc:521-562,584-607). A partial
// response must identify the span and cover the requested byte or its EOF.
fn ResponseRange(status: i64, requested: u64, headers: &[(String, String)]) -> Option<MediaResponseRange> {
    if status == 206 {
        let range = Header(headers, "content-range")?.strip_prefix("bytes ")?;
        let (span, length) = range.split_once('/')?;
        let (first, last) = span.split_once('-')?;
        let position = |value: &str| u64::try_from(value.parse::<i64>().ok()?).ok();
        let first = position(first)?;
        let last = position(last)?;
        let total = if length == "*" { None } else { Some(position(length)?) };
        if last < first || total.is_some_and(|size| last >= size) || first > requested || last + 1 < requested {
            return None;
        }
        return Some(MediaResponseRange {
            bytes_to_discard: requested - first,
            total,
            range_supported: true,
        });
    }
    let accept_ranges = Header(headers, "accept-ranges").is_some_and(|value| value.eq_ignore_ascii_case("bytes"));
    let encoded = Header(headers, "content-encoding").is_some_and(|value| !value.eq_ignore_ascii_case("identity"));
    let total = if encoded {
        None
    } else {
        Header(headers, "content-length").and_then(|value| value.parse::<u64>().ok())
    };
    Some(MediaResponseRange {
        bytes_to_discard: if status == 200 { requested } else { 0 },
        total,
        range_supported: accept_ranges,
    })
}
