# 0024. Product identity: "Monk" by AMOCA Inc., `com.amoca.monk`, proprietary licence

- Status: Accepted
- Date: 2026-12-11

## Context

Monk was released as "Monk contributors", in the public domain (Unlicense),
with the bundle id `io.github.amocahealth.monk`. AMOCA Inc. now owns and
ships the product. Some of the old identity is persisted on users' machines:

- the macOS bundle id and the Windows installer's identity (cargo-packager's
  `identifier`), and the name of the `monk://` link handler;
- the OS keychain service that the app's API keys are filed under (`monk`,
  ADR 0021).

Other names carry no organisation and are written into vaults, scripts and
user habits: the `monk://` scheme, the `monk` and `monk-app` binaries and
package, `.monk/`, `MONK_*` environment variables and the `monk` config
directory.

## Decision

- **Licence.** Monk is proprietary: `LICENSE` reads "Copyright (c) 2026 AMOCA
  Inc. All rights reserved." Every crate declares `license =
  "LicenseRef-Proprietary"`, `authors = ["AMOCA Inc."]` and `publish = false`.
  Dependencies keep their own licences; `deny.toml` lists the ones we accept
  and CI runs `cargo deny check`. The bundled Relate stays Apache 2.0 with its
  notice (ADR 0017).
- **Credit.** One source, `monk_core::brand` (product, company, bundle id,
  copyright, `user_agent()`), feeds the CLI's `--version` and `--help`, the
  app's Settings > About, the HTTP `User-Agent` (`Monk/<version> (AMOCA
  Inc.)`), and a `<meta name="generator" content="Monk by AMOCA Inc.">` on
  published and exported pages. Published pages show no visible credit.
- **Ids.** The bundle id becomes `com.amoca.monk`; the link handler
  `com.amoca.monk.link`. The keychain service becomes `com.amoca.monk`; a key
  still filed under the old service `monk` is read, copied to the new one and
  then removed from the old one, so nobody has to type their key again.
  Deleting a key clears both services.
- **Kept.** The `monk://` scheme, binary and package names, `.monk/`,
  `MONK_*` and the `monk` config directory do not change.

## Consequences

- Earlier public-domain releases stay public domain; the change applies from
  this release on. The licence text should be confirmed by counsel before the
  first release under it.
- macOS treats `com.amoca.monk` as a new app: WebKit's data store and the
  Gatekeeper "first open" prompt start fresh. Monk keeps no state in the
  WebKit store (settings live in the `monk` config directory), so nothing is
  lost.
- Windows installs the new identity beside the old one. Release notes tell
  users to uninstall the old build first; both register `monk://` under
  `HKCU\Software\Classes\monk`, and the last installed wins.
- The keychain migration happens on the first read, so a machine that never
  opens the AI settings or runs the agent keeps the old entry until then. If
  removing the old entry fails, the key still works from the new service and
  the failure is not shown as an error.
- The repository URL (`github.com/amocahealth/monk-note`) is unchanged; moving
  it is a separate decision.

## Update (2026-12-12)

The repository moved to `github.com/amocahealth/monk`; GitHub redirects the
old `monk-note` address. `Cargo.toml`'s `repository`, the README and
`docs/install.md` use the new one. The folder name of an existing checkout
does not matter.
