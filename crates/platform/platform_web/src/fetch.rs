//! Bridge one prepared exchange to the outer browser. Each active response
//! has a single reply slot and at most one outstanding body read.
use memory_allocator::MemoryAllocator;
use network_transport::{HTTPTransfer, HTTPTransport, WireRequest, WireResponse};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, Weak},
    task::{Context, Poll, Waker},
};

// network::URLLoader creates a bounded response pipe (url_loader.cc:
// 1218-1224, loading_params.cc:14-20,31-45). wasm32 uses the 32-bit limit.
// The outer browser has already performed wire reads and content decoding.
// A BYOB read may return any available prefix, without waiting to fill it.
const RESPONSE_PIPE_CAPACITY: usize = 512 * 1024;

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn fetch_start(
        id: u32,
        method: *const u8,
        method_len: usize,
        url: *const u8,
        url_len: usize,
        headers: *const u8,
        header_len: usize,
        body: *const u8,
        body_len: usize,
    );
    fn fetch_read(id: u32, max: usize);
    fn fetch_copy(ptr: *mut u8, len: usize) -> bool;
    fn fetch_cancel(id: u32);
}

#[derive(Default)]
struct Slot {
    reply: Option<io::Result<Reply>>,
    waker: Option<Waker>,
    reading: bool,
}
enum Reply {
    Headers(WireResponse),
    Data { bytes: network_transport::WireBytes, complete: bool },
    End,
}
#[derive(Default)]
struct Pending {
    next: u32,
    requests: HashMap<u32, Weak<Mutex<Slot>>>,
}

#[derive(Clone, Default)]
pub struct Fetch(Arc<Mutex<Pending>>, MemoryAllocator);
impl std::fmt::Debug for Fetch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Fetch")
    }
}

fn decode(status: u32, len: usize, allocator: &MemoryAllocator) -> io::Result<Reply> {
    if matches!(status, 1 | 3) && !(1..=RESPONSE_PIPE_CAPACITY).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Copy directly into the wire owner's allocation. The worker holds the
    // transferred view only for this call, never a pointer into Wasm.
    let mut data = Vec::new_in(allocator.clone());
    data.try_reserve_exact(len).map_err(|_| io::ErrorKind::OutOfMemory)?;
    if len != 0 {
        // SAFETY: fetch_copy verifies the exact view length and writes all
        // len bytes synchronously before returning true.
        unsafe {
            if !fetch_copy(data.as_mut_ptr(), len) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            data.set_len(len);
        }
    }
    match status {
        0 => Err(io::Error::other(String::from_utf8_lossy(&data).into_owned())),
        1 | 3 => Ok(Reply::Data {
            bytes: network_transport::WireBytes::from_owner(data),
            complete: status == 3,
        }),
        2 => Ok(Reply::End),
        _ => {
            let mut response = WireResponse::default();
            *response.status_mut() = u16::try_from(status)
                .map_err(io::Error::other)?
                .try_into()
                .map_err(io::Error::other)?;
            // canvas.js puts an optional reason phrase before the fields.
            // It is not a header and must not enter the response header map.
            let mut lines = data.split(|&b| b == b'\n');
            if data.starts_with(b":") {
                let phrase = &lines.next().unwrap()[1..];
                response.extensions_mut().insert(network_transport::WireStatusText(
                    phrase.iter().copied().map(char::from).collect(),
                ));
            }
            for line in lines.filter(|l| !l.is_empty()) {
                let colon = line
                    .iter()
                    .position(|&b| b == b':')
                    .ok_or(io::ErrorKind::InvalidData)?;
                let name = network_transport::WireHeaderName::from_bytes(&line[..colon])
                    .map_err(io::Error::other)?;
                response.headers_mut().append(
                    name,
                    line[colon + 1..].try_into().map_err(io::Error::other)?,
                );
            }
            Ok(Reply::Headers(response))
        }
    }
}
impl Fetch {
    pub fn new(allocator: MemoryAllocator) -> Self {
        Self(Default::default(), allocator)
    }

