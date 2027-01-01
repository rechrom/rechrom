//! The two branches used by BodyStreamBuffer::Tee
//! (core/fetch/body_stream_buffer.cc:288-333). Blink uses TeeEngine with
//! clone_for_branch2 for default streams and ByteStreamTeeEngine for byte
//! streams. Both use the original stream's reader and controllers.

use super::miscellaneous_operations::{
    NativeStreamAlgorithm, StrategySizeAlgorithm, StreamAlgorithm, StreamStartAlgorithm,
    ToResolvedUndefinedPromise,
};
use super::readable_byte_stream_controller::{
    ReadIntoRequest, ReadableByteStreamController as Byte,
};
use super::readable_stream::{self, ReadableStream, ReadableStreamController as Controller};
use super::readable_stream_byob_reader::ReadableStreamBYOBReader;
use super::readable_stream_default_controller::ReadableStreamDefaultController as DefaultController;
use super::readable_stream_default_reader::{ReadRequest, ReadableStreamDefaultReader};
use crate::script_value::{host, value};
use interaction::script::{
    NativeMicrotask, PromiseReaction, ScriptInvocation, ScriptNativeObject, ScriptPromise,
    ScriptPromiseCapability, Value,
};
use javascript::javascript_runtime::HostValue;
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

struct TeeEngine {
    stream: Rc<ReadableStream>,
    // The algorithms installed on the branches own the engine.
    branches: [RefCell<Weak<ReadableStream>>; 2],
    reading: Cell<bool>,
    read_again: [Cell<bool>; 2],
    reasons: [RefCell<Option<Value>>; 2],
    cancel: ScriptPromiseCapability,
    pending_chunk: RefCell<Option<Value>>,
}

impl ScriptNativeObject for TeeEngine {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TeeEngine"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.cancel.promise.0.clone());
        visit(self.cancel.resolve.clone());
        visit(self.cancel.reject.clone());
        for slot in [&self.pending_chunk, &self.reasons[0], &self.reasons[1]] {
            if let Some(value) = slot.borrow().clone() {
                visit(value);
            }
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.stream.clone());
        for slot in &self.branches {
            if let Some(branch) = slot.borrow().upgrade() {
                visit(branch);
            }
        }
    }
}

// TeeEngine::Start (tee_engine.cc:273-403), ByteStreamTeeEngine::Start
// (byte_stream_tee_engine.cc:594-704). Both initially use a default reader.
pub(crate) fn TeeForBody(
    i: &dyn ScriptInvocation,
    stream: Rc<ReadableStream>,
) -> Result<(Rc<ReadableStream>, Rc<ReadableStream>), Value> {
    let reader = readable_stream::AcquireDefaultReader(i, &stream)?;
    let engine = Rc::new(TeeEngine {
        stream,
        branches: Default::default(),
        reading: Cell::new(false),
        read_again: Default::default(),
        reasons: Default::default(),
        cancel: i.NewPromiseCapability()?,
        pending_chunk: RefCell::new(None),
    });
    let branch = |index| {
        let algorithm = |cancel| {
            StreamAlgorithm::Native(Rc::new(BranchAlgorithm {
                engine: engine.clone(),
                index,
                cancel,
            }))
        };
        let branch = if let Some(source) = engine.stream.ByteController() {
            let branch = ReadableStream::new();
            let controller = Byte::new(source.ArrayBuffers().clone());
            Byte::SetUp(
                i,
                &branch,
                &controller,
                StreamStartAlgorithm::Trivial,
                algorithm(false),
                algorithm(true),
                0.0,
                0,
            )?;
            branch
        } else {
            readable_stream::CreateWithAlgorithms(
                i,
                StreamStartAlgorithm::Trivial,
                algorithm(false),
                algorithm(true),
                1.0,
                StrategySizeAlgorithm::Default,
            )?
        };
        *engine.branches[index].borrow_mut() = Rc::downgrade(&branch);
        Ok::<_, Value>(branch)
    };
    let left = branch(0)?;
    let right = branch(1)?;
    engine.ForwardReaderError(i, reader.closed())?;
    i.TraceNativeObject(engine.clone());
    Ok((left, right))
}

struct BranchAlgorithm {
    engine: Rc<TeeEngine>,
    index: usize,
    cancel: bool,
}

impl NativeStreamAlgorithm for BranchAlgorithm {
    fn Run(&self, i: &dyn ScriptInvocation, argv: &[Value]) -> Option<ScriptPromise> {
        if self.cancel {
            // tee_engine.cc:217-270, byte_stream_tee_engine.cc:77-127.
            let engine = &self.engine;
            let reason = argv.first().cloned().unwrap_or_else(|| i.Undefined());
            *engine.reasons[self.index].borrow_mut() = Some(reason);
            i.TraceNativeObject(engine.clone());
            if engine.Canceled(1 - self.index) {
                let reasons = engine
                    .reasons
                    .iter()
                    .filter_map(|r| r.borrow().as_ref().map(host))
                    .collect();
                engine.Cancel(i, value(HostValue::Array(reasons)));
            }
            Some(engine.cancel.promise.clone())
        } else {
            if let Err(e) = self.engine.Pull(i, self.index) {
                self.engine.Error(i, e);
            }
            ToResolvedUndefinedPromise(i)
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.engine.clone());
    }
}

