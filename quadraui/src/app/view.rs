//! [`View`]: an app written as state, a view of it, and an update.

use std::sync::Arc;

use super::node::Node;
use crate::event::{Key, NamedKey, UiEvent, UserPayload};

/// An app in the model-view-update shape (Elm, iced, React): the
/// implementing type is the state, [`View::view`] turns it into a [`Node`]
/// tree every frame, and [`View::update`] applies the messages the tree's
/// handlers produce. Run one with `run_tui`/[`super::run_native`],
/// or wrap it in [`super::Run`] wherever an [`crate::AppLogic`] is taken.
///
/// ```
/// use quadraui::prelude::*;
///
/// #[derive(Default)]
/// struct Counter {
///     count: i32,
/// }
///
/// #[derive(Clone)]
/// enum Msg {
///     Inc,
/// }
///
/// impl View for Counter {
///     type Msg = Msg;
///     fn view(&self) -> Node<Msg> {
///         column([
///             text(format!("Count: {}", self.count)),
///             button("+").id("inc").on_click(Msg::Inc),
///         ])
///     }
///     fn update(&mut self, msg: Msg) -> Command {
///         match msg {
///             Msg::Inc => self.count += 1,
///         }
///         Command::None
///     }
/// }
/// ```
pub trait View {
    /// What the view's handlers report and [`View::update`] applies.
    type Msg: 'static;

    /// The widget tree for the current state. Called once per frame;
    /// nothing is cached between calls, so it reads the state as it is.
    fn view(&self) -> Node<Self::Msg>;

    /// Applies one message. Every message redraws.
    fn update(&mut self, msg: Self::Msg) -> Command;

    /// The message, if any, for an event no widget in the view claimed: a
    /// key press that no focused widget took, or a resize.
    fn on_event(&self, _event: &UiEvent) -> Option<Self::Msg> {
        None
    }

    /// Called once, before the first [`Self::update`], with a [`Tasks`]
    /// handle the view can keep (typically in a field) to start
    /// background tasks from [`Self::update`] — see [`crate::task`].
    ///
    /// [`Self::update`] gets no `&mut dyn Backend` of its own (unlike
    /// [`crate::runner::AppLogic::handle`]/[`crate::shell::ShellApp::handle`],
    /// which do), so it can't call [`crate::task::spawn`] directly. This
    /// hook closes that gap additively: [`Tasks`] is a cloneable wrapper
    /// around the same [`crate::backend::Backend::waker`] `AppLogic::handle`
    /// would use, captured once and handed to the view rather than added
    /// as a new argument to [`Self::update`] (which would break every
    /// existing implementor) or a closure-carrying [`Command`] variant
    /// (which [`Command`]'s `Copy + Eq` derive rules out — see that
    /// type's doc).
    ///
    /// A task's result arrives as a plain [`UiEvent::User`], routed to
    /// [`Self::on_event`] exactly like any other event the view's
    /// widgets didn't claim — recover it with [`crate::task::recv`] and
    /// turn it into a [`Self::Msg`] there.
    ///
    /// Default: does nothing. Views with no background work don't need
    /// to override it.
    fn bind_tasks(&mut self, _tasks: Tasks) {}

    /// Whether an event that produced no message closes the app. By
    /// default `q` and Escape do when no focused widget took or reported
    /// the key (typing `q` into a text field types it, and a focused list
    /// keeps `q` for itself), and Ctrl-C does unless a focused widget
    /// consumed it (a text field takes it as copy). Return `false` to keep
    /// running on every key.
    fn quits_on(&self, event: &UiEvent) -> bool {
        let UiEvent::KeyPressed { key, modifiers, .. } = event else {
            return false;
        };
        let plain = !(modifiers.ctrl || modifiers.alt || modifiers.cmd);
        match key {
            Key::Char('q') | Key::Named(NamedKey::Escape) => plain,
            _ => is_ctrl_c(event),
        }
    }
}

/// Ctrl-C, the quit key a focused widget's report of the key does not
/// hold back.
pub(crate) fn is_ctrl_c(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::KeyPressed {
            key: Key::Char('c' | 'C'),
            modifiers,
            ..
        } if modifiers.ctrl && !modifiers.alt && !modifiers.cmd
    )
}

/// What the runner does after [`View::update`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command {
    /// Redraw and keep running.
    #[default]
    None,
    /// Close the app: the runner returns.
    Exit,
    /// Clear keyboard focus and redraw — the programmatic blur a view
    /// reaches for from `update`, e.g. Escape on a text field it leaves
    /// focused rather than quitting. A message built this way claims the
    /// event before [`View::quits_on`] is ever asked, so its default
    /// Escape-quits behavior is already bypassed. The runner applies it
    /// with `Backend::set_focus(None)`.
    Blur,
}

/// A cloneable capability to start a [`crate::task::spawn`]-style
/// background task from somewhere that has no `&mut dyn Backend` of its
/// own — [`View::update`] is the motivating case, handed one via
/// [`View::bind_tasks`].
///
/// Wraps the same [`crate::backend::Backend::waker`] every
/// [`crate::task::spawn`] call uses under the hood, captured once
/// (typically in [`crate::app::Run`]'s [`crate::runner::AppLogic::setup`])
/// rather than threaded through every call site that wants to start a
/// task. Every clone shares the same underlying waker, so a task started
/// through any of them wakes the real event loop exactly as
/// [`crate::task::spawn`] does.
#[derive(Clone)]
pub struct Tasks {
    waker: Arc<dyn Fn(UserPayload) + Send + Sync>,
}

impl Tasks {
    /// Captures `backend`'s waker. Called once per run (see
    /// [`crate::app::Run`]'s `AppLogic::setup`), not once per task.
    pub fn new(backend: &dyn crate::backend::Backend) -> Self {
        Self {
            waker: backend.waker(),
        }
    }

    /// Starts `work` on a background thread, delivering its result the
    /// same way [`crate::task::spawn`] does — see that function's doc for
    /// the full contract ([`crate::task::TaskHandle`], [`crate::task::recv`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn spawn<T, F>(&self, work: F) -> crate::task::TaskHandle
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + Sync + 'static,
    {
        crate::task::spawn_inner(Arc::clone(&self.waker), work)
    }
}

impl std::fmt::Debug for Tasks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tasks").finish_non_exhaustive()
    }
}
