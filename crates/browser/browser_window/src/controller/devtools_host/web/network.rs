use super::{Domain, Inspector};
use browser::browser_context::{ResourceHead, ResourceObserver, ResourceRequest};
use browser_inspection::wire::{Probe, Resource};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) struct Observer(pub Arc<Inspector>);
fn age(t: Option<Instant>) -> Option<Duration> {
    t.map(|at| at.elapsed())
}
impl Observer {
    fn send(&self, id: &str, kind: &str, r: Resource) {
        self.0.push(Probe::Resource(id.into(), kind.into(), r))
    }
}
impl ResourceObserver for Observer {
    fn enabled(&self) -> bool {
        self.0.enabled(Domain::Network)
    }
    fn sent(&self, id: &str, k: &str, f: u64, r: ResourceRequest<'_>) {
        self.send(
            id,
            k,
            Resource::Sent(
                f,
                r.url.into(),
                r.method.into(),
                r.referrer.into(),
                r.headers.to_vec(),
                r.body[..r.body.len().min(65537)].to_vec(),
                r.encoded,
            ),
        );
    }
    fn response(&self, id: &str, k: &str, r: &ResourceHead<'_>) {
        for d in r.redirects {
            self.send(
                id,
                k,
                Resource::Redirect(
                    d.url_before_redirect.clone(),
                    d.status_code,
                    d.new_url.clone(),
                    d.new_method.clone(),
                    d.new_referrer.clone(),
                    age(d.headers_end),
                ),
            );
        }
        self.send(
            id,
            k,
            Resource::Response(
                r.url.into(),
                r.status,
                r.mime.into(),
                r.headers.to_vec(),
                age(r.send_start),
                age(r.headers_end),
                r.protocol.into(),
            ),
        );
    }
    fn received(&self, id: &str, k: &str, bytes: &[u8], at: Option<Instant>) {
        let data = if bytes.len() > 1024 * 1024 {
            vec![]
        } else {
            bytes.to_vec()
        };
        self.send(id, k, Resource::Received(data, bytes.len(), age(at)));
    }
    fn finished(&self, id: &str, k: &str, n: Option<u64>, at: Option<Instant>) {
        self.send(id, k, Resource::Finished(n, age(at)))
    }
    fn failed(&self, id: &str, k: &str, e: &str, c: bool) {
        self.send(id, k, Resource::Failed(e.into(), c))
    }
}
