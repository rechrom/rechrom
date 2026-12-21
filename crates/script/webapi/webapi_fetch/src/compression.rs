//! The zlib codecs of Blink modules/compression (deflate_transformer.cc,
//! inflate_transformer.cc, compression_format.cc at 6c1d401f) over flate2's
//! pure-Rust backend, independent of any wrapper store or script realm so
//! that a worker realm can run the same codec.
//!
//! Blink runs zlib's deflate / inflate with windowBits 15 ("deflate", the
//! zlib wrapper), -15 ("deflate-raw") or 15 + 16 ("gzip"). flate2's
//! `Compress` / `Decompress` provide the zlib wrapper and raw deflate; the
//! gzip wrapper (RFC 1952 header, CRC-32 and ISIZE trailer) is written and
//! checked here around raw deflate, as zlib's own gzip mode does.
//!
//! Each codec call returns its output split in buffers of at most
//! [`BUFFER_SIZE`] bytes, as Blink's loops create one DOMUint8Array per
//! filled `out_buffer_`.

use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};

/// DeflateTransformer / InflateTransformer::kBufferSize.
pub const BUFFER_SIZE: usize = 16384;

/// CompressionFormat (compression_format.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompressionFormat {
    Deflate,
    DeflateRaw,
    Gzip,
}

/// LookupCompressionFormat (compression_format.cc): `Err` is the TypeError
/// message.
pub fn LookupCompressionFormat(format: &str) -> Result<CompressionFormat, String> {
    match format {
        "deflate" => Ok(CompressionFormat::Deflate),
        "deflate-raw" => Ok(CompressionFormat::DeflateRaw),
        "gzip" => Ok(CompressionFormat::Gzip),
        _ => Err(format!("Unsupported compression format: '{format}'")),
    }
}

/// zlib's OS_CODE in the gzip header it writes (zutil.h).
const GZIP_OS_CODE: u8 = if cfg!(windows) {
    10
} else if cfg!(target_vendor = "apple") {
    19
} else {
    3
};

/// Splits `bytes` into buffers of at most BUFFER_SIZE bytes.
fn Split(bytes: Vec<u8>, buffers: &mut Vec<Vec<u8>>) {
    if bytes.is_empty() {
        return;
    }
    if bytes.len() <= BUFFER_SIZE {
        buffers.push(bytes);
        return;
    }
    buffers.extend(bytes.chunks(BUFFER_SIZE).map(<[u8]>::to_vec));
}

/// DeflateTransformer's z_stream (deflate_transformer.cc).
pub struct Deflater {
    format: CompressionFormat,
    stream: Compress,
    /// The gzip wrapper: whether the header is written, and the CRC-32 of
    /// the uncompressed bytes with their count.
    header_written: bool,
    crc: Crc,
}

impl Deflater {
    /// DeflateTransformer::DeflateTransformer: deflateInit2 with `level`.
    pub fn new(format: CompressionFormat, level: u32) -> Self {
        Self {
            format,
            stream: Compress::new(Compression::new(level), format == CompressionFormat::Deflate),
            header_written: false,
            crc: Crc::new(),
        }
    }

