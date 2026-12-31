# Changelog

All notable changes to `quadraui-syntax` are documented in this file. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file starts now, not retroactively -- `quadraui-syntax` has history
predating it (see `git log -- quadraui-syntax`); none of it is backfilled
here. `[Unreleased]` is where changelog discipline begins for this crate.

Unlike the `quadraui` Rust crate's own `CHANGELOG.md`, entries here are
written directly under `[Unreleased]` -- there is no `changelog.d/`
fragment step for this crate (that mechanism, and
`tools/changelog_check.py`'s enforcement of it, only covers
`quadraui/src/**`). This crate versions independently of `quadraui`'s own
release cadence, by ordinary semver as its own API changes; see its
`Cargo.toml` for the shared editor-layer publishing/MSRV policy decided
once across `quadraui-text`, `quadraui-edit`, `quadraui-vim`,
`quadraui-syntax` and `quadraui-editor`.

## [Unreleased]

### Migrating from 0.1 to 0.2

0.2.0 is the editor-layer crates' one breaking batch: `quadraui-text`,
`quadraui-vim`, `quadraui-edit`, `quadraui-editor` and `quadraui-syntax`
all move to 0.2.0 together and require each other at 0.2.0, so bump every
one you depend on at once (#4048).

- No `quadraui-syntax` item changed shape; 0.2.0 only moves this crate onto
  `quadraui-text` 0.2 (whose `Modifiers` is now `#[non_exhaustive]`; see
  that crate's migration note).

### Added

- `Syntax::fold_range_at`: the foldable `(start_line, end_line)` range
  headed by a given line, read from this `Syntax`'s own parse tree —
  functions/blocks and multi-line comments for Rust, functions/classes
  and multi-line strings for Python, objects/arrays for JSON, and
  sections/fenced code blocks for Markdown. Reads the tree directly
  rather than caching a separate fold-range list, so it stays correct
  through `apply_edit`/`reparse_incremental`'s own incremental reparse
  without any extra bookkeeping on every edit (#4104).

- Published to crates.io: `readme`, `documentation`, `keywords`,
  `categories`, a declared `rust-version` floor (matching quadraui's
  own, since this crate is a member of quadraui's cargo workspace and
  shares its root `Cargo.lock`) and tarball `exclude` hygiene, plus the
  `LICENSE-MIT`/`LICENSE-APACHE` symlinks the packaged tarball needs
  (#3392).

### Changed

- Requires `quadraui-text` 0.2 (#4048).

### Fixed

- The `quadraui-text` path dependency now carries an explicit `version`
  requirement; a version-less path dependency fails `cargo package`'s
  and `cargo publish`'s registry resolution (#3392).
