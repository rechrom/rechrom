use loader_network::http_transport::{HTTPTransportOptions, NetworkTransport};

pub fn options() -> HTTPTransportOptions {
    HTTPTransportOptions {
        backend: NetworkTransport::pooled(std::sync::Arc::new(platform_http::Sockets)),
        ..Default::default()
    }
}
