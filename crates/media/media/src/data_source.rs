//! MultiBufferDataSource (third_party/blink/renderer/platform/media/
//! multi_buffer_data_source.cc) over its MultiBuffer cache, with the
//! demuxer's BlockingUrlProtocol (media/filters/blocking_url_protocol.cc)
//! as the reader.
//!
//! The document thread's loader (ResourceMultiBufferDataProvider over the
//! frame's URL loader, in the bindings) writes the response bytes here; the
//! media thread's demuxer reads them through [`DataSourceReader`], which
//! blocks until the bytes it needs arrive, as FFmpegDemuxer's blocking
//! thread waits in BlockingUrlProtocol::Read. A read outside what the
//! current load will deliver asks the loader for a new HTTP range request
//! from that position when the server accepts ranges (MultiBufferReader
//! seeking to an uncached block starts a new provider at it).
//!
//! Deviations: the whole resource stays cached in memory (MultiBuffer
//! evicts with its global LRU); the readahead window is fixed (Chromium's
//! MultiBufferReader preload sizes adapt to bitrate and playback rate); a
//! load running into cached bytes keeps going and its bytes merge into the
//! cache (ResourceMultiBufferDataProvider stops at cached blocks).

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::notification::MediaNotificationQueue;

/// How far ahead of the reader a running load may be and still be waited
/// for instead of replaced by a range request (multi_buffer_data_source.cc
/// kMaxBufferPreload's order of magnitude).
const READAHEAD_BYTES: u64 = 2 * 1024 * 1024;

/// How long a blocked read waits before it re-checks for an abort.
const READ_POLL: Duration = Duration::from_millis(100);

#[derive(Default)]
struct State {
    /// Cached bytes: start offset -> contiguous bytes, disjoint and not
    /// touching (adjacent regions are merged).
    regions: BTreeMap<u64, Vec<u8>>,
    /// The resource's length (Content-Length / Content-Range), once known.
    total: Option<u64>,
    /// The server answered a range request with 206 (UrlData::
    /// range_supported).
    range_supported: bool,
    response_received: bool,
    /// The running load's next write offset.
    loading_at: Option<u64>,
    /// A range the reader asked the loader for, not yet started.
    requested: Option<u64>,
    /// A load the loader started, whose response has not arrived yet.
    starting: Option<u64>,
    /// The load failed permanently. Already buffered bytes remain readable.
    failed: bool,
    /// Bytes arrived since the last DidLoadingProgress.
    progress: bool,
    /// The demuxer gave up (BlockingUrlProtocol::Abort).
    aborted: bool,
    /// The redirected URL of the response.
    final_url: Option<String>,
}

impl State {
    fn RegionContaining(&self, position: u64) -> Option<(u64, &Vec<u8>)> {
        self.regions
            .range(..=position)
            .next_back()
            .filter(|(start, bytes)| position < **start + bytes.len() as u64)
            .map(|(start, bytes)| (*start, bytes))
    }

    fn Append(&mut self, at: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        // The region this write continues (or overwrites).
        let owner = self
            .regions
            .range(..=at)
            .next_back()
            .filter(|(start, bytes)| at <= **start + bytes.len() as u64)
            .map(|(start, _)| *start);
        let start = match owner {
            Some(start) => {
                let bytes = self.regions.get_mut(&start).expect("owning region");
                let offset = (at - start) as usize;
                if bytes.len() < offset + data.len() {
                    bytes.resize(offset + data.len(), 0);
                }
                bytes[offset..offset + data.len()].copy_from_slice(data);
                start
            }
            None => {
                self.regions.insert(at, data.to_vec());
                at
            }
        };
        // Merge every following region the write now reaches.
        loop {
            let end = start + self.regions[&start].len() as u64;
            let Some(next) = self.regions.range(start + 1..).next().map(|(next, _)| *next) else {
                break;
            };
            if next > end {
                break;
            }
            let following = self.regions.remove(&next).expect("following region");
            let following_end = next + following.len() as u64;
            if following_end > end {
                let skip = (end - next) as usize;
                self.regions
                    .get_mut(&start)
                    .expect("merged region")
                    .extend_from_slice(&following[skip..]);
            }
        }
    }

    /// Whether the running (or requested) load will deliver `position`
    /// soon enough to wait for it.
    fn LoadCovers(&self, position: u64) -> bool {
        let covers = |at: u64| {
            at <= position && (!self.range_supported || position - at <= READAHEAD_BYTES)
        };
        self.loading_at.is_some_and(covers) || self.requested.is_some_and(covers) || self.starting.is_some_and(covers)
    }

