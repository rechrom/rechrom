#![cfg(not(target_family = "wasm"))]
use network_transport::*;
use std::{
    future::{poll_fn, Future},
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Check {
    seen: Arc<Mutex<Vec<Peer>>>,
    allow: bool,
}
impl PeerCheck for Check {
    fn check(&self, peer: Peer) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> {
        self.seen.lock().unwrap().push(peer);
        let allow = self.allow;
        Box::pin(async move {
            if allow {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        })
    }
}

#[tokio::test]
async fn reused_connection_is_checked_before_sending_bytes() {
    tokio::time::timeout(Duration::from_secs(5), async {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut buf = Vec::new();
            while !buf.ends_with(b"\r\n\r\n") {
                buf.push(socket.read_u8().await.unwrap())
            }
            assert!(buf.starts_with(b"GET /allowed HTTP/1.1"));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd")
                .await
                .unwrap();
            // A denied second hop must never send a request line.
            let mut byte = [0; 1];
            assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
        });
        let pool = platform_http::native::pool(
            rustls::RootCertStore::empty(),
            None,
            hyper_util::client::proxy::matcher::Matcher::builder().build(),
        )
        .unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let start = |path: &str, allow: bool| {
            let mut request = http::Request::builder()
                .uri(format!("http://{address}/{path}"))
                .body(WireBytes::new())
                .unwrap();
            request.extensions_mut().insert(CheckPeer(Arc::new(Check {
                seen: seen.clone(),
                allow,
            })));
            pool.start(request).unwrap()
        };
        let mut first = start("allowed", true);
        let head = poll_fn(|cx| first.poll_headers(cx)).await.unwrap();
        assert!(head.extensions().get::<SendStart>().is_some());
        assert_eq!(head.extensions().get::<Peer>().unwrap().peer, address);
        let mut body = Vec::new();
        while let Some(bytes) = poll_fn(|cx| first.poll_read(cx, 2)).await.unwrap() {
            assert!(bytes.len() <= 2);
            body.extend(bytes);
        }
        assert_eq!(body, b"abcd");
        drop(first);
        let mut second = start("denied", false);
        let denied = poll_fn(|cx| second.poll_headers(cx)).await.unwrap_err();
        assert!(!is_transient(&denied));
        drop(second);
        drop(pool);
        task.await.unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen
            .iter()
            .all(|p| p.peer == address && p.transport == Route::Direct));
    })
    .await
    .expect("connection test timed out");
}
