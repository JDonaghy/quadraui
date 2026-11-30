#!/usr/bin/env python3
"""Decision logic for `.github/workflows/release.yml`'s release gate (#1368).

The workflow runs on every push to `main`. Most of those pushes don't bump
`quadraui/Cargo.toml`'s version, so most runs must be a no-op — this module
is the part of that decision worth testing outside a real GitHub Actions run:

  - tag `v<version>` already exists on the remote -> no-op (nothing to do;
    this merge didn't bump the version, or it was already released)
  - tag missing and `CHANGELOG.md` has a non-empty `## [<version>]` section
    -> publish (the workflow then runs `cargo publish`, pushes the tag, and
    creates the GitHub release)
  - tag missing and the changelog section is missing/empty -> fail, before
    any tag is pushed or anything is published

Five subcommands, used from `release.yml` and `ci.yml`:

    python3 scripts/release_decide.py decide \\
        --version 0.1.2 --remote origin --repo-dir .

    python3 scripts/release_decide.py notes \\
        --changelog CHANGELOG.md --version 0.1.2 --out notes.md

    python3 scripts/release_decide.py check-lock --repo-dir .

    python3 scripts/release_decide.py version --repo-dir .

    python3 scripts/release_decide.py check-binding-versions --repo-dir .

`decide` exits 0 and prints `decision=noop` or `decision=publish` (also
appended to the file named by `$GITHUB_OUTPUT`, if set) and touches the
network only via `git ls-remote` against the real remote tags, never the
shallow local checkout. `notes` extracts the `## [<version>]` CHANGELOG.md
section (truncated, with a pointer back to CHANGELOG.md, when it would
exceed GitHub's release-body limit) and exits 1, writing nothing, if that section is missing or empty —
`ci.yml`'s `changelog-version-check` job runs this on the `develop` -> `main`
promotion PR itself, against the version `version` below reads, so a
CHANGELOG still titled `## [Unreleased]` fails the PR before merge instead of
only `release.yml`'s own, identical check catching it after `main` has
already moved.

`version` prints `version=<X.Y.Z>` (also appended to `$GITHUB_OUTPUT`),
reading `quadraui/Cargo.toml`'s `[package]` version directly — no `cargo`
invocation, so it works in a checkout-only job with no toolchain installed,
the same reason `check-lock` reads both its files directly instead of
shelling out to `cargo metadata`.

`check-lock` guards against a version bump that edited `quadraui/Cargo.toml`
directly instead of going through `scripts/release.py prepare`, which also
refreshes `Cargo.lock`. It compares the `version =` field of
`quadraui/Cargo.toml` against the `version =` of `Cargo.lock`'s
`[[package]] name = "quadraui"` entry and fails if they disagree, which is
exactly the mismatch `cargo publish --locked` would reject later. It runs
before `decide` or `notes`, and never rewrites the lockfile — the point is
to report the mismatch, not to paper over it.

`check-lock` deliberately reads both files directly instead of shelling out
to `cargo update -p quadraui --offline`: that call needs a populated
registry index for every one of quadraui's dependencies, which a fresh
CI checkout does not have, so it fails on a perfectly fresh lockfile. Plain
file reads make this check hermetic, toolchain-free and identical on every
host.

`check-binding-versions` enforces the policy in
`quadraui/docs/decisions/BINDING_VERSION_POLICY.md`: a binding's *minor*
version must equal `quadraui/Cargo.toml`'s minor version; its patch version
is independent and may move on its own. It reads
`quadraui-py/pyproject.toml`, `quadraui-py/Cargo.toml`,
`quadraui-binding-core/Cargo.toml`, and `quadraui-lua/Cargo.toml` (all plain
`version = "X.Y.Z"` TOML lines, reusing `manifest_version` below) plus
`quadraui-node/package.json`'s `"version"` field, and fails naming every
file whose minor disagrees. It also checks every path dependency that
carries its own crates.io `version` requirement (`quadraui-binding-core`'s
`quadraui` dependency, and `quadraui-lua`'s `quadraui` and
`quadraui-binding-core` dependencies) against that same minor, since each
of those path targets also publishes itself — a dependency's `version`
requirement that drifts fails to resolve at publish time. `ci.yml`'s
`changelog-version-check` job runs it on the same `develop` -> `main`
promotion PR this module's other release-commit checks gate, so a binding
left behind by a crate minor bump fails before `main` moves, not after.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Callable


def changelog_section(text: str, version: str) -> str:
    """Return the body of CHANGELOG.md's `## [<version>]` section.

    Everything after the matching `## [<version>]` header line, up to (not
    including) the next `## [` header. Returns "" if no such header exists.
    """
    header = f"## [{version}]"
    lines = text.splitlines()
    body: list[str] = []
    in_section = False
    for line in lines:
        if line.startswith(header):
            in_section = True
            continue
        if in_section and line.startswith("## ["):
            break
        if in_section:
            body.append(line)
    return "\n".join(body)


def tag_exists(remote: str, tag: str, repo_dir: Path) -> bool:
    """Whether `tag` exists on `remote`, checked against the remote directly.

    Deliberately `git ls-remote`, not a local `git tag`/`git rev-parse`
    check: a shallow `actions/checkout` has no tag refs at all, so a local
    check would always say "missing" and every version bump would try to
    re-create a tag that already exists upstream.
    """
    result = subprocess.run(
        ["git", "ls-remote", "--exit-code", "--tags", remote, f"refs/tags/{tag}"],
        cwd=repo_dir,
        capture_output=True,
        text=True,
    )
    if result.returncode == 0:
        return True
    if result.returncode == 2:
        return False
    raise RuntimeError(
        f"git ls-remote failed (exit {result.returncode}): {result.stderr.strip()}"
    )


def _write_github_output(name: str, value: str) -> None:
    path = os.environ.get("GITHUB_OUTPUT")
    if not path:
        return
    with open(path, "a", encoding="utf-8") as f:
        f.write(f"{name}={value}\n")


def cmd_decide(args: argparse.Namespace) -> int:
    tag = f"v{args.version}"
    try:
        exists = tag_exists(args.remote, tag, Path(args.repo_dir))
    except RuntimeError as exc:
        print(f"::error::{exc}", file=sys.stderr)
        return 1
    decision = "noop" if exists else "publish"
    print(f"decision={decision}")
    _write_github_output("decision", decision)
    _write_github_output("tag", tag)
    return 0


MANIFEST_VERSION_RE = re.compile(r'(?m)^version\s*=\s*"([^"]+)"')


def manifest_version(cargo_toml_text: str) -> str | None:
    """Return `quadraui/Cargo.toml`'s `[package]` version, or None.

    The first top-level `version = "..."` line in the manifest, which is
    the one `[package]` owns: every later `version =` sits inside a
    `[dependencies.*]`-style table.
    """
    match = MANIFEST_VERSION_RE.search(cargo_toml_text)
    return match.group(1) if match else None


def locked_version(cargo_lock_text: str, package: str) -> str | None:
    """Return `package`'s version from a `Cargo.lock`, or None if absent.

    `Cargo.lock` is a sequence of `[[package]]` tables, each with its own
    `name`/`version` pair, so this walks the lines and returns the
    `version` that follows the matching `name`.
    """
    found = False
    for line in cargo_lock_text.splitlines():
        stripped = line.strip()
        if stripped == f'name = "{package}"':
            found = True
        elif found:
            match = re.fullmatch(r'version\s*=\s*"([^"]+)"', stripped)
            if match:
                return match.group(1)
            if stripped.startswith("[["):
                return None
    return None


def cmd_check_lock(args: argparse.Namespace) -> int:
    repo_dir = Path(args.repo_dir)
    manifest_path = repo_dir / "quadraui" / "Cargo.toml"
    lock_path = repo_dir / "Cargo.lock"

    for path in (manifest_path, lock_path):
        if not path.is_file():
            print(f"::error::{path} does not exist", file=sys.stderr)
            return 1

    declared = manifest_version(manifest_path.read_text(encoding="utf-8"))
    if declared is None:
        print(
            f'::error::no `version = "..."` line in {manifest_path}',
            file=sys.stderr,
        )
        return 1

    locked = locked_version(lock_path.read_text(encoding="utf-8"), "quadraui")
    if locked is None:
        print(
            f'::error::{lock_path} has no `[[package]] name = "quadraui"` entry — '
            "regenerate it with `cargo update -p quadraui --offline` and commit "
            "the result.",
            file=sys.stderr,
        )
        return 1

    if locked != declared:
        print(
            f"::error::Cargo.lock is stale: quadraui/Cargo.toml declares version "
            f"{declared} but Cargo.lock pins {locked}. `cargo publish --locked` "
            "rejects that. Bump the version with `scripts/release.py prepare "
            "X.Y.Z`, which refreshes Cargo.lock in the same commit, or run "
            "`cargo update -p quadraui --offline` and commit the result.",
            file=sys.stderr,
        )
        return 1

    print(f"Cargo.lock matches quadraui/Cargo.toml's version ({declared}).")
    return 0


VERSION_FORMAT_RE = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$")


def cmd_version(args: argparse.Namespace) -> int:
    repo_dir = Path(args.repo_dir)
    manifest_path = repo_dir / "quadraui" / "Cargo.toml"

    if not manifest_path.is_file():
        print(f"::error::{manifest_path} does not exist", file=sys.stderr)
        return 1

    version = manifest_version(manifest_path.read_text(encoding="utf-8"))
    if version is None or not VERSION_FORMAT_RE.match(version):
        print(
            f'::error::{manifest_path} has no valid `version = "X.Y.Z"` '
            f"`[package]` line (found {version!r})",
            file=sys.stderr,
        )
        return 1

    print(f"version={version}")
    _write_github_output("version", version)
    return 0


def minor_version(version: str) -> str:
    """Return the `"X.Y"` minor-version prefix of an `"X.Y.Z[-pre]"` string.

    Falls back to `version` unchanged if it has fewer than two dot-separated
    components — callers only ever feed this a value `VERSION_FORMAT_RE` (or
    an equivalent npm/PyPI-style parse) has already accepted, so that path
    is defensive, not a real input shape.
    """
    parts = version.split(".")
    return ".".join(parts[:2]) if len(parts) >= 2 else version


def package_json_version(text: str) -> str | None:
    """Return a `package.json` document's top-level `"version"` field.

    `None` if the text isn't valid JSON or has no string `"version"` key —
    the same "report, don't guess" shape `manifest_version` uses for a
    missing TOML `version =` line.
    """
    try:
        data = json.loads(text)
    except json.JSONDecodeError:
        return None
    value = data.get("version") if isinstance(data, dict) else None
    return value if isinstance(value, str) else None


# Binding manifests `check-binding-versions` reads, each paired with the
# function that extracts its `version` field. `quadraui-py/pyproject.toml`,
# `quadraui-py/Cargo.toml`, `quadraui-binding-core/Cargo.toml`, and
# `quadraui-lua/Cargo.toml` are all plain TOML with a top-level
# `version = "X.Y.Z"` line, the same shape `manifest_version` already
# parses for `quadraui/Cargo.toml` itself. `quadraui-node/package.json` is
# JSON, so it needs `package_json_version` instead.
BINDING_MANIFESTS: tuple[tuple[str, Callable[[str], str | None]], ...] = (
    ("quadraui-py/pyproject.toml", manifest_version),
    ("quadraui-py/Cargo.toml", manifest_version),
    ("quadraui-binding-core/Cargo.toml", manifest_version),
    ("quadraui-lua/Cargo.toml", manifest_version),
    ("quadraui-node/package.json", package_json_version),
)


# Path dependencies that carry their own crates.io `version` requirement
# alongside their `path`, because the crate on the other end of that path
# also publishes itself (see each crate's own Cargo.toml comment for why a
# bare `path` dependency with no `version` would make it unpublishable):
# (the dependent's own entry in `BINDING_MANIFESTS` above, the dependency's
# `path = "..."` fragment to find). Each one's `version` requirement must
# track the same crate minor as `BINDING_MANIFESTS` itself checks, since
# every crate named here moves its minor in lockstep with `quadraui`'s own.
PATH_DEPENDENCY_CHECKS: tuple[tuple[str, str], ...] = (
    ("quadraui-binding-core/Cargo.toml", "../quadraui"),
    ("quadraui-lua/Cargo.toml", "../quadraui"),
    ("quadraui-lua/Cargo.toml", "../quadraui-binding-core"),
)


def path_dependency_version(cargo_toml_text: str, path_fragment: str) -> str | None:
    """Return the `version` requirement on the path dependency whose
    `path = "<path_fragment>"` appears in `cargo_toml_text`
    (`quadraui = { path = "../quadraui", version = "X.Y", ... }`), or
    `None` if no line names that path.

    Reads the one line that names `path = "<path_fragment>"`, so it never
    confuses this with the `[package]` version `manifest_version` reads, or
    with any other dependency table's own `version` field.
    """
    for line in cargo_toml_text.splitlines():
        if f'path = "{path_fragment}"' in line:
            match = re.search(r'version\s*=\s*"([^"]+)"', line)
            return match.group(1) if match else None
    return None


def cmd_check_binding_versions(args: argparse.Namespace) -> int:
    repo_dir = Path(args.repo_dir)
    crate_path = repo_dir / "quadraui" / "Cargo.toml"

    if not crate_path.is_file():
        print(f"::error::{crate_path} does not exist", file=sys.stderr)
        return 1

    crate_version = manifest_version(crate_path.read_text(encoding="utf-8"))
    if crate_version is None:
        print(
            f'::error::{crate_path} has no `version = "..."` line', file=sys.stderr
        )
        return 1
    crate_minor = minor_version(crate_version)

    mismatches: list[tuple[str, str]] = []
    texts_by_path: dict[str, str] = {}
    for rel_path, read_version in BINDING_MANIFESTS:
        path = repo_dir / rel_path
        if not path.is_file():
            print(f"::error::{path} does not exist", file=sys.stderr)
            return 1
        text = path.read_text(encoding="utf-8")
        texts_by_path[rel_path] = text
        version = read_version(text)
        if version is None:
            print(f"::error::{path} has no readable version", file=sys.stderr)
            return 1
        if minor_version(version) != crate_minor:
            mismatches.append((rel_path, version))

    # Each entry's own crate also publishes to crates.io, so its path
    # dependency carries its own `version` requirement alongside the
    # `path` -- a second place the crate's minor has to be reflected,
    # independent of the `[package] version` line `BINDING_MANIFESTS`
    # already checks above. Catching drift here, on the bump PR, is the
    # safety net for `scripts/release.py prepare`'s own version-rewrite
    # steps: if one of those ever regresses, this fails loudly instead of
    # only surfacing as a `cargo publish`-time resolver error. Collected
    # into `dep_errors` rather than returned immediately, so every one is
    # reported alongside any `mismatches` below in one pass -- the same
    # "every mismatching binding at once" shape the loop above already
    # gives `mismatches` itself.
    dep_errors: list[str] = []
    for rel_path, path_fragment in PATH_DEPENDENCY_CHECKS:
        text = texts_by_path.get(rel_path)
        if text is None:
            continue  # already reported missing above
        dep_name = path_fragment.removeprefix("../")
        dep_version = path_dependency_version(text, path_fragment)
        if dep_version is None:
            dep_errors.append(
                f"{rel_path} has no "
                f'`{dep_name} = {{ path = "{path_fragment}", version = "..." }}` '
                "dependency line"
            )
        elif minor_version(dep_version) != crate_minor:
            dep_errors.append(
                f"{rel_path}'s `{dep_name}` path dependency declares version "
                f"requirement {dep_version!r} (minor "
                f"{minor_version(dep_version)}), which disagrees with "
                f"quadraui/Cargo.toml's version {crate_version} (minor "
                f"{crate_minor}). `scripts/release.py prepare` bumps this "
                f"requirement alongside {rel_path}'s own package version for "
                f"the manifests it already knows about (see that script's "
                f'own `BINDING_MANIFESTS`-shaped tables) -- bump it by hand '
                f'to `"{crate_minor}"` if it drifted some other way, or if '
                "this manifest isn't one of those yet."
            )

    if mismatches or dep_errors:
        for rel_path, version in mismatches:
            print(
                f"::error::{rel_path} declares version {version} (minor "
                f"{minor_version(version)}), which disagrees with "
                f"quadraui/Cargo.toml's version {crate_version} (minor "
                f"{crate_minor}). Per "
                "quadraui/docs/decisions/BINDING_VERSION_POLICY.md, a binding's "
                "minor version must track the crate's; bump this file's "
                f"version to {crate_minor}.0 or higher — its patch number "
                "may move independently of the crate's.",
                file=sys.stderr,
            )
        for dep_error in dep_errors:
            print(f"::error::{dep_error}", file=sys.stderr)
        return 1

    print(f"Binding versions agree with quadraui's minor version ({crate_minor}).")
    return 0


# GitHub rejects a release body longer than 125,000 characters, and
# `release.yml` creates the GitHub Release only after `cargo publish` and
# the tag push have already happened. This cap leaves margin under that
# limit for the truncation marker and any whitespace GitHub adds.
RELEASE_NOTES_MAX_LEN = 120_000

RELEASE_NOTES_TRUNCATION_MARKER = (
    "\n\n…(truncated — see CHANGELOG.md's full `## [{version}]` section for "
    "the rest)\n"
)


def release_notes(section: str, version: str, *, max_len: int = RELEASE_NOTES_MAX_LEN) -> str:
    """`section` as GitHub Release notes: unchanged when it fits in
    `max_len` characters, otherwise cut at the last line break that keeps
    the result (marker included) within `max_len`, followed by a marker
    pointing at CHANGELOG.md's full `## [version]` section."""
    if len(section) <= max_len:
        return section
    marker = RELEASE_NOTES_TRUNCATION_MARKER.format(version=version)
    budget = max_len - len(marker)
    if budget <= 0:
        raise ValueError(
            f"max_len={max_len} leaves no room for the {len(marker)}-char "
            "truncation marker"
        )
    head = section[:budget]
    cut = head.rfind("\n")
    if cut > 0:
        head = head[:cut]
    return head.rstrip() + marker


