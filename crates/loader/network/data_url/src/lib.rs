//! data: URL payload decoding; no document or resource scheduling.
#![allow(non_snake_case)]
use std::io;
use url_loader::{URLRequest, URLResponse};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

// cpp: resource_loader/default_resource_loader.cc:137-176
fn DecodeBase64Data(input: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    let value_of = |value: u8| -> i32 {
        match value {
            b'A'..=b'Z' => i32::from(value - b'A'),
            b'a'..=b'z' => i32::from(value - b'a') + 26,
            b'0'..=b'9' => i32::from(value - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => -1,
        }
    };
    let mut output = Vec::with_capacity(limit.min(input.len().saturating_mul(3) / 4));
    let mut accumulator = 0_u32;
    let mut bits = 0_u32;
    let mut padding = false;
    for &character in input {
        if character.is_ascii_whitespace() {
            continue;
        }
        if character == b'=' {
            padding = true;
            continue;
        }
        if padding {
            return Err(invalid("invalid base64 padding in data URL"));
        }
        let value = value_of(character);
        if value < 0 {
            return Err(invalid("invalid base64 character in data URL"));
        }
        accumulator = (accumulator << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if output.len() == limit {
                return Err(invalid("URL response exceeds configured size limit"));
            }
            output.push((accumulator >> bits) as u8);
            accumulator &= (1_u32 << bits) - 1;
        }
    }
    if bits >= 6 || accumulator != 0 {
        return Err(invalid("invalid base64 data URL"));
    }
    Ok(output)
}

/// A data: URL served as static data, without a URL loader:
/// ResourceFetcher::CreateResourceForStaticData parses it with
/// network_utils::ParseDataURL (platform/loader/fetch/resource_fetcher.cc:
/// 1020-1118). Returns the body and its MIME type.
pub fn DecodeStaticDataURL(url: &str, limit: usize) -> io::Result<(Vec<u8>, String)> {
    let request = URLRequest {
        url: url.to_owned(),
        ..Default::default()
    };
    let response = DecodeDataURL(&request, limit)?;
    Ok((response.body, response.mime_type))
}

/// A parsed data: URL (net::DataURL::Parse, net/base/data_url.cc): the
/// lower-case MIME type essence, the charset as written (empty when the URL
/// names none and the default does not apply) and the decoded body.
struct ParsedDataURL {
    mime_type: String,
    charset: String,
    body: Vec<u8>,
}

/// The charset parameter of data: URL metadata (ParseCharsetParameter,
/// net/base/data_url.cc:60-114): the first valid token value, unquoted,
/// case kept.
fn CharsetParameter(parameters: &str) -> String {
    for parameter in parameters.split(';') {
        let Some((name, value)) = parameter.split_once('=') else {
            continue;
        };
        if !name.trim_ascii().eq_ignore_ascii_case("charset") {
            continue;
        }
        let mut value = value.trim();
        if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
            value = &value[1..value.len() - 1];
        }
        if !value.is_empty() {
            return value.to_owned();
        }
    }
    String::new()
}

