//! Metadata preserved from the arXiv query and announcement feeds.

use atom_syndication::{Entry, Feed, FixedDateTime};
use jiff::{Timestamp, ZonedDateTime, tz::Offset};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{AnnouncementKind, ArxivId, Error, Result, id::split_version};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArticleFields {
    pub id: ArxivId,
    pub title: String,
    pub authors: Vec<Author>,
    #[serde(rename = "abstract")]
    pub abstract_text: String,
    pub categories: Vec<Category>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    pub affiliations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub term: String,
    pub scheme: Option<String>,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub href: String,
    pub rel: String,
    #[serde(rename = "type")]
    pub media_type: Option<String>,
    pub title: Option<String>,
    pub hreflang: Option<String>,
    pub length: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paper {
    #[serde(flatten)]
    pub article: ArticleFields,
    /// When the first version was submitted.
    #[serde(with = "date")]
    pub published: ZonedDateTime,
    /// When this version was submitted.
    #[serde(with = "date")]
    pub updated: ZonedDateTime,
    pub primary_category: Option<Category>,
    pub comment: Option<String>,
    pub journal_ref: Option<String>,
    pub doi: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    #[serde(flatten)]
    pub article: ArticleFields,
    /// When arXiv announced this update.
    #[serde(default, with = "optional_date")]
    pub announced_at: Option<ZonedDateTime>,
    /// When arXiv generated the feed entry.
    #[serde(default, with = "optional_date")]
    pub updated: Option<ZonedDateTime>,
    pub kind: AnnouncementKind,
    pub rights_url: Option<String>,
    pub journal_ref: Option<String>,
    pub doi: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedMetadata {
    pub id: Option<String>,
    pub title: Option<String>,
    #[serde(default, with = "optional_date")]
    pub updated: Option<ZonedDateTime>,
    pub self_link: Option<Link>,
    pub subtitle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pagination {
    pub total_results: Option<u64>,
    pub start_index: Option<u64>,
    pub items_per_page: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchPage {
    pub feed: FeedMetadata,
    pub pagination: Pagination,
    pub papers: Vec<Paper>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnouncementFeed {
    pub feed: FeedMetadata,
    pub announcements: Vec<Announcement>,
}

impl ArticleFields {
    pub(crate) fn from_entry(
        entry: &Entry,
        id: ArxivId,
        title: String,
        authors: Vec<Author>,
        abstract_text: String,
    ) -> Self {
        Self {
            id,
            title,
            authors,
            abstract_text,
            categories: entry
                .categories
                .iter()
                .filter_map(|category| {
                    Some(Category {
                        term: crate::atom::normalized(&category.term)?,
                        scheme: category.scheme.clone(),
                        label: category.label.clone(),
                    })
                })
                .collect(),
            links: entry.links.iter().map(Link::from).collect(),
        }
    }
}

impl From<&atom_syndication::Link> for Link {
    fn from(link: &atom_syndication::Link) -> Self {
        Self {
            href: link.href.clone(),
            rel: link.rel.clone(),
            media_type: link.mime_type.clone(),
            title: link.title.clone(),
            hreflang: link.hreflang.clone(),
            length: link.length.clone(),
        }
    }
}

impl From<&Feed> for FeedMetadata {
    fn from(feed: &Feed) -> Self {
        Self {
            id: crate::atom::normalized(&feed.id),
            title: crate::atom::normalized(&feed.title.value),
            updated: optional_timestamp(feed.updated),
            self_link: feed
                .links
                .iter()
                .find(|link| link.rel == "self")
                .map(Link::from),
            subtitle: feed
                .subtitle
                .as_ref()
                .and_then(|text| crate::atom::normalized(&text.value)),
        }
    }
}

impl From<Paper> for crate::Paper {
    fn from(paper: Paper) -> Self {
        let ArticleFields {
            id,
            title,
            authors,
            abstract_text,
            categories,
            ..
        } = paper.article;
        Self {
            abs_url: id.abs_url(),
            pdf_url: id.pdf_url(),
            id,
            title,
            authors: authors.into_iter().map(|author| author.name).collect(),
            summary: abstract_text,
            published: paper.published,
            updated: paper.updated,
            primary_category: paper.primary_category.map(|category| category.term),
            categories: categories
                .into_iter()
                .map(|category| category.term)
                .collect(),
            comment: paper.comment,
            journal_ref: paper.journal_ref,
            doi: paper.doi,
        }
    }
}

impl From<Announcement> for crate::Announcement {
    fn from(entry: Announcement) -> Self {
        let ArticleFields {
            id,
            title,
            authors,
            abstract_text,
            categories,
            ..
        } = entry.article;
        Self {
            id,
            title,
            authors: authors.into_iter().map(|author| author.name).collect(),
            summary: abstract_text,
            categories: categories
                .into_iter()
                .map(|category| category.term)
                .collect(),
            kind: entry.kind,
        }
    }
}

/// Selects the requested versions in input order from upstream lookup results.
pub fn resolve_papers(ids: &[ArxivId], entries: &[Paper]) -> Result<Vec<Paper>> {
    ids.iter()
        .map(|id| {
            let (base, version) = split_version(id.as_str());
            entries
                .iter()
                .filter_map(|paper| {
                    let (entry_base, entry_version) = split_version(paper.article.id.as_str());
                    (entry_base == base && (version.is_none() || entry_version == version))
                        .then_some((entry_version, paper))
                })
                .max_by_key(|(version, _)| version.map(|v| (v.len(), v)))
                .map(|(_, paper)| paper.clone())
                .ok_or_else(|| Error::NotFound(id.clone()))
        })
        .collect()
}

pub(crate) fn feed_timestamp(
    date: FixedDateTime,
) -> std::result::Result<ZonedDateTime, jiff::Error> {
    let instant = Timestamp::new(date.timestamp(), date.timestamp_subsec_nanos() as i32)?;
    let offset = Offset::from_seconds(date.offset().local_minus_utc())?;
    Ok(instant.to_zoned_datetime(offset.to_time_zone()))
}

pub(crate) fn optional_timestamp(date: FixedDateTime) -> Option<ZonedDateTime> {
    feed_timestamp(date)
        .ok()
        .filter(|date| date.timestamp() != Timestamp::UNIX_EPOCH)
}

fn parse_date<E: serde::de::Error>(value: &str) -> std::result::Result<ZonedDateTime, E> {
    let date = value.parse().map_err(E::custom)?;
    feed_timestamp(date).map_err(E::custom)
}

pub(crate) mod date {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        date: &ZonedDateTime,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let timestamp = date.timestamp();
        if date.offset() == Offset::UTC {
            serializer.collect_str(&timestamp)
        } else {
            serializer.collect_str(&timestamp.display_with_offset(date.offset()))
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<ZonedDateTime, D::Error> {
        parse_date(&String::deserialize(deserializer)?)
    }
}

mod optional_date {
    use super::*;

    #[derive(Serialize)]
    struct Date<'a>(#[serde(serialize_with = "date::serialize")] &'a ZonedDateTime);

    pub(super) fn serialize<S: Serializer>(
        value: &Option<ZonedDateTime>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        value.as_ref().map(Date).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<ZonedDateTime>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .as_deref()
            .map(parse_date)
            .transpose()
    }
}
