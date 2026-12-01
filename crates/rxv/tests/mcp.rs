//! The MCP endpoint of `rxv serve` against a mock arXiv server.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rxv_core::testing::{MockServer, Reply};
use serde_json::{Value, json};

const MALDACENA: &str = include_str!("../../rxv-core/tests/fixtures/maldacena.xml");

/// A running `rxv serve`, killed when dropped.
struct Server {
    child: Child,
    address: String,
    token: String,
    directory: std::path::PathBuf,
    _runtime: tempfile::TempDir,
}

impl Server {
    fn start(upstream: &str) -> Server {
        let runtime = tempfile::tempdir().unwrap();
        let directory = runtime.path().join(".server");
        let child = Command::new(env!("CARGO_BIN_EXE_rxv"))
            .arg("serve")
            .env("RXV_ARXIV_TEST_URL", upstream)
            .env("RXV_RUNTIME_DIR", &directory)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Server {
            child,
            address: String::new(),
            token: String::new(),
            directory: directory.clone(),
            _runtime: runtime,
        };
        let bytes = wait_for(|| fs::read(directory.join("server.json")).ok());
        let endpoint: Value = serde_json::from_slice(&bytes).unwrap();
        server.address = endpoint["address"].as_str().unwrap().into();
        server.token = endpoint["token"].as_str().unwrap().into();
        server
    }

    fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> reqwest::Result<reqwest::blocking::Response> {
        reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(timeout)
            .build()?
            .post(format!("http://{}/mcp", self.address))
            .bearer_auth(&self.token)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", "2025-11-25")
            .body(json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params}).to_string())
            .send()
    }

    fn result(&self, method: &str, params: Value) -> Value {
        let response = self
            .request(method, params, Duration::from_secs(30))
            .unwrap()
            .error_for_status()
            .unwrap();
        let mut json: Value = serde_json::from_reader(response).unwrap();
        assert!(json.get("result").is_some(), "{json}");
        json["result"].take()
    }

    fn call(&self, name: &str, arguments: Value) -> Value {
        self.result("tools/call", json!({"name": name, "arguments": arguments}))
    }

    /// The error body of a call that must fail.
    fn error(&self, name: &str, arguments: Value) -> Value {
        let result = self.call(name, arguments);
        assert_eq!(result["isError"], true, "{result}");
        result["structuredContent"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for<T>(mut condition: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = condition() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn publishes_argument_limits_and_defaults() {
    let upstream = MockServer::start(Vec::new());
    let server = Server::start(&upstream.url);
    let tools = server.result("tools/list", json!({}));
    let schema = |name: &str| {
        tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("no tool {name}"))["inputSchema"]
            .clone()
    };
    let search = schema("search_papers");
    assert_eq!(search["required"], json!(["q"]));
    assert_eq!(search["additionalProperties"], false);
    assert_eq!(search["properties"]["limit"]["minimum"], 1);
    assert_eq!(search["properties"]["limit"]["maximum"], 2000);
    assert_eq!(search["properties"]["limit"]["default"], 50);
    assert_eq!(search["properties"]["sort_by"]["default"], "relevance");
    assert_eq!(search["properties"]["sort_order"]["default"], "desc");
    let ids = schema("get_papers")["properties"]["ids"].clone();
    assert_eq!(ids["minItems"], 1);
    assert_eq!(ids["maxItems"], 100);
}

#[test]
fn rejects_bad_arguments_without_asking_arxiv() {
    let upstream = MockServer::start(Vec::new());
    let server = Server::start(&upstream.url);
    for (name, arguments) in [
        ("get_papers", json!({"ids": []})),
        ("get_papers", json!({"ids": vec!["1706.03762"; 101]})),
        ("get_papers", json!({"ids": ["1706.03762", "invalid"]})),
        ("search_papers", json!({"q": " "})),
        ("search_papers", json!({"q": "x", "limit": 0})),
        ("search_papers", json!({"q": "x", "limit": 2001})),
        ("list_announcements", json!({"category": "cs/LG"})),
        ("get_paper_pdf", json!({"id": "invalid"})),
    ] {
        let error = server.error(name, arguments.clone());
        assert_eq!(error["code"], "invalid_input", "{name} {arguments}");
    }

    let misspelled = server.call("search_papers", json!({"q": "x", "sortBy": "updated"}));
    assert_eq!(misspelled["isError"], true);
    assert!(misspelled.to_string().contains("unknown field `sortBy`"));

    assert!(upstream.requests().is_empty());
}

#[test]
fn returns_search_results_and_papers() {
    let upstream = MockServer::start(vec![
        (
            "/api/query?search_query=all%3Agravity&max_results=50&sortBy=relevance&sortOrder=descending".into(),
            Reply::atom(MALDACENA),
        ),
        (
            "/api/query?id_list=hep-th/9711200,hep-th/9711200v3".into(),
            Reply::atom(MALDACENA),
        ),
    ]);
    let server = Server::start(&upstream.url);

    let search = server.call("search_papers", json!({"q": "all:gravity"}));
    let found = &search["structuredContent"]["papers"];
    assert_eq!(found.as_array().unwrap().len(), 1, "{search}");

    let result = server.call(
        "get_papers",
        json!({"ids": ["hep-th/9711200", "arxiv.org/abs/hep-th/9711200v3"]}),
    );
    let papers = &result["structuredContent"]["papers"];
    assert_eq!(papers.as_array().unwrap().len(), 2, "{result}");
    assert_eq!(papers[0], found[0]);
    assert_eq!(papers[1], found[0]);
}

#[test]
fn saves_downloads_to_the_runtime_downloads_dir_and_reuses_them() {
    const PDF: &[u8] = b"%PDF-1.5\n\x00\xff binary";
    let upstream = MockServer::start(vec![(
        "/pdf/hep-th/9711200v3".into(),
        Reply::bytes(200, "application/pdf", PDF.into()),
    )]);
    let server = Server::start(&upstream.url);
    let result = server.call(
        "get_paper_pdf",
        json!({"id": "https://arxiv.org/abs/hep-th/9711200v3"}),
    );
    let saved = &result["structuredContent"];
    let path = server
        .directory
        .join("downloads")
        .join("pdf")
        .join("hep-th_9711200v3.pdf");
    assert_eq!(saved["path"], path.to_str().unwrap(), "{result}");
    assert_eq!(saved["mime_type"], "application/pdf", "{result}");
    assert_eq!(saved["size_bytes"], PDF.len(), "{result}");
    assert_eq!(
        saved["url"], "https://arxiv.org/pdf/hep-th/9711200v3",
        "{result}"
    );
    assert_eq!(fs::read(&path).unwrap(), PDF);

    let again = server.call("get_paper_pdf", json!({"id": "hep-th/9711200v3"}));
    assert_eq!(again["structuredContent"], *saved, "{again}");
    assert_eq!(upstream.requests().len(), 1);
}

#[test]
fn keeps_a_rendered_pdf_and_a_pdf_only_source_as_separate_files() {
    const RENDERED: &[u8] = b"%PDF-1.5\nrendered";
    const SUBMITTED: &[u8] = b"%PDF-1.7\nsubmitted source";
    let upstream = MockServer::start(vec![
        (
            "/pdf/2601.00010".into(),
            Reply::bytes(200, "application/pdf", RENDERED.into()),
        ),
        (
            "/src/2601.00010".into(),
            Reply::bytes(200, "application/pdf", SUBMITTED.into()),
        ),
    ]);
    let server = Server::start(&upstream.url);

    let pdf = server.call("get_paper_pdf", json!({"id": "2601.00010"}));
    let source = server.call("get_paper_source", json!({"id": "2601.00010"}));
    let pdf_path = server
        .directory
        .join("downloads")
        .join("pdf")
        .join("2601.00010.pdf");
    let source_path = server
        .directory
        .join("downloads")
        .join("src")
        .join("2601.00010.pdf");
    let saved_pdf = &pdf["structuredContent"];
    let saved_source = &source["structuredContent"];
    assert_eq!(saved_pdf["path"], pdf_path.to_str().unwrap(), "{pdf}");
    assert_eq!(
        saved_source["path"],
        source_path.to_str().unwrap(),
        "{source}"
    );
    assert_eq!(saved_pdf["mime_type"], "application/pdf", "{pdf}");
    assert_eq!(saved_source["mime_type"], "application/pdf", "{source}");
    assert_eq!(saved_source["size_bytes"], SUBMITTED.len(), "{source}");
    assert_eq!(
        saved_source["url"], "https://arxiv.org/src/2601.00010",
        "{source}"
    );
    assert_eq!(fs::read(&pdf_path).unwrap(), RENDERED);
    assert_eq!(fs::read(&source_path).unwrap(), SUBMITTED);

    let again = server.call("get_paper_source", json!({"id": "2601.00010"}));
    assert_eq!(again["structuredContent"], *saved_source, "{again}");
    let requests = upstream.requests();
    let count = |target: &str| {
        requests
            .iter()
            .filter(|request| request.target == target)
            .count()
    };
    assert_eq!(count("/pdf/2601.00010"), 1);
    assert_eq!(count("/src/2601.00010"), 1);
}

#[test]
fn reports_failed_downloads_with_a_code_and_the_arxiv_url() {
    let oversize = [b"%PDF".to_vec(), vec![0; 20 * 1024 * 1024 - 3]].concat();
    let upstream = MockServer::start(vec![
        (
            "/pdf/2601.00002".into(),
            Reply::bytes(200, "text/html", b"<html>not ready</html>".to_vec()),
        ),
        (
            "/pdf/2601.00003".into(),
            Reply::bytes(200, "application/pdf", oversize),
        ),
    ]);
    let server = Server::start(&upstream.url);
    for (name, path, id, code) in [
        ("get_paper_pdf", "pdf", "2601.00001", "paper_not_found"),
        ("get_paper_source", "src", "2601.00001", "source_not_found"),
        ("get_paper_pdf", "pdf", "2601.00002", "unexpected_content"),
        ("get_paper_pdf", "pdf", "2601.00003", "too_large"),
    ] {
        let error = server.error(name, json!({"id": id}));
        assert_eq!(error["code"], code, "{error}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.ends_with(&format!("Direct arXiv URL: https://arxiv.org/{path}/{id}")),
            "{message}"
        );
    }
}

/// Accepts one request and returns its connection and request line.
fn accept(upstream: &TcpListener) -> (TcpStream, String) {
    let (socket, _) = wait_for(|| upstream.accept().ok());
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    let mut request_line = String::new();
    reader.read_line(&mut request_line).unwrap();
    let mut header = String::new();
    while header != "\r\n" {
        header.clear();
        assert_ne!(reader.read_line(&mut header).unwrap(), 0);
    }
    (socket, request_line)
}

fn answer(mut socket: TcpStream, status: u16) {
    write!(
        socket,
        "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
}

#[test]
fn does_not_fetch_for_a_caller_that_disconnected() {
    let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    upstream.set_nonblocking(true).unwrap();
    let server = Server::start(&format!("http://{}", upstream.local_addr().unwrap()));
    let download = |id: &str, timeout| {
        let params = json!({"name": "get_paper_pdf", "arguments": {"id": id}});
        server.request("tools/call", params, timeout)
    };

    std::thread::scope(|scope| {
        let first = scope.spawn(|| download("2601.00001", Duration::from_secs(30)));
        let (held, line) = accept(&upstream);
        assert!(line.starts_with("GET /pdf/2601.00001 "), "{line}");

        assert!(download("2601.00002", Duration::from_millis(500)).is_err());
        let third = scope.spawn(|| download("2601.00003", Duration::from_secs(30)));
        std::thread::sleep(Duration::from_millis(500));
        answer(held, 404);

        let (socket, line) = accept(&upstream);
        assert!(line.starts_with("GET /pdf/2601.00003 "), "{line}");
        answer(socket, 404);
        assert!(first.join().unwrap().is_ok());
        assert!(third.join().unwrap().is_ok());
    });
}
