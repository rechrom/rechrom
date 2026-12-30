use loader_network::URLResponse;
use std::io;

/// Whole text subresources share the document decoder's label and BOM policy.
pub fn DecodeText(response: &URLResponse) -> io::Result<String> {
    html_parser::DecodeTextResource(&response.text_encoding, &response.body)
}
