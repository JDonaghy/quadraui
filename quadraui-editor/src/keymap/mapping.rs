//! User key mappings: `:map`/`:unmap`/`:Keymaps`, generalised from
//! vimcode's `settings.keymaps` shape (one line per mapping, e.g. `"n K
//! :join"`) but owned by this crate rather than by a host's settings
//! store, so every quadraui app that embeds [`crate::ex`] gets the same
//! mapping table, parser and storage format.
//!
//! [`MappingTable`] holds the whole table and does its own `:map`/`:unmap`
//! argument parsing ([`MappingTable::map_command`]/
//! [`MappingTable::unmap_command`]) so [`super::super::ex`]'s dispatcher
//! only needs to route the command name here. [`MappingTable::to_text`]/
//! [`MappingTable::load_from_text`] are `:Keymaps`' own save/load: this
//! crate surfaces that command as [`KEYMAPS_EDIT_COMMAND`], the same
//! `Effect::HostCommand` shape [`crate::keymap::KeymapCommand`] uses, since
//! opening and saving a scratch buffer is a host's job (it already owns
//! [`crate::view::Editor::open_document`]), not this crate's.
//!
//! A mapping's right-hand side ([`Rhs`]) is either a `:`-prefixed ex
//! command line, run exactly as if the user had typed it at the command
//! line, or a raw key sequence replayed through the active keymap
//! ([`replay_keys`]) — vim's own key-to-keys remap (`nnoremap <C-h>
//! <C-w>h`). This table never supports vim's recursive `:map` (as opposed
//! to `:noremap`): a `Keys` rhs always replays straight through
//! [`crate::Keymap::handle_key`], never back through
//! [`MappingTable::resolve`], so a mapping can never recurse into a
//! second one — the `nnoremap`-style rule the whole family of commands
//! here follows, with no separate `:noremap`/`:map` split to opt out of
//! it.
//!
//! Five mode letters, settled here for every quadraui app that adopts
//! this table (see [`MapMode`]): `n`/`i`/`v`/`c` mirror vim's own
//! Normal/Insert/Visual/Command-line states, and `a` ("any") fires
//! regardless of which keymap or mode is driving the view — the one a
//! non-modal keymap's own mappings (`VsCodeKeymap`, which has no Insert
//! or Visual state of its own to distinguish) should use, and the one a
//! keymap-switch binding itself needs so it works from every keymap.

use quadraui_text::{Effect, Key, Modifiers, NamedKey, Selections};

use crate::document::Document;
use crate::keymap::Keymap;

/// Command id `:Keymaps` surfaces as an [`Effect::HostCommand`], asking
/// the host to open [`MappingTable::to_text`] as an editable buffer and,
/// on save, hand the result back through [`MappingTable::load_from_text`]
/// — this crate builds neither the buffer nor the save route itself, the
/// same division [`crate::keymap::KEYMAP_TOGGLE_COMMAND`] draws for
/// building a keymap.
pub const KEYMAPS_EDIT_COMMAND: &str = "keymaps.edit";

/// Which of quadraui-editor's keymap states one [`Mapping`] applies in —
/// see the module doc for why there are exactly five.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapMode {
    Normal,
    Insert,
    Visual,
    Command,
    /// Fires regardless of the active keymap or mode.
    Any,
}

impl MapMode {
    /// The storage-format letter for this mode — the inverse of
    /// [`Self::from_letter`].
    pub fn letter(self) -> char {
        match self {
            Self::Normal => 'n',
            Self::Insert => 'i',
            Self::Visual => 'v',
            Self::Command => 'c',
            Self::Any => 'a',
        }
    }

    /// Parses a single-letter mode token (`"n"`, `"i"`, `"v"`, `"c"`,
    /// `"a"`). `None` for anything else, including a multi-character
    /// token or the empty string.
    pub fn from_letter(token: &str) -> Option<Self> {
        match token {
            "n" => Some(Self::Normal),
            "i" => Some(Self::Insert),
            "v" => Some(Self::Visual),
            "c" => Some(Self::Command),
            "a" => Some(Self::Any),
            _ => None,
        }
    }
}

