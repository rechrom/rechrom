//! ReadableStreamBYOBRequest (Blink core/streams/
//! readable_stream_byob_request.cc / .h at 6c1d401f): the view a byte
//! source fills for the head pull-into descriptor, and respond /
//! respondWithNewView.

use super::readable_byte_stream_controller::ReadableByteStreamController;
use interaction::script::{ScriptInvocation, ScriptNativeObject, Value};
use std::{
    any::Any,
    cell::RefCell,
    rc::{Rc, Weak},
};

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// ReadableStreamBYOBRequest (readable_stream_byob_request.h). The
/// controller owns its current request; the request's controller is a weak
/// back pointer whose Trace edge keeps the controller alive.
pub struct ReadableStreamBYOBRequest {
    controller: RefCell<Weak<ReadableByteStreamController>>,
    view: RefCell<Option<Value>>,
}

impl ScriptNativeObject for ReadableStreamBYOBRequest {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "ReadableStreamBYOBRequest"
    }
    // ReadableStreamBYOBRequest::Trace (readable_stream_byob_request.cc).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(view) = self.view.borrow().clone() {
            visit(view);
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(controller) = self.controller.borrow().upgrade() {
            visit(controller);
        }
    }
}

impl ReadableStreamBYOBRequest {
    /// ReadableByteStreamControllerGetBYOBRequest 1.c-e: a request of
    /// `controller` over `view`.
    pub(super) fn new(controller: &Rc<ReadableByteStreamController>, view: Value) -> Rc<Self> {
        Rc::new(Self {
            controller: RefCell::new(Rc::downgrade(controller)),
            view: RefCell::new(Some(view)),
        })
    }

    /// ReadableByteStreamControllerInvalidateBYOBRequest 2-3: the request
    /// loses its controller and view.
    pub(super) fn Invalidate(&self) {
        *self.controller.borrow_mut() = Weak::new();
        *self.view.borrow_mut() = None;
    }

    /// The `view` attribute: this.[[view]] (null once invalidated).
    pub fn view(&self) -> Option<Value> {
        self.view.borrow().clone()
    }

    /// The `respond(bytesWritten)` method (readable_stream_byob_request.cc).
    pub fn respond(i: &dyn ScriptInvocation, request: &Rc<Self>, bytes_written: u64) -> Result<(), Value> {
        // 1. If this.[[controller]] is undefined, throw a TypeError exception.
        let Some(controller) = request.controller.borrow().upgrade() else {
            return Err(i.TypeError(&Units(
                "Cannot respond to an invalidated ReadableStreamBYOBRequest",
            )));
        };
        let view = request.view.borrow().clone();
        // 2. If ! IsDetachedBuffer(this.[[view]].[[ArrayBuffer]]) is true,
        //    throw a TypeError exception.
        if let Some(view) = view {
            if let Some(facts) = controller.ArrayBuffers().View(i, &view)? {
                if facts.detached {
                    return Err(i.TypeError(&Units(
                        "The BYOB request's buffer has been detached and so cannot be used as a response",
                    )));
                }
            }
        }
        // 5. Perform ? ReadableByteStreamControllerRespond(this.[[controller]],
        //    bytesWritten).
        let bytes_written = usize::try_from(bytes_written).unwrap_or(usize::MAX);
        ReadableByteStreamController::Respond(i, &controller, bytes_written)
    }

    /// The `respondWithNewView(view)` method
    /// (readable_stream_byob_request.cc).
    pub fn respondWithNewView(i: &dyn ScriptInvocation, request: &Rc<Self>, view: &Value) -> Result<(), Value> {
        // 1. If this.[[controller]] is undefined, throw a TypeError exception.
        let Some(controller) = request.controller.borrow().upgrade() else {
            return Err(i.TypeError(&Units(
                "Cannot respond to an invalidated ReadableStreamBYOBRequest",
            )));
        };
        let Some(facts) = controller.ArrayBuffers().View(i, view)? else {
            return Err(i.TypeError(&Units(
                "Failed to execute 'respondWithNewView' on 'ReadableStreamBYOBRequest': parameter 1 is not of type 'ArrayBufferView'.",
            )));
        };
        // 2. If ! IsDetachedBuffer(view.[[ViewedArrayBuffer]]) is true, throw
        //    a TypeError exception.
        if facts.detached {
            return Err(i.TypeError(&Units(
                "The given view's buffer has been detached and so cannot be used as a response",
            )));
        }
        // 3. Return ? ReadableByteStreamControllerRespondWithNewView(
        //    this.[[controller]], view).
        ReadableByteStreamController::RespondWithNewView(i, &controller, view)
    }
}
