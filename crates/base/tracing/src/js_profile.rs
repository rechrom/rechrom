//! Cooperative stack samples. The VM supplies owned, leaf-first frames only
//! at a real checkpoint. No sampler thread or VM handles in the trace.
use super::{recording::attach, next_id, timestamp, write, Context, RecordedSpan};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU8, Ordering},
    time::Instant,
};

pub const CATEGORY: &str = "disabled-by-default-v8.cpu_profiler";
pub const HIRES: &str = "disabled-by-default-v8.cpu_profiler.hires";
// cpp: v8/src/profiler/tracing-cpu-profiler.cc:87-99. Tracing sets the
// profiler clock to 100 us even without the legacy hires category.
const INTERVAL_NS: u64 = 100_000;
static MODE: AtomicU8 = AtomicU8::new(0);

pub(super) fn configure(include: &[String]) {
    let includes = |name: &str| {
        include.iter().any(|p| {
            p != "*"
                && p.strip_suffix('*')
                    .map_or(name == p, |prefix| name.starts_with(prefix))
        })
    };
    let mode = if includes(CATEGORY) {
        1
    } else if includes(HIRES) {
        2
    } else {
        0
    };
    MODE.store(mode, Ordering::Relaxed);
}

/// One-based script coordinates, as in inspector_function_call_event::Data.
#[derive(Eq, Hash, PartialEq)]
pub struct CallFrame {
    pub function_name: String,
    pub url: String,
    pub script_id: u64,
    pub line: i32,
    pub column: i32,
}
struct Sample {
    ns: u64,
    leaf: u32,
    nodes: usize,
    line: i32,
    column: i32,
}
#[derive(Default)]
pub(super) struct Profile {
    id: u64,
    thread: u64,
    context: Context,
    nodes: HashMap<(u32, CallFrame), u32>,
    samples: Vec<Sample>,
    stack: Vec<CallFrame>,
}

#[inline]
pub fn sample(capture: &dyn Fn(&mut Vec<CallFrame>) -> (i32, i32)) {
    let category = match MODE.load(Ordering::Relaxed) {
        1 => CATEGORY,
        2 => HIRES,
        _ => return,
    };
    record(category, capture);
}

fn record(category: &str, capture: &dyn Fn(&mut Vec<CallFrame>) -> (i32, i32)) {
    let Some((writer, context, _, thread)) = attach(category) else {
        return;
    };
    let ns = timestamp(&writer.recording, Instant::now());
    let mut slot = writer.buffer.profile.lock().unwrap();
    let p = slot.get_or_insert_with(|| {
        Box::new(Profile {
            id: next_id(),
            thread,
            context,
            ..Default::default()
        })
    });
    if p.samples.last().is_some_and(|s| ns < s.ns + INTERVAL_NS) {
        return;
    }
    let (line, column) = capture(&mut p.stack);
    if p.stack.is_empty() {
        return;
    }
    // One sample occupies one bounded trace slot. Intern only observed paths,
    // including the parent so that recursive calls remain distinct.
    write(&writer.recording, || {
        let mut leaf = 1;
        for frame in p.stack.drain(..).rev() {
            let next = p.nodes.len() as u32 + 2;
            leaf = *p.nodes.entry((leaf, frame)).or_insert(next);
        }
        p.samples.push(Sample {
            ns,
            leaf,
            line,
            column,
            nodes: p.nodes.len(),
        });
        true
    });
    p.stack.clear();
}

impl Profile {
    // cpp: v8/src/profiler/profile-generator.cc:615-625,684-819
    // StreamPendingTraceEvents emits new nodes once, and deltas continue
    // across chunk boundaries relative to the Profile event's clock.
    pub(super) fn append(&self, out: &mut Vec<RecordedSpan>, end: u64, stopped: bool) {
        let samples = &self.samples[..self.samples.partition_point(|s| s.ns <= end)];
        let Some(first) = samples.first() else { return };
        let mut emit = |name: &str, ns, data: serde_json::Value| {
            out.push(RecordedSpan {
                id: self.id,
                parent_id: 0,
                thread_id: self.thread,
                context: self.context,
                category: CATEGORY.into(),
                name: name.into(),
                start_ns: ns,
                duration_ns: 0,
                incomplete: false,
                fields: Default::default(),
                text: None,
                async_phase: Some('P'),
                args: Some(json!({"data": data})),
            })
        };
        let mut last = first.ns / 1000;
        emit(
            "Profile",
            last * 1000,
            json!({"startTime": last, "source":"Internal"}),
        );
        let mut nodes = self.nodes.iter().collect::<Vec<_>>();
        nodes.sort_unstable_by_key(|(_, id)| **id);
        let mut pending = vec![json!({"id":1, "callFrame":{
            "functionName":"(root)", "scriptId":0, "codeType":"other"}})];
        let (mut sent, mut from) = (0, 0);
        for (i, s) in samples.iter().enumerate() {
            if i + 1 < samples.len() && i + 1 - from < 100 && s.nodes - sent + pending.len() < 10 {
                continue;
            }
            for &((parent, f), id) in &nodes[sent..s.nodes] {
                pending.push(json!({"id":id, "parent":parent, "callFrame":{
                    "functionName":f.function_name, "scriptId":f.script_id, "url":f.url,
                    "lineNumber":f.line-1, "columnNumber":f.column-1, "codeType":"JS"}}));
            }
            let batch = &samples[from..=i];
            let deltas = batch
                .iter()
                .map(|sample| {
                    let us = sample.ns / 1000;
                    let delta = us - last;
                    last = us;
                    delta
                })
                .collect::<Vec<_>>();
            emit(
                "ProfileChunk",
                s.ns,
                json!({
                    "cpuProfile":{"nodes":pending, "samples":batch.iter().map(|s|s.leaf).collect::<Vec<_>>()},
                    "timeDeltas":deltas, "lines":batch.iter().map(|s|s.line).collect::<Vec<_>>(),
                    "columns":batch.iter().map(|s|s.column).collect::<Vec<_>>()
                }),
            );
            sent = s.nodes;
            from = i + 1;
            pending.clear();
        }
        if stopped {
            emit(
                "ProfileChunk",
                end,
                json!({"endTime":end / 1000, "source":"Internal"}),
            );
        }
    }
}
