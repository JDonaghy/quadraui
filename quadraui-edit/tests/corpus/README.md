# VS Code-behaviour corpus

The `*.toml` files in this directory are a hand-written fixture corpus for
`EditEngine`, one conformance area per file (`motion.toml`, `clipboard.toml`,
`lines.toml`, `comment.toml`). Each holds a list of `[[case]]` fixtures:

```toml
[[case]]
label = "motion:ctrl+right from mid-word lands on the next word's start"
lines = ["foo.bar baz"]
keys = "<C-Right>"
selections = [{ anchor = { line = 0, col = 1 }, head = { line = 0, col = 1 } }]

[case.expect]
lines = ["foo.bar baz"]
mode = "insert"
selections = [{ anchor = { line = 0, col = 3 }, head = { line = 0, col = 3 } }]
```

Positions are 0-based and `col` is counted in `char`s, same convention as
`quadraui-vim`'s vendored corpus (`quadraui-vim/tests/corpus/README.md`) and
the shared fixture shape it, and this crate's own corpus, both draw from
(`{anchor, head}` selection lists, `expect{lines, selections, mode, regs?,
effects?}`).

Each field:

- `label` — unique within its area; prefixed `area:` by convention.
- `lines` — the buffer's initial content, one string per line.
- `selections` — the buffer's initial `Selections`; first entry becomes the
  primary. Defaults to a single cursor at `(0, 0)` when omitted.
- `keys` — see "Key notation" below.
- `setup` (optional) — `editor.<name>=<value>` lines, one per
  `HostContext` field read by this corpus (see "Host options" below);
  defaults to `HostContext::default()` when omitted.
- `paste` (optional) — `{ text, linewise }`. When present, simulates the
  host delivering clipboard contents back to `EditEngine::paste` *after*
  every key in `keys` has run — this crate's `Ctrl+V` only returns
  `Effect::ClipboardGet` (see `EditEngine::handle_key`'s doc); the actual
  buffer mutation is the host's own out-of-band call this field drives.
- `expect.lines` / `expect.selections` — the buffer and selections after
  every key (and `paste`, if present) has run.
- `expect.mode` — `"select"` if the resulting primary selection is
  non-empty, `"insert"` otherwise. `EditEngine` has no modal state of its
  own (unlike `quadraui-vim`'s `VimEngine`); this field exists for shape
  parity with that crate's corpus, not because this crate's engine reports
  a mode — `tests/vscode_corpus.rs` derives it from the primary selection's
  shape rather than reading it off the engine.
- `expect.regs` (optional) — reserved for shape parity with the vim
  corpus; this engine has no registers, so a fixture that sets this field
  can never run (`tests/vscode_corpus.rs` rejects it outright).
- `expect.effects` (optional) — the `Effect`s `handle_key`/`paste` must
  return, in order, as `{ kind = "clipboard_get" }`,
  `{ kind = "clipboard_set", text = "...", linewise = true }`, or
  `{ kind = "host_command", name = "...", args = [...] }`. Omitted means
  "don't care" — most motion/selection fixtures return no effects at all,
  so this is only present on the clipboard and go-to-line fixtures that do.

## Key notation

`keys` is a sequence of `<...>` tokens (see `tests/vscode_corpus.rs`'s
`parse_keys` doc for the exact grammar): a named key (`<Right>`, `<Home>`,
`<Enter>`, `<Backspace>`, `<Delete>`, ...) or a single character, optionally
prefixed `<M-...>` where `M` is any combination of `C` (Ctrl), `S` (Shift)
and `A` (Alt) — e.g. `<C-Right>` (Ctrl+Right), `<CS-Right>`
(Ctrl+Shift+Right), `<A-Up>` (Alt+Up), `<C-k>` (the `Ctrl+K` chord's first
key; a second `<...>` token completes it, e.g. `<C-k><C-c>`).

## Host options

`setup`'s `editor.<name>=<value>` lines map to `HostContext` fields read by
this corpus: `editor.wordSeparators`, `editor.viewportRows`,
`editor.indentSize`, `editor.insertSpaces`, `editor.languageId`, and
`editor.commentOverrides.<lang>.<field>=<value>` (`field` one of
`line`/`blockOpen`/`blockClose`) for a `HostContext::comment_overrides`
entry. A line naming anything else is ignored rather than rejected, so a
future corpus addition can use a new one without this crate's parser
rejecting the whole fixture file on sight.

## Provenance and the `KNOWN_DEVIATIONS` gate

Unlike `quadraui-vim`'s corpus (vendored byte-for-byte from `JDonaghy/vimcode`'s
own exporter, run against a real Neovim), this one is hand-written directly
against VS Code's own documented default keybindings and editor behaviour —
the "VS Code defaults as oracle" `EditEngine`'s own module doc already names
as the convention it mirrors — cross-checked against `EditEngine`'s doc
comments and its own `#[cfg(test)]` suite in `quadraui-edit/src/engine.rs`.
Every case here is expected to pass against the current `EditEngine`;
`tests/vscode_corpus.rs`'s `KNOWN_DEVIATIONS` constant is the gate for a
future case that's added *because* it's known-divergent (recording a real
mismatch rather than silently skipping it) — empty today, exercised by that
file's own `gate_tests` module against synthetic fixtures rather than a
real corpus entry.

## Adding a case

1. Add a `[[case]]` to the area file it belongs to (or a new file, listed
   in `tests/vscode_corpus.rs`'s `AREAS` constant).
2. Run `cargo test -p quadraui-edit --test vscode_corpus`. A case that fails
   and is a genuine `EditEngine` bug belongs in that crate's own issue
   tracker, not this corpus; a case that fails because `EditEngine` and VS
   Code genuinely disagree gets added to `KNOWN_DEVIATIONS` alongside it,
   with a comment saying why.
