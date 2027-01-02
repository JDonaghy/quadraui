//! Guard against the published `.crate` shipping internal-only material
//! under `docs/` — session notes, independent framework/code-smell
//! audits, draft design proposals — that is noise on crates.io's source
//! viewer and docs.rs's packaged-source tab, and gives no consumer
//! anything they need at build or run time. `quadraui/Cargo.toml`'s
//! `exclude` list is what actually keeps those files out; this module is
//! the regression guard on that list staying correct as `docs/` grows.
//!
//! Two layers of guard, with different tradeoffs:
//!
//! - [`cargo_toml_exclude_matches_doc_classification`] parses
//!   `Cargo.toml`'s `exclude` array directly and checks it against
//!   [`INTERNAL_DOCS`]/[`CONSUMER_DOCS`] below. It is NOT `#[ignore]`d —
//!   it runs on a plain `cargo test`, so it fails the instant someone
//!   adds a new internal doc to [`INTERNAL_DOCS`] without a matching
//!   `Cargo.toml` entry, or vice versa, with no extra flag required.
//! - [`published_crate_excludes_internal_docs`]/
//!   [`published_crate_ships_consumer_docs`]/
//!   [`published_crate_ships_license_files`] run the actual
//!   `cargo package --list -p quadraui` cargo would use to build the
//!   `.crate` tarball, rather than re-implementing cargo's
//!   gitignore-style include/exclude matching — belt-and-braces proof
//!   that cargo's own matching agrees with the manifest-parsing test
//!   above. `#[ignore]`d by default: it shells out to a real `cargo`
//!   subprocess, which is slower and more environment-sensitive (needs
//!   a `cargo` on `PATH` or `$CARGO`, and a writable target dir) than
//!   this crate's other unit tests. Run explicitly:
//!
//!   ```sh
//!   cargo test -p quadraui --test source_guards -- --ignored
//!   ```
//!
//!   [`license_symlinks_resolve_to_real_license_text`] is a third, cheap
//!   layer specifically for the license symlinks: it doesn't shell out
//!   to `cargo package`, so it catches the realistic regression (the
//!   symlinks being deleted) on every plain `cargo test`, without
//!   waiting on the `--ignored` run above. It's `#[cfg(unix)]` (see its
//!   own doc comment), so it doesn't run on the Windows CI leg.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

/// `quadraui/`'s own crate dir (this test's `CARGO_MANIFEST_DIR`).
fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The markdown files under `docs/` that git tracks, as paths relative to
/// the crate root with forward slashes, or `None` when git can't answer.
///
/// `None` means "no tracking information available" — git isn't on `PATH`,
/// or this is an unpacked `.crate` tarball with no repository. Callers fall
/// back to classifying every `.md` they find, which keeps the guard strict
/// in exactly the environment where a stray scratch file can't exist.
fn tracked_docs() -> Option<HashSet<String>> {
    let output = Command::new("git")
        .args(["ls-files", "-z", "--", "docs"])
        .current_dir(crate_root())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    Some(
        stdout
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(|p| p.replace('\\', "/"))
            .collect(),
    )
}

/// Walks `docs/` and returns the markdown files that
/// [`INTERNAL_DOCS`]/[`CONSUMER_DOCS`] are required to classify, as paths
/// relative to the crate root with forward slashes.
///
/// `tracked` is the repository's view of `docs/` (see [`tracked_docs`]).
/// When it is `Some`, a markdown file git doesn't track is skipped: a
/// scratch note or an editor backup dropped under `docs/` is nobody's
/// published doc, and failing on it would turn a routine `cargo test` red
/// for a reason that has nothing to do with package hygiene. When it is
/// `None` every markdown file is classified, so the guard never weakens
/// itself just because git couldn't be consulted.
fn docs_to_classify(tracked: Option<&HashSet<String>>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut stack = vec![crate_root().join("docs")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()))
        {
            let entry = entry.expect("readable dir entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let is_dotfile = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'));
            if is_dotfile || path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let rel = path
                .strip_prefix(crate_root())
                .expect("entry is under crate_root()/docs")
                .to_str()
                .expect("utf8 path")
                .replace('\\', "/");
            if tracked.is_some_and(|t| !t.contains(&rel)) {
                continue;
            }
            seen.insert(rel);
        }
    }
    seen
}

