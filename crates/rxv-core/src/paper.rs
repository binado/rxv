//! Paper metadata from the arXiv API's Atom feed.

use roxmltree::{Document, Node};
use serde::Serialize;

use crate::error::{Error, Result};
use crate::id::ArxivId;

const ATOM: &str = "http://www.w3.org/2005/Atom";
const ARXIV: &str = "http://arxiv.org/schemas/atom";

/// One paper as the arXiv API describes it. Text fields have their whitespace collapsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Paper {
    /// The versioned id, e.g. `2005.12345v2`.
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    #[serde(rename = "abstract")]
    pub summary: String,
    /// RFC 3339 timestamp of the first version.
    pub published: String,
    /// RFC 3339 timestamp of this version.
    pub updated: String,
    pub primary_category: Option<String>,
    pub categories: Vec<String>,
    pub comment: Option<String>,
    pub journal_ref: Option<String>,
    pub doi: Option<String>,
    pub abs_url: String,
    pub pdf_url: String,
}

/// The papers in an API response.
pub(crate) fn parse_feed(xml: &str) -> Result<Vec<Paper>> {
    let doc = Document::parse(xml).map_err(|e| Error::Feed(e.into()))?;
    let feed = doc.root_element();
    if !feed.has_tag_name((ATOM, "feed")) {
        return Err(Error::Feed("the response is not an Atom feed".into()));
    }
    let mut papers = Vec::new();
    for entry in feed.children().filter(|n| n.has_tag_name((ATOM, "entry"))) {
        if let Some(paper) = parse_entry(entry)? {
            papers.push(paper);
        }
    }
    Ok(papers)
}

fn parse_entry(entry: Node) -> Result<Option<Paper>> {
    let id_url = text(entry, ATOM, "id").unwrap_or_default();
    if id_url.contains("/api/errors") {
        let message = text(entry, ATOM, "summary").unwrap_or(id_url);
        return Err(Error::Api(message));
    }
    // Ids that look valid but do not exist come back as an entry with no title.
    let Some(title) = text(entry, ATOM, "title") else {
        return Ok(None);
    };
    let id = id_url
        .rsplit_once("/abs/")
        .map_or(id_url.as_str(), |(_, id)| id)
        .to_owned();
    let id_parsed: ArxivId = id
        .parse()
        .map_err(|_| Error::Feed(format!("unexpected entry id `{id_url}`").into()))?;

    let attr = |name: &str| {
        entry
            .children()
            .find(|n| n.has_tag_name((ARXIV, name)))
            .and_then(|n| n.attribute("term"))
            .map(str::to_owned)
    };
    Ok(Some(Paper {
        title,
        authors: entry
            .children()
            .filter(|n| n.has_tag_name((ATOM, "author")))
            .filter_map(|n| text(n, ATOM, "name"))
            .collect(),
        summary: text(entry, ATOM, "summary").unwrap_or_default(),
        published: text(entry, ATOM, "published").unwrap_or_default(),
        updated: text(entry, ATOM, "updated").unwrap_or_default(),
        primary_category: attr("primary_category"),
        categories: entry
            .children()
            .filter(|n| n.has_tag_name((ATOM, "category")))
            .filter_map(|n| n.attribute("term").map(str::to_owned))
            .collect(),
        comment: text(entry, ARXIV, "comment"),
        journal_ref: text(entry, ARXIV, "journal_ref"),
        doi: text(entry, ARXIV, "doi"),
        abs_url: id_parsed.abs_url(),
        pdf_url: id_parsed.pdf_url(),
        id,
    }))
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
