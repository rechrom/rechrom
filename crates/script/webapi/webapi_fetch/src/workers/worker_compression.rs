//! The zlib halves of the worker realm's CompressionStream /
//! DecompressionStream (Blink modules/compression at 6c1d401f:
//! deflate_transformer.cc and inflate_transformer.cc). The bootstrap's
//! TransformStream transformers (worker_stream_pipes.js) call them through the
//! `__workerCompression*` natives; the codec is the Window's
//! store-independent [`crate::compression`] (one translation for both
//! realms).

use crate::compression::{self, Deflater, Inflater};

pub use crate::compression::CompressionFormat;

/// CompressionFormat parsing for the worker natives (compression_format.cc
/// LookupCompressionFormat).
pub fn ParseFormat(format: &str) -> Option<CompressionFormat> {
    compression::LookupCompressionFormat(format).ok()
}

/// DeflateTransformer's compression level (deflate_transformer.cc:
/// `kDeflateLevel`).
const DEFLATE_LEVEL: u32 = 6;

/// One CompressionStream or DecompressionStream transformer.
pub enum CompressionCodec {
    Deflate(Deflater),
    Inflate(Inflater),
}

impl CompressionCodec {
    pub fn new(format: CompressionFormat, decompress: bool, gzip_os_code: u8) -> Self {
        if decompress {
            Self::Inflate(Inflater::new(format))
        } else {
            Self::Deflate(Deflater::new(format, DEFLATE_LEVEL, gzip_os_code))
        }
    }

    /// Transform: the produced bytes, or the TypeError message of invalid
    /// compressed data.
    pub fn Transform(&mut self, chunk: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Self::Deflate(deflater) => Ok(deflater.Deflate(chunk, false).concat()),
            Self::Inflate(inflater) => {
                let result = inflater.Inflate(chunk);
                match result.error {
                    Some(error) => Err(error),
                    None => Ok(result.buffers.concat()),
                }
            }
        }
    }

    /// Flush: the final bytes, or the TypeError message of a truncated or
    /// invalid stream (InflateTransformer::Flush).
    pub fn Flush(&mut self) -> Result<Vec<u8>, String> {
        match self {
            Self::Deflate(deflater) => Ok(deflater.Deflate(&[], true).concat()),
            Self::Inflate(inflater) => {
                let result = inflater.Inflate(&[]);
                if let Some(error) = result.error {
                    return Err(error);
                }
                if !inflater.ReachedEnd() {
                    return Err("Compressed input was truncated.".into());
                }
                Ok(result.buffers.concat())
            }
        }
    }
}