/// Runs `cargo package --list -p quadraui` and returns the set of paths
/// (relative to the crate root, forward-slash separated, exactly as cargo
/// prints them) that would end up in the published tarball.
///
/// `--allow-dirty`: this crate's own worktree is routinely uncommitted
/// mid-session (this test may run against exactly that state), and a
/// dirty-tree refusal here would say nothing about whether the
/// include/exclude rules themselves are correct — the thing this test
/// actually checks.
fn packaged_files() -> HashSet<String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let output = Command::new(&cargo)
        .args([
            "package",
            "--list",
            "-p",
            "quadraui",
            "--allow-dirty",
            "--quiet",
        ])
        .current_dir(crate_root())
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn `{cargo} package --list -p quadraui`: {e}"));

    assert!(
        output.status.success(),
        "`cargo package --list -p quadraui` exited with {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    // `cargo package --list` is documented/observed to print forward
    // slashes on every platform this crate's CI runs, but that is
    // unverified on a Windows host — normalise defensively so a stray
    // `\` there doesn't silently fail every `files.contains("docs/...")`
    // check below.
    let files: HashSet<String> = String::from_utf8(output.stdout)
        .expect("cargo package --list output is UTF-8")
        .lines()
        .map(|line| line.trim().replace('\\', "/"))
        .filter(|line| !line.is_empty())
        .collect();

    assert!(
        !files.is_empty(),
        "`cargo package --list -p quadraui` printed no files at all — \
         the command probably failed silently"
    );

    files
}

/// Internal-only docs (contributor/maintainer material) that must NOT ride
/// along in the published tarball. Mirrors `Cargo.toml`'s `exclude` list —
/// kept as a literal list here (not derived from `Cargo.toml`) so this test
/// catches a mismatch between the two instead of trivially agreeing with
/// whatever `exclude` currently says.
const INTERNAL_DOCS: &[&str] = &[
    "docs/AGENT_CAPABILITY_NOTES.md",
    "docs/ARCHITECTURE.md",
    "docs/BACKEND.md",
    "docs/IME_INPUT_PROPOSAL.md",
    "docs/LESSONS.md",
    "docs/NATIVE_GUI_LESSONS.md",
    "docs/PRIMITIVE_RULES.md",
    "docs/ROWS_PROVIDER_PROPOSAL.md",
    "docs/SESSION_HISTORY.md",
    "docs/SMELL_AUDIT_2026-07.md",
    "docs/TESTING.md",
    "docs/UI_CRATE_DESIGN.md",
    "docs/WASM_BACKEND_PROPOSAL.md",
    "docs/WEB_BACKEND_PROPOSAL.md",
    "docs/WEB_GATEWAY_PROPOSAL.md",
    "docs/audits/EDITOR_CRATES_AUDIT_2026-12-23.md",
    "docs/audits/FRAMEWORK_AUDIT_2026-09-26.md",
    "docs/decisions/BINDING_CORE_PUBLISH_POLICY.md",
    "docs/decisions/BINDING_STRATEGY.md",
    "docs/decisions/BINDING_VERSION_POLICY.md",
];

