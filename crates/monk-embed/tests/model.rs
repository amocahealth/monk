//! The local Model2Vec model, when its files are at `MONK_TEST_MODEL_DIR`
//! (`monk model fetch` puts them in the user cache). Skipped otherwise.

#![cfg(feature = "model2vec")]

use std::fs;
use std::path::PathBuf;

use monk_embed::{EmbedError, Embedder, Model2Vec, cosine};

fn model_dir() -> Option<PathBuf> {
    let d = std::env::var_os("MONK_TEST_MODEL_DIR").map(PathBuf::from);
    if d.is_none() {
        eprintln!("skipping: set MONK_TEST_MODEL_DIR to a fetched potion-base-8M");
    }
    d
}

#[test]
fn the_model_embeds_by_meaning_and_refuses_damaged_files() {
    let Some(dir) = model_dir() else { return };
    let m = Model2Vec::load(&dir).unwrap();
    assert_eq!(m.dim(), 256);
    assert!(m.name().starts_with("potion-base-8M@"));
    let v = m.embed(&[
        "a novel set on a desert planet".into(),
        "science fiction book about sand and dunes".into(),
        "how to bake sourdough bread".into(),
    ]);
    assert!((cosine(&v[0], &v[0]) - 1.0).abs() < 1e-4, "unit length");
    assert!(cosine(&v[0], &v[1]) > cosine(&v[0], &v[2]));

    let bad = tempfile::tempdir().unwrap();
    for f in ["config.json", "tokenizer.json", "model.safetensors"] {
        fs::copy(dir.join(f), bad.path().join(f)).unwrap();
    }
    fs::write(bad.path().join("config.json"), "{}").unwrap();
    assert!(matches!(
        Model2Vec::load(bad.path()),
        Err(EmbedError::Corrupt { .. })
    ));
}
