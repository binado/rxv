//! [`AsyncArxiv::download`] against a mock arXiv server.

use std::future::Future;
use std::time::Duration;

use rxv_core::testing::{MockServer, Reply};
use rxv_core::{Artifact, ArxivId, AsyncArxiv, Error};

const PDF: &[u8] = b"%PDF-1.5\n\x00\xff binary";

fn id() -> ArxivId {
    "1706.03762".parse().unwrap()
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn download(reply: Reply, artifact: Artifact, limit: usize) -> Result<Vec<u8>, Error> {
    let path = match artifact {
        Artifact::Pdf => "/pdf/1706.03762",
        Artifact::Source => "/src/1706.03762",
    };
    let server = MockServer::start(vec![(path.into(), reply)]);
    let client = AsyncArxiv::with_base_url(&server.url).unwrap();
    let result = block_on(client.download(&id(), artifact, limit));
    for request in server.requests() {
        assert_eq!(request.header("accept-encoding"), Some("identity"));
        assert!(request.header("user-agent").unwrap().starts_with("rxv/"));
    }
    result
}

fn pdf(body: &[u8]) -> Reply {
    Reply::bytes(200, "application/pdf", body.into())
}

#[test]
fn returns_the_bytes_up_to_the_limit() {
    let body = download(pdf(PDF), Artifact::Pdf, PDF.len()).unwrap();
    assert_eq!(body, PDF);
}

#[test]
fn refuses_a_body_over_the_limit() {
    let limit = PDF.len() - 1;
    let result = download(pdf(PDF), Artifact::Pdf, limit);
    assert!(matches!(result, Err(Error::TooLarge(n)) if n == limit));
}

#[test]
fn enforces_the_limit_without_an_announced_length() {
    use std::io::{BufRead, BufReader, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut line = String::new();
        while line != "\r\n" {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n%PDF-too long")
            .unwrap();
    });
    let client = AsyncArxiv::with_base_url(&url).unwrap();
    let result = block_on(client.download(&id(), Artifact::Pdf, 8));
    server.join().unwrap();
    assert!(matches!(result, Err(Error::TooLarge(8))), "{result:?}");
}

#[test]
fn reports_a_missing_artifact_by_kind() {
    for status in [404, 410] {
        let reply = Reply::status(status, "gone");
        let result = download(reply.clone(), Artifact::Pdf, 100);
        assert!(matches!(result, Err(Error::NotFound(_))));
        let result = download(reply, Artifact::Source, 100);
        assert!(matches!(result, Err(Error::NoSource(_))));
    }
}

#[test]
fn reports_other_statuses() {
    for status in [206, 500, 503] {
        let result = download(Reply::status(status, "no"), Artifact::Pdf, 100);
        assert!(matches!(result, Err(Error::Http(n)) if n == status));
    }
}

#[test]
fn reports_when_arxiv_asks_to_slow_down() {
    for (reply, expected) in [
        (Reply::status(429, "slow down"), (429, None)),
        (
            Reply::status(429, "slow down").header("Retry-After", "60"),
            (429, Some(Duration::from_secs(60))),
        ),
        (
            Reply::status(503, "busy").header("Retry-After", "5"),
            (503, Some(Duration::from_secs(5))),
        ),
    ] {
        let result = download(reply, Artifact::Pdf, 100);
        assert!(
            matches!(result, Err(Error::Throttled { status, retry_after })
                if (status, retry_after) == expected),
            "{result:?}"
        );
    }
}

#[test]
fn refuses_a_successful_response_in_the_wrong_format() {
    for artifact in [Artifact::Pdf, Artifact::Source] {
        for body in [&b"<html>PDF is being generated</html>"[..], b""] {
            let reply = Reply::bytes(200, "text/html", body.into());
            let result = download(reply, artifact, 100);
            assert!(
                matches!(&result, Err(Error::UnexpectedContent { content_type, .. })
                    if content_type.as_deref() == Some("text/html")),
                "{result:?}"
            );
        }
    }
}

#[test]
fn follows_redirects_only_where_allowed() {
    let redirect = |to: &str| Reply::status(302, "").header("Location", to);
    let server = MockServer::start(vec![
        ("/pdf/1706.03762".into(), redirect("/moved")),
        ("/moved".into(), pdf(PDF)),
        (
            "/src/1706.03762".into(),
            redirect("http://example.invalid/captcha"),
        ),
    ]);
    let client = AsyncArxiv::with_base_url(&server.url).unwrap();
    let body = block_on(client.download(&id(), Artifact::Pdf, 100)).unwrap();
    assert_eq!(body, PDF);
    let result = block_on(client.download(&id(), Artifact::Source, 100));
    assert!(matches!(result, Err(Error::Network(_))), "{result:?}");
}
