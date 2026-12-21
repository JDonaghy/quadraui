//! Physical-key identification for [`UiEvent::PhysicalKey`].
//!
//! A backend reports a hardware key position as a raw code; this module
//! maps it to the key's US-ANSI letter and builds the layout-independent
//! chord event. Pure data and logic, compiled on every build so its tests
//! run on every host — the backend only supplies the raw code and its own
//! modifier snapshot.

use crate::types::Modifiers;
use crate::UiEvent;

/// `kVK_ANSI_A..=kVK_ANSI_Z` from macOS `<Carbon/HIToolbox/Events.h>`,
/// indexed by `letter - 'a'`.
const MAC_ANSI_LETTER_KEYCODES: [u16; 26] = [
    0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, //
    0x2D, 0x1F, 0x23, 0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
];

/// Map a macOS hardware key code (`NSEvent.keyCode()`) to the letter at
/// that position in the **US-ANSI** layout — the key labelled `M` on a US
/// keyboard, not whatever is printed on the cap at that slot on the
/// keyboard in front of the user. `keyCode()` is a fixed hardware
/// position regardless of the active input source; layout and Option
/// composition (Option+M is `µ` on a US layout) only affect
/// `NSEvent.characters()`. On AZERTY, for example, this US-M position is
/// the key labelled `,`. Returns `None` for any code that isn't one of
/// the 26 US-ANSI letter positions.
pub fn mac_keycode_to_physical_letter(key_code: u16) -> Option<char> {
    let i = MAC_ANSI_LETTER_KEYCODES
        .iter()
        .position(|&c| c == key_code)?;
    Some((b'a' + i as u8) as char)
}

/// Build a [`UiEvent::PhysicalKey`] for a macOS `keyDown:` when Option is
/// held and `key_code` is one of the 26 US-ANSI letter positions (see
/// [`mac_keycode_to_physical_letter`]). `None` otherwise — in particular
/// when Option isn't held: the need this serves (a default
/// Option+`letter` chord that must survive every keyboard layout) is
/// Option-gated, and emitting it for every letter keystroke would
/// double-dispatch ordinary typing.
///
/// `modifiers` is the backend's full snapshot and is carried through
/// unchanged (Cmd/Ctrl/Shift may also be set), so a caller wanting an
/// exact chord — rejecting Cmd+Option+`letter`, say — checks it itself.
pub fn mac_option_letter_physical_key(
    key_code: u16,
    modifiers: Modifiers,
    repeat: bool,
) -> Option<UiEvent> {
    if !modifiers.alt {
        return None;
    }
    let letter = mac_keycode_to_physical_letter(key_code)?;
    Some(UiEvent::PhysicalKey {
        letter,
        modifiers,
        repeat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTION: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: true,
        cmd: false,
    };

    #[test]
    fn physical_letter_table_covers_all_26() {
        for c in 'a'..='z' {
            let code = (0u16..=0xFF)
                .find(|&code| mac_keycode_to_physical_letter(code) == Some(c))
                .unwrap_or_else(|| panic!("no keycode maps to '{c}'"));
            assert_eq!(mac_keycode_to_physical_letter(code), Some(c));
        }
    }

    #[test]
    fn physical_letter_table_matches_known_kvk_ansi_codes() {
        // Pinning entries against `kVK_ANSI_*` catches a complete but
        // misordered table, which the coverage check above wouldn't.
        assert_eq!(mac_keycode_to_physical_letter(0x00), Some('a'));
        assert_eq!(mac_keycode_to_physical_letter(0x06), Some('z'));
        assert_eq!(mac_keycode_to_physical_letter(0x0C), Some('q'));
        assert_eq!(mac_keycode_to_physical_letter(0x2E), Some('m'));
    }

    #[test]
    fn physical_letter_unknown_code_is_none() {
        // Tab's keycode (0x30) is not one of the 26 letter positions.
        assert_eq!(mac_keycode_to_physical_letter(0x30), None);
    }

    #[test]
    fn option_letter_matches_by_keycode_regardless_of_composed_character() {
        // Option+M's keycode (0x2E) is layout-independent even though the
        // composed glyph differs per layout; no character input is needed.
        match mac_option_letter_physical_key(0x2E, OPTION, false) {
            Some(UiEvent::PhysicalKey {
                letter, modifiers, ..
            }) => {
                assert_eq!(letter, 'm');
                assert!(modifiers.alt);
            }
            other => panic!("expected PhysicalKey, got {other:?}"),
        }
    }

    #[test]
    fn option_letter_requires_option_modifier() {
        assert_eq!(
            mac_option_letter_physical_key(0x2E, Modifiers::default(), false),
            None
        );
    }

    #[test]
    fn option_letter_none_for_non_letter_code() {
        assert_eq!(mac_option_letter_physical_key(0x30, OPTION, false), None);
    }

    #[test]
    fn option_letter_reports_extra_modifiers_for_caller_to_check() {
        let mods = Modifiers {
            shift: true,
            ..OPTION
        };
        match mac_option_letter_physical_key(0x2E, mods, false) {
            Some(UiEvent::PhysicalKey { modifiers, .. }) => {
                assert!(modifiers.alt);
                assert!(modifiers.shift);
            }
            other => panic!("expected PhysicalKey, got {other:?}"),
        }
    }

    #[test]
    fn option_letter_repeat_flag_passes_through() {
        match mac_option_letter_physical_key(0x2E, OPTION, true) {
            Some(UiEvent::PhysicalKey { repeat, .. }) => assert!(repeat),
            other => panic!("expected PhysicalKey, got {other:?}"),
        }
    }
}
