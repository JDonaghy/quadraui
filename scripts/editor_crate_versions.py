#!/usr/bin/env python3
"""Fail when an editor-layer crate changes without a version bump.

The editor-layer crates (`quadraui-text`, `quadraui-syntax`,
`quadraui-edit`, `quadraui-vim`, `quadraui-editor`) publish to crates.io
alongside `quadraui`. The release publish step skips a crate whose version
already exists on crates.io, so a crate that changed on `develop` while
keeping its published version number never reaches crates.io, and every
crate built against it from the registry gets the old code instead.
`cargo publish --dry-run` does not catch this: it tolerates unpublished
sibling versions.

For each of those crates this script compares the tree against crates.io:

* the tree's version is already published and the tree's `src/` or its
  dependency requirements differ from that published package -> fail,
  naming the crate and the next free version;
* the tree's version is not on crates.io (ahead of it) -> pass, so only
  the first change after a release needs a bump. Every in-repo crate that
  depends on it must then require at least that version: a requirement
  that still admits an older published version fails, because building
  from the registry could pick that version without the new API;
* the crate is not on crates.io at all -> pass.

Being unable to reach crates.io is reported as that (exit status 2), never
as a version clash (exit status 1).

Usage: python3 scripts/editor_crate_versions.py [--root DIR]
"""

from __future__ import annotations

import argparse
import io
import json
import re
import sys
import tarfile
import tomllib
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

EDITOR_CRATES = (
    "quadraui-text",
    "quadraui-syntax",
    "quadraui-edit",
    "quadraui-vim",
    "quadraui-editor",
)

# Manifest tables whose entries a registry consumer resolves. Dev
# dependencies are not part of what a published package depends on.
DEP_TABLES = ("dependencies", "build-dependencies")

USER_AGENT = "quadraui-editor-crate-versions/1.0 (github.com/JDonaghy/quadraui)"


class RegistryUnreachable(Exception):
    """crates.io could not be queried; says nothing about versions."""


# ---------------------------------------------------------------- versions


def parse_version(text: str) -> tuple[int, int, int]:
    core = text.strip().split("+", 1)[0].split("-", 1)[0]
    parts = core.split(".")
    nums = [int(p) for p in parts if p != ""]
    while len(nums) < 3:
        nums.append(0)
    return (nums[0], nums[1], nums[2])


def next_patch(versions: list[str]) -> str:
    major, minor, patch = max(parse_version(v) for v in versions)
    return f"{major}.{minor}.{patch + 1}"


def _caret_upper(parts: list[int], given: int) -> tuple[int, int, int]:
    major, minor, patch = parts
    if major > 0 or given == 1:
        return (major + 1, 0, 0)
    if minor > 0 or given == 2:
        return (0, minor + 1, 0)
    return (0, 0, patch + 1)


def _comparator_allows(comp: str, version: tuple[int, int, int]) -> bool:
    m = re.fullmatch(r"\s*(\^|~|=|>=|<=|>|<)?\s*([0-9][0-9A-Za-z.*+-]*)\s*", comp)
    if not m:
        raise ValueError(f"unsupported version requirement: {comp!r}")
    op = m.group(1) or "^"
    raw = [p for p in m.group(2).split("+", 1)[0].split("-", 1)[0].split(".")]
    if "*" in raw:
        raw = raw[: raw.index("*")]
        op = "=" if op == "^" else op
    given = len(raw)
    nums = [int(p) for p in raw] + [0] * (3 - given)
    low = (nums[0], nums[1], nums[2])
    if op == "^":
        return low <= version < _caret_upper(nums, given)
    if op == "~":
        upper = (nums[0] + 1, 0, 0) if given == 1 else (nums[0], nums[1] + 1, 0)
        return low <= version < upper
    if op == "=":
        if given == 0:
            return True
        if given == 3:
            return version == low
        upper = (nums[0] + 1, 0, 0) if given == 1 else (nums[0], nums[1] + 1, 0)
        return low <= version < upper
    if op == ">=":
        return version >= low
    if op == ">":
        return version > low
    if op == "<=":
        return version <= low
    return version < low


