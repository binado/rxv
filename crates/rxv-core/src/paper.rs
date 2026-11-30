//! Paper metadata from the arXiv API's Atom feed.

use std::{collections::BTreeMap, str::FromStr};

use atom_syndication::Entry;
use jiff::{Timestamp, ZonedDateTime};
use serde::Serialize;
use url::Url;

use crate::atom::{self, ARXIV, normalized};
use crate::error::{Error, Result};
use crate::id::ArxivId;
use crate::metadata::{
    self, ArticleFields, Author, Category, Pagination, SearchPage, feed_timestamp,
};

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
    /// Timestamp from arXiv for the first version.
    #[serde(serialize_with = "metadata::date::serialize")]
    pub published: ZonedDateTime,
    /// Timestamp from arXiv for this version. The API parser rejects the Unix epoch
    /// because the Atom parser also uses it for a missing timestamp.
    #[serde(serialize_with = "metadata::date::serialize")]
    pub updated: ZonedDateTime,
    pub primary_category: Option<String>,
    pub categories: Vec<String>,
    pub comment: Option<String>,
    pub journal_ref: Option<String>,
    pub doi: Option<String>,
    pub abs_url: String,
    pub pdf_url: String,
}

/// Parse an API response. Blank placeholders for unknown IDs are skipped; an error
/// entry or an incomplete one fails the whole feed.
pub(crate) fn parse_feed(xml: &str, requested_start: u32) -> Result<SearchPage> {
    let feed = atom::parse(xml)?;
    let pagination_field = |name| {
        atom::extension(&feed.extensions, &[&feed.namespaces], OPENSEARCH, name)
            .and_then(|element| element.value.as_deref())
            .and_then(|value| value.trim().parse().ok())
    };
    let total = pagination_field("totalResults");
    let start_index = pagination_field("startIndex");
    if let Some(total) = total
        && total > start_index.unwrap_or(u64::from(requested_start))
        && feed.entries.is_empty()
    {
        return Err(Error::Feed(
            format!("arXiv reported {total} matches but returned none; try again shortly").into(),
        ));
    }
    let papers = feed
        .entries
        .iter()
        .filter_map(|entry| parse_entry(entry, &feed.namespaces).transpose())
        .collect::<Result<_>>()?;
    Ok(SearchPage {
        feed: (&feed).into(),
        pagination: Pagination {
            total_results: total,
            start_index,
            items_per_page: pagination_field("itemsPerPage"),
        },
        papers,
    })
}

fn parse_entry(
    entry: &Entry,
    feed_namespaces: &BTreeMap<String, String>,
) -> Result<Option<metadata::Paper>> {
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
        .map(|author| {
            let name = normalized(&author.name)?;
            let affiliations = atom::extensions(
                &author.extensions,
                &[&entry.namespaces, feed_namespaces],
                ARXIV,
                "affiliation",
            )
            .filter_map(|element| normalized(element.value.as_deref()?))
            .collect();
            Some(Author { name, affiliations })
        })
        .collect::<Option<Vec<_>>>()
        .filter(|names| !names.is_empty())
        .ok_or_else(|| incomplete("author list"))?;
    let published = entry.published.ok_or_else(|| incomplete("published"))?;
    let published = feed_timestamp(published).map_err(|_| incomplete("published"))?;
    let updated = feed_timestamp(entry.updated).map_err(|_| incomplete("updated"))?;
    if updated.timestamp() == Timestamp::UNIX_EPOCH {
        return Err(incomplete("updated"));
    }

    let extension = |name| {
        atom::extension(
            &entry.extensions,
            &[&entry.namespaces, feed_namespaces],
            ARXIV,
            name,
        )
    };
    let text = |name| normalized(extension(name)?.value.as_deref()?);
    Ok(Some(metadata::Paper {
        article: ArticleFields::from_entry(entry, id, title, authors, summary),
        published,
        updated,
        primary_category: extension("primary_category").and_then(|element| {
            Some(Category {
                term: element.attrs.get("term")?.clone(),
                scheme: element.attrs.get("scheme").cloned(),
                label: element.attrs.get("label").cloned(),
            })
        }),
        comment: text("comment"),
        journal_ref: text("journal_ref"),
        doi: text("doi"),
    }))
}
