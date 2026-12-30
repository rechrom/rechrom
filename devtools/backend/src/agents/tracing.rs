//! TracingHandler owns the recording for a single connection. The embedder
//! supplies storage and clocks. Only this agent emits protocol events.
use crate::{channel::event, CDPBackend, CdpEvent, DocumentCommand, Reply};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

// Kept: embedder tracing service, impl in browser_app.
pub trait TraceBackend: Send + Sync {
    fn start(&self, options: TraceOptions) -> Result<u64, String>;
    fn stop(&self, id: u64) -> Result<(), String>;
    fn buffer_usage(&self, id: u64) -> Option<(usize, usize)>;
    /// Feed the stopped trace to output. Return whether any events were lost.
    fn collect(&self, id: u64, output: &mut TraceOutput<'_>) -> Result<bool, String>;
    fn status(&self) -> Value {
        json!({})
    }
}

#[derive(Default)]
pub struct TraceOptions {
    pub included_categories: Vec<String>,
    pub excluded_categories: Vec<String>,
    pub buffer_kb: Option<u64>,
}

/// Optional host diagnostics, independent of Tracing.start and Tracing.end.
pub enum Report {
    Snapshot,
    Export,
    Smoothness,
    Summary,
}
pub type ReportHandler = fn(Report, u64, Reply<'_>) -> Result<String, String>;

impl Report {
    /// Hosts supply their own typed snapshot and analyses. Serialize the
    /// snapshot directly instead of building another JSON tree for its spans.
    pub fn render<S: Serialize>(
        self,
        reply: Reply<'_>,
        collect: impl FnOnce() -> Result<S, String>,
        analyze: fn(&S) -> Value,
        smoothness: fn(&S) -> Value,
        export: fn(&S) -> Value,
    ) -> Result<String, String> {
        let start = Instant::now();
        let snapshot = collect()?;
        Ok(match self {
            Self::Summary => reply.success(analyze(&snapshot)),
            Self::Smoothness => reply.success(smoothness(&snapshot)),
            Self::Export => reply.success(export(&snapshot)),
            Self::Snapshot => {
                let collection_ms = start.elapsed().as_secs_f64() * 1000.;
                let analysis_started = Instant::now();
                let mut summary = analyze(&snapshot);
                let analysis_ms = analysis_started.elapsed().as_secs_f64() * 1000.;
                summary["measurement_overhead"] = json!({
                    "collection_ms": collection_ms,
                    "analysis_ms": analysis_ms,
                    "producer_overhead": "not calibrated",
                    "serialization_ms": null
                });
                reply.performance_snapshot(snapshot, summary)
            }
        })
    }
}

impl Reply<'_> {
    pub fn performance_snapshot(self, snapshot: impl Serialize, summary: Value) -> String {
        #[derive(Serialize)]
        struct PerformanceSnapshot<S> {
            #[serde(flatten)]
            snapshot: S,
            summary: Value,
        }
        self.success(PerformanceSnapshot { snapshot, summary })
    }
}

pub struct TraceOutput<'a> {
    canceled: &'a AtomicBool,
    emit: &'a mut dyn FnMut(CdpEvent),
    session: Option<&'a str>,
}
impl TraceOutput<'_> {
    pub fn write(&mut self, mut events: impl Iterator<Item = Value>) {
        while !self.canceled.load(Ordering::Acquire) {
            let batch = events.by_ref().take(256).collect::<Vec<_>>();
            if batch.is_empty() {
                break;
            }
            let mut params = json!({});
            params["value"] = Value::Array(batch);
            (self.emit)(event("Tracing.dataCollected", &params, self.session));
        }
    }
}

#[derive(Default)]
pub(crate) struct TracingAgent {
    active: Option<Recording>,
    history: std::collections::VecDeque<u64>,
}

