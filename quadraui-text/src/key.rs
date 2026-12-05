//! Key input, independent of any UI toolkit.
//!
//! This crate defines its own `Key`/`NamedKey`/`Modifiers` rather than
//! depending on `quadraui`'s own [`quadraui::Key`] unconditionally: a
//! headless consumer of this crate (a vim engine under test, a VS Code
//! keymap running outside quadraui) must not pull in the whole UI toolkit
//! just to name a keystroke. The `quadraui` feature adds `From` impls
//! between the two so a quadraui-hosted editor converts once at its input
//! boundary instead of carrying two incompatible key types through its own
//! logic.

/// Keyboard key identity: a printable character or a named non-printable.
///
/// `#[non_exhaustive]`: a consumer's `match` needs a wildcard arm, so a
/// future named key doesn't break every downstream match.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Key {
    /// Printable character, after keyboard layout resolution.
    Char(char),
    /// Named non-printable key.
    Named(NamedKey),
}

/// Non-printable keyboard keys with a stable cross-platform name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NamedKey {
    Escape,
    Tab,
    BackTab,
    Enter,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// Function key 1-24 (or higher — not range-checked here).
    F(u8),
    CapsLock,
    NumLock,
    ScrollLock,
    Menu,
}

/// Modifier keys held alongside a [`Key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Command key on macOS; Windows key elsewhere.
    pub cmd: bool,
}

#[cfg(feature = "quadraui")]
mod quadraui_interop {
    use super::{Key, Modifiers, NamedKey};

    impl From<quadraui::Key> for Key {
        fn from(key: quadraui::Key) -> Self {
            match key {
                quadraui::Key::Char(c) => Key::Char(c),
                quadraui::Key::Named(named) => Key::Named(named.into()),
                // quadraui::Key is #[non_exhaustive]; a future variant maps
                // to the closest named key rather than panicking.
                _ => Key::Named(NamedKey::Menu),
            }
        }
    }

    impl From<Key> for quadraui::Key {
        fn from(key: Key) -> Self {
            match key {
                Key::Char(c) => quadraui::Key::Char(c),
                Key::Named(named) => quadraui::Key::Named(named.into()),
            }
        }
    }

    impl From<quadraui::NamedKey> for NamedKey {
        fn from(named: quadraui::NamedKey) -> Self {
            match named {
                quadraui::NamedKey::Escape => NamedKey::Escape,
                quadraui::NamedKey::Tab => NamedKey::Tab,
                quadraui::NamedKey::BackTab => NamedKey::BackTab,
                quadraui::NamedKey::Enter => NamedKey::Enter,
                quadraui::NamedKey::Backspace => NamedKey::Backspace,
                quadraui::NamedKey::Delete => NamedKey::Delete,
                quadraui::NamedKey::Insert => NamedKey::Insert,
                quadraui::NamedKey::Home => NamedKey::Home,
                quadraui::NamedKey::End => NamedKey::End,
                quadraui::NamedKey::PageUp => NamedKey::PageUp,
                quadraui::NamedKey::PageDown => NamedKey::PageDown,
                quadraui::NamedKey::Up => NamedKey::Up,
                quadraui::NamedKey::Down => NamedKey::Down,
                quadraui::NamedKey::Left => NamedKey::Left,
                quadraui::NamedKey::Right => NamedKey::Right,
                quadraui::NamedKey::F(n) => NamedKey::F(n),
                quadraui::NamedKey::CapsLock => NamedKey::CapsLock,
                quadraui::NamedKey::NumLock => NamedKey::NumLock,
                quadraui::NamedKey::ScrollLock => NamedKey::ScrollLock,
                quadraui::NamedKey::Menu => NamedKey::Menu,
            }
        }
    }

    impl From<NamedKey> for quadraui::NamedKey {
        fn from(named: NamedKey) -> Self {
            match named {
                NamedKey::Escape => quadraui::NamedKey::Escape,
                NamedKey::Tab => quadraui::NamedKey::Tab,
                NamedKey::BackTab => quadraui::NamedKey::BackTab,
                NamedKey::Enter => quadraui::NamedKey::Enter,
                NamedKey::Backspace => quadraui::NamedKey::Backspace,
                NamedKey::Delete => quadraui::NamedKey::Delete,
                NamedKey::Insert => quadraui::NamedKey::Insert,
                NamedKey::Home => quadraui::NamedKey::Home,
                NamedKey::End => quadraui::NamedKey::End,
                NamedKey::PageUp => quadraui::NamedKey::PageUp,
                NamedKey::PageDown => quadraui::NamedKey::PageDown,
                NamedKey::Up => quadraui::NamedKey::Up,
                NamedKey::Down => quadraui::NamedKey::Down,
                NamedKey::Left => quadraui::NamedKey::Left,
                NamedKey::Right => quadraui::NamedKey::Right,
                NamedKey::F(n) => quadraui::NamedKey::F(n),
                NamedKey::CapsLock => quadraui::NamedKey::CapsLock,
                NamedKey::NumLock => quadraui::NamedKey::NumLock,
                NamedKey::ScrollLock => quadraui::NamedKey::ScrollLock,
                NamedKey::Menu => quadraui::NamedKey::Menu,
            }
        }
    }

    impl From<quadraui::Modifiers> for Modifiers {
        fn from(m: quadraui::Modifiers) -> Self {
            Self {
                shift: m.shift,
                ctrl: m.ctrl,
                alt: m.alt,
                cmd: m.cmd,
            }
        }
    }

    impl From<Modifiers> for quadraui::Modifiers {
        fn from(m: Modifiers) -> Self {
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
        fn key_round_trips_through_quadraui() {
            let key = Key::Char('x');
            let round_tripped: Key = quadraui::Key::from(key.clone()).into();
            assert_eq!(key, round_tripped);

            let named = Key::Named(NamedKey::Enter);
            let round_tripped: Key = quadraui::Key::from(named.clone()).into();
            assert_eq!(named, round_tripped);
        }

        #[test]
        fn modifiers_round_trip_through_quadraui() {
            let mods = Modifiers {
                shift: true,
                ctrl: false,
                alt: true,
                cmd: false,
            };
            let round_tripped: Modifiers = quadraui::Modifiers::from(mods).into();
            assert_eq!(mods, round_tripped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_default_is_none_held() {
        let m = Modifiers::default();
        assert!(!m.shift && !m.ctrl && !m.alt && !m.cmd);
    }
}