def req_allows(req: str, version: str) -> bool:
    """True when the Cargo requirement `req` admits `version`."""
    v = parse_version(version)
    return all(_comparator_allows(c, v) for c in req.split(",") if c.strip())


# ---------------------------------------------------------------- manifests


def _dep_entry(entry) -> dict:
    if isinstance(entry, str):
        entry = {"version": entry}
    return {k: v for k, v in entry.items() if k != "path"}


def manifest_deps(manifest: dict) -> dict:
    """The registry-relevant dependency requirements of a parsed manifest,
    keyed `(table, name)` with `path` dropped (a published manifest has
    none)."""
    out: dict = {}
    scopes = [("", manifest)]
    for target, body in manifest.get("target", {}).items():
        scopes.append((f"target.{target}.", body))
    for prefix, body in scopes:
        for table in DEP_TABLES:
            for name, entry in body.get(table, {}).items():
                out[f"{prefix}{table}.{name}"] = _dep_entry(entry)
    return out


@dataclass
class PackageSnapshot:
    """What decides whether two copies of a crate are the same release."""

    src: dict[str, bytes]
    deps: dict


@dataclass
class LocalCrate:
    name: str
    version: str
    snapshot: PackageSnapshot


@dataclass
class Requirement:
    """In-repo crate `dependent` requires `crate` at `req`."""

    dependent: str
    crate: str
    req: str


@dataclass
class Report:
    failures: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)


class Registry:
    """crates.io access the check needs; tests substitute a fixture."""

    def versions(self, name: str) -> list[str]:
        raise NotImplementedError

    def package(self, name: str, version: str) -> PackageSnapshot:
        raise NotImplementedError


def _diff_names(local: dict, published: dict) -> list[str]:
    return sorted(k for k in set(local) | set(published) if local.get(k) != published.get(k))


def check(crates: list[LocalCrate], requirements: list[Requirement], registry: Registry) -> Report:
    report = Report()
    by_name = {c.name: c for c in crates}
    published_versions: dict[str, list[str]] = {}
    for crate in crates:
        versions = registry.versions(crate.name)
        published_versions[crate.name] = versions
        if not versions:
            report.notes.append(f"{crate.name} {crate.version}: not on crates.io yet, ok")
            continue
        if crate.version not in versions:
            newest = max(versions, key=parse_version)
            if parse_version(crate.version) < parse_version(newest):
                report.failures.append(
                    f"{crate.name} {crate.version} is older than {newest}, the newest "
                    f"version on crates.io; use {next_patch(versions)}"
                )
            else:
                report.notes.append(
                    f"{crate.name} {crate.version}: ahead of crates.io ({newest}), ok"
                )
            continue
        published = registry.package(crate.name, crate.version)
        changed_src = _diff_names(crate.snapshot.src, published.src)
        changed_deps = _diff_names(crate.snapshot.deps, published.deps)
        if not changed_src and not changed_deps:
            report.notes.append(f"{crate.name} {crate.version}: matches crates.io, ok")
            continue
        what = []
        if changed_src:
            shown = ", ".join(changed_src[:5]) + (" ..." if len(changed_src) > 5 else "")
            what.append(f"src/ differs ({shown})")
        if changed_deps:
            what.append(f"dependency requirements differ ({', '.join(changed_deps)})")
        report.failures.append(
            f"{crate.name} {crate.version} is already on crates.io but the tree's "
            f"{' and '.join(what)}; bump {crate.name} to {next_patch(versions)} "
            f"and raise every in-repo requirement on it that needs the change"
        )

    for r in requirements:
        crate = by_name.get(r.crate)
        if crate is None:
            continue
        versions = published_versions.get(r.crate, [])
        if crate.version in versions:
            continue
        older = sorted(
            (v for v in versions
             if parse_version(v) < parse_version(crate.version) and req_allows(r.req, v)),
            key=parse_version,
        )
        if older:
            report.failures.append(
                f"{r.dependent} requires {r.crate} \"{r.req}\", which admits published "
                f"{older[-1]}, but the tree's {r.crate} is {crate.version} (not yet on "
                f"crates.io); raise the requirement to \"{crate.version}\""
            )
    return report


