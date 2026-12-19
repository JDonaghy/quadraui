#!/usr/bin/env python3
"""Test-name inventory, for proving that moving tests between binaries loses none.

`inventory` runs `cargo test <args> -- --list --format terse` (once plain, once
with `--ignored`) and prints one sorted line per test:

    <binary>::<test name>              plain test
    [ignored] <binary>::<test name>    #[ignore]d test

`<binary>` is the integration-test target name (`tests/foo.rs` -> `foo`,
`tests/foo/main.rs` -> `foo`), `unittests:<crate>` for a crate's own unit tests,
or `doctest:<crate>`.

`compare` checks that nothing disappeared when files were folded into merged
binaries. `tests/foo.rs` becomes `mod foo;` inside `tests/bar/main.rs`, so a test
that was `foo::t` is `bar::foo::t` afterwards. Name the merged binaries and their
prefix is dropped from the new inventory before the two are compared as
multisets. It exits 1 and prints every test that was lost or added.

    scripts/test_inventory.py inventory --features tui > before.txt
    # ... move tests ...
    scripts/test_inventory.py inventory --features tui > after.txt
    scripts/test_inventory.py compare before.txt after.txt --merged tui_widgets core

Run `inventory` once per feature set CI uses (a test behind a `cfg` that is off
in a given set is silently absent from that set's inventory, so a gate that
changed shows up as a diff only in the set that exercises it).
"""

import argparse
import collections
import re
import subprocess
import sys

RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S+)(?: \((\S+)\))?")
DOCTEST = re.compile(r"^\s*Doc-tests (\S+)")
TEST_LINE = re.compile(r"^(.*): test$")


def binary_name(src, exe):
    """Map cargo's `Running <src> (<exe>)` banner to a stable binary name."""
    src = src.replace("\\", "/")
    parts = src.split("/")
    if "tests" in parts:
        rest = parts[parts.index("tests") + 1 :]
        if len(rest) == 1:
            return re.sub(r"\.rs$", "", rest[0])
        return rest[0]  # tests/<dir>/main.rs
    crate = (exe or src).replace("\\", "/").rsplit("/", 1)[-1]
    crate = re.sub(r"-[0-9a-f]{16}(\.exe)?$", "", crate)
    return f"unittests:{crate}"


def list_tests(cargo_args, ignored):
    cmd = ["cargo", "test", *cargo_args, "--no-fail-fast", "--", "--list", "--format", "terse"]
    if ignored:
        cmd.append("--ignored")
    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if proc.returncode != 0:
        sys.stderr.write(proc.stdout)
        sys.exit(f"cargo exited {proc.returncode}: {' '.join(cmd)}")
    current = None
    out = []
    for line in proc.stdout.splitlines():
        m = DOCTEST.match(line)
        if m:
            current = f"doctest:{m.group(1)}"
            continue
        m = RUNNING.match(line)
        if m:
            current = binary_name(m.group(1), m.group(2))
            continue
        m = TEST_LINE.match(line)
        if m and current:
            out.append(f"{current}::{m.group(1)}")
    return out


def cmd_inventory(args):
    lines = list_tests(args.cargo_args, ignored=False)
    lines += ["[ignored] " + t for t in list_tests(args.cargo_args, ignored=True)]
    print("\n".join(sorted(lines)))


def normalize(lines, merged):
    out = collections.Counter()
    for line in lines:
        line = line.strip()
        if not line:
            continue
        prefix = ""
        if line.startswith("[ignored] "):
            prefix, line = "[ignored] ", line[len("[ignored] ") :]
        for binary in merged:
            if line.startswith(binary + "::"):
                line = line[len(binary) + 2 :]
                break
        out[prefix + line] += 1
    return out


def cmd_compare(args):
    before = normalize(open(args.before).read().splitlines(), [])
    after = normalize(open(args.after).read().splitlines(), args.merged)
    lost = before - after
    added = after - before
    print(f"before: {sum(before.values())} tests, after: {sum(after.values())} tests")
    for name in sorted(lost.elements()):
        print(f"LOST   {name}")
    for name in sorted(added.elements()):
        print(f"ADDED  {name}")
    sys.exit(1 if lost or added else 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    inv = sub.add_parser("inventory", help="print the sorted test inventory; every other argument goes to `cargo test`")
    inv.set_defaults(func=cmd_inventory)
    cmp_ = sub.add_parser("compare", help="diff two inventories, ignoring the merged binaries' prefix")
    cmp_.add_argument("before")
    cmp_.add_argument("after")
    cmp_.add_argument("--merged", nargs="*", default=[], help="names of binaries that absorbed other files")
    cmp_.set_defaults(func=cmd_compare)
    args, extra = parser.parse_known_args()
    if args.command == "inventory":
        args.cargo_args = extra
    elif extra:
        parser.error(f"unrecognized arguments: {' '.join(extra)}")
    args.func(args)


if __name__ == "__main__":
    main()
