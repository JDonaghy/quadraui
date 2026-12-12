//! Key input, independent of any UI toolkit.
//!
//! This crate defines its own `Key`/`NamedKey`/`Modifiers` rather than
//! depending on `quadraui`'s own `Key`: a headless consumer of this crate
//! (a vim engine under test, a VS Code keymap running outside quadraui)
//! must not pull in the whole UI toolkit just to name a keystroke, and
//! `quadraui` itself depends on this crate. `quadraui` carries the `From`
//! impls between the two, so a quadraui-hosted editor converts once at its
//! input boundary.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_default_is_none_held() {
        let m = Modifiers::default();
        assert!(!m.shift && !m.ctrl && !m.alt && !m.cmd);
    }
}
