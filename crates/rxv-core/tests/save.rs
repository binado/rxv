//! Saving downloads to disk, against the in-process mock server.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use rxv_core::testing::{MockServer, Reply};
use rxv_core::{Artifact, Arxiv, ArxivId, Destination, Error, Overwrite};

const PDF: &[u8] = b"%PDF-1.5\n\x00\xff";

fn id(s: &str) -> ArxivId {
    s.parse().unwrap()
}

fn pdf_server() -> MockServer {
    MockServer::start(vec![(
        "/pdf/2005.12345".into(),
        Reply::bytes(200, "application/pdf", PDF.to_vec()),
    )])
}

fn save(server: &MockServer, dest: Destination, overwrite: Overwrite) -> Result<PathBuf, Error> {
    Arxiv::with_base_url(&server.url).save(
        &id("2005.12345"),
        Artifact::Pdf,
        &dest,
        overwrite,
        |_| ControlFlow::Continue(()),
    )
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
fn saves_into_a_directory_under_the_id() {
    let server = pdf_server();
    let dir = tempfile::tempdir().unwrap();
    let path = save(
        &server,
        Destination::Dir(dir.path().into()),
        Overwrite::Never,
    )
    .unwrap();
    assert_eq!(path, dir.path().join("2005.12345.pdf"));
    assert_eq!(fs::read(&path).unwrap(), PDF);
    assert_eq!(files(dir.path()), ["2005.12345.pdf"]);
}

#[test]
fn saves_to_a_named_file() {
    let server = pdf_server();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("paper.pdf");
    let path = save(&server, Destination::File(file.clone()), Overwrite::Never).unwrap();
    assert_eq!(path, file);
    assert_eq!(fs::read(&path).unwrap(), PDF);
}

#[test]
fn names_source_by_its_format() {
    let gz = vec![0x1f, 0x8b, 0x08, 0x00];
    let server = MockServer::start(vec![(
        "/src/hep-th/9711200".into(),
        Reply::bytes(200, "application/gzip", gz.clone()),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let path = Arxiv::with_base_url(&server.url)
        .save(
            &id("hep-th/9711200"),
            Artifact::Source,
            &Destination::Dir(dir.path().into()),
            Overwrite::Never,
            |_| ControlFlow::Continue(()),
        )
        .unwrap();
    assert_eq!(path, dir.path().join("hep-th_9711200.gz"));
    assert_eq!(fs::read(&path).unwrap(), gz);
}

#[test]
fn refuses_a_known_existing_file_before_any_request() {
    let server = pdf_server();
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("2005.12345.pdf");
    fs::write(&existing, "old").unwrap();
    let err = save(
        &server,
        Destination::Dir(dir.path().into()),
        Overwrite::Never,
    )
    .unwrap_err();
    assert!(
        matches!(&err, Error::Exists(path) if *path == existing),
        "{err}"
    );
    assert!(server.requests().is_empty());
    assert_eq!(fs::read(&existing).unwrap(), b"old");
}

#[test]
fn replaces_only_when_asked() {
    let server = pdf_server();
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("2005.12345.pdf");
    fs::write(&existing, "old").unwrap();
    save(
        &server,
        Destination::Dir(dir.path().into()),
        Overwrite::Replace,
    )
    .unwrap();
    assert_eq!(fs::read(&existing).unwrap(), PDF);
    assert_eq!(files(dir.path()), ["2005.12345.pdf"]);
}

#[test]
fn reports_progress_and_cancels_without_leaving_files() {
    let server = pdf_server();
    let dir = tempfile::tempdir().unwrap();
    let client = Arxiv::with_base_url(&server.url);
    let dest = Destination::Dir(dir.path().into());

    let mut seen = Vec::new();
    client
        .save(
            &id("2005.12345"),
            Artifact::Pdf,
            &dest,
            Overwrite::Replace,
            |p| {
                seen.push((p.received, p.total));
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    let len = PDF.len() as u64;
    assert_eq!(seen.first(), Some(&(0, Some(len))));
    assert_eq!(seen.last(), Some(&(len, Some(len))));
    fs::remove_file(dir.path().join("2005.12345.pdf")).unwrap();

    let err = client
        .save(
            &id("2005.12345"),
            Artifact::Pdf,
            &dest,
            Overwrite::Never,
            |_| ControlFlow::Break(()),
        )
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled), "{err}");
    assert!(files(dir.path()).is_empty());
}

#[test]
fn a_missing_artifact_leaves_nothing_behind() {
    let server = MockServer::start(vec![]);
    let dir = tempfile::tempdir().unwrap();
    let err = save(
        &server,
        Destination::Dir(dir.path().into()),
        Overwrite::Never,
    )
    .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err}");
    assert!(files(dir.path()).is_empty());
}
