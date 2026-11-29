use clap::Args;
use rxv_core::{Arxiv, ArxivId};

use super::write_stdout;

/// Print arXiv's BibTeX entry for a paper.
///
/// The entry is printed as served by arXiv, including its citation key and whitespace.
#[derive(Debug, Args)]
pub struct CiteArgs {
    /// arXiv ID or URL, e.g. `2005.12345`, `hep-th/9711200v2` or `https://arxiv.org/abs/2005.12345`.
    id: ArxivId,
}

pub fn run(args: CiteArgs) -> anyhow::Result<()> {
    write_stdout(Arxiv::new().bibtex(&args.id)?)
}