// Only the current reader's rejection is forwarded. Releasing an old
// reader when switching to or from BYOB also rejects its closed promise
// (byte_stream_tee_engine.cc:481-519).
struct ReaderClosed {
    engine: Rc<TeeEngine>,
    rejected: bool,
    promise: ScriptPromise,
}
impl PromiseReaction for ReaderClosed {
    fn React(&self, i: &dyn ScriptInvocation, e: Value) {
        if !self.rejected {
            return;
        }
        let source = &self.engine.stream;
        let current = source
            .Reader()
            .and_then(|r| r.closed())
            .or_else(|| source.BYOBReader().and_then(|r| r.closed()));
        if current.is_some_and(|p| Rc::ptr_eq(&p.0, &self.promise.0)) {
            self.engine.Error(i, e);
            self.engine.ResolveCancel(i);
        }
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        vec![self.engine.clone()]
    }
}

impl TeeEngine {
    fn ForwardReaderError(
        self: &Rc<Self>,
        i: &dyn ScriptInvocation,
        closed: Option<ScriptPromise>,
    ) -> Result<(), Value> {
        if let Some(promise) = closed {
            let reaction = |rejected| {
                Rc::new(ReaderClosed {
                    engine: self.clone(),
                    rejected,
                    promise: promise.clone(),
                })
            };
            i.PerformPromiseThen(&promise, reaction(false), reaction(true))?;
        }
        Ok(())
    }

    fn Canceled(&self, index: usize) -> bool {
        self.reasons[index].borrow().is_some()
    }

    fn Controller(&self, index: usize) -> Option<Controller> {
        if self.Canceled(index) {
            return None;
        }
        self.branches[index].borrow().upgrade()?.ControllerVariant()
    }

    fn Cancel(&self, i: &dyn ScriptInvocation, reason: Value) {
        if let Some(result) = readable_stream::Cancel(i, &self.stream, reason) {
            let _ = i.Call(&self.cancel.resolve, &i.Undefined(), &[result.0]);
        }
    }

    fn ResolveCancel(&self, i: &dyn ScriptInvocation) {
        if !self.Canceled(0) || !self.Canceled(1) {
            let _ = i.Call(&self.cancel.resolve, &i.Undefined(), &[i.Undefined()]);
        }
    }

    // PullAlgorithm::Run (tee_engine.cc:49-78, byte_stream_tee_engine.cc:26-72)
    // and PullWithDefaultReader / PullWithBYOBReader (:520-587).
    fn Pull(self: &Rc<Self>, i: &dyn ScriptInvocation, index: usize) -> Result<(), Value> {
        if self.reading.replace(true) {
            self.read_again[index].set(true);
            return Ok(());
        }
        if let Some(Controller::Byte(controller)) = self.Controller(index) {
            if let Some(view) = Byte::GetBYOBRequest(i, &controller)?.and_then(|r| r.view()) {
                let reader = if let Some(reader) = self.stream.BYOBReader() {
                    reader
                } else {
                    if let Some(reader) = self.stream.Reader() {
                        ReadableStreamDefaultReader::Release(i, &reader);
                    }
                    let reader = readable_stream::AcquireBYOBReader(i, &self.stream)?;
                    self.ForwardReaderError(i, reader.closed())?;
                    reader
                };
                if let Some(facts) = controller.ArrayBuffers().View(i, &view)? {
                    let request = Rc::new(TeeReadRequest {
                        engine: self.clone(),
                        byob: Some(index),
                    });
                    ReadableStreamBYOBReader::Read(i, &reader, facts, 1, request);
                    i.TraceNativeObject(self.stream.clone());
                    return Ok(());
                }
            }
        }
        let reader = if let Some(reader) = self.stream.Reader() {
            reader
        } else {
            if let Some(reader) = self.stream.BYOBReader() {
                ReadableStreamBYOBReader::Release(i, &reader);
            }
            let reader = readable_stream::AcquireDefaultReader(i, &self.stream)?;
            self.ForwardReaderError(i, reader.closed())?;
            reader
        };
        let request = Rc::new(TeeReadRequest {
            engine: self.clone(),
            byob: None,
        });
        ReadableStreamDefaultReader::Read(i, &reader, request);
        i.TraceNativeObject(self.stream.clone());
        Ok(())
    }

    fn Error(&self, i: &dyn ScriptInvocation, e: Value) {
        self.reading.set(false);
        for index in 0..2 {
            match self.Controller(index) {
                Some(Controller::Default(c)) => DefaultController::Error(i, &c, e.clone()),
                Some(Controller::Byte(c)) => Byte::Error(i, &c, e.clone()),
                None => {}
            }
        }
    }

