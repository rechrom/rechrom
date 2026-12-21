//! The zlib halves of the worker realm's CompressionStream /
//! DecompressionStream (Blink modules/compression at 6c1d401f:
//! deflate_transformer.cc and inflate_transformer.cc over zlib's
//! deflateInit2 / inflateInit2 with the "deflate" (zlib wrapper),
//! "deflate-raw" and "gzip" window bits). The bootstrap's TransformStream
//! transformers (worker_streams.js) call them through the
//! `__workerCompression*` natives; flate2's pure-Rust deflate is the codec.
//!
//! flate2's `rust_backend` has no gzip window bits, so the gzip wrapper
//! (RFC 1952 header and CRC-32 / ISIZE trailer) is written and parsed here
//! around a raw deflate stream, as zlib does for `windowBits + 16`.

use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};

/// CompressionFormat (compression_format.idl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompressionFormat {
    Deflate,
    DeflateRaw,
    Gzip,
}

impl CompressionFormat {
    /// LookupCompressionFormat (compression_format.cc): the IDL enum
    /// values this build supports.
    pub fn Parse(format: &str) -> Option<Self> {
        match format {
            "deflate" => Some(Self::Deflate),
            "deflate-raw" => Some(Self::DeflateRaw),
            "gzip" => Some(Self::Gzip),
            _ => None,
        }
    }
}

/// zlib's OS_CODE in the gzip header deflate writes (zutil.h).
const GZIP_OS_CODE: u8 = if cfg!(windows) { 10 } else { 3 };

/// The output growth step of one deflate / inflate call (Blink's
/// kBufferSize, deflate_transformer.cc).
const BUFFER_SIZE: usize = 16384;

/// DeflateTransformer (deflate_transformer.cc).
pub struct Deflater {
    format: CompressionFormat,
    stream: Compress,
    crc: Crc,
    wrote_header: bool,
}

impl Deflater {
    pub fn new(format: CompressionFormat) -> Self {
        Self {
            format,
            // deflateInit2(&stream_, level 6, Z_DEFLATED, window bits,
            // memLevel 8, Z_DEFAULT_STRATEGY).
            stream: Compress::new(Compression::new(6), format == CompressionFormat::Deflate),
            crc: Crc::new(),
            wrote_header: false,
        }
    }

    fn Header(&mut self, out: &mut Vec<u8>) {
        if self.format == CompressionFormat::Gzip && !self.wrote_header {
            out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, GZIP_OS_CODE]);
        }
        self.wrote_header = true;
    }

    fn Run(&mut self, mut input: &[u8], flush: FlushCompress, out: &mut Vec<u8>) {
        let finishing = matches!(flush, FlushCompress::Finish);
        loop {
            if out.capacity() - out.len() < 1024 {
                out.reserve(BUFFER_SIZE);
            }
            let (before_in, before_out) = (self.stream.total_in(), self.stream.total_out());
            let Ok(status) = self.stream.compress_vec(input, out, flush) else {
                return;
            };
            let consumed = (self.stream.total_in() - before_in) as usize;
            input = &input[consumed..];
            let progressed = consumed > 0 || self.stream.total_out() != before_out;
            if status == Status::StreamEnd {
                return;
            }
            let room = out.len() < out.capacity();
            if !finishing && input.is_empty() && room {
                return;
            }
            if !progressed && room {
                return;
            }
        }
    }

    /// DeflateTransformer::Transform: the compressed bytes of `chunk`
    /// (deflate with Z_NO_FLUSH).
    pub fn Transform(&mut self, chunk: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        self.Header(&mut out);
        self.crc.update(chunk);
        self.Run(chunk, FlushCompress::None, &mut out);
        out
    }

    /// DeflateTransformer::Flush: the end of the stream (Z_FINISH), with
    /// the gzip trailer.
    pub fn Flush(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.Header(&mut out);
        self.Run(&[], FlushCompress::Finish, &mut out);
        if self.format == CompressionFormat::Gzip {
            out.extend_from_slice(&self.crc.sum().to_le_bytes());
            out.extend_from_slice(&self.crc.amount().to_le_bytes());
        }
        out
    }
}

/// The gzip wrapper state of an inflater.
enum GzipState {
    Header(Vec<u8>),
    Body,
    Trailer(Vec<u8>),
    Done,
}

/// The parsed length of a complete RFC 1952 member header at the start of
/// `bytes`: `Ok(None)` while more bytes are needed, `Err` for a header
/// zlib rejects ("incorrect header check", "unknown compression method").
fn GzipHeaderLength(bytes: &[u8]) -> Result<Option<usize>, &'static str> {
    if bytes.len() >= 1 && bytes[0] != 0x1f || bytes.len() >= 2 && bytes[1] != 0x8b {
        return Err("incorrect header check");
    }
    if bytes.len() >= 3 && bytes[2] != 8 {
        return Err("unknown compression method");
    }
    if bytes.len() < 10 {
        return Ok(None);
    }
    let flags = bytes[3];
    if flags & 0xe0 != 0 {
        return Err("unknown header flags set");
    }
    let mut at = 10;
    // FEXTRA
    if flags & 0x04 != 0 {
        if bytes.len() < at + 2 {
            return Ok(None);
        }
        let length = u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize;
        at += 2 + length;
        if bytes.len() < at {
            return Ok(None);
        }
    }
    // FNAME, FCOMMENT: zero-terminated.
    for flag in [0x08, 0x10] {
        if flags & flag != 0 {
            match bytes[at..].iter().position(|&byte| byte == 0) {
                Some(end) => at += end + 1,
                None => return Ok(None),
            }
        }
    }
    // FHCRC
    if flags & 0x02 != 0 {
        at += 2;
        if bytes.len() < at {
            return Ok(None);
        }
    }
    Ok(Some(at))
}

