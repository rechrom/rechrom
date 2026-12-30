//! Exercise the public decoder without the optional C++ reference fixtures.
use std::io;
use std::sync::Arc;
use web_font::{IWebFontEngine, WebFontDecoder};

struct Passthrough {
    original_buffer: usize,
}

impl IWebFontEngine for Passthrough {
    fn Decode(&self, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
        assert_eq!(bytes.as_ptr() as usize, self.original_buffer);
        Ok(bytes)
    }
}

#[test]
fn an_injected_decoder_receives_the_original_buffer_and_uses_shared_admission() {
    let bytes = include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf").to_vec();
    assert_eq!(
        WebFontDecoder::new(None)
            .Decode(bytes.clone())
            .unwrap_err()
            .kind(),
        io::ErrorKind::Unsupported
    );
    let expected = WebFontDecoder::default().Decode(bytes.clone()).unwrap();
    let decoder = WebFontDecoder::new(Some(Arc::new(Passthrough {
        original_buffer: bytes.as_ptr() as usize,
    })));
    assert_eq!(decoder.Decode(bytes).unwrap(), expected);
}

#[test]
fn empty_input_is_rejected_before_dispatch() {
    struct Unreachable;
    impl IWebFontEngine for Unreachable {
        fn Decode(&self, _: Vec<u8>) -> io::Result<Vec<u8>> {
            panic!("empty input reached the decoder");
        }
    }
    let decoder = WebFontDecoder::new(Some(Arc::new(Unreachable)));
    assert_eq!(
        decoder.Decode(Vec::new()).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}