/// Consumer-facing docs that must keep shipping — app authors are pointed
/// at these from the root `README.md` and `src/lib.rs`'s own rustdoc.
/// `docs/decisions/` is split across both lists, classified per file:
/// `DECISIONS.md` and `BACKEND_TRAIT_PROPOSAL.md` live here even though
/// they are also read at agent session start, because `DECISIONS.md`'s own
/// D-019 entry says explicitly it is written for an outside developer
/// deciding whether to depend on the crate; `BINDING_STRATEGY.md`,
/// `BINDING_CORE_PUBLISH_POLICY.md` and `BINDING_VERSION_POLICY.md` are in
/// [`INTERNAL_DOCS`] because they plan this repo's own binding roadmap,
/// workspace layout and promotion-gate rules, in in-repo epic numbers and
/// around manifests that live outside this crate dir. See `Cargo.toml`'s
/// `exclude` comment for the long form.
const CONSUMER_DOCS: &[&str] = &[
    "docs/APP_ARCHITECTURE.md",
    "docs/CLIPBOARD.md",
    "docs/COMPOSE.md",
    "docs/CONSUMER_PATTERNS.md",
    "docs/DB_CLIENT_PORT_PARITY.md",
    "docs/EDITOR_WIDGET_EMBEDDING.md",
    "docs/EVENT_ROUTING_TOUR.md",
    "docs/GUIDE.md",
    "docs/INSTALL.md",
    "docs/KITTY_KEYBOARD_PROTOCOL.md",
    "docs/TUI_CONSUMER_TOUR.md",
    "docs/decisions/BACKEND_TRAIT_PROPOSAL.md",
    "docs/decisions/DECISIONS.md",
];

#[test]
#[ignore = "shells out to a real `cargo package --list` subprocess"]
fn published_crate_excludes_internal_docs() {
    let files = packaged_files();

    for internal in INTERNAL_DOCS {
        assert!(
            !files.contains(*internal),
            "{internal} is in the published package — it's internal-only \
             material and should be covered by Cargo.toml's `exclude`"
        );
    }
}

#[test]
#[ignore = "shells out to a real `cargo package --list` subprocess"]
fn published_crate_ships_consumer_docs() {
    let files = packaged_files();

    for consumer_doc in CONSUMER_DOCS {
        assert!(
            files.contains(*consumer_doc),
            "{consumer_doc} is missing from the published package — it's \
             consumer-facing documentation the root README and lib.rs \
             rustdoc point readers at, and should NOT be covered by \
             Cargo.toml's `exclude`"
        );
    }
}

/// `quadraui/LICENSE-MIT` and `quadraui/LICENSE-APACHE` are symlinks to
/// the repo-root originals (see `Cargo.toml`'s `license.workspace`
/// comment for why symlinks rather than a `license-file` field), so
/// cargo's default packaging picks them up. This is the regression guard
/// on that: `cargo package --list` resolving a symlink to a path outside
/// the crate dir down to zero files, or the symlinks going missing, both
/// fail silently otherwise — there's no `cargo publish` dry run in this
/// repo's quality gate that would catch a licenseless tarball on its
/// own.
#[test]
#[ignore = "shells out to a real `cargo package --list` subprocess"]
fn published_crate_ships_license_files() {
    let files = packaged_files();

    for license_file in ["LICENSE-MIT", "LICENSE-APACHE"] {
        assert!(
            files.contains(license_file),
            "{license_file} is missing from the published package — this \
             crate is dual-licensed (`license.workspace = true` resolves \
             to \"MIT OR Apache-2.0\") but its `.crate` tarball carries no \
             license text at all. Check that `quadraui/{license_file}` \
             still exists as a symlink to the repo-root original and \
             isn't covered by Cargo.toml's `exclude`."
        );
    }

    // The bundled codicon font is third-party, CC-BY-4.0-licensed
    // (README.md's "Third-party assets" section) — separately from the
    // MIT/Apache dual license above, so its own attribution has to ship
    // too, not just the font bytes `include_bytes!` already pulls into
    // the compiled artifact regardless of what `cargo package` does.
    // `Cargo.toml` uses `exclude`, not `include`, so an `assets/` entry
    // added there later could silently drop the license text while
    // leaving the font (and the build) working.
    for codicon_asset in ["assets/codicon.ttf", "assets/CODICON_LICENSE"] {
        assert!(
            files.contains(codicon_asset),
            "{codicon_asset} is missing from the published package — the \
             bundled codicon font's CC-BY-4.0 attribution (and the font \
             itself) must ship in the `.crate` tarball, not just exist in \
             this checkout."
        );
    }
}

