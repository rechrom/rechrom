//! Exercise private scheduler lanes with custom test roots.
use crate::{
    request::{runtime, transfer, Admission, Scheduler},
    HTTPRequestData, HTTPRequestPriority, HTTPTransportOptions,
};
use base64::Engine;
use bytes::Bytes;
use hyper_util::client::proxy::matcher::Matcher;
use platform_http::native::{pool as build_client_with_proxy, root_certificates};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::{
    io,
    sync::{atomic::Ordering, Arc},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsAcceptor;

struct CertificateFile(PathBuf);

impl CertificateFile {
    fn new(contents: &[u8]) -> Self {
        static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "rechrom-ca-{}-{}.pem",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }

    fn fixture() -> Self {
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(include_bytes!("../tests/fixtures/ca.der"));
        Self::new(
            format!("-----BEGIN CERTIFICATE-----\n{encoded}\n-----END CERTIFICATE-----\n")
                .as_bytes(),
        )
    }
}

impl Drop for CertificateFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn configured_ca_file_preserves_public_roots() {
    let file = CertificateFile::fixture();
    let defaults = root_certificates(None).unwrap();
    let configured = root_certificates(Some(&file.0)).unwrap();
    assert_eq!(defaults.len(), webpki_roots::TLS_SERVER_ROOTS.len());
    assert_eq!(configured.len(), defaults.len() + 1);
    assert_eq!(configured.roots[..defaults.len()], defaults.roots);
}

#[test]
fn configured_ca_file_reports_missing_empty_and_invalid_files() {
    let missing = CertificateFile::new(b"");
    std::fs::remove_file(&missing.0).unwrap();
    assert!(root_certificates(Some(&missing.0))
        .unwrap_err()
        .to_string()
        .contains("SSL_CERT_FILE could not be read"));

    for contents in [
        b"".as_slice(),
        b"not a certificate".as_slice(),
        b"-----BEGIN CERTIFICATE-----\n!invalid-base64!\n-----END CERTIFICATE-----\n".as_slice(),
        b"-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n".as_slice(),
    ] {
        let file = CertificateFile::new(contents);
        let error = root_certificates(Some(&file.0)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("SSL_CERT_FILE"));
    }
}

// Public, locally generated fixture key; never used outside these tests.
fn server() -> (String, tokio::task::JoinHandle<bool>) {
    let certificate = rustls::pki_types::CertificateDer::from(
        include_bytes!("../tests/fixtures/server.der").to_vec(),
    );
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(
        include_bytes!("../tests/fixtures/server-key.der").to_vec(),
    );
    let config =
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key.into())
            .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("https://{}/tls", listener.local_addr().unwrap());
    let handle = runtime().unwrap().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let Ok(mut stream) = TlsAcceptor::from(Arc::new(config)).accept(stream).await else {
            return false;
        };
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            let byte = stream.read_u8().await.unwrap();
            headers.push(byte);
        }
        assert!(headers.starts_with(b"GET /tls HTTP/1.1\r\n"));
        assert!(!String::from_utf8_lossy(&headers)
            .to_ascii_lowercase()
            .contains("proxy-authorization:"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecure")
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        true
    });
    (url, handle)
}

fn fixture_roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(
            include_bytes!("../tests/fixtures/ca.der").to_vec(),
        ))
        .unwrap();
    roots
}

fn scheduler_with_proxy(proxy: Matcher) -> Scheduler {
    Scheduler {
        options: HTTPTransportOptions {
            max_retries: 0,
            ..Default::default()
        },
        admission: Admission::new(1),
        client: build_client_with_proxy(fixture_roots(), Some(Duration::from_secs(2)), proxy)
            .unwrap(),
        priority_clients: Vec::new(),
        critical_clients: Vec::new(),
    }
}

#[test]
fn very_high_admission_survives_saturated_module_and_ordinary_pools() {
    let scheduler = Scheduler::new(
        HTTPTransportOptions {
            max_parallel_requests: 4,
            ..Default::default()
        },
        &platform_http::native::Sockets,
    )
    .unwrap();
    runtime().unwrap().block_on(async {
        // max=4 partitions into two ordinary, one High and one VeryHigh
        // permit. Saturating the first two classes must not make a
        // parser/render-blocking stylesheet wait behind them.
        let _ordinary_1 = scheduler
            .acquire_slot(HTTPRequestPriority::Normal)
            .await
            .unwrap();
        let _ordinary_2 = scheduler
            .acquire_slot(HTTPRequestPriority::Normal)
            .await
            .unwrap();
        let _module = scheduler
            .acquire_slot(HTTPRequestPriority::High)
            .await
            .unwrap();
        let _critical = tokio::time::timeout(
            Duration::from_millis(50),
            scheduler.acquire_slot(HTTPRequestPriority::VeryHigh),
        )
        .await
        .expect("VeryHigh admission must retain its own capacity")
        .unwrap();
    });
}