    fn BufferedFromZero(&self) -> u64 {
        self.regions.get(&0).map_or(0, |bytes| bytes.len() as u64)
    }
}

/// The cache and loader state of one media resource.
pub struct MultiBufferDataSource {
    url: String,
    state: Mutex<State>,
    arrived: Condvar,
    notifications: Arc<MediaNotificationQueue>,
}

impl MultiBufferDataSource {
    /// MultiBufferDataSource::Initialize: the first load starts at byte 0.
    pub fn new(url: String, notifications: Arc<MediaNotificationQueue>) -> Arc<Self> {
        let source = Arc::new(Self {
            url,
            state: Mutex::new(State {
                requested: Some(0),
                ..State::default()
            }),
            arrived: Condvar::new(),
            notifications,
        });
        source.notifications.Signal();
        source
    }

    pub fn Url(&self) -> &str {
        &self.url
    }

    /// The range the loader should start next (a new provider at the
    /// block the reader waits for), taken once.
    pub fn TakeLoadRequest(&self) -> Option<u64> {
        let mut state = self.state.lock().ok()?;
        let requested = state.requested.take()?;
        state.starting = Some(requested);
        Some(requested)
    }

    /// ResourceMultiBufferDataProvider::DidReceiveResponse: the load from
    /// `offset` answered; `total` is the resource's length when known.
    pub fn DidReceiveResponse(&self, offset: u64, total: Option<u64>, range_supported: bool, final_url: Option<String>) {
        if let Ok(mut state) = self.state.lock() {
            state.response_received = true;
            state.starting = None;
            state.range_supported |= range_supported;
            if total.is_some() {
                state.total = total;
            }
            if final_url.is_some() {
                state.final_url = final_url;
            }
            state.loading_at = Some(offset);
        }
        self.arrived.notify_all();
    }

    /// ResourceMultiBufferDataProvider::DidReceiveData.
    pub fn DidReceiveData(&self, data: &[u8]) {
        if let Ok(mut state) = self.state.lock() {
            let Some(at) = state.loading_at else {
                return;
            };
            state.Append(at, data);
            state.loading_at = Some(at + data.len() as u64);
            state.progress = true;
        }
        self.arrived.notify_all();
    }

    /// ResourceMultiBufferDataProvider::DidFinishLoading: a load that ran
    /// to the end of the resource fixes its length.
    pub fn DidFinishLoading(&self) {
        if let Ok(mut state) = self.state.lock() {
            if let Some(end) = state.loading_at.take() {
                if state.total.is_none() {
                    state.total = Some(end);
                }
            }
        }
        self.arrived.notify_all();
    }

