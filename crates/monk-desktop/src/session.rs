//! An open vault or project: the app core plus the lock that makes this
//! window its only writer.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use monk_app::App;
use monk_app::lsp::{Lsp, Update};
use monk_core::MONK_DIR;
use tokio::sync::mpsc::UnboundedReceiver;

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
    /// Lock the folder at `root`: `.monk/app.lock` in a vault, `app.lock`
    /// in a project's state folder (nothing is written into a project).
    pub(crate) fn acquire(root: &Path, data: &Path) -> Result<VaultLock, OpenError> {
        let dir = if monk_app::project::is_vault(root) {
            root.join(MONK_DIR)
        } else {
            let dir = monk_app::project::state_dir_in(data, root);
            std::fs::create_dir_all(&dir)
                .map_err(|e| OpenError::Failed(format!("cannot create {}: {e}", dir.display())))?;
            dir
        };
        let path = dir.join("app.lock");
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
    /// The language servers of the folder (docs/adr/0027).
    pub lsp: Lsp,
    /// What the servers report, for the window to take once.
    lsp_updates: Arc<Mutex<Option<UnboundedReceiver<Update>>>>,
    pub name: String,
    _lock: Arc<VaultLock>,
}

impl PartialEq for Session {
    fn eq(&self, other: &Session) -> bool {
        Arc::ptr_eq(&self.app, &other.app)
    }
}

impl Session {
    /// Open `root`: a vault if it holds `.monk/`, else any folder as a
    /// project (docs/adr/0026).
    pub(crate) fn open(root: &Path) -> Result<Session, OpenError> {
        Session::open_in(root, &monk_app::project::data_dir())
    }

    /// [`Session::open`] with a project's state under the data folder `data`.
    pub(crate) fn open_in(root: &Path, data: &Path) -> Result<Session, OpenError> {
        Session::open_with(root, data, |root, notify| {
            // Tests find no servers: what runs is up to each test.
            let path = if cfg!(test) {
                None
            } else {
                std::env::var_os("PATH")
            };
            let config = monk_app::recent::config_dir();
            Lsp::with(root, &config, path, monk_app::lsp::spawn_starter(), notify)
        })
    }

    /// [`Session::open_in`] with the language servers made by `lsp`.
    pub(crate) fn open_with(
        root: &Path,
        data: &Path,
        lsp: impl FnOnce(&Path, monk_app::lsp::Notify) -> Lsp,
    ) -> Result<Session, OpenError> {
        if !root.is_dir() {
            return Err(OpenError::Failed(format!(
                "There is no folder {}",
                root.display()
            )));
        }
        let lock = VaultLock::acquire(root, data)?;
        let app = if monk_app::project::is_vault(root) {
            App::open(root)
        } else {
            App::open_project_in(root, data)
        }
        .map_err(|e| OpenError::Failed(e.to_string()))?;
        let name = root
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let lsp = lsp(
            root,
            Arc::new(move |u| {
                _ = tx.send(u);
            }),
        );
        Ok(Session {
            app: Arc::new(app),
            lsp,
            lsp_updates: Arc::new(Mutex::new(Some(rx))),
            name,
            _lock: Arc::new(lock),
        })
    }

    /// What the language servers report, once (the window's loop takes it).
    pub(crate) fn take_lsp_updates(&self) -> Option<UnboundedReceiver<Update>> {
        self.lsp_updates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}
