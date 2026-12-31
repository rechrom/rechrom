//! Rechrom's tracing service adapter. Session state and wire commands live
//! in devtools_backend. Optional analysis is only linked by hosts that ask for it.
use crate::inspection::TraceOptions;
#[cfg(not(target_arch = "wasm32"))]
use crate::inspection::{CDPBackend, TraceBackend, TraceOutput};
use browser_tracing as trace;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[cfg(all(feature = "cdp-diagnostics", not(target_arch = "wasm32")))]
use crate::inspection::{Reply, Report};

#[cfg(all(feature = "cdp-diagnostics", not(target_arch = "wasm32")))]
fn report(kind: Report, id: u64, reply: Reply<'_>) -> Result<String, String> {
    kind.render(
        reply,
        || trace::snapshot(Some(id)),
        trace::analyze_snapshot,
        trace::analyze_smoothness,
        trace::chrome_trace,
    )
}

pub(super) fn start(target: u64, options: TraceOptions) -> Result<u64, String> {
    let mut opts = trace::StartOptions {
        included_categories: options.included_categories,
        excluded_categories: options.excluded_categories,
        ..Default::default()
    };
    if let Some(kb) = options.buffer_kb {
        opts.max_events = trace::event_capacity(kb);
    }
    // Toolbar layout is independent of the inspected document. General
    // diagnostic captures retain process-wide scope.
    if opts.included_categories.iter().any(|c| {
        matches!(
            c.as_str(),
            trace::timeline::TIMELINE
                | trace::timeline::DETAIL
                | trace::timeline::FRAMES
                | trace::js_profile::CATEGORY
                | trace::js_profile::HIRES
        )
    }) {
        opts.target_id = target;
    }
    trace::start(opts)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install(backend: &mut CDPBackend, content_target: u64) {
    backend.tracing = Some(Arc::new(Tracing(content_target)));
    #[cfg(feature = "cdp-diagnostics")]
    {
        backend.report = Some(report);
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Tracing(u64);
#[cfg(not(target_arch = "wasm32"))]
impl TraceBackend for Tracing {
    fn start(&self, options: TraceOptions) -> Result<u64, String> {
        start(self.0, options)
    }
    fn stop(&self, id: u64) -> Result<(), String> {
        trace::stop_recording(id).map(|_| ())
    }
    fn buffer_usage(&self, id: u64) -> Option<(usize, usize)> {
        trace::buffer_usage(id)
    }
    fn status(&self) -> Value {
        trace::status()
    }
    fn collect(&self, id: u64, out: &mut TraceOutput<'_>) -> Result<bool, String> {
        let snapshot = trace::snapshot(Some(id))?;
        out.write(trace::chrome_events(&snapshot));
        Ok(snapshot.dropped_events != 0)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::{CdpChannel, CdpEvent, CdpTarget, Inspector, TargetInfo};
    use serde_json::json;
    use std::{sync::mpsc, time::Duration};

    #[cfg(all(feature = "cdp-diagnostics", not(target_arch = "wasm32")))]
    #[test]
    fn snapshot_serializes_without_an_intermediate_json_tree() {
        let snapshot = trace::Snapshot {
            version: 1,
            recording_id: 7,
            active: false,
            duration_ns: 100,
            dropped_events: 0,
            spans: vec![],
            instants: vec![],
        };
        let summary = json!({"duration_ms": 0.0001, "nested": {"count": 0}});
        let mut expected = serde_json::to_value(&snapshot).unwrap();
        expected["summary"] = summary.clone();
        let reply = Reply {
            id: 5,
            session_id: Some("child"),
        };
        let wire: Value =
            serde_json::from_str(&reply.performance_snapshot(snapshot, summary)).unwrap();
        assert_eq!(wire, json!({"id":5,"sessionId":"child","result": expected}));
    }

    // The HTTP panel used to select the most recent process-wide recording,
    // even if an embedded tool owned it. Exercise both over local channels.
    #[test]
    fn recording_status_and_lifetime_belong_to_the_attachment() {
        let inspector = Arc::new(Inspector::default());
        let page = Arc::new(TargetInfo {
            id: 1,
            title: "Test".into(),
            url: "about:blank".into(),
        });
        let receive =
            |rx: &mpsc::Receiver<CdpEvent>| rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let attach = || {
            let (tx, rx) = mpsc::channel();
            let page = page.clone();
            let mut backend = CDPBackend::default();
            install(&mut backend, 1);
            let cdp = backend
                .attach(
                    CdpTarget::Id(1),
                    Arc::downgrade(&inspector),
                    move || Some(page.clone()),
                    move |event| {
                        let _ = tx.send(event);
                    },
                )
                .unwrap();
            assert!(matches!(receive(&rx), CdpEvent::Attached(CdpTarget::Id(1))));
            (cdp, rx)
        };
        let call = |client: &(CdpChannel, mpsc::Receiver<CdpEvent>), method: &str| {
            client
                .0
                .send(json!({"id":1,"method":method}).to_string())
                .unwrap();
            let CdpEvent::Message(text) = receive(&client.1) else {
                panic!("expected response")
            };
            let result: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(result["id"], 1);
            result
        };
        let owner = attach();
        let observer = attach();
        assert_eq!(call(&owner, "Tracing.start")["result"], json!({}));
        for (client, owned) in [(&owner, true), (&observer, false)] {
            let status = &call(client, "Performance.status")["result"];
            let latest = status["recordings"].as_array().unwrap().last().unwrap();
            assert_eq!(latest["id"], status["active_recording"]);
            assert_eq!(latest["owned"], owned);
        }
        assert!(call(&observer, "Tracing.end")["error"].is_object());
        assert!(call(&observer, "Performance.snapshot")["error"].is_object());
        drop(observer.0);
        assert!(matches!(receive(&observer.1), CdpEvent::Closed));
        assert!(trace::enabled());
        drop(owner.0);
        assert!(matches!(receive(&owner.1), CdpEvent::Closed));
        assert!(!trace::enabled());
    }
}
