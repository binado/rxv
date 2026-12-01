use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize};
use url::Url;

use crate::artifact::Artifact;
use crate::error::Error;

/// A validated arXiv identifier, new style (`2005.12345`) or old style (`hep-th/9711200`),
/// with or without a version (`v2`).
///
/// Parsed from a bare id, an `arXiv:` prefixed id (any case), or an arxiv.org URL (see
/// [`URL_PATHS`]), with or without its scheme and optionally after `url:`. A URL's query,
/// fragment, trailing slash and `.pdf` suffix are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ArxivId(String);

impl ArxivId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The version number, if the id names one.
    pub fn version(&self) -> Option<u32> {
        let (_, version) = self.0.rsplit_once('v')?;
        version.parse().ok()
    }

    /// The id as a file name stem: `/` in old-style ids becomes `_`.
    pub fn file_stem(&self) -> String {
        self.0.replace('/', "_")
    }

    /// `https://arxiv.org/abs/<id>`.
    pub fn abs_url(&self) -> String {
        format!("https://arxiv.org/abs/{}", self.0)
    }

    /// `https://arxiv.org/pdf/<id>`.
    pub fn pdf_url(&self) -> String {
        Artifact::Pdf.url(self)
    }
}

impl FromStr for ArxivId {
    type Err = Error;

    fn from_str(input: &str) -> Result<Self, Error> {
        let input = input.trim();
        let url = input.strip_prefix("url:").unwrap_or(input);
        let lower = url.to_ascii_lowercase();
        let id = if lower.starts_with("https://") || lower.starts_with("http://") {
            from_url(url).ok_or(Error::InvalidId)?
        } else if HOSTS
            .iter()
            .any(|host| lower.starts_with(&format!("{host}/")))
        {
            from_url(&format!("https://{url}")).ok_or(Error::InvalidId)?
        } else if url.len() != input.len() {
            return Err(Error::InvalidId);
        } else if lower.starts_with("arxiv:") {
            input[6..].to_owned()
        } else {
            input.to_owned()
        };
        if is_arxiv_id(&id) {
            Ok(Self(id))
        } else {
            Err(Error::InvalidId)
        }
    }
}

impl fmt::Display for ArxivId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

const HOSTS: [&str; 3] = ["arxiv.org", "www.arxiv.org", "export.arxiv.org"];

/// The arxiv.org pages whose URL ends in a paper id: `<host>/<page>/<id>`.
pub const URL_PATHS: [&str; 6] = ["abs", "pdf", "html", "src", "e-print", "format"];

/// The id in a `<host>/<page>/<id>` URL.
fn from_url(input: &str) -> Option<String> {
    let url = Url::parse(input).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "http" | "https")
        || !HOSTS.contains(&host)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let path = url.path().strip_prefix('/')?;
    let (page, id) = path.split_once('/')?;
    if !URL_PATHS.contains(&page) {
        return None;
    }
    let id = id.strip_suffix('/').unwrap_or(id);
    Some(id.strip_suffix(".pdf").unwrap_or(id).to_owned())
}

fn is_decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// The id without its version, and the version number without leading zeros.
pub(crate) fn split_version(id: &str) -> (&str, Option<&str>) {
    match id.rsplit_once('v') {
        Some((base, version)) if is_decimal(version) => {
            (base, Some(version.trim_start_matches('0')))
        }
        _ => (id, None),
    }
}

fn is_arxiv_id(id: &str) -> bool {
    let (archive, number) = match id.split_once('/') {
        Some((archive, number)) => (Some(archive), number),
        None => (None, id),
    };
    let number = match number.split_once('v') {
        Some((number, version)) if is_decimal(version) => number,
        Some(_) => return false,
        None => number,
    };
    match archive {
        // Old style: `hep-th/9711200`, `math.AG/0309136`.
        Some(archive) => {
            archive.starts_with(|c: char| c.is_ascii_alphabetic())
                && archive
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
                && number.len() == 7
                && is_decimal(number)
        }
        // New style: `0704.0001` (4-digit serial until 2014), `2005.12345`.
        None => number.split_once('.').is_some_and(|(yymm, serial)| {
            yymm.len() == 4
                && is_decimal(yymm)
                && matches!(serial.len(), 4 | 5)
                && is_decimal(serial)
        }),
    }
}

