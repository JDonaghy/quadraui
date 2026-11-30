//! Regression test for quadraui#3167 at the layer the issue's own repro
//! actually runs through: a live [`TuiRunner`] fed a real multi-byte
//! `poll_events()` batch — not the headless
//! [`quadraui::tui::testing::TuiDriver`], which renders after every
//! dispatched event and so never reproduces this bug (see `TuiDriver::
//! dispatch`'s doc).
//!
//! ## The bug
//!
//! `TuiRunner::run_one` hands every `UiEvent` one `Backend::poll_events()`
//! call produced to `dispatch_event` in a loop, inside a single
//! `step`/`pump` call, and used to re-render only once that whole batch
//! was dispatched (either at the top of the *next* `run_one`, or not at
//! all for a `step()` that never gets called again). A host that resolves
//! what to edit from the widget tree/hit map its last `AppLogic::render`
//! built — rather than from `Interactive::State` kept fresh per event,
//! the way `quadraui`'s own in-tree widget-contract routing does — applies
//! every event in the batch against that same pre-batch snapshot. Fast
//! typing, a paste, or key repeat (anything that lands more than one byte
//! in a terminal's single read) then collapses to just its last keystroke,
//! because each one computed its own result from the same starting value
//! instead of chaining onto the one before it.
//!
//! [`BurstEditApp`] below reproduces that shape directly — `render` snapshots
//! its committed value, `handle` edits from that snapshot — the same
//! "resolve from the last frame's tree" pattern a binding host's own event
//! engine uses for a `TextInput`'s value.
//!
//! ## The fix under test
//!
//! `TuiRunner::run_one` now re-renders inside its own event-dispatch loop,
//! right after any event that leaves `needs_redraw` set, instead of only
//! once the whole batch has gone through — see that method's own doc.
//!
//! ## Why this needs a real pty
//!
//! Same reason as `tests/crossterm_dead_pty_busy_loop.rs`:
//! `TuiBackend::poll_events` reads real stdin, and there is no injection
//! seam for a fake fd that wouldn't just be testing the seam instead of
//! the real crossterm batching this bug depends on (three bytes written
//! in one `write(2)` call must come back from one `poll_events()` call as
//! three `UiEvent`s, not be split across several). See that file's module
//! doc for the full fd-mutation caveat this test shares.
//!
//! ```sh
//! cargo test --features tui --test tui_runner_batch_redraw -- --ignored
//! ```
#![cfg(all(feature = "tui", unix))]

#[path = "pty_support/mod.rs"]
mod pty_support;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use quadraui::tui::TuiRunner;
use quadraui::{AppLogic, Backend, Key, Reaction, UiEvent};

use pty_support::{open_pty_pair, StdinOverride, StdoutOverride};

/// Reproduces a binding host's "resolve the edit from the last rendered
/// snapshot" pattern: [`Self::render`] freezes `committed` into
/// `last_rendered`, and [`Self::handle`] appends each keystroke to
/// *that* snapshot rather than to `committed` directly — exactly what a
/// host whose text-editing state lives in the widget tree/hit map its own
/// `render` call last produced (not in `Interactive::State`, refreshed
/// per routed event) does.
struct BurstEditApp {
    committed: RefCell<String>,
    last_rendered: RefCell<String>,
}

impl BurstEditApp {
    fn new() -> Self {
        Self {
            committed: RefCell::new(String::new()),
            last_rendered: RefCell::new(String::new()),
        }
    }
}

impl AppLogic for BurstEditApp {
    type AreaId = ();

    fn render(&self, _backend: &mut dyn Backend, _area: ()) {
        *self.last_rendered.borrow_mut() = self.committed.borrow().clone();
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if let UiEvent::KeyPressed {
            key: Key::Char(c), ..
        } = event
        {
            let mut next = self.last_rendered.borrow().clone();
            next.push(c);
            *self.committed.borrow_mut() = next;
            return Reaction::Redraw;
        }
        Reaction::Continue
    }
}

