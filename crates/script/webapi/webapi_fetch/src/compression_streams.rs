//! Blink modules/compression CompressionStream / DecompressionStream
//! (compression_stream.cc, decompression_stream.cc) with their
//! DeflateTransformer / InflateTransformer (deflate_transformer.cc,
//! inflate_transformer.cc) at 6c1d401f: TransformStreams over the
//! store-independent codecs of [`crate::compression`].

use crate::compression::{Deflater, Inflater, LookupCompressionFormat};
use crate::streams::{TransformStream, TransformStreamDefaultController, TransformStreamTransformer};
use interaction::abort::AbortController;
use interaction::script::{ScriptInvocation, ScriptNativeObject, Value};
use std::{any::Any, cell::RefCell, rc::Rc};

fn Units(message: &str) -> Vec<u16> {
    message.encode_utf16().collect()
}

/// V8BufferSource::Create + DOMArrayPiece of a chunk.
fn ChunkBytes(i: &dyn ScriptInvocation, chunk: &Value) -> Result<Vec<u8>, Value> {
    i.BufferSourceBytes(chunk).ok_or_else(|| {
        i.TypeError(&Units("The provided value is not of type '(ArrayBuffer or ArrayBufferView)'."))
    })
}

/// Enqueue each buffer as a Uint8Array (EnqueueBuffers): JavaScript may run
/// in enqueue, so the codec is not borrowed meanwhile.
fn EnqueueBuffers(
    i: &dyn ScriptInvocation,
    controller: &Rc<TransformStreamDefaultController>,
    buffers: Vec<Vec<u8>>,
) -> Result<(), Value> {
    for buffer in buffers {
        let array = i.CreateUint8Array(&buffer)?;
        TransformStreamDefaultController::Enqueue(i, controller, array)?;
    }
    Ok(())
}

/// DeflateTransformer (deflate_transformer.cc).
struct DeflateTransformer {
    deflater: RefCell<Deflater>,
}

impl TransformStreamTransformer for DeflateTransformer {
    /// DeflateTransformer::Transform (deflate_transformer.cc:58-77).
    fn Transform(
        &self,
        i: &dyn ScriptInvocation,
        chunk: Value,
        controller: &Rc<TransformStreamDefaultController>,
    ) -> Result<(), Value> {
        let bytes = ChunkBytes(i, &chunk)?;
        let buffers = self.deflater.borrow_mut().Deflate(&bytes, false);
        EnqueueBuffers(i, controller, buffers)
    }
    /// DeflateTransformer::Flush (deflate_transformer.cc:79-88).
    fn Flush(&self, i: &dyn ScriptInvocation, controller: &Rc<TransformStreamDefaultController>) -> Result<(), Value> {
        let buffers = self.deflater.borrow_mut().Deflate(&[], true);
        EnqueueBuffers(i, controller, buffers)
    }
}

/// InflateTransformer (inflate_transformer.cc).
struct InflateTransformer {
    inflater: RefCell<Inflater>,
}

impl TransformStreamTransformer for InflateTransformer {
    /// InflateTransformer::Transform (inflate_transformer.cc:57-76).
    fn Transform(
        &self,
        i: &dyn ScriptInvocation,
        chunk: Value,
        controller: &Rc<TransformStreamDefaultController>,
    ) -> Result<(), Value> {
        let bytes = ChunkBytes(i, &chunk)?;
        let result = self.inflater.borrow_mut().Inflate(&bytes);
        EnqueueBuffers(i, controller, result.buffers)?;
        match result.error {
            Some(message) => Err(i.TypeError(&Units(&message))),
            None => Ok(()),
        }
    }
    /// InflateTransformer::Flush (inflate_transformer.cc:78-100).
    fn Flush(&self, i: &dyn ScriptInvocation, controller: &Rc<TransformStreamDefaultController>) -> Result<(), Value> {
        let result = self.inflater.borrow_mut().Inflate(&[]);
        EnqueueBuffers(i, controller, result.buffers)?;
        if let Some(message) = result.error {
            return Err(i.TypeError(&Units(&message)));
        }
        if !self.inflater.borrow().ReachedEnd() {
            return Err(i.TypeError(&Units("Compressed input was truncated.")));
        }
        Ok(())
    }
}

/// CompressionStream (compression_stream.h) or DecompressionStream
/// (decompression_stream.h): its TransformStream.
pub struct CompressionStream {
    transform: Rc<TransformStream>,
    decompress: bool,
}

impl ScriptNativeObject for CompressionStream {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        if self.decompress {
            "DecompressionStream"
        } else {
            "CompressionStream"
        }
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.transform.clone());
    }
}

impl CompressionStream {
    /// CompressionStream::CompressionStream (compression_stream.cc:37-66):
    /// deflate at the hardcoded level 6; DecompressionStream::
    /// DecompressionStream (decompression_stream.cc) with an inflater.
    pub fn Create(
        i: &dyn ScriptInvocation,
        format: &str,
        decompress: bool,
        gzip_os_code: u8,
        abort: Rc<AbortController>,
    ) -> Result<Rc<Self>, Value> {
        let format = LookupCompressionFormat(format).map_err(|message| i.TypeError(&Units(&message)))?;
        let transformer: Rc<dyn TransformStreamTransformer> = if decompress {
            Rc::new(InflateTransformer {
                inflater: RefCell::new(Inflater::new(format)),
            })
        } else {
            Rc::new(DeflateTransformer {
                deflater: RefCell::new(Deflater::new(format, 6, gzip_os_code)),
            })
        };
        let transform = crate::streams::CreateTransformStreamWithTransformer(i, transformer, abort)?;
        Ok(Rc::new(Self { transform, decompress }))
    }
    pub fn Transform(&self) -> &Rc<TransformStream> {
        &self.transform
    }
    pub fn IsDecompression(&self) -> bool {
        self.decompress
    }
}
