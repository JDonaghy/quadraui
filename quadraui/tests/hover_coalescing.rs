//! Issue: macOS native hover highlight lagging the pointer.
//!
//! A burst of `mouseMoved:`/`mouseDragged:` events delivered between two
//! paints must collapse to exactly one `AppLogic::handle` dispatch and
//! one repaint, carrying the final pointer position — not one dispatch
//! per raw move. [`MacDriver::note_mouse_moved`]/
//! [`MacDriver::flush_pending_mouse_move`] exercise the same
//! [`quadraui::macos::testing`]-internal `MouseMoveCoalescer` the live
//! `QuadraView` responder (`mouseMoved:`/`mouseDragged:` → `drawRect:`)
//! uses, so this is the exact "note many, dispatch once" contract
//! production hover coalescing relies on — see that type's doc in
//! `quadraui/src/macos/events.rs`.
#![cfg(all(feature = "macos", target_os = "macos"))]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use quadraui::macos::testing::MacDriver;
use quadraui::{AppLogic, Backend, Point, Reaction, UiEvent};

/// Counts `AppLogic::handle`/`render` calls and remembers the last
/// `MouseMoved` position `handle` saw, so a test can assert both "how
/// many times did the pipeline actually run" and "did it run with the
/// right, final data" without reaching into driver/backend internals.
#[derive(Default, Clone)]
struct Counters {
    dispatch_calls: Rc<Cell<usize>>,
    render_calls: Rc<Cell<usize>>,
    last_move: Rc<RefCell<Option<Point>>>,
}

struct CountingApp {
    counters: Counters,
}

impl AppLogic for CountingApp {
    type AreaId = ();

    fn render(&self, _backend: &mut dyn Backend, _area: ()) {
        self.counters
            .render_calls
            .set(self.counters.render_calls.get() + 1);
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        self.counters
            .dispatch_calls
            .set(self.counters.dispatch_calls.get() + 1);
        if let UiEvent::MouseMoved { position, .. } = event {
            *self.counters.last_move.borrow_mut() = Some(position);
        }
        Reaction::Redraw
    }
}

/// A burst of 100 noted moves between two flushes dispatches exactly
/// once, repaints exactly once, and the one dispatch carries the final
/// noted position — not an earlier, now-stale one.
#[test]
fn a_hundred_noted_moves_dispatch_and_repaint_exactly_once() {
    let counters = Counters::default();
    let mut driver = MacDriver::new(
        CountingApp {
            counters: counters.clone(),
        },
        100,
        100,
    );

    // `MacDriver::new` already ran `setup` + one paint; count from here.
    let dispatch_before = counters.dispatch_calls.get();
    let render_before = counters.render_calls.get();

    for i in 0..100 {
        driver.note_mouse_moved(10.0 + i as f32 * 0.4, 20.0 + i as f32 * 0.2);
    }
    let reaction = driver.flush_pending_mouse_move();

    assert_eq!(reaction, Reaction::Redraw);
    assert_eq!(
        counters.dispatch_calls.get() - dispatch_before,
        1,
        "100 noted moves must collapse into exactly one AppLogic::handle dispatch"
    );
    assert_eq!(
        counters.render_calls.get() - render_before,
        1,
        "the one dispatch must trigger exactly one repaint"
    );
    let last = counters
        .last_move
        .borrow()
        .expect("the flushed dispatch must carry a MouseMoved position");
    let expected_x = 10.0 + 99.0 * 0.4;
    let expected_y = 20.0 + 99.0 * 0.2;
    assert!(
        (last.x - expected_x).abs() < f32::EPSILON && (last.y - expected_y).abs() < f32::EPSILON,
        "the dispatched move must carry the *last* noted position ({expected_x}, {expected_y}), got ({}, {})",
        last.x,
        last.y
    );
}

/// Flushing with nothing noted since the last flush is a no-op: no
/// dispatch, no repaint.
#[test]
fn flushing_with_nothing_pending_is_a_no_op() {
    let counters = Counters::default();
    let mut driver = MacDriver::new(
        CountingApp {
            counters: counters.clone(),
        },
        100,
        100,
    );

    let dispatch_before = counters.dispatch_calls.get();
    let render_before = counters.render_calls.get();

    let reaction = driver.flush_pending_mouse_move();

    assert_eq!(reaction, Reaction::Continue);
    assert_eq!(counters.dispatch_calls.get(), dispatch_before);
    assert_eq!(counters.render_calls.get(), render_before);
}

/// A second flush right after one that already drained the pending move
/// is itself a no-op — the coalescer doesn't replay the same position
/// twice.
#[test]
fn flushing_twice_in_a_row_dispatches_only_once() {
    let counters = Counters::default();
    let mut driver = MacDriver::new(
        CountingApp {
            counters: counters.clone(),
        },
        100,
        100,
    );

    driver.note_mouse_moved(5.0, 6.0);
    let dispatch_before = counters.dispatch_calls.get();

    let first = driver.flush_pending_mouse_move();
    let second = driver.flush_pending_mouse_move();

    assert_eq!(first, Reaction::Redraw);
    assert_eq!(
        second,
        Reaction::Continue,
        "nothing new was noted before the second flush"
    );
    assert_eq!(counters.dispatch_calls.get() - dispatch_before, 1);
}
