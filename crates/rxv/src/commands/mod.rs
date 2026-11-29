pub mod cite;
pub mod feed;
pub mod get;
pub mod interactive;
mod papers;
pub mod search;
pub mod view;

use std::io::{self, ErrorKind, Read, Write};

use anyhow::Context;

/// A failed copy: reading the download or writing the output.
enum CopyError {
    Read(io::Error),
    Write(io::Error),
}

impl CopyError {
    fn context(self, dest: &str) -> anyhow::Error {
        match self {
            CopyError::Read(err) => anyhow::Error::new(err).context("downloading from arXiv"),
            CopyError::Write(err) => anyhow::Error::new(err).context(format!("writing to {dest}")),
        }
    }
}

fn copy(mut input: impl Read, mut output: impl Write) -> Result<(), CopyError> {
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = input.read(&mut buf).map_err(CopyError::Read)?;
        if n == 0 {
            return output.flush().map_err(CopyError::Write);
        }
        output.write_all(&buf[..n]).map_err(CopyError::Write)?;
    }
}

/// Copy `input` to stdout. A closed pipe (`rxv ... | head`) is not an error.
fn copy_to_stdout(input: impl Read) -> anyhow::Result<()> {
    let stdout = stdout_writer().context("opening stdout")?;
    match copy(input, stdout) {
        Err(CopyError::Write(err)) if err.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result.map_err(|err| err.context("stdout")),
    }
}

fn write_stdout(out: impl AsRef<[u8]>) -> anyhow::Result<()> {
    copy_to_stdout(out.as_ref())
}

#[cfg(unix)]
fn stdout_writer() -> io::Result<impl Write> {
    use std::os::fd::AsFd;

    // Stdout treats EBADF as success. Writing through a duplicate reports that error.
    let fd = io::stdout().as_fd().try_clone_to_owned()?;
    Ok(std::fs::File::from(fd))
}

#[cfg(not(unix))]
fn stdout_writer() -> io::Result<impl Write> {
    Ok(io::stdout().lock())
}
