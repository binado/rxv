//! arXiv identifiers, metadata and downloads behind the `rxv` CLI.
//!
//! Nothing here prints: [`Arxiv`] returns a [`Paper`], or streams an [`Artifact`] into a
//! reader or saves it to a [`Destination`], and the caller decides where it goes.

pub mod artifact;
pub mod browser;
pub mod client;
pub mod error;
pub mod id;
pub mod paper;
pub mod query;
pub mod save;
#[cfg(feature = "testing")]
pub mod testing;

pub use artifact::Artifact;
pub use browser::browser_command;
pub use client::{Arxiv, validate_category};
pub use error::{Error, Result};
pub use id::ArxivId;
pub use paper::Paper;
pub use query::Query;
pub use save::{Destination, Overwrite, Progress};
