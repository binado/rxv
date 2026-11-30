use std::{
    fs::{self, File, OpenOptions},
    io,
    net::SocketAddrV4,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Endpoint {
    pub address: SocketAddrV4,
    pub token: String,
}

impl Endpoint {
    pub(super) fn new(address: SocketAddrV4) -> Result<Self> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).context("generating a metadata server token")?;
        let token = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self { address, token })
    }

    pub(super) fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    pub(super) fn authorization(&self) -> String {
        format!("Bearer {}", self.token)
    }
}

pub(super) struct Discovery {
    dir: PathBuf,
}

impl Discovery {
    pub(super) fn new() -> Result<Self> {
        let dir = match std::env::var_os("RXV_RUNTIME_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => dirs::runtime_dir()
                .or_else(dirs::cache_dir)
                .context("finding a per-user directory for the metadata server")?
                .join("rxv"),
        };
        Ok(Self { dir })
    }

    pub(super) fn path(&self) -> PathBuf {
        self.dir.join("server.json")
    }

    pub(super) fn read(&self) -> Option<Endpoint> {
        serde_json::from_slice(&fs::read(self.path()).ok()?).ok()
    }

    pub(super) fn claim(&self) -> Result<Option<Lease>> {
        create_private_dir(&self.dir).context("creating the metadata server directory")?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join("server.lock"))
            .context("opening the metadata server lock")?;
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => {
                let lease = Lease {
                    _lock: file,
                    path: self.path(),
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
    pub(super) fn publish(&self, endpoint: &Endpoint) -> Result<()> {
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

pub(super) fn launch() -> Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["serve", "--background-child"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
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