/// A mapping's right-hand side: either an ex command line or a literal
/// key sequence. See the module doc for why a `Keys` rhs never recurses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rhs {
    /// Run through the ex pipeline exactly like a typed `:` line — stored
    /// without its leading `:`.
    Ex(String),
    /// Replayed through the active keymap's own [`Keymap::handle_key`],
    /// one key at a time, via [`replay_keys`].
    Keys(Vec<(Key, Modifiers)>),
}

impl Rhs {
    /// Parses one rhs token: a leading `:` makes it [`Self::Ex`] (the rest
    /// of the line, unparsed — an ex command's own argument grammar is
    /// none of this table's business); anything else is [`Self::Keys`],
    /// parsed as vim key notation.
    fn parse(token: &str) -> Self {
        match token.strip_prefix(':') {
            Some(line) => Self::Ex(line.to_string()),
            None => Self::Keys(parse_key_sequence(token)),
        }
    }

    /// The storage-format token [`Self::parse`] reads back.
    fn format(&self) -> String {
        match self {
            Self::Ex(line) => format!(":{line}"),
            Self::Keys(keys) => format_key_sequence(keys),
        }
    }
}

/// One `:map`-defined binding: `mode` it fires in, the key sequence that
/// triggers it (`lhs`), and what running it does (`rhs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub mode: MapMode,
    pub lhs: Vec<(Key, Modifiers)>,
    pub rhs: Rhs,
}

impl Mapping {
    /// The one-line storage format `:map`/`:Keymaps` both read and write:
    /// `"{mode} {lhs} {rhs}"`.
    pub fn format_line(&self) -> String {
        format!(
            "{} {} {}",
            self.mode.letter(),
            format_key_sequence(&self.lhs),
            self.rhs.format()
        )
    }
}

/// What [`MappingTable::resolve`] found for one candidate key sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// No mapping in `mode` (or [`MapMode::Any`]) starts with this
    /// sequence.
    None,
    /// This sequence is a strict prefix of at least one longer mapping,
    /// and matches none by itself — vim's own "keep waiting, a longer
    /// chord might still complete" case. Deciding how long to wait (and
    /// what to do once the wait times out) is a host's own input-timing
    /// policy, not this table's; [`MappingTable::resolve`] only reports
    /// the fact.
    Pending,
    /// This exact sequence names a mapping.
    Matched(Rhs),
}

/// The whole set of user-defined mappings for one editing session —
/// [`crate::ex::ExState::mappings`]'s own field, so `:map`/`:unmap`
/// persist across ex command lines the same way `:set`'s options do.
#[derive(Debug, Clone, Default)]
pub struct MappingTable {
    entries: Vec<Mapping>,
}

