//! ResourceMultiBufferDataProvider (third_party/blink/renderer/platform/
//! media/resource_multi_buffer_data_provider.cc at 6c1d401f): the document
//! thread's loads of one media resource, writing into the `media` engine's
//! MultiBufferDataSource the demuxer reads on the media thread.
//!
//! Each load is a streamed request through the frame's URL loader (the
//! Window's transport) with a `Range: bytes=<first>-` header, as
//! ResourceMultiBufferDataProvider::Start sends; a 206 answer marks the
//! server range-capable (UrlData::set_range_supported) and its
//! Content-Range gives the resource length, a 200 answer restarts the
//! cache at byte 0. When the data source asks for another position (the
//! demuxer read outside the running load), the running load is cancelled
//! and a new one starts there. A scheme the transport cannot stream (the
//! transport refuses StartStream) is loaded whole.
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
}

impl MediaResourceLoader {
    pub(crate) fn new(url: String, referrer: String, source: Arc<MultiBufferDataSource>) -> Self {
        Self {
            url,
            referrer,
            source,
            stream: None,
            whole: None,
            offset: 0,
        }
    }

    /// ResourceMultiBufferDataProvider::Start for `offset`.
    fn Start(&mut self, offset: u64, host: &MediaElementHost, wake: &Wake) {
        self.stream = None;
        self.whole = None;
        self.offset = offset;
        let request = XMLHttpRequestData {
            method: "GET".into(),
            url: self.url.clone(),
            referrer: self.referrer.clone(),
            body: Vec::new(),
            headers: vec![("Range".to_owned(), format!("bytes={offset}-"))],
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
                    let (offset, total, range_supported) = ResponseRange(status, self.offset, &headers);
                    self.source
                        .DidReceiveResponse(offset, total, range_supported, Some(final_url).filter(|url| !url.is_empty()));
                }
                Ok(Some(XMLHttpStreamEvent::Data(bytes))) => {
                    moved += bytes.len();
                    self.source.DidReceiveData(&bytes);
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
                    if response.status == 0 || (200..300).contains(&response.status) {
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

// ResourceMultiBufferDataProvider::DidReceiveResponse
// (resource_multi_buffer_data_provider.cc): a 206 answers the range it
// names (Content-Range: bytes first-last/length); any other success starts
// at byte 0 with Content-Length as the length (an encoded body's length is
// unknown).
fn ResponseRange(status: i64, requested: u64, headers: &[(String, String)]) -> (u64, Option<u64>, bool) {
    let accept_ranges = Header(headers, "accept-ranges").is_some_and(|value| value.eq_ignore_ascii_case("bytes"));
    if status == 206 {
        let mut offset = requested;
        let mut total = None;
        if let Some(range) = Header(headers, "content-range") {
            let range = range.trim_start_matches("bytes").trim();
            if let Some((span, length)) = range.split_once('/') {
                if let Some((first, _)) = span.split_once('-') {
                    if let Ok(first) = first.trim().parse::<u64>() {
                        offset = first;
                    }
                }
                total = length.trim().parse::<u64>().ok();
            }
        }
        return (offset, total, true);
    }
    let encoded = Header(headers, "content-encoding").is_some_and(|value| !value.eq_ignore_ascii_case("identity"));
    let total = if encoded {
        None
    } else {
        Header(headers, "content-length").and_then(|value| value.parse::<u64>().ok())
    };
    (0, total, accept_ranges)
}
