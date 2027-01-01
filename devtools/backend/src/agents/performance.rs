//! Performance and PerformanceTimeline on the document sequence. The provider
//! lends native entry fields in milliseconds. Only the agent uses CDP time.
use crate::{Domain, Inspector, Metric};
pub use browser_inspection::page::ShiftSource;
use serde_json::{json, Value};
use std::{
    cell::Cell,
    sync::{Arc, Weak},
};

// Kept: document performance and trace access, impl in browser_app.
pub trait Access {
    /// Time origin and elapsed seconds, document nodes and frames.
    fn metrics(&self) -> (f64, f64, usize, usize);
    fn observe_metrics(&self, observer: Option<Timeline>) -> bool;
    fn trace_frame_tree(&self, recording_id: u64) -> Result<(), String>;
}

pub(super) fn metrics(page: &impl Access, timestamp: f64) -> Value {
    let (origin, elapsed, nodes, frames) = page.metrics();
    json!({"metrics":[
        {"name":"Timestamp","value":timestamp},
        {"name":"NavigationStart","value":timestamp-elapsed},
        {"name":"TimeOrigin","value":origin},
        {"name":"Nodes","value":nodes},
        {"name":"Frames","value":frames}
    ]})
}

#[derive(Default)]
pub(super) struct PerformanceAgent {
    observing: Cell<bool>,
}

impl PerformanceAgent {
    pub(super) fn update(&self, page: &impl Access, inspector: &Arc<Inspector>) {
        let active = inspector.observing_metrics();
        if self.observing.get() == active {
            return;
        }
        if active {
            let observer = Timeline {
                target: Arc::downgrade(inspector),
                origin: page.metrics().0,
            };
            if !page.observe_metrics(Some(observer)) {
                return;
            }
            self.observing.set(true);
        } else {
            page.observe_metrics(None);
            self.clear(inspector);
        }
    }

    pub(super) fn clear(&self, inspector: &Inspector) {
        self.observing.set(false);
        inspector.clear_metrics();
    }
}

/// The callback cannot keep a detached target alive.
pub struct Timeline {
    target: Weak<Inspector>,
    origin: f64,
}

pub struct Entry<'a> {
    target: Arc<Inspector>,
    origin: f64,
    kind: &'a str,
    name: &'a str,
    start: f64,
}

impl Timeline {
    /// Native producers lend the strings and shift sources for this call.
    /// Web sessions replay owned observations through the same entry.
    pub fn record<S: AsRef<str>, I: IntoIterator<Item = ShiftSource>>(
        &self, kind: &str, name: &str, start: f64, metric: Metric<S, I>,
    ) {
        let Some(entry) = self.entry(kind, name, start) else { return };
        match metric {
            Metric::Paint(r, l, z, url, id, n) => entry.largest_paint(r, l, z, url.as_ref(), id.as_ref(), n),
            Metric::Shift(v, r, t, sources) => entry.layout_shift(v, r, t, sources.into_iter()),
            Metric::Event(id, d, p, e) => entry.event_timing(id, d, p, e),
        }
    }


    pub fn entry<'a>(&self, kind: &'a str, name: &'a str, start: f64) -> Option<Entry<'a>> {
        Some(Entry {
            target: self.target.upgrade()?,
            origin: self.origin,
            kind,
            name,
            start,
        })
    }
}

impl Entry<'_> {
    fn time(&self, ms: f64) -> f64 {
        if ms == 0. {
            0.
        } else {
            self.origin + ms / 1000.
        }
    }
    fn event(&self) -> Value {
        json!({"type":self.kind,"name":self.name,"time":self.time(self.start)})
    }
    pub fn largest_paint(
        self,
        render: f64,
        load: f64,
        size: u64,
        url: &str,
        id: &str,
        node: Option<u64>,
    ) {
        let mut event = self.event();
        let mut details =
            json!({"renderTime":self.time(render),"loadTime":self.time(load),"size":size});
        if !url.is_empty() {
            details["url"] = url.into();
        }
        if !id.is_empty() {
            details["elementId"] = id.into();
        }
        if let Some(node) = node {
            details["nodeId"] = node.into();
        }
        event["lcpDetails"] = details;
        self.target.timeline_event(Domain::LargestPaint, event);
    }

    pub fn layout_shift(
        self,
        value: f64,
        recent: bool,
        last_input: f64,
        sources: impl Iterator<Item = ShiftSource>,
    ) {
        let mut event = self.event();
        let mut details =
            json!({"value":value,"hadRecentInput":recent,"lastInputTime":self.time(last_input)});
        details["sources"] = Value::Array(sources.map(|s| {
            let rect = |[x, y, width, height]: [f64; 4]| {
                json!({"x":x,"y":y,"width":width,"height":height})
            };
            let mut source = json!({"previousRect":rect(s.previous),"currentRect":rect(s.current)});
            if let Some(node) = s.node {
                source["nodeId"] = node.into();
            }
            source
        }).collect());
        event["layoutShiftDetails"] = details;
        self.target.timeline_event(Domain::LayoutShift, event);
    }

    pub fn event_timing(self, id: u64, duration: f64, start: f64, end: f64) {
        if id == 0 || !self.target.enabled(Domain::EventTiming) {
            return;
        }
        let mut event = self.event();
        event["duration"] = json!(duration / 1000.);
        event["eventTimingDetails"] = json!({
            "interactionId":id,"processingStart":self.time(start),"processingEnd":self.time(end)
        });
        self.target.timeline_event(Domain::EventTiming, event);
    }
}
