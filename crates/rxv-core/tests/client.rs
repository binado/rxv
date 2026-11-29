//! The arXiv client against saved responses served by the in-process mock server.

use std::io::Read;

use rxv_core::testing::{MockServer, Reply};
use rxv_core::{Artifact, Arxiv, ArxivId, Error, Paper};

const MALDACENA: &str = include_str!("fixtures/maldacena.xml");
const EMPTY: &str = include_str!("fixtures/empty.xml");
const BLANK_ENTRY: &str = include_str!("fixtures/blank_entry.xml");
const ERROR: &str = include_str!("fixtures/error.xml");

fn id(s: &str) -> ArxivId {
    s.parse().unwrap()
}

fn paper(reply: Reply, query: &str) -> Result<Paper, Error> {
    let route = format!("/api/query?id_list={query}");
    let server = MockServer::start(vec![(route, reply)]);
    Arxiv::with_base_url(&server.url).paper(&id(query))
}

fn download(reply: Reply, artifact: Artifact) -> Result<Vec<u8>, Error> {
    let route = match artifact {
        Artifact::Pdf => "/pdf/2005.12345v1",
        Artifact::Source => "/src/2005.12345v1",
    };
    let server = MockServer::start(vec![(route.into(), reply)]);
    let mut out = Vec::new();
    Arxiv::with_base_url(&server.url)
        .download(&id("2005.12345v1"), artifact)?
        .read_to_end(&mut out)
        .unwrap();
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].header("accept-encoding"), Some("identity"));
    assert_eq!(
        requests[0].header("user-agent"),
        Some(concat!("rxv/", env!("CARGO_PKG_VERSION")))
    );
    Ok(out)
}

#[test]
fn paper_parses_the_feed_entry() {
    let paper = paper(Reply::atom(MALDACENA), "hep-th/9711200").unwrap();
    assert_eq!(
        paper,
        Paper {
            id: "hep-th/9711200v3".into(),
            title: "The Large N Limit of Superconformal field theories and supergravity".into(),
            authors: vec!["Juan M. Maldacena".into()],
            summary: "We show that the large $N$ limit of certain conformal field theories in \
                      various dimensions include in their Hilbert space a sector describing \
                      supergravity on the product of Anti-deSitter spacetimes, spheres and \
                      other compact manifolds."
                .into(),
            published: "1997-11-27T22:52:59Z".into(),
            updated: "1998-01-22T21:33:16Z".into(),
            primary_category: Some("hep-th".into()),
            categories: vec!["hep-th".into()],
            comment: Some(
                "20 pages, harvmac, v2: section on AdS_2 corrected, references added, v3: \
                 more references added"
                    .into()
            ),
            journal_ref: Some("Adv.Theor.Math.Phys.2:231-252,1998".into()),
            doi: Some("10.1023/A:1026654312961".into()),
            abs_url: "https://arxiv.org/abs/hep-th/9711200v3".into(),
            pdf_url: "https://arxiv.org/pdf/hep-th/9711200v3".into(),
        }
    );
}

#[test]
fn missing_papers_are_not_found() {
    for body in [EMPTY, BLANK_ENTRY] {
        let err = paper(Reply::atom(body), "2005.99999").unwrap_err();
        assert!(
            matches!(&err, Error::NotFound(id) if id.as_str() == "2005.99999"),
            "{err}"
        );
    }
}

#[test]
fn api_errors_carry_the_message() {
    let err = paper(Reply::atom(ERROR), "2005.12345").unwrap_err();
    assert_eq!(
        err.to_string(),
        "arXiv API error: incorrect id format for 2005.12345"
    );
}

#[test]
fn bad_responses_are_errors() {
    let err = paper(Reply::status(503, "busy"), "2005.12345").unwrap_err();
    assert!(matches!(err, Error::Http(503)), "{err}");
    let err = paper(Reply::atom("<html>"), "2005.12345").unwrap_err();
    assert!(matches!(err, Error::Feed(_)), "{err}");
    let err = paper(Reply::atom("<rss/>"), "2005.12345").unwrap_err();
    assert!(matches!(err, Error::Feed(_)), "{err}");
}

#[test]
fn download_streams_bytes_as_served() {
    let bytes = b"%PDF-1.5\n\x00\xff".to_vec();
    let pdf = Reply::bytes(200, "application/pdf", bytes.clone());
    assert_eq!(download(pdf, Artifact::Pdf).unwrap(), bytes);
    let gz = vec![0x1f, 0x8b, 0x08, 0x00];
    let source = Reply::bytes(200, "application/gzip", gz.clone());
    assert_eq!(download(source, Artifact::Source).unwrap(), gz);
}

#[test]
fn download_maps_missing_artifacts() {
    let err = download(Reply::status(404, ""), Artifact::Pdf).unwrap_err();
    assert_eq!(err.to_string(), "arXiv has no paper 2005.12345v1");
    let err = download(Reply::status(404, ""), Artifact::Source).unwrap_err();
    assert_eq!(err.to_string(), "arXiv has no source for 2005.12345v1");
    let err = download(Reply::status(500, ""), Artifact::Source).unwrap_err();
    assert!(matches!(err, Error::Http(500)), "{err}");
}

#[test]
#[ignore = "network"]
fn live_metadata() {
    let paper = Arxiv::new().paper(&id("hep-th/9711200")).unwrap();
    assert!(paper.id.starts_with("hep-th/9711200v"));
    assert_eq!(paper.authors, ["Juan M. Maldacena"]);
}

#[test]
fn papers_match_each_requested_id_and_version() {
    let server = MockServer::start(vec![(
        "/api/query?id_list=2005.12345,hep-th/9711200,hep-th/9711200v2,hep-th/9711200v2".into(),
        Reply::atom(include_str!("fixtures/batch.xml")),
    )]);
    let papers = Arxiv::with_base_url(&server.url)
        .papers(&[
            id("2005.12345"),
            id("hep-th/9711200"),
            id("hep-th/9711200v2"),
            id("hep-th/9711200v2"),
        ])
        .unwrap();
    let ids: Vec<_> = papers.iter().map(|paper| paper.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "2005.12345v1",
            "hep-th/9711200v3",
            "hep-th/9711200v2",
            "hep-th/9711200v2"
        ]
    );
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn paper_rejects_a_different_version() {
    let err = paper(Reply::atom(MALDACENA), "hep-th/9711200v2").unwrap_err();
    assert!(matches!(&err, Error::NotFound(id) if id.as_str() == "hep-th/9711200v2"));
}