    /// Accept the current worker message. A cancelled request does not
    /// allocate or copy its late payload.
    pub fn receive(&self, id: u32, kind: u32, len: usize) {
        let Some(slot) = self
            .0
            .lock()
            .unwrap()
            .requests
            .get(&id)
            .and_then(Weak::upgrade)
        else {
            return;
        };
        let mut s = slot.lock().unwrap();
        s.reply = Some(if s.reply.is_some() {
            Err(io::ErrorKind::InvalidData.into())
        } else {
            decode(kind, len, &self.1)
        });
        let waker = s.waker.take();
        drop(s);
        if let Some(waker) = waker {
            waker.wake()
        }
    }
}
impl HTTPTransport for Fetch {
    fn start(&self, request: WireRequest) -> io::Result<Box<dyn HTTPTransfer>> {
        let method = request.method().as_str();
        let body = request.body();
        let url = request.uri().to_string();
        let mut headers = Vec::new_in(self.1.clone());
        for (name, value) in request.headers() {
            headers.extend_from_slice(name.as_str().as_bytes());
            headers.push(b':');
            headers.extend_from_slice(value.as_bytes());
            headers.push(b'\n');
        }
        let slot = Arc::new(Mutex::new(Slot::default()));
        let id = {
            let mut pending = self.0.lock().unwrap();
            pending.next = pending
                .next
                .checked_add(1)
                .ok_or(io::ErrorKind::OutOfMemory)?;
            let id = pending.next;
            pending.requests.insert(id, Arc::downgrade(&slot));
            id
        };
        // The Worker snapshots these slices synchronously before posting.
        unsafe {
            fetch_start(
                id,
                method.as_ptr(),
                method.len(),
                url.as_ptr(),
                url.len(),
                headers.as_ptr(),
                headers.len(),
                body.as_ptr(),
                body.len(),
            )
        }
        Ok(Box::new(Transfer {
            id,
            slot,
            fetch: self.clone(),
        }))
    }
}
struct Transfer {
    id: u32,
    slot: Arc<Mutex<Slot>>,
    fetch: Fetch,
}
impl Drop for Transfer {
    fn drop(&mut self) {
        self.fetch.0.lock().unwrap().requests.remove(&self.id);
        unsafe { fetch_cancel(self.id) }
    }
}
impl HTTPTransfer for Transfer {
    fn poll_headers(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<WireResponse>> {
        let mut s = self.slot.lock().unwrap();
        match s.reply.take() {
            None => {
                s.waker = Some(cx.waker().clone());
                Poll::Pending
            }
            Some(result) => match result? {
                Reply::Headers(head) => Poll::Ready(Ok(head)),
                _ => Poll::Ready(Err(io::ErrorKind::InvalidData.into())),
            },
        }
    }
    fn poll_read(
        &mut self,
        cx: &mut Context<'_>,
        max: usize,
    ) -> Poll<io::Result<Option<network_transport::WireBytes>>> {
        let mut s = self.slot.lock().unwrap();
        if let Some(result) = s.reply.take() {
            s.reading = false;
            return Poll::Ready(match result? {
                Reply::Data { bytes, complete } => {
                    // Blink DataPipeBytesConsumer::EndRead (data_pipe_bytes_consumer.cc:
                    // 101-128). Consume the final bytes before exposing completion
                    // through HTTPTransfer's separate EOF result.
                    if complete {
                        s.reply = Some(Ok(Reply::End));
                    }
                    Ok(Some(bytes))
                }
                Reply::End => Ok(None),
                _ => Err(io::ErrorKind::InvalidData.into()),
            });
        }
        s.waker = Some(cx.waker().clone());
        if !s.reading {
            s.reading = true;
            drop(s);
            unsafe { fetch_read(self.id, max.min(RESPONSE_PIPE_CAPACITY)) }
        }
        Poll::Pending
    }
}