// cpp: resource_loader/default_resource_loader.cc:178-224
// net/base/data_url.cc:240-266 (the text/plain and US-ASCII defaults).
fn ParseDataURL(url: &str, limit: usize) -> io::Result<ParsedDataURL> {
    let url = url
        .strip_prefix("data:")
        .ok_or_else(|| invalid("not a data URL"))?;
    // DataURL::Parse (net/base/data_url.cc:323-338) reads GURL::
    // GetContentPiece (url/gurl.cc:452-458). Exclude the fragment before
    // percent decoding so a payload's %23 remains a data byte.
    let url = url.split_once('#').map_or(url, |(content, _)| content);
    let comma = url
        .find(',')
        .ok_or_else(|| invalid("data URL has no payload separator"))?;
    let mut metadata = url[..comma].to_owned();
    let mut base64 = false;
    let mut token_begin = 0;
    while token_begin <= metadata.len() {
        let token_end = metadata[token_begin..].find(';').map(|n| token_begin + n);
        let token = metadata[token_begin..token_end.unwrap_or(metadata.len())].trim_ascii();
        if token.eq_ignore_ascii_case("base64") {
            base64 = true;
            let erase_start = if token_begin == 0 { 0 } else { token_begin - 1 };
            let erase_length = token.len() + usize::from(token_begin != 0);
            metadata.replace_range(
                erase_start..(erase_start + erase_length).min(metadata.len()),
                "",
            );
            break;
        }
        let Some(end) = token_end else {
            break;
        };
        token_begin = end + 1;
    }
    let (main, parameters) = metadata.split_once(';').unwrap_or((metadata.as_str(), ""));
    let main = main.trim_ascii().to_ascii_lowercase();
    let (mime_type, charset) = if main.is_empty() {
        // "data:," and "data:;charset=x,": text/plain, US-ASCII unless a
        // parameter was given (data_url.cc:241-251).
        let charset = CharsetParameter(parameters);
        let charset = if charset.is_empty() && parameters.trim_ascii().is_empty() {
            "US-ASCII".to_owned()
        } else {
            charset
        };
        ("text/plain".to_owned(), charset)
    } else if main.split_once('/').is_none_or(|(kind, subtype)| {
        kind.is_empty() || subtype.is_empty() || subtype.contains('/')
    }) {
        // An invalid media type falls back to text/plain;charset=US-ASCII
        // (data_url.cc:252-266).
        ("text/plain".to_owned(), "US-ASCII".to_owned())
    } else {
        (main, CharsetParameter(parameters))
    };
    let encoded =
        percent_encoding::percent_decode(&url.as_bytes()[comma + 1..]).collect::<Vec<_>>();
    let body = if base64 {
        DecodeBase64Data(&encoded, limit)?
    } else {
        if encoded.len() > limit {
            return Err(invalid("URL response exceeds configured size limit"));
        }
        encoded
    };
    Ok(ParsedDataURL {
        mime_type,
        charset,
        body,
    })
}

pub fn DecodeDataURL(request: &URLRequest, limit: usize) -> io::Result<URLResponse> {
    let parsed = ParseDataURL(&request.url, limit)?;
    let text_encoding = if parsed.charset.is_empty() {
        "us-ascii".to_owned()
    } else {
        parsed.charset.to_ascii_lowercase()
    };
    Ok(URLResponse {
        final_url: request.url.clone(),
        status_code: 200,
        mime_type: parsed.mime_type,
        text_encoding,
        body: parsed.body,
        ..URLResponse::default()
    })
}

/// The response the data: URL loader serves (content/browser/
/// data_url_loader_factory.cc:55-112 over net::DataURL::BuildResponse,
/// net/base/data_url.cc:471-515): "HTTP/1.1 200 OK" with the Content-Type
/// `mime_type[;charset=charset]`, the decoded body (empty for HEAD), the
/// MIME type essence and the charset.
pub struct DataURLResponse {
    pub mime_type: String,
    pub charset: String,
    /// The response header list (HttpResponseHeaders::TryToCreateForDataURL:
    /// the Content-Type alone).
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// net::DataURL::BuildResponse (net/base/data_url.cc:471-515): an invalid
/// data: URL is ERR_INVALID_URL (a network error for the loader's client).
pub fn BuildDataURLResponse(url: &str, method: &str, limit: usize) -> io::Result<DataURLResponse> {
    let parsed = ParseDataURL(url, limit)?;
    let mut content_type = parsed.mime_type.clone();
    if !parsed.charset.is_empty() {
        content_type.push_str(";charset=");
        content_type.push_str(&parsed.charset);
    }
    let body = if method.eq_ignore_ascii_case("HEAD") {
        Vec::new()
    } else {
        parsed.body
    };
    Ok(DataURLResponse {
        mime_type: parsed.mime_type,
        charset: parsed.charset,
        headers: vec![("Content-Type".to_owned(), content_type)],
        body,
    })
}
