//! The ArrayBuffer steps of the byte streams (Blink's DOMArrayBuffer /
//! DOMArrayBufferView operations in readable_byte_stream_controller.cc,
//! readable_stream_byob_reader.cc and readable_stream_byob_request.cc at
//! 6c1d401f: TransferArrayBuffer, IsDetachedBuffer, view creation and
//! inspection, CopyDataBlockBytes, CloneArrayBuffer).
//!
//! Blink reaches the buffers' backing stores directly; here the realm's
//! intrinsics run them, through the bootstrap's `__streamsArrayBuffer`
//! (captured before author script, as the realm JSON functions are), in
//! the Window's ScriptState invocation.

use crate::script_value::value;
use interaction::script::{ScriptInvocation, Value};
use javascript::javascript_runtime::HostValue;

/// The facts of an ArrayBufferView: its constructor name ("Uint8Array", ...
/// or "DataView"), byte offset and length, element size, buffer, the
/// buffer's byte length and whether the buffer is detached.
pub struct ViewFacts {
    pub constructor: String,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub element_size: usize,
    pub buffer: Value,
    pub buffer_byte_length: usize,
    pub detached: bool,
}

/// The realm's `__streamsArrayBuffer` function.
#[derive(Clone)]
pub struct ArrayBuffers(Value);

fn Number(number: usize) -> Value {
    value(HostValue::Number(number as f64))
}

impl ArrayBuffers {
    pub fn new(function: Value) -> Self {
        Self(function)
    }

    fn Run(&self, i: &dyn ScriptInvocation, op: u8, args: Vec<Value>) -> Result<Value, Value> {
        let mut argv = Vec::with_capacity(args.len() + 1);
        argv.push(value(HostValue::Number(f64::from(op))));
        argv.extend(args);
        i.Call(&self.0, &i.Undefined(), &argv)
    }

    fn Size(i: &dyn ScriptInvocation, number: &Value) -> Result<usize, Value> {
        let number = i.ToNumber(number)?;
        Ok(if number.is_finite() && number > 0.0 { number as usize } else { 0 })
    }

    /// The facts of `view`, or `None` when it is no ArrayBufferView.
    pub fn View(&self, i: &dyn ScriptInvocation, view: &Value) -> Result<Option<ViewFacts>, Value> {
        let facts = self.Run(i, 0, vec![view.clone()])?;
        if i.IsNull(&facts) || i.IsUndefined(&facts) {
            return Ok(None);
        }
        let get = |index: usize| i.Get(&facts, &index.to_string());
        let constructor = String::from_utf16_lossy(&i.ToString(&get(0)?)?);
        Ok(Some(ViewFacts {
            constructor,
            byte_offset: Self::Size(i, &get(1)?)?,
            byte_length: Self::Size(i, &get(2)?)?,
            element_size: Self::Size(i, &get(3)?)?.max(1),
            buffer: get(4)?,
            buffer_byte_length: Self::Size(i, &get(5)?)?,
            detached: i.ToNumber(&get(6)?)? != 0.0,
        }))
    }

    /// TransferArrayBuffer: a new ArrayBuffer with `buffer`'s contents;
    /// `buffer` is detached. Throws a TypeError for a detached buffer.
    pub fn Transfer(&self, i: &dyn ScriptInvocation, buffer: &Value) -> Result<Value, Value> {
        self.Run(i, 1, vec![buffer.clone()])
    }

    /// A new ArrayBuffer of `byte_length` zero bytes (or the RangeError).
    pub fn NewBuffer(&self, i: &dyn ScriptInvocation, byte_length: usize) -> Result<Value, Value> {
        self.Run(i, 2, vec![Number(byte_length)])
    }

    /// `new constructor(buffer, byte_offset, length)`; `length` counts
    /// elements (bytes for a DataView).
    pub fn NewView(
        &self,
        i: &dyn ScriptInvocation,
        constructor: &str,
        buffer: &Value,
        byte_offset: usize,
        length: usize,
    ) -> Result<Value, Value> {
        let name: Vec<u16> = constructor.encode_utf16().collect();
        self.Run(
            i,
            3,
            vec![i.String(&name), buffer.clone(), Number(byte_offset), Number(length)],
        )
    }

    /// CopyDataBlockBytes(to, to_offset, from, from_offset, count).
    pub fn Copy(
        &self,
        i: &dyn ScriptInvocation,
        to: &Value,
        to_offset: usize,
        from: &Value,
        from_offset: usize,
        count: usize,
    ) -> Result<(), Value> {
        self.Run(
            i,
            4,
            vec![to.clone(), Number(to_offset), from.clone(), Number(from_offset), Number(count)],
        )
        .map(|_| ())
    }

    /// CloneArrayBuffer(buffer, begin, end - begin): a new ArrayBuffer with
    /// a copy of the range.
    pub fn Clone(&self, i: &dyn ScriptInvocation, buffer: &Value, begin: usize, end: usize) -> Result<Value, Value> {
        self.Run(i, 5, vec![buffer.clone(), Number(begin), Number(end)])
    }

    /// IsDetachedBuffer.
    pub fn IsDetached(&self, i: &dyn ScriptInvocation, buffer: &Value) -> bool {
        self.Run(i, 6, vec![buffer.clone()])
            .and_then(|detached| i.ToNumber(&detached))
            .is_ok_and(|detached| detached != 0.0)
    }

    /// The buffer's [[ArrayBufferByteLength]].
    pub fn ByteLength(&self, i: &dyn ScriptInvocation, buffer: &Value) -> Result<usize, Value> {
        let length = self.Run(i, 7, vec![buffer.clone()])?;
        Self::Size(i, &length)
    }

    /// The function's Trace.
    pub fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.0.clone());
    }
}
