# Editor crates audit, 2026-12-23

Covers `quadraui-text`, `quadraui-vim`, `quadraui-edit`, `quadraui-editor`, `quadraui-syntax`, the `EditorWidget` built on them, the Python/Node `CodeEditor`, and how vimcode, quadpad and quadracalc use or could use them. Audited at `f608fd1b`; the editor code is identical to the published 0.24.1 release.

## Summary

- **Progress:** far along. There are five crates, about 40,000 lines, all on crates.io. The vim engine has most of the grammar. The VS Code engine is a smaller subset.
- **Architecture:** good. The layers are right and worth keeping. The problems are in behaviour, in how layers are wired together, and in speed on large files. None needs a redesign.
- **Production grade:** not yet. Some ordinary keys destroy text, and one ordinary ex command can leave the editor ignoring input. 28 issues in four quadraui epics cover the gap.
- **vimcode:** test-only and shadow use of the vim engine can start now. An opt-in experimental setting should wait for seven quadraui issues and a release. Nothing in the dependency graph blocks it.
- **Other apps:** embedding works and is short for a `View` app. Fix the text-loss, clipboard and line-ending bugs before promoting it.

**Fix first:** [#3768](https://github.com/JDonaghy/quadraui/issues/3768) (keys that destroy text), [#3769](https://github.com/JDonaghy/quadraui/issues/3769) (`2dG` can delete the whole file) and [#3778](https://github.com/JDonaghy/quadraui/issues/3778) (dead editor after `:d`). These affect quadpad today.

## How far along each crate is

| Crate | Role | Lines | State |
|---|---|---|---|
| `quadraui-text` 0.1.1 | Shared buffer, edit, selection, key and effect types | 1,000 | Solid |
| `quadraui-vim` 0.1.2 | Vim engine | 21,000 | Broad; unsafe at the edges |
| `quadraui-edit` 0.1.0 | VS Code keymap | 5,100 | Subset; missing basics |
| `quadraui-editor` 0.1.2 | Documents, views, undo, ex, folds, decorations | 10,300 | Good model; parts not wired up |
| `quadraui-syntax` 0.1.0 | Tree-sitter highlighting, 20 grammars | 3,300 | Works; slow on large files |

Line counts include tests. On top sit `EditorWidget` in `quadraui`, and `CodeEditor` in the Python and Node bindings.

The issue tracker had fallen behind the code: the checkboxes in #1937 and #3261 are nearly all unticked although most children are closed.

### Vim engine compared with Neovim

I drove the shipped `EditorWidget` and Neovim 0.12.5 with the same keys, running about 900 commands from 16 cursor positions each. These figures cover 14,608 cases, after removing harness artefacts and the `=`, `gq` and `gw` families (the first is host-owned, the others are not implemented).

| Area | Same text | Same text and cursor |
|---|---|---|
| Motions | 100% | 79% |
| Operator + motion | 97% | 88% |
| Text objects | 93% | 92% |
| Single edits (`x`, `J`, `r`, `p`, …) | 94% | 91% |
| Marks | 93% | 82% |
| Dot-repeat | 89% | 87% |
| Search | 87% | 75% |
| Visual | 86% | 76% |
| Macros | 84% | 84% |
| Insert keys | 80% | 70% |
| Ex commands | 64% | 24% |
| **All** | **89%** | **77%** |

No case panicked. The command list is weighted towards variety rather than frequency, so read this as coverage, not as the chance of a problem in a normal session.

The repository's own suite is green but gives a rosier impression. Of 1,728 cases, 1,156 pass, 132 are listed deviations and 440 are not run. It does not compare registers or scroll position.

## Architecture

**What is good**

- Engines take a key and return edits plus effects. They have no UI dependency, and hosts keep ownership of files, undo storage and LSP.
- Vim and VS Code share one selection model and can be swapped at runtime.
- The widget follows the widget contract: one implementation for every backend.
- vimcode's proven algorithms were ported, not reinvented.

**What needs to change**

| Problem | Effect | Issue |
|---|---|---|
| Unknown keys look the same as handled keys | A host cannot add its own commands | #3772 |
| Host hooks are plain function pointers | Folds, indentation and abbreviations cannot see the view or buffer | #3774 |
| Effects arrive after a macro finishes | Macros containing `u` or `:s` go wrong | #3773 |
| Edits enter by several paths, only some of which update other views | Stale cursors, dead editor | #3778 |
| Shared registers exist but vim never uses them | No yank and put between panes | #3771 |
| Ex, mappings and search live in the widget | vimcode could not reuse them; search exists twice | #3784 |
| `CodeEditor` is written twice | Python and Node drift apart | #3791 |

## What stops a vim user trusting it

Ranked by how much each would cost. I reproduced the first three groups against Neovim or the widget.

1. **Keys that destroy text** (#3768). `Ctrl-D` in Visual deletes the selection. `Ctrl-C` in Visual deletes it and enters Insert. `Ctrl-C` in Insert does not leave Insert. An unsupported command such as `gqap` cancels, then types its remaining letters into the file.
2. **Wrong amount deleted** (#3769). `2dG` on line 1 empties the whole file instead of deleting two lines.
3. **Editor stops responding** (#3778). `G`, then `:2,$d`, leaves the cursor outside the document.
4. **Clipboard and registers** (#3782, #3771). Nothing reaches the system clipboard, `"+p` never sees text copied elsewhere, and Insert `Ctrl-R` inserts nothing.
5. **CRLF files are saved as LF** (#3783).
6. **Speed** (#3780, #3781). See below.
7. **Missing commands** (#3770, #3777). `cgn`, `` d`a ``, `d;`, `dvj`, `gq`, `gj`, `]p`, folds from the keyboard, and more.

The VS Code engine cannot indent with Tab, does not auto-indent, and loses the column when moving vertically through short lines (#3787). Undo removes one letter at a time (#3788).

### Speed

Release build, no syntax highlighting, on a loaded machine. The trend is what matters: cost follows file size, and it should not.

| Lines | One cursor move | One typed character | Building one frame |
|---|---|---|---|
| 1,000 | 0.5 ms | 0.5 ms | 1.2 ms |
| 10,000 | 6 ms | 6 ms | 13 ms |
| 100,000 | 55 ms | 49 ms | 107 ms |

With Rust highlighting, a 10,000-line file takes about 125 ms per frame. A frame at 60 Hz allows 16 ms.

## When vimcode can use it

vimcode already links these crates through quadraui 0.20, and they do not depend on `quadraui`, so a direct dependency on `quadraui-vim` 0.1.2 should not need the 0.24 upgrade. That comes from reading manifests; the first story confirms it with a build.

| Step | When | Issues |
|---|---|---|
| 1. Run vimcode's vim corpus on the shared engine, in tests only | **Now** | vimcode#2321 |
| 2. `vim_engine = "shadow"`: built-in stays in charge, differences are logged | After step 1 | vimcode#2123 |
| 3. `vim_engine = "quadraui"`: opt-in, experimental | After a release containing #3768, #3769, #3771, #3772, #3773, #3774 and #3775, and a quiet shadow log | vimcode#2124, then vimcode#2122 |
| 4. Default on, built-in deleted | After the epic's exit criteria | vimcode#2125 |

VS Code mode had no plan. It now has a matching epic, vimcode#2320. Its opt-in setting needs #3772, #3787 and #3788.

**Time:** between 5 and 18 December the fleet closed 24 children of #3261. The seven issues in step 3 are fewer but touch the same few files, so they will mostly run one after another. If that pace holds, step 3 is a matter of weeks. This extrapolates from one burst of work and is not a commitment. Step 4 depends on daily use, not on coding speed.

### Three changes to the existing plan

Accepted on 2026-12-24; vimcode#2119 and #2121 to #2125 now follow them.

1. **Do not switch Normal and Visual before Insert.** `ciwfoo<Esc>` starts in one engine and would finish in the other, which knows nothing of the count, dot-repeat or block insert. Switch all four modes together. The split only existed because the shared engine had no Insert mode yet.
2. **Put shadow mode before the setting.** It finds bugs without risking anyone's text.
3. **Adopt the engine first and the document model later.** quadraui#3275 (replacing vimcode's buffer, undo tree and views) is much larger and does not have to come first.

Use a runtime setting, not a cargo feature. The crates are already linked, and vimcode's cargo features select backends.

## Editor controls in other apps

| App | Evidence |
|---|---|
| quadpad (alpha) | Embeds `EditorWidget`. Had to write its own pointer translation, find/replace (252 lines) and encoding (541 lines). Pins a git revision that is older than the published release, so it could move to crates.io now. |
| quadracalc | Uses single-line vim in cells, but wrote 2,681 lines of its own grid vim because the engine's grammar only works on text. |
| Beekeeper port | Uses `CodeEditor` from Node. |

A `View` app needs about 15 lines. To make that true for any app: a public event translator and find/replace API (#3793), one shared `CodeEditor` (#3791), mouse and decorations in Python and Node (#3792), and a reviewed 0.2 API (#3794). Single-line vim inputs stay in #1944, #1945 and #3334, and should reuse the session `CellGrid` already has.

## Epics and features

### quadraui

**[#3763](https://github.com/JDonaghy/quadraui/issues/3763) quadraui-vim that a vim user would trust**
#3767 live Neovim comparison in CI · #3768 unbound keys never edit · #3769 counts · #3770 operator grammar · #3771 registers · #3772 unhandled-key result · #3773 macro and dot replay · #3774 host hooks · #3775 state accessors and cross-file marks · #3776 small differences · #3777 missing commands

**[#3764](https://github.com/JDonaghy/quadraui/issues/3764) Editor core and widget ready for real files**
#3778 stale cursors · #3779 undo per view · #3780 speed · #3781 highlighting speed · #3782 clipboard · #3783 line endings · #3784 ex, mappings and search in the core · #3785 ex commands · #3786 decorations and read-only

**[#3765](https://github.com/JDonaghy/quadraui/issues/3765) quadraui-edit that feels like VS Code**
#3787 Tab, indent, sticky column · #3788 undo · #3789 remaining keys and macOS · #3790 expectations recorded from VS Code

**[#3766](https://github.com/JDonaghy/quadraui/issues/3766) Drop an editor into any quadraui app**
#3791 shared `CodeEditor` · #3792 binding parity · #3793 embedding API · #3794 API review and 0.2

### vimcode

**#2119 (existing) vim mode on quadraui-vim:** new first story #2321, then #2123 shadow mode, #2124 Insert-mode hooks, #2122 the setting for all modes, #2125 default and delete. #2121 is optional.

**[#2320](https://github.com/JDonaghy/vimcode/issues/2320) VS Code mode on quadraui-edit**
#2322 test suites on both engines · #2323 shadow mode · #2324 experimental setting · #2325 default and delete

### Suggested order

1. #3768, #3769, #3778, and #3767 so the fixes stay fixed.
2. vimcode#2321, in parallel.
3. #3771, #3772, #3780, #3782, #3783, #3787, #3788.
4. #3773, #3774, #3775, release, then the vimcode setting.
5. Everything else, led by what shadow mode reports.

### Existing issues that look finished or need trimming

| Issue | Finding |
|---|---|
| quadraui#3360 | Done; closed 2026-12-24 |
| quadraui#3331 | Mostly done; triple-click, scrollbar and entering Visual on drag remain |
| quadraui#3272 | Partly done; folds are not reachable from keys or gutter |
| quadraui#3275 | Publishing stage done |
| vimcode#2120 | Done; closed 2026-12-24. Its fixtures have since moved ahead of quadraui's copy (#3767) |

The other three are still open.

## How this was checked

- Ran the test suites of the text, vim, edit and editor crates: all green.
- Compared against Neovim as described above. #3767 contains the harness.
- Timed `EditorWidget` in a release build.
- Three reviewing agents read the engines, the core and widget, and the vimcode seam. I re-ran their most serious vim claims against Neovim. The syntax timings, CRLF, multi-view, register-sharing and VS Code findings come from their test programs or code reading, and I did not repeat them.

**Not checked:** real GTK, macOS and Windows windows; input methods; screen readers; the Python and Node test suites; vimcode built against these crates; VS Code behaviour against a real VS Code.
