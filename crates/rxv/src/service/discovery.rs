use std::{
    fs::{self, File, OpenOptions},
    io,
    net::SocketAddrV4,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result};
use rxv_core::{ArxivMetadataClient, metadata_client::ServerEndpoint};

const MAX_LOG_BYTES: u64 = 1024 * 1024;

pub(super) fn new_endpoint(address: SocketAddrV4) -> Result<ServerEndpoint> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).context("generating a metadata server token")?;
    let token = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(ServerEndpoint {
        address,
        token,
        protocol: ServerEndpoint::PROTOCOL,
    })
}

pub(super) struct Discovery {
    path: PathBuf,
}

impl Discovery {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            path: ArxivMetadataClient::discovery_path()?,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn lock_path(&self) -> PathBuf {
        self.path.with_file_name("server.lock")
    }

    /// Where a server started on demand writes its errors.
    pub(super) fn log_path(&self) -> PathBuf {
        self.path.with_file_name("server.log")
    }

    fn create_dir(&self) -> Result<()> {
        let dir = self.path.parent().unwrap();
        create_private_dir(dir)
            .with_context(|| format!("creating the metadata server directory {}", dir.display()))
    }

    fn open_log(&self) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let log = options.open(self.log_path())?;
        if log.metadata()?.len() > MAX_LOG_BYTES {
            log.set_len(0)?;
        }
        Ok(log)
    }

    /// Start a server in the background, logging to [`Self::log_path`].
    pub(super) fn launch(&self) -> Result<Child> {
        self.create_dir()?;
        let log = self.open_log().with_context(|| {
            format!(
                "opening the metadata server log {}",
                self.log_path().display()
            )
        })?;
        let mut command = Command::new(std::env::current_exe().context("finding the rxv binary")?);
        command
            .args(["serve", "--background-child"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        command
            .spawn()
            .context("starting the local metadata server")
    }

    pub(super) fn claim(&self) -> Result<Option<Lease>> {
        self.create_dir()?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.lock_path())
            .context("opening the metadata server lock")?;
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => {
                let lease = Lease {
                    _lock: file,
                    path: self.path.clone(),
                };
                let _ = fs::remove_file(&lease.path);
                Ok(Some(lease))
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.raw_os_error() == fs2::lock_contended_error().raw_os_error() =>
            {
                Ok(None)
            }
            Err(error) => Err(error).context("locking the metadata server"),
        }
    }
}

pub(super) struct Lease {
    _lock: File,
    path: PathBuf,
}

impl Lease {
    pub(super) fn publish(&self, endpoint: &ServerEndpoint) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        serde_json::to_writer(&mut file, endpoint)?;
        file.persist(&self.path)
            .context("publishing the metadata server address")?;
        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        builder.mode(0o700).create(path)?;
        if fs::symlink_metadata(path)?.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "runtime directory must be private",
            ));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    builder.create(path)
}

pub(super) fn idle_timeout() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(ms) = std::env::var("RXV_TEST_SERVER_IDLE_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    Duration::from_secs(5 * 60)
}
