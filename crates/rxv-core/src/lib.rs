//! arXiv identifiers, metadata and downloads behind the `rxv` CLI.
//!
//! Nothing here prints: [`Arxiv`] returns a [`Paper`] or streams an [`Artifact`] into a
//! writer, and the caller decides where it goes.

pub mod artifact;
pub mod client;
pub mod error;
pub mod id;
pub mod paper;
#[cfg(feature = "testing")]
pub mod testing;

pub use artifact::Artifact;
pub use client::{Arxiv, validate_category};
pub use error::{Error, Result};
pub use id::ArxivId;
pub use paper::Paper;
