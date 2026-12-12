//! Shared domain types for Monk.
//!
//! Everything here is plain data: no I/O beyond reading and writing the
//! config file. The vault crate produces these types, the graph crate stores
//! them, and the agent reads them.

pub mod brand;
/// The per-vault config file, `.monk/config.toml`.
pub mod config;
pub mod ident;
pub mod net;
/// Notes, their links, tasks and blocks.
pub mod note;
/// The user's data folder and long-term memory's place in it.
pub mod paths;
pub mod process;
pub mod property;

pub use config::{
    AgentConfig, AppConfig, CaptureMode, Config, ConfigError, EmbedConfig, GitConfig, MemoryConfig,
    MissionConfig, PeriodicConfig, PublishConfig, ScopeConfig, SglangConfig, TasksConfig,
    VaultConfig, ZettelConfig, find_vault_root,
};
pub use note::{Block, DayRef, Link, LinkKind, Note, NoteId, Task, TaskStatus};
pub use property::{PropType, Property, TypeSource};

/// Directory inside a vault that holds Monk's own state.
pub const MONK_DIR: &str = ".monk";
