//! Per-target notifications. Sessions subscribe independently. Console,
//! log and the current document's timeline entries support replay.
use super::Inspector;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    Dom,
    Css,
    Network,
    Runtime,
    Log,
    Page,
    LargestPaint,
    LayoutShift,
    EventTiming,
}

impl Domain {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "DOM" => Self::Dom,
            "CSS" => Self::Css,
            "Network" => Self::Network,
            "Runtime" => Self::Runtime,
            "Log" => Self::Log,
            "Page" => Self::Page,
            _ => return None,
        })
    }
    fn replay(self) -> bool {
        matches!(
            self,
            Self::Runtime | Self::Log | Self::LargestPaint | Self::LayoutShift | Self::EventTiming
        )
    }
}

type Event = (&'static str, Arc<Value>);

#[derive(Default)]
struct Feed {
    next: u64,
    events: VecDeque<Event>,
}

#[derive(Default)]
pub(crate) struct Probes([Arc<Mutex<Feed>>; Domain::EventTiming as usize + 1]);

pub(crate) struct Subscription {
    pub session: Option<String>,
    pub domain: Domain,
    feed: Arc<Mutex<Feed>>,
    cursor: u64,
    replay_until: u64,
    _network: Option<Arc<Mutex<crate::NetworkStore>>>,
}

impl Subscription {
    pub fn drain(&mut self) -> Vec<Event> {
        let feed = self.feed.lock().unwrap();
        let count = (feed.next - self.cursor) as usize;
        let replay = self
            .replay_until
            .saturating_sub(self.cursor.max(feed.next - feed.events.len() as u64));
        self.cursor = feed.next;
        feed.events
            .iter()
            .skip(feed.events.len().saturating_sub(count))
            .enumerate()
            .filter(|(i, (method, _))| {
                (*i as u64) >= replay || !method.starts_with("Runtime.executionContext")
            })
            .map(|(_, v)| v)
            .cloned()
            .collect()
    }
}

impl Inspector {
    pub(crate) fn subscribe(&self, domain: Domain, session: Option<String>) -> Subscription {
        let feed = self.probes.0[domain as usize].clone();
        let cursor = if domain.replay() {
            0
        } else {
            feed.lock().unwrap().next
        };
        let replay_until = feed.lock().unwrap().next;
        Subscription {
            _network: (domain == Domain::Network).then(|| self.network_store()),
            replay_until,
            domain,
            session,
            feed,
            cursor,
        }
    }

    pub(crate) fn clear(&self, domain: Domain) {
        self.probes.0[domain as usize]
            .lock()
            .unwrap()
            .events
            .clear();
    }
    pub fn enabled(&self, domain: Domain) -> bool {
        Arc::strong_count(&self.probes.0[domain as usize]) > 1
    }

    pub fn notify(&self, domain: Domain, method: &'static str, params: Value) {
        if !domain.replay() && !self.enabled(domain) {
            return;
        }
        let mut feed = self.probes.0[domain as usize].lock().unwrap();
        if domain == Domain::Runtime && params["type"] == "clear" {
            feed.events.clear();
        }
        let capacity = if domain.replay() { 100 } else { 1024 };
        if feed.events.len() >= capacity {
            feed.events.pop_front();
        }
        feed.events.push_back((method, Arc::new(params)));
        feed.next += 1;
    }

    pub fn timeline_event(&self, domain: Domain, mut event: Value) {
        let Some(frame) = self.main_frame() else {
            return;
        };
        event["frameId"] = frame.into();
        self.notify(
            domain,
            "PerformanceTimeline.timelineEventAdded",
            json!({"event":event}),
        );
    }
    pub fn observing_metrics(&self) -> bool {
        self.enabled(Domain::LargestPaint) || self.enabled(Domain::LayoutShift)
            || self.enabled(Domain::EventTiming)
    }
    pub fn clear_metrics(&self) {
        self.clear(Domain::LargestPaint);
        self.clear(Domain::LayoutShift);
        self.clear(Domain::EventTiming);
    }
    pub fn report_console(
        &self,
        method: &str,
        args: Vec<Value>,
        source: Option<(&str, usize, usize)>,
    ) {
        let kind = match method {
            "warn" => "warning",
            "group" => "startGroup",
            "groupCollapsed" => "startGroupCollapsed",
            "groupEnd" => "endGroup",
            _ => method,
        };
        let mut data = json!({"type":kind,"executionContextId":self.main_context().unwrap_or(0),"timestamp":timestamp()});
        data["args"] = Value::Array(args);
        if let Some((url, line, column)) = source {
            data["stackTrace"] = json!({"callFrames":[{
                "functionName":"","scriptId":"0","url":url,"lineNumber":line,"columnNumber":column
            }]});
        }
        self.notify(Domain::Runtime, "Runtime.consoleAPICalled", data);
    }

    pub fn report_exception(
        &self,
        message: &str,
        url: &str,
        line: usize,
        column: usize,
        stack: &str,
    ) {
        let mut details = crate::runtime::exception_details(message, line, column, url, stack);
        details["executionContextId"] = self.main_context().into();
        self.notify(
            Domain::Runtime,
            "Runtime.exceptionThrown",
            json!({"timestamp":timestamp(),"exceptionDetails":details}),
        );
    }
    pub fn report_log(&self, source: &str, text: &str, url: &str) {
        let text: String = text.chars().take(4096).collect();
        let url: String = url.chars().take(2048).collect();
        self.notify(
            Domain::Log,
            "Log.entryAdded",
            json!({"entry":{
                "source":source,"level":"error","text":text,"url":url,"timestamp":timestamp()
            }}),
        );
    }
}
fn timestamp() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.
}
