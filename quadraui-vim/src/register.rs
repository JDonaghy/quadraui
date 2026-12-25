//! Vim's register bookkeeping (`:h registers`) on top of
//! [`quadraui_text::RegisterStore`] — the unnamed `"`, numbered `0`-`9`,
//! named `a`-`z`/`A`-`Z` (uppercase appends), blackhole `_` and small-delete
//! `-` registers, plus [`EngineRegisters`], [`VimEngine`](crate::VimEngine)'s
//! own default store so a host that doesn't care about sharing registers
//! across engines/buffers gets one for free. A host that does (vim
//! registers are global across every buffer it has open) supplies its own
//! [`RegisterStore`] impl through
//! [`VimEngine::handle_key_mod_with_registers`](crate::VimEngine::handle_key_mod_with_registers)
//! instead.
//!
//! `+`/`*` (the system/selection clipboard registers) are ordinary
//! [`RegisterStore`] entries that additionally mirror through
//! [`quadraui_text::Effect::ClipboardSet`] on write, so a host's real OS
//! clipboard stays in sync; a read from them is served from whatever this
//! store last mirrored, not a fresh [`quadraui_text::Effect::ClipboardGet`]
//! round trip (which is necessarily async — see that effect's own doc
//! comment), so a paste from `+`/`*` sees the clipboard as of the last
//! write this engine made to it, not a concurrent external change.

use std::collections::{HashMap, HashSet};

use quadraui_text::{Effect, RegisterStore};

/// The unnamed register (`""`), written by every yank/delete/change
/// regardless of which other register (if any) was also named.
pub(crate) const UNNAMED: char = '"';
/// `"_`: writes vanish, reads are always empty.
pub(crate) const BLACKHOLE: char = '_';
/// `"-`: a delete/change of less than one line, when no register was named.
pub(crate) const SMALL_DELETE: char = '-';
/// `"0`: the most recent yank with no register named — never written by a
/// delete/change.
pub(crate) const YANK: char = '0';
/// `".`: the text most recently inserted — read-only, and not backed by
/// [`RegisterStore`] at all (`VimEngine` answers it directly from
/// [`crate::VimEngine::last_inserted_text`]).
pub(crate) const INSERTED: char = '.';
/// `"%`: the current file's name — read-only, and always empty since this
/// crate has no notion of a file name.
pub(crate) const FILENAME: char = '%';
/// `"/`: the last search pattern — read-only. Reads back empty: this
/// crate's own last-search state (`VimEngine::last_search_pattern`) isn't
/// wired into [`RegisterStore`] yet, so naming this register is accepted
/// (unlike an unknown name, it no longer cancels the `"` prefix) without
/// yet returning real content.
pub(crate) const LAST_SEARCH: char = '/';
/// `":`: the last command-line — read-only, same caveat as
/// [`LAST_SEARCH`]: accepted as a name, empty until this crate's `:`
/// command-line history is wired into [`RegisterStore`].
pub(crate) const LAST_COMMAND: char = ':';

/// Whether `c` names a register this crate's grammar accepts after `"` —
/// `a`-`z`, `A`-`Z`, `0`-`9`, and the specials above. Anything else (the
/// expression register `=`, handled on its own ahead of this check since it
/// needs a message rather than a silent accept, …) names a register this
/// crate doesn't implement at all; typing `"` then one of those cancels the
/// register prefix instead of naming a register no command can ever read
/// back.
pub(crate) fn is_valid_name(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            UNNAMED
                | BLACKHOLE
                | SMALL_DELETE
                | INSERTED
                | FILENAME
                | LAST_SEARCH
                | LAST_COMMAND
                | '+'
                | '*'
        )
}

/// [`VimEngine`](crate::VimEngine)'s own default [`RegisterStore`]: a plain
/// map, local to one engine. Vim's registers are global across every buffer
/// it has open (`:h registers`), so a host running more than one buffer
/// through more than one `VimEngine` wanting that sharing supplies its own
/// store (e.g. one it owns at a level above any single buffer) through
/// [`crate::VimEngine::handle_key_mod_with_registers`] instead of relying on
/// this default.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct EngineRegisters {
    contents: HashMap<char, (String, bool)>,
    blockwise: HashSet<char>,
}

