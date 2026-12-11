//! The one local model Monk knows, pinned by revision and file digests.

/// One file of a pinned model.
pub struct PinnedFile {
    /// The file name in the repository and on disk.
    pub name: &'static str,
    /// BLAKE3 hex digest of the file.
    pub blake3: &'static str,
    /// Size in bytes.
    pub size: u64,
}

/// A model pinned to one revision and its files' digests.
pub struct PinnedModel {
    /// The model's name, also the name of its cache directory.
    pub name: &'static str,
    /// Hugging Face repository.
    pub repo: &'static str,
    /// The commit the files are fetched from.
    pub revision: &'static str,
    /// The files to fetch and check.
    pub files: &'static [PinnedFile],
}

impl PinnedModel {
    /// The download URL of `file` at the pinned revision.
    pub fn url(&self, file: &str) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{file}",
            self.repo, self.revision
        )
    }
}

/// Model2Vec `potion-base-8M` (MIT): 256 dimensions, about 30 MB.
pub const MODEL: PinnedModel = PinnedModel {
    name: "potion-base-8M",
    repo: "minishlab/potion-base-8M",
    revision: "bf8b056651a2c21b8d2565580b8569da283cab23",
    files: &[
        PinnedFile {
            name: "config.json",
            blake3: "fa5039b3c2c49c37a7d7d36ee5990372868b0323693606b749db06797d6f99d6",
            size: 202,
        },
        PinnedFile {
            name: "tokenizer.json",
            blake3: "ca033e2ab84c33be3537a08555e3af2986d85eec2e555cbddf12588e39c779e4",
            size: 683_666,
        },
        PinnedFile {
            name: "model.safetensors",
            blake3: "82efbdca782502a13cb343507af0c93329e7c55dcc2894ea6fc61c8780151c0c",
            size: 30_236_760,
        },
    ],
};
