use std::io::Read;

use flate2::read::GzDecoder;

use crate::id::ArxivId;

/// What to download for a paper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Artifact {
    /// The PDF, from `/pdf/<id>`.
    Pdf,
    /// The submitted source, from `/src/<id>`, exactly as arXiv serves it.
    Source,
}

impl Artifact {
    /// The public arXiv URL for this artifact.
    pub fn url(self, id: &ArxivId) -> String {
        format!("{}{}", crate::client::SITE_URL, self.path(id))
    }

    /// Whether `body` starts like a file arXiv serves for this artifact.
    pub(crate) fn accepts(self, body: &[u8]) -> bool {
        let format = extension(body);
        match self {
            Self::Pdf => format == "pdf",
            Self::Source => format != "bin",
        }
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Pdf => "a PDF",
            Self::Source => "gzipped or PDF source",
        }
    }

    pub(crate) fn path(self, id: &ArxivId) -> String {
        match self {
            Artifact::Pdf => format!("/pdf/{id}"),
            Artifact::Source => format!("/src/{id}"),
        }
    }

    pub(crate) fn not_found(self, id: &ArxivId) -> crate::Error {
        match self {
            Self::Pdf => crate::Error::NotFound(id.clone()),
            Self::Source => crate::Error::NoSource(id.clone()),
        }
    }
}

/// The file extension for downloaded bytes, judged from their first bytes.
///
/// arXiv serves source as a gzipped tar bundle, a single gzipped file (usually TeX), or,
/// for PDF-only submissions, the PDF itself.
pub fn extension(head: &[u8]) -> &'static str {
    if head.starts_with(b"%PDF") {
        return "pdf";
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        let mut block = Vec::with_capacity(512);
        let _ = GzDecoder::new(head).take(512).read_to_end(&mut block);
        return if block.get(257..262) == Some(b"ustar") {
            "tar.gz"
        } else {
            "gz"
        };
    }
    "bin"
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(bytes).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn sniffs_the_formats_arxiv_serves() {
        let mut tar = vec![0; 512];
        tar[257..262].copy_from_slice(b"ustar");
        assert_eq!(extension(&gzip(&tar)), "tar.gz");
        assert_eq!(extension(&gzip(b"\\documentclass{article}")), "gz");
        assert_eq!(extension(b"%PDF-1.5\n"), "pdf");
        assert_eq!(extension(b"<html>"), "bin");
        assert_eq!(extension(b""), "bin");
    }

    #[test]
    fn accepts_only_the_formats_of_each_artifact() {
        let source = gzip(b"\\documentclass{article}");
        assert!(Artifact::Pdf.accepts(b"%PDF-1.5\n"));
        assert!(Artifact::Source.accepts(b"%PDF-1.5\n"));
        assert!(Artifact::Source.accepts(&source));
        assert!(!Artifact::Pdf.accepts(&source));
        for body in [&b"<html>"[..], b""] {
            assert!(!Artifact::Pdf.accepts(body));
            assert!(!Artifact::Source.accepts(body));
        }
    }

    #[test]
    fn paths() {
        let id: ArxivId = "hep-th/9711200v2".parse().unwrap();
        assert_eq!(Artifact::Pdf.path(&id), "/pdf/hep-th/9711200v2");
        assert_eq!(Artifact::Source.path(&id), "/src/hep-th/9711200v2");
    }
}
