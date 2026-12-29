//! Vim modal-editing engine for quadraui's editor layers.
//!
//! [`VimEngine`] turns a sequence of [`quadraui_text::Key`]s into
//! [`quadraui_text::Edit`]s applied to a host's
//! [`quadraui_text::TextBuffer`], plus [`quadraui_text::Effect`]s the host
//! carries out (clipboard, undo, `:`-commands, …). This crate defines
//! nothing the buffer/selection/key/effect seam already owns — see
//! `quadraui-text` for `TextBuffer`, `Edit`, `Pos`/`Range`, `Key`,
//! `Selection`/`Selections` and `Effect` — only what is specific to Vim:
//! [`VimEngine`] itself, [`Mode`], and [`HostContext`] (the host options
//! Vim's grammar reads, e.g. `'shiftwidth'`, `'iskeyword'`, `'whichwrap'`).
//!
//! Normal mode is a collapsed primary [`quadraui_text::Selection`]; Visual
//! modes ([`Mode::Visual`]) are a selection with an anchor plus a
//! vim-side [`VisualKind`] — the same selection model a VS Code-style
//! keymap uses, so switching which keymap drives a buffer at runtime keeps
//! cursor and selection state instead of each engine owning an
//! incompatible one.
//!
//! [`motion`] and [`textobj`] hold Vim's cursor motions (`w`, `%`, `}`,
//! `f`, …) and text-object ranges (`iw`, `ap`, `i(`, `a"`, `it`, …) as
//! pure functions over a buffer, a position and a [`HostContext`], so a
//! host with its own keymap can call one directly; [`VimEngine`]'s Normal
//! mode drives its cursor motions through the same functions.
//!
//! `d`/`y`/`c`/`g~`/`gu`/`gU`/`g?`/`<`/`>`/`=` and their shortcuts (`x`/
//! `X`/`D`/`Y`/`C`/`s`/`S`/`r`/`~`/`J`/`gJ`) and put (`p`/`P`/`gp`/`gP`)
//! are the operator-pending grammar in `operator`/`operator_change`/
//! `operator_case`/`operator_shift_join` (all private — a host drives them
//! through [`VimEngine`], same as every other Normal-mode command);
//! named/numbered/blackhole registers go through
//! [`quadraui_text::RegisterStore`], either a host's own (passed to
//! [`VimEngine::handle_key_mod_with_registers`]) or [`VimEngine`]'s own
//! default. `i`/`a` after one of those operators composes it with
//! [`textobj`]'s ranges in `operator_textobj` (also private), applying
//! vim's inclusive/exclusive and linewise-promotion rules the same way a
//! motion's range does.
//!
//! [`vim_regex`] and [`digraphs`] are self-contained utility modules ported
//! from vimcode: Vim-pattern → Rust-`regex` translation and the Neovim
//! default digraph table, neither of which needs [`VimEngine`] to be unit
//! tested. [`item_search`] is a third: the same `vim_regex` pattern
//! semantics run over a host-owned flat sequence of non-text items
//! (spreadsheet cells, table rows, tree labels) instead of a
//! [`quadraui_text::TextBuffer`]'s lines, for a host with no buffer to
//! plug into [`VimEngine`] at all.
//!
//! `/` and `?` collect their pattern a key at a time in Normal mode (ended
//! by `<CR>`/`<Esc>`) in `search` (private), which also owns `n`/`N`/`*`/
//! `#`/`g*`/`g#`, search offsets (`/pat/e+1`), and `d`/`y`/`c`/… composed
//! with a search as an operator's motion (`d/pat<CR>`, `dn`), all sharing
//! one last-pattern/direction/offset state on [`VimEngine`] itself. A host
//! with its own command-line UI (a prompt widget that already collects the
//! pattern) calls [`VimEngine::submit_search`] directly with the already-
//! typed text instead of replaying it key by key.
//!
//! `@{reg}` and `.` replay by **host-driven stepping**: the key that
//! completes one queues its keys, and the host runs them one per
//! [`VimEngine::step_replay`] call ([`VimEngine::handle_key_stepped`] +
//! [`VimEngine::has_pending_replay`]), carrying out each key's effects
//! (an undo, a `:` line's [`quadraui_text::Effect::ExCommand`], a
//! [`quadraui_text::Effect::HostCommand`]) before the next one runs — the
//! order Vim itself runs a macro in. [`VimEngine::handle_key_mod_with_registers`]
//! drains the queue before returning, for a host with nothing to
//! interleave. `macros`' module doc explains why stepping rather than an
//! inline effect callback.
//!
//! # Example
//!
//! Drives `i`, some text, `<Esc>`, and a motion through [`VimEngine`]
//! against the reference [`quadraui_text::VecBuffer`]:
//!
//! ```
//! use quadraui_text::{Key, NamedKey, TextBuffer, VecBuffer};
//! use quadraui_vim::{HostContext, Mode, VimEngine};
//!
//! let mut buf = VecBuffer::new();
//! let ctx = HostContext::default();
//! let mut engine = VimEngine::new();
//!
//! engine.handle_key(&mut buf, &ctx, Key::Char('i'));
//! assert_eq!(engine.mode(), Mode::Insert);
//! for c in "hi".chars() {
//!     engine.handle_key(&mut buf, &ctx, Key::Char(c));
//! }
//! engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
//! assert_eq!(engine.mode(), Mode::Normal);
//! assert_eq!(buf.text(), "hi");
//! ```

mod addsub;
pub mod digraphs;
mod engine;
mod insert;
pub mod item_search;
mod macros;
mod marks;
pub mod motion;
mod operator;
mod operator_case;
mod operator_change;
mod operator_format;
mod operator_shift_join;
mod operator_textobj;
mod register;
mod repeat;
mod scroll;
mod search;
pub mod textobj;
pub mod vim_regex;
mod visual;

#[allow(deprecated)] // re-exports `FoldQuery` itself; see its own `#[deprecated]` note.
pub use engine::FoldQuery;
pub use engine::{
    default_autoindent, default_display_width, HostContext, HostHooks, Mode, VimEngine, VisualKind,
};
pub use operator_shift_join::shift_lines_buffer;