/// Cheap, always-run companion to [`published_crate_ships_license_files`]
/// above: that test only runs with `--ignored` (see the module doc), so
/// nothing in a plain `cargo test` would catch someone deleting, or
/// `.gitignore`-ing, `quadraui/LICENSE-MIT`/`LICENSE-APACHE` outright.
/// This reads each symlink's target content directly (no `cargo package`
/// subprocess needed) and checks it starts with the real license header.
///
/// ── Unix-only, deliberately (mirrors `tools/lint/src/githooks_worktree.rs`) ──
///
/// This asserts on the *content* a symlink resolves to, which only means
/// what it says on a platform where these paths are actually symlinks. A
/// Windows checkout without `core.symlinks` enabled in git materialises
/// each path as a regular file whose contents are the literal target
/// string (`../LICENSE-MIT`) rather than the license text — not a real
/// release-hygiene bug on that platform, just how non-symlink-aware
/// checkouts represent the tracked symlink, so this is `#[cfg(unix)]`
/// rather than asserting a false positive on Windows CI.
#[test]
#[cfg(unix)]
fn license_symlinks_resolve_to_real_license_text() {
    for (name, expected_prefix) in [
        ("LICENSE-MIT", "MIT License"),
        ("LICENSE-APACHE", "Apache License"),
    ] {
        let path = crate_root().join(name);
        let contents = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        assert!(
            contents.trim_start().starts_with(expected_prefix),
            "{} does not resolve to the real license text (starts with: \
             {:?}) — most likely cause: a checkout without symlink \
             support, where this file materialises as a plain text file \
             containing the literal symlink target path instead of the \
             license text. Package releases from a checkout with working \
             symlinks. (Could also mean the symlink was replaced with a \
             hand-written stub, or the root LICENSE file was truncated.)",
            path.display(),
            contents.lines().next().unwrap_or("").trim(),
        );
    }
}

/// `INTERNAL_DOCS` and `CONSUMER_DOCS` above must not overlap and, together
/// with the always-excluded `tests/`/`benches/` directories, should account
/// for everything currently under `docs/` — guards this test's own two
/// lists from silently going stale as new docs are added on either side
/// without being added here.
#[test]
fn internal_and_consumer_doc_lists_cover_docs_dir_with_no_overlap() {
    let internal: HashSet<&str> = INTERNAL_DOCS.iter().copied().collect();
    let consumer: HashSet<&str> = CONSUMER_DOCS.iter().copied().collect();
    assert!(
        internal.is_disjoint(&consumer),
        "a path appears in both INTERNAL_DOCS and CONSUMER_DOCS"
    );

    let seen = docs_to_classify(tracked_docs().as_ref());

    let known: HashSet<String> = internal
        .iter()
        .chain(consumer.iter())
        .map(|s| s.to_string())
        .collect();

    let unknown: Vec<&String> = seen.difference(&known).collect();
    assert!(
        unknown.is_empty(),
        "docs/ contains file(s) not classified in either INTERNAL_DOCS or \
         CONSUMER_DOCS in this test: {unknown:?} — classify them (see \
         quadraui/Cargo.toml's `exclude` comment for the policy) and add \
         them to one of the two lists above"
    );
}

/// The classification walk must only demand classification of docs the
/// repository actually tracks, and must fall back to demanding it of every
/// markdown file when git can't be consulted.
///
/// Both directions are asserted against a synthetic `tracked` set rather
/// than by writing a scratch file into `docs/`, so the test never mutates
/// the worktree it is checking.
#[test]
fn classification_walk_skips_untracked_docs_but_not_when_git_is_unavailable() {
    let all = docs_to_classify(None);
    assert!(
        all.contains("docs/PRIMITIVE_RULES.md"),
        "unfiltered walk should find every markdown doc under docs/, got {all:?}"
    );

    // Nothing tracked: every file the walk found is treated as a stray and
    // skipped, so no classification is demanded.
    assert!(
        docs_to_classify(Some(&HashSet::new())).is_empty(),
        "an empty tracked set should leave nothing to classify"
    );

    // One doc tracked: that doc, and only that doc, is classified — even
    // though the walk saw all of them.
    let one: HashSet<String> = ["docs/PRIMITIVE_RULES.md".to_string()]
        .into_iter()
        .collect();
    assert_eq!(docs_to_classify(Some(&one)), one);

    // When git *is* available — every CI leg and every worktree — it must
    // report real docs under forward-slash paths, so the filter above
    // matches the walk's output instead of silently skipping everything.
    if let Some(tracked) = tracked_docs() {
        assert!(
            tracked.contains("docs/PRIMITIVE_RULES.md"),
            "git ls-files should report tracked docs with forward slashes, got {tracked:?}"
        );
    }
}

