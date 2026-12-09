---
title: "Phase 3: Properties, types and collections (PLAN.md phase 1.5)"
status: completed
priority: P1
effort: "5d"
dependencies: [1]
---

# Phase 3: Properties, types and collections (PLAN.md phase 1.5)

## Goal

Frontmatter values are typed (Obsidian property types). Notes have AnyType-style
types defined in `.monk/types/*.toml`. `monk new` creates from a type. `monk check`
reports mismatches. Collections are ordered link lists.

## PLAN.md items covered

- Typed properties
- Types + `monk types`
- `monk new <type> "<title>"`
- `monk check`
- Collections

## Current state (audit 2026-12-08)

All not started.
- `.obsidian/types.json` is not read.
- `App::properties` (`monk-app/src/lib.rs:253`) returns untyped values.
- `schema.rs` has no `Type` label and no `via` on `LINKS_TO`.
- `edit.rs:260` already allowlists `.monk/types/`.

## Context

[ADR 0006](../../docs/adr/0006-types-and-property-types.md) is the contract:
- types live in `.monk/types/<Type>.toml`
- value types are read from `.obsidian/types.json` and written back when a type is set

## Files

- Create:
  - `crates/monk-vault/src/props.rs` (property types, coercion, `types.json` read/write)
  - `crates/monk-vault/src/types.rs` (type definitions: properties, template, folder, icon, layout)
- Modify:
  - `crates/monk-core/src/note.rs` (typed property values, `note_type`)
  - `crates/monk-vault/src/parse.rs` (link-valued properties keep their key as `via`)
  - `crates/monk-graph/src/schema.rs` + `docs/data-model.md` (`Type` label + `type_name` constraint, `OF_TYPE`, `LINKS_TO.via`, typed scalar props on `Note` under a `p_` prefix or a map, per Relate's support; scout it)
  - `crates/monk-graph/src/sync.rs`
  - CLI: `types`, `new`, `check`
  - `crates/monk-app/src/lib.rs` (`create_note` with a type; `{{type}}` comes in phase 5)
  - `examples/vault` (`.monk/types/Book.toml`, `Person.toml`, `Task.toml`; typed notes; a `Collection` note; `.obsidian/types.json`)
- Docs: `docs/vault-format.md`, `docs/data-model.md`, `docs/cli.md`, README, parity statuses

## Steps

1. Scout Relate's property value support (list, date, datetime) with the `relate` skill. Decide the storage of typed values: native types where supported, ISO strings otherwise.
2. `props.rs`:
   - Types: text, number, checkbox, date, datetime, list (multitext), tags, aliases, link.
   - Coerce raw YAML by the declared type, and infer when undeclared (Obsidian's rules).
   - Read and write `types.json` (preserving unknown keys; writes go through `FileOp::Put` with a preview).
3. Link-valued properties (`author: "[[Jane]]"`, lists of links) → `LINKS_TO {via: key}`.
4. `types.rs`:
   - parse `.monk/types/*.toml` (properties with value types and `required`, template, folder, icon)
   - `type:` frontmatter → `OF_TYPE`
   - `monk types` lists each type with its count and properties
5. `monk new <type> "<title>"`: the type's folder and template (phase 5's renderer; `{{type}}` is added there). The plan is shown, then created with `FileOp` create-if-absent. Setting a type writes the property types to `types.json` (preview).
6. `monk check`: missing required properties, wrong value types, unknown type; exit code 1 when any are found; `--format json`.
7. Collections: a note with `type: Collection` and an ordered `items:` link list → `LINKS_TO {via:'items', order:i}`. `monk links` shows the order.

## Tests

- Coercion table tests, per type, including invalid values.
- `types.json` round trip keeps unknown keys.
- Sync: `OF_TYPE`, `via` and `order` present. Re-index unchanged.
- `monk new Book "Dune"` creates in the right folder with the template. Running it again refuses (create-if-absent).
- `monk check` on a planted bad note.

## Success criteria

- The example vault has typed Book, Person and Task notes. `monk check` is clean on it and flags the planted fixture in tests.
- The vault still opens in Obsidian with the same property types (`types.json` compatible).

## Todo

- [x] Scout Relate value types
- [x] props.rs + types.json
- [x] LINKS_TO {via}
- [x] types.rs + Type nodes + monk types
- [x] monk new <type>
- [x] monk check
- [x] Collections
- [x] Example vault types; docs; PLAN.md ticks