/// InflateTransformer (inflate_transformer.cc).
pub struct Inflater {
    format: CompressionFormat,
    stream: Decompress,
    gzip: GzipState,
    crc: Crc,
    reached_end: bool,
}

/// The TypeError messages of InflateTransformer.
pub const JUNK_MESSAGE: &str = "Junk found after end of compressed data.";
pub const TRUNCATED_MESSAGE: &str = "Compressed input was truncated.";

fn Invalid(message: &str) -> String {
    format!("The compressed data was not valid: {message}.")
}

impl Inflater {
    pub fn new(format: CompressionFormat) -> Self {
        Self {
            format,
            stream: Decompress::new(format == CompressionFormat::Deflate),
            gzip: if format == CompressionFormat::Gzip {
                GzipState::Header(Vec::new())
            } else {
                GzipState::Body
            },
            crc: Crc::new(),
            reached_end: false,
        }
    }

    /// Inflate `input` into `out`: the unconsumed input after the deflate
    /// stream's end.
    fn Inflate<'a>(&mut self, mut input: &'a [u8], out: &mut Vec<u8>) -> Result<&'a [u8], String> {
        loop {
            if out.capacity() - out.len() < 1024 {
                out.reserve(BUFFER_SIZE);
            }
            let start = out.len();
            let (before_in, before_out) = (self.stream.total_in(), self.stream.total_out());
            let status = self
                .stream
                .decompress_vec(input, out, FlushDecompress::None)
                .map_err(|error| Invalid(error.message().unwrap_or("invalid data")))?;
            let consumed = (self.stream.total_in() - before_in) as usize;
            input = &input[consumed..];
            if self.format == CompressionFormat::Gzip {
                self.crc.update(&out[start..]);
            }
            let progressed = consumed > 0 || self.stream.total_out() != before_out;
            if status == Status::StreamEnd {
                self.reached_end = true;
                return Ok(input);
            }
            let room = out.len() < out.capacity();
            if (input.is_empty() || !progressed) && room {
                return Ok(input);
            }
        }
    }

    /// InflateTransformer::Transform: the decompressed bytes of `chunk`, or
    /// the TypeError message.
    pub fn Transform(&mut self, chunk: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut input = chunk;
        loop {
            if input.is_empty() {
                return Ok(out);
            }
            match &mut self.gzip {
                GzipState::Header(header) => {
                    let before = header.len();
                    header.extend_from_slice(input);
                    match GzipHeaderLength(header).map_err(Invalid)? {
                        None => return Ok(out),
                        Some(length) => {
                            input = &input[length - before..];
                            self.gzip = GzipState::Body;
                        }
                    }
                }
                GzipState::Body => {
                    if self.reached_end && self.format != CompressionFormat::Gzip {
                        return Err(JUNK_MESSAGE.into());
                    }
                    input = self.Inflate(input, &mut out)?;
                    if self.reached_end {
                        if self.format == CompressionFormat::Gzip {
                            self.gzip = GzipState::Trailer(Vec::new());
                        } else if !input.is_empty() {
                            return Err(JUNK_MESSAGE.into());
                        }
                    } else if !input.is_empty() {
                        // No progress with input left: the stream is stuck.
                        return Err(Invalid("invalid data"));
                    }
                }
                GzipState::Trailer(trailer) => {
                    let take = (8 - trailer.len()).min(input.len());
                    trailer.extend_from_slice(&input[..take]);
                    input = &input[take..];
                    if trailer.len() == 8 {
                        let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
                        let size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
                        if crc != self.crc.sum() {
                            return Err(Invalid("incorrect data check"));
                        }
                        if size != self.crc.amount() {
                            return Err(Invalid("incorrect length check"));
                        }
                        self.gzip = GzipState::Done;
                    }
                }
                GzipState::Done => return Err(JUNK_MESSAGE.into()),
            }
        }
    }

    /// InflateTransformer::Flush: the stream must have reached its end.
    pub fn Flush(&mut self) -> Result<Vec<u8>, String> {
        let complete = match self.gzip {
            GzipState::Done => true,
            GzipState::Body => self.reached_end && self.format != CompressionFormat::Gzip,
            _ => false,
        };
        if !complete {
            return Err(TRUNCATED_MESSAGE.into());
        }
        Ok(Vec::new())
    }
}

/// One CompressionStream or DecompressionStream transformer.
pub enum CompressionCodec {
    Deflate(Deflater),
    Inflate(Inflater),
}

impl CompressionCodec {
    pub fn new(format: CompressionFormat, decompress: bool) -> Self {
        if decompress {
            Self::Inflate(Inflater::new(format))
        } else {
            Self::Deflate(Deflater::new(format))
        }
    }
    pub fn Transform(&mut self, chunk: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Self::Deflate(deflater) => Ok(deflater.Transform(chunk)),
            Self::Inflate(inflater) => inflater.Transform(chunk),
        }
    }
    pub fn Flush(&mut self) -> Result<Vec<u8>, String> {
        match self {
            Self::Deflate(deflater) => Ok(deflater.Flush()),
            Self::Inflate(inflater) => inflater.Flush(),
        }
    }
}
