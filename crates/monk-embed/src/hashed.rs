//! A lexical embedder: words hashed into buckets. No model, no download,
//! the same vector for the same text on every machine. It finds notes that
//! share words, not notes that share meaning.

use crate::{Embedder, normalize};

/// The lexical embedder: each word is hashed into one of `dim` buckets.
pub struct Hashed {
    dim: usize,
    name: String,
}

/// Words too common to say anything about a note.
const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "has", "have", "in",
    "is", "it", "its", "of", "on", "or", "that", "the", "this", "to", "was", "were", "with",
];

impl Hashed {
    /// An embedder with `dim` buckets (at least 1), named `hash-{dim}`.
    pub fn new(dim: usize) -> Self {
        Hashed {
            dim: dim.max(1),
            name: format!("hash-{dim}"),
        }
    }

    fn one(&self, text: &str) -> Vec<f32> {
        let mut counts = std::collections::HashMap::<String, u32>::new();
        for word in text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .filter(|w| !STOP.contains(&w.as_str()))
        {
            *counts.entry(word).or_default() += 1;
        }
        let mut v = vec![0f32; self.dim];
        for (word, n) in counts {
            let h = blake3::hash(word.as_bytes());
            let b = h.as_bytes();
            let bucket = u64::from_le_bytes(b[..8].try_into().unwrap_or_default());
            let sign = if b[8] & 1 == 0 { 1.0 } else { -1.0 };
            v[(bucket % self.dim as u64) as usize] += sign * (1.0 + (n as f32).ln());
        }
        normalize(&mut v);
        v
    }
}

impl Embedder for Hashed {
    fn name(&self) -> &str {
        &self.name
    }
    fn dim(&self) -> usize {
        self.dim
    }
    fn embed(&self, texts: &[String]) -> Vec<Vec<f32>> {
        texts.iter().map(|t| self.one(t)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cosine;

    #[test]
    fn shared_words_score_higher() {
        let h = Hashed::new(256);
        let v = h.embed(&[
            "Spice melange on the desert planet Arrakis".into(),
            "Arrakis is a desert planet".into(),
            "Recipes for sourdough bread".into(),
            "".into(),
        ]);
        assert!((cosine(&v[0], &v[0]) - 1.0).abs() < 1e-5);
        assert!(cosine(&v[0], &v[1]) > cosine(&v[0], &v[2]) + 0.3);
        assert!(v[3].iter().all(|x| *x == 0.0), "nothing to embed");
        assert_eq!(
            v[0],
            h.embed(&["spice MELANGE on the desert planet arrakis".into()])[0]
        );
    }
}