#[test]
fn concurrent_high_admissions_use_distinct_connection_lanes() {
    let scheduler = Scheduler::new(
        HTTPTransportOptions {
            max_parallel_requests: 8,
            ..Default::default()
        },
        &platform_http::native::Sockets,
    )
    .unwrap();
    runtime().unwrap().block_on(async {
        let first = scheduler
            .acquire_slot(HTTPRequestPriority::High)
            .await
            .unwrap();
        let second = scheduler
            .acquire_slot(HTTPRequestPriority::High)
            .await
            .unwrap();
        let first_client = scheduler.client_for_slot(&first);
        let second_client = scheduler.client_for_slot(&second);
        assert!(!Arc::ptr_eq(first_client, second_client));

        drop(second);
        let replacement = scheduler
            .acquire_slot(HTTPRequestPriority::High)
            .await
            .unwrap();
        assert!(Arc::ptr_eq(
            scheduler.client_for_slot(&replacement),
            second_client
        ));
        assert!(!Arc::ptr_eq(
            scheduler.client_for_slot(&replacement),
            first_client
        ));
    });
}

async fn read_headers(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> String {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        bytes.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(bytes).unwrap()
}

#[test]
fn http_proxy_uses_absolute_target_and_no_proxy_bypasses_it() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://user:pass@{}", listener.local_addr().unwrap());
    let task = runtime().unwrap().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        let headers = read_headers(&mut stream).await;
        assert!(headers.starts_with("GET http://origin.invalid/path?q=1 HTTP/1.1\r\n"));
        assert!(headers
            .to_ascii_lowercase()
            .contains("proxy-authorization: basic dxnlcjpwyxnz\r\n"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nproxy")
            .await
            .unwrap();
    });
    let scheduler = scheduler_with_proxy(Matcher::builder().all(&proxy).build());
    let result = runtime()
        .unwrap()
        .block_on(transfer(
            &HTTPRequestData {
                method: "GET".into(),
                url: "http://origin.invalid/path?q=1".into(),
                ..Default::default()
            },
            &scheduler,
        ))
        .unwrap();
    assert_eq!(result.body, b"proxy");
    runtime().unwrap().block_on(task).unwrap();
    let (url, task) = server();
    let scheduler = scheduler_with_proxy(
        Matcher::builder()
            .all("http://127.0.0.1:1")
            .no("127.0.0.0/8")
            .build(),
    );
    assert_eq!(
        runtime()
            .unwrap()
            .block_on(transfer(
                &HTTPRequestData {
                    method: "GET".into(),
                    url,
                    ..Default::default()
                },
                &scheduler
            ))
            .unwrap()
            .body,
        b"secure"
    );
    assert!(runtime().unwrap().block_on(task).unwrap());
}

#[test]
fn https_connect_proxy_keeps_credentials_out_of_origin_request() {
    let (url, origin) = server();
    let destination: http::Uri = url.parse().unwrap();
    let address = format!(
        "{}:{}",
        destination.host().unwrap(),
        destination.port_u16().unwrap()
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://user:pass@{}", listener.local_addr().unwrap());
    let task = runtime().unwrap().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        let headers = read_headers(&mut stream).await;
        assert!(headers.starts_with(&format!("CONNECT {address} HTTP/1.1\r\n")));
        assert!(headers
            .to_ascii_lowercase()
            .contains("proxy-authorization: basic dxnlcjpwyxnz\r\n"));
        let mut upstream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await
            .unwrap();
        let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
    });
    let scheduler = scheduler_with_proxy(Matcher::builder().all(&proxy).build());
    let result = runtime()
        .unwrap()
        .block_on(transfer(
            &HTTPRequestData {
                method: "GET".into(),
                url,
                ..Default::default()
            },
            &scheduler,
        ))
        .unwrap();
    assert_eq!(result.body, b"secure");
    assert!(runtime().unwrap().block_on(origin).unwrap());
    runtime().unwrap().block_on(task).unwrap();
}

#[test]
fn socks5h_proxy_resolves_origin_remotely_and_authenticates() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("socks5h://user:pass@{}", listener.local_addr().unwrap());
    let task = runtime().unwrap().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut greeting = [0; 3];
        stream.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [5, 1, 2]);
        stream.write_all(&[5, 2]).await.unwrap();
        let mut auth = [0; 11];
        stream.read_exact(&mut auth).await.unwrap();
        assert_eq!(&auth, b"\x01\x04user\x04pass");
        stream.write_all(&[1, 0]).await.unwrap();
        let mut head = [0; 5];
        stream.read_exact(&mut head).await.unwrap();
        assert_eq!(&head[..4], &[5, 1, 0, 3]);
        let mut host = vec![0; usize::from(head[4])];
        stream.read_exact(&mut host).await.unwrap();
        assert_eq!(host, b"origin.invalid");
        assert_eq!(stream.read_u16().await.unwrap(), 80);
        stream
            .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
            .await
            .unwrap();
        let headers = read_headers(&mut stream).await;
        assert!(headers.starts_with("GET /path HTTP/1.1\r\n"));
        assert!(!headers
            .to_ascii_lowercase()
            .contains("proxy-authorization:"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nsocks")
            .await
            .unwrap();
    });
    let scheduler = scheduler_with_proxy(Matcher::builder().all(&proxy).build());
    let result = runtime()
        .unwrap()
        .block_on(transfer(
            &HTTPRequestData {
                method: "GET".into(),
                url: "http://origin.invalid/path".into(),
                ..Default::default()
            },
            &scheduler,
        ))
        .unwrap();
    assert_eq!(result.body, b"socks");
    runtime().unwrap().block_on(task).unwrap();
}

