//! An open vault: the app core plus the lock that makes this window its
//! only writer.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use monk_app::App;
use monk_core::MONK_DIR;

/// Held while a window has the vault open. Relate allows one writer per
/// store, and the app core is that writer, so a second window on the same
/// vault is refused instead of fighting over the store. The OS releases the
/// lock when the file closes, even after a crash.
#[derive(Debug)]
pub(crate) struct VaultLock {
    _file: File,
}

/// How long a vault that seems open elsewhere is waited for.
const LOCK_PATIENCE: Duration = Duration::from_millis(500);

/// Why a vault did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpenError {
    /// Another window has it open (it holds `.monk/app.lock`).
    InUse(String),
    Failed(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::InUse(m) | OpenError::Failed(m) => f.write_str(m),
        }
    }
}

impl VaultLock {
    pub(crate) fn acquire(root: &Path) -> Result<VaultLock, OpenError> {
        let path = root.join(MONK_DIR).join("app.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| OpenError::Failed(format!("cannot open {}: {e}", path.display())))?;
        // A lock just let go can stay held for a moment: a process another
        // thread is starting holds a copy of every open file until it runs
        // its program. So a refusal is only believed after a short wait.
        let give_up = Instant::now() + LOCK_PATIENCE;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(VaultLock { _file: file }),
                Err(TryLockError::WouldBlock) if Instant::now() < give_up => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(OpenError::InUse(format!(
                        "{} is already open in another Monk window",
                        root.display()
                    )));
                }
                Err(TryLockError::Error(e)) => {
                    return Err(OpenError::Failed(format!(
                        "cannot lock {}: {e}",
                        path.display()
                    )));
                }
            }
        }
    }
}

/// Cheap to clone; every clone shares the same core and lock.
#[derive(Clone)]
pub(crate) struct Session {
    pub app: Arc<App>,
    pub name: String,
    _lock: Arc<VaultLock>,
}

impl PartialEq for Session {
    fn eq(&self, other: &Session) -> bool {
        Arc::ptr_eq(&self.app, &other.app)
    }
}

impl Session {
    pub(crate) fn open(root: &Path) -> Result<Session, OpenError> {
        if !root.join(MONK_DIR).is_dir() {
            return Err(OpenError::Failed(format!(
                "{} is not a Monk vault (run `monk init {}` first)",
                root.display(),
                root.display()
            )));
        }
        let lock = VaultLock::acquire(root)?;
        let app = App::open(root).map_err(|e| OpenError::Failed(e.to_string()))?;
        let name = root
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        Ok(Session {
            app: Arc::new(app),
            name,
            _lock: Arc::new(lock),
        })
    }
}