    /// DeflateTransformer::Deflate (deflate_transformer.cc:90-133): compress
    /// `input` (Z_NO_FLUSH), or finish the stream (Z_FINISH) when
    /// `finished`. The compressed bytes produced.
    pub fn Deflate(&mut self, input: &[u8], finished: bool) -> Vec<Vec<u8>> {
        let mut output = Vec::new();
        if self.format == CompressionFormat::Gzip {
            if !self.header_written {
                self.header_written = true;
                // ID1 ID2 CM FLG MTIME(4) XFL OS: zlib's header with no
                // name and no time.
                output.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, GZIP_OS_CODE]);
            }
            self.crc.update(input);
        }
        let flush = if finished { FlushCompress::Finish } else { FlushCompress::None };
        let mut remaining = input;
        loop {
            output.reserve(BUFFER_SIZE);
            let before_in = self.stream.total_in();
            let before_out = output.len();
            let status = self.stream.compress_vec(remaining, &mut output, flush);
            let consumed = (self.stream.total_in() - before_in) as usize;
            remaining = &remaining[consumed..];
            let produced = output.len() - before_out;
            let filled = output.len() == output.capacity();
            match status {
                Ok(Status::StreamEnd) | Err(_) => break,
                Ok(_) => {
                    // zlib's loop: repeat while `avail_out == 0`; Z_FINISH
                    // repeats until Z_STREAM_END.
                    if filled {
                        continue;
                    }
                    if !remaining.is_empty() && (consumed > 0 || produced > 0) {
                        continue;
                    }
                    if finished && (consumed > 0 || produced > 0) {
                        continue;
                    }
                    break;
                }
            }
        }
        if finished && self.format == CompressionFormat::Gzip {
            output.extend_from_slice(&self.crc.sum().to_le_bytes());
            output.extend_from_slice(&self.crc.amount().to_le_bytes());
        }
        let mut buffers = Vec::new();
        Split(output, &mut buffers);
        buffers
    }
}

/// The result of one InflateTransformer::Inflate call: the buffers produced
/// (enqueued first, as EnqueueBuffers runs before the throw) and the
/// TypeError message, if the data was invalid.
pub struct InflateResult {
    pub buffers: Vec<Vec<u8>>,
    pub error: Option<String>,
}

/// The gzip wrapper's parse state around the raw inflate.
enum GzipState {
    Header(Vec<u8>),
    Body,
    Trailer(Vec<u8>),
    Done,
}

/// InflateTransformer's z_stream (inflate_transformer.cc).
pub struct Inflater {
    format: CompressionFormat,
    stream: Decompress,
    gzip: GzipState,
    crc: Crc,
    reached_end: bool,
}

/// The length of a complete gzip header at the start of `header`, `Ok(None)`
/// while more bytes are needed, `Err` with zlib's message when it is invalid.
fn GzipHeaderLength(header: &[u8]) -> Result<Option<usize>, &'static str> {
    if header.len() >= 2 && (header[0] != 0x1f || header[1] != 0x8b) {
        return Err("incorrect header check");
    }
    if header.len() >= 3 && header[2] != 8 {
        return Err("unknown compression method");
    }
    if header.len() < 10 {
        return Ok(None);
    }
    let flags = header[3];
    if flags & 0xe0 != 0 {
        return Err("unknown header flags set");
    }
    let mut position = 10;
    // FEXTRA: a two-byte length and that many bytes.
    if flags & 0x04 != 0 {
        if header.len() < position + 2 {
            return Ok(None);
        }
        let length = u16::from_le_bytes([header[position], header[position + 1]]) as usize;
        position += 2 + length;
        if header.len() < position {
            return Ok(None);
        }
    }
    // FNAME, FCOMMENT: zero-terminated strings.
    for flag in [0x08u8, 0x10] {
        if flags & flag != 0 {
            match header[position..].iter().position(|&byte| byte == 0) {
                Some(end) => position += end + 1,
                None => return Ok(None),
            }
        }
    }
    // FHCRC: a two-byte header CRC.
    if flags & 0x02 != 0 {
        position += 2;
        if header.len() < position {
            return Ok(None);
        }
    }
    Ok(Some(position))
}

/// The outcome of one raw inflate run.
struct RawInflate {
    consumed: usize,
    ended: bool,
}

impl Inflater {
    /// InflateTransformer::InflateTransformer: inflateInit2.
    pub fn new(format: CompressionFormat) -> Self {
        Self {
            format,
            stream: Decompress::new(format == CompressionFormat::Deflate),
            gzip: GzipState::Header(Vec::new()),
            crc: Crc::new(),
            reached_end: false,
        }
    }

    /// Whether the end of the compressed stream was reached (`reached_end_`).
    pub fn ReachedEnd(&self) -> bool {
        self.reached_end
    }