impl<'de> Deserialize<'de> for ArxivId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> String {
        s.parse::<ArxivId>()
            .unwrap_or_else(|e| panic!("{s}: {e}"))
            .0
    }

    #[test]
    fn accepts_bare_and_prefixed_ids() {
        for (input, expected) in [
            ("2005.12345", "2005.12345"),
            ("2005.12345v3", "2005.12345v3"),
            ("0704.0001", "0704.0001"),
            ("hep-th/9711200", "hep-th/9711200"),
            ("hep-th/9711200v2", "hep-th/9711200v2"),
            ("math.AG/0309136", "math.AG/0309136"),
            ("arXiv:2005.12345", "2005.12345"),
            ("arxiv:hep-th/9711200", "hep-th/9711200"),
            ("ARXIV:2005.12345v1", "2005.12345v1"),
        ] {
            assert_eq!(id(input), expected, "{input}");
        }
    }

    #[test]
    fn accepts_abs_and_pdf_urls() {
        for (input, expected) in [
            ("https://arxiv.org/abs/2005.12345", "2005.12345"),
            ("https://arxiv.org/abs/2005.12345v2", "2005.12345v2"),
            ("https://arxiv.org/pdf/2005.12345v2", "2005.12345v2"),
            ("https://arxiv.org/pdf/2005.12345.pdf", "2005.12345"),
            ("http://www.arxiv.org/abs/hep-th/9711200", "hep-th/9711200"),
            (
                "HTTPS://ARXIV.ORG/abs/2005.12345?context=hep-th#x",
                "2005.12345",
            ),
            (
                "url:https://arxiv.org/pdf/hep-th/9711200v2.pdf",
                "hep-th/9711200v2",
            ),
        ] {
            assert_eq!(id(input), expected, "{input}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for input in [
            "",
            "2005.123",
            "2005.123456",
            "205.12345",
            "2005.12345v",
            "2005.12345v2a",
            "hep-th/971120",
            "-th/9711200",
            "doi:10.1103/PhysRevLett.116.061102",
            "url:2005.12345",
            "url:arXiv:2005.12345",
            "arxiv.org/2005.12345",
            "example.com/abs/2005.12345",
            "https://arxiv.org/abs/",
            "https://arxiv.org/abs/2005.12345.html",
            "ftp://arxiv.org/abs/2005.12345",
            "https://arxiv.org.example.com/abs/2005.12345",
            "https://user@arxiv.org/abs/2005.12345",
            "https://arxiv.org:444/abs/2005.12345",
            "https://arxiv.org/list/2005.12345",
            "https://arxiv.org/abs/2005.12345/extra",
            "https://inspirehep.net/literature/451647",
        ] {
            assert!(
                matches!(input.parse::<ArxivId>(), Err(Error::InvalidId)),
                "{input}"
            );
        }
    }

    #[test]
    fn splits_off_only_a_numeric_version() {
        for (input, expected) in [
            ("2005.12345", ("2005.12345", None)),
            ("2005.12345v10", ("2005.12345", Some("10"))),
            ("2005.12345v02", ("2005.12345", Some("2"))),
            ("solv-int/9901001", ("solv-int/9901001", None)),
            ("solv-int/9901001v2", ("solv-int/9901001", Some("2"))),
        ] {
            assert_eq!(split_version(input), expected, "{input}");
        }
    }

    #[test]
    fn accessors() {
        let old: ArxivId = "hep-th/9711200v2".parse().unwrap();
        assert_eq!(old.version(), Some(2));
        assert_eq!(old.file_stem(), "hep-th_9711200v2");
        assert_eq!(old.abs_url(), "https://arxiv.org/abs/hep-th/9711200v2");
        assert_eq!(old.pdf_url(), "https://arxiv.org/pdf/hep-th/9711200v2");
        let new: ArxivId = "2005.12345".parse().unwrap();
        assert_eq!(new.version(), None);
        assert_eq!(new.to_string(), "2005.12345");
    }
}
