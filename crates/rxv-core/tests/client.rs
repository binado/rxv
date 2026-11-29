//! The arXiv client against saved responses served by the in-process mock server.

use std::io::Read;

use rxv_core::testing::{MockServer, Reply};
use rxv_core::{Announcement, AnnouncementKind, Artifact, Arxiv, ArxivId, Error, Paper, Query};

const MALDACENA: &str = include_str!("fixtures/maldacena.xml");
const EMPTY: &str = include_str!("fixtures/empty.xml");
const BLANK_ENTRY: &str = include_str!("fixtures/blank_entry.xml");
const ERROR: &str = include_str!("fixtures/error.xml");
const MISSING_QUERY: &str = include_str!("fixtures/missing_query.xml");
const ATTENTION_BIBTEX: &str = include_str!("fixtures/attention.bib");

fn id(s: &str) -> ArxivId {
    s.parse().unwrap()
}

fn paper(reply: Reply, query: &str) -> Result<Paper, Error> {
    let route = format!("/api/query?id_list={query}");
    let server = MockServer::start(vec![(route, reply)]);
    let mut papers = Arxiv::with_base_url(&server.url).papers(&[id(query)])?;
    Ok(papers.remove(0))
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
            id: id("hep-th/9711200v3"),
            title: "The Large N Limit of Superconformal field theories and supergravity".into(),
            authors: vec!["Juan M. Maldacena".into()],
            summary: "We show that the large $N$ limit of certain conformal field theories in \
                      various dimensions include in their Hilbert space a sector describing \
                      supergravity on the product of Anti-deSitter spacetimes, spheres and \
                      other compact manifolds."
                .into(),
            published: "1997-11-27T22:52:59Z[+00:00]".parse().unwrap(),
            updated: "1998-01-22T21:33:16Z[+00:00]".parse().unwrap(),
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
fn arxiv_extensions_use_the_element_namespace() {
    let body = MALDACENA.replace(
        "<arxiv:doi xmlns:arxiv=\"http://arxiv.org/schemas/atom\">10.1023/A:1026654312961</arxiv:doi>",
        "<meta:doi xmlns:meta=\"urn:unrelated\">wrong</meta:doi>\
         <meta:doi xmlns:meta=\"http://arxiv.org/schemas/atom\">10.1023/A:1026654312961</meta:doi>",
    );
    let paper = paper(Reply::atom(body), "hep-th/9711200").unwrap();
    assert_eq!(paper.doi.as_deref(), Some("10.1023/A:1026654312961"));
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
    let err = paper(
        Reply::atom("<a:feed xmlns:a=\"http://www.w3.org/2005/Atom\"/>"),
        "2005.12345",
    )
    .unwrap_err();
    assert!(matches!(err, Error::Feed(_)), "{err}");
}

#[test]
fn foreign_abstract_urls_are_feed_errors() {
    for (body, query) in [(MALDACENA, "hep-th/9711200"), (BLANK_ENTRY, "2005.99999")] {
        let body = body.replace("http://arxiv.org/abs/", "http://example.com/abs/");
        let err = paper(Reply::atom(body), query).unwrap_err();
        assert!(matches!(err, Error::Feed(_)), "{err}");
    }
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
fn bibtex_returns_the_entry_as_served() {
    let server = MockServer::start(vec![(
        "/bibtex/1706.03762v2".into(),
        Reply::bytes(200, "text/plain; charset=utf-8", ATTENTION_BIBTEX.into()),
    )]);
    let entry = Arxiv::with_base_url(&server.url)
        .bibtex(&id("1706.03762v2"))
        .unwrap();
    assert_eq!(entry, ATTENTION_BIBTEX);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].header("accept-encoding"), Some("identity"));
}

#[test]
fn bibtex_maps_http_errors() {
    let server = MockServer::start(vec![
        ("/bibtex/2005.12345".into(), Reply::status(404, "missing")),
        (
            "/bibtex/hep-th/9711200v2".into(),
            Reply::status(410, "gone"),
        ),
        ("/bibtex/1706.03762v2".into(), Reply::status(503, "busy")),
    ]);
    let client = Arxiv::with_base_url(&server.url);
    for requested in [id("2005.12345"), id("hep-th/9711200v2")] {
        let err = client.bibtex(&requested).unwrap_err();
        assert!(matches!(err, Error::NotFound(found) if found == requested));
    }
    let err = client.bibtex(&id("1706.03762v2")).unwrap_err();
    assert!(matches!(err, Error::Http(503)), "{err}");
}

