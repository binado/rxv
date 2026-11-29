//! Entries in the latest arXiv category announcement batch.

use crate::atom::{ARXIV, AtomFeed, extension_field, normalized};
use crate::error::{Error, Result};
use crate::id::{ArxivId, split_version};

/// One paper announced in a category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    /// The version announced by arXiv.
    pub id: ArxivId,
    pub title: String,
    pub kind: AnnouncementKind,
}

/// Why arXiv included a paper in this category's announcement batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnouncementKind {
    New,
    Cross,
    Replace,
    ReplaceCross,
}

pub(crate) fn parse_announcements(xml: &str) -> Result<Vec<Announcement>> {
    AtomFeed::parse(xml)?
        .entries()
        .map(|(entry, source)| {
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
            let kind =
                match extension_field(&entry.extensions, source, ARXIV, "announce_type", None)
                    .as_deref()
                {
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
