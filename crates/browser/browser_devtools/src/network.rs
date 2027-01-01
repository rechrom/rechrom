//! Bind the optional Network domain to the kernel's resource callbacks.
use browser::browser_context::ResourceObserver;
use browser::browser_context::{ResourceHead, ResourceRequest};
use crate::inspection::{Domain, Inspector};
#[cfg(not(target_arch = "wasm32"))]
use crate::inspection::NetworkAgent;
#[cfg(target_arch = "wasm32")]
use browser_inspection::wire::{Probe, Resource};
use std::{sync::Arc, time::Instant};

impl crate::DocumentTools {
    pub fn resource_observer(&self) -> std::rc::Rc<dyn ResourceObserver> {
        std::rc::Rc::new(Observer(self.inspector.clone()))
    }
}

struct Observer(Arc<Inspector>);
impl Observer {
    fn agent<'a>(&'a self, id: &'a str, kind: &'a str) -> NetworkAgent<'a> {
        NetworkAgent {
            inspector: &self.0,
            id,
            kind,
        }
    }
}
impl ResourceObserver for Observer {
    fn enabled(&self) -> bool {
        self.0.enabled(Domain::Network)
    }
    fn sent(&self, id: &str, kind: &str, frame: u64, r: ResourceRequest<'_>) {
        self.agent(id, kind).sent(
            frame, r.url, r.method, r.referrer, r.headers, r.body, r.encoded,
        );
    }
    fn response(&self, id: &str, kind: &str, h: &ResourceHead<'_>) {
        let agent = self.agent(id, kind);
        for redirect in h.redirects {
            agent.redirect(
                &redirect.url_before_redirect,
                redirect.status_code,
                &redirect.new_url,
                &redirect.new_method,
                &redirect.new_referrer,
                redirect.headers_end,
            );
        }
        agent.response(
            h.url,
            h.status,
            h.mime,
            h.headers,
            h.send_start,
            h.headers_end,
            h.protocol,
        );
    }
    fn received(&self, id: &str, kind: &str, chunk: &[u8], at: Option<Instant>) {
        self.agent(id, kind).received(chunk, at);
    }
    fn finished(&self, id: &str, kind: &str, encoded: Option<u64>, at: Option<Instant>) {
        self.agent(id, kind).finished(encoded, at);
    }
    fn failed(&self, id: &str, kind: &str, error: &str, cancelled: bool) {
        self.agent(id, kind).failed(error, cancelled);
    }
}

/// Web queues a bounded snapshot for the provider. Native agents consume
/// the same resource callbacks synchronously with borrowed headers and bytes.
#[cfg(target_arch = "wasm32")]
struct NetworkAgent<'a> {
    inspector: &'a Inspector,
    id: &'a str,
    kind: &'a str,
}

#[cfg(target_arch = "wasm32")]
fn age(t: Option<Instant>) -> Option<std::time::Duration> {
    t.map(|at| at.elapsed())
}

#[cfg(target_arch = "wasm32")]
impl NetworkAgent<'_> {
    fn emit(&self, event: Resource) {
        self.inspector.push(Probe::Resource(self.id.into(), self.kind.into(), event));
    }

    fn sent(&self, frame: u64, url: &str, method: &str, referrer: &str,
            headers: &[(String, String)], body: &[u8], encoded: bool) {
        // One extra byte distinguishes a full 64 KiB body from a truncated one.
        self.emit(Resource::Sent(frame, url.into(), method.into(), referrer.into(),
            headers.to_vec(), body[..body.len().min(65537)].to_vec(), encoded));
    }

    fn redirect(&self, from: &str, status: i64, to: &str, method: &str,
                referrer: &str, at: Option<Instant>) {
        self.emit(Resource::Redirect(from.into(), status, to.into(), method.into(),
            referrer.into(), age(at)));
    }

    fn response(&self, url: &str, status: i64, mime: &str, headers: &[(String, String)],
                start: Option<Instant>, end: Option<Instant>, protocol: &str) {
        self.emit(Resource::Response(url.into(), status, mime.into(), headers.to_vec(),
            age(start), age(end), protocol.into()));
    }

    fn received(&self, bytes: &[u8], at: Option<Instant>) {
        let data = if bytes.len() > 1024 * 1024 { vec![] } else { bytes.to_vec() };
        self.emit(Resource::Received(data, bytes.len(), age(at)));
    }

    fn finished(&self, encoded: Option<u64>, at: Option<Instant>) {
        self.emit(Resource::Finished(encoded, age(at)));
    }

    fn failed(&self, error: &str, cancelled: bool) {
        self.emit(Resource::Failed(error.into(), cancelled));
    }
}
