//! Entries in the latest arXiv category announcement batch.

use serde::{Deserialize, Serialize};

use crate::atom::{self, ARXIV, DC, normalized};
use crate::error::{Error, Result};
use crate::id::{ArxivId, split_version};
use crate::metadata::{
    self, AnnouncementFeed, ArticleFields, Author, feed_timestamp, optional_timestamp,
};

/// One paper announced in a category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Announcement {
    /// The version announced by arXiv.
    pub id: ArxivId,
    pub title: String,
    pub authors: Vec<String>,
    #[serde(rename = "abstract")]
    pub summary: String,
    pub categories: Vec<String>,
    pub kind: AnnouncementKind,
}

/// Why arXiv included a paper in this category's announcement batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnnouncementKind {
    New,
    Cross,
    Replace,
    ReplaceCross,
}

impl AnnouncementKind {
    /// The kind as written in the arXiv feed.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Cross => "cross",
            Self::Replace => "replace",
            Self::ReplaceCross => "replace-cross",
        }
    }
}

pub(crate) fn parse_announcements(xml: &str) -> Result<AnnouncementFeed> {
    let feed = atom::parse(xml)?;
    let announcements = feed
        .entries
        .iter()
        .map(|entry| {
            let invalid = |field: &str| {
                Error::Feed(format!("announcement `{}` has no valid {field}", entry.id).into())
            };
            let id = entry
                .id
                .trim()
                .strip_prefix("oai:arXiv.org:")
                .and_then(|id| id.parse::<ArxivId>().ok())
                .filter(|id| split_version(id.as_str()).1.is_some())
                .ok_or_else(|| invalid("versioned ID"))?;
            let title = normalized(&entry.title.value).ok_or_else(|| invalid("title"))?;
            let extension = |namespace, name| {
                atom::extension(
                    &entry.extensions,
                    &[&entry.namespaces, &feed.namespaces],
                    namespace,
                    name,
                )
            };
            let text = |namespace, name| normalized(extension(namespace, name)?.value.as_deref()?);
            let dc = |name| {
                extension(DC, name).or_else(|| entry.extensions.get("dc")?.get(name)?.first())
            };
            let authors = dc("creator")
                .and_then(|element| element.value.as_deref())
                .map(|creators| {
                    creators
                        .split(',')
                        .filter_map(normalized)
                        .map(|name| Author {
                            name,
                            affiliations: Vec::new(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let summary = entry
                .summary
                .as_ref()
                .and_then(|text| {
                    let body = text
                        .value
                        .split_once("Abstract:")
                        .map_or(text.value.as_str(), |(_, rest)| rest);
                    normalized(body)
                })
                .unwrap_or_default();
            let kind =
                extension(ARXIV, "announce_type").and_then(|element| element.value.as_deref());
            let kind = match kind {
                Some("new") => AnnouncementKind::New,
                Some("cross") => AnnouncementKind::Cross,
                Some("replace") => AnnouncementKind::Replace,
                Some("replace-cross") => AnnouncementKind::ReplaceCross,
                _ => return Err(invalid("announcement type")),
            };
            Ok(metadata::Announcement {
                article: ArticleFields::from_entry(entry, id, title, authors, summary),
                announced_at: entry.published.and_then(|date| feed_timestamp(date).ok()),
                updated: optional_timestamp(entry.updated),
                kind,
                rights_url: dc("rights").and_then(|element| normalized(element.value.as_deref()?)),
                journal_ref: text(ARXIV, "journal_reference"),
                doi: text(ARXIV, "DOI"),
            })
        })
        .collect::<Result<_>>()?;
    Ok(AnnouncementFeed {
        feed: (&feed).into(),
        announcements,
    })
}
