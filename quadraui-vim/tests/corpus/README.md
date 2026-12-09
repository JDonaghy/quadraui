# Vim-behaviour corpus (vendored)

The `*.toml` files in this directory are **vendored verbatim from
[`JDonaghy/vimcode`](https://github.com/JDonaghy/vimcode)'s own
`tests/corpus/`** — do not hand-edit them, and do not hand-write new ones.

Each file is one conformance area (`op.toml`, `vis.toml`, `word.toml`, …)
holding a list of `[[case]]` fixtures: `{label, lines, keys, setup,
selections, expect{lines, selections, mode, regs?, effects?}}`, positions
0-based and `col` counted in `char`s. The format and every field's meaning
are documented in full at vimcode's `tests/corpus/README.md`; this crate
reads it as-is through `tests/conformance.rs`'s `Fixture`/`Expect` structs,
which mirror that shape, not a quadraui-vim-specific one.

The expectations in `expect` were produced by running each case through a
real Neovim (`nvim --embed`), recorded once at export time — see vimcode's
own corpus README for the exporter invocation
(`VIM_CORPUS_EXPORT=1 cargo test ... export_vim_corpus`). That means this
crate's CI never needs `nvim`, or even vimcode checked out, to run the
conformance suite: `tests/conformance.rs` only reads these files and drives
this crate's own `VimEngine`.

## Regenerating

1. In a vimcode checkout, update or add cases in `tests/nvim_conformance.rs`
   and regenerate with the command in vimcode's `tests/corpus/README.md`.
2. Copy the regenerated `tests/corpus/*.toml` files here, overwriting the
   existing ones byte-for-byte (`known_deviations/` is vimcode's own
   Builtin-driver gate and is not vendored here — this crate keeps its own
   gate in `tests/conformance.rs`).
3. Re-run `cargo test -p quadraui-vim --test conformance` and update this
   crate's `EXPECTED_UNSUPPORTED_AREAS`/`SMOKE_SUBSET`/`KNOWN_DEVIATIONS`
   constants in `tests/conformance.rs` as needed — a case moving areas or
   changing its expected result there is this crate's own problem to fix,
   never a reason to edit a vendored fixture.

Vendored from vimcode commit `a433337d0daa644460716cf729ec51de310172c4`.