/// Writes `"abc"` in a single `write(2)` call to a live pty master and
/// proves one `TuiRunner::step()` call applies all three keys in order
/// (`"abc"`), not just the last one (`"c"`, the stranded-snapshot
/// failure mode) — through the exact `TuiRunner::run_one` batch-dispatch
/// path the live TUI runner uses, not the headless driver.
#[test]
#[ignore = "mutates this process's fd 0 and fd 1 — see module doc"]
fn step_applies_every_key_in_one_poll_events_batch_in_order() {
    let (master_fd, slave_fd) = open_pty_pair();
    let _stdin_override = StdinOverride::install(slave_fd);
    let _stdout_override = StdoutOverride::install(slave_fd);

    let ws = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: `ws` is a valid, fully-owned local `libc::winsize`;
    // `ioctl(TIOCSWINSZ)` only reads through the pointer it's given.
    assert_eq!(
        unsafe { libc::ioctl(slave_fd, libc::TIOCSWINSZ, &ws) },
        0,
        "TIOCSWINSZ failed: {:?}",
        std::io::Error::last_os_error()
    );

    // `TuiRunner::new` queries the cursor position (`ESC[6n`) during its
    // real terminal negotiation and blocks for a reply — this background
    // thread answers it, mirroring
    // `crossterm_dead_pty_busy_loop.rs`'s identical responder.
    let stop = Arc::new(AtomicBool::new(false));
    let responder = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut received = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let mut pollfd = libc::pollfd {
                    fd: master_fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: `pollfd` is a single valid `libc::pollfd` on
                // the stack; `poll(2)` only reads/writes through the
                // pointer+length (1) it's given, for this call's
                // duration.
                let ready = unsafe { libc::poll(&mut pollfd, 1, 20) };
                if ready <= 0 {
                    continue;
                }
                let mut chunk = [0u8; 256];
                // SAFETY: `chunk` is a valid, fully-owned local buffer;
                // `read(2)` writes at most `chunk.len()` bytes into it.
                let n = unsafe { libc::read(master_fd, chunk.as_mut_ptr().cast(), chunk.len()) };
                if n > 0 {
                    received.extend_from_slice(&chunk[..n as usize]);
                    if received.windows(4).any(|w| w == b"\x1b[6n") {
                        let reply = b"\x1b[1;1R";
                        // SAFETY: `reply` is a valid slice for its own
                        // length; `write(2)` only reads from it, for at
                        // most that many bytes.
                        unsafe {
                            libc::write(master_fd, reply.as_ptr().cast(), reply.len());
                        }
                        received.clear();
                    }
                }
            }
        })
    };

    let new_result = TuiRunner::new(BurstEditApp::new());

    stop.store(true, Ordering::Relaxed);
    responder.join().expect("responder thread panicked");

    let mut runner = new_result.expect("TuiRunner::new against a live pty");

    // Consume the pending first-frame render `TuiRunner::new` leaves
    // armed before this test's own burst — same priming step
    // `crossterm_dead_pty_busy_loop.rs` performs, for the same reason.
    runner
        .pump(Duration::from_millis(1))
        .expect("priming pump call against a live pty");

    // One `write(2)` call — the same shape fast typing, a paste, or key
    // repeat lands in a real terminal's single read, and the exact thing
    // `TuiBackend::poll_events`'s `while poll(ZERO) { read() }` drain
    // loop turns into one `Vec<UiEvent>` batch.
    // SAFETY: `b"abc"` is a valid slice for its own length; `write(2)`
    // only reads from it, for at most that many bytes.
    let written = unsafe { libc::write(master_fd, b"abc".as_ptr().cast(), 3) };
    assert_eq!(written, 3, "failed to write the burst to the pty master");

    // Give the slave fd a moment to actually see the bytes before
    // `step()` drains it — `poll_events` never blocks, so a `step()`
    // that runs before the kernel has delivered the write would
    // legitimately see nothing yet.
    std::thread::sleep(Duration::from_millis(50));

    let outcome = runner.step().expect("step should not error on a live pty");
    assert_eq!(
        outcome,
        quadraui::tui::StepOutcome::Continue,
        "step unexpectedly exited while applying the burst"
    );

    assert_eq!(
        runner.app().committed.borrow().as_str(),
        "abc",
        "a 3-key burst in one poll_events() batch did not chain onto \
         itself — each key applied against the same stale pre-batch \
         snapshot instead of the one before it (quadraui#3167)"
    );

    // SAFETY: `master_fd` is a plain, this-process-owned fd from
    // `open_pty_pair` above, never dup'd.
    unsafe {
        libc::close(master_fd);
    }
}
