// ─────────────────────────────────────────────────────────────────────
// Pointer-move coalescing between paints
// ─────────────────────────────────────────────────────────────────────
//
// A native run loop can deliver many pointer-move callbacks between two
// paints (AppKit dispatches every queued `mouseMoved:`/`mouseDragged:` as
// soon as it is dequeued). Running the full dispatch pipeline (hit-test,
// `AppLogic::handle`) for each one does work the next move in the same
// batch discards, and competes with the paint for the CPU, so a hover
// highlight trails the pointer. A runner instead notes each move into a
// [`MouseMoveCoalescer`] and drains it once, right before painting (and
// before dispatching any other event, so a click sees the latest pointer).
//
// Gated (in `platform/mod.rs`) on the adopting backend (`macos`) plus
// `test`, so the type and its tests also build and run on non-macOS hosts.

use std::cell::Cell;

use crate::event::{ButtonMask, MouseButton, UiEvent};

/// Holds the latest not-yet-dispatched pointer move. [`Self::note`]
/// overwrites it; [`Self::take_pending`] hands it back exactly once.
/// Both take `&self` and hold no borrow, so dispatching a drained move can
/// safely re-enter [`Self::note`] (a nested modal loop delivering moves).
#[derive(Debug, Default)]
pub(crate) struct MouseMoveCoalescer {
    pending: Cell<Option<(f64, f64, ButtonMask)>>,
}

impl MouseMoveCoalescer {
    /// Records a move at `(x, y)` with `held` pressed (`None` for a plain
    /// hover), discarding whatever move was pending before it.
    pub(crate) fn note(&self, x: f64, y: f64, held: Option<MouseButton>) {
        let buttons = ButtonMask {
            left: matches!(held, Some(MouseButton::Left)),
            right: matches!(held, Some(MouseButton::Right)),
            middle: matches!(held, Some(MouseButton::Middle)),
        };
        self.pending.set(Some((x, y, buttons)));
    }

    /// The latest noted move as a [`UiEvent::MouseMoved`], clearing it;
    /// `None` when nothing was noted since the last take.
    pub(crate) fn take_pending(&self) -> Option<UiEvent> {
        let (x, y, buttons) = self.pending.take()?;
        Some(crate::event::mouse_moved(x as f32, y as f32, buttons))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::mouse_moved;

    #[test]
    fn starts_with_nothing_pending() {
        assert!(MouseMoveCoalescer::default().take_pending().is_none());
    }

    #[test]
    fn drains_once_then_reports_empty() {
        let c = MouseMoveCoalescer::default();
        c.note(10.0, 20.0, None);
        assert_eq!(
            c.take_pending(),
            Some(mouse_moved(10.0, 20.0, ButtonMask::default()))
        );
        assert!(c.take_pending().is_none(), "a second take is a no-op");
    }

    #[test]
    fn collapses_a_burst_to_the_latest_position() {
        let c = MouseMoveCoalescer::default();
        for i in 0..100 {
            c.note(i as f64, (i * 2) as f64, None);
        }
        assert_eq!(
            c.take_pending(),
            Some(mouse_moved(99.0, 198.0, ButtonMask::default()))
        );
    }

    #[test]
    fn maps_the_held_button_to_its_mask() {
        let c = MouseMoveCoalescer::default();
        for (held, mask) in [
            (
                MouseButton::Left,
                ButtonMask {
                    left: true,
                    ..Default::default()
                },
            ),
            (
                MouseButton::Right,
                ButtonMask {
                    right: true,
                    ..Default::default()
                },
            ),
            (
                MouseButton::Middle,
                ButtonMask {
                    middle: true,
                    ..Default::default()
                },
            ),
        ] {
            c.note(1.0, 2.0, Some(held));
            assert_eq!(c.take_pending(), Some(mouse_moved(1.0, 2.0, mask)));
        }
    }
}