# ---------------------------------------------------------------- tree


def src_files(root: Path) -> dict[str, bytes]:
    src = root / "src"
    return {
        p.relative_to(root).as_posix(): p.read_bytes()
        for p in sorted(src.rglob("*"))
        if p.is_file()
    }


def load_tree(root: Path) -> tuple[list[LocalCrate], list[Requirement]]:
    workspace = tomllib.loads((root / "Cargo.toml").read_text())
    members = workspace["workspace"]["members"]
    crates: list[LocalCrate] = []
    requirements: list[Requirement] = []
    for member in members:
        manifest_path = root / member / "Cargo.toml"
        if not manifest_path.is_file():
            continue
        manifest = tomllib.loads(manifest_path.read_text())
        name = manifest["package"]["name"]
        if name in EDITOR_CRATES:
            crates.append(
                LocalCrate(
                    name=name,
                    version=manifest["package"]["version"],
                    snapshot=PackageSnapshot(src_files(root / member), manifest_deps(manifest)),
                )
            )
        for key, entry in manifest_deps(manifest).items():
            dep = entry.get("package", key.rsplit(".", 1)[-1])
            if dep in EDITOR_CRATES and "version" in entry:
                requirements.append(Requirement(name, dep, entry["version"]))
    missing = set(EDITOR_CRATES) - {c.name for c in crates}
    if missing:
        raise SystemExit(f"editor crates not found in the workspace: {', '.join(sorted(missing))}")
    return crates, requirements


# ---------------------------------------------------------------- crates.io


def _index_path(name: str) -> str:
    n = name.lower()
    if len(n) <= 2:
        return f"{len(n)}/{n}"
    if len(n) == 3:
        return f"3/{n[0]}/{n}"
    return f"{n[:2]}/{n[2:4]}/{n}"


def _fetch(url: str) -> bytes | None:
    """The body at `url`, None on 404; RegistryUnreachable otherwise."""
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            return resp.read()
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise RegistryUnreachable(f"{url}: HTTP {e.code}") from e
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        raise RegistryUnreachable(f"{url}: {e}") from e


class CratesIo(Registry):
    def versions(self, name: str) -> list[str]:
        body = _fetch(f"https://index.crates.io/{_index_path(name)}")
        if body is None:
            return []
        return [
            json.loads(line)["vers"]
            for line in body.decode().splitlines()
            if line.strip() and not json.loads(line).get("yanked", False)
        ]

    def package(self, name: str, version: str) -> PackageSnapshot:
        body = _fetch(f"https://static.crates.io/crates/{name}/{name}-{version}.crate")
        if body is None:
            raise RegistryUnreachable(f"{name} {version} is in the index but its .crate is missing")
        return snapshot_from_crate(body, f"{name}-{version}")


def snapshot_from_crate(data: bytes, prefix: str) -> PackageSnapshot:
    """`src/` and the original manifest's dependencies of a `.crate`."""
    src: dict[str, bytes] = {}
    orig = None
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar.getmembers():
            if not member.isfile():
                continue
            rel = member.name.removeprefix(prefix + "/")
            f = tar.extractfile(member)
            if f is None:
                continue
            if rel.startswith("src/"):
                src[rel] = f.read()
            elif rel == "Cargo.toml.orig":
                orig = tomllib.loads(f.read().decode())
    if orig is None:
        raise RegistryUnreachable(f"{prefix}.crate has no Cargo.toml.orig")
    return PackageSnapshot(src, manifest_deps(orig))


# ---------------------------------------------------------------- main


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args(argv)
    crates, requirements = load_tree(args.root)
    try:
        report = check(crates, requirements, CratesIo())
    except RegistryUnreachable as e:
        print(f"error: could not reach crates.io, so no version check ran: {e}", file=sys.stderr)
        return 2
    for note in report.notes:
        print(note)
    for failure in report.failures:
        print(f"error: {failure}", file=sys.stderr)
    return 1 if report.failures else 0


if __name__ == "__main__":
    sys.exit(main())