    /// InflateTransformer::Inflate (inflate_transformer.cc:110-176):
    /// decompress `input` (the flush call passes no input).
    pub fn Inflate(&mut self, input: &[u8]) -> InflateResult {
        let mut buffers = Vec::new();
        if self.reached_end && !input.is_empty() {
            // zlib ignores data after the end of the stream, so explicitly
            // throw an error.
            return InflateResult {
                buffers,
                error: Some("Junk found after end of compressed data.".into()),
            };
        }
        let result = if self.format == CompressionFormat::Gzip {
            self.InflateGzip(input, &mut buffers)
        } else {
            self.InflateRaw(input, &mut buffers).and_then(|raw| {
                if raw.ended {
                    self.reached_end = true;
                    if raw.consumed < input.len() {
                        return Err("Junk found after end of compressed data.".into());
                    }
                }
                Ok(())
            })
        };
        InflateResult {
            buffers,
            error: result.err(),
        }
    }

    /// The raw (or zlib-wrapped) inflate of `input` until the input is
    /// consumed and the output buffer is not full, or the stream ends.
    fn InflateRaw(&mut self, input: &[u8], buffers: &mut Vec<Vec<u8>>) -> Result<RawInflate, String> {
        let mut remaining = input;
        let mut consumed_total = 0;
        loop {
            let mut output = Vec::with_capacity(BUFFER_SIZE);
            let before_in = self.stream.total_in();
            let status = self.stream.decompress_vec(remaining, &mut output, FlushDecompress::None);
            let consumed = (self.stream.total_in() - before_in) as usize;
            remaining = &remaining[consumed..];
            consumed_total += consumed;
            if self.format == CompressionFormat::Gzip {
                self.crc.update(&output);
            }
            let filled = output.len() == output.capacity();
            let produced = !output.is_empty();
            if produced {
                buffers.push(output);
            }
            match status {
                Err(error) => {
                    return Err(match error.message() {
                        Some(message) => format!("The compressed data was not valid: {message}."),
                        None => "The compressed data was not valid.".into(),
                    });
                }
                Ok(Status::StreamEnd) => {
                    return Ok(RawInflate {
                        consumed: consumed_total,
                        ended: true,
                    });
                }
                Ok(_) => {
                    // Repeat while `avail_out == 0`, or while input remains
                    // and progress is made.
                    let progress = consumed > 0 || produced;
                    if filled || (!remaining.is_empty() && progress) {
                        continue;
                    }
                    return Ok(RawInflate {
                        consumed: consumed_total,
                        ended: false,
                    });
                }
            }
        }
    }

    /// The gzip wrapper around InflateRaw (zlib's inflate with windowBits
    /// 15 + 16: a single member, then Z_STREAM_END).
    fn InflateGzip(&mut self, mut input: &[u8], buffers: &mut Vec<Vec<u8>>) -> Result<(), String> {
        let invalid = |message: &str| format!("The compressed data was not valid: {message}.");
        loop {
            match &mut self.gzip {
                GzipState::Header(header) => {
                    if input.is_empty() {
                        return Ok(());
                    }
                    let previous = header.len();
                    header.extend_from_slice(input);
                    match GzipHeaderLength(header).map_err(invalid)? {
                        None => return Ok(()),
                        Some(length) => {
                            input = &input[length - previous..];
                            self.gzip = GzipState::Body;
                        }
                    }
                }
                GzipState::Body => {
                    let raw = self.InflateRaw(input, buffers)?;
                    input = &input[raw.consumed..];
                    if !raw.ended {
                        return Ok(());
                    }
                    self.gzip = GzipState::Trailer(Vec::new());
                }
                GzipState::Trailer(trailer) => {
                    let take = (8 - trailer.len()).min(input.len());
                    trailer.extend_from_slice(&input[..take]);
                    input = &input[take..];
                    if trailer.len() < 8 {
                        return Ok(());
                    }
                    let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
                    let size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
                    self.gzip = GzipState::Done;
                    if crc != self.crc.sum() {
                        return Err(invalid("incorrect data check"));
                    }
                    if size != self.crc.amount() {
                        return Err(invalid("incorrect length check"));
                    }
                    self.reached_end = true;
                    if !input.is_empty() {
                        return Err("Junk found after end of compressed data.".into());
                    }
                    return Ok(());
                }
                GzipState::Done => return Ok(()),
            }
        }
    }
}
