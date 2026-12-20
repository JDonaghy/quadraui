# A vim grammar for a grid — design and implementation plan

> **DECISION: build it as a new, sibling engine in the consuming repo
> (quadracalc), patterned after `quadraui-vim` but sharing no code with it
> and requiring no change to `quadraui-vim`/`quadraui-text`.** Neither of
> the two candidates in issue #3576 as literally stated — generalize
> `quadraui-vim` over a `Domain` trait, or project a grid through
> `TextBuffer` — survives contact with what a real grid cell has to carry.
> See §4 for why, §5 for the shape that does work, and §7 for the
> follow-up issues (filed against quadracalc, not this repo).

**Date:** 2026-12-20. Issue: **#3576**. First consumer: quadracalc.

---

## 1. What exists today, measured

`quadraui-vim`'s grammar is not generic over a domain — it is ~19,000 lines
written directly against `quadraui_text`'s concrete text types:

- `Pos { line: usize, col: usize }`, `Range { start: Pos, end: Pos }`
  (`quadraui-text/src/pos.rs`) — a `char`-indexed column, always inside a
  line.
- `Edit::Insert { pos: Pos, text: String }` / `Edit::Delete { range: Range }`
  (`quadraui-text/src/edit.rs`) — a mutation is always "insert/remove a run
  of `char`s".
- `trait TextBuffer { fn line(&self, usize) -> Cow<str>; fn char_at(&self,
  Pos) -> Option<char>; fn apply(&mut self, Edit) -> Result<(), EditError>;
  }` (`quadraui-text/src/buffer.rs`) — every motion and operator reads a
  line as a string and a position as a `char` offset into it.
- `trait RegisterStore { fn get_register(&self, char) -> Option<(String,
  bool)>; fn set_register(&mut self, char, String, bool); }`
  (`quadraui-text/src/registers.rs`) — a register's payload is `(String,
  linewise: bool)`. There is no other payload shape anywhere in this seam.

What **is** already generic: the *storage*, not the *vocabulary*. Every
entry point (`operator::handle_operator_motion`, `visual::handle_visual_key`,
`macros::play`, …) takes `B: TextBuffer`/`R: RegisterStore` as a type
parameter, so a host can plug in its own buffer or register store — but
every signature still speaks `Pos`/`Range`/`Edit`/`(String, bool)`
concretely. A host whose "line" and "char" aren't text doesn't get a seam
here; it gets a buffer that *lies* about being text.

Three pieces of the grammar the issue names are, independently of all of
this, already domain-agnostic **by construction**, not by a trait:

- **Dot-repeat** (`repeat.rs`) replays the literal keystrokes between one
  neutral moment and the next back through `handle_key_mod_with_registers`
  — it re-derives whatever an operator's motion or a text object's range is
  *at replay time*, live. It never inspects a `Pos` or an `Edit`. Anything
  with a `handle_key`-shaped entry point and a `command_failed`-shaped
  abort flag gets dot-repeat for free, by writing the same ~30-line
  neutral/record/replay loop against its own engine, not by inheriting this
  one.
- **Macros** (`macros.rs`) record/play through `RegisterStore` alone,
  folding each keystroke into one `char` (`encode_key`/`decode`). The
  encoding only cares about `Key`/`Modifiers`, which are already
  domain-independent (`quadraui_text::{Key, Modifiers}`).
  `VimEngine::macro_depth`'s recursion cap is a plain integer.
- **Counts and register names** (`is_valid_name`, the `pending_count`/
  `pending_register` accumulation in `engine.rs`) parse digits and a `"x`
  prefix out of a keystream — no position or buffer content involved.

What is **not** domain-agnostic, and is the expensive part of either
candidate: `motion.rs` (1647 lines), `operator*.rs` (2823 lines combined),
`textobj.rs` (878 lines), `visual.rs` (1824 lines), and `marks.rs`'s
`ShiftPos`/`MarkTable` (795 lines) — every one of these computes a `Pos` or
shifts one by an `Edit`, char by char, line by line.

## 2. What a grid cell actually has to carry

