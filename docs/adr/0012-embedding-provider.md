# 0012. Embeddings come from a local static model, fetched once on request

- Status: Accepted
- Date: 2026-12-08

## Context

Semantic search, link suggestions and the agent's `semantic_search` tool
need a vector for each piece of a note, and one for each query. Relate
stores vectors as list properties and searches them with an exact top-k scan
(`db.index.vector.queryNodes`; the vector index is metadata only). Relate
computes no embeddings, so Monk has to.

Forces:

- **Local means local.** Monk runs with no account and no network. Note
  bodies should not leave the machine to be searched.
- **Cost per index.** `monk index` runs often (the watcher, the app, every
  `monk ask`). Re-embedding must be cheap, and skipped for unchanged text.
- **Build and binary.** Monk is one Rust workspace with no native build
  steps; a dependency that downloads a native runtime at build time breaks
  offline builds.
- **Tests run offline** and must not need a model file.

Candidates, measured on `examples/vault` (15 notes, 4.3 KB) on the
development machine (12 cores, release build):

| Candidate | Load | Embed vault | Dim | Size | Licence | Notes |
|---|---|---|---|---|---|---|
| Model2Vec `potion-base-8M` via `model2vec-rs` 0.6 | 104 ms | 4.3 ms | 256 | 30 MB model, +6.5 MB binary | MIT (crate and model) | Static token embeddings, pure Rust (`tokenizers` with `fancy-regex`), ~98 crates |
| Hashed bag of words (built in) | 0 | < 1 ms | 256 | 0 | ours | Lexical only: matches words, not meaning |
| fastembed / ONNX (`ort`) with a MiniLM-class model | not built | | 384 | 90 MB model, native ONNX Runtime | Apache-2.0 / MIT | `ort` fetches a prebuilt native library at build time; transformer inference is 10-100x slower on CPU |
| An embeddings API | n/a | network | 1024+ | 0 | n/a | Needs a key and sends note text off the machine |

Query results with `potion-base-8M` (top 3, rebounded cosine):

- "science fiction novels about deserts": Dune 0.44, Hyperion 0.35, The Left Hand of Darkness 0.34
- "how links between notes create meaning": Knowledge Graph 0.56, Second Brain 0.50, Welcome 0.48
- "people who wrote books": Hyperion, The Left Hand of Darkness, Piranesi (author notes rank lower)

Good enough for "find notes about this", weaker on abstract questions, the
trade every static model makes for being fast.

## Decision

1. The default embedder is **Model2Vec `minishlab/potion-base-8M`**, run by
   `model2vec-rs` (default features off; `fancy-regex` on, so no C build and
   no Hub client).
2. The model is **never downloaded silently**. `monk model fetch` downloads
   `config.json`, `tokenizer.json` and `model.safetensors` from Hugging Face
   at a pinned revision (`bf8b056651a2c21b8d2565580b8569da283cab23`),
   checks each file's BLAKE3 digest against a value compiled into Monk, and stores
   them in the user cache (`$XDG_CACHE_HOME/monk/models/potion-base-8M`, or
   `[embed] model_dir`). One copy serves every vault. Without it, semantic
   commands say what to run.
3. A **hashed bag-of-words embedder** (`[embed] model = "hash"`) is built in:
   deterministic, no download, lexical only. Tests use it; a user who wants
   no download at all can choose it.
4. Notes are split into **chunks** by heading and paragraph. Each chunk is a
   `Chunk` node with its text, its heading and an embedding. Its `hash` is the
   BLAKE3 hash of the model name and the text, so an unchanged chunk is never
   re-embedded and a model change re-embeds everything. The vector index
   `chunk_embedding` is created with the model's dimension; `(:Meta {key:
   'embed'})` records the model and dimension it was built with.
5. Chunks are derived data, like the rest of the vault projection: `rm -rf
   .monk/graph && monk index` rebuilds them. They are not promoted to Neo4j.

## Consequences

- Semantic search works offline with no key, after one explicit download.
- Changing the model (or its dimension) drops the chunks and the index and
  rebuilds them on the next index; nothing else is affected.
- The `Embedder` trait keeps a second provider (an ONNX model, an API) a new
  implementation, not a schema change; it would need its own ADR because it
  changes where note text goes.
- An exact scan costs O(chunks) per query: a few ms per thousand chunks.
  Large vaults may need a real ANN index later; Relate's index DDL is already
  Neo4j-compatible.