impl MappingTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Defines or redefines the mapping for `mode`+`lhs` — vim's own
    /// `:map` convention of silently replacing a previous definition for
    /// the same lhs rather than erroring. `rhs` is parsed by [`Rhs::parse`].
    pub fn add(&mut self, mode: MapMode, lhs: &str, rhs: &str) -> Result<(), String> {
        let lhs_keys = parse_key_sequence(lhs);
        if lhs_keys.is_empty() {
            return Err("E474: Invalid argument: map requires a key".to_string());
        }
        self.entries
            .retain(|m| !(m.mode == mode && m.lhs == lhs_keys));
        self.entries.push(Mapping {
            mode,
            lhs: lhs_keys,
            rhs: Rhs::parse(rhs),
        });
        Ok(())
    }

    /// Removes the mapping for `mode`+`lhs`. Errs with vim's own `E31`
    /// when there is none.
    pub fn remove(&mut self, mode: MapMode, lhs: &str) -> Result<(), String> {
        let keys = parse_key_sequence(lhs);
        let before = self.entries.len();
        self.entries.retain(|m| !(m.mode == mode && m.lhs == keys));
        if self.entries.len() == before {
            return Err("E31: No such mapping".to_string());
        }
        Ok(())
    }

    /// The mapping currently defined for `mode`+`lhs`, if any.
    pub fn get(&self, mode: MapMode, lhs: &str) -> Option<&Mapping> {
        let keys = parse_key_sequence(lhs);
        self.entries
            .iter()
            .find(|m| m.mode == mode && m.lhs == keys)
    }

    /// Every current mapping, one [`Mapping::format_line`] each, in
    /// definition order.
    pub fn lines(&self) -> Vec<String> {
        self.entries.iter().map(Mapping::format_line).collect()
    }

    /// `:map {mode} {lhs} {rhs...}` adds/redefines (silent on success);
    /// `:map {mode} {lhs}` reports that one mapping (or `E31` when there
    /// is none) as a single [`Effect::Message`]; bare `:map` lists every
    /// mapping, one message each.
    pub fn map_command(&mut self, args: &str) -> Result<Vec<Effect>, String> {
        let args = args.trim();
        if args.is_empty() {
            return Ok(self.lines().into_iter().map(Effect::Message).collect());
        }
        let (mode_token, rest) = split_once_ws(args);
        let mode = MapMode::from_letter(mode_token)
            .ok_or_else(|| format!("E475: Invalid argument: {mode_token}"))?;
        let (lhs_token, rhs_token) = split_once_ws(rest);
        if lhs_token.is_empty() {
            return Err("E474: Invalid argument: map requires a key".to_string());
        }
        if rhs_token.is_empty() {
            return Ok(vec![Effect::Message(match self.get(mode, lhs_token) {
                Some(mapping) => mapping.format_line(),
                None => "E31: No such mapping".to_string(),
            })]);
        }
        self.add(mode, lhs_token, rhs_token)?;
        Ok(Vec::new())
    }

    /// `:unmap {mode} {lhs}`.
    pub fn unmap_command(&mut self, args: &str) -> Result<Vec<Effect>, String> {
        let (mode_token, rest) = split_once_ws(args.trim());
        let mode = MapMode::from_letter(mode_token)
            .ok_or_else(|| format!("E475: Invalid argument: {mode_token}"))?;
        let lhs_token = rest.trim();
        if lhs_token.is_empty() {
            return Err("E474: Invalid argument: unmap requires a key".to_string());
        }
        self.remove(mode, lhs_token)?;
        Ok(Vec::new())
    }

    /// The whole table serialised for a `:Keymaps` scratch buffer: one
    /// [`Mapping::format_line`] per line, trailing newline included (so a
    /// host's buffer ends on its own empty last line, same as any other
    /// file).
    pub fn to_text(&self) -> String {
        let mut text = self.lines().join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        text
    }

    /// Replaces the whole table from `text` — `:Keymaps`' own `:w` save,
    /// one mapping per non-blank line. Every line is parsed before any of
    /// them replace the table, so one typo in an otherwise-good buffer
    /// doesn't silently drop every other mapping; errors carry their
    /// line's 1-based number, matching what a host's buffer gutter would
    /// show.
    pub fn load_from_text(&mut self, text: &str) -> Result<(), Vec<String>> {
        let mut parsed = Vec::new();
        let mut errors = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            match parse_table_line(line) {
                Ok(mapping) => parsed.push(mapping),
                Err(message) => errors.push(format!("line {}: {message}", i + 1)),
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        self.entries = parsed;
        Ok(())
    }

    /// Looks up `keys` (a candidate sequence pressed so far) against
    /// every mapping whose mode is `mode` or [`MapMode::Any`]. A single
    /// pressed key is the common case; a caller buffering a multi-key lhs
    /// (`gcc`) keeps extending `keys` while this returns
    /// [`Resolution::Pending`] and stops at [`Resolution::Matched`] or
    /// [`Resolution::None`].
    pub fn resolve(&self, mode: MapMode, keys: &[(Key, Modifiers)]) -> Resolution {
        if keys.is_empty() {
            return Resolution::None;
        }
        let mut pending = false;
        for mapping in &self.entries {
            if mapping.mode != mode && mapping.mode != MapMode::Any {
                continue;
            }
            if mapping.lhs == keys {
                return Resolution::Matched(mapping.rhs.clone());
            }
            if mapping.lhs.len() > keys.len() && mapping.lhs[..keys.len()] == *keys {
                pending = true;
            }
        }
        if pending {
            Resolution::Pending
        } else {
            Resolution::None
        }
    }
}

