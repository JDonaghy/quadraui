//! Black-box check that [`quadraui::gtk::RunConfig::with_initial_size`]
//! opens a real GTK window at the requested size.
//!
//! Builds a [`GtkRunner`] (a real `gtk4::Application` + `ApplicationWindow`)
//! and pumps its main loop until the app receives the
//! [`UiEvent::WindowResized`] the runner sends once the window's
//! `DrawingArea` is allocated, then asserts that event, the viewport the
//! app last rendered into, and the viewport `setup` was handed before the
//! first allocation all carry the size the config asked for.
//!
//! Needs a reachable display (`DISPLAY`/`WAYLAND_DISPLAY`, e.g. under
//! `xvfb-run`); with none, the test reports that it skipped and passes,
//! since there is no window to measure.
#![cfg(feature = "gtk")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use quadraui::gtk::{GtkRunner, RunConfig, StepOutcome};
use quadraui::{AppLogic, Backend, Reaction, UiEvent, Viewport};

/// Records the viewport `setup` was handed, the latest one `render`
/// painted into, and the latest `WindowResized` the app received.
#[derive(Default, Clone, Copy)]
struct Seen {
    setup: Option<Viewport>,
    render: Option<Viewport>,
    resized: Option<Viewport>,
}

struct SizeProbe {
    seen: Rc<RefCell<Seen>>,
}

impl AppLogic for SizeProbe {
    type AreaId = ();

    fn setup(&mut self, backend: &mut dyn Backend) {
        self.seen.borrow_mut().setup = Some(backend.viewport());
    }

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        self.seen.borrow_mut().render = Some(backend.viewport());
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::WindowResized { viewport } = event {
            self.seen.borrow_mut().resized = Some(viewport);
        }
        Reaction::Continue
    }
}

/// Opens a window with `config`, pumps it until the app has received a
/// `WindowResized` (or a deadline passes), and returns what the app saw.
fn open_and_measure(config: RunConfig) -> Seen {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut runner = GtkRunner::new_with(SizeProbe { seen: seen.clone() }, config);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if runner.pump(Duration::from_millis(20)) == StepOutcome::Exited {
            break;
        }
        if seen.borrow().resized.is_some() {
            break;
        }
    }
    runner.request_exit();
    let _ = runner.pump(Duration::from_millis(20));
    let seen = *seen.borrow();
    seen
}

#[test]
fn window_opens_at_the_configured_initial_size() {
    if !quadraui::gtk::display_available() {
        eprintln!("skipping: no display (set DISPLAY or run under xvfb-run)");
        return;
    }

    let config = RunConfig::new("io.github.jdonaghy.quadraui.initialsize", "initial size")
        .with_single_instance(false)
        .with_initial_size(517, 389);
    let seen = open_and_measure(config);

    let setup = seen.setup.expect("setup ran");
    assert_eq!((setup.width, setup.height), (517.0, 389.0));

    let resized = seen.resized.expect("the app received a WindowResized");
    assert_eq!(
        (resized.width, resized.height),
        (517.0, 389.0),
        "the window must open at the requested size"
    );

    let render = seen.render.expect("the window rendered at least once");
    assert_eq!(
        (render.width, render.height),
        (517.0, 389.0),
        "the window's drawing area must be allocated at the requested size"
    );
}