quadracalc's grid holds, per cell: a displayed value, optionally a formula
that produced it, and (on paste into a new location) a relative-reference
adjustment rule for that formula — the same thing a real spreadsheet's
fill-handle or `Ctrl-C`/`Ctrl-V` does to `=A1+B2` when it lands three rows
down. None of that is a `String` of `char`s with word-class boundaries; a
formula's text *is* a string, but the engine operating on the grid needs to
reach past that string to the formula's parsed reference list to shift them,
which `quadraui_text::Edit`/`RegisterStore` have no hook for and were never
meant to.

`quadraui`'s own `CellGrid` primitive (`quadraui/src/primitives/cell_grid.rs`)
already states this boundary for the UI layer: *"Cell text arrives already
formatted from the app or the engine behind it… `CellGrid` never parses or
computes a value… formatting and computation stay the app's job."* The
modal engine sits on the same side of that line as the formatting/
computation the primitive explicitly refuses to own. `cell_grid_nav.rs`'s
pure `(row, col)` arithmetic for cursor/selection is the right shape to
match (`Pos`'s own two-`usize` shape is structurally identical, but its doc
comment ties it to `TextBuffer` specifically — reusing it for a cell
position would read as "a grid is a kind of text buffer", which is false
for the reasons below).

## 3. Why Option 2 (grid projected as a `TextBuffer`) doesn't survive contact

One char per cell, row = line, so the existing engine runs unchanged:

- **It works, free, for exactly the row axis and blockwise selection.**
  `dd`/`yy` are already linewise `Edit`s; a blank row mapping to a blank
  line gives `{`/`}` paragraph motion across data blocks *vertically* for
  free; `Ctrl-V` is already a blockwise register (`register::Shape::Block`,
  `visual.rs`'s `block_rows`). These three are real wins and nothing below
  takes them away — see §5.
- **It cannot carry a cell's payload.** `Edit::Insert.text` is a `String`;
  the only way to fit a formula like `=A1+B2` into "one `char` per cell" is
  to not fit it — you'd need a delimited encoding inside the char stream,
  which breaks the moment a formula contains a space or an operator
  character, both of which are exactly the characters word-motion
  (`w`/`b`/`e`) classifies on to do its job. The projection that makes
  `w`/`b` "jump to the next non-empty cell" for free (empty cell = a space
  char, filled cell = a word char) and the projection that would carry a
  formula's real text are the same char stream, and they want incompatible
  content.
- **`x` cannot mean "clear" without a second, compensating `Edit`.**
  `TextBuffer::apply(Edit::Delete)` removes a `char` and closes the gap —
  every later cell's column shifts left by one, same as deleting a letter
  mid-word. A grid's `x` must leave the cell empty *without* reindexing
  every cell to its right. A host could intercept the `Delete` `vim` emits
  for a bare `x` and translate it into "write the empty sentinel back at
  the same position" instead of applying it verbatim — but that requires
  the host to tell `x`'s `Edit::Delete{range: one char}` apart from `dd`'s
  `Edit::Delete{range: one line}` (legitimately a row removal with
  everything below shifting up) and from a yank (no `Edit` at all). That
  distinction is exactly the "operator → host verb" mapping the issue
  flags as open, and it has to be made *after* the engine has already
  thrown away which operator produced the `Edit` — `Edit` carries a
  position/range, never an operator tag.
- **`0`/`$` (first/last *used* column) aren't a text concept at all.** Vim's
  `0`/`$` mean "column 0" / "end of the char buffer", full stop; a grid's
  "first/last used column" is a property of which cells in the row are
  non-empty, which the projection would have to re-derive by re-scanning
  the char stream for non-space — rebuilding exactly the "which cells are
  filled" index the grid already has, through the wrong seam.

Each of these is fixable by having the host post-process every `Edit`
before and after it crosses `TextBuffer::apply`. At that point the "engine
runs unchanged" premise is gone: the host is reimplementing operator
semantics in its own translation layer, just with worse visibility into
*why* an `Edit` looks the way it does, since the operator that produced it
is no longer attached to it.

## 4. Why Option 1 as stated (generalize `quadraui-vim` over a `Domain`
   trait) is the wrong place to pay this cost