    /// ResourceMultiBufferDataProvider::DidFail: a load that failed before
    /// any byte arrived fails the source (the demuxer then fails to open).
    pub fn DidFail(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.loading_at = None;
            state.starting = None;
            if state.regions.is_empty() {
                state.failed = true;
            }
        }
        self.arrived.notify_all();
    }

    /// UrlData::Fail for a rejected response, including a malformed range
    /// after a successful first load (resource_multi_buffer_data_provider.cc:
    /// 380-383). Cached bytes cannot satisfy a read outside the rejected span.
    pub fn Fail(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.requested = None;
            state.starting = None;
            state.loading_at = None;
            state.failed = true;
        }
        self.arrived.notify_all();
    }

    /// Whether a load is running or waiting to start (BufferedDataSourceHost's
    /// downloading notification, WebMediaPlayerImpl::NotifyDownloading).
    pub fn IsDownloading(&self) -> bool {
        self.state
            .lock()
            .map(|state| state.loading_at.is_some() || state.requested.is_some() || state.starting.is_some())
            .unwrap_or(false)
    }

    /// BufferedDataSourceHost::DidLoadingProgress: bytes arrived since the
    /// last call.
    pub fn DidLoadingProgress(&self) -> bool {
        self.state
            .lock()
            .map(|mut state| std::mem::replace(&mut state.progress, false))
            .unwrap_or(false)
    }

    /// DataSource::IsStreaming: no range requests, so a seek can only wait
    /// for the download to reach it.
    pub fn IsStreaming(&self) -> bool {
        self.state
            .lock()
            .map(|state| !state.range_supported && state.total.is_none_or(|total| state.BufferedFromZero() < total))
            .unwrap_or(true)
    }

    /// Whether every byte of the resource is cached
    /// (DemuxerManager::DataSourceFullyBuffered).
    pub fn FullyBuffered(&self) -> bool {
        self.state
            .lock()
            .map(|state| state.total.is_some_and(|total| state.BufferedFromZero() >= total))
            .unwrap_or(false)
    }

    /// The resource's length, when known.
    pub fn TotalBytes(&self) -> Option<u64> {
        self.state.lock().ok()?.total
    }

    /// The cached byte ranges (BufferedDataSourceHostImpl's buffered
    /// byte ranges).
    pub fn BufferedByteRanges(&self) -> Vec<(u64, u64)> {
        self.state
            .lock()
            .map(|state| {
                state
                    .regions
                    .iter()
                    .map(|(start, bytes)| (*start, *start + bytes.len() as u64))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The response's URL after redirects.
    pub fn FinalUrl(&self) -> Option<String> {
        self.state.lock().ok()?.final_url.clone()
    }

    /// BlockingUrlProtocol::Abort / MultiBufferDataSource::Abort: blocked
    /// reads fail.
    pub fn Abort(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.aborted = true;
        }
        self.arrived.notify_all();
    }

    /// Borrow an already resident region for container metadata, without
    /// starting a range request or changing the demuxer's read position.
    pub(crate) fn WithCachedBytes<T>(&self, position: u64, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        let state = self.state.lock().ok()?;
        let (start, bytes) = state.RegionContaining(position)?;
        read(&bytes[(position - start) as usize..])
    }

    /// BlockingUrlProtocol::Read at `position`: copies what is cached
    /// there, waiting (and asking for a range when needed) until bytes
    /// arrive. `Ok(0)` is the end of the resource.
    fn ReadAt(&self, position: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let mut state = self.state.lock().map_err(|_| io::Error::other("data source poisoned"))?;
        loop {
            if state.aborted {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "media data source aborted"));
            }
            if state.total.is_some_and(|total| position >= total) {
                return Ok(0);
            }
            if let Some((start, bytes)) = state.RegionContaining(position) {
                let offset = (position - start) as usize;
                let count = buffer.len().min(bytes.len() - offset);
                buffer[..count].copy_from_slice(&bytes[offset..offset + count]);
                return Ok(count);
            }
            if state.failed {
                return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "media resource load failed"));
            }
            if !state.LoadCovers(position) {
                if state.range_supported || !state.response_received {
                    // A new provider at the block the reader needs.
                    if state.requested != Some(position) {
                        state.requested = Some(position);
                        self.notifications.Signal();
                    }
                } else if state.loading_at.is_none() {
                    // Streaming source whose download ended short of the
                    // position: the bytes will never arrive.
                    return Ok(0);
                }
            }
            state = match self.arrived.wait_timeout(state, READ_POLL) {
                Ok((state, _)) => state,
                Err(_) => return Err(io::Error::other("data source poisoned")),
            };
        }
    }
}

/// The demuxer's view of a data source: a Read + Seek stream over the
/// cache (FFmpegGlue's AVIOContext over BlockingUrlProtocol).
pub struct DataSourceReader {
    source: Arc<MultiBufferDataSource>,
    position: u64,
}

impl DataSourceReader {
    pub fn new(source: Arc<MultiBufferDataSource>) -> Self {
        Self { source, position: 0 }
    }
}

impl io::Read for DataSourceReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.ReadAt(self.position, buffer)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl io::Seek for DataSourceReader {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        let target = match to {
            io::SeekFrom::Start(offset) => offset as i128,
            io::SeekFrom::Current(delta) => self.position as i128 + delta as i128,
            io::SeekFrom::End(delta) => {
                let Some(total) = self.source.TotalBytes() else {
                    return Err(io::Error::new(io::ErrorKind::Unsupported, "media resource length unknown"));
                };
                total as i128 + delta as i128
            }
        };
        if target < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before the start of the resource"));
        }
        self.position = target as u64;
        Ok(self.position)
    }
}

impl symphonia::core::io::MediaSource for DataSourceReader {
    // BlockingUrlProtocol::IsStreaming's inverse: a range-capable source
    // seeks anywhere; a streaming one still seeks within (and waits for)
    // the download, which Symphonia's readers need for their probes.
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.source.TotalBytes()
    }
}
