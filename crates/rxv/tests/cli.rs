//! End-to-end tests that need a mock arXiv server, which mdtest cannot start.

use std::fs;
use std::io::Write;
use std::path::Path;

use assert_cmd::Command;
use rxv_core::testing::{MockServer, Reply};

const MALDACENA: &str = include_str!("../../rxv-core/tests/fixtures/maldacena.xml");
const EMPTY: &str = include_str!("../../rxv-core/tests/fixtures/empty.xml");
const PDF: &[u8] = b"%PDF-1.5\n\x00\xff binary";

fn rxv(server: &MockServer, dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rxv").unwrap();
    cmd.current_dir(dir)
        .env_clear()
        .env("RXV_ARXIV_TEST_URL", &server.url);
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
        Reply::atom(MALDACENA),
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
fn cite_prints_versioned_bibtex_and_escapes_text() {
    let feed = r#"<feed xmlns="http://www.w3.org/2005/Atom"
        xmlns:arxiv="http://arxiv.org/schemas/atom"><entry>
        <id>https://arxiv.org/abs/hep-th/9711200v2</id>
        <published>1997-11-27T22:52:59Z</published>
        <updated>1998-01-22T21:33:16Z</updated>
        <title>ATLAS &amp; "CMS": {50% $N_1 #tag \ ~ ^</title>
        <summary>S</summary>
        <author><name>A. O'Neil &amp; Co.</name></author>
        <author><name>B. and C. Smith</name></author>
        <arxiv:primary_category term="hep-th"/>
        <arxiv:doi>10.1234/example_1</arxiv:doi>
        </entry></feed>"#;
    let server = MockServer::start(vec![(
        "/api/query?id_list=hep-th/9711200v2".into(),
        Reply::atom(feed),
    )]);
    let dir = tempfile::tempdir().unwrap();
    for id in [
        "hep-th/9711200v2",
        "arXiv:hep-th/9711200v2",
        "https://arxiv.org/pdf/hep-th/9711200v2.pdf",
    ] {
        rxv(&server, dir.path())
            .args(["cite", id])
            .assert()
            .success()
            .stderr("")
            .stdout(
                r#"@misc{arXiv:hep-th/9711200v2,
  title = {{ATLAS \& "CMS": {\textbraceleft}50\% \$N\_1 \#tag {\textbackslash} {\textasciitilde} {\textasciicircum}}},
  author = {A. O'Neil \& Co. and B. {and} C. Smith},
  year = {1997},
  howpublished = {arXiv:hep-th/9711200v2},
  eprint = {hep-th/9711200v2},
  archivePrefix = {arXiv},
  primaryClass = {hep-th},
  doi = {10.1234/example_1},
  url = {https://arxiv.org/abs/hep-th/9711200v2},
}
"#,
            );
    }
}

#[test]
fn cite_omits_absent_optional_fields() {
    let feed = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
        <id>https://arxiv.org/abs/2005.12345v1</id>
        <published>2020-05-25T00:00:00Z</published>
        <updated>2020-05-25T00:00:00Z</updated>
        <title>Scaling of $\alpha_s$</title>
        <summary>S</summary>
        <author><name>Ada Author</name></author>
        </entry></feed>"#;
    let server = MockServer::start(vec![(
        "/api/query?id_list=2005.12345".into(),
        Reply::atom(feed),
    )]);
    let dir = tempfile::tempdir().unwrap();
    rxv(&server, dir.path())
        .args(["cite", "2005.12345"])
        .assert()
        .success()
        .stderr("")
        .stdout(
            r#"@misc{arXiv:2005.12345v1,
  title = {{Scaling of $\alpha_s$}},
  author = {Ada Author},
  year = {2020},
  howpublished = {arXiv:2005.12345v1},
  eprint = {2005.12345v1},
  archivePrefix = {arXiv},
  url = {https://arxiv.org/abs/2005.12345v1},
}
"#,
        );
}

#[test]
fn cite_reports_a_missing_paper() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=2005.99999".into(),
        Reply::atom(EMPTY),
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
        "/api/query?search_query=cat%3Acs.LG+AND+ti%3Adiffusion&max_results=2".into(),
        Reply::atom(include_str!("../../rxv-core/tests/fixtures/search.xml")),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let args = ["search", "cat:cs.LG AND ti:diffusion", "--limit", "2"];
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
        "/api/query?search_query=ti%3A%22A+%26+B%22&max_results=10".into(),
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
            "/api/query?search_query=ti%3Adiffusion&max_results=10".into(),
            Reply::status(503, "busy"),
        ),
        (
            "/api/query?search_query=ti%3A&max_results=10".into(),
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
fn feed_prints_paper_metadata_for_the_requested_date() {
    let server = MockServer::start(vec![(
        "/api/query?search_query=cat%3Ahep-th+AND+submittedDate%3A%5B199711270000+TO+199711272359%5D&start=0&max_results=2000&sortBy=submittedDate&sortOrder=descending".into(),
        Reply::atom(include_str!("../../rxv-core/tests/fixtures/maldacena.xml")),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&server, dir.path())
        .args(["feed", "hep-th", "--date", "1997-11-27", "--json"])
        .assert()
        .success()
        .stderr("");
    let papers: Vec<serde_json::Value> =
        serde_json::from_slice(&result.get_output().stdout).unwrap();
    assert_eq!(papers.len(), 1);
    assert_eq!(papers[0]["id"], "hep-th/9711200v3");
    assert_eq!(papers[0]["authors"][0], "Juan M. Maldacena");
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
