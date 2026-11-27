use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use clap::{Args, ValueEnum};
use rxv_core::{Artifact, Arxiv, ArxivId, artifact};
use tempfile::NamedTempFile;

use super::{copy, copy_to_stdout, write_stdout};

/// Download a paper's PDF or source.
///
/// The file is saved in the current directory as `<id>.pdf`, or for source, as arXiv
/// serves it: `<id>.tar.gz` for a bundle, `<id>.gz` for a single gzipped file, or
/// `<id>.pdf` for a PDF-only submission. In old-style IDs, `/` becomes `_`. Stdout
/// receives the saved path.
///
/// An existing file is not overwritten unless `--force` is given; the download goes to a
/// temporary file first, so an interrupted download leaves nothing behind.
#[derive(Debug, Args)]
pub struct GetArgs {
    /// arXiv ID or URL, e.g. `2005.12345`, `hep-th/9711200v2` or `https://arxiv.org/abs/2005.12345`.
    id: ArxivId,

    /// What to download.
    #[arg(short = 't', long = "type", value_name = "TYPE", value_enum, default_value_t = ArtifactArg::Pdf)]
    artifact: ArtifactArg,

    /// Where to save: a file, an existing directory, or `-` for stdout.
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Overwrite an existing file.
    #[arg(long)]
    force: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ArtifactArg {
    Pdf,
    Source,
}

impl From<ArtifactArg> for Artifact {
    fn from(arg: ArtifactArg) -> Self {
        match arg {
            ArtifactArg::Pdf => Artifact::Pdf,
            ArtifactArg::Source => Artifact::Source,
        }
    }
}

pub fn run(args: GetArgs) -> anyhow::Result<()> {
    let artifact = Artifact::from(args.artifact);
    // An empty `dir` is the current directory, so default paths print as bare names.
    let (dir, name) = match args.output {
        Some(path) if path == Path::new("-") => {
            return copy_to_stdout(Arxiv::new().download(&args.id, artifact)?);
        }
        Some(path) if path.is_dir() => (path, None),
        Some(path) => (
            path.parent().unwrap_or(Path::new("")).to_owned(),
            Some(path),
        ),
        None => (PathBuf::new(), None),
    };
    // Refuse before downloading when the name is already known.
    let known = name.or_else(|| match artifact {
        Artifact::Pdf => Some(dir.join(format!("{}.pdf", args.id.file_stem()))),
        Artifact::Source => None,
    });
    if let Some(path) = &known {
        refuse_existing(path, args.force)?;
    }

    let tmp_dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        &dir
    };
    let mut tmp = NamedTempFile::new_in(tmp_dir)
        .with_context(|| format!("creating a temporary file in {}", tmp_dir.display()))?;
    let body = Arxiv::new().download(&args.id, artifact)?;
    copy(body, tmp.as_file_mut()).map_err(|err| err.context(&tmp.path().display().to_string()))?;

    let path = match known {
        Some(path) => path,
        None => {
            let ext = artifact::extension(&head(tmp.path())?);
            let path = dir.join(format!("{}.{ext}", args.id.file_stem()));
            refuse_existing(&path, args.force)?;
            path
        }
    };
    let persisted = if args.force {
        tmp.persist(&path)
    } else {
        tmp.persist_noclobber(&path)
    };
    if let Err(err) = persisted {
        if err.error.kind() == ErrorKind::AlreadyExists {
            refuse_existing(&path, false)?;
        }
        return Err(err.error).with_context(|| format!("saving {}", path.display()));
    }
    write_stdout(format!("{}\n", path.display()))
}

fn refuse_existing(path: &Path, force: bool) -> anyhow::Result<()> {
    if !force && path.exists() {
        bail!(
            "{} already exists; pass --force to overwrite",
            path.display()
        );
    }
    Ok(())
}

/// Enough leading bytes to tell a gzipped tar header from other formats.
fn head(path: &Path) -> anyhow::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)
        .and_then(|file| file.take(4096).read_to_end(&mut head))
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(head)
}