    // TeeReadRequest::CloseSteps (tee_engine.cc:97-119) and the byte
    // versions (byte_stream_tee_engine.cc:141-189,302-364).
    fn Close(&self, i: &dyn ScriptInvocation, byob: Option<(usize, Value)>) {
        self.reading.set(false);
        for index in 0..2 {
            match self.Controller(index) {
                Some(Controller::Default(c)) if DefaultController::CanCloseOrEnqueue(&c) => {
                    DefaultController::Close(i, &c);
                }
                Some(Controller::Byte(c)) => {
                    if let Err(e) = Byte::Close(i, &c) {
                        Byte::Error(i, &c, e);
                        return;
                    }
                }
                _ => {}
            }
        }
        for index in 0..2 {
            if let Some(Controller::Byte(c)) = self.Controller(index) {
                let result = match &byob {
                    Some((branch, view)) if *branch == index => {
                        Byte::RespondWithNewView(i, &c, view)
                    }
                    _ if c.HasPendingPullIntos() => Byte::Respond(i, &c, 0),
                    _ => continue,
                };
                if let Err(e) = result {
                    Byte::Error(i, &c, e);
                    return;
                }
            }
        }
        self.ResolveCancel(i);
    }

    // TeeReadRequest::ChunkStepsBody (tee_engine.cc:133-209). Clone the
    // second branch before enqueueing either. In a byte stream the first
    // enqueue transfers its backing buffer (byte_stream_tee_engine.cc:
    // 205-267, 380-470, 588-593).
    fn Distribute(
        self: &Rc<Self>,
        i: &dyn ScriptInvocation,
        chunk: Value,
        byob: Option<usize>,
    ) -> Result<(), Value> {
        self.read_again[0].set(false);
        self.read_again[1].set(false);
        let first = byob.unwrap_or(0);
        let second = 1 - first;
        let copy = if self.Canceled(second) {
            None
        } else if self.stream.ByteController().is_none() {
            let serialized = i.SerializeWithTransfer(&chunk, &[])?;
            Some(i.Deserialize(&serialized)?)
        } else if byob.is_some() || !self.Canceled(first) {
            let bytes = i.BufferSourceBytes(&chunk).ok_or_else(|| {
                i.TypeError(
                    &"Detached byte stream chunk"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                )
            })?;
            Some(i.CreateUint8Array(&bytes)?)
        } else {
            Some(chunk.clone())
        };
        for (branch, part) in [(first, Some(chunk)), (second, copy)] {
            let Some(part) = part else {
                continue;
            };
            match self.Controller(branch) {
                Some(Controller::Default(c)) if DefaultController::CanCloseOrEnqueue(&c) => {
                    if let Err(e) = DefaultController::Enqueue(i, &c, part) {
                        DefaultController::Error(i, &c, e);
                    }
                }
                Some(Controller::Byte(c)) => {
                    if byob == Some(branch) {
                        Byte::RespondWithNewView(i, &c, &part)?;
                    } else {
                        Byte::enqueue(i, &c, &part)?;
                    }
                }
                _ => {}
            }
        }
        self.reading.set(false);
        if let Some(index) = self.read_again.iter().position(Cell::get) {
            self.Pull(i, index)?;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct TeeReadRequest {
    engine: Rc<TeeEngine>,
    byob: Option<usize>,
}

impl NativeMicrotask for TeeReadRequest {
    fn Run(&self, i: &dyn ScriptInvocation) {
        let Some(chunk) = self.engine.pending_chunk.take() else {
            return;
        };
        let _keep_alive = i.KeepAlive(std::slice::from_ref(&chunk));
        if let Err(e) = self.engine.Distribute(i, chunk, self.byob) {
            self.engine.Error(i, e.clone());
            self.engine.Cancel(i, e);
        }
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        vec![self.engine.clone()]
    }
}

impl ReadRequest for TeeReadRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        *self.engine.pending_chunk.borrow_mut() = Some(chunk);
        if let Err(e) = i.EnqueueMicrotask(Rc::new(self.clone())) {
            self.engine.Error(i, e);
        }
    }
    fn CloseSteps(&self, i: &dyn ScriptInvocation) {
        self.engine.Close(i, None);
    }
    fn ErrorSteps(&self, _i: &dyn ScriptInvocation, _error: Value) {
        // ReaderClosed forwards the error from reader.closed.
        self.engine.reading.set(false);
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        self.engine.VisitScriptValues(visit);
    }
}

impl ReadIntoRequest for TeeReadRequest {
    fn ChunkSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        ReadRequest::ChunkSteps(self, i, chunk);
    }
    fn CloseSteps(&self, i: &dyn ScriptInvocation, chunk: Value) {
        self.engine.Close(i, self.byob.map(|index| (index, chunk)));
    }
    fn ErrorSteps(&self, i: &dyn ScriptInvocation, error: Value) {
        ReadRequest::ErrorSteps(self, i, error);
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        self.engine.VisitScriptValues(visit);
    }
}
