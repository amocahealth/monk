//! Embeddings for semantic search (docs/adr/0012): notes are cut into
//! [`chunk`]s, and an [`Embedder`] turns text into unit vectors whose dot
//! product is their cosine similarity.
//!
//! Two embedders: [`Hashed`] (built in, lexical, deterministic) and, with
//! the `model2vec` feature, the local Model2Vec model, which is downloaded
//! only by [`fetch`] (`monk model fetch`), never on its own.

use std::path::{Path, PathBuf};

use monk_core::EmbedConfig;

pub mod chunk;
mod hashed;
#[cfg(feature = "model2vec")]
mod model2vec;
mod pinned;

pub use chunk::{Chunk, chunks};
pub use hashed::Hashed;
#[cfg(feature = "model2vec")]
pub use model2vec::Model2Vec;
pub use pinned::{MODEL, PinnedFile, PinnedModel};

#[cfg(feature = "fetch")]
mod fetch;
#[cfg(feature = "fetch")]
pub use fetch::fetch;

/// Why an embedder cannot be opened or used.
#[derive(Debug, thiserror::Error)]
pub enum EmbedError {
    /// `[embed] model` is `"off"`.
    #[error("semantic search is off ([embed] model = \"off\")")]
    Off,
    /// `[embed] model` names a model Monk does not know.
    #[error("unknown embedding model {0:?}: use \"{name}\", \"hash\" or \"off\"", name = MODEL.name)]
    UnknownModel(String),
    /// The model's files are not in this directory yet.
    #[error("the embedding model is not downloaded yet ({0}): run `monk model fetch`")]
    NotFetched(PathBuf),
    /// A model file does not match its pinned digest.
    #[error("{file} does not match the pinned model; run `monk model fetch` again")]
    Corrupt {
        /// The file that failed the check.
        file: PathBuf,
    },
    /// A model file could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The model files could not be loaded.
    #[error("cannot load the embedding model: {0}")]
    Model(String),
    /// Fetching the model failed.
    #[error("download failed: {0}")]
    Download(String),
    /// This build was compiled without the named feature.
    #[error("this build of Monk has no {0} support")]
    Unsupported(&'static str),
}

/// Turns texts into vectors of [`Embedder::dim`] numbers, each of unit length
/// (or all zero for a text with nothing to embed).
pub trait Embedder: Send + Sync {
    /// Names the model and its version. Stored with every chunk, so a
    /// different name means every chunk is embedded again.
    fn name(&self) -> &str;
    /// How many numbers each vector has.
    fn dim(&self) -> usize;
    /// One unit vector per text, in order.
    fn embed(&self, texts: &[String]) -> Vec<Vec<f32>>;
}

/// Where the model's files are: `[embed] model_dir` (relative to the vault
/// root), else the user cache.
pub fn model_dir(cfg: &EmbedConfig, vault_root: &Path) -> PathBuf {
    if !cfg.model_dir.as_os_str().is_empty() {
        return vault_root.join(&cfg.model_dir);
    }
    cache_dir().join("monk/models").join(MODEL.name)
}

fn cache_dir() -> PathBuf {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = env("XDG_CACHE_HOME") {
        return d;
    }
    if cfg!(windows)
        && let Some(d) = env("LOCALAPPDATA")
    {
        return d;
    }
    if cfg!(target_os = "macos")
        && let Some(h) = env("HOME")
    {
        return h.join("Library/Caches");
    }
    env("HOME")
        .map(|h| h.join(".cache"))
        .unwrap_or_else(std::env::temp_dir)
}

/// The embedder `[embed]` asks for. Loading the local model reads and checks
/// about 30 MB (around 100 ms); it never downloads.
pub fn open(cfg: &EmbedConfig, vault_root: &Path) -> Result<Box<dyn Embedder>, EmbedError> {
    match cfg.model.as_str() {
        "off" => Err(EmbedError::Off),
        "hash" => Ok(Box::new(Hashed::new(256))),
        m if m == MODEL.name => open_model(&model_dir(cfg, vault_root)),
        other => Err(EmbedError::UnknownModel(other.to_owned())),
    }
}

#[cfg(feature = "model2vec")]
fn open_model(dir: &Path) -> Result<Box<dyn Embedder>, EmbedError> {
    Ok(Box::new(Model2Vec::load(dir)?))
}

#[cfg(not(feature = "model2vec"))]
fn open_model(_: &Path) -> Result<Box<dyn Embedder>, EmbedError> {
    Err(EmbedError::Unsupported("Model2Vec"))
}

/// Cosine similarity of two unit vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Scales `v` to unit length in place (an all-zero vector stays zero).
pub fn normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_picks_the_embedder() {
        let root = Path::new("/v");
        let mut cfg = EmbedConfig {
            model: "hash".into(),
            ..EmbedConfig::default()
        };
        assert_eq!(open(&cfg, root).unwrap().dim(), 256);
        cfg.model = "off".into();
        assert!(matches!(open(&cfg, root), Err(EmbedError::Off)));
        cfg.model = "gpt".into();
        assert!(matches!(open(&cfg, root), Err(EmbedError::UnknownModel(_))));
        cfg.model = MODEL.name.into();
        cfg.model_dir = "models/none".into();
        assert_eq!(model_dir(&cfg, root), Path::new("/v/models/none"));
        #[cfg(feature = "model2vec")]
        assert!(matches!(open(&cfg, root), Err(EmbedError::NotFetched(_))));
    }
}