fn parse_table_line(line: &str) -> Result<Mapping, String> {
    let (mode_token, rest) = split_once_ws(line.trim());
    let mode = MapMode::from_letter(mode_token)
        .ok_or_else(|| format!("E475: Invalid argument: {mode_token}"))?;
    let (lhs_token, rhs_token) = split_once_ws(rest);
    if lhs_token.is_empty() {
        return Err("E474: Invalid argument: missing lhs".to_string());
    }
    if rhs_token.is_empty() {
        return Err("E474: Invalid argument: missing rhs".to_string());
    }
    Ok(Mapping {
        mode,
        lhs: parse_key_sequence(lhs_token),
        rhs: Rhs::parse(rhs_token),
    })
}

/// Splits `s` at its first whitespace run, trimming any further leading
/// whitespace off the remainder — `"n  K  :d"` -> `("n", "K  :d")`, not
/// `("n", " K  :d")`. The empty string when there is no whitespace at all.
fn split_once_ws(s: &str) -> (&str, &str) {
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, ""),
    }
}

/// Replays `rhs`'s keys straight through `keymap.handle_key`, one at a
/// time, doing nothing for an [`Rhs::Ex`] (a caller resolving one runs it
/// through the ex pipeline itself, exactly as if the user had typed it —
/// see the module doc). Never consults a [`MappingTable`]: this is the
/// one place a `Keys` rhs is interpreted, and it is the reason a mapping
/// can't recurse into a second one.
pub fn replay_keys(
    rhs: &Rhs,
    keymap: &mut dyn Keymap,
    doc: &mut Document,
    selections: &mut Selections,
) -> Vec<Effect> {
    match rhs {
        Rhs::Keys(keys) => keys
            .iter()
            .flat_map(|(key, mods)| keymap.handle_key(key.clone(), *mods, doc, selections))
            .collect(),
        Rhs::Ex(_) => Vec::new(),
    }
}

/// Parses vim-style key notation into `quadraui_text`'s key/modifier
/// pairs: `<...>` is a bracketed token, everything else is one literal
/// character per key. A bracketed token's content is split on `-`; every
/// segment but the last must name a modifier (`C`/`S`/`A`-or-`M`/`D`,
/// case-insensitive — Ctrl/Shift/Alt/cmd-or-super), and the last segment
/// names the key itself, either one of [`named_key`]'s short names or a
/// single literal character. A token this doesn't recognise (an unknown
/// name, more than one leftover character after its modifiers) is *not*
/// an error: it falls through to being read as ordinary text starting
/// with the literal `<`, so a lone stray `<` in, say, an ex rhs (`:s/<a/b/`)
/// doesn't fail to parse at all, just doesn't make a chord out of it.
pub fn parse_key_sequence(s: &str) -> Vec<(Key, Modifiers)> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(offset) = chars[i..].iter().position(|&c| c == '>') {
                let token: String = chars[i + 1..i + offset].iter().collect();
                if let Some(parsed) = parse_bracket_token(&token) {
                    out.push(parsed);
                    i += offset + 1;
                    continue;
                }
            }
        }
        out.push((Key::Char(chars[i]), Modifiers::default()));
        i += 1;
    }
    out
}