#[test]
fn http2_tls_negotiation_accepts_chromium_sized_headers_and_multiplexes() {
    let cert = rustls::pki_types::CertificateDer::from(
        include_bytes!("../tests/fixtures/server.der").to_vec(),
    );
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(
        include_bytes!("../tests/fixtures/server-key.der").to_vec(),
    );
    let mut config =
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("https://{}/h2", listener.local_addr().unwrap());
    let task = runtime().unwrap().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let stream = TlsAcceptor::from(Arc::new(config))
            .accept(stream)
            .await
            .unwrap();
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
        let mut connection = h2::server::handshake(stream).await.unwrap();
        let mut responders = Vec::new();
        for _ in 0..2 {
            let (request, responder) = connection.accept().await.unwrap().unwrap();
            assert_eq!(request.uri().path(), "/h2");
            responders.push(responder);
        }
        for mut responder in responders {
            // Larger than Hyper's 16 KiB default and representative of
            // policy/reporting response headers emitted by large sites.
            let response = http::Response::builder()
                .status(200)
                .header("x-large-policy", "x".repeat(24 * 1024))
                .body(())
                .unwrap();
            responder
                .send_response(response, false)
                .unwrap()
                .send_data(Bytes::from_static(b"http2"), true)
                .unwrap();
        }
        // Drive the connection until the client has consumed both responses.
        tokio::time::timeout(Duration::from_secs(1), async {
            while connection.accept().await.is_some() {}
        })
        .await
        .ok();
    });
    // The server waits for both streams before sending either response.
    let mut scheduler = scheduler_with_proxy(Matcher::builder().build());
    scheduler.admission = Admission::new(2);
    let request = HTTPRequestData {
        method: "GET".into(),
        url,
        ..Default::default()
    };
    let (first, second) = runtime().unwrap().block_on(async {
        tokio::join!(
            transfer(&request, &scheduler),
            transfer(&request, &scheduler)
        )
    });
    assert_eq!(first.unwrap().body, b"http2");
    assert_eq!(second.unwrap().body, b"http2");
    runtime().unwrap().block_on(task).unwrap();
}

#[test]
fn connect_timeout_bounds_proxy_tls_handshake() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let task = runtime().unwrap().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        read_headers(&mut stream).await;
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await
            .unwrap();
        // A proxy accepts CONNECT but never completes the origin TLS handshake.
        tokio::time::sleep(Duration::from_millis(200)).await;
    });
    let mut scheduler = scheduler_with_proxy(Matcher::builder().all(&proxy).build());
    scheduler.client = build_client_with_proxy(
        fixture_roots(),
        Some(Duration::from_millis(60)),
        Matcher::builder().all(&proxy).build(),
    )
    .unwrap();
    let error = runtime()
        .unwrap()
        .block_on(transfer(
            &HTTPRequestData {
                method: "GET".into(),
                url: "https://origin.invalid/".into(),
                ..Default::default()
            },
            &scheduler,
        ))
        .unwrap_err();
    assert!(
        error.message.contains("HTTP connect timeout"),
        "{}",
        error.message
    );
    runtime().unwrap().block_on(task).unwrap();
}

#[test]
fn rustcrypto_https_accepts_trusted_certificate_and_rejects_untrusted_certificate() {
    let (url, server_task) = server();
    let file = CertificateFile::fixture();
    let roots = root_certificates(Some(&file.0)).unwrap();
    let scheduler = Scheduler {
        options: HTTPTransportOptions {
            max_retries: 0,
            ..Default::default()
        },
        admission: Admission::new(1),
        client: build_client_with_proxy(roots, Some(Duration::from_secs(2)), Matcher::from_env())
            .unwrap(),
        priority_clients: Vec::new(),
        critical_clients: Vec::new(),
    };
    let result = runtime()
        .unwrap()
        .block_on(transfer(
            &HTTPRequestData {
                method: "GET".into(),
                url,
                ..Default::default()
            },
            &scheduler,
        ))
        .unwrap();
    assert_eq!(result.body, b"secure");
    assert!(runtime().unwrap().block_on(server_task).unwrap());
    let (url, server_task) = server();
    let scheduler = Scheduler::new(
        HTTPTransportOptions {
            max_retries: 0,
            ..Default::default()
        },
        &platform_http::native::Sockets,
    )
    .unwrap();
    let error = runtime()
        .unwrap()
        .block_on(transfer(
            &HTTPRequestData {
                method: "GET".into(),
                url,
                ..Default::default()
            },
            &scheduler,
        ))
        .unwrap_err();
    assert!(
        error.message.contains("UnknownIssuer") || error.message.contains("unknown issuer"),
        "{}",
        error.message
    );
    assert!(!error.retryable);
    assert!(!runtime().unwrap().block_on(server_task).unwrap());
}
