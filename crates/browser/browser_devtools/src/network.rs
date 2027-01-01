//! Bind the optional Network domain to the kernel's resource callbacks.
use browser::browser_context::ResourceObserver;
use browser::browser_context::{ResourceHead, ResourceRequest};
use crate::inspection::{Domain, Inspector, NetworkAgent};
use std::sync::Arc;
pub(crate) struct Observer(pub Arc<Inspector>);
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
    fn received(&self, id: &str, kind: &str, chunk: &[u8], at: Option<std::time::Instant>) {
        self.agent(id, kind).received(chunk, at);
    }
    fn finished(&self, id: &str, kind: &str, encoded: Option<u64>, at: Option<std::time::Instant>) {
        self.agent(id, kind).finished(encoded, at);
    }
    fn failed(&self, id: &str, kind: &str, error: &str, cancelled: bool) {
        self.agent(id, kind).failed(error, cancelled);
    }
}
