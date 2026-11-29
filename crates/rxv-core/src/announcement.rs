//! Entries in the latest arXiv category announcement batch.

use serde::Serialize;

use crate::atom::{self, ARXIV, normalized};
use crate::error::{Error, Result};
use crate::id::{ArxivId, split_version};

/// One paper announced in a category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Announcement {
    /// The version announced by arXiv.
    pub id: ArxivId,
    pub title: String,
    pub kind: AnnouncementKind,
}

/// Why arXiv included a paper in this category's announcement batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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

pub(crate) fn parse_announcements(xml: &str) -> Result<Vec<Announcement>> {
    let feed = atom::parse(xml)?;
    feed.entries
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
            let kind = atom::extension(
                &entry.extensions,
                &[&entry.namespaces, &feed.namespaces],
                ARXIV,
                "announce_type",
            )
            .and_then(|element| element.value.as_deref());
            let kind = match kind {
                Some("new") => AnnouncementKind::New,
                Some("cross") => AnnouncementKind::Cross,
                Some("replace") => AnnouncementKind::Replace,
                Some("replace-cross") => AnnouncementKind::ReplaceCross,
                _ => return Err(invalid("announcement type")),
            };
            Ok(Announcement { id, title, kind })
        })
        .collect()
}
