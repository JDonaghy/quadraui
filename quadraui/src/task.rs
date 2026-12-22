//! Run work off the UI thread and get the result back as an event.
//!
//! [`Backend::waker`] already gives any thread a `Send + Sync` closure that
//! delivers a value to the app and wakes the owning event loop; this
//! module is the one layer every app needs on top of it so calling
//! blocking I/O from inside [`crate::runner::AppLogic::handle`]/
//! [`crate::shell::ShellApp::handle`] (and freezing the window) is never
//! the easiest option:
//!
//! - [`spawn`] runs a plain `FnOnce` on a background thread and posts its
//!   result through the waker — no channel, no `try_recv` from `tick`.
//! - [`TaskHandle`] names the task and gives it cooperative cancellation:
//!   calling [`TaskHandle::cancel`] doesn't stop the thread (an opaque
//!   closure can't be preempted mid-run), but it does mark the eventual
//!   result stale, so [`recv`] drops it instead of delivering it as live.
//! - [`recv`] recovers a typed `(TaskId, &T)` from a [`UiEvent`] without
//!   the caller ever touching [`UserPayload`] itself.
//!
//! ```
//! use quadraui::task;
//! # use quadraui::Backend;
//! # fn handle(event: quadraui::UiEvent, backend: &mut dyn Backend) {
//! // Start the work once, e.g. from a button click:
//! let _handle = task::spawn(backend, || {
//!     // off the UI thread — block, sleep, do I/O, whatever this needs.
//!     1 + 1
//! });
//!
//! // Later, in `handle`, recognise the result:
//! if let Some((_id, sum)) = task::recv::<i32>(&event) {
//!     assert_eq!(*sum, 2);
//! }
//! # }
//! ```
//!
//! Usable from [`crate::runner::AppLogic::handle`]/`tick` and
//! [`crate::shell::ShellApp::handle`] directly (both already get
//! `&mut dyn Backend`). [`crate::app::View::update`] has no `Backend` of
//! its own — see [`crate::app::Tasks`] for the handle that closes that
//! gap additively, without a closure-carrying variant on
//! [`crate::app::Command`].
//!
//! The thread-based implementation below is gated on
//! `not(target_arch = "wasm32")`: a thread is the wrong primitive on the
//! web (no OS threads), where this seam wants a `spawn_local` future
//! instead. [`TaskId`], [`TaskHandle`] and [`recv`] carry no thread
//! assumption of their own, so a future wasm implementation of [`spawn`]
//! can reuse all three unchanged.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use crate::backend::Backend;
use crate::event::{UiEvent, UserPayload};

/// Process-wide counter handing out unique [`TaskId`]s.
static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);

/// Identifies one [`spawn`] (or [`crate::app::Tasks::spawn`]) call.
///
/// Matching a delivered result back to the request that started it is
/// usually unnecessary — [`recv`] already filters by type and by
/// cancellation — but an app running more than one kind of task that
/// happen to share a result type `T` can still tell them apart by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskId(u64);