impl RegisterStore for EngineRegisters {
    fn get_register(&self, name: char) -> Option<(String, bool)> {
        self.contents.get(&name).cloned()
    }

    fn set_register(&mut self, name: char, text: String, linewise: bool) {
        self.blockwise.remove(&name);
        self.contents.insert(name, (text, linewise));
    }

    fn set_register_blockwise(&mut self, name: char, text: String) {
        self.contents.insert(name, (text, false));
        self.blockwise.insert(name);
    }

    fn is_register_blockwise(&self, name: char) -> bool {
        self.blockwise.contains(&name)
    }
}

/// A register's content shape (`:h registers`'s three put behaviours):
/// charwise text pastes inline, linewise text pastes as whole lines, and
/// blockwise text (a `Ctrl-V` yank/delete) re-threads its `\n`-separated
/// rows column by column across consecutive lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Char,
    Line,
    Block,
}

impl Shape {
    fn from_linewise(linewise: bool) -> Self {
        if linewise {
            Shape::Line
        } else {
            Shape::Char
        }
    }
}

/// Reads `name`'s content with its [`Shape`].
fn get_shaped(store: &impl RegisterStore, name: char) -> Option<(String, Shape)> {
    let (text, linewise) = store.get_register(name)?;
    let shape = if linewise {
        Shape::Line
    } else if store.is_register_blockwise(name) {
        Shape::Block
    } else {
        Shape::Char
    };
    Some((text, shape))
}

/// Writes `name`'s content with its [`Shape`].
fn set_shaped(store: &mut impl RegisterStore, name: char, text: String, shape: Shape) {
    match shape {
        Shape::Block => store.set_register_blockwise(name, text),
        other => store.set_register(name, text, other == Shape::Line),
    }
}

/// `name`'s content for a read this crate's grammar can resolve entirely
/// from [`RegisterStore`] plus the special cases that aren't backed by it
/// ([`INSERTED`], [`FILENAME`]), with its [`Shape`] — what `p`/`P`/`gp`/`gP`
/// (Normal and Visual) and Insert/command-line `Ctrl-R` read through.
/// [`LAST_SEARCH`]/[`LAST_COMMAND`] fall through to the generic
/// [`RegisterStore`] path too — always empty today, since neither is wired
/// into it yet, but a read no longer cancelled before it gets here. `None`
/// for an empty/unknown register, which every caller treats as "nothing to
/// paste".
pub(crate) fn read_shaped(
    store: &impl RegisterStore,
    name: char,
    last_inserted: &str,
) -> Option<(String, Shape)> {
    match name {
        INSERTED => (!last_inserted.is_empty()).then(|| (last_inserted.to_string(), Shape::Char)),
        FILENAME | BLACKHOLE => None,
        other => get_shaped(store, other),
    }
}

/// Records a yank's `text` into `named` (or the unnamed register when
/// `None`), mirroring into `"0` only when no register was named — a named
/// yank never touches the numbered registers (`:h quote0`). Returns the
/// [`Effect`]s the host should carry out (a clipboard mirror for `+`/`*`).
pub(crate) fn record_yank(
    store: &mut impl RegisterStore,
    named: Option<char>,
    text: &str,
    linewise: bool,
) -> Vec<Effect> {
    record_yank_shaped(store, named, text, Shape::from_linewise(linewise))
}

/// [`record_yank`] with an explicit [`Shape`] — a blockwise Visual yank's
/// entry point.
pub(crate) fn record_yank_shaped(
    store: &mut impl RegisterStore,
    named: Option<char>,
    text: &str,
    shape: Shape,
) -> Vec<Effect> {
    if named == Some(BLACKHOLE) {
        return Vec::new();
    }
    // `""` explicitly names the unnamed register, which Vim treats the same
    // as not naming one at all (`:h quote_quote`).
    let named = named.filter(|&c| c != UNNAMED);
    let effects = write_named(store, named, text, shape);
    if named.is_none() {
        set_shaped(store, YANK, text.to_string(), shape);
    }
    effects
}

