//! Blink core/streams at 6c1d401f: ReadableStream with its default
//! controller and default reader (readable_stream.cc,
//! readable_stream_default_controller.cc, readable_stream_default_reader.cc,
//! readable_stream_generic_reader.cc, queue_with_sizes.cc,
//! miscellaneous_operations.cc) and the two queuing strategies
//! (count_queuing_strategy.cc, byte_length_queuing_strategy.cc).
//!
//! The streams live in the fetch area, not an area of their own, because
//! Response.body is a ReadableStream over the body (Body::body,
//! BodyStreamBuffer) and an area names no other area
//! (crates/script/webapi/README.md). Routed: the facade's
//! `PrepareFetchMember` prepares the generated members and
//! `window_fetch::WindowFetch::DispatchGenerated` runs [`DispatchStreams`]
//! in the Window's ScriptState invocation (start / pull / cancel and size
//! are author callbacks, read() and cancel() create promises), and
//! [`queuing_strategy::DispatchQueuingStrategy`] with the call's runtime.
//!
//! WritableStream with its default writer and controller
//! (writable_stream.cc, writable_stream_default_writer.cc,
//! writable_stream_default_controller.cc; the controller's `signal` is an
//! AbortController over the Window's store), TransformStream with its
//! default controller and the native TransformStreamTransformer path
//! (transform_stream.cc, transform_stream_default_controller.cc) that
//! TextEncoderStream / TextDecoderStream (`encoding_streams`) and
//! CompressionStream / DecompressionStream (`compression_streams`) run, and
//! ReadableStream.pipeTo / pipeThrough (pipe_to_engine.cc).
//!
//! Not translated: ReadableByteStreamController and ReadableStreamBYOBReader
//! (a `type: "bytes"` source throws a TypeError; getReader({mode: "byob"})
//! throws as SetUpBYOBReader does for a default stream), the async
//! iterator, tee (TeeEngine), transfer, transformer.cancel (not in Blink at
//! this revision), and the [ActiveScriptWrappable] root of a reader with
//! pending read requests.

mod binding;
mod miscellaneous_operations;
mod pipe_to_engine;
pub mod queuing_strategy;
mod readable_stream;
mod readable_stream_default_controller;
mod readable_stream_default_reader;
mod stream_promise;
mod transform_stream;
mod writable_stream;
mod writable_stream_default_controller;
mod writable_stream_default_writer;

pub use readable_stream::{CreateBodyStream, LockAndDisturb, ReadableStream};
pub use transform_stream::{
    CreateWithTransformer as CreateTransformStreamWithTransformer, TransformStream,
    TransformStreamDefaultController, TransformStreamTransformer,
};
pub use writable_stream::WritableStream;

use binding::StreamsBinding;
use crate::wrapper_store::FetchBindingsHost;
use interaction::script::ScriptInvocation;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::idl::IDLOperation;

/// Whether `interface` is one of the stream interfaces [`DispatchStreams`]
/// selects.
pub fn IsStreams(interface: &str) -> bool {
    matches!(
        interface,
        "ReadableStream"
            | "ReadableStreamDefaultController"
            | "ReadableStreamDefaultReader"
            | "WritableStream"
            | "WritableStreamDefaultWriter"
            | "WritableStreamDefaultController"
            | "TransformStream"
            | "TransformStreamDefaultController"
            | "TextEncoderStream"
            | "TextDecoderStream"
            | "CompressionStream"
            | "DecompressionStream"
    )
}

/// Dispatch `member` of a stream interface on wrapper `receiver` (0 for a
/// constructor) in the Window's ScriptState invocation `invocation`, then
/// publish the Trace of the receiver and its stream. `None` when the
/// interface binds no such member for `operation`.
pub fn DispatchStreams(
    store: &dyn FetchBindingsHost,
    invocation: &dyn ScriptInvocation,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    let mut binding = StreamsBinding {
        store,
        invocation,
        receiver,
    };
    let result = match interface {
        "ReadableStream" => idl::DispatchReadableStream(&mut binding, operation, member, arguments),
        "ReadableStreamDefaultController" => {
            idl::DispatchReadableStreamDefaultController(&mut binding, operation, member, arguments)
        }
        "ReadableStreamDefaultReader" => {
            idl::DispatchReadableStreamDefaultReader(&mut binding, operation, member, arguments)
        }
        "WritableStream" => idl::DispatchWritableStream(&mut binding, operation, member, arguments),
        "WritableStreamDefaultWriter" => {
            idl::DispatchWritableStreamDefaultWriter(&mut binding, operation, member, arguments)
        }
        "WritableStreamDefaultController" => {
            idl::DispatchWritableStreamDefaultController(&mut binding, operation, member, arguments)
        }
        "TransformStream" => idl::DispatchTransformStream(&mut binding, operation, member, arguments),
        "TransformStreamDefaultController" => {
            idl::DispatchTransformStreamDefaultController(&mut binding, operation, member, arguments)
        }
        "TextEncoderStream" => idl::DispatchTextEncoderStream(&mut binding, operation, member, arguments),
        "TextDecoderStream" => idl::DispatchTextDecoderStream(&mut binding, operation, member, arguments),
        "CompressionStream" => idl::DispatchCompressionStream(&mut binding, operation, member, arguments),
        "DecompressionStream" => {
            idl::DispatchDecompressionStream(&mut binding, operation, member, arguments)
        }
        _ => None,
    };
    binding.TraceReceiver();
    result
}
