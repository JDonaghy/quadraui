# VS Code-behaviour corpus

The `*.toml` files in this directory are a hand-written fixture corpus for
`EditEngine`, one conformance area per file (`motion.toml`, `clipboard.toml`,
`lines.toml`, `comment.toml`, `multicursor.toml`, `indent.toml`). Each
holds a list of `[[case]]` fixtures:

```toml
[[case]]
label = "motion:ctrl+left twice from the end lands two words back"
# source: vimcode tests/smoke-spec/catalogue.yaml#vscode-ctrl-left-word-jump
lines = ["foo bar baz"]
keys = "<C-Left><C-Left>"
selections = [{ anchor = { line = 0, col = 11 }, head = { line = 0, col = 11 } }]

[case.expect]
lines = ["foo bar baz"]
mode = "insert"
selections = [{ anchor = { line = 0, col = 4 }, head = { line = 0, col = 4 } }]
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
`editor.indentSize`, `editor.tabSize`, `editor.insertSpaces`,
`editor.languageId`, and `editor.commentOverrides.<lang>.<field>=<value>` (`field` one of
`line`/`blockOpen`/`blockClose`) for a `HostContext::comment_overrides`
entry. A line naming anything else is ignored rather than rejected, so a
future corpus addition can use a new one without this crate's parser
rejecting the whole fixture file on sight.

## Provenance and the `KNOWN_DEVIATIONS` gate

Every fixture's `expect` is recorded from a real `monaco-editor` (the same
editor core VS Code itself ships) by `tools/vscode-recorder/`, run on demand
and on a schedule rather than every PR — see that tool's own README for the
invocation, and `tests/corpus/VSCODE_RECORDER.toml` for the `monaco-editor`
version and date its `expect` fields were last recorded against. A fixture's
`label`/`lines`/`keys`/`setup` — which command and situation it probes — is
still written by hand, drawn from four sources, listed in the order they're
consulted:

1. **`~/src/vimcode`'s `tests/smoke-spec/catalogue.yaml`** (vimcode#1729),
   whose `area: vscode-mode` journeys describe concrete VS Code journeys
   (`steps`/`expected`) checked against real VS Code during that project's
   own cross-platform bug-bash. A fixture lifted from one of these carries a
   `# source: vimcode tests/smoke-spec/catalogue.yaml#<id>` comment above it.
2. **`~/src/vimcode`'s `tests/vscode_mode.rs`**, whose assertions pin exact
   buffer/cursor outcomes for the same VS Code-mode commands, and
   **`~/src/vimcode`'s own `src/core/engine/vscode.rs`** (its hand-written VS
   Code-emulation implementation, e.g. `vscode_delete_word_forward`), used to
   resolve a boundary case the catalogue's prose doesn't pin precisely enough
   (word-delete's run-only stop, the indent/outdent `ShiftCommand`
   anchor-preservation rule). A fixture resolved this way carries a
   `# source: vimcode <path>::<item>` comment.
3. **VS Code's own source** (`microsoft/vscode`,
   `src/vs/editor/contrib/wordOperations/browser/wordOperations.ts` for
   which command and `WordNavigationType` a default key binds to, and
   `src/vs/editor/common/cursor/cursorWordOperations.ts`'s
   `WordOperations.moveWordRight`/`moveWordLeft` for what that command
   does). Word motion is the one area where vimcode's material doesn't
   settle VS Code's behaviour: the catalogue's
   `vscode-ctrl-right-word-jump` prose expects "start of the next word"
   (column 8 after two presses on `foo bar baz`), contradicting the
   `cursorWordRight`/`WordEnd` command its own `reference_detail` names
   (column 7), and vimcode's `Ctrl+Right` reuses Vim's `w` motion. Where
   the two disagree, VS Code's source wins: `motion.toml`'s `Ctrl+Right` /
   `Ctrl+Left` cases (including the lone-`.` separator and blank-line
   cases) are worked through that source and carry a
   `# source: microsoft/vscode cursorWordOperations.ts#<function>`
   comment; `motion.toml`'s word-motion header spells out the rules.
4. This crate's own module docs and `#[cfg(test)]` suite in
   `quadraui-edit/src/engine.rs`, for the handful of commands none of the
   above covers (e.g. `Ctrl+L`'s expand-line-selection repeat count, the
   `Ctrl+K` chord's second-key dispatch) — these fixtures carry no `# source:`
   comment.

A fixture's `expect` always records what VS Code itself does — what the
recorder measured — **not** what `EditEngine` currently does. Most fixtures
happen to match the engine (that's the point: a passing suite is a real
conformance check), but where they don't, the case stays in the corpus with
VS Code's real behaviour as `expect` and its label is added to
`tests/vscode_corpus.rs`'s `KNOWN_DEVIATIONS` constant, with a comment there
explaining the divergence — e.g. VS Code coalesces two cursors into one the
moment an edit lands them on the same position (`CursorsController`'s own
normalisation step), where `EditEngine` keeps every cursor it started with.
`KNOWN_DEVIATIONS` is bidirectional with the suite (see
`tests/vscode_corpus.rs`'s module doc): a listed label that starts passing,
or one that's never run at all, fails the suite too, so the list can only
shrink honestly as `EditEngine` bugs get fixed elsewhere.

## Adding a case

1. Find the journey in `~/src/vimcode`'s `tests/smoke-spec/catalogue.yaml`
   (`area: vscode-mode`) or `tests/vscode_mode.rs`, for which command and
   situation to probe and which key binds to it.
2. Add a `[[case]]` to the area file it belongs to (or a new file, listed
   in `tests/vscode_corpus.rs`'s `AREAS` constant), with `label`/`lines`/
   `keys`/`setup`/`paste` filled in, a `# source:` comment if it came from
   vimcode, and `expect` set to a provisional best guess — the recorder
   below overwrites it.
3. Run `cd tools/vscode-recorder && npm run write -- --label '<your label
   text>'` to record `expect` from a real `monaco-editor`
   (`tools/vscode-recorder/README.md` has the full invocation), then
   `cargo test -p quadraui-edit --test vscode_corpus`. A case that fails
   and is a genuine `EditEngine` bug belongs in that crate's own issue
   tracker, not this corpus — but `expect` still records VS Code's real
   behaviour, and the label gets added to `KNOWN_DEVIATIONS` alongside it,
   with a comment saying why.
