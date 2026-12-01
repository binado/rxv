//! CLI behavior that can be exercised without an arXiv server.

use std::fs;

use assert_cmd::{Command, cargo::cargo_bin_cmd};
use insta::assert_snapshot;
use tempfile::TempDir;

fn rxv(dir: &TempDir) -> Command {
    let mut cmd = cargo_bin_cmd!();
    cmd.current_dir(dir.path()).env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    cmd
}

fn assert_usage_error(args: &[&str], reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    rxv(&dir)
        .args(args)
        .assert()
        .code(2)
        .stdout("")
        .stderr(format!(
            "error: {reason}\n\nFor more information, try '--help'.\n"
        ));
}

const ID_HINT: &str = "expected an arXiv ID like 2005.12345 or hep-th/9711200v2, optionally after arXiv:, or an arxiv.org URL like arxiv.org/abs/2005.12345";

#[test]
fn invalid_identifier_is_a_usage_error() {
    assert_usage_error(
        &["view", "2005.123"],
        &format!("invalid value '2005.123' for '<ID>...': {ID_HINT}"),
    );
}

#[test]
fn unsupported_url_is_a_usage_error() {
    assert_usage_error(
        &["get", "https://inspirehep.net/literature/451647"],
        &format!("invalid value 'https://inspirehep.net/literature/451647' for '<ID>': {ID_HINT}"),
    );
}

#[test]
fn unknown_artifact_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["get", "2005.12345", "-t", "html"])
        .assert()
        .code(2)
        .stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

#[test]
fn unknown_subcommand_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir).arg("frobnicate").assert().code(2).stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

#[test]
fn feed_rejects_categories_with_spaces() {
    assert_usage_error(
        &["feed", "cs LG"],
        "invalid value 'cs LG' for '<CATEGORY>': expected an arXiv category like cs.LG or hep-th",
    );
}

#[test]
fn feed_rejects_an_empty_category() {
    assert_usage_error(
        &["feed", ""],
        "invalid value '' for '<CATEGORY>': expected an arXiv category like cs.LG or hep-th",
    );
}

#[test]
fn feed_rejects_the_date_option() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["feed", "cs.LG", "--date", "2026-02-30"])
        .assert()
        .code(2)
        .stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

fn assert_get_keeps_existing_file(args: &[&str], filename: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(filename);
    fs::write(&path, "already here\n").unwrap();

    rxv(&dir)
        .arg("get")
        .args(args)
        .assert()
        .code(1)
        .stdout("")
        .stderr(format!(
            "error: {filename} already exists; pass --force to overwrite\n"
        ));
    assert_eq!(fs::read_to_string(path).unwrap(), "already here\n");
}

#[test]
fn get_keeps_an_existing_pdf() {
    assert_get_keeps_existing_file(&["2005.12345"], "2005.12345.pdf");
}

#[test]
fn get_keeps_an_existing_output_file() {
    assert_get_keeps_existing_file(&["hep-th/9711200", "-o", "paper.pdf"], "paper.pdf");
}

#[test]
fn get_uses_an_underscore_in_old_style_filenames() {
    assert_get_keeps_existing_file(&["arXiv:hep-th/9711200v2"], "hep-th_9711200v2.pdf");
}

#[test]
fn search_rejects_a_zero_limit() {
    assert_usage_error(
        &["search", "ti:diffusion", "--limit", "0"],
        "invalid value '0' for '--limit <LIMIT>': 0 is not in 1..=2000",
    );
}

#[test]
fn search_rejects_a_limit_above_the_maximum() {
    assert_usage_error(
        &["search", "ti:diffusion", "--limit", "2001"],
        "invalid value '2001' for '--limit <LIMIT>': 2001 is not in 1..=2000",
    );
}

#[test]
fn search_rejects_a_blank_query() {
    assert_usage_error(
        &["search", "  "],
        "invalid value '  ' for '<QUERY>': the search query is blank",
    );
}

#[test]
fn search_help_explains_the_query_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["search", "--help"])
        .assert()
        .success()
        .stderr("");
    assert_snapshot!(str::from_utf8(&result.get_output().stdout).unwrap());
}