/// Parses `Cargo.toml`'s `[package] exclude = [...]` array into a set of
/// entries exactly as written (e.g. `"docs/audits/"`, a directory prefix,
/// alongside `"docs/BACKEND.md"`, an exact file).
///
/// Deliberately a hand-rolled line scan, not a TOML parser — `exclude` is
/// always a flat array of double-quoted strings in this manifest (see the
/// literal below), and `src/lib.rs`'s own `package_version`/
/// `declared_rust_version` tests already establish the pattern of parsing
/// `include_str!("../Cargo.toml")` this way rather than adding a parsing
/// dependency just to read one key back out of a manifest this crate
/// already owns.
fn cargo_toml_exclude_entries() -> HashSet<String> {
    let manifest = std::fs::read_to_string(crate_root().join("Cargo.toml"))
        .expect("quadraui/Cargo.toml is readable");
    let after_key = manifest
        .split_once("exclude = [")
        .expect("quadraui/Cargo.toml has a `[package] exclude = [...]` array")
        .1;
    let array_body = after_key
        .split_once(']')
        .expect("`exclude = [` is closed by a `]` somewhere later in the manifest")
        .0;
    array_body
        .split(',')
        .filter_map(|entry| {
            let entry = entry.trim();
            entry
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(str::to_string)
        })
        .collect()
}

/// A doc path is excluded from the published tarball if it (or a directory
/// prefix of it, e.g. `"docs/audits/"` covering
/// `"docs/audits/FRAMEWORK_AUDIT_2026-09-26.md"`) appears in `exclude`.
fn is_excluded(exclude: &HashSet<String>, path: &str) -> bool {
    exclude.contains(path)
        || exclude
            .iter()
            .any(|e| e.ends_with('/') && path.starts_with(e))
}

/// The regression guard the two `#[ignore]`d subprocess tests above cannot
/// provide on their own: this runs on every plain `cargo test`, with no
/// `--ignored` flag (nothing in this repo's CI or `docs/TESTING.md` quality
/// gate ever passes one), so it is the one check that actually fires the
/// instant `INTERNAL_DOCS`/`CONSUMER_DOCS` and `Cargo.toml`'s `exclude`
/// array drift apart — e.g. a new internal doc added to `INTERNAL_DOCS`
/// here without a matching `Cargo.toml` entry, which the subprocess tests
/// above would only catch on an explicit `--ignored` run nobody makes by
/// default.
#[test]
fn cargo_toml_exclude_matches_doc_classification() {
    let exclude = cargo_toml_exclude_entries();
    assert!(
        !exclude.is_empty(),
        "parsed zero entries out of quadraui/Cargo.toml's `exclude` array — \
         the parser probably doesn't match the manifest's current layout"
    );

    for internal in INTERNAL_DOCS {
        assert!(
            is_excluded(&exclude, internal),
            "{internal} is in INTERNAL_DOCS but Cargo.toml's `exclude` array \
             doesn't cover it — add it (or a covering directory prefix) to \
             `exclude`, or this file WILL ship in the published package"
        );
    }

    for consumer_doc in CONSUMER_DOCS {
        assert!(
            !is_excluded(&exclude, consumer_doc),
            "{consumer_doc} is in CONSUMER_DOCS but Cargo.toml's `exclude` \
             array covers it — either un-exclude it, or move it to \
             INTERNAL_DOCS if it really shouldn't ship"
        );
    }
}
