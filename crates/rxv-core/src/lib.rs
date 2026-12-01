//! arXiv identifiers, metadata and downloads behind the `rxv` CLI.
//!
//! [`Arxiv`] fetches [`Paper`] metadata and category [`Announcement`]s, and streams
//! or saves [`Artifact`]s. [`ArxivMetadataClient`] queries a running local rxv server.

pub mod announcement;
pub mod artifact;
mod atom;
pub mod browser;
pub mod client;
pub mod error;
pub mod id;
pub mod metadata;
pub mod metadata_client;
pub mod paper;
pub mod query;
pub mod save;
#[cfg(feature = "testing")]
pub mod testing;

pub use announcement::{Announcement, AnnouncementKind};
pub use artifact::Artifact;
pub use browser::browser_command;
pub use client::{Arxiv, AsyncArxiv, validate_category};
pub use error::{Error, ErrorKind, Result};
pub use id::ArxivId;
pub use metadata_client::{ArxivMetadataClient, ArxivMetadataClientError};
pub use paper::Paper;
pub use query::{Query, QueryResult, SearchOptions, SortBy, SortOrder};
pub use save::{Destination, Overwrite, Progress};
