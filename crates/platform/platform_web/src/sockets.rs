//! Message channel for the Web host. Like loader_network's native backend
//! (services/network/websocket.cc), post one wake per queued network event.
//! The UI worker receives messages for all renderer threads in this instance.
use platform::{
    websocket::{
        WebSocketConnection, WebSocketEvent as Event, WebSocketRequest,
        WebSocketSend as SendMessage, WebSocketTransport,
    },
    URLWakeCallback,
};
use std::{
    collections::{HashMap, VecDeque},
    io,
    sync::{Arc, Mutex, Weak},
};

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn socket_start(
        id: u32,
        url: *const u8,
        n: usize,
        origin: *const u8,
        len: usize,
        protocols: *const u8,
        size: usize,
    );
    fn socket_send(id: u32, kind: u32, code: u16, data: *const u8, size: usize);
    fn socket_release(id: u32);
}

#[derive(Default)]
struct Registry {
    next: u32,
    channels: HashMap<u32, Weak<Mutex<Queue>>>,
}
#[derive(Default)]
struct Queue {
    events: VecDeque<Event>,
    bytes: usize,
    wake: Option<URLWakeCallback>,
    finished: bool,
    closing: bool,
}
#[derive(Clone, Default)]
pub struct WebSockets(Arc<Mutex<Registry>>);
impl std::fmt::Debug for WebSockets {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("WebSockets")
    }
}
struct Channel {
    id: u32,
    registry: WebSockets,
    queue: Arc<Mutex<Queue>>,
}
impl WebSocketTransport for WebSockets {
    fn connect(&self, request: WebSocketRequest) -> io::Result<Box<dyn WebSocketConnection>> {
        let queue = Arc::new(Mutex::new(Queue::default()));
        let id = {
            let mut table = self.0.lock().unwrap();
            let id = table.next.checked_add(1).ok_or(io::ErrorKind::Other)?;
            table.next = id;
            table.channels.insert(id, Arc::downgrade(&queue));
            id
        };
        // Subprotocols are HTTP tokens, so LF cannot occur within one.
        let protocols = request.protocols.join("\n");
        let url = request.url;
        let origin = request.origin;
        unsafe {
            socket_start(
                id,
                url.as_ptr(),
                url.len(),
                origin.as_ptr(),
                origin.len(),
                protocols.as_ptr(),
                protocols.len(),
            );
        }
        Ok(Box::new(Channel {
            id,
            registry: self.clone(),
            queue,
        }))
    }
}

fn payload(event: &Event) -> usize {
    match event {
        Event::TextMessage(s) => s.len(),
        Event::BinaryMessage(b) => b.len(),
        _ => 0,
    }
}
impl WebSockets {
    pub fn receive(&self, id: u32, kind: u32, code: u32, data: &[u8]) {
        let Some(queue) = self
            .0
            .lock()
            .unwrap()
            .channels
            .get(&id)
            .and_then(Weak::upgrade)
        else {
            return;
        };
        let mut q = queue.lock().unwrap();
        if q.finished {
            return;
        }
        let text = || String::from_utf8_lossy(data).into_owned();
        let overflow = q.events.len() >= 4096 || data.len() > 16 * 1024 * 1024 - q.bytes;
        let event = match if overflow { 0 } else { kind } {
            1 => {
                let head = text();
                let (protocol, extensions) = head.split_once('\n').unwrap_or((&head, ""));
                Event::Connected {
                    protocol: protocol.into(),
                    extensions: extensions.into(),
                }
            }
            2 => Event::TextMessage(text()),
            3 => Event::BinaryMessage(data.to_vec()),
            4 => Event::BufferedAmountConsumed(u64::from(code)),
            5 | 6 => Event::Closed {
                was_clean: kind == 5,
                code: code as u16,
                reason: text(),
            },
            _ => Event::Failed("WebSocket connection failed".into()),
        };
        q.finished = matches!(event, Event::Closed { .. } | Event::Failed(_));
        // On a peer-initiated close the browser reports the completed
        // handshake in one callback. As in WebSocketChannelImpl, enter
        // CLOSING before DidClose computes CloseEvent.wasClean.
        if !q.closing
            && matches!(
                event,
                Event::Closed {
                    was_clean: true,
                    ..
                }
            )
        {
            q.events.push_back(Event::ClosingHandshake);
        }
        q.bytes += payload(&event);
        q.events.push_back(event);
        let wake = q.wake.clone();
        drop(q);
        if let Some(wake) = wake {
            wake();
        }
    }
}
impl WebSocketConnection for Channel {
    fn Send(&self, message: SendMessage) {
        // The worker snapshots each slice before returning.
        let send = |kind, code, bytes: &[u8]| unsafe {
            socket_send(self.id, kind, code, bytes.as_ptr(), bytes.len())
        };
        match message {
            SendMessage::Text(s) => send(2, 0, s.as_bytes()),
            SendMessage::Binary(b) => send(3, 0, &b),
            SendMessage::Close { code, reason } => {
                self.queue.lock().unwrap().closing = true;
                send(5, code, reason.as_bytes())
            }
        }
    }
    fn Poll(&self) -> Option<Event> {
        let mut q = self.queue.lock().unwrap();
        let event = q.events.pop_front()?;
        q.bytes -= payload(&event);
        Some(event)
    }
    fn HasEvent(&self) -> bool {
        !self.queue.lock().unwrap().events.is_empty()
    }
    fn SetWakeCallback(&self, callback: URLWakeCallback) {
        let mut q = self.queue.lock().unwrap();
        q.wake = Some(callback.clone());
        let ready = !q.events.is_empty();
        drop(q);
        if ready {
            callback();
        }
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        self.registry.0.lock().unwrap().channels.remove(&self.id);
        unsafe { socket_release(self.id) };
    }
}
