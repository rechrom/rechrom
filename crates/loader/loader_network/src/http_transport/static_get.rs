use crate::http_transport::http_transport_options::HTTPTransportOptions;
use crate::http_transport::{HTTPRequestData, HTTPResponseData, StartHTTPRequest};
use std::{io, thread, time::Duration};

pub type Response = HTTPResponseData;

// The static renderer's synchronous adapter waits for the package's
// nonblocking operation. It does not alter transport admission or retries.
pub fn GetResponse(url: &str, options: &HTTPTransportOptions) -> io::Result<Response> {
    let request = HTTPRequestData {
        method: "GET".to_owned(),
        url: url.to_owned(),
        ..HTTPRequestData::default()
    };
    let mut operation = StartHTTPRequest(&request, options)?;
    loop {
        if let Some(response) = operation.Poll()? {
            return Ok(response);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn Get(url: &str, options: &HTTPTransportOptions) -> io::Result<Vec<u8>> {
    Ok(GetResponse(url, options)?.body)
}