impl TaskId {
    fn next() -> Self {
        Self(NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// Identity + cooperative cancellation for one [`spawn`]ed task.
///
/// Cloning shares the same underlying cancellation flag — any clone can
/// cancel the task for every other. Dropping every `TaskHandle` does
/// **not** cancel the task; there is nothing left to call
/// [`Self::cancel`] on, so its result is still delivered as live. Keep a
/// handle around for exactly as long as "a newer request supersedes this
/// one" needs to be expressible (see this module's doc example of
/// cancelling a stale search-as-you-type query when a new one starts).
#[derive(Clone)]
pub struct TaskHandle {
    id: TaskId,
    cancelled: Arc<AtomicBool>,
}

impl TaskHandle {
    /// This task's id.
    pub fn id(&self) -> TaskId {
        self.id
    }

    /// Marks this task's result stale.
    ///
    /// The background closure keeps running to completion — there is no
    /// way to preempt an opaque `FnOnce` mid-execution — and the backend
    /// still wakes the event loop and delivers its result as
    /// `UiEvent::User` exactly as it would have otherwise. What changes
    /// is [`recv`]: once this is called, `recv::<T>` for this task's
    /// result returns `None`, the same as it would for any other event
    /// the caller doesn't recognise, so an app's ordinary "no match, keep
    /// going" fallthrough drops it with no special-casing.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether [`Self::cancel`] has been called (by this handle or a
    /// clone of it).
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl std::fmt::Debug for TaskHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskHandle")
            .field("id", &self.id)
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

/// The value [`UserPayload`] actually carries for a task started through
/// this module — never named by a caller, only built by [`spawn_inner`]
/// and read back by [`recv`].
struct TaskOutcome<T> {
    id: TaskId,
    cancelled: Arc<AtomicBool>,
    value: T,
}

/// Runs `work` on a background thread and delivers its result through
/// `backend`'s [`Backend::waker`] — see this module's doc for the full
/// contract. Returns immediately; `work` has not necessarily started,
/// let alone finished, by the time this returns.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn<T, F>(backend: &dyn Backend, work: F) -> TaskHandle
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + Sync + 'static,
{
    spawn_inner(backend.waker(), work)
}

/// [`spawn`]'s body, taking an already-captured waker so
/// [`crate::app::Tasks::spawn`] can reuse it without a `Backend` of its
/// own at call time.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_inner<T, F>(
    waker: Arc<dyn Fn(UserPayload) + Send + Sync>,
    work: F,
) -> TaskHandle
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + Sync + 'static,
{
    let id = TaskId::next();
    let cancelled = Arc::new(AtomicBool::new(false));
    let handle = TaskHandle {
        id,
        cancelled: Arc::clone(&cancelled),
    };
    std::thread::spawn(move || {
        let value = work();
        waker(UserPayload::new(TaskOutcome {
            id,
            cancelled,
            value,
        }));
    });
    handle
}

/// Recovers a [`spawn`]ed task's typed result from `event`, without the
/// caller ever downcasting [`UserPayload`] itself.
///
/// Returns `None` for:
/// - any `event` that isn't the `UiEvent::User` [`spawn`] delivered,
/// - a `UiEvent::User` whose payload isn't a task's result of type `T`
///   (including one started with a different `T`), and
/// - a task result whose [`TaskHandle::cancel`] was called before this
///   runs.
///
/// A `handle` arm that doesn't match any of these falls through exactly
/// as it would for an event it never recognised — there is no separate
/// "it was cancelled" error to handle.
pub fn recv<T: Send + Sync + 'static>(event: &UiEvent) -> Option<(TaskId, &T)> {
    let UiEvent::User(payload) = event else {
        return None;
    };
    let outcome = payload.downcast_ref::<TaskOutcome<T>>()?;
    if outcome.cancelled.load(Ordering::Relaxed) {
        return None;
    }
    Some((outcome.id, &outcome.value))
}

// `TuiBackend` is this module's test double because its `waker()` is a
// *real* one — backed by `crate::runtime::UserEventQueue`, the same
// cross-thread inbox every live backend drains on its own thread (see
// `TuiBackend::drain_user_events`, `pub(crate)` and reachable from here
// in the same crate). `crate::testing::RecordingBackend`'s `waker()` is
// deliberately a no-op (a synchronous call recorder, not a live runner —
// see its own doc), so it can't stand in for a real background-thread
// round trip the way these tests need.
#[cfg(all(test, feature = "tui"))]
mod tests {
    use super::*;
    use crate::tui::backend::TuiBackend;
    use std::time::{Duration, Instant};

    /// Starts `work` through [`spawn`] and blocks (real wall-clock time,
    /// bounded) until its result lands in `backend`'s queue — the
    /// background thread runs concurrently with this call, so there's no
    /// guarantee it's already finished the instant `spawn` returns.
    fn spawn_and_wait<T, F>(backend: &mut TuiBackend, work: F) -> (TaskHandle, UiEvent)
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + Sync + 'static,
    {
        let handle = spawn(backend, work);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(event) = backend.drain_user_events().pop() {
                return (handle, event);
            }
            assert!(
                Instant::now() < deadline,
                "task result never arrived on the backend's queue"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn spawned_result_round_trips_through_recv() {
        let mut backend = TuiBackend::new();
        let (handle, event) = spawn_and_wait(&mut backend, || 40 + 2);

        let (id, value) = recv::<i32>(&event).expect("result must match type i32");
        assert_eq!(*value, 42);
        assert_eq!(id, handle.id());
    }

    #[test]
    fn recv_rejects_the_wrong_type() {
        let mut backend = TuiBackend::new();
        let (_handle, event) = spawn_and_wait(&mut backend, || 42_i32);

        assert!(
            recv::<String>(&event).is_none(),
            "a result of type i32 must not be recovered as a String"
        );
    }

    #[test]
    fn recv_rejects_a_non_user_event() {
        let event = UiEvent::FocusChanged(None);
        assert!(recv::<i32>(&event).is_none());
    }

    /// A cancelled task's result still arrives (the background thread
    /// already ran to completion and the backend still delivers it as a
    /// `UiEvent::User`), but `recv` treats it as stale rather than live.
    #[test]
    fn a_cancelled_tasks_result_is_not_delivered_as_live() {
        let mut backend = TuiBackend::new();
        let handle = spawn(&backend, || "stale".to_string());
        handle.cancel();
        let (_handle, event) = {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(event) = backend.drain_user_events().pop() {
                    break (handle.clone(), event);
                }
                assert!(Instant::now() < deadline, "task result never arrived");
                std::thread::sleep(Duration::from_millis(1));
            }
        };

        assert!(
            recv::<String>(&event).is_none(),
            "a cancelled task's result must not be recognised as live"
        );
    }

    #[test]
    fn cloned_handles_share_cancellation() {
        let mut backend = TuiBackend::new();
        let handle = spawn(&backend, || "stale".to_string());
        let clone = handle.clone();
        clone.cancel();

        assert!(
            handle.is_cancelled(),
            "cancelling a clone cancels every handle sharing it"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let event = loop {
            if let Some(event) = backend.drain_user_events().pop() {
                break event;
            }
            assert!(Instant::now() < deadline, "task result never arrived");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(recv::<String>(&event).is_none());
    }

    #[test]
    fn two_tasks_get_distinct_ids() {
        let backend = TuiBackend::new();
        let a = spawn(&backend, || 1_i32);
        let b = spawn(&backend, || 2_i32);
        assert_ne!(a.id(), b.id());
    }
}
