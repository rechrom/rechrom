//! The tab keeps only live frame facts and bounded pre-attachment diagnostics.
//! Each live provider receives a private feed of raw engine observations.
use browser_inspection::{
    wire::{Probe, Watch},
    ColorChooserReplySink, FileChooserInterception, FrameInfo, ScriptToEvaluateOnNewDocument,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

pub(crate) enum Domain {
    Dom,
    Network,
    Metrics,
}

#[derive(Default)]
struct Buffer {
    watch: Watch,
    events: VecDeque<(Instant, Probe)>,
    colors: HashMap<u64, ColorChooserReplySink>,
    bytes: usize,
}
#[derive(Default)]
pub(crate) struct Feed(Mutex<Buffer>);
impl Feed {
    pub fn observe(&self, watch: Watch) {
        self.0.lock().unwrap().watch = watch;
    }
    pub fn drain(&self) -> Vec<(Duration, Probe)> {
        let mut b = self.0.lock().unwrap();
        b.bytes = 0;
        b.events
            .drain(..)
            .map(|(at, p)| (at.elapsed(), p))
            .collect()
    }
    pub fn color(&self, id: u64, value: Option<u32>, end: bool) {
        let mut b = self.0.lock().unwrap();
        let sink = if end {
            b.colors.remove(&id)
        } else {
            b.colors.get(&id).cloned()
        };
        drop(b);
        if let Some(send) = sink {
            send(value, end)
        }
    }
}
impl Drop for Feed {
    fn drop(&mut self) {
        for (_, send) in self.0.get_mut().unwrap().colors.drain() {
            send(None, true)
        }
    }
}

#[derive(Default)]
struct State {
    frames: Vec<FrameInfo>,
    replay: VecDeque<(Instant, Probe)>,
    sessions: Vec<Weak<Feed>>,
}

#[derive(Default)]
pub struct Inspector(Mutex<State>);
impl Inspector {
    pub fn clear_history(&self, log: bool) {
        self.0
            .lock()
            .unwrap()
            .replay
            .retain(|(_, p)| matches!(p, Probe::Log(..)) != log);
    }
    pub(super) fn subscribe(&self) -> Arc<Feed> {
        let mut s = self.0.lock().unwrap();
        s.sessions.retain(|w| w.strong_count() != 0);
        let feed = Arc::new(Feed::default());
        let mut b = feed.0.lock().unwrap();
        for f in &s.frames {
            b.events
                .push_back((Instant::now(), Probe::Frame(f.clone())))
        }
        b.events.extend(s.replay.iter().cloned());
        drop(b);
        s.sessions.push(Arc::downgrade(&feed));
        feed
    }
    fn first<T>(&self, mut read: impl FnMut(&mut Buffer) -> Option<T>) -> Option<T> {
        let s = self.0.lock().unwrap();
        s.sessions
            .iter()
            .filter_map(Weak::upgrade)
            .find_map(|f| read(&mut f.0.lock().unwrap()))
    }
    pub(crate) fn enabled(&self, d: Domain) -> bool {
        self.first(|b| {
            match d {
                Domain::Dom => b.watch.dom,
                Domain::Metrics => b.watch.metrics,
                Domain::Network => b.watch.network,
            }
            .then_some(())
        })
        .is_some()
    }

    pub(crate) fn push(&self, p: Probe) {
        use Probe::*;
        let mut s = self.0.lock().unwrap();
        let at = Instant::now();
        match &p {
            Frame(f) => {
                if f.parent.is_none() {
                    s.frames.clear()
                }
                s.frames.retain(|old| old.id != f.id);
                s.frames.push(f.clone());
            }
            Removed(id) => s.frames.retain(|f| f.id != *id),
            Location(url) => {
                if let Some(f) = s.frames.first_mut() {
                    f.url.clone_from(url)
                }
            }
            Console(..) | Log(..) | Error(..) | PageError(..) => {
                if matches!(&p,Console(name,..) if name=="clear") {
                    s.replay.clear()
                }
                if s.replay.len() >= 100 {
                    s.replay.pop_front();
                }
                s.replay.push_back((at, p.clone()));
            }
            _ => {}
        }
        s.sessions.retain(|w| w.strong_count() != 0);
        for feed in s.sessions.iter().filter_map(Weak::upgrade) {
            let mut b = feed.0.lock().unwrap();
            match &p {
                Resource(..) if !b.watch.network => continue,
                Mutation(..) if !b.watch.dom => continue,
                Metric(..) if !b.watch.metrics => continue,
                _ => {}
            }
            // Back pressure is per attachment, including when a JS evaluation
            // delays its next poll. Never block the network producer.
            let event = match &p {
                Resource(
                    id,
                    kind,
                    browser_inspection::wire::Resource::Received(data, size, time),
                ) if b.bytes + data.len() > 8 * 1024 * 1024 => {
                    // Preserve the byte count and signal eviction. A partial
                    // body must never be reported as a complete response.
                    Resource(
                        id.clone(),
                        kind.clone(),
                        browser_inspection::wire::Resource::Received(Vec::new(), *size, *time),
                    )
                }
                Resource(_, _, browser_inspection::wire::Resource::Received(data, ..)) => {
                    b.bytes += data.len();
                    p.clone()
                }
                _ => p.clone(),
            };
            if b.events.len() >= 2048 {
                b.events.pop_front();
            }
            b.events.push_back((at, event));
        }
    }
    pub fn frame_committed(&self, f: FrameInfo) {
        self.push(Probe::Frame(f))
    }
    pub fn frame_removed(&self, id: u64) {
        self.push(Probe::Removed(id))
    }
    pub fn dom_content_loaded(&self) {
        self.push(Probe::DomReady)
    }
    pub fn load_event_fired(&self) {
        self.push(Probe::Loaded)
    }
    pub fn within_document(&self, url: &str) {
        self.push(Probe::Location(url.into()))
    }
    pub fn report_page_error(&self, e: serde_json::Value) {
        self.push(Probe::PageError(e.to_string()))
    }
    pub fn report_log(&self, s: &str, t: &str, url: &str) {
        self.push(Probe::Log(s.into(), t.into(), url.into()))
    }
    pub fn report_exception(&self, m: &str, url: &str, l: usize, c: usize, stack: &str) {
        self.push(Probe::Error(m.into(), url.into(), l, c, stack.into()))
    }
    pub fn scripts_to_evaluate_on_new_document(&self) -> Vec<ScriptToEvaluateOnNewDocument> {
        self.first(|b| (!b.watch.scripts.is_empty()).then(|| b.watch.scripts.clone()))
            .unwrap_or_default()
    }
    pub fn permission_override(&self, origin: &str, name: &str) -> Option<bool> {
        self.first(|b| {
            let p = &b.watch.permissions;
            p.get(&Some(origin.into()))
                .and_then(|v| v.get(name))
                .or_else(|| p.get(&None).and_then(|v| v.get(name)))
                .copied()
        })
    }
    pub fn report_file_chooser_opened(
        &self,
        id: &str,
        m: bool,
        node: Option<u64>,
    ) -> FileChooserInterception {
        let flags = self
            .first(|b| b.watch.files.enabled.then_some(b.watch.files))
            .unwrap_or_default();
        if flags.enabled {
            self.push(Probe::File(id.into(), m, node))
        }
        flags
    }
    pub fn report_color_chooser_opened(
        &self,
        id: u64,
        frame: &str,
        node: u64,
        color: u32,
        list: &[(u32, String)],
        send: ColorChooserReplySink,
    ) -> bool {
        self.first(|b| {
            if !b.watch.colors {
                return None;
            }
            b.colors.insert(id, send.clone());
            b.events.push_back((
                Instant::now(),
                Probe::Color(id, frame.into(), node, color, list.to_vec()),
            ));
            Some(true)
        })
        .unwrap_or(false)
    }
}
