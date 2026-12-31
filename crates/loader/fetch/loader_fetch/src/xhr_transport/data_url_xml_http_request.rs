//! The data: URL loader of a frame's or worker's URLLoaderFactory bundle
//! (content/browser/data_url_loader_factory.cc:55-112): a data: request
//! never reaches the network transport; it completes at once with the
//! response net::DataURL::BuildResponse builds (net/base/data_url.cc:
//! 471-515), or with ERR_INVALID_URL (a network error) when the URL does not
//! parse.

use crate::xhr_transport::xml_http_request_transport::*;
use std::io;

/// The largest body a data: URL load decodes.
pub const MAX_DATA_URL_RESPONSE_BYTES: usize = 256 * 1024 * 1024;

/// Whether `url` is a data: URL (KURL::ProtocolIsData).
pub fn IsDataURL(url: &str) -> bool {
    url.get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
}

/// The response of a data: request (DataURLLoaderFactory::
/// CreateLoaderAndStart, data_url_loader_factory.cc:69-111): status 200
/// "OK", the Content-Type header, the MIME type essence and the decoded
/// body; the URL list is the request URL alone (a data: load never
/// redirects).
pub fn DataURLXMLHttpResponse(request: &XMLHttpRequestData) -> io::Result<XMLHttpResponseData> {
    let response = loader_network::BuildDataURLResponse(
        &request.url,
        &request.method,
        MAX_DATA_URL_RESPONSE_BYTES,
    )?;
    Ok(XMLHttpResponseData {
        expected_content_length: Some(response.body.len() as u64),
        headers: response.headers,
        status: 200,
        // HttpResponseHeaders::TryToCreateForDataURL: "HTTP/1.1 200 OK".
        status_text: "OK".to_owned(),
        final_url: request.url.clone(),
        url_list: vec![request.url.clone()],
        mime_type: response.mime_type,
        body: response.body,
        head: request.method == "HEAD",
        ..Default::default()
    })
}

/// A data: load: complete from its first `Poll`.
struct Operation {
    response: Option<XMLHttpResponseData>,
}

impl XMLHttpRequestOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
        Ok(self.response.take())
    }
}

/// DataURLLoaderFactory::CreateLoaderAndStart for `request`: an operation
/// already holding the response, or the parse failure.
pub fn StartDataURLXMLHttpRequest(
    request: &XMLHttpRequestData,
) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
    Ok(Box::new(Operation {
        response: Some(DataURLXMLHttpResponse(request)?),
    }))
}