/// Records a delete/change's `text` into `named` (or the unnamed register
/// when `None`). A linewise or multi-line delete always also shifts into
/// `"1`-`"9` (`:h quote_number`), regardless of whether a register was
/// named; a delete of less than one line goes to `"-` instead (`:h
/// quote-`), but only when no register was named (confirmed by the
/// vendored corpus's `"adw does not set "-`).
pub(crate) fn record_delete(
    store: &mut impl RegisterStore,
    named: Option<char>,
    text: &str,
    linewise: bool,
    multiline: bool,
) -> Vec<Effect> {
    record_delete_shaped(
        store,
        named,
        text,
        Shape::from_linewise(linewise),
        multiline,
    )
}

/// [`record_delete`] with an explicit [`Shape`] — a blockwise Visual
/// delete/change's entry point.
pub(crate) fn record_delete_shaped(
    store: &mut impl RegisterStore,
    named: Option<char>,
    text: &str,
    shape: Shape,
    multiline: bool,
) -> Vec<Effect> {
    if named == Some(BLACKHOLE) {
        return Vec::new();
    }
    // `""` explicitly names the unnamed register, which Vim treats the same
    // as not naming one at all (`:h quote_quote`).
    let named = named.filter(|&c| c != UNNAMED);
    let effects = write_named(store, named, text, shape);
    if multiline {
        shift_numbered(store, text, shape);
    } else if named.is_none() {
        // `"-` only ever holds a less-than-one-line delete; a one-row
        // block is still a block (`:h quote_-` keeps the shape).
        let small_shape = if shape == Shape::Block {
            Shape::Block
        } else {
            Shape::Char
        };
        set_shaped(store, SMALL_DELETE, text.to_string(), small_shape);
    }
    effects
}

/// The shared tail of [`record_yank`]/[`record_delete`]: writes `named`
/// (overwriting a lowercase/digit/special name, appending to an uppercase
/// one's lowercase target — `:h quote_alpha`), then mirrors the same result
/// into the unnamed register, since `""` always reflects the most recent
/// yank/delete/change regardless of which other register was named.
///
/// An uppercase append is linewise if either side is; otherwise a block
/// appended to a block stays a block, its rows added below the existing
/// ones, and any other charwise/blockwise mix concatenates as charwise.
fn write_named(
    store: &mut impl RegisterStore,
    named: Option<char>,
    text: &str,
    shape: Shape,
) -> Vec<Effect> {
    let (target, final_text, final_shape) = match named {
        Some(c) if c.is_ascii_uppercase() => {
            let lower = c.to_ascii_lowercase();
            let (mut combined, prev_shape) =
                get_shaped(store, lower).unwrap_or((String::new(), Shape::Char));
            let had_content = !combined.is_empty();
            let result_shape = if prev_shape == Shape::Line || shape == Shape::Line {
                Shape::Line
            } else if shape == Shape::Block && (prev_shape == Shape::Block || !had_content) {
                Shape::Block
            } else {
                Shape::Char
            };
            let needs_row_break = match result_shape {
                Shape::Line => shape == Shape::Line,
                Shape::Block => true,
                Shape::Char => false,
            };
            if needs_row_break && had_content && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(text);
            (lower, combined, result_shape)
        }
        Some(c) => (c, text.to_string(), shape),
        None => (UNNAMED, text.to_string(), shape),
    };
    set_shaped(store, target, final_text.clone(), final_shape);
    if target != UNNAMED {
        set_shaped(store, UNNAMED, final_text.clone(), final_shape);
    }
    if matches!(target, '+' | '*') {
        return vec![Effect::ClipboardSet {
            text: final_text,
            linewise: final_shape == Shape::Line,
        }];
    }
    Vec::new()
}

