//! Issue: macOS native hover highlight lagging the pointer.
//!
//! A burst of `mouseMoved:`/`mouseDragged:` events delivered between two
//! paints must collapse to exactly one `AppLogic::handle` dispatch and
//! one repaint, carrying the final pointer position — not one dispatch
//! per raw move. [`MacDriver::mouse_move_burst`] runs the burst through
//! the same `MouseMoveCoalescer` the live `QuadraView` responder
//! (`mouseMoved:`/`mouseDragged:` → `drawRect:`) uses — see that type's
//! doc in `quadraui/src/platform/pointer_coalesce.rs`.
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

    let burst: Vec<(f32, f32)> = (0..100)
        .map(|i| (10.0 + i as f32 * 0.4, 20.0 + i as f32 * 0.2))
        .collect();
    let reaction = driver.mouse_move_burst(&burst);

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

/// An empty burst is a no-op: no dispatch, no repaint.
#[test]
fn an_empty_burst_is_a_no_op() {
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

    let reaction = driver.mouse_move_burst(&[]);

    assert_eq!(reaction, Reaction::Continue);
    assert_eq!(counters.dispatch_calls.get(), dispatch_before);
    assert_eq!(counters.render_calls.get(), render_before);
}

/// Two consecutive bursts dispatch once each, and the second carries its
/// own last position rather than replaying the first burst's.
#[test]
fn consecutive_bursts_dispatch_once_each() {
    let counters = Counters::default();
    let mut driver = MacDriver::new(
        CountingApp {
            counters: counters.clone(),
        },
        100,
        100,
    );
    let dispatch_before = counters.dispatch_calls.get();

    assert_eq!(
        driver.mouse_move_burst(&[(1.0, 2.0), (5.0, 6.0)]),
        Reaction::Redraw
    );
    assert_eq!(driver.mouse_move_burst(&[(7.0, 8.0)]), Reaction::Redraw);

    assert_eq!(counters.dispatch_calls.get() - dispatch_before, 2);
    assert_eq!(*counters.last_move.borrow(), Some(Point::new(7.0, 8.0)));
}
