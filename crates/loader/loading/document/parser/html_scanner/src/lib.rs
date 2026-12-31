//! Incremental HTML scans. Each scan keeps its own input and token state.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod charset;
pub mod diagnostics;
pub mod preload;

use std::io;

pub fn html_text_decoder(label: &str) -> io::Result<parser_contracts::text_decoder::TextDecoder> {
    parser_contracts::text_decoder::TextDecoder::new_html(label, || {
        let mut meta = charset::HTMLMetaCharsetParser::new();
        Box::new(move |input| meta.CheckForMetaCharset(input))
    })
}
