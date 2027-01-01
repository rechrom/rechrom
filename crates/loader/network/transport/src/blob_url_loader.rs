// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! storage/browser/blob/blob_url_loader_factory.cc:53-86. The frame supplies
//! the URL store for this document. No origin or partition state is global.
use crate::metadata::{invalid, ParseContentType};
use crate::ready::ReadyURLLoad;
use crate::{URLLoadOperation, URLLoader, URLRequest, URLResponse};
use std::{io, ops::Range, sync::Arc};

/// A lease on the Blob's existing backing, independent of future revocation.
pub struct BlobURLData {
    pub bytes: Arc<[u8]>,
    pub content_type: String,
}

pub struct BlobURLLoaderFactory {
    resolve: Box<dyn Fn(&str) -> Option<BlobURLData>>,
}

impl BlobURLLoaderFactory {
    pub fn new(resolve: impl Fn(&str) -> Option<BlobURLData> + 'static) -> Self {
        Self {
            resolve: Box::new(resolve),
        }
    }
}

impl URLLoader for BlobURLLoaderFactory {
    // BlobURLLoader::Start + HeadersCompleted (blob_url_loader.cc:119-170,
    // 198-210,231-247). Resolve when the transfer starts, before returning
    // to script. The response still follows the regular loader lifecycle.
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        let blob = (self.resolve)(&request.url)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "net::ERR_FILE_NOT_FOUND"))?;
        if request.method != "GET" {
            return Err(invalid("net::ERR_METHOD_NOT_SUPPORTED"));
        }
        let size = blob.bytes.len();
        let mut response = URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            ..URLResponse::default()
        };
        // BlobURLLoader::GenerateHeaders (blob_url_loader.cc:45-81).
        let range = request
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("range"))
            .map(|(_, value)| BlobRange(value, size))
            .transpose()?
            .flatten();
        let part = if let Some(range) = range {
            response.status_code = 206;
            response.headers.push((
                "Content-Range".into(),
                format!("bytes {}-{}/{}", range.start, range.end as i64 - 1, size),
            ));
            range
        } else {
            0..size
        };
        response
            .headers
            .push(("Content-Length".into(), part.len().to_string()));
        ParseContentType(
            &blob.content_type,
            &mut response.mime_type,
            &mut response.text_encoding,
        );
        if response.mime_type.is_empty() {
            response.mime_type = "text/plain".into();
        }
        response
            .headers
            .push(("Content-Type".into(), blob.content_type));
        response.expected_content_length = Some(part.len() as u64);
        response.encoded_body_length = response.expected_content_length;
        response.body = blob.bytes[part].to_vec();
        Ok(Box::new(ReadyURLLoad {
            response: Some(response),
        }))
    }
}

// HttpUtil::ParseRangeHeader (net/http/http_util.cc:165-231) and
// HttpByteRange::IsValid / ComputeBounds (http_byte_range.cc:59-112).
// The pinned storage/browser/blob/features.cc disables the strict
// kBlobURLFetchRangeHeaderValidation path. A syntax error selects the
// entire blob. A valid multiple range or unsatisfiable range fails.
fn BlobRange(value: &str, size: usize) -> io::Result<Option<Range<usize>>> {
    let unsatisfiable = || invalid("net::ERR_REQUEST_RANGE_NOT_SATISFIABLE");
    let Some((unit, values)) = value.split_once('=') else {
        return Ok(None);
    };
    let space = [' ', '\t'];
    if !unit.trim_matches(space).eq_ignore_ascii_case("bytes") {
        return Ok(None);
    }
    let size = size as i64;
    let mut ranges = 0;
    let mut bounds = None;
    for item in values
        .split(',')
        .map(|s| s.trim_matches(space))
        .filter(|s| !s.is_empty())
    {
        let Some((first, last)) = item.split_once('-') else {
            return Ok(None);
        };
        let first = first.trim_matches(space);
        let last = last.trim_matches(space);
        ranges += 1;
        if first.is_empty() {
            let Some(suffix) = last.parse::<i64>().ok().filter(|n| *n > 0) else {
                return Ok(None);
            };
            bounds = Some((size - suffix.min(size)) as usize..size as usize);
        } else {
            let Ok(start) = first.parse::<i64>() else {
                return Ok(None);
            };
            let end = if last.is_empty() {
                -1
            } else {
                let Ok(end) = last.parse::<i64>() else {
                    return Ok(None);
                };
                end
            };
            if start < 0 || (end != -1 && end < start) {
                return Ok(None);
            }
            let limit = if end == -1 {
                size
            } else {
                end.min(size - 1) + 1
            };
            bounds = (start < size).then_some(start as usize..limit as usize);
        }
    }
    match ranges {
        0 => Ok(None),
        1 => bounds.map(Some).ok_or_else(unsatisfiable),
        _ => Err(unsatisfiable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_loader_resolves_at_start_and_serves_the_requested_slice() {
        let alive = std::rc::Rc::new(std::cell::Cell::new(true));
        let mapped = alive.clone();
        let mut loader = BlobURLLoaderFactory::new(move |_| {
            mapped.get().then(|| BlobURLData {
                bytes: Arc::from(&b"hello"[..]),
                content_type: "text/plain;charset=utf-8".into(),
            })
        });
        let request = URLRequest {
            url: "blob:https://example.test/id#part".into(),
            headers: vec![("Range".into(), "bytes = 1 - 3".into())],
            ..URLRequest::default()
        };
        let mut operation = loader.Load(&request).unwrap();
        alive.set(false);
        assert!(loader.Load(&request).is_err());
        let response = operation.Poll().unwrap().unwrap();
        assert_eq!(response.status_code, 206);
        assert_eq!(response.mime_type, "text/plain");
        assert_eq!(response.body, b"ell");
        assert!(response
            .headers
            .contains(&("Content-Range".into(), "bytes 1-3/5".into())));
    }

    #[test]
    fn blob_range_distinguishes_parse_errors_from_unsatisfiable_ranges() {
        assert_eq!(BlobRange("bytes=-2", 5).unwrap(), Some(3..5));
        assert_eq!(BlobRange("bytes=2-", 5).unwrap(), Some(2..5));
        assert_eq!(BlobRange(" Bytes = 0 - 9 ", 5).unwrap(), Some(0..5));
        for malformed in [
            "bytes=-0",
            "bytes=3-2",
            "items=0-1",
            "bytes=0-1,invalid",
            "bytes=3-99999999999999999999999",
        ] {
            assert_eq!(BlobRange(malformed, 5).unwrap(), None);
        }
        assert!(BlobRange("bytes=7-", 5).is_err());
        assert!(BlobRange("bytes=0-1,3-4", 5).is_err());
    }
}
