//! The same `<Name>`-bracketed key notation `tests/corpus/README.md`
//! documents for the vendored conformance fixtures (and
//! `tests/conformance.rs`'s own `parse_keys`), kept separate here because
//! this tool's two sides parse it into two different `Key` types: this
//! module's [`parse_keys`] builds `quadraui::prelude::Key`/`Modifiers`
//! for driving [`quadraui::app::EditorWidget`] directly, while
//! `nvim_compare.py`'s `tokenize_keys` re-splits the same string into
//! `nvim_input`-ready tokens for the real Neovim side. Keeping one
//! grammar between the two is what makes a generated case comparable at
//! all — see that module's own docstring for the two named oracle traps
//! this tool exists to avoid.
//!
//! A case this tool generates itself only ever uses the vocabulary below
//! (a subset of the full corpus notation): plain characters, `<Esc>`,
//! `<CR>`, `<BS>`, `<Tab>`, `<Del>`, the four arrows, `<Home>`/`<End>`,
//! and `<C-x>` Ctrl-chords. A hand-written case fed to `vimfuzz run`
//! directly may use the same vocabulary; anything else returns `None`
//! from [`parse_keys`] and the case is skipped rather than silently
//! misread.

use quadraui::prelude::{Key, Modifiers, NamedKey};

/// Parses `keys` into the key presses [`quadraui::app::EditorWidget::update`]
/// would see, or `None` if it names something outside this tool's
/// notation (see the module doc).
pub fn parse_keys(keys: &str) -> Option<Vec<(Key, Modifiers)>> {
    let mut out = Vec::new();
    let mut chars = keys.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            out.push((Key::Char(c), Modifiers::default()));
            continue;
        }
        let rest: String = chars.clone().collect();
        let starts_name = chars.peek().is_some_and(|c| c.is_ascii_uppercase());
        if !starts_name || !rest.contains('>') {
            out.push((Key::Char('<'), Modifiers::default()));
            continue;
        }
        let name: String = chars.by_ref().take_while(|&c2| c2 != '>').collect();
        out.push(parse_named_key(&name)?);
    }
    Some(out)
}

fn ctrl_mods() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

fn parse_named_key(name: &str) -> Option<(Key, Modifiers)> {
    if let Some(chord) = name.strip_prefix("C-") {
        return match chord {
            "[" => Some((Key::Named(NamedKey::Escape), Modifiers::default())),
            _ => {
                let mut cs = chord.chars();
                let c = cs.next()?;
                cs.next().is_none().then(|| (Key::Char(c), ctrl_mods()))
            }
        };
    }
    let named = match name {
        "Esc" | "Escape" => NamedKey::Escape,
        "CR" | "Enter" | "Return" => NamedKey::Enter,
        "BS" => NamedKey::Backspace,
        "Tab" => NamedKey::Tab,
        "Del" | "Delete" => NamedKey::Delete,
        "Up" => NamedKey::Up,
        "Down" => NamedKey::Down,
        "Left" => NamedKey::Left,
        "Right" => NamedKey::Right,
        "Home" => NamedKey::Home,
        "End" => NamedKey::End,
        _ => return None,
    };
    Some((Key::Named(named), Modifiers::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(k: Key) -> (Key, Modifiers) {
        (k, Modifiers::default())
    }

    #[test]
    fn literal_chars_pass_through() {
        assert_eq!(
            parse_keys("dw"),
            Some(vec![plain(Key::Char('d')), plain(Key::Char('w'))])
        );
    }

    #[test]
    fn a_bare_less_than_is_literal() {
        assert_eq!(
            parse_keys("<<"),
            Some(vec![plain(Key::Char('<')), plain(Key::Char('<'))])
        );
    }

    #[test]
    fn named_keys_and_ctrl_chords() {
        assert_eq!(
            parse_keys("<Esc>"),
            Some(vec![plain(Key::Named(NamedKey::Escape))])
        );
        assert_eq!(
            parse_keys("<C-w>"),
            Some(vec![(Key::Char('w'), ctrl_mods())])
        );
        assert_eq!(
            parse_keys("<C-[>"),
            Some(vec![plain(Key::Named(NamedKey::Escape))])
        );
    }

    #[test]
    fn an_unknown_name_is_unsupported() {
        assert_eq!(parse_keys("<Bogus>"), None);
    }
}
