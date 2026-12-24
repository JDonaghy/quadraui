#!/usr/bin/env python3
"""Tests for `tools/vimfuzz/nvim_compare.py`'s mismatch fixture printer.

Stdlib-only (`unittest` + `tomllib`), and needs neither `pynvim` nor
`nvim`: it checks that `toml_fixture` turns a case plus a Neovim result
into a `[[case]]` table that parses as TOML in the vendored corpus's
shape (`quadraui-vim/tests/corpus/README.md`).

Run with:

    python3 tools/vimfuzz/test_nvim_compare.py
"""
from __future__ import annotations

import sys
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import nvim_compare  # noqa: E402


CASE = {
    "label": "seed1:13",
    "lines": ["say \"hi\"\\", "\tnext"],
    "line": 0,
    "col": 4,
    "keys": "dw<Esc>",
}


def nvim_result(**overrides):
    result = {
        "label": CASE["label"],
        "lines": ["\"hi\"\\", "\tnext"],
        "line": 0,
        "col": 0,
        "mode": "Normal",
        "unnamed": None,
        "error": None,
    }
    result.update(overrides)
    return result


class TomlFixtureTests(unittest.TestCase):
    def parse(self, theirs):
        doc = tomllib.loads(nvim_compare.toml_fixture(CASE, theirs))
        self.assertEqual(len(doc["case"]), 1)
        return doc["case"][0]

    def test_starting_state_round_trips(self):
        case = self.parse(nvim_result())
        self.assertEqual(case["lines"], CASE["lines"])
        self.assertEqual(case["keys"], CASE["keys"])
        self.assertEqual(
            case["selections"],
            [{"anchor": {"line": 0, "col": 4}, "head": {"line": 0, "col": 4}}],
        )
        self.assertIn("seed1:13", case["label"])

    def test_expect_is_nvims_result(self):
        case = self.parse(nvim_result(line=1, col=2, mode="VisualLine"))
        expect = case["expect"]
        self.assertEqual(expect["lines"], ["\"hi\"\\", "\tnext"])
        self.assertEqual(expect["mode"], "visual_line")
        self.assertEqual(
            expect["selections"],
            [{"anchor": {"line": 1, "col": 2}, "head": {"line": 1, "col": 2}}],
        )
        self.assertNotIn("regs", expect)

    def test_unnamed_register_becomes_regs(self):
        case = self.parse(nvim_result(unnamed={"text": "say \n", "linewise": True}))
        self.assertEqual(
            case["expect"]["regs"],
            {'"': {"text": "say \n", "type": "linewise"}},
        )
        case = self.parse(nvim_result(unnamed={"text": "x\x16", "linewise": False}))
        self.assertEqual(
            case["expect"]["regs"],
            {'"': {"text": "x\x16", "type": "charwise"}},
        )


if __name__ == "__main__":
    unittest.main()
