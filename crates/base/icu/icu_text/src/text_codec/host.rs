//! Worker-local WASM ABI. The embedder supplies these imports when it
//! instantiates each worker. No decoder handle crosses a worker boundary.
use super::{TextCodec, TextCodecProvider, TextEncoding};

#[link(wasm_import_module = "text_codec")]
extern "C" {
    #[link_name = "text_codec_open"]
    fn open(label: *const u8, len: usize, fatal: bool) -> u32;
    #[link_name = "text_codec_decode"]
    fn decode(id: u32, ptr: *const u8, len: usize, last: bool, out: *mut u8, cap: usize) -> usize;
    #[link_name = "text_codec_close"]
    fn close(id: u32);
}

pub(super) struct HostTextCodecProvider;
struct HostDecoder(u32);

impl TextCodecProvider for HostTextCodecProvider {
    fn open(&self, encoding: TextEncoding, fatal: bool) -> Option<Box<dyn TextCodec>> {
        let label = encoding.name();
        // SAFETY: the label is static and the import only borrows it.
        let id = unsafe { open(label.as_ptr(), label.len(), fatal) };
        if id == 0 {
            return None;
        }
        Some(Box::new(HostDecoder(id)))
    }
}

impl TextCodec for HostDecoder {
    fn decode(&mut self, input: &[u8], last: bool) -> Option<String> {
        // UTF-8 output needs at most three bytes per input byte, plus a
        // pending incomplete code unit or escape sequence from the last call.
        let cap = input.len().checked_mul(3)?.checked_add(16)?;
        let mut out = Vec::with_capacity(cap);
        // SAFETY: the host synchronously writes at most cap bytes and
        // returns the initialized length, or usize::MAX on decoding failure.
        let n = unsafe {
            decode(
                self.0,
                input.as_ptr(),
                input.len(),
                last,
                out.as_mut_ptr(),
                cap,
            )
        };
        if n > cap {
            return None;
        }
        unsafe { out.set_len(n) };
        String::from_utf8(out).ok()
    }
}

impl Drop for HostDecoder {
    fn drop(&mut self) {
        // SAFETY: this stream uniquely owns the handle returned by open.
        unsafe { close(self.0) };
    }
}
