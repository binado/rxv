//! Paper metadata from the arXiv API's Atom feed.

use std::str::FromStr;

use roxmltree::{Document, Node};
use serde::Serialize;
use url::Url;

use crate::error::{Error, Result};
use crate::id::ArxivId;

const ATOM: &str = "http://www.w3.org/2005/Atom";
const ARXIV: &str = "http://arxiv.org/schemas/atom";
const OPENSEARCH: &str = "http://a9.com/-/spec/opensearch/1.1/";

/// Normalized metadata from one arXiv Atom entry, with whitespace collapsed in text fields.
///
/// The parser checks only the `YYYY-` prefix of arXiv timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Paper {
    /// The versioned id, e.g. `2005.12345v2`.
    pub id: ArxivId,
    pub title: String,
    pub authors: Vec<String>,
    #[serde(rename = "abstract")]
    pub summary: String,
    /// Timestamp string from arXiv for the first version.
    pub published: String,
    /// Timestamp string from arXiv for this version.
    pub updated: String,
    pub primary_category: Option<String>,
    pub categories: Vec<String>,
    pub comment: Option<String>,
    pub journal_ref: Option<String>,
    pub doi: Option<String>,
    pub abs_url: String,
    pub pdf_url: String,
}

pub(crate) struct Feed {
    pub papers: Vec<Paper>,
    pub total: Option<usize>,
}

/// Parse an API response. Blank placeholders for unknown IDs are skipped; an error
/// entry or an incomplete one fails the whole feed.
pub(crate) fn parse_feed(xml: &str) -> Result<Feed> {
    let doc = Document::parse(xml).map_err(|e| Error::Feed(e.into()))?;
    let feed = doc.root_element();
    if !feed.has_tag_name((ATOM, "feed")) {
        return Err(Error::Feed("the response is not an Atom feed".into()));
    }
    let entries: Vec<_> = feed
        .children()
        .filter(|n| n.has_tag_name((ATOM, "entry")))
        .collect();
    let total = text(feed, OPENSEARCH, "totalResults").and_then(|n| n.parse::<usize>().ok());
    if let Some(total @ 1..) = total
        && entries.is_empty()
    {
        return Err(Error::Feed(
            format!("arXiv reported {total} matches but returned none; try again shortly").into(),
        ));
    }
    let papers = entries
        .into_iter()
        .filter_map(|entry| parse_entry(entry).transpose())
        .collect::<Result<_>>()?;
    Ok(Feed { papers, total })
}

fn parse_entry(entry: Node) -> Result<Option<Paper>> {
    let id_url = text(entry, ATOM, "id").unwrap_or_default();
    if id_url.contains("/api/errors") {
        let message = text(entry, ATOM, "summary").unwrap_or(id_url);
        return Err(Error::Api(message));
    }
    let id = ArxivId::from_str(&id_url)
        .map_err(|_| Error::Feed(format!("unexpected entry id `{id_url}`").into()))?;
    let title = text(entry, ATOM, "title");
    let summary = text(entry, ATOM, "summary");
    let authors: Vec<_> = entry
        .children()
        .filter(|n| n.has_tag_name((ATOM, "author")))
        .map(|n| text(n, ATOM, "name"))
        .collect();
    if title.is_none()
        && summary.is_none()
        && authors.is_empty()
        && Url::parse(&id_url).is_ok_and(|url| url.path().starts_with("/abs/"))
    {
        return Ok(None);
    }
    let incomplete =
        |field: &str| Error::Feed(format!("entry `{id_url}` has no valid {field}").into());
    let title = title.ok_or_else(|| incomplete("title"))?;
    let summary = summary.ok_or_else(|| incomplete("summary"))?;
    let authors = authors
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .filter(|names| !names.is_empty())
        .ok_or_else(|| incomplete("author list"))?;
    let date = |name: &str| {
        text(entry, ATOM, name)
            .filter(|date| starts_with_year(date))
            .ok_or_else(|| incomplete(name))
    };
    let (published, updated) = (date("published")?, date("updated")?);

    let attr = |name: &str| {
        entry
            .children()
            .find(|n| n.has_tag_name((ARXIV, name)))
            .and_then(|n| n.attribute("term"))
            .map(str::to_owned)
    };
    Ok(Some(Paper {
        title,
        authors,
        summary,
        published,
        updated,
        primary_category: attr("primary_category"),
        categories: entry
            .children()
            .filter(|n| n.has_tag_name((ATOM, "category")))
            .filter_map(|n| n.attribute("term").map(str::to_owned))
            .collect(),
        comment: text(entry, ARXIV, "comment"),
        journal_ref: text(entry, ARXIV, "journal_ref"),
        doi: text(entry, ARXIV, "doi"),
        abs_url: id.abs_url(),
        pdf_url: id.pdf_url(),
        id,
    }))
}

fn starts_with_year(date: &str) -> bool {
    matches!(date.as_bytes(), [a, b, c, d, b'-', ..] if [a, b, c, d].iter().all(|b| b.is_ascii_digit()))
}

/// The whitespace-collapsed text of the first `ns:name` child, if present and nonempty.
fn text(node: Node, ns: &str, name: &str) -> Option<String> {
    let child = node.children().find(|n| n.has_tag_name((ns, name)))?;
    let text = child
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}
