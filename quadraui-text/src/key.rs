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
///
/// `#[non_exhaustive]`: a new modifier (`hyper`, `meta`, …) is a new field
/// here, not a breaking change, so a consumer outside this crate builds a
/// value through [`Modifiers::NONE`]/[`Modifiers::SHIFT`]/[`Modifiers::CTRL`]/
/// [`Modifiers::ALT`]/[`Modifiers::CMD`], `|` between them, and the
/// `with_*` builders, rather than a struct literal. The fields stay `pub`
/// for reading (and writing on an existing value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Command key on macOS; Windows key elsewhere.
    pub cmd: bool,
}

impl Modifiers {
    /// No modifier held — the same value as [`Modifiers::default`].
    pub const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        cmd: false,
    };
    /// Shift alone.
    pub const SHIFT: Modifiers = Modifiers::NONE.with_shift(true);
    /// Ctrl alone.
    pub const CTRL: Modifiers = Modifiers::NONE.with_ctrl(true);
    /// Alt alone.
    pub const ALT: Modifiers = Modifiers::NONE.with_alt(true);
    /// Cmd (macOS Command / Windows key) alone.
    pub const CMD: Modifiers = Modifiers::NONE.with_cmd(true);

    /// `self` with Shift set to `on`.
    pub const fn with_shift(mut self, on: bool) -> Self {
        self.shift = on;
        self
    }

    /// `self` with Ctrl set to `on`.
    pub const fn with_ctrl(mut self, on: bool) -> Self {
        self.ctrl = on;
        self
    }

    /// `self` with Alt set to `on`.
    pub const fn with_alt(mut self, on: bool) -> Self {
        self.alt = on;
        self
    }

    /// `self` with Cmd set to `on`.
    pub const fn with_cmd(mut self, on: bool) -> Self {
        self.cmd = on;
        self
    }

    /// Every modifier held in either `self` or `other`.
    pub const fn union(self, other: Modifiers) -> Self {
        Modifiers {
            shift: self.shift || other.shift,
            ctrl: self.ctrl || other.ctrl,
            alt: self.alt || other.alt,
            cmd: self.cmd || other.cmd,
        }
    }

    /// Whether no modifier is held.
    pub const fn is_empty(self) -> bool {
        !(self.shift || self.ctrl || self.alt || self.cmd)
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Modifiers;

    /// [`Modifiers::union`].
    fn bitor(self, rhs: Modifiers) -> Modifiers {
        self.union(rhs)
    }
}

impl std::ops::BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, rhs: Modifiers) {
        *self = self.union(rhs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_default_is_none_held() {
        let m = Modifiers::default();
        assert!(!m.shift && !m.ctrl && !m.alt && !m.cmd);
        assert_eq!(m, Modifiers::NONE);
        assert!(m.is_empty());
    }

    #[test]
    fn modifier_constants_and_builders_compose() {
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        assert!(ctrl_shift.ctrl && ctrl_shift.shift && !ctrl_shift.alt && !ctrl_shift.cmd);
        assert_eq!(ctrl_shift, Modifiers::NONE.with_ctrl(true).with_shift(true));
        assert_eq!(ctrl_shift.with_shift(false), Modifiers::CTRL);
        let mut m = Modifiers::ALT;
        m |= Modifiers::CMD;
        assert!(m.alt && m.cmd && !m.is_empty());
    }
}
