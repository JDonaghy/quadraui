//! `From` conversions between [`crate::Key`]/[`crate::NamedKey`]/
//! [`crate::Modifiers`] and `quadraui-text`'s own key types, which the
//! editor document model's keymaps take. They live here rather than in
//! `quadraui-text` because this crate depends on that one, not the other
//! way round.

use crate::event::{Key, NamedKey};
use crate::types::Modifiers;
use quadraui_text::{Key as TextKey, Modifiers as TextModifiers, NamedKey as TextNamedKey};

impl From<Key> for TextKey {
    fn from(key: Key) -> Self {
        match key {
            Key::Char(c) => TextKey::Char(c),
            Key::Named(named) => TextKey::Named(named.into()),
        }
    }
}

impl From<TextKey> for Key {
    fn from(key: TextKey) -> Self {
        match key {
            TextKey::Char(c) => Key::Char(c),
            TextKey::Named(named) => Key::Named(named.into()),
            // `quadraui_text::Key` is `#[non_exhaustive]`; a future
            // variant maps to the closest named key rather than panicking.
            _ => Key::Named(NamedKey::Menu),
        }
    }
}

impl From<NamedKey> for TextNamedKey {
    fn from(named: NamedKey) -> Self {
        match named {
            NamedKey::Escape => TextNamedKey::Escape,
            NamedKey::Tab => TextNamedKey::Tab,
            NamedKey::BackTab => TextNamedKey::BackTab,
            NamedKey::Enter => TextNamedKey::Enter,
            NamedKey::Backspace => TextNamedKey::Backspace,
            NamedKey::Delete => TextNamedKey::Delete,
            NamedKey::Insert => TextNamedKey::Insert,
            NamedKey::Home => TextNamedKey::Home,
            NamedKey::End => TextNamedKey::End,
            NamedKey::PageUp => TextNamedKey::PageUp,
            NamedKey::PageDown => TextNamedKey::PageDown,
            NamedKey::Up => TextNamedKey::Up,
            NamedKey::Down => TextNamedKey::Down,
            NamedKey::Left => TextNamedKey::Left,
            NamedKey::Right => TextNamedKey::Right,
            NamedKey::F(n) => TextNamedKey::F(n),
            NamedKey::CapsLock => TextNamedKey::CapsLock,
            NamedKey::NumLock => TextNamedKey::NumLock,
            NamedKey::ScrollLock => TextNamedKey::ScrollLock,
            NamedKey::Menu => TextNamedKey::Menu,
        }
    }
}

impl From<TextNamedKey> for NamedKey {
    fn from(named: TextNamedKey) -> Self {
        match named {
            TextNamedKey::Escape => NamedKey::Escape,
            TextNamedKey::Tab => NamedKey::Tab,
            TextNamedKey::BackTab => NamedKey::BackTab,
            TextNamedKey::Enter => NamedKey::Enter,
            TextNamedKey::Backspace => NamedKey::Backspace,
            TextNamedKey::Delete => NamedKey::Delete,
            TextNamedKey::Insert => NamedKey::Insert,
            TextNamedKey::Home => NamedKey::Home,
            TextNamedKey::End => NamedKey::End,
            TextNamedKey::PageUp => NamedKey::PageUp,
            TextNamedKey::PageDown => NamedKey::PageDown,
            TextNamedKey::Up => NamedKey::Up,
            TextNamedKey::Down => NamedKey::Down,
            TextNamedKey::Left => NamedKey::Left,
            TextNamedKey::Right => NamedKey::Right,
            TextNamedKey::F(n) => NamedKey::F(n),
            TextNamedKey::CapsLock => NamedKey::CapsLock,
            TextNamedKey::NumLock => NamedKey::NumLock,
            TextNamedKey::ScrollLock => NamedKey::ScrollLock,
            TextNamedKey::Menu => NamedKey::Menu,
            _ => NamedKey::Menu,
        }
    }
}

impl From<Modifiers> for TextModifiers {
    fn from(m: Modifiers) -> Self {
        Self::NONE
            .with_shift(m.shift)
            .with_ctrl(m.ctrl)
            .with_alt(m.alt)
            .with_cmd(m.cmd)
    }
}

impl From<TextModifiers> for Modifiers {
    fn from(m: TextModifiers) -> Self {
        Self {
            shift: m.shift,
            ctrl: m.ctrl,
            alt: m.alt,
            cmd: m.cmd,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_round_trips_through_quadraui_text() {
        for key in [Key::Char('x'), Key::Named(NamedKey::Enter)] {
            let round_tripped: Key = TextKey::from(key.clone()).into();
            assert_eq!(key, round_tripped);
        }
    }

    #[test]
    fn modifiers_round_trip_through_quadraui_text() {
        let mods = Modifiers {
            shift: true,
            alt: true,
            ..Modifiers::default()
        };
        let round_tripped: Modifiers = TextModifiers::from(mods).into();
        assert_eq!(mods, round_tripped);
    }
}