struct Recording {
    backend: Arc<dyn TraceBackend>,
    id: u64,
    session: Option<String>,
    usage: Option<(Instant, Duration)>,
    stopped: bool,
}
impl Drop for Recording {
    fn drop(&mut self) {
        if !self.stopped {
            let _ = self.backend.stop(self.id);
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct TraceConfig {
    included_categories: Vec<String>,
    excluded_categories: Vec<String>,
    record_mode: Option<String>,
    trace_buffer_size_in_kb: Option<u64>,
}
fn start_options(params: &Value) -> Result<(TraceOptions, Option<(Instant, Duration)>), String> {
    if params
        .get("transferMode")
        .is_some_and(|v| v != "ReportEvents")
        || params.get("streamFormat").is_some_and(|v| v != "json")
        || params.get("streamCompression").is_some_and(|v| v != "none")
        || params.get("perfettoConfig").is_some()
        || params.get("options").is_some()
        || params.get("rechrom").is_some()
    {
        return Err("Only JSON ReportEvents with traceConfig is supported".into());
    }
    let interval = match params.get("bufferUsageReportingInterval") {
        None => None,
        Some(v) => {
            let ms = v
                .as_f64()
                .filter(|v| (0.0..=86400000.).contains(v))
                .ok_or("Invalid reporting interval")?;
            (ms > 0.).then(|| {
                let d = Duration::from_millis(ms.max(100.) as u64);
                (Instant::now() + d, d)
            })
        }
    };
    let mut opts = TraceOptions::default();
    if let Some(config) = params.get("traceConfig") {
        if params.get("categories").is_some() {
            return Err("Conflicting trace configuration".into());
        }
        let config: TraceConfig =
            serde_json::from_value(config.clone()).map_err(|e| e.to_string())?;
        if config.record_mode.is_some_and(|m| m != "recordUntilFull") {
            return Err("Only recordUntilFull is supported".into());
        }
        if let Some(kb) = config.trace_buffer_size_in_kb {
            opts.buffer_kb = Some(kb);
        }
        opts.included_categories = config.included_categories;
        opts.excluded_categories = config.excluded_categories;
    } else if let Some(categories) = params.get("categories") {
        for name in categories
            .as_str()
            .ok_or("Expected categories string")?
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(exclude) = name.strip_prefix('-') {
                opts.excluded_categories.push(exclude.to_owned())
            } else {
                opts.included_categories.push(name.to_owned())
            }
        }
    }
    Ok((opts, interval))
}
fn recording_id(params: &Value) -> Result<Option<u64>, String> {
    match params.get("recording_id").or_else(|| params.get("id")) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| "recording_id must be an unsigned integer".into()),
    }
}

impl TracingAgent {
    pub(crate) fn start(
        &mut self,
        backend: &CDPBackend,
        params: &Value,
        session: Option<&str>,
    ) -> Result<(), String> {
        if self.active.is_some() {
            return Err("A recording is already active".into());
        }
        let tracing = backend
            .tracing
            .as_ref()
            .ok_or("Unknown method: Tracing.start")?;
        let (options, usage) = start_options(params)?;
        let id = tracing.start(options)?;
        // The guard releases ownership even if the document has gone away.
        let recording = Recording {
            backend: tracing.clone(),
            id,
            session: session.map(str::to_owned),
            usage,
            stopped: false,
        };
        if let Some(inspect) = &backend.inspect {
            inspect(DocumentCommand::TraceFrameTree { recording_id: id })?;
        }
        self.active = Some(recording);
        if self.history.len() == 3 {
            self.history.pop_front();
        }
        self.history.push_back(id);
        Ok(())
    }

    pub(crate) fn detach(&mut self, session: Option<&str>) {
        if self
            .active
            .as_ref()
            .is_some_and(|r| r.session.as_deref() == session)
        {
            self.active = None;
        }
    }

    pub(crate) fn end(&mut self, session: Option<&str>) -> Result<u64, String> {
        let recording = self
            .active
            .as_mut()
            .filter(|r| r.session.as_deref() == session)
            .ok_or("No recording owned by this session")?;
        let id = recording.id;
        recording.backend.stop(id)?;
        recording.stopped = true;
        self.active = None;
        Ok(id)
    }

    pub(crate) fn recording(&self, params: &Value) -> Result<u64, String> {
        recording_id(params)?
            .or(self.history.back().copied())
            .filter(|id| self.history.contains(id))
            .ok_or_else(|| "Recording not found in this channel".into())
    }
    pub(crate) fn status(&self, backend: &dyn TraceBackend) -> Value {
        let mut status = backend.status();
        if let Some(recordings) = status["recordings"].as_array_mut() {
            for entry in recordings {
                entry["owned"] = json!(entry["id"]
                    .as_u64()
                    .is_some_and(|id| self.history.contains(&id)));
            }
        }
        status
    }
    pub(crate) fn deliver(
        backend: &dyn TraceBackend,
        id: u64,
        session: Option<&str>,
        canceled: &AtomicBool,
        emit: &mut dyn FnMut(CdpEvent),
    ) {
        let mut out = TraceOutput {
            canceled,
            emit,
            session,
        };
        let loss = backend.collect(id, &mut out).unwrap_or(true);
        if !canceled.load(Ordering::Acquire) {
            emit(event(
                "Tracing.tracingComplete",
                &json!({"dataLossOccurred":loss}),
                session,
            ));
        }
    }
    pub(crate) fn usage(&mut self, emit: &mut impl FnMut(CdpEvent)) {
        let Some(recording) = &mut self.active else {
            return;
        };
        let Some((due, interval)) = &mut recording.usage else {
            return;
        };
        if Instant::now() < *due {
            return;
        }
        *due = Instant::now() + *interval;
        if let Some((count, capacity)) = recording.backend.buffer_usage(recording.id) {
            let ratio = count as f64 / capacity.max(1) as f64;
            emit(event(
                "Tracing.bufferUsage",
                &json!({"percentFull":ratio,"value":ratio,"eventCount":count}),
                recording.session.as_deref(),
            ));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_ids_are_exact() {
        assert_eq!(recording_id(&json!({"recording_id":7})).unwrap(), Some(7));

        assert!(recording_id(&json!({"recording_id":-1})).is_err());
    }
}
