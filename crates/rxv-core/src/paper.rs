//! Paper metadata from the arXiv API's Atom feed.

use std::str::FromStr;

use atom_syndication::Entry;
use roxmltree::Node;
use serde::Serialize;
use url::Url;

use crate::atom::{ARXIV, ATOM, AtomFeed, child, extension_field, node_text, normalized};
use crate::error::{Error, Result};
use crate::id::ArxivId;

const OPENSEARCH: &str = "http://a9.com/-/spec/opensearch/1.1/";

/// Normalized metadata from one arXiv Atom entry, with whitespace collapsed in text fields.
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
    pub start: Option<String>,
}

/// Parse an API response. Blank placeholders for unknown IDs are skipped; an error
/// entry or an incomplete one fails the whole feed.
pub(crate) fn parse_feed(xml: &str) -> Result<Feed> {
    let atom = AtomFeed::parse(xml)?;
    let pagination =
        |name| extension_field(&atom.feed.extensions, atom.root(), OPENSEARCH, name, None);
    let total = pagination("totalResults").and_then(|n| n.parse().ok());
    if let Some(total @ 1..) = total
        && atom.feed.entries.is_empty()
    {
        return Err(Error::Feed(
            format!("arXiv reported {total} matches but returned none; try again shortly").into(),
        ));
    }
    let papers = atom
        .entries()
        .filter_map(|(entry, source)| parse_entry(entry, source).transpose())
        .collect::<Result<_>>()?;
    let start = child(atom.root(), OPENSEARCH, "startIndex")
        .map(|_| pagination("startIndex").unwrap_or_default());
    Ok(Feed {
        papers,
        total,
        start,
    })
}

fn parse_entry(entry: &Entry, source: Node<'_, '_>) -> Result<Option<Paper>> {
    let id_url = entry.id.trim();
    let summary = entry
        .summary
        .as_ref()
        .and_then(|value| normalized(&value.value));
    if id_url.contains("/api/errors") {
        return Err(Error::Api(summary.unwrap_or_else(|| id_url.to_owned())));
    }
    let id = ArxivId::from_str(id_url)
        .map_err(|_| Error::Feed(format!("unexpected entry id `{id_url}`").into()))?;
    let title = normalized(&entry.title.value);
    if title.is_none()
        && summary.is_none()
        && entry.authors.is_empty()
        && Url::parse(id_url).is_ok_and(|url| url.path().starts_with("/abs/"))
    {
        return Ok(None);
    }
    let incomplete =
        |field: &str| Error::Feed(format!("entry `{id_url}` has no valid {field}").into());
    let title = title.ok_or_else(|| incomplete("title"))?;
    let summary = summary.ok_or_else(|| incomplete("summary"))?;
    let authors = entry
        .authors
        .iter()
        .map(|author| normalized(&author.name))
        .collect::<Option<Vec<_>>>()
        .filter(|names| !names.is_empty())
        .ok_or_else(|| incomplete("author list"))?;
    let date = |name: &str| {
        child(source, ATOM, name)
            .map(node_text)
            .map(|text| text.trim().to_owned())
            .filter(|date| date.parse::<jiff::Timestamp>().is_ok())
            .ok_or_else(|| incomplete(name))
    };
    let (published, updated) = (date("published")?, date("updated")?);

    let extension =
        |name, attribute| extension_field(&entry.extensions, source, ARXIV, name, attribute);
    Ok(Some(Paper {
        title,
        authors,
        summary,
        published,
        updated,
        primary_category: extension("primary_category", Some("term")),
        categories: entry
            .categories
            .iter()
            .filter(|category| !category.term.is_empty())
            .map(|category| category.term.clone())
            .collect(),
        comment: extension("comment", None),
        journal_ref: extension("journal_ref", None),
        doi: extension("doi", None),
        abs_url: id.abs_url(),
        pdf_url: id.pdf_url(),
        id,
    }))
}