The retrofit is real — `Pos`/`Range`/`Edit`/`TextBuffer`/`RegisterStore`
are concrete types threaded through every signature in `motion.rs`,
`operator*.rs`, `textobj.rs`, `visual.rs` and `marks.rs` (§1), not a generic
parameter already waiting to be promoted — but the cost that actually kills
it is the published-crate one, not the line count:

- `quadraui-text` is `0.1.1`, independently versioned, and `Pos`/`Range`/
  `TextBuffer`/`Edit`/`RegisterStore` are its whole public surface
  (`quadraui-text/src/{pos,edit,buffer,registers}.rs`). Turning `Pos`'s
  `line`/`col` into an associated type, or `RegisterStore`'s payload into
  anything other than `(String, bool)`, is breaking for every one of those
  items, which `PRIMITIVE_RULES.md` rule 8's deprecate-first process (two
  PRs, a migration issue, a minor bump) exists to gate one item at a time
  — not five, in one PR, for a consumer this repo doesn't host.
- quadraui is explicitly **self-contained at design time**: *"no primitive
  encodes a consumer's domain model."* A spreadsheet cell, a formula, a
  relative reference are quadracalc's domain model. Generalizing
  `quadraui-vim`'s grammar to accommodate them — even behind a trait —
  means this repo's published engine now has a `Domain` seam shaped by
  what one external consumer needs, which is the thing that rule exists to
  prevent, the same way `CellGrid` already refuses to parse a formula.
- The payoff for taking that cost is small: §1 already showed that three of
  the six grammar pieces the issue names (dot-repeat, macros, counts/
  register-names) don't need the trait at all — they're reusable *as a
  pattern* with zero sharing required. The other three (motion, operator,
  marks) are exactly the ones whose actual logic (word-class scanning,
  char-range shifting) has no grid equivalent to share — a grid's "motion"
  walks a 2-D cell table, not a char stream, so there is close to nothing
  for a shared implementation to do once `Pos`/`Edit` stop being concrete.

## 5. What to build instead

**A new engine crate, owned and versioned by quadracalc, patterned after
`quadraui-vim` but copying none of its code and requiring no change to
`quadraui-vim` or `quadraui-text`.**

Concretely, for each piece of the grammar:

| Piece | Shared with `quadraui-vim`? | How |
|---|---|---|
| Key/count/register-name parsing | Pattern only | Same `pending_count`/`"x`-prefix shape, new code, ~100 lines |
| Dot-repeat | Pattern only | Same neutral/record/replay loop over the grid engine's own `handle_key`, ~30 lines |
| Macros | Pattern + types | Reuses `quadraui_text::{Key, Modifiers}` and the `encode_key`/`decode` *algorithm* (keystroke → one `char`), new register storage (see below) |
| Marks | Pattern only | A `(row, col)` mark table shifted by the grid's own edits, same shape as `ShiftPos` but over row/column insert-shift, not char-shift |
| Motions (`w`/`b`, `{`/`}`, block jumps) | Nothing | Native: "next/previous non-empty cell in the row", "next/previous row that is all-empty", "next data-boundary in either axis" — none of these have a `quadraui-vim` equivalent to share |
| Operators (`dd`/`yy`/`x`/`Ctrl-V`) | Nothing | Native, see the verb mapping below |
| Registers | Shape only | A grid-native register trait (cell/row/block payload, not `(String, bool)`) |

**Operator → host verb**, stated as the actual three verbs a host needs
(this is what Option 2 was missing a tag for, §3):

- **Clear** (`x`, `d` on a single-cell motion): cell's value/formula set to
  empty; row/column count unchanged. No shift.
- **Delete-with-shift** (`dd`/`dj` and similar row-wise deletes): removes
  whole row(s); every row below moves up. Mirrors `Edit::Delete` on a
  line range exactly — this is the one verb where the "row = line" framing
  from Option 2 keeps paying off even in the native design: a grid-native
  `GridEdit::DeleteRows(Range<usize>)` is structurally the same shift
  problem `marks.rs`'s `ShiftPos` already solved for lines, so that
  *algorithm* (not the trait) is worth porting as a pattern.
  `Ctrl-V`-delete removes a column range the same way, shifting columns.
