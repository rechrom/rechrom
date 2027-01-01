//! Standalone WASI reactor. One instance per local attachment, driven by the
//! host's session worker. This module has no access to browser linear memory.
use crate::{
    channel::Session, CDPBackend, CdpEvent, Domain, Inspector, TraceBackend, TraceOptions,
    TraceOutput,
};
use browser_inspection::wire::{decode, encode, Decode, Request, Turn, Watch};
use serde_json::Value;
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};
mod document;
mod probes;

#[link(wasm_import_module = "engine")]
extern "C" {
    fn request(ptr: *const u8, len: usize) -> usize;
    fn read(ptr: *mut u8);
}

// Each import is synchronous. The JS adapter only copies bytes, including
// for document operations, and holds a single reply until read returns.
fn call<T: Decode>(op: Request) -> Result<T, String> {
    let response = exchange(op)?;
    decode(&response[1..])
}

fn exchange(op: Request) -> Result<Vec<u8>, String> {
    let bytes = encode(&op);
    let size = unsafe { request(bytes.as_ptr(), bytes.len()) };
    if size == 0 {
        return Err("Engine disconnected".into());
    }
    let mut data = vec![0; size];
    unsafe { read(data.as_mut_ptr()) };
    match data[0] {
        0 => Ok(data),
        _ => Err(String::from_utf8_lossy(&data[1..]).into_owned()),
    }
}

pub(crate) fn clear_history(log: bool) -> Result<(), String> {
    call(Request::ClearHistory { log })
}

struct Tracing;
impl TraceBackend for Tracing {
    fn start(&self, opts: TraceOptions) -> Result<u64, String> {
        call(Request::Start(opts))
    }
    fn stop(&self, id: u64) -> Result<(), String> {
        call(Request::Stop(id))
    }
    fn buffer_usage(&self, id: u64) -> Option<(usize, usize)> {
        call(Request::Usage(id)).ok().flatten()
    }
    fn status(&self) -> Value {
        call::<String>(Request::Status)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    fn collect(&self, id: u64, out: &mut TraceOutput<'_>) -> Result<bool, String> {
        let lost = call(Request::Collect(id))?;
        loop {
            let batch = exchange(Request::NextBatch)?;
            if batch.len() == 1 {
                break;
            }
            let events: Vec<Value> =
                serde_json::from_slice(&batch[1..]).map_err(|e| e.to_string())?;
            out.write(events.into_iter());
        }
        Ok(lost)
    }
}

struct Engine(Arc<Inspector>);

impl crate::Target for Engine {
    fn apply(&self, action: crate::TargetAction) -> Result<(), String> {
        use crate::TargetAction::*;
        call(match action {
            Reload => Request::Reload,
            Navigate(v) => Request::Navigate(v),
            Device(v) => Request::Device(v),
            Mouse(v) => Request::Mouse(v),
            Wheel(v) => Request::Wheel(v),
            Touch(v) => Request::Touch(v),
            Text(v) => Request::Text(v),
            Composition(v) => Request::Composition(v),
            Key(v) => Request::Key(v),
            AllFrames(v) => Request::AllFrames(v),
            Files(v) => Request::Files(v),
            Highlight(v) => Request::Highlight(v),
            Pick(_) => Request::Pick(true),
        })
    }

    fn origin(&self, url: &str) -> Option<String> {
        call(Request::Origin(url.into())).ok().flatten()
    }

    fn inspect(&self, command: crate::DocumentCommand) -> Result<Value, String> {
        document::dispatch(&self.0, command)
    }

    fn tracing(&self) -> Option<Arc<dyn TraceBackend>> {
        Some(Arc::new(Tracing))
    }

    fn readback(&self, id: u64) -> Result<crate::Screenshot, String> {
        call(Request::Screenshot(id)).map(crate::Screenshot::Png)
    }
}

fn settings(i: &Inspector) -> Watch {
    Watch {
        network: i.enabled(Domain::Network),
        dom: i.enabled(Domain::Dom),
        metrics: i.observing_metrics(),
        files: i.file_chooser_interception(),
        colors: i.color_chooser_state.lock().unwrap().intercept,
        scripts: i.scripts_to_evaluate_on_new_document(),
        permissions: i
            .permission_override_state
            .lock()
            .unwrap()
            .overrides
            .clone(),
    }
}

#[no_mangle]
pub extern "C" fn run_session() {
    let inspector = Arc::new(Inspector::default());
    let backend = CDPBackend::new(Engine(inspector.clone()));
    let mut session = Session::default();
    let canceled = AtomicBool::new(false);
    let mut emit = |event| {
        if let CdpEvent::Message(text) = event {
            let _ = call::<()>(Request::Emit(text));
        }
    };
    let mut watch = Watch::default();
    let mut picking = false;
    crate::agents::timestamp();
    while let Ok(Some(turn)) = call::<Option<Turn>>(Request::Poll(picking)) {
        let now = Instant::now();
        for (age, probe) in turn.observations {
            probes::apply(&inspector, probe, now.checked_sub(age).unwrap_or(now));
        }
        if let Some(message) = turn.message {
            session.process(
                &backend,
                &inspector,
                &turn.page,
                turn.target,
                &message,
                &mut emit,
                &canceled,
            );
            let next = settings(&inspector);
            if watch != next {
                watch = next;
                let _ = call::<()>(Request::Observe(watch.clone()));
            }
        }
        if let Some(input) = turn.pick {
            session.input(input)
        }
        session.pick(&backend, &turn.page, &mut emit);
        if picking && !session.picking() {
            let _ = call::<()>(Request::Pick(false));
        }
        picking = session.picking();
        document::after_task(&inspector);
        session.notifications(&mut emit);
        session.tracing.usage(&mut emit);
    }
    session.detach_runtime(&backend, 0);
    session.detach_runtime(&backend, 1);
}
