//! The local Model2Vec model (docs/adr/0012), loaded from files already on
//! disk and checked against the pinned digests.

use std::fs;
use std::path::Path;

use model2vec_rs::model::StaticModel;

use crate::{EmbedError, Embedder, MODEL, normalize};

/// The local Model2Vec model. Its name is the model name and the pinned revision's first seven characters.
pub struct Model2Vec {
    model: StaticModel,
    name: String,
}

impl Model2Vec {
    /// Loads the model from `dir`, checking each file against its pinned BLAKE3 digest.
    pub fn load(dir: &Path) -> Result<Self, EmbedError> {
        let mut bytes = Vec::new();
        for f in MODEL.files {
            let path = dir.join(f.name);
            let data = fs::read(&path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    EmbedError::NotFetched(dir.to_path_buf())
                } else {
                    EmbedError::Io {
                        path: path.clone(),
                        source: e,
                    }
                }
            })?;
            if blake3::hash(&data).to_hex().as_str() != f.blake3 {
                return Err(EmbedError::Corrupt { file: path });
            }
            bytes.push(data);
        }
        let model = StaticModel::from_bytes(&bytes[1], &bytes[2], &bytes[0], Some(true))
            .map_err(|e| EmbedError::Model(format!("{e:#}")))?;
        Ok(Model2Vec {
            model,
            name: format!("{}@{}", MODEL.name, &MODEL.revision[..7]),
        })
    }
}

impl Embedder for Model2Vec {
    fn name(&self) -> &str {
        &self.name
    }
    fn dim(&self) -> usize {
        self.model.dim()
    }
    fn embed(&self, texts: &[String]) -> Vec<Vec<f32>> {
        let mut out = self.model.encode(texts);
        out.iter_mut().for_each(|v| normalize(v));
        out
    }
}
