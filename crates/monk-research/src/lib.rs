//! Monk's research model (docs/adr/0030, docs/research.md): what a
//! researcher's vault holds beyond linked pages.
//!
//! - [`reference`]: a bibliographic record, from BibTeX, CSL-JSON, a lookup
//!   or a `Source` note; citekeys, short citations, BibTeX out.
//! - [`bib`]: tolerant BibTeX/BibLaTeX and CSL-JSON readers.
//! - [`corpus`]: the vault's notes as the research views see them, with the
//!   templates folder left out and links resolved.
//! - [`library`]: the `Source` notes, who cites them, and the library's
//!   health (unresolved citekeys, duplicate DOIs).
//! - [`import`]: references into reviewed file operations: new `Source`
//!   and `Author` notes, merges into the ones already there.
//! - [`citegraph`]: cites, co-citation and bibliographic coupling.
//! - [`fetch`], [`lookup`], [`zotero`], [`ontology`]: the network, only on
//!   request, cached under `.monk/cache/`.
//! - [`discourse`]: claims, evidence, questions and hypotheses: balance,
//!   contradictions, provenance.
//! - [`bridges`]: concepts close in meaning but far apart in the graph.
//!
//! Nothing here writes the vault: plans are [`monk_vault::FileOp`]s the
//! user reviews, applied by `monk_vault::Vault::apply_op`.

pub mod bib;
pub mod bridges;
pub mod citegraph;
pub mod corpus;
pub mod discourse;
pub mod fetch;
pub mod import;
pub mod library;
pub mod lookup;
pub mod ontology;
pub mod reference;
pub mod zotero;

pub use corpus::Corpus;
pub use monk_core::ident;
pub use reference::{Person, Reference};

/// Why a research operation failed.
#[derive(Debug, thiserror::Error)]
pub enum ResearchError {
    /// A file or an answer could not be read; the text says where.
    #[error("{0}")]
    Parse(String),
    /// A request failed: no network, a refused address, an HTTP error.
    #[error("{0}")]
    Fetch(String),
    /// Nothing was found for the identifier or search.
    #[error("{0}")]
    NotFound(String),
    /// The request does not make sense; the text says why.
    #[error("{0}")]
    Invalid(String),
}