/// Shifts `"1`-`"8` down into `"2`-`"9` and writes `text` into `"1` —
/// `:h quote_number`'s ring for a linewise or multi-line delete/change with
/// no register named.
fn shift_numbered(store: &mut impl RegisterStore, text: &str, shape: Shape) {
    for n in (2..=9u8).rev() {
        let from = (b'0' + n - 1) as char;
        let to = (b'0' + n) as char;
        if let Some((t, s)) = get_shaped(store, from) {
            set_shaped(store, to, t, s);
        }
    }
    set_shaped(store, '1', text.to_string(), shape);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap as StdHashMap;

    #[derive(Default)]
    struct MapStore(StdHashMap<char, (String, bool)>);

    impl RegisterStore for MapStore {
        fn get_register(&self, name: char) -> Option<(String, bool)> {
            self.0.get(&name).cloned()
        }
        fn set_register(&mut self, name: char, text: String, linewise: bool) {
            self.0.insert(name, (text, linewise));
        }
    }

    #[test]
    fn unnamed_yank_also_fills_the_yank_register() {
        let mut store = MapStore::default();
        record_yank(&mut store, None, "hi", false);
        assert_eq!(store.get_register(UNNAMED), Some(("hi".to_string(), false)));
        assert_eq!(store.get_register(YANK), Some(("hi".to_string(), false)));
    }

    #[test]
    fn named_yank_does_not_touch_the_yank_register() {
        let mut store = MapStore::default();
        record_yank(&mut store, Some('a'), "hi", false);
        assert_eq!(store.get_register('a'), Some(("hi".to_string(), false)));
        assert_eq!(store.get_register(YANK), None);
        // The unnamed register still mirrors a named yank.
        assert_eq!(store.get_register(UNNAMED), Some(("hi".to_string(), false)));
    }

    #[test]
    fn small_unnamed_delete_goes_to_small_delete_not_numbered() {
        let mut store = MapStore::default();
        record_delete(&mut store, None, "x", false, false);
        assert_eq!(
            store.get_register(SMALL_DELETE),
            Some(("x".to_string(), false))
        );
        assert_eq!(store.get_register('1'), None);
    }

    #[test]
    fn multiline_unnamed_delete_shifts_the_numbered_ring() {
        let mut store = MapStore::default();
        record_delete(&mut store, None, "a\n", true, true);
        record_delete(&mut store, None, "b\n", true, true);
        assert_eq!(store.get_register('1'), Some(("b\n".to_string(), true)));
        assert_eq!(store.get_register('2'), Some(("a\n".to_string(), true)));
    }

    #[test]
    fn named_delete_does_not_set_small_delete_or_numbered() {
        let mut store = MapStore::default();
        record_delete(&mut store, Some('a'), "x", false, false);
        assert_eq!(store.get_register(SMALL_DELETE), None);
        assert_eq!(store.get_register('1'), None);
    }

    #[test]
    fn explicitly_naming_the_unnamed_register_behaves_like_naming_none() {
        // `""yy` and `""dw` name the unnamed register explicitly, which
        // Vim treats exactly like not naming a register at all (`:h
        // quote_quote`): the yank still fills `"0`, and a small delete
        // still fills `"-`.
        let mut store = MapStore::default();
        record_yank(&mut store, Some(UNNAMED), "hi", false);
        assert_eq!(store.get_register(YANK), Some(("hi".to_string(), false)));

        let mut store = MapStore::default();
        record_delete(&mut store, Some(UNNAMED), "x", false, false);
        assert_eq!(
            store.get_register(SMALL_DELETE),
            Some(("x".to_string(), false))
        );
    }

    #[test]
    fn uppercase_register_appends_to_its_lowercase_target() {
        let mut store = MapStore::default();
        record_delete(&mut store, Some('a'), "a", false, false);
        record_delete(&mut store, Some('A'), "b", false, false);
        assert_eq!(store.get_register('a'), Some(("ab".to_string(), false)));
    }

    #[test]
    fn appending_a_linewise_chunk_onto_charwise_becomes_linewise() {
        let mut store = MapStore::default();
        record_yank(&mut store, Some('a'), "foo", false);
        record_yank(&mut store, Some('A'), "bar\n", true);
        assert_eq!(
            store.get_register('a'),
            Some(("foo\nbar\n".to_string(), true))
        );
    }

    #[test]
    fn blackhole_register_discards_everything() {
        let mut store = MapStore::default();
        store.set_register(UNNAMED, "prior".to_string(), false);
        record_delete(&mut store, Some(BLACKHOLE), "gone", false, false);
        assert_eq!(
            store.get_register(UNNAMED),
            Some(("prior".to_string(), false))
        );
        assert_eq!(read_shaped(&store, BLACKHOLE, ""), None);
    }

    #[test]
    fn insert_register_reads_back_the_last_inserted_text() {
        let store = MapStore::default();
        assert_eq!(
            read_shaped(&store, INSERTED, "typed"),
            Some(("typed".to_string(), Shape::Char))
        );
    }

    #[test]
    fn filename_register_is_always_empty() {
        let store = MapStore::default();
        assert_eq!(read_shaped(&store, FILENAME, ""), None);
    }

    #[test]
    fn block_yank_keeps_its_shape_in_the_unnamed_and_yank_registers() {
        let mut store = EngineRegisters::default();
        record_yank_shaped(&mut store, None, "a\nc", Shape::Block);
        assert_eq!(
            read_shaped(&store, UNNAMED, ""),
            Some(("a\nc".to_string(), Shape::Block))
        );
        assert_eq!(
            read_shaped(&store, YANK, ""),
            Some(("a\nc".to_string(), Shape::Block))
        );
    }

    #[test]
    fn a_charwise_write_clears_a_registers_block_shape() {
        let mut store = EngineRegisters::default();
        record_yank_shaped(&mut store, None, "a\nc", Shape::Block);
        record_yank(&mut store, None, "x", false);
        assert_eq!(
            read_shaped(&store, UNNAMED, ""),
            Some(("x".to_string(), Shape::Char))
        );
    }

    #[test]
    fn block_delete_shifts_the_numbered_ring_with_its_shape() {
        let mut store = EngineRegisters::default();
        record_delete_shaped(&mut store, None, "a\nc", Shape::Block, true);
        record_delete(&mut store, None, "l\n", true, true);
        assert_eq!(
            read_shaped(&store, '2', ""),
            Some(("a\nc".to_string(), Shape::Block))
        );
        assert_eq!(
            read_shaped(&store, '1', ""),
            Some(("l\n".to_string(), Shape::Line))
        );
    }

    #[test]
    fn appending_a_block_to_a_block_adds_rows() {
        let mut store = EngineRegisters::default();
        record_yank_shaped(&mut store, Some('a'), "a\nc", Shape::Block);
        record_yank_shaped(&mut store, Some('A'), "e", Shape::Block);
        assert_eq!(
            read_shaped(&store, 'a', ""),
            Some(("a\nc\ne".to_string(), Shape::Block))
        );
    }

    #[test]
    fn clipboard_register_write_mirrors_through_an_effect() {
        let mut store = MapStore::default();
        let effects = record_yank(&mut store, Some('+'), "clip", false);
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "clip".to_string(),
                linewise: false
            }]
        );
        assert_eq!(store.get_register('+'), Some(("clip".to_string(), false)));
    }

    #[test]
    fn last_search_and_last_command_are_valid_read_only_names_but_expr_is_not() {
        // `"/` and `":` must be accepted as register names (`engine::Pending::Register`
        // only cancels the `"` prefix for a name this fails for) even though
        // this crate has no real content for either yet.
        assert!(is_valid_name(LAST_SEARCH));
        assert!(is_valid_name(LAST_COMMAND));
        let store = MapStore::default();
        assert_eq!(read_shaped(&store, LAST_SEARCH, ""), None);
        assert_eq!(read_shaped(&store, LAST_COMMAND, ""), None);
        // `"=` (the expression register) is handled before this check runs
        // (`engine::Pending::Register`'s own `'='` arm), not as a name this
        // function accepts.
        assert!(!is_valid_name('='));
    }

    #[test]
    fn engine_registers_round_trip() {
        let mut store = EngineRegisters::default();
        assert_eq!(store.get_register('a'), None);
        store.set_register('a', "hi".to_string(), true);
        assert_eq!(store.get_register('a'), Some(("hi".to_string(), true)));
    }
}