- **Insert row/column** (`O`/`o` analogues, paste of a row/block register):
  inserts whole row(s)/column(s), shifting everything after. Same shift
  algorithm as above, opposite direction.

**Counts and registers carrying cell/row/block payloads.** The grid's
register trait holds one of three payload shapes (cell, row, block of
cells), each a `Vec` of the grid's own cell-value type, not `String` — this
is additive on the quadracalc side only; `quadraui_text::RegisterStore`
is untouched and the text engine keeps using it exactly as today. Formula
relative-reference adjustment is a function of `(source_pos, dest_pos,
payload)` called once at paste time, owned by quadracalc (it needs the
formula parser, which lives there) — the register trait's job is only to
carry the payload far enough for quadracalc's paste handler to call that
function; it does not itself understand formulas, matching `CellGrid`'s own
refusal to.

**The nvim conformance corpus stays exactly what it is today** (§1's point
that nothing here touches `quadraui-vim`): `tests/conformance.rs` and the
vendored `tests/corpus/*.toml` keep gating the *text* domain, unmodified,
because the text domain's code doesn't move. The grid domain has no nvim
equivalent (there is no "real Neovim" for a spreadsheet grid) — its own
acceptance bar is a from-scratch fixture corpus, hand-authored against the
behaviour quadracalc's own product spec defines, built in the first
implementation issue below and extended by every one after it, the same
role `tests/corpus/*.toml` plays for text but owned by quadracalc instead of
vendored.

## 6. What this means for quadracalc's existing grid issues

The grid normal/operator/visual issues that `#3576` says are waiting on
this are unblocked to proceed, scoped against §5's table rather than
against either original candidate: a grid normal-mode issue builds the
native motions, not a `Domain`-trait motion; a grid operator issue builds
the three verbs in §5, not a `TextBuffer`-translation layer; a grid visual
issue builds native cell/row/column/block selection, reusing `CellGrid`'s
own existing rectangular-selection model (`cell_grid_nav.rs`) as its anchor/
head shape instead of inventing a second one.

## 7. Follow-up issues

These implement the grid engine; they belong in **quadracalc**, not this
repo (no change to `quadraui-vim`/`quadraui-text` is in scope anywhere in
this plan). Stated here so the epic they extend has their shape on record;
the coordinator files them against quadracalc.

1. **Grid engine skeleton**: key dispatch, count/register-name parsing,
   `Mode` (Normal/Visual-cell/Visual-row/Visual-column/Visual-block),
   dot-repeat-by-replay, macro record/play — the "pattern-shared" column of
   §5's table, with a from-scratch fixture-test harness (quadracalc's own
   acceptance bar, §5) seeded with the cases this issue itself needs.
2. **Grid motions**: `w`/`b` (next/previous non-empty cell), `0`/`$`
   (first/last used column), `{`/`}` and block jumps (data-boundary jumps
   in either axis), `h`/`j`/`k`/`l`. After: 1.
3. **Grid operators**: `x`/clear, `dd`/`yy`/row delete-with-shift and
   insert, `Ctrl-V` block delete/yank/put, the register payload shapes
   (cell/row/block) and the paste-time relative-reference-adjustment hook
   (adjustment function itself can be a stub until quadracalc's formula
   parser is ready — the hook and payload shape are this issue's scope).
   After: 1, 2.
4. **Grid Visual mode**: cell/row/column/block selection built on
   `cell_grid_nav.rs`'s existing anchor/head arithmetic, operators applied
   to the selection instead of a motion (same relationship `visual.rs` has
   to `operator.rs` in `quadraui-vim`, new code). After: 1, 2, 3.
5. **Marks and `.`/macro conformance pass**: `m{char}`/`` ` ``/`'` at
   `(row, col)`, the row/column insert-shift algorithm ported as a pattern
   from `marks::ShiftPos` (§5), and a conformance pass confirming dot-repeat
   and macros from issue 1 replay correctly once real motions/operators
   exist to record. After: 1, 2, 3, 4.

Each of 2-5 extends the fixture corpus issue 1 starts; none of them touch
`quadraui`, `quadraui-vim` or `quadraui-text`.