#[test]
fn cite_help_describes_the_bibtex_export() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["cite", "--help"])
        .assert()
        .success()
        .stderr("");
    assert_snapshot!(str::from_utf8(&result.get_output().stdout).unwrap());
}

#[test]
fn plain_rxv_without_a_terminal_prints_help() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir).assert().code(2).stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

#[test]
fn interactive_search_conflicts_with_json() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["search", "x", "-i", "--json"])
        .assert()
        .code(2)
        .stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

#[test]
fn interactive_view_conflicts_with_web() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["view", "2005.12345", "-i", "--web"])
        .assert()
        .code(2)
        .stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

#[test]
fn interactive_mode_requires_a_terminal() {
    let dir = tempfile::tempdir().unwrap();
    rxv(&dir)
        .args(["feed", "gr-qc", "-i"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("error: the interactive browser needs a terminal\n");
}

fn assert_web_url(id: &str, url: &str) {
    let dir = tempfile::tempdir().unwrap();
    rxv(&dir)
        .env("BROWSER", "echo")
        .args(["view", id, "--web"])
        .assert()
        .success()
        .stdout(format!("{url}\n"))
        .stderr("");
}

#[test]
fn web_opens_the_abstract_page() {
    assert_web_url("arXiv:2005.12345", "https://arxiv.org/abs/2005.12345");
}

#[test]
fn web_preserves_old_style_ids_and_versions() {
    assert_web_url(
        "https://arxiv.org/pdf/hep-th/9711200v2.pdf",
        "https://arxiv.org/abs/hep-th/9711200v2",
    );
}

#[test]
fn web_accepts_arxiv_html_urls() {
    assert_web_url(
        "arxiv.org/html/2005.12345v1/",
        "https://arxiv.org/abs/2005.12345v1",
    );
}

#[test]
fn a_failing_browser_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    rxv(&dir)
        .env("BROWSER", "false")
        .args(["view", "2005.12345", "--web"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(
            "error: `false` failed to open https://arxiv.org/abs/2005.12345 (exit status: 1)\n",
        );
}

#[test]
fn json_and_web_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let result = rxv(&dir)
        .args(["view", "2005.12345", "--json", "--web"])
        .assert()
        .code(2)
        .stdout("");
    assert_snapshot!(str::from_utf8(&result.get_output().stderr).unwrap());
}

#[test]
fn web_takes_exactly_one_id() {
    let dir = tempfile::tempdir().unwrap();
    rxv(&dir)
        .env("BROWSER", "echo")
        .args(["view", "2005.12345", "hep-th/9711200", "--web"])
        .assert()
        .code(2)
        .stdout("")
        .stderr("error: --web requires exactly one ID\n");
}

#[test]
fn manages_background_server() {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    let discovery = runtime.join("server.json");
    let server = |action: &str| {
        let mut command = rxv(&dir);
        command
            .env("RXV_RUNTIME_DIR", &runtime)
            .args(["server", action]);
        command
    };
    server("status")
        .assert()
        .success()
        .stdout("")
        .stderr("Server is not running\n");
    assert!(!runtime.exists());

    let running = format!("Server is running ({})\n", discovery.display());
    server("start")
        .assert()
        .success()
        .stdout("")
        .stderr(running.clone());
    let endpoint = fs::read(&discovery).unwrap();
    server("start")
        .assert()
        .success()
        .stdout("")
        .stderr(running.clone());
    server("status")
        .assert()
        .success()
        .stdout("")
        .stderr(running);
    assert_eq!(fs::read(&discovery).unwrap(), endpoint);

    server("stop")
        .assert()
        .success()
        .stdout("")
        .stderr("Server shutdown requested\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    while discovery.exists() {
        assert!(Instant::now() < deadline, "server did not shut down");
        thread::sleep(Duration::from_millis(25));
    }
    server("status")
        .assert()
        .success()
        .stdout("")
        .stderr("Server is not running\n");
    server("stop")
        .assert()
        .success()
        .stdout("")
        .stderr("Server is not running\n");
}