#[test]
#[ignore = "network"]
fn live_metadata() {
    let papers = Arxiv::new().papers(&[id("hep-th/9711200")]).unwrap();
    let paper = &papers[0];
    assert!(paper.id.as_str().starts_with("hep-th/9711200v"));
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

fn entry(id: &str) -> String {
    format!(
        "<entry><id>http://arxiv.org/abs/{id}</id><title>T</title><summary>S</summary>\
         <published>2020-01-01T00:00:00Z</published><updated>2020-01-01T00:00:00Z</updated>\
         <author><name>A</name></author></entry>"
    )
}

fn feed(entries: &[String]) -> String {
    format!(
        "<feed xmlns=\"http://www.w3.org/2005/Atom\">{}</feed>",
        entries.concat()
    )
}

/// `count` distinct IDs, their `id_list`, and a feed holding one entry for each.
fn batch(numbers: std::ops::Range<u32>) -> (Vec<ArxivId>, String, String) {
    let names: Vec<_> = numbers.map(|n| format!("2005.{n:05}")).collect();
    let entries: Vec<_> = names.iter().map(|n| entry(&format!("{n}v1"))).collect();
    (
        names.iter().map(|n| id(n)).collect(),
        names.join(","),
        feed(&entries),
    )
}

#[test]
fn papers_asks_for_more_than_ten_results_only_when_needed() {
    for (count, suffix) in [(10, ""), (11, "&max_results=11")] {
        let (ids, id_list, body) = batch(0..count);
        let server = MockServer::start(vec![(
            format!("/api/query?id_list={id_list}{suffix}"),
            Reply::atom(body),
        )]);
        let papers = Arxiv::with_base_url(&server.url).papers(&ids).unwrap();
        assert_eq!(papers.len(), ids.len());
    }
}

#[test]
fn papers_splits_large_batches_into_spaced_requests() {
    let (mut ids, first_list, first) = batch(0..100);
    let (rest, second_list, second) = batch(100..101);
    ids.extend(rest);
    let server = MockServer::start(vec![
        (
            format!("/api/query?id_list={first_list}&max_results=100"),
            Reply::atom(first),
        ),
        (
            format!("/api/query?id_list={second_list}"),
            Reply::atom(second),
        ),
    ]);
    let start = std::time::Instant::now();
    let papers = Arxiv::with_base_url(&server.url).papers(&ids).unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_secs(3));
    assert_eq!(papers.len(), 101);
    assert_eq!(papers[100].id.as_str(), "2005.00100v1");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn papers_compare_versions_as_numbers() {
    let entries = ["v9", "v10", "v2"].map(|v| entry(&format!("solv-int/9901001{v}")));
    let server = MockServer::start(vec![(
        "/api/query?id_list=solv-int/9901001,solv-int/9901001v9,solv-int/9901001v2".into(),
        Reply::atom(feed(&entries)),
    )]);
    let papers = Arxiv::with_base_url(&server.url)
        .papers(&[
            id("solv-int/9901001"),
            id("solv-int/9901001v9"),
            id("solv-int/9901001v2"),
        ])
        .unwrap();
    let versions: Vec<_> = papers.iter().map(|paper| paper.id.as_str()).collect();
    assert_eq!(
        versions,
        [
            "solv-int/9901001v10",
            "solv-int/9901001v9",
            "solv-int/9901001v2"
        ]
    );
}

#[test]
fn an_empty_batch_makes_no_request() {
    let server = MockServer::start(Vec::new());
    assert!(
        Arxiv::with_base_url(&server.url)
            .papers(&[])
            .unwrap()
            .is_empty()
    );
    assert!(server.requests().is_empty());
}

#[test]
fn a_blank_placeholder_does_not_hide_later_entries() {
    let blank = "<entry><id>http://arxiv.org/abs/2005.00002</id><title/></entry>".to_owned();
    let body = feed(&[blank, entry("2005.00001v1")]);
    let server = MockServer::start(vec![(
        "/api/query?id_list=2005.00002,2005.00001".into(),
        Reply::atom(body),
    )]);
    let err = Arxiv::with_base_url(&server.url)
        .papers(&[id("2005.00002"), id("2005.00001")])
        .unwrap_err();
    assert!(
        matches!(&err, Error::NotFound(id) if id.as_str() == "2005.00002"),
        "{err}"
    );
}

#[test]
fn incomplete_entries_are_feed_errors() {
    let complete = entry("2005.00001v1");
    for (from, to) in [
        ("<title>T</title>", ""),
        ("<summary>S</summary>", ""),
        ("<author><name>A</name></author>", ""),
        ("</author>", "</author><author><name> </name></author>"),
        ("<published>2020-01-01T00:00:00Z</published>", ""),
        ("<published>2020", "<published>not-a-date"),
        ("<published>2020-01", "<published>2020-99"),
        ("<updated>2020-01-01T00:00:00Z</updated>", ""),
        ("<updated>2020-01", "<updated>2020-99"),
        ("<updated>2020-01-01T00:00:00Z</updated>", "<updated/>"),
        (
            "<updated>2020-01-01T00:00:00Z",
            "<updated>1970-01-01T00:00:00Z",
        ),
    ] {
        let body = feed(&[complete.replace(from, to)]);
        let err = paper(Reply::atom(body), "2005.00001").unwrap_err();
        assert!(matches!(err, Error::Feed(_)), "{from} -> {to}: {err}");
    }
}

#[test]
fn paper_keeps_timestamp_offsets() {
    let body = entry("2005.00001v1").replace(
        "<published>2020-01-01T00:00:00Z",
        "<published>1969-12-31T19:00:00-05:00",
    );
    let paper = paper(Reply::atom(feed(&[body])), "2005.00001").unwrap();
    assert_eq!(paper.published.timestamp(), jiff::Timestamp::UNIX_EPOCH);
    assert_eq!(paper.published.offset().seconds(), -5 * 3600);
    assert_eq!(
        paper.updated.timestamp().to_string(),
        "2020-01-01T00:00:00Z"
    );
}

#[test]
fn matches_without_entries_are_a_feed_error() {
    let body = include_str!("fixtures/search.xml");
    let header = &body[..body.find("<entry>").unwrap()];
    let server = MockServer::start(vec![(
        "/api/query?search_query=q&max_results=1".into(),
        Reply::atom(format!("{header}</feed>")),
    )]);
    let err = Arxiv::with_base_url(&server.url)
        .search("q", 1)
        .unwrap_err();
    assert!(matches!(err, Error::Feed(_)), "{err}");
}

#[test]
fn failed_requests_keep_arxivs_explanation() {
    let reply = Reply::bytes(400, "application/atom+xml", MISSING_QUERY.into());
    let err = paper(reply, "2005.12345").unwrap_err();
    assert_eq!(
        err.to_string(),
        "arXiv API error: Either a search_query or id_list must be specified for the classic API."
    );
}

#[test]
fn search_rejects_bad_input_without_a_request() {
    let server = MockServer::start(Vec::new());
    let arxiv = Arxiv::with_base_url(&server.url);
    for query in ["", "   "] {
        assert!(matches!(arxiv.search(query, 10), Err(Error::BlankQuery)));
    }
    for limit in [0, Arxiv::MAX_SEARCH_RESULTS + 1] {
        assert!(matches!(
            arxiv.search("q", limit),
            Err(Error::SearchLimit(got)) if got == limit
        ));
    }
    assert!(server.requests().is_empty());
}

#[test]
fn daily_feed_rejects_invalid_categories_without_a_request() {
    let server = MockServer::start(Vec::new());
    let arxiv = Arxiv::with_base_url(&server.url);
    for category in ["cs LG", ""] {
        assert!(matches!(
            arxiv.feed(category, None),
            Err(Error::InvalidCategory)
        ));
    }
    assert!(server.requests().is_empty());
}

fn daily_feed_route(offset: usize) -> String {
    format!(
        "/api/query?search_query=cat%3Acs.LG+AND+submittedDate%3A%5B202001010000+TO+202001012359%5D&start={offset}&max_results=2000&sortBy=submittedDate&sortOrder=descending"
    )
}

#[test]
fn daily_feed_fetches_all_pages() {
    let page = |id| {
        let total = "<os:totalResults xmlns:os=\"http://a9.com/-/spec/opensearch/1.1/\">2</os:totalResults>";
        Reply::atom(feed(&[total.into(), entry(id)]))
    };
    let server = MockServer::start(vec![
        (daily_feed_route(0), page("2001.00002v1")),
        (daily_feed_route(1), page("2001.00001v1")),
    ]);
    let started = std::time::Instant::now();
    let papers = Arxiv::with_base_url(&server.url)
        .feed("cs.LG", Some("2020-01-01".parse().unwrap()))
        .unwrap();
    assert_eq!(papers.len(), 2);
    assert_eq!(papers[0].id.as_str(), "2001.00002v1");
    assert_eq!(papers[1].id.as_str(), "2001.00001v1");
    assert!(started.elapsed() >= std::time::Duration::from_secs(3));
}

#[test]
fn daily_feed_rejects_unusable_pagination() {
    let entry = entry("2001.00001v1");
    for (metadata, expected) in [
        ("", "valid total result count"),
        (
            "<os:totalResults>unknown</os:totalResults>",
            "valid total result count",
        ),
        ("<os:totalResults>0</os:totalResults>", "more papers"),
        (
            "<os:totalResults>1</os:totalResults><os:startIndex/>",
            "invalid OpenSearch startIndex",
        ),
        (
            "<os:totalResults>1</os:totalResults><os:startIndex>1</os:startIndex>",
            "expected 0",
        ),
    ] {
        let body = paginated_feed(metadata, &entry);
        let server = MockServer::start(vec![(daily_feed_route(0), Reply::atom(body))]);
        let err = Arxiv::with_base_url(&server.url)
            .feed("cs.LG", Some("2020-01-01".parse().unwrap()))
            .unwrap_err();
        assert_feed_error(err, expected);
        assert_eq!(server.requests().len(), 1);
    }
}

#[test]
fn daily_feed_rejects_a_changed_total() {
    let page = |total, paper_id| {
        Reply::atom(paginated_feed(
            &format!("<os:totalResults>{total}</os:totalResults>"),
            &entry(paper_id),
        ))
    };
    let server = MockServer::start(vec![
        (daily_feed_route(0), page(2, "2001.00002v1")),
        (daily_feed_route(1), page(3, "2001.00001v1")),
    ]);
    let err = Arxiv::with_base_url(&server.url)
        .feed("cs.LG", Some("2020-01-01".parse().unwrap()))
        .unwrap_err();
    assert_feed_error(err, "changed the total result count");
}

fn paginated_feed(metadata: &str, entries: &str) -> String {
    format!(
        "<feed xmlns=\"http://www.w3.org/2005/Atom\" xmlns:os=\"http://a9.com/-/spec/opensearch/1.1/\">{metadata}{entries}</feed>"
    )
}

fn assert_feed_error(err: Error, expected: &str) {
    let Error::Feed(source) = err else {
        panic!("expected a feed error, got {err}");
    };
    assert!(source.to_string().contains(expected), "{source}");
}

#[test]
fn announcements_preserve_feed_order_and_versions() {
    use AnnouncementKind::{Cross, New, Replace, ReplaceCross};

    let server = MockServer::start(vec![(
        "/atom/cs.LG".into(),
        Reply::atom(include_str!("fixtures/announcements.xml")),
    )]);
    let announcements = Arxiv::with_base_url(&server.url)
        .announcements("cs.LG")
        .unwrap();
    let expected = [
        ("2601.00001v1", "New paper", New),
        ("2601.00002v1", "Cross-listed paper", Cross),
        ("cs.LG/0701001v3", "Revised paper", Replace),
        ("2203.01250v3", "Cross-listed revision", ReplaceCross),
    ]
    .map(|(paper_id, title, kind)| Announcement {
        id: id(paper_id),
        title: title.into(),
        kind,
    });
    assert_eq!(announcements, expected);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn announcements_accept_empty_feeds_and_reject_invalid_categories() {
    let server = MockServer::start(vec![("/atom/hep-th".into(), Reply::atom(feed(&[])))]);
    let arxiv = Arxiv::with_base_url(&server.url);
    assert!(arxiv.announcements("hep-th").unwrap().is_empty());
    assert!(matches!(
        arxiv.announcements("cs/LG"),
        Err(Error::InvalidCategory)
    ));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn announcements_reject_invalid_required_fields() {
    let fixture = include_str!("fixtures/announcements.xml");
    for (from, to, field) in [
        (
            "oai:arXiv.org:2601.00001v1",
            "oai:arXiv.org:2601.00001",
            "versioned ID",
        ),
        ("New\n      paper", "", "title"),
        (
            ">new</arxiv:announce_type>",
            ">unknown</arxiv:announce_type>",
            "announcement type",
        ),
    ] {
        let server = MockServer::start(vec![(
            "/atom/cs.LG".into(),
            Reply::atom(fixture.replace(from, to)),
        )]);
        let err = Arxiv::with_base_url(&server.url)
            .announcements("cs.LG")
            .unwrap_err();
        assert_feed_error(err, field);
    }
}

#[test]
fn list_dispatches_each_query() {
    let total =
        "<os:totalResults xmlns:os=\"http://a9.com/-/spec/opensearch/1.1/\">1</os:totalResults>";
    let cases = [
        (
            Query::Search {
                query: "ti:x".into(),
                limit: Query::DEFAULT_SEARCH_LIMIT,
            },
            "/api/query?search_query=ti%3Ax&max_results=10".to_owned(),
        ),
        (
            Query::Feed {
                category: "gr-qc".into(),
                date: Some("2020-01-01".parse().unwrap()),
            },
            "/api/query?search_query=cat%3Agr-qc+AND+submittedDate%3A%5B202001010000+TO+202001012359%5D&start=0&max_results=2000&sortBy=submittedDate&sortOrder=descending".to_owned(),
        ),
        (
            Query::Papers(vec![id("2001.00001")]),
            "/api/query?id_list=2001.00001".to_owned(),
        ),
    ];
    for (query, route) in cases {
        let body = feed(&[total.into(), entry("2001.00001v1")]);
        let server = MockServer::start(vec![(route, Reply::atom(body))]);
        let papers = Arxiv::with_base_url(&server.url).list(&query).unwrap();
        assert_eq!(papers.len(), 1, "{query}");
        assert_eq!(papers[0].id.as_str(), "2001.00001v1");
    }
}
