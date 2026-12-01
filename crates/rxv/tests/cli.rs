//! End-to-end tests with a mock arXiv server.

use std::fs;
use std::io::Write;
use std::path::Path;

use assert_cmd::Command;
use rxv_core::testing::{MockServer, Reply};
use serde_json::{Value, json};

const MALDACENA: &str = include_str!("../../rxv-core/tests/fixtures/maldacena.xml");
const EMPTY: &str = include_str!("../../rxv-core/tests/fixtures/empty.xml");
const PDF: &[u8] = b"%PDF-1.5\n\x00\xff binary";

fn rxv(server: &MockServer, dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rxv").unwrap();
    cmd.current_dir(dir)
        .env_clear()
        .env("RXV_ARXIV_TEST_URL", &server.url)
        .env("RXV_RUNTIME_DIR", dir.join(".server"))
        .env("RXV_TEST_SERVER_IDLE_MS", "1000");
    cmd
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    use flate2::write::GzEncoder;
    let mut enc = GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(bytes).unwrap();
    enc.finish().unwrap()
}

fn tarball() -> Vec<u8> {
    let mut tar = vec![0; 1024];
    tar[..8].copy_from_slice(b"main.tex");
    tar[257..262].copy_from_slice(b"ustar");
    gzip(&tar)
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn get_saves_the_pdf_under_the_id() {
    let server = MockServer::start(vec![(
        "/pdf/hep-th/9711200v2".into(),
        Reply::bytes(200, "application/pdf", PDF.into()),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["get", "https://arxiv.org/abs/hep-th/9711200v2"])
        .assert()
        .success()
        .stdout("hep-th_9711200v2.pdf\n")
        .stderr("");
    assert_eq!(
        fs::read(dir.path().join("hep-th_9711200v2.pdf")).unwrap(),
        PDF
    );
}

#[test]
fn get_names_source_by_its_format() {
    for (body, name) in [
        (tarball(), "2005.12345.tar.gz"),
        (gzip(b"\\documentclass{article}"), "2005.12345.gz"),
        (PDF.to_vec(), "2005.12345.pdf"),
    ] {
        let server = MockServer::start(vec![(
            "/src/2005.12345".into(),
            Reply::bytes(200, "application/gzip", body.clone()),
        )]);
        let dir = tempfile::tempdir().unwrap();
        rxv(&server, dir.path())
            .args(["get", "2005.12345", "-t", "source"])
            .assert()
            .success()
            .stdout(format!("{name}\n"));
        assert_eq!(fs::read(dir.path().join(name)).unwrap(), body, "{name}");
        assert_eq!(files(dir.path()), [name]);
    }
}

#[test]
fn get_writes_into_a_directory_a_file_or_stdout() {
    let server = MockServer::start(vec![(
        "/src/2005.12345".into(),
        Reply::bytes(200, "application/gzip", tarball()),
    )]);
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("papers")).unwrap();
    rxv(&server, dir.path())
        .args(["get", "2005.12345", "-t", "source", "-o", "papers"])
        .assert()
        .success()
        .stdout(format!(
            "{}\n",
            Path::new("papers").join("2005.12345.tar.gz").display()
        ));
    rxv(&server, dir.path())
        .args(["get", "2005.12345", "-t", "source", "-o", "papers/src.tgz"])
        .assert()
        .success()
        .stdout("papers/src.tgz\n");
    assert_eq!(
        files(&dir.path().join("papers")),
        ["2005.12345.tar.gz", "src.tgz"]
    );
    rxv(&server, dir.path())
        .args(["get", "2005.12345", "-t", "source", "-o", "-"])
        .assert()
        .success()
        .stdout(tarball());
    assert_eq!(files(dir.path()), ["papers"]);
}

#[test]
fn get_overwrites_only_with_force() {
    let server = MockServer::start(vec![(
        "/src/2005.12345".into(),
        Reply::bytes(200, "application/gzip", tarball()),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("2005.12345.tar.gz");
    fs::write(&path, "old").unwrap();
    // The name depends on the format, so the clash shows only after downloading.
    rxv(&server, dir.path())
        .args(["get", "2005.12345", "-t", "source"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("error: 2005.12345.tar.gz already exists; pass --force to overwrite\n");
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(files(dir.path()), ["2005.12345.tar.gz"]);
    rxv(&server, dir.path())
        .args(["get", "2005.12345", "-t", "source", "--force"])
        .assert()
        .success();
    assert_eq!(fs::read(&path).unwrap(), tarball());
}

#[test]
fn get_reports_missing_artifacts_and_leaves_nothing_behind() {
    let server = MockServer::start(vec![]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["get", "2005.12345"])
        .assert()
        .code(1)
        .stderr("error: arXiv has no paper 2005.12345\n");
    rxv(&server, dir.path())
        .args(["get", "2005.12345", "-t", "source"])
        .assert()
        .code(1)
        .stderr("error: arXiv has no source for 2005.12345\n");
    assert!(files(dir.path()).is_empty());
}

#[test]
fn view_prints_the_paper() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=hep-th/9711200".into(),
        Reply::atom(MALDACENA),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["view", "hep-th/9711200"])
        .assert()
        .success()
        .stderr("")
        .stdout(
            "The Large N Limit of Superconformal field theories and supergravity\n\
             Juan M. Maldacena\n\
             arXiv:hep-th/9711200v3 [hep-th] 1997-11-27, updated 1998-01-22\n\
             Journal: Adv.Theor.Math.Phys.2:231-252,1998\n\
             DOI: 10.1023/A:1026654312961\n\
             Comments: 20 pages, harvmac, v2: section on AdS_2 corrected, references added, v3: more references added\n\
             \n\
             We show that the large $N$ limit of certain conformal field theories in various \
             dimensions include in their Hilbert space a sector describing supergravity on the \
             product of Anti-deSitter spacetimes, spheres and other compact manifolds.\n",
        );
}

#[test]
fn view_json_has_every_field() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=hep-th/9711200".into(),
        Reply::atom(MALDACENA.replace("1997-11-27T22:52:59Z", "1997-11-27T17:52:59.125-05:00")),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let out = rxv(&server, dir.path())
        .args(["view", "hep-th/9711200", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["id"], "hep-th/9711200v3");
    assert_eq!(json["authors"], serde_json::json!(["Juan M. Maldacena"]));
    assert_eq!(json["primary_category"], "hep-th");
    assert_eq!(json["published"], "1997-11-27T17:52:59.125-05:00");
    assert_eq!(json["updated"], "1998-01-22T21:33:16Z");
    assert_eq!(json["pdf_url"], "https://arxiv.org/pdf/hep-th/9711200v3");
    assert!(json["abstract"].as_str().unwrap().starts_with("We show"));
    let keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        keys,
        [
            "id",
            "title",
            "authors",
            "abstract",
            "published",
            "updated",
            "primary_category",
            "categories",
            "comment",
            "journal_ref",
            "doi",
            "abs_url",
            "pdf_url",
        ]
    );
}

#[test]
fn view_abridges_long_author_lists_and_skips_missing_fields() {
    let authors: String = (1..=12)
        .map(|i| format!("<author><name>Author {i}</name></author>"))
        .collect();
    let feed = format!(
        r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
        <id>http://arxiv.org/abs/1602.03837v1</id>
        <published>2016-02-11T16:22:38Z</published><updated>2016-02-11T16:22:38Z</updated>
        <title>Observation of Gravitational Waves</title><summary>Abstract.</summary>{authors}
        </entry></feed>"#
    );
    let server = MockServer::start(vec![(
        "/api/query?id_list=1602.03837".into(),
        Reply::atom(feed),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["view", "1602.03837"])
        .assert()
        .success()
        .stdout(
            "Observation of Gravitational Waves\n\
             Author 1, Author 2, Author 3 et al. (12 authors)\n\
             arXiv:1602.03837v1 2016-02-11\n\
             \n\
             Abstract.\n",
        );
}

#[test]
fn view_reports_a_missing_paper() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=2005.99999".into(),
        Reply::atom(EMPTY),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["view", "2005.99999"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("error: arXiv has no paper 2005.99999\n");
}

#[test]
fn cite_prints_arxiv_bibtex_verbatim() {
    let bibtex = include_str!("../../rxv-core/tests/fixtures/attention.bib");
    let server = MockServer::start(vec![(
        "/bibtex/1706.03762v2".into(),
        Reply::bytes(200, "text/plain; charset=utf-8", bibtex.into()),
    )]);
    let dir = tempfile::tempdir().unwrap();
    for id in [
        "1706.03762v2",
        "arXiv:1706.03762v2",
        "https://arxiv.org/pdf/1706.03762v2.pdf",
    ] {
        rxv(&server, dir.path())
            .args(["cite", id])
            .assert()
            .success()
            .stderr("")
            .stdout(bibtex);
    }
}

#[test]
fn cite_reports_a_missing_paper() {
    let server = MockServer::start(vec![(
        "/bibtex/2005.99999".into(),
        Reply::status(404, "missing"),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["cite", "2005.99999"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("error: arXiv has no paper 2005.99999\n");
}

#[test]
fn search_prints_matching_papers_as_text_or_json() {
    let server = MockServer::start(vec![(
        concat!(
            "/api/query?search_query=cat%3Acs.LG+AND+ti%3Adiffusion&max_results=2",
            "&sortBy=submittedDate&sortOrder=ascending"
        )
        .into(),
        Reply::atom(include_str!("../../rxv-core/tests/fixtures/search.xml")),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let args = [
        "search",
        "cat:cs.LG AND ti:diffusion",
        "--limit",
        "2",
        "--sort-by",
        "submitted",
        "--sort-order",
        "asc",
    ];
    rxv(&server, dir.path())
        .args(args)
        .assert()
        .success()
        .stderr("")
        .stdout(concat!(
            "2206.02262v4\tDiffusion-GAN: Training GANs with Diffusion\n",
            "2601.13599v2\tDiffusion In Diffusion: Reclaiming Global Coherence in Semi-Autoregressive Diffusion\n"
        ));
    assert_eq!(server.requests().len(), 1);

    let result = rxv(&server, dir.path())
        .args(args)
        .arg("--json")
        .assert()
        .success()
        .stderr("");
    let papers: Vec<serde_json::Value> =
        serde_json::from_slice(&result.get_output().stdout).unwrap();
    assert_eq!(papers.len(), 2);
    assert_eq!(papers[0]["id"], "2206.02262v4");
    assert_eq!(papers[0]["authors"][0], "Zhendong Wang");
    assert_eq!(papers[1]["id"], "2601.13599v2");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn search_succeeds_with_no_matches() {
    let server = MockServer::start(vec![(
        "/api/query?search_query=ti%3A%22A+%26+B%22&max_results=50&sortBy=relevance&sortOrder=descending"
            .into(),
        Reply::atom(EMPTY),
    )]);
    let dir = tempfile::tempdir().unwrap();
    for (flags, stdout) in [(&[][..], ""), (&["--json"][..], "[]\n")] {
        rxv(&server, dir.path())
            .args(["search", "ti:\"A & B\""])
            .args(flags)
            .assert()
            .success()
            .stdout(stdout)
            .stderr("");
    }
}

#[test]
fn search_reports_upstream_failures() {
    let server = MockServer::start(vec![
        (
            "/api/query?search_query=ti%3Adiffusion&max_results=50&sortBy=relevance&sortOrder=descending"
                .into(),
            Reply::status(503, "busy"),
        ),
        (
            "/api/query?search_query=ti%3A&max_results=50&sortBy=relevance&sortOrder=descending"
                .into(),
            Reply::atom(include_str!("../../rxv-core/tests/fixtures/error.xml")),
        ),
    ]);
    let dir = tempfile::tempdir().unwrap();
    for (query, stderr) in [
        ("ti:diffusion", "error: arXiv answered with HTTP 503\n"),
        (
            "ti:",
            "error: arXiv API error: incorrect id format for 2005.12345\n",
        ),
    ] {
        rxv(&server, dir.path())
            .args(["search", query, "--json"])
            .assert()
            .code(1)
            .stdout("")
            .stderr(stderr);
    }
}

#[test]
fn feed_prints_the_latest_announcements_in_feed_order() {
    let server = MockServer::start(vec![(
        "/atom/cs.LG".into(),
        Reply::atom(include_str!(
            "../../rxv-core/tests/fixtures/announcements.xml"
        )),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&server, dir.path())
        .args(["feed", "cs.LG", "--json"])
        .assert()
        .success()
        .stderr("");
    let entries: serde_json::Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
    assert_eq!(
        entries,
        serde_json::json!([
            {
                "id": "2601.00001v1",
                "title": "New paper",
                "authors": ["Ada Lovelace", "Charles Babbage"],
                "abstract": "A short abstract.",
                "categories": ["cs.LG", "cs.AI"],
                "kind": "new"
            },
            {
                "id": "2601.00002v1",
                "title": "Cross-listed paper",
                "authors": [],
                "abstract": "",
                "categories": [],
                "kind": "cross"
            },
            {
                "id": "cs.LG/0701001v3",
                "title": "Revised paper",
                "authors": [],
                "abstract": "",
                "categories": [],
                "kind": "replace"
            },
            {
                "id": "2203.01250v3",
                "title": "Cross-listed revision",
                "authors": [],
                "abstract": "",
                "categories": [],
                "kind": "replace-cross"
            }
        ])
    );
    rxv(&server, dir.path())
        .args(["feed", "cs.LG"])
        .assert()
        .success()
        .stderr("")
        .stdout(concat!(
            "2601.00001v1\tNew paper\tnew\n",
            "2601.00002v1\tCross-listed paper\tcross\n",
            "cs.LG/0701001v3\tRevised paper\treplace\n",
            "2203.01250v3\tCross-listed revision\treplace-cross\n",
        ));
}

#[test]
fn view_prints_a_batch_in_input_order() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=2005.12345,hep-th/9711200v2".into(),
        Reply::atom(include_str!("../../rxv-core/tests/fixtures/batch.xml")),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let ids = [
        "view",
        "https://arxiv.org/abs/2005.12345",
        "hep-th/9711200v2",
    ];
    let json = rxv(&server, dir.path())
        .args(ids)
        .arg("--json")
        .assert()
        .success()
        .stderr("");
    let json: serde_json::Value = serde_json::from_slice(&json.get_output().stdout).unwrap();
    let ids_in_json: Vec<_> = json
        .as_array()
        .unwrap()
        .iter()
        .map(|paper| paper["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids_in_json, ["2005.12345v1", "hep-th/9711200v2"]);

    let output = rxv(&server, dir.path()).args(ids).assert().success();
    let output = std::str::from_utf8(&output.get_output().stdout).unwrap();
    assert_eq!(
        output,
        concat!(
            "Another paper\nAda Author\narXiv:2005.12345v1 2020-01-01, updated 2020-01-02\n",
            "\nOnly version.\n",
            "\n",
            "The Large N Limit of Superconformal field theories and supergravity\nAda Author\n",
            "arXiv:hep-th/9711200v2 2020-01-01, updated 2020-01-02\n",
            "\nSecond version.\n",
        )
    );
}

#[test]
fn view_prints_no_partial_batch_for_missing_ids() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=hep-th/9711200,2005.99999".into(),
        Reply::atom(MALDACENA),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["view", "hep-th/9711200", "2005.99999", "--json"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("error: arXiv has no paper 2005.99999\n");
}

#[test]
fn concurrent_startup_recovers_stale_discovery_and_shares_a_feed_fetch() {
    let server = MockServer::start(vec![(
        "/atom/cs.LG".into(),
        Reply::atom(include_str!(
            "../../rxv-core/tests/fixtures/announcements.xml"
        )),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let runtime = private_runtime(dir.path());
    let discovery = runtime.join("server.json");
    fs::write(&discovery, r#"{"address":"127.0.0.1:0","token":"stale"}"#).unwrap();
    std::thread::scope(|scope| {
        let run = || {
            rxv(&server, dir.path())
                .args(["feed", "cs.LG", "--json"])
                .assert()
                .success()
                .get_output()
                .stdout
                .clone()
        };
        let first = scope.spawn(run);
        let second = scope.spawn(run);
        assert_eq!(first.join().unwrap(), second.join().unwrap());
    });
    assert_eq!(server.requests().len(), 1);

    let endpoint: serde_json::Value =
        serde_json::from_slice(&fs::read(&discovery).unwrap()).unwrap();
    assert_ne!(endpoint["token"], "stale");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while discovery.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        !discovery.exists(),
        "the idle child is still publishing its endpoint"
    );
}

#[test]
fn serves_json_and_mcp_from_the_same_daemon() {
    let paper = MALDACENA
        .replace("</name>", "</name><arxiv:affiliation xmlns:arxiv=\"http://arxiv.org/schemas/atom\">IAS</arxiv:affiliation>")
        .replace("1997-11-27T22:52:59Z", "1997-11-27T17:52:59-05:00");
    let announcements = r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:arxiv="http://arxiv.org/schemas/atom" xmlns:dc="http://purl.org/dc/elements/1.1/">
      <id>urn:feed</id><title>Daily announcements</title><updated>2026-01-20T05:00:00Z</updated>
      <link rel="self" href="https://rss.arxiv.org/atom/cs.LG"/><subtitle>New listings</subtitle>
      <entry><id>oai:arXiv.org:hep-th/9711200v3</id><title>Revised paper</title>
        <published>2026-01-20T00:00:00-05:00</published><updated>2026-01-20T05:01:00Z</updated>
        <summary>Announce Type: replace Abstract: Replacement abstract.</summary>
        <arxiv:announce_type>replace</arxiv:announce_type>
        <link href="https://arxiv.org/abs/hep-th/9711200" type="text/html"/>
        <dc:rights>https://creativecommons.org/licenses/by/4.0/</dc:rights>
        <arxiv:journal_reference>A journal</arxiv:journal_reference><arxiv:DOI>10.0000/example</arxiv:DOI>
      </entry>
    </feed>"#;
    let source = tarball();
    let server = MockServer::start(vec![
        ("/api/query?id_list=hep-th/9711200,hep-th/9711200v3".into(), Reply::atom(paper.clone())),
        ("/api/query?search_query=all%3Agravity&max_results=50&sortBy=relevance&sortOrder=descending&start=2".into(), Reply::atom(paper)),
        ("/atom/cs.LG".into(), Reply::atom(announcements)),
        ("/api/query?id_list=2601.99999".into(), Reply::atom(EMPTY)),
        ("/pdf/hep-th/9711200v3".into(), Reply::bytes(200, "application/pdf", PDF.into())),
        ("/src/hep-th/9711200v3".into(), Reply::bytes(200, "application/gzip", source.clone())),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join(".server");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_rxv"))
        .arg("serve")
        .env("RXV_ARXIV_TEST_URL", &server.url)
        .env("RXV_RUNTIME_DIR", &runtime)
        .spawn()
        .unwrap();

    let result = std::panic::catch_unwind(|| {
        let discovery = runtime.join("server.json");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let endpoint: serde_json::Value = loop {
            if let Ok(bytes) = fs::read(&discovery) {
                break serde_json::from_slice(&bytes).unwrap();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "server failed to publish"
            );
            std::thread::sleep(std::time::Duration::from_millis(25));
        };
        let address = endpoint["address"].as_str().unwrap();
        let token = endpoint["token"].as_str().unwrap();
        let agent = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap();
        let get = |path: &str, token: &str| {
            let response = agent
                .get(format!("http://{address}{path}"))
                .bearer_auth(token)
                .send()
                .unwrap();
            let status = response.status().as_u16();
            let json: serde_json::Value = serde_json::from_reader(response).unwrap();
            (status, json)
        };

        assert_eq!(get("/v1/feeds/cs.LG", "incorrect").0, 401);
        assert_eq!(get("/v1/search?q=gravity&limit=0", token).0, 400);
        assert_eq!(get("/v1/search?q=gravity&sortBy=updated", token).0, 400);
        let (status, error) = get("/v1/feeds/%FF", token);
        assert_eq!(status, 400);
        assert_eq!(error["code"], "invalid_input");
        let (status, papers) = get("/v1/papers?ids=hep-th%2F9711200,hep-th%2F9711200v3", token);
        assert_eq!(status, 200);
        assert_eq!(papers[0], papers[1]);
        let paper = &papers[0];
        assert_eq!(paper["id"], "hep-th/9711200v3");
        assert_eq!(
            paper["authors"][0]["affiliations"],
            serde_json::json!(["IAS"])
        );
        assert_eq!(paper["published"], "1997-11-27T17:52:59-05:00");
        assert_eq!(
            paper["categories"][0]["scheme"],
            "http://arxiv.org/schemas/atom"
        );
        assert!(
            paper["links"]
                .as_array()
                .is_some_and(|links| !links.is_empty())
        );

        let client = rxv_core::ArxivMetadataClient::new(address.parse().unwrap(), token).unwrap();
        assert!(client.is_ready());
        let search = client
            .search_page("all:gravity", 2, rxv_core::SearchOptions::default())
            .unwrap();
        let search = serde_json::to_value(search).unwrap();
        assert_eq!(
            search["pagination"],
            serde_json::json!({
                "total_results": 1, "start_index": 0, "items_per_page": 10
            })
        );
        assert_eq!(search["papers"][0], *paper);

        let (status, feed) = get("/v1/feeds/cs.LG", token);
        assert_eq!(status, 200);
        assert_eq!(
            feed["feed"]["self_link"]["href"],
            "https://rss.arxiv.org/atom/cs.LG"
        );
        let announcement = &feed["announcements"][0];
        assert_eq!(announcement["id"], paper["id"]);
        assert_eq!(announcement["announced_at"], "2026-01-20T00:00:00-05:00");
        assert_eq!(announcement["updated"], "2026-01-20T05:01:00Z");
        assert_eq!(announcement["kind"], "replace");
        assert_eq!(announcement["abstract"], "Replacement abstract.");
        assert_eq!(
            announcement["links"][0]["href"],
            "https://arxiv.org/abs/hep-th/9711200"
        );
        assert_eq!(
            announcement["rights_url"],
            "https://creativecommons.org/licenses/by/4.0/"
        );
        assert_eq!(announcement["journal_ref"], "A journal");
        assert_eq!(announcement["doi"], "10.0000/example");

        let mcp_request = |method: &str, params: Value, token: &str| {
            agent
                .post(format!("http://{address}/mcp"))
                .bearer_auth(token)
                .header("Accept", "application/json, text/event-stream")
                .header("Content-Type", "application/json")
                .header("MCP-Protocol-Version", "2025-11-25")
                .body(
                    json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params}).to_string(),
                )
        };
        let init = json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "rxv test", "version": "1"}
        });
        assert_eq!(
            mcp_request("initialize", init.clone(), "incorrect")
                .send()
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            mcp_request("initialize", init.clone(), token)
                .header("Origin", "https://example.org")
                .send()
                .unwrap()
                .status(),
            403
        );
        let mcp = |method, params| {
            let response = mcp_request(method, params, token)
                .send()
                .unwrap()
                .error_for_status()
                .unwrap();
            let json: Value = serde_json::from_reader(response).unwrap();
            assert!(json.get("result").is_some(), "{json}");
            json["result"].clone()
        };
        assert!(mcp("initialize", init)["capabilities"]["tools"].is_object());
        let tools = mcp("tools/list", json!({}));
        let mut names: Vec<_> = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "get_paper_pdf",
                "get_paper_source",
                "get_papers",
                "list_announcements",
                "search_papers"
            ]
        );

        let call_tool =
            |name, arguments| mcp("tools/call", json!({"name": name, "arguments": arguments}));
        assert_eq!(
            call_tool("list_announcements", json!({"category":"cs.LG"}))["structuredContent"],
            feed
        );
        for (name, path, mime_type, bytes, file) in [
            (
                "get_paper_pdf",
                "pdf",
                "application/pdf",
                PDF,
                "pdf/hep-th_9711200v3.pdf",
            ),
            (
                "get_paper_source",
                "src",
                "application/gzip",
                source.as_slice(),
                "src/hep-th_9711200v3.tar.gz",
            ),
        ] {
            let result = call_tool(name, json!({"id":"https://arxiv.org/abs/hep-th/9711200v3"}));
            let saved = &result["structuredContent"];
            let expected = runtime.join("downloads").join(file);
            assert_eq!(saved["path"], expected.to_str().unwrap(), "{result}");
            assert_eq!(saved["mime_type"], mime_type, "{result}");
            assert_eq!(saved["size_bytes"], bytes.len(), "{result}");
            assert_eq!(
                saved["url"],
                format!("https://arxiv.org/{path}/hep-th/9711200v3"),
                "{result}"
            );
            assert_eq!(fs::read(expected).unwrap(), bytes);
        }
        assert_eq!(
            call_tool("get_paper_pdf", json!({"id":"invalid"}))["isError"],
            true
        );

        let (status, error) = get("/v1/papers?ids=2601.99999", token);
        assert_eq!(status, 404);
        assert_eq!(error["code"], "paper_not_found");
    });
    if result.is_ok() {
        let status = std::process::Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        assert!(child.wait().unwrap().success());
        assert!(!runtime.join("server.json").exists());
    }
    let _ = child.kill();
    let _ = child.wait();
    result.unwrap();
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|request| request.target == "/atom/cs.LG")
            .count(),
        1
    );
}

#[test]
fn serve_cancels_a_stalled_upstream_on_shutdown() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn wait_for<T>(mut condition: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = condition() {
                return value;
            }
            assert!(Instant::now() < deadline, "timed out waiting for server");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    upstream.set_nonblocking(true).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join(".server");
    let mut server = Command::new(env!("CARGO_BIN_EXE_rxv"))
        .arg("serve")
        .env(
            "RXV_ARXIV_TEST_URL",
            format!("http://{}", upstream.local_addr().unwrap()),
        )
        .env("RXV_RUNTIME_DIR", &runtime)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let discovery = runtime.join("server.json");
        let bytes = wait_for(|| fs::read(&discovery).ok());
        let endpoint: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let request = std::thread::spawn(move || {
            let client = reqwest::blocking::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap();
            let response = client
                .get(format!(
                    "http://{}/v1/feeds/cs.LG",
                    endpoint["address"].as_str().unwrap()
                ))
                .bearer_auth(endpoint["token"].as_str().unwrap())
                .send()
                .unwrap();
            let status = response.status().as_u16();
            let body: serde_json::Value = serde_json::from_reader(response).unwrap();
            (status, body)
        });
        let (mut socket, _) = wait_for(|| upstream.accept().ok());
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("GET /atom/cs.LG "));
        while line != "\r\n" {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n<feed>")
            .unwrap();

        assert!(
            Command::new("kill")
                .args(["-TERM", &server.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        let (status, body) = request.join().unwrap();
        assert_eq!(status, 503);
        assert_eq!(body["code"], "scheduler_stopped");
        assert!(wait_for(|| server.try_wait().unwrap()).success());
        assert!(!discovery.exists());
    }));
    let _ = server.kill();
    let _ = server.wait();
    result.unwrap();
}

fn private_runtime(dir: &Path) -> std::path::PathBuf {
    let runtime = dir.join(".server");
    fs::create_dir(&runtime).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    runtime
}

fn hold_server_lock(runtime: &Path) -> fs::File {
    let lock = fs::File::create(runtime.join("server.lock")).unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();
    lock
}

fn stderr_of_failure(mut command: Command) -> String {
    let output = command.assert().code(1).stdout("");
    String::from_utf8(output.get_output().stderr.clone()).unwrap()
}

#[test]
fn startup_replaces_a_server_that_releases_its_lock() {
    let server = MockServer::start(vec![(
        "/atom/cs.LG".into(),
        Reply::atom(include_str!(
            "../../rxv-core/tests/fixtures/announcements.xml"
        )),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let lock = hold_server_lock(&private_runtime(dir.path()));
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(1));
            drop(lock);
        });
        rxv(&server, dir.path())
            .args(["feed", "cs.LG"])
            .assert()
            .success();
    });
}

#[test]
fn startup_names_the_lock_when_its_holder_never_serves() {
    let server = MockServer::start(Vec::new());
    let dir = tempfile::tempdir().unwrap();
    let runtime = private_runtime(dir.path());
    let _lock = hold_server_lock(&runtime);
    let mut command = rxv(&server, dir.path());
    command.args(["feed", "cs.LG"]);
    let stderr = stderr_of_failure(command);
    let lock = runtime.join("server.lock");
    assert!(stderr.contains(lock.to_str().unwrap()), "{stderr}");
    assert!(
        stderr.contains("could not read metadata server discovery file"),
        "{stderr}"
    );
}

#[test]
fn startup_logs_why_the_server_exited() {
    let server = MockServer::start(Vec::new());
    let dir = tempfile::tempdir().unwrap();
    let runtime = private_runtime(dir.path());
    fs::create_dir(runtime.join("server.lock")).unwrap();
    let mut command = rxv(&server, dir.path());
    command.args(["feed", "cs.LG"]);
    let stderr = stderr_of_failure(command);
    let log = runtime.join("server.log");
    assert!(stderr.contains("server exited with"), "{stderr}");
    assert!(stderr.contains(log.to_str().unwrap()), "{stderr}");
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains("opening the metadata server lock"), "{log}");
}

#[test]
fn startup_refuses_a_running_server_with_another_protocol() {
    let server = MockServer::start(vec![(
        "/v1/health".into(),
        Reply::bytes(204, "text/plain", Vec::new()),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let runtime = private_runtime(dir.path());
    let address = server.url.strip_prefix("http://").unwrap();
    fs::write(
        runtime.join("server.json"),
        format!(r#"{{"address":"{address}","token":"old","protocol":1}}"#),
    )
    .unwrap();
    let mut command = rxv(&server, dir.path());
    command.args(["feed", "cs.LG"]);
    let stderr = stderr_of_failure(command);
    assert!(stderr.contains("uses protocol 1"), "{stderr}");

    let mut command = rxv(&server, dir.path());
    command.args(["server", "stop"]);
    let stderr = stderr_of_failure(command);
    assert!(stderr.contains("uses protocol 1"), "{stderr}");
    assert!(!runtime.join("server.log").exists(), "a server was started");
}

mod signals {
    use super::*;
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::process::{Child, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    /// A foreground server, killed if a test leaves it running.
    struct Server {
        child: Child,
        discovery: PathBuf,
        address: String,
        _dir: tempfile::TempDir,
    }

    impl Server {
        /// `setup` is shell run before the server takes the shell's place.
        fn start(setup: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let runtime = dir.path().join(".server");
            let child = std::process::Command::new("sh")
                .args(["-c", &format!(r#"{setup} exec "$0" serve"#)])
                .arg(env!("CARGO_BIN_EXE_rxv"))
                .env("RXV_RUNTIME_DIR", &runtime)
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut server = Self {
                child,
                discovery: runtime.join("server.json"),
                address: String::new(),
                _dir: dir,
            };
            let bytes = wait_for(|| fs::read(&server.discovery).ok());
            let endpoint: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            server.address = endpoint["address"].as_str().unwrap().into();
            server
        }

        fn send(&self, signal: &str) {
            let status = std::process::Command::new("kill")
                .args([format!("-{signal}"), self.child.id().to_string()])
                .status()
                .unwrap();
            assert!(status.success());
        }

        fn wait(&mut self) -> ExitStatus {
            wait_for(|| self.child.try_wait().unwrap())
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn wait_for<T>(mut condition: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = condition() {
                return value;
            }
            assert!(Instant::now() < deadline, "timed out waiting for server");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn each_stop_signal_shuts_down_cleanly() {
        for signal in ["INT", "TERM", "HUP"] {
            let mut server = Server::start("");
            server.send(signal);
            assert!(server.wait().success(), "SIG{signal}");
            assert!(!server.discovery.exists(), "SIG{signal}");
        }
    }

    #[test]
    fn an_ignored_hangup_stays_ignored() {
        let mut server = Server::start("trap '' HUP;");
        server.send("HUP");
        std::thread::sleep(Duration::from_millis(300));
        assert!(server.child.try_wait().unwrap().is_none());
        assert!(server.discovery.exists());
        server.send("TERM");
        assert!(server.wait().success());
    }

    #[test]
    fn a_second_signal_does_not_wait_for_open_connections() {
        let mut server = Server::start("");
        let mut stalled = TcpStream::connect(&server.address).unwrap();
        stalled.write_all(b"GET /v1/health HTTP/1.1\r\n").unwrap();
        // Let the server accept the connection and start reading it.
        std::thread::sleep(Duration::from_millis(300));

        server.send("TERM");
        wait_for(|| TcpStream::connect(&server.address).err());
        std::thread::sleep(Duration::from_millis(300));
        assert!(server.child.try_wait().unwrap().is_none());

        server.send("INT");
        assert_eq!(server.wait().code(), Some(1));
        assert!(!server.discovery.exists());
    }
}
