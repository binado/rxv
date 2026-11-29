use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use anyhow::bail;
use clap::{Args, ValueEnum};
use rxv_core::{Artifact, Arxiv, ArxivId, Destination, Error, Overwrite};

use super::{copy_to_stdout, write_stdout};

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
    let dest = match args.output {
        Some(path) if path == Path::new("-") => {
            return copy_to_stdout(Arxiv::new().download(&args.id, artifact)?);
        }
        Some(path) if path.is_dir() => Destination::Dir(path),
        Some(path) => Destination::File(path),
        None => Destination::Dir(PathBuf::new()),
    };
    let overwrite = if args.force {
        Overwrite::Replace
    } else {
        Overwrite::Never
    };
    match Arxiv::new().save(&args.id, artifact, &dest, overwrite, |_| {
        ControlFlow::Continue(())
    }) {
        Ok(path) => write_stdout(format!("{}\n", path.display())),
        Err(Error::Exists(path)) => bail!(
            "{} already exists; pass --force to overwrite",
            path.display()
        ),
        Err(err) => Err(err.into()),
    }
}