fn parse_bracket_token(token: &str) -> Option<(Key, Modifiers)> {
    let mut mods = Modifiers::default();
    let mut rest = token;
    loop {
        let mut split = rest.splitn(2, '-');
        let head = split.next().unwrap_or("");
        let Some(tail) = split.next() else {
            break;
        };
        match head.to_ascii_uppercase().as_str() {
            "C" => mods.ctrl = true,
            "S" => mods.shift = true,
            "A" | "M" => mods.alt = true,
            "D" => mods.cmd = true,
            _ => break,
        }
        rest = tail;
    }
    if let Some(named) = named_key(rest) {
        return Some((Key::Named(named), mods));
    }
    let mut remaining = rest.chars();
    let c = remaining.next()?;
    if remaining.next().is_some() {
        return None;
    }
    Some((Key::Char(c), mods))
}

/// The storage-format inverse of [`parse_key_sequence`].
pub fn format_key_sequence(keys: &[(Key, Modifiers)]) -> String {
    keys.iter()
        .map(|(key, mods)| format_one_key(key, mods))
        .collect()
}

fn format_one_key(key: &Key, mods: &Modifiers) -> String {
    let mut prefix = String::new();
    if mods.ctrl {
        prefix.push_str("C-");
    }
    if mods.alt {
        prefix.push_str("A-");
    }
    if mods.shift {
        prefix.push_str("S-");
    }
    if mods.cmd {
        prefix.push_str("D-");
    }
    match key {
        Key::Char(c) if prefix.is_empty() => c.to_string(),
        Key::Char(c) => format!("<{prefix}{c}>"),
        Key::Named(named) => format!("<{prefix}{}>", named_key_name(*named)),
        // `Key` is `#[non_exhaustive]`: a future named-key-like variant
        // this module doesn't know about yet has no notation to write.
        _ => format!("<{prefix}?>"),
    }
}

/// Case-insensitive short names for [`NamedKey`] — the set
/// [`parse_key_sequence`] (via [`parse_bracket_token`]) recognises inside
/// a `<...>` token. Shared with [`super::super::ex::builtins::normal`]'s
/// own `<Esc>`-notation replay, so `:norm` and a mapping's lhs/rhs use
/// exactly the same spelling.
fn named_key(token: &str) -> Option<NamedKey> {
    match token.to_ascii_lowercase().as_str() {
        "esc" | "escape" => Some(NamedKey::Escape),
        "cr" | "enter" | "return" => Some(NamedKey::Enter),
        "tab" => Some(NamedKey::Tab),
        "s-tab" | "backtab" => Some(NamedKey::BackTab),
        "bs" | "backspace" => Some(NamedKey::Backspace),
        "del" | "delete" => Some(NamedKey::Delete),
        "ins" | "insert" => Some(NamedKey::Insert),
        "home" => Some(NamedKey::Home),
        "end" => Some(NamedKey::End),
        "pageup" | "pgup" => Some(NamedKey::PageUp),
        "pagedown" | "pgdown" => Some(NamedKey::PageDown),
        "up" => Some(NamedKey::Up),
        "down" => Some(NamedKey::Down),
        "left" => Some(NamedKey::Left),
        "right" => Some(NamedKey::Right),
        "capslock" => Some(NamedKey::CapsLock),
        "numlock" => Some(NamedKey::NumLock),
        "scrolllock" => Some(NamedKey::ScrollLock),
        "menu" => Some(NamedKey::Menu),
        _ => {
            let lower = token.to_ascii_lowercase();
            let digits = lower.strip_prefix('f')?;
            digits.parse().ok().map(NamedKey::F)
        }
    }
}

