use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::artifact::{self, Artifact};
use crate::client::Arxiv;
use crate::error::{Error, Result};
use crate::id::ArxivId;

/// Where [`Arxiv::save`] puts a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// A directory, with the file named after the ID. An empty path is the current
    /// directory, and keeps the saved path bare.
    Dir(PathBuf),
    /// This file.
    File(PathBuf),
}

/// Whether [`Arxiv::save`] may replace an existing file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overwrite {
    #[default]
    Never,
    Replace,
}

/// How far [`Arxiv::save`] has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Progress {
    /// Bytes received so far.
    pub received: u64,
    /// The size arXiv announced, if it did.
    pub total: Option<u64>,
}

impl Arxiv {
    /// Saves `artifact` for `id`, byte for byte as arXiv serves it, and returns the path.
    ///
    /// In a [`Destination::Dir`], the file is `<id>.pdf`, or for source, named as arXiv
    /// serves it: `<id>.tar.gz` for a bundle, `<id>.gz` for a single gzipped file, or
    /// `<id>.pdf` for a PDF-only submission. In old-style IDs, `/` becomes `_`.
    ///
    /// The bytes go to a temporary file beside the destination and are moved into place
    /// only once complete, so a failed or cancelled download leaves nothing behind. With
    /// [`Overwrite::Never`] an existing file is [`Error::Exists`], found before any request
    /// when the name is known in advance.
    ///
    /// `progress` is called once when arXiv answers and again after each chunk. Returning
    /// [`ControlFlow::Break`] cancels the download with [`Error::Cancelled`].
    pub fn save(
        &self,
        id: &ArxivId,
        artifact: Artifact,
        dest: &Destination,
        overwrite: Overwrite,
        mut progress: impl FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<PathBuf> {
        let (dir, known) = match dest {
            Destination::Dir(dir) => (
                dir.as_path(),
                match artifact {
                    Artifact::Pdf => Some(dir.join(format!("{}.pdf", id.file_stem()))),
                    Artifact::Source => None,
                },
            ),
            Destination::File(path) => (path.parent().unwrap_or(Path::new("")), Some(path.clone())),
        };
        if let Some(path) = &known {
            refuse_existing(path, overwrite)?;
        }

        let tmp_dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        let mut tmp = NamedTempFile::new_in(tmp_dir)
            .map_err(io_error("creating a temporary file in", tmp_dir))?;
        let (total, body) = self.fetch(id, artifact)?;
        copy(body, total, &mut tmp, &mut progress)?;

        let path = match known {
            Some(path) => path,
            None => {
                let ext = artifact::extension(&head(tmp.path())?);
                let path = dir.join(format!("{}.{ext}", id.file_stem()));
                refuse_existing(&path, overwrite)?;
                path
            }
        };
        let persisted = match overwrite {
            Overwrite::Never => tmp.persist_noclobber(&path),
            Overwrite::Replace => tmp.persist(&path),
        };
        match persisted {
            Ok(_) => Ok(path),
            Err(err) if err.error.kind() == ErrorKind::AlreadyExists => Err(Error::Exists(path)),
            Err(err) => Err(io_error("saving", &path)(err.error)),
        }
    }
}

fn refuse_existing(path: &Path, overwrite: Overwrite) -> Result<()> {
    match overwrite {
        Overwrite::Never if path.exists() => Err(Error::Exists(path.to_owned())),
        _ => Ok(()),
    }
}

fn copy(
    mut body: impl Read,
    total: Option<u64>,
    tmp: &mut NamedTempFile,
    progress: &mut impl FnMut(Progress) -> ControlFlow<()>,
) -> Result<()> {
    let mut buf = vec![0; 64 * 1024];
    let mut received = 0;
    loop {
        if progress(Progress { received, total }).is_break() {
            return Err(Error::Cancelled);
        }
        let n = body.read(&mut buf).map_err(|e| Error::Network(e.into()))?;
        if n == 0 {
            return tmp.flush().map_err(io_error("writing", tmp.path()));
        }
        tmp.write_all(&buf[..n])
            .map_err(io_error("writing", tmp.path()))?;
        received += n as u64;
    }
}

/// Enough leading bytes to tell a gzipped tar header from other formats.
fn head(path: &Path) -> Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)
        .and_then(|file| file.take(4096).read_to_end(&mut head))
        .map_err(io_error("reading", path))?;
    Ok(head)
}

fn io_error(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::Io {
        action,
        path,
        source,
    }
}
