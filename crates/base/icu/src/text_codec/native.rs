use super::{TextCodec, TextCodecProvider, TextEncoding};
use encoding_rs::{CoderResult, Decoder, DecoderResult};

pub(super) struct NativeTextCodecProvider;
struct NativeDecoder {
    codec: Decoder,
    fatal: bool,
}

impl TextCodecProvider for NativeTextCodecProvider {
    fn open(&self, encoding: TextEncoding, fatal: bool) -> Option<Box<dyn TextCodec>> {
        Some(Box::new(NativeDecoder {
            codec: encoding.0.new_decoder_without_bom_handling(),
            fatal,
        }))
    }
}

impl TextCodec for NativeDecoder {
    fn decode(&mut self, input: &[u8], last: bool) -> Option<String> {
        let codec = &mut self.codec;
        let fatal = self.fatal;
        let mut out = String::new();
        let mut read = 0;
        loop {
            let needed = if fatal {
                codec.max_utf8_buffer_length_without_replacement(input.len() - read)
            } else {
                codec.max_utf8_buffer_length(input.len() - read)
            }
            .unwrap_or(input.len() - read + 16);
            out.reserve(needed.max(16));
            if fatal {
                let (result, consumed) =
                    codec.decode_to_string_without_replacement(&input[read..], &mut out, last);
                read += consumed;
                match result {
                    DecoderResult::InputEmpty => return Some(out),
                    DecoderResult::Malformed(..) => return None,
                    DecoderResult::OutputFull => continue,
                }
            } else {
                let (result, consumed, _) = codec.decode_to_string(&input[read..], &mut out, last);
                read += consumed;
                match result {
                    CoderResult::InputEmpty => return Some(out),
                    CoderResult::OutputFull => continue,
                }
            }
        }
    }
}