/// The inverse of [`named_key`] — not every alias round-trips (`esc` and
/// `escape` both parse to [`NamedKey::Escape`]; this always writes `Esc`),
/// but every name this writes is one [`named_key`] reads back.
fn named_key_name(key: NamedKey) -> String {
    match key {
        NamedKey::Escape => "Esc".to_string(),
        NamedKey::Enter => "CR".to_string(),
        NamedKey::Tab => "Tab".to_string(),
        NamedKey::BackTab => "S-Tab".to_string(),
        NamedKey::Backspace => "BS".to_string(),
        NamedKey::Delete => "Del".to_string(),
        NamedKey::Insert => "Insert".to_string(),
        NamedKey::Home => "Home".to_string(),
        NamedKey::End => "End".to_string(),
        NamedKey::PageUp => "PageUp".to_string(),
        NamedKey::PageDown => "PageDown".to_string(),
        NamedKey::Up => "Up".to_string(),
        NamedKey::Down => "Down".to_string(),
        NamedKey::Left => "Left".to_string(),
        NamedKey::Right => "Right".to_string(),
        NamedKey::F(n) => format!("F{n}"),
        NamedKey::CapsLock => "CapsLock".to_string(),
        NamedKey::NumLock => "NumLock".to_string(),
        NamedKey::ScrollLock => "ScrollLock".to_string(),
        NamedKey::Menu => "Menu".to_string(),
        _ => "?".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;
    use crate::keymap::{VimHostContext, VimKeymap};

    #[test]
    fn add_and_get_round_trip_through_the_storage_format() {
        let mut table = MappingTable::new();
        table.add(MapMode::Normal, "K", ":d").unwrap();
        let mapping = table.get(MapMode::Normal, "K").unwrap();
        assert_eq!(mapping.format_line(), "n K :d");
    }

    #[test]
    fn redefining_a_mapping_replaces_rather_than_duplicates_it() {
        let mut table = MappingTable::new();
        table.add(MapMode::Normal, "K", ":d").unwrap();
        table.add(MapMode::Normal, "K", ":m0").unwrap();
        assert_eq!(table.lines(), vec!["n K :m0".to_string()]);
    }

    #[test]
    fn remove_errs_with_e31_when_nothing_is_mapped() {
        let mut table = MappingTable::new();
        assert_eq!(
            table.remove(MapMode::Normal, "K"),
            Err("E31: No such mapping".to_string())
        );
    }

    #[test]
    fn resolve_reports_pending_for_a_strict_prefix_of_a_longer_lhs() {
        let mut table = MappingTable::new();
        table.add(MapMode::Normal, "gcc", ":d").unwrap();
        let g = [(Key::Char('g'), Modifiers::default())];
        assert_eq!(table.resolve(MapMode::Normal, &g), Resolution::Pending);
        let gc = [
            (Key::Char('g'), Modifiers::default()),
            (Key::Char('c'), Modifiers::default()),
        ];
        assert_eq!(table.resolve(MapMode::Normal, &gc), Resolution::Pending);
        let gcc = [
            (Key::Char('g'), Modifiers::default()),
            (Key::Char('c'), Modifiers::default()),
            (Key::Char('c'), Modifiers::default()),
        ];
        assert_eq!(
            table.resolve(MapMode::Normal, &gcc),
            Resolution::Matched(Rhs::Ex("d".to_string()))
        );
    }

    #[test]
    fn an_any_mode_mapping_resolves_regardless_of_the_queried_mode() {
        let mut table = MappingTable::new();
        table.add(MapMode::Any, "<A-m>", ":Keymaps").unwrap();
        let keys = [(
            Key::Char('m'),
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        )];
        for mode in [MapMode::Normal, MapMode::Insert, MapMode::Command] {
            assert_eq!(
                table.resolve(mode, &keys),
                Resolution::Matched(Rhs::Ex("Keymaps".to_string()))
            );
        }
    }

    #[test]
    fn map_command_lists_queries_and_defines() {
        let mut table = MappingTable::new();
        assert_eq!(table.map_command("").unwrap(), Vec::new());

        assert_eq!(table.map_command("n K :d").unwrap(), Vec::new());
        assert_eq!(
            table.map_command("n K").unwrap(),
            vec![Effect::Message("n K :d".to_string())]
        );
        assert_eq!(
            table.map_command("").unwrap(),
            vec![Effect::Message("n K :d".to_string())]
        );
        assert_eq!(
            table.map_command("n L").unwrap(),
            vec![Effect::Message("E31: No such mapping".to_string())]
        );
    }

    #[test]
    fn unmap_command_removes_a_defined_mapping() {
        let mut table = MappingTable::new();
        table.map_command("n K :d").unwrap();
        assert_eq!(table.unmap_command("n K").unwrap(), Vec::new());
        assert!(table.get(MapMode::Normal, "K").is_none());
    }

    #[test]
    fn to_text_and_load_from_text_round_trip() {
        let mut table = MappingTable::new();
        table.add(MapMode::Normal, "K", ":d").unwrap();
        table.add(MapMode::Insert, "jk", "<Esc>").unwrap();
        let text = table.to_text();
        assert_eq!(text, "n K :d\ni jk <Esc>\n");

        let mut reloaded = MappingTable::new();
        reloaded.load_from_text(&text).unwrap();
        assert_eq!(reloaded.lines(), table.lines());
    }

    #[test]
    fn load_from_text_rejects_the_whole_buffer_on_one_bad_line() {
        let mut table = MappingTable::new();
        table.add(MapMode::Normal, "K", ":d").unwrap();
        let err = table
            .load_from_text("n K :d\nnot a valid line at all, no mode here\n")
            .unwrap_err();
        assert_eq!(err.len(), 1);
        assert!(err[0].starts_with("line 2:"), "{err:?}");
        // The table is unchanged -- a typo in an edited buffer doesn't
        // silently drop the good mapping that was already there.
        assert_eq!(table.lines(), vec!["n K :d".to_string()]);
    }

    #[test]
    fn a_keys_rhs_replays_literally_without_recursing_into_another_mapping() {
        // `n A` is vim's real "append at end of line" (enters Insert);
        // mapping `n B` to the literal key `A` must trigger *that*, never
        // whatever `n A` happens to be mapped to -- proving `replay_keys`
        // never consults the table again.
        let mut table = MappingTable::new();
        table.add(MapMode::Normal, "A", ":d").unwrap();
        table.add(MapMode::Normal, "B", "A").unwrap();

        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut selections = Selections::default();
        let mut vim = VimKeymap::new(VimHostContext::default());

        let Resolution::Matched(rhs) =
            table.resolve(MapMode::Normal, &[(Key::Char('B'), Modifiers::default())])
        else {
            panic!("expected B to resolve");
        };
        replay_keys(&rhs, &mut vim, &mut doc, &mut selections);

        assert_eq!(
            doc.text(),
            "hi",
            "real vim A enters Insert, it doesn't delete"
        );
        assert_eq!(vim.mode(), quadraui_vim::Mode::Insert);
    }

    #[test]
    fn parse_key_sequence_understands_modifiers_and_falls_back_on_unknown_tokens() {
        assert_eq!(
            parse_key_sequence("<C-r>"),
            vec![(
                Key::Char('r'),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                }
            )]
        );
        assert_eq!(
            parse_key_sequence("<A-S-Tab>"),
            vec![(
                Key::Named(NamedKey::Tab),
                Modifiers {
                    alt: true,
                    shift: true,
                    ..Modifiers::default()
                }
            )]
        );
        // Unknown bracket content isn't a parse error: it's read as plain
        // characters starting with the literal `<`.
        assert_eq!(
            parse_key_sequence("<Foo>"),
            vec![
                (Key::Char('<'), Modifiers::default()),
                (Key::Char('F'), Modifiers::default()),
                (Key::Char('o'), Modifiers::default()),
                (Key::Char('o'), Modifiers::default()),
                (Key::Char('>'), Modifiers::default()),
            ]
        );
    }

    #[test]
    fn format_key_sequence_is_the_inverse_of_parse_key_sequence() {
        for notation in ["K", "<C-r>", "<A-S-Tab>", "<Esc>", "gcc"] {
            let keys = parse_key_sequence(notation);
            assert_eq!(parse_key_sequence(&format_key_sequence(&keys)), keys);
        }
    }
}