def cmd_notes(args: argparse.Namespace) -> int:
    changelog_path = Path(args.changelog)
    text = changelog_path.read_text(encoding="utf-8")
    section = changelog_section(text, args.version)
    if not section.strip():
        print(
            f"::error::{changelog_path} has no non-empty '## [{args.version}]' section",
            file=sys.stderr,
        )
        return 1
    Path(args.out).write_text(release_notes(section, args.version), encoding="utf-8")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    decide = sub.add_parser("decide", help="tag-exists-on-remote check")
    decide.add_argument("--version", required=True)
    decide.add_argument("--remote", default="origin")
    decide.add_argument("--repo-dir", default=".")
    decide.set_defaults(func=cmd_decide)

    notes = sub.add_parser("notes", help="extract CHANGELOG.md release notes")
    notes.add_argument("--changelog", required=True)
    notes.add_argument("--version", required=True)
    notes.add_argument("--out", required=True)
    notes.set_defaults(func=cmd_notes)

    check_lock = sub.add_parser(
        "check-lock", help="fail if Cargo.lock is stale relative to quadraui's version"
    )
    check_lock.add_argument("--repo-dir", default=".")
    check_lock.set_defaults(func=cmd_check_lock)

    version = sub.add_parser(
        "version", help="read quadraui/Cargo.toml's [package] version"
    )
    version.add_argument("--repo-dir", default=".")
    version.set_defaults(func=cmd_version)

    check_binding_versions = sub.add_parser(
        "check-binding-versions",
        help="fail if a binding's minor version disagrees with quadraui's",
    )
    check_binding_versions.add_argument("--repo-dir", default=".")
    check_binding_versions.set_defaults(func=cmd_check_binding_versions)

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
