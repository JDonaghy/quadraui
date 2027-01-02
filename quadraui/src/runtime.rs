//! Shared plumbing for the per-backend runners (`tui::run`, `gtk::run`,
//! `macos::run`, `win::run`).
//!
//! Each backend's `run.rs` drives a live event source (crossterm poll
//! loop, GTK signal closures, AppKit responder methods, a Win32
//! `wndproc`) through [`crate::AppLogic`]. Four pieces of that plumbing
//! were duplicated — or, worse, present in some runners and silently
//! missing from others — across the four runners before this module
//! existed:
//!
//! - [`EventOutcome`] — what the loop should do after one event (or the
//!   periodic `tick`) has been handled. Declared four times, byte-for-
//!   byte identical modulo doc comments.
//! - "Apply an outcome to the live window" — GTK had two near-duplicate
//!   functions (`apply_reaction` for `Reaction`, `apply_event_outcome`
//!   for `EventOutcome`); macOS had a third, inherent to `QuadraView`.
//!   [`ReactionSink`] + [`apply_outcome`] replace all three with one
//!   definition, generic over anything convertible to [`EventOutcome`].
//! - The 120ms trailing-edge resize-settle debounce: TUI
//!   and GTK each reinvented it with a twin ~20-line rationale comment.
//!   [`RESIZE_SETTLE`] centralises the constant + the doc; TUI also
//!   adopts [`ResizeDebouncer`] for the pending-viewport coalescing
//!   itself (GTK's mechanism is GLib-timer-native — cancel + reschedule
//!   a `glib::SourceId` — and doesn't need a separate pending-value
//!   store, so it only picks up the shared constant/doc). macOS and
//!   Windows dispatched `WindowResized` undebounced until they adopted
//!   the shared machinery. Both now adopt [`ResizeDebouncer`] too: macOS's
//!   `NSTimer` cancel-and-reschedule and Windows' `SetTimer`
//!   replace-if-already-armed both give "fire once, `RESIZE_SETTLE`
//!   after the last resize" for free, same as GTK's `glib::SourceId`,
//!   but — unlike GTK — neither can cheaply re-read a "live" size at
//!   fire time from outside the event that carried it, so they still
//!   need somewhere to stash the pending viewport between "resize
//!   arrived" and "burst settled". [`ResizeDebouncer`] is exactly that
//!   store, decoupled from any particular platform timer so its
//!   coalescing behavior stays unit-testable here even though the
//!   `NSTimer`/`SetTimer` plumbing that drives it isn't.
//! - [`preprocess_event`] — the copy/paste/selection/double-click/accelerator
//!   pipeline every `dispatch_event` ran ahead of `AppLogic::handle`.
//!   This unified the four independent `dispatch_event` ladders that each
//!   implemented a different subset of this pipeline. Concretely, before
//!   this function existed: Windows folded double-clicks inline while
//!   GTK did it from native `GdkEventType` press-count in two different
//!   places; only GTK read the PRIMARY selection on middle-click; TUI
//!   never intercepted Ctrl-V at all (it has bracketed paste instead,
//!   which most terminals use to deliver `ClipboardPaste` directly — see
//!   `TuiBackend`'s `PreprocessBackend` impl); and TUI forced
//!   `EventOutcome::Redraw` after Ctrl-C regardless of the app's own
//!   `Reaction`, where GTK/macOS/Windows folded it through unchanged.
//!   All of that is now one function every backend's `dispatch_event`
//!   routes through — see [`preprocess_event`]'s own doc for the unified
//!   priority order.
//!
//!   Two of the divergences discovered really were load-bearing, not
//!   accidental, and stay preserved as documented per-backend overrides
//!   on [`PreprocessBackend`] rather than being normalised away:
//!
//!   - [`PreprocessBackend::is_copy_keypress`] — TUI's Ctrl-C guard
//!     tolerates a stray Shift and matches `'C'` (CapsLock) as well as
//!     `'c'`; real terminals attach modifier noise to Ctrl-C that a
//!     strict guard would silently drop. GTK/macOS/Windows keep the
//!     strict default (exactly Ctrl, lowercase `'c'`).
//!   - [`PreprocessBackend::paste_modifier`] — macOS pastes on
//!     Cmd-V/Cmd-Shift-V, the platform convention; every other backend
//!     uses the default, Ctrl-V/Ctrl-Shift-V.
//!
//!   Everything else the original audit flagged — the outcome-fold after
//!   Ctrl-C, the missing middle-click/Ctrl-V/double-click coverage named
//!   above — was accidental, not a platform requirement, and is fixed by
//!   routing every backend through this one function instead of
//!   preserved as a quirk. That is a deliberate, reviewable behavior
//!   change on TUI (Ctrl-C's outcome-fold) and on TUI/macOS/Windows
//!   (middle-click paste, and Ctrl-V on TUI) — unified behavior brought
//!   by routing all backends through this one function.

use crate::backend::PointerShape;
use crate::desktop::{is_paste_keypress, PasteModifier};
use crate::focus::FocusTree;
use crate::frame_tree::{FrameTree, FrameTreeNode};
use crate::interactive::{EventCx, EventHost, FocusSpec, KeyEvent, PointerKind, RoutedEvent};
use crate::primitive::Units;
use crate::runner::AppLogic;
use crate::text_selection::ActiveTextSelection;
use crate::{
    AcceleratorId, ActivityBarEvent, Handled, Key, Modifiers, MouseButton, NamedKey, Point,
    UiEvent, WidgetId,
};

// `EventOutcome::RedrawAfter` needs `Duration` unconditionally
// wherever `EventOutcome` itself compiles — matching `mod runtime`'s own gate
// in `lib.rs` (`any(tui, gtk, macos&&target_os=macos, win)`), *not* the
// narrower `all(win, target_os = "windows")` the resize-debounce items below
// use. `win`'s compile-check leg builds this module on Linux too (see
// `lib.rs`'s comment on `mod runtime`), so gating this import to
// `target_os = "windows"` would leave `EventOutcome` unable to resolve
// `Duration` under a plain `--features win` on a non-Windows host.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
use std::time::Duration;

#[cfg(any(
    feature = "tui",
    all(feature = "win", target_os = "windows"),
    all(feature = "macos", target_os = "macos")
))]
use crate::event::Viewport;
use crate::runner::Reaction;

/// What the frame/event loop should do after one event — or the
/// periodic `tick` — has been handled by the app.
///
/// A plain alias for [`Reaction`]: the two are the same four outcomes
/// under two names, so [`Reaction::merge`] is the one merge
/// implementation both the public `AppLogic::handle` contract and this
/// crate-internal plumbing share, and no conversion is needed at the
/// boundary between them.
pub(crate) type EventOutcome = Reaction;

/// A live window/view that an [`EventOutcome`] can be applied to:
/// `Redraw` schedules a repaint, `Exit` tears the runner down. Each
/// backend implements this once for whatever handle its runner already
/// holds (GTK: the `DrawingArea` + `ApplicationWindow` pair; macOS: the
/// `QuadraView`) so [`apply_outcome`] is the single place the
/// Continue/Redraw/Exit → no-op/queue_draw/close mapping is written.
///
/// TUI doesn't implement this — its loop applies an outcome by directly
/// returning from `run_inner` (there's no separate "window" handle to
/// signal), so the match stays inline there. See `tui::run::run_inner`.
#[cfg(any(feature = "gtk", all(feature = "macos", target_os = "macos")))]
pub(crate) trait ReactionSink {
    /// Schedule a redraw.
    fn request_redraw(&self);
    /// Tear down / close.
    fn request_exit(&self);
    /// Arm a scheduled wake — see [`Backend::request_frame_in`].
    /// `&self`, matching the other two methods and
    /// [`Backend::request_frame_in`]/[`Backend::waker`] themselves:
    /// macOS's implementor (`QuadraView`) is an `objc2` `NSObject`
    /// subclass, which is only ever handed out as `&self` (Objective-C
    /// objects use reference-counted, shared-ownership semantics —
    /// there is no exclusive `&mut` on one), so this trait can't require
    /// `&mut self` without losing that impl entirely. Every
    /// implementation reaches whatever backend state it needs to mutate
    /// through interior mutability instead (a `Cell`/`RefCell`/GTK's
    /// `WAKE_CALLBACKS` thread-local), the same way `request_redraw`/
    /// `request_exit` already do.
    ///
    /// [`Backend::request_frame_in`]: crate::backend::Backend::request_frame_in
    /// [`Backend::waker`]: crate::backend::Backend::waker
    fn request_frame_in(&self, delay: Duration);
}

/// Apply an [`EventOutcome`] to a [`ReactionSink`]: the single definition
/// every GTK and macOS call site shares instead of its own near-identical
/// `match`.
#[cfg(any(feature = "gtk", all(feature = "macos", target_os = "macos")))]
pub(crate) fn apply_outcome(outcome: EventOutcome, sink: &impl ReactionSink) {
    match outcome {
        EventOutcome::Continue => {}
        EventOutcome::Redraw => sink.request_redraw(),
        EventOutcome::RedrawAfter(d) => sink.request_frame_in(d),
        EventOutcome::Exit => sink.request_exit(),
    }
}

/// The capability surface [`preprocess_event`] needs from a concrete
/// backend to run the shared copy/paste/selection/double-click/
/// accelerator pipeline. One `impl` per concrete backend (`TuiBackend`,
/// `GtkBackend`, `MacBackend`, `WinBackend`), each defined next to the
/// type in its own `backend.rs` so the method bodies can delegate to
/// that backend's existing (often private) helpers without new
/// crate-visible surface.
///
/// Every method has a concrete counterpart that already existed on at
/// least one backend. The two methods with default bodies
/// ([`Self::paste_modifier`], [`Self::is_copy_keypress`]) are the two
/// spots where a *platform* reason makes one backend answer differently
/// — see this module's doc for which backend overrides which and why.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) trait PreprocessBackend {
    /// The currently active text selection, if any.
    fn active_text_selection(&self) -> Option<&ActiveTextSelection>;

    /// Update (or start) the active text selection — called on
    /// `UiEvent::TextSelectionChanged`.
    fn set_active_text_selection(&mut self, region: WidgetId, anchor: Point, focus: Point);

    /// Clear the active selection and end any in-progress drag — called
    /// after Ctrl-C copies it.
    fn clear_text_selection(&mut self);

    /// Clear the *displayed* selection highlight only, without ending an
    /// in-progress drag — called on a fresh `MouseDown`/`DoubleClick` so
    /// the old highlight doesn't linger over whatever the new press
    /// starts.
    fn clear_selection_display(&mut self);

    /// Select the entire content of the most-recently focused
    /// `TextRegion` (the Ctrl-A target). Returns whether one resolved.
    fn select_all_text_region(&mut self) -> bool;

    /// The text to copy for the active selection. Already backend-
    /// extracted: TUI serves its `Buffer`-cached copy
    /// (`TuiBackend::cached_selection_text`), GTK/macOS/Win-GUI compute
    /// it pixel-wise from `TextRegion::lines`
    /// (`{Gtk,Mac,Win}Backend::extract_selection_text`).
    fn selection_text_for_copy(&self) -> String;

    /// `WidgetId` of the `ActivityBar` that declared
    /// `is_keyboard_focused = true` among the widgets painted in the most
    /// recent frame, if any.
    fn focused_activity_bar_id(&self) -> Option<&WidgetId>;

    /// Look up a registered `Global`-scope accelerator for `key`+`modifiers`.
    fn match_keypress(&self, key: &Key, modifiers: Modifiers) -> Option<AcceleratorId>;

    /// Fold a `MouseDown` into `DoubleClick` when it lands within this
    /// backend's double-click detector's time/position window of the
    /// previous click at the same button. Every other event passes
    /// through unchanged.
    ///
    /// TUI's implementation is a documented no-op passthrough — TUI
    /// folds double-clicks earlier, in `TuiBackend::apply_dispatch`
    /// (called once per batch of translated crossterm events, before any
    /// individual event reaches `dispatch_event`/`preprocess_event`), so
    /// calling its detector a second time here would double-consume the
    /// same state. See `TuiBackend`'s `PreprocessBackend` impl.
    fn fold_double_click(&mut self, ev: UiEvent) -> UiEvent;

    /// Which platform modifier this backend's paste chord treats as
    /// native — Ctrl everywhere except macOS (Cmd). See
    /// [`PasteModifier`].
    fn paste_modifier(&self) -> PasteModifier {
        PasteModifier::Ctrl
    }

    /// Does `key`+`modifiers` count as "Ctrl-C, copy the active
    /// selection" for this backend? Default: exactly `ctrl` held with no
    /// `shift`/`alt`/`cmd`, and lowercase `'c'` — what GTK, macOS, and
    /// Windows all required before #813. TUI overrides this (see
    /// `TuiBackend`'s impl) to also tolerate a stray Shift and accept
    /// `'C'` (CapsLock) — real terminals attach modifier noise to Ctrl-C
    /// that this stricter default would silently drop.
    fn is_copy_keypress(&self, key: &Key, modifiers: &Modifiers) -> bool {
        matches!(key, Key::Char('c'))
            && modifiers.ctrl
            && !modifiers.shift
            && !modifiers.alt
            && !modifiers.cmd
    }

    /// Mutable access to this backend's widget-contract routing state
    /// (hover/capture bookkeeping + per-widget
    /// [`crate::widget_state::WidgetStateStore`] — see
    /// [`crate::widget_state::WidgetRoutingState`]), or `None` for a
    /// backend that hasn't embedded one in its
    /// [`crate::backend_core::BackendCore`] yet.
    ///
    /// Default: `None` — exactly zero behavior change for a backend that
    /// doesn't override this. [`preprocess_event`]'s widget-routing step
    /// (step 2 below) checks this *and* [`AppLogic::frame_tree`] before
    /// doing anything, so a backend that returns `None` here never enters
    /// that step at all, identically to how an app that never overrides
    /// [`AppLogic::extra_tab_stops`] keeps step 4
    /// (Tab/Shift+Tab cycling) inert. `TuiBackend` and `MacBackend` override
    /// it today — see their own `PreprocessBackend` impls.
    fn widget_routing_mut(&mut self) -> Option<&mut crate::widget_state::WidgetRoutingState> {
        None
    }

    /// Mutable access to this backend's [`FocusTree`] — the counterpart to
    /// the sealed [`crate::Backend::focus_tree`]'s read-only borrow, used
    /// internally by the widget-contract routing engine
    /// ([`route_widget_key`], [`WidgetEventHost`]) and by
    /// [`preprocess_event`]'s own Tab/Shift+Tab step (step 4 in its own
    /// doc) to keep the tree's stops synced with each dispatched event's
    /// [`crate::frame_tree::FrameTree`] ([`FocusTree::sync`]) and, once a
    /// widget resolves which of its own children a gesture or a focus
    /// request names, to set that sub-target's focus precisely —
    /// `(WidgetId, Some(SubTarget))`, which
    /// [`crate::Backend::set_focus`]'s flat `WidgetId` signature cannot
    /// express.
    fn focus_tree_mut(&mut self) -> &mut FocusTree;
}

/// Dispatch one already-translated [`UiEvent`] through the app, applying
/// the shared runner pre-processing pipeline first. This is the single
/// function every backend's `dispatch_event` now funnels through for the
/// steps below — see this module's doc for the full history and the two
/// documented per-backend exceptions.
///
/// Pre-processing handled here, in priority order (anything not matched
/// falls through to `app.handle` unchanged):
///
/// 1. Every event feeds the ambient pointer state
///    ([`crate::interaction::track_pointer`]) while a press still carries
///    its button; a hover or press change merges [`Reaction::Redraw`]
///    into whatever this function returns.
///
///    Then [`UiEvent::MouseDown`] → [`PreprocessBackend::fold_double_click`]:
///    fold into [`UiEvent::DoubleClick`] if it lands in the backend's
///    double-click window.
/// 2. Widget-contract routing, only when
///    [`PreprocessBackend::widget_routing_mut`] returns `Some` *and*
///    [`AppLogic::frame_tree`] returns a non-empty
///    [`crate::frame_tree::FrameTree`] for the current frame — see
///    [`route_widget_event`]'s own doc for the full
///    hit-test/capture/Enter-Leave/focus/bubbling algorithm. Runs right
///    after double-click folding (so a folded `DoubleClick` is what a
///    widget sees, not the raw second `MouseDown`) and before every
///    later step, so a widget's own keys (a toy counter's
///    `Up`/`Down`/`Enter`) reach [`crate::interactive::Interactive::handle`]
///    before the shared Tab-cycling/accelerator steps below get a
///    chance to reinterpret them. A widget that doesn't want an event
///    for itself answers [`Handled::Ignored`] and it bubbles down to
///    step 3 unchanged, exactly as if this step didn't run at all —
///    except that any `Reaction` this step *did* produce on the way
///    (a hover repaint, an [`crate::interactive::EventHost::emit`]ted
///    event's own `Reaction`) is still merged into whatever the step
///    that finally answers the event returns.
///
///    Then a Tab / Shift+Tab (`NamedKey::BackTab`, or `NamedKey::Tab` with
///    Shift held) the focused widget left unclaimed walks that widget's
///    own [`crate::interactive::FocusSpec::Children`] stops: when focus is
///    on one of its children and another child follows (or precedes) it
///    in the order the widget declared, focus moves there, the ring turns
///    focus-visible, and the widget receives
///    [`crate::interactive::RoutedEvent::FocusIn`] for the new child —
///    see [`step_widget_child_focus`]. At either end the key falls
///    through unchanged, so Tab can leave the widget. Ctrl/Alt/Cmd held
///    is left alone, as in step 4.
/// 3. `KeyPressed` while an `ActivityBar` declared
///    `is_keyboard_focused = true`: redirect to
///    `UiEvent::ActivityBar(id, KeyPressed { .. })` instead of the app's
///    normal `handle` — `ShellAdapter`'s built-in activity-bar keyboard
///    cursor depends on this.
/// 4. Tab / Shift+Tab focus cycling, only when [`all_tab_stops`] (today
///    just [`AppLogic::extra_tab_stops`], run through a defensive
///    by-id dedup) returns non-empty for the current frame *and* the
///    currently-focused id (if any) is actually named by it: sync
///    [`FocusTree`]'s tab order to this flat list and cycle it
///    ([`FocusTree::focus_next`]/[`FocusTree::focus_prev`] —
///    `NamedKey::BackTab`, or `NamedKey::Tab` with Shift held, retreats;
///    plain `NamedKey::Tab` advances), then deliver
///    `UiEvent::FocusChanged` instead of the raw key press. Ctrl/Alt/Cmd
///    held is left alone (reserved for app-level chords like
///    `Workspace`'s Ctrl-Tab document cycling). While it stays
///    empty — the default — this step never fires and Tab/Shift+Tab pass
///    through unchanged, exactly as before. When the currently-focused id
///    is focused but deliberately absent from the list (e.g. a
///    main-tree `"form"` extra holding engine focus — see
///    `InteractionEngine::tab_stops`'s own doc), this step also stays out
///    of the way instead of reading the omission as "this id went away"
///    and clearing focus: the raw key press falls through to
///    `app.handle` unchanged, so whatever excluded it can claim it with
///    its own more specific handling.
/// 5. `KeyPressed` matching a registered `Global`-scope accelerator:
///    rewrite to `UiEvent::Accelerator`.
/// 6. Ctrl-C ([`PreprocessBackend::is_copy_keypress`]) with an active
///    text selection: copy it to the clipboard, clear it, and deliver
///    `UiEvent::TextCopied` instead of forwarding the raw key press —
///    forwarding it could trigger quit/copy-all handlers, and
///    `ClipboardPaste` would wrongly insert text. The app's own
///    `Reaction` to `TextCopied` is folded through unchanged.
///
///    `TextCopied` is emitted **unconditionally**, right after
///    `write_text` returns `()`. It means "the copy was attempted", not
///    "the system clipboard now holds this text" — on the TUI backend
///    every clipboard leg is best-effort and silent on failure, and a
///    misconfigured tmux swallows the copy entirely. Apps should
///    word their copy confirmation accordingly; see
///    `quadraui/docs/CLIPBOARD.md`.
/// 7. Ctrl-V / Ctrl-Shift-V ([`is_paste_keypress`], keyed off
///    [`PreprocessBackend::paste_modifier`]): read the clipboard and
///    deliver `UiEvent::ClipboardPaste` instead of forwarding the raw key
///    press.
/// 8. Middle-click (`MouseDown` with `MouseButton::Middle`): read the
///    PRIMARY selection and deliver `UiEvent::ClipboardPaste` — the
///    X11/Wayland "paste what was last selected" convention, distinct
///    from the CLIPBOARD selection Ctrl-V reads. Every backend but GTK's
///    `Clipboard` impl answers `None` here (see
///    [`crate::backend::Clipboard::read_primary_selection`]'s default),
///    so this step is a safe no-op everywhere else.
/// 9. Ctrl-A: select the entire content of the most-recently focused
///    `TextRegion`, if one is registered.
/// 10. `MouseDown` or `DoubleClick`: clear the displayed selection
///     highlight — a fresh drag (or a folded double-click landing on the
///     same spot) may be starting/finishing and shouldn't show a stale
///     highlight from the previous interaction. Never cancels an
///     in-progress drag — `clear_selection_display` only clears the
///     rendered overlay (see its doc).
/// 11. `TextSelectionChanged`: update the backend's active selection and
///     force a redraw.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) fn preprocess_event<B, A>(event: UiEvent, backend: &mut B, app: &mut A) -> EventOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    /// Rounds of [`AppLogic::take_injected_events`] drained per real event;
    /// bounds an app that re-queues from its own injected events.
    const MAX_INJECTED_ROUNDS: usize = 8;

    let mut outcome = preprocess_one_event(event, backend, app);
    for _ in 0..MAX_INJECTED_ROUNDS {
        if outcome == Reaction::Exit {
            break;
        }
        let injected = app.take_injected_events();
        if injected.is_empty() {
            break;
        }
        for ev in injected {
            outcome = outcome.merge(preprocess_one_event(ev, backend, app));
        }
    }
    outcome
}

/// The body of [`preprocess_event`] for exactly one event.
fn preprocess_one_event<B, A>(event: UiEvent, backend: &mut B, app: &mut A) -> EventOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    // ── 1. Ambient pointer hover/press ─────────────────────────────────
    // Resolved against the widgets painted in the frame on screen, so a
    // hover or press change repaints whether or not anything claims the
    // event below. Tracked before double-click folding, while a press
    // still says which button it is.
    let pointer_reaction = if crate::interaction::track_pointer(&event) {
        Reaction::Redraw
    } else {
        Reaction::Continue
    };

    // ── 1b. Double-click folding ───────────────────────────────────────
    let event = backend.fold_double_click(event);

    // ── 2. Widget-contract routing ─────────────────────────────────────
    // A `Bubble` payload is a `Reaction` step 2 produced without claiming
    // the event, so every `return` below merges it in rather than
    // answering with its own `Reaction` alone — it is `Reaction::Continue`
    // (`merge`'s identity) in all but the few cases named on
    // `WidgetRouteOutcome::Bubble`.
    let widget_side_reaction = match route_widget_event(&event, backend, app) {
        WidgetRouteOutcome::Claimed(outcome) => return pointer_reaction.merge(outcome),
        WidgetRouteOutcome::Bubble(side_effect) => pointer_reaction.merge(side_effect),
    };

    // ── 2b. Tab / Shift+Tab through a widget's own child stops ──────────
    if let UiEvent::KeyPressed { key, modifiers, .. } = &event {
        if let Some(delta) = crate::focus::tab_step(key, modifiers) {
            if let Some(outcome) = step_widget_child_focus(backend, app, delta) {
                return widget_side_reaction.merge(outcome);
            }
        }
    }

    // ── 3. ActivityBar keyboard focus intercept ─────────────────────
    if let UiEvent::KeyPressed {
        ref key, modifiers, ..
    } = event
    {
        if let Some(bar_id) = backend.focused_activity_bar_id().cloned() {
            let key_str = crate::primitives::list::key_to_event_string(key);
            let bar_ev = UiEvent::ActivityBar(
                bar_id,
                ActivityBarEvent::KeyPressed {
                    key: key_str,
                    modifiers,
                },
            );
            return widget_side_reaction.merge(app.handle(bar_ev, backend));
        }
    }

    // ── 4. Tab / Shift+Tab focus cycling ────────────────────────────────
    if let UiEvent::KeyPressed {
        key: Key::Named(named @ (NamedKey::Tab | NamedKey::BackTab)),
        modifiers,
        ..
    } = &event
    {
        if !modifiers.ctrl && !modifiers.alt && !modifiers.cmd {
            let stops = all_tab_stops(app, A::AreaId::default());
            let currently_focused = backend.focus_tree().focused().map(|(id, _)| *id);
            // A focused id this frame's `stops` doesn't name is never "an
            // id this cycle lost track of" — `AppLogic::extra_tab_stops`
            // only ever omits one deliberately, to hand the key to its own
            // more specific handling instead (the main-tree `"form"` extra
            // case: `InteractionEngine::tab_stops` excludes its own stop
            // for as long as it holds engine focus, so the raw key below
            // reaches `InteractionEngine::handle_form_tab`). Running
            // `sync_tab_order` anyway would read that omission as "this id
            // went away" and clear focus, landing the next
            // `focus_next()`/`focus_prev()` on the first/last stop instead
            // of leaving the key alone for whoever excluded it on purpose.
            let focus_excluded_from_stops = currently_focused
                .as_ref()
                .is_some_and(|id| !stops.iter().any(|(stop_id, _)| stop_id == id));
            if !stops.is_empty() && !focus_excluded_from_stops {
                backend.focus_tree_mut().sync_tab_order(&stops);
                let retreat = matches!(named, NamedKey::BackTab) || modifiers.shift;
                let tree = backend.focus_tree_mut();
                let changed = if retreat {
                    tree.focus_prev()
                } else {
                    tree.focus_next()
                };
                if changed {
                    let focused = backend.focus_tree().focused().map(|(id, _)| *id);
                    return widget_side_reaction
                        .merge(app.handle(UiEvent::FocusChanged(focused), backend));
                }
                // Claimed but no-op (e.g. a single-widget tab order) —
                // swallow it rather than letting it fall through to
                // `app.handle` as a raw KeyPressed once an app has
                // opted in at all.
                return widget_side_reaction;
            }
        }
    }

    // ── 5. Global accelerator dispatch ─────────────────────────────────
    let event = if let UiEvent::KeyPressed { key, modifiers, .. } = &event {
        match backend.match_keypress(key, *modifiers) {
            Some(id) => UiEvent::Accelerator(id, *modifiers),
            None => event,
        }
    } else {
        event
    };

    // ── 6. Ctrl-C interception (copy active text selection) ────────────
    if let UiEvent::KeyPressed {
        ref key,
        ref modifiers,
        ..
    } = event
    {
        if backend.is_copy_keypress(key, modifiers) && backend.active_text_selection().is_some() {
            let text = backend.selection_text_for_copy();
            backend.services().clipboard().write_text(&text);
            backend.clear_text_selection();
            return widget_side_reaction.merge(app.handle(UiEvent::TextCopied(text), backend));
        }
    }

    // ── 7. Ctrl-V / Ctrl-Shift-V interception (paste) ───────────────────
    if let UiEvent::KeyPressed {
        ref key,
        ref modifiers,
        ..
    } = event
    {
        if is_paste_keypress(key, modifiers, backend.paste_modifier()) {
            return widget_side_reaction.merge(match backend.services().clipboard().read_text() {
                Some(text) => app.handle(UiEvent::ClipboardPaste(text), backend),
                None => EventOutcome::Continue,
            });
        }
    }

    // ── 8. Middle-click interception (PRIMARY-selection paste) ──────────
    if let UiEvent::MouseDown {
        button: MouseButton::Middle,
        ..
    } = &event
    {
        if let Some(text) = backend.services().clipboard().read_primary_selection() {
            return widget_side_reaction.merge(app.handle(UiEvent::ClipboardPaste(text), backend));
        }
    }

    // ── 9. Ctrl-A interception (select-all for text regions) ────────────
    if let UiEvent::KeyPressed {
        key: Key::Char('a') | Key::Char('A'),
        modifiers,
        ..
    } = &event
    {
        if modifiers.ctrl
            && !modifiers.shift
            && !modifiers.alt
            && !modifiers.cmd
            && backend.select_all_text_region()
        {
            return widget_side_reaction.merge(EventOutcome::Redraw);
        }
    }

    // ── 10. MouseDown / DoubleClick: clear the displayed selection ───────
    if matches!(
        event,
        UiEvent::MouseDown { .. } | UiEvent::DoubleClick { .. }
    ) {
        backend.clear_selection_display();
    }

    // ── 11. TextSelectionChanged: update active selection while dragging ─
    let mut force_redraw = false;
    if let UiEvent::TextSelectionChanged {
        ref region,
        anchor,
        focus,
    } = event
    {
        backend.set_active_text_selection(*region, anchor, focus);
        force_redraw = true;
    }

    // ── 12. DpiChanged: always repaint, regardless of the app's own
    // Reaction. A DPI change means every pixel-based
    // measurement quadraui/the app has cached is now stale — an app that
    // has no opinion on this event (the unhandled-catch-all default,
    // true of most existing examples) would otherwise leave the old,
    // now-mis-scaled frame on screen indefinitely. This is the one place
    // shared across GTK/macOS/Win that guarantees "re-measure on
    // receipt" without every backend's runner needing its own eager
    // invalidate — mirrors the `TextSelectionChanged` force above.
    if matches!(event, UiEvent::DpiChanged(_)) {
        force_redraw = true;
    }

    // ── Normal app dispatch ──────────────────────────────────────────────
    // Step 2's widget-routing side effect (a hover Enter/Leave repaint, a
    // captured drag's `Consumed`) never claimed the event, but still has
    // to land in the final `Reaction` rather than be discarded — merged
    // in here, ahead of `force_redraw`, exactly like any other `Reaction`
    // produced within this one event's handling.
    let outcome: EventOutcome = widget_side_reaction.merge(app.handle(event, backend));
    if force_redraw {
        match outcome {
            // The selection-highlight update this event caused needs to
            // land on screen now, regardless of what the app's own
            // `Reaction` says about *its* state — including a deferred
            // `RedrawAfter`, which only speaks to when the app wants to
            // be woken again, not whether this frame needs a repaint.
            EventOutcome::Continue | EventOutcome::RedrawAfter(_) => EventOutcome::Redraw,
            other => other,
        }
    } else {
        outcome
    }
}

// ─── Widget-contract routing engine ─────────────────────────────────────────
//
// Hit-test/capture/Enter-Leave/focus/bubbling for `Interactive` widgets —
// step 2 of `preprocess_event`'s pipeline above. See `route_widget_event`'s
// own doc for the algorithm and `crate::frame_tree`/`crate::widget_state`'s
// module docs for the two types it's built on.

/// Step 2 of [`preprocess_event`]: route `event` to whichever
/// [`crate::frame_tree::FrameTree`] widget it targets, if any.
///
/// Returns [`WidgetRouteOutcome::Claimed`] when the widget contract
/// claimed `event` entirely — either consuming it (a redraw) or producing
/// a semantic [`UiEvent`] already routed through `app.handle`. Returns
/// [`WidgetRouteOutcome::Bubble`] to mean **bubble**: nothing claimed it,
/// so `preprocess_event`'s later steps (and eventually `app.handle` with
/// the original `event`) run exactly as if this step didn't exist — but
/// its payload `Reaction` (`Continue` when there's nothing to report) is
/// still merged into whatever `preprocess_event` ultimately returns, so a
/// side effect like a hover repaint isn't lost just because the move
/// itself bubbles. `Bubble(Reaction::Continue)` covers every case where
/// the opt-in itself isn't live (`widget_routing_mut` returns `None`, or
/// `AppLogic::frame_tree` is empty), so this function is always safe to
/// call unconditionally — it reads as "try widget routing first" rather
/// than a conditional the caller has to gate itself.
///
/// # Algorithm
///
/// - **Modal scope.** If [`crate::Backend::modal_stack_handle`]'s stack is
///   non-empty, this step does nothing at all (`Bubble(Continue)`) —
///   `Interactive` widgets are base-layer content only (there is no
///   modal-interior `Surface::Widget` story yet), so any open modal
///   blocks the whole engine rather than trying to arbitrate which side
///   of the stack a hit belongs to. This is what makes a modal "block" a
///   widget: the widget never sees the event, and — because this
///   function bubbles — neither does anything else below it that would
///   otherwise reach the base layer unprotected.
/// - **Hit-test** (`MouseDown`): [`FrameTree::hit_test`] against the
///   event's position; a hit whose [`crate::interactive::FocusSpec`]
///   isn't `None` also moves keyboard focus to it first (click-to-focus),
///   before the gesture itself is delivered.
/// - **Focus routing** (`KeyPressed`): the currently-focused widget (via
///   [`crate::Backend::focus_tree`]), if it's named in this frame's
///   tree.
/// - **Capture** (`MouseMoved`, [`EventHost::capture_pointer`]/
///   `release_pointer`): while
///   [`crate::widget_state::WidgetRoutingState::captured`] names a
///   widget, every move routes to it directly ([`PointerKind::Move`]),
///   bypassing hit-testing/hover entirely — see [`route_widget_move`].
/// - **Release** (`MouseUp`): routes [`PointerKind::Up`] to whichever
///   widget currently holds the capture, if any — see
///   [`route_widget_pointer_up`]. This is what lets a widget's own
///   `MouseUp` arm actually run [`EventHost::release_pointer`] in the real
///   runtime, not just in a test that hands `handle` an `Up` by hand;
///   without it a capture taken on `MouseDown` is never released, so
///   every later `MouseMoved` keeps routing to the captured widget
///   (`route_widget_move`) and every other widget on screen permanently
///   loses hover (`route_widget_hover` is bypassed while captured).
///   Bubbles (`Bubble(Continue)`) when nothing is captured — a release
///   with no active capture has nothing to deliver.
/// - **Enter/Leave** (`MouseMoved`, no active capture): compares this
///   move's hit-test result against
///   [`crate::widget_state::WidgetRoutingState::hovered`] and delivers
///   [`PointerKind::Leave`]/[`PointerKind::Enter`] to whichever widgets
///   changed — see [`route_widget_hover`] — plus [`PointerKind::Move`]
///   to a still-hovered widget that sets
///   [`crate::interactive::Interactive::RECEIVES_HOVER_MOVES`]. Never
///   claims the move itself
///   (`MouseMoved` always bubbles, as [`WidgetRouteOutcome::Bubble`]) —
///   hover tracking is a side effect, not a consumption; the app's own
///   `MouseMoved` handling (cursors, tooltips) still runs. The resulting
///   `Reaction` (e.g. a hover highlight's redraw) is kept, though: it
///   travels back as `Bubble`'s payload and [`preprocess_event`] merges
///   it into whatever it ultimately returns for this event.
/// - **Bubbling** is [`crate::primitive::DynWidget::handle`]'s own job via
///   [`crate::compose::Handled::Ignored`] — see
///   [`dispatch_widget_routed_event`].
///
/// Every other [`UiEvent`] variant falls straight through
/// (`Bubble(Continue)`) — scroll/double-click widget routing is future
/// work, not needed by anything that opts in today. `MouseUp` is handled
/// above, not here, since it only ever needs the capture lookup, never a
/// fresh hit-test.
///
/// Returns [`WidgetRouteOutcome`] rather than a bare `Option<EventOutcome>`
/// because `MouseMoved`'s hover/capture handling never claims the event
/// (so [`preprocess_event`]'s later steps and `app.handle` still run) but
/// can still produce a `Reaction` — a hover highlight's redraw request, a
/// captured drag's `Consumed` — that would otherwise be silently dropped;
/// see [`WidgetRouteOutcome::Bubble`].
fn route_widget_event<B, A>(event: &UiEvent, backend: &mut B, app: &mut A) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    if backend.widget_routing_mut().is_none() {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    }
    if !backend.modal_stack_handle().borrow().is_empty() {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    }
    let mut tree = app.frame_tree(A::AreaId::default());
    if tree.is_empty() && tree.containers().is_empty() {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    }
    // Open popups sit above every node: they see the event first. A
    // popup whose content receives its own events roots a subtree of its
    // own, routed through `scope` the same way `tree` routes the nodes.
    resolve_tree_popups(backend, &mut tree);
    let scope = content_scope(&*backend, &tree);
    // A widget this frame does not name loses its persistent state, so
    // one that comes back later starts from `State::default()`.
    crate::widget_state::with_widget_states(|states| {
        states.retain(|id| tree.find(id).is_some() || scope.find(id).is_some());
    });
    // Keep the sub-target-aware `FocusTree` seam fresh for this event —
    // `route_widget_key`/`WidgetEventHost` read it below. Cheap to
    // rebuild every routed event, same tradeoff `app.frame_tree` above
    // already makes (see this module's doc on why a `FrameTree` node
    // can't be cached across the frame). Recursive so a descendant's own
    // focus stop, however deeply nested under a `Container`, is a real
    // tab stop too — built with an immutable borrow of `backend` before
    // `focus_tree_mut()`'s mutable one, via `adopt_rebuilt`, since the
    // two can't be held at once.
    // While focus is inside a live popup's content, that content is the
    // focus scope: its stops are the tab order, and keys route to it.
    let scope_focus = (!scope.is_empty())
        .then(|| crate::focus::FocusTree::from_frame_tree_recursive(&scope, backend))
        .filter(|rebuilt| {
            backend
                .focus_tree()
                .focused()
                .is_some_and(|cur| rebuilt.holds(cur))
        });
    let focus_in_scope = scope_focus.is_some();
    let rebuilt_focus = scope_focus
        .unwrap_or_else(|| crate::focus::FocusTree::from_frame_tree_recursive(&tree, backend));
    backend.focus_tree_mut().adopt_rebuilt(rebuilt_focus);

    let popup_side_reaction = if tree.popups().is_empty() {
        Reaction::Continue
    } else {
        match route_popup_event(event, backend, app, &tree, &scope) {
            PopupRoute::Claimed(outcome) => return WidgetRouteOutcome::Claimed(outcome),
            PopupRoute::Routed(side_effect) => return WidgetRouteOutcome::Bubble(side_effect),
            PopupRoute::Continue(side_effect) => side_effect,
        }
    };

    let captured = backend.widget_routing_mut().and_then(|r| r.captured);
    let in_scope = match event {
        UiEvent::MouseDown { .. }
        | UiEvent::MouseUp { .. }
        | UiEvent::MouseMoved { .. }
        | UiEvent::DoubleClick { .. }
        | UiEvent::Scroll { .. } => captured.is_some_and(|id| scope.find(&id).is_some()),
        _ => focus_in_scope,
    };
    let outcome =
        route_widget_node_event(event, backend, app, if in_scope { &scope } else { &tree });
    match outcome {
        WidgetRouteOutcome::Claimed(o) => WidgetRouteOutcome::Claimed(popup_side_reaction.merge(o)),
        WidgetRouteOutcome::Bubble(r) => WidgetRouteOutcome::Bubble(popup_side_reaction.merge(r)),
    }
}

/// The node half of [`route_widget_event`]: deliver `event` to the node
/// it targets, once no popup has claimed it.
fn route_widget_node_event<B, A>(
    event: &UiEvent,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    match event {
        UiEvent::MouseDown {
            position,
            button,
            modifiers,
            ..
        } => route_widget_pointer_down(*position, *button, *modifiers, backend, app, tree),
        UiEvent::MouseMoved { position, .. } => {
            let side_effect = route_widget_move(*position, backend, app, tree);
            WidgetRouteOutcome::Bubble(side_effect)
        }
        UiEvent::MouseUp {
            position, button, ..
        } => route_widget_pointer_up(*position, *button, backend, app, tree),
        UiEvent::KeyPressed {
            key,
            modifiers,
            repeat,
        } => route_widget_key(key.clone(), *modifiers, *repeat, backend, app, tree),
        UiEvent::CompositionStarted => {
            route_widget_composition(RoutedEvent::CompositionStarted, backend, app, tree)
        }
        UiEvent::CompositionUpdated { preedit, cursor } => route_widget_composition(
            RoutedEvent::CompositionUpdated {
                preedit: preedit.clone(),
                cursor: *cursor,
            },
            backend,
            app,
            tree,
        ),
        // The terminating commit arrives as `RoutedEvent::Text`, the same
        // routed shape `CharTyped`/`ClipboardPaste` already produce for a
        // widget reached through `compose::widget_host::routed_event` — by
        // commit time there is nothing left to distinguish from an
        // ordinary text insert.
        UiEvent::CompositionCommitted(text) => {
            route_widget_composition(RoutedEvent::Text(text.clone()), backend, app, tree)
        }
        UiEvent::CompositionCancelled => {
            route_widget_composition(RoutedEvent::CompositionCancelled, backend, app, tree)
        }
        UiEvent::DoubleClick {
            position, button, ..
        } => route_widget_double_click(*position, *button, backend, app, tree),
        UiEvent::Scroll {
            position, delta, ..
        } => route_widget_wheel(*position, *delta, backend, app, tree),
        _ => WidgetRouteOutcome::Bubble(Reaction::Continue),
    }
}

/// [`route_widget_event`]'s result: either it claimed `event` entirely, or
/// it didn't but still wants a `Reaction` folded into whatever
/// [`preprocess_event`] ultimately returns for this event.
enum WidgetRouteOutcome {
    /// The widget contract claimed the event — use this `Reaction`
    /// directly, exactly as the old `Option<EventOutcome>::Some` did.
    Claimed(EventOutcome),
    /// Nothing claimed the event ("bubble" — `preprocess_event`'s later
    /// steps and eventually `app.handle` with the original event still
    /// run), but widget routing itself produced this `Reaction` as a side
    /// effect (e.g. a hover Enter/Leave repaint, a captured drag's
    /// `Consumed`, or an [`EventHost::emit`]ted event's own `Reaction` from
    /// a widget that answered [`Handled::Ignored`]) that must still be
    /// merged ([`Reaction::merge`]) into the final result rather than
    /// discarded — `Reaction::Continue` when there was no side effect to
    /// report.
    Bubble(Reaction),
}

impl WidgetRouteOutcome {
    /// The `Reaction` this outcome carries, discarding the claimed/bubbled
    /// distinction — for the callers that never claim the event in the
    /// first place and only need the side effect to fold into their own
    /// `Reaction` ([`route_widget_move`], [`route_widget_hover`]).
    fn reaction(self) -> Reaction {
        match self {
            Self::Claimed(outcome) => outcome,
            Self::Bubble(reaction) => reaction,
        }
    }
}

/// Fill `tree`'s popups from each node's
/// [`crate::interactive::Interactive::popups`], against its stored state
/// and its layout at its rect, plus every popup their content opens —
/// the same answer [`crate::DrawsPrimitives::draw_dyn`] queues and
/// [`crate::popup::paint_open_popups`] paints. Only nodes whose widget
/// can open popups ([`crate::primitive::DynWidget::opens_popups`]) are
/// laid out.
fn resolve_tree_popups<B>(backend: &B, tree: &mut FrameTree)
where
    B: crate::Backend,
{
    let popups = crate::popup::resolve_open_popups(
        backend,
        tree.nodes()
            .iter()
            .map(|node| (node.id, node.rect, node.widget.as_ref())),
    );
    for popup in popups {
        tree.push_popup(popup);
    }
}

/// The live content of `tree`'s open popups
/// ([`crate::popup::OpenPopup::content_target`]) as a frame tree of its
/// own: one node per such popup, at the popup's rect, in paint order so
/// the topmost popup hit-tests first. Empty — and nothing is resolved
/// twice — when every open popup routes to its owner.
fn content_scope<B>(backend: &B, tree: &FrameTree) -> FrameTree
where
    B: crate::Backend,
{
    let mut scope = FrameTree::new();
    if tree.popups().iter().all(|p| p.content_target().is_none()) {
        return scope;
    }
    let popups = crate::popup::resolve_open_popups(
        backend,
        tree.nodes()
            .iter()
            .map(|node| (node.id, node.rect, node.widget.as_ref())),
    );
    for popup in popups {
        if let Some(id) = popup.content_target() {
            scope.push(id, popup.rect, popup.content);
        }
    }
    scope
}

/// Where `event` lands, for the pointer events a popup can claim.
fn pointer_position(event: &UiEvent) -> Option<Point> {
    match event {
        UiEvent::MouseDown { position, .. }
        | UiEvent::MouseUp { position, .. }
        | UiEvent::MouseMoved { position, .. }
        | UiEvent::DoubleClick { position, .. }
        | UiEvent::Scroll { position, .. } => Some(*position),
        _ => None,
    }
}

/// [`route_popup_event`]'s result.
enum PopupRoute {
    /// A popup claimed the event: it landed on one, or dismissed one by
    /// Escape.
    Claimed(EventOutcome),
    /// No popup claimed it; route it to the nodes as usual, folding in
    /// this side effect (the owners' answers to an outside-press
    /// dismissal).
    Continue(Reaction),
    /// A move over live popup content, already routed to it: no node
    /// beneath the popup sees it, but it stays unclaimed, like every move.
    Routed(Reaction),
}

/// Route `event` against `tree`'s open popups, before any node sees it —
/// [`crate::popup::route_popup_event`] decides who hears what, and each
/// owner still in `tree` or `scope` receives its routed event.
///
/// A pointer event whose topmost popup is live content
/// ([`crate::popup::OpenPopup::content_target`]) is routed through
/// `scope` as an ordinary node event instead — hit-tested to the deepest
/// child, focusing it on a press, taking captures — and claimed, except a
/// move, which reaches no node beneath the popup but is never claimed.
fn route_popup_event<B, A>(
    event: &UiEvent,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
    scope: &FrameTree,
) -> PopupRoute
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let captured = backend.widget_routing_mut().and_then(|r| r.captured);
    let on_live_content = pointer_position(event)
        .and_then(|position| tree.popup_at(position))
        .is_some_and(|popup| popup.content_target().is_some());
    let wheel = matches!(event, UiEvent::Scroll { .. });
    if on_live_content && (captured.is_none() || wheel) {
        let outcome = route_widget_node_event(event, backend, app, scope).reaction();
        return match event {
            UiEvent::MouseMoved { .. } => PopupRoute::Routed(outcome),
            _ => PopupRoute::Claimed(outcome),
        };
    }
    let routing = crate::popup::route_popup_event(
        event,
        &*backend,
        tree.popups(),
        captured.is_some(),
        |owner, position| {
            tree.find(owner)
                .or_else(|| scope.find(owner))
                .is_some_and(|n| n.rect.contains(position))
        },
    );
    let mut reaction = Reaction::Continue;
    for (owner, routed) in routing.deliveries {
        let node = tree.find(&owner).or_else(|| scope.find(&owner));
        if let Some(node) = node {
            reaction = reaction.merge(
                dispatch_widget_routed_event(
                    owner,
                    node.rect,
                    node.widget.as_ref(),
                    &routed,
                    backend,
                    app,
                )
                .reaction(),
            );
        }
    }
    if routing.claimed {
        PopupRoute::Claimed(reaction)
    } else {
        PopupRoute::Continue(reaction)
    }
}

/// `MouseDown` arm of [`route_widget_event`]: hit-test, click-to-focus,
/// then deliver [`PointerKind::Down`]. A press no node claims bubbles
/// outward through its ancestors, then to the innermost flat clickable
/// container under it ([`route_press`]). `Bubble(Continue)` when the
/// press landed on no widget and no container claimed it either.
fn route_widget_pointer_down<B, A>(
    position: Point,
    button: MouseButton,
    modifiers: Modifiers,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    route_press(
        position,
        PointerKind::Down(button),
        modifiers,
        backend,
        app,
        tree,
    )
}

/// The shared body of the press arms ([`route_widget_pointer_down`],
/// [`route_widget_double_click`]): deliver `kind` to the node under
/// `position` — moving keyboard focus to it first for a `Down` on a focus
/// target — then, when no node claimed the press
/// ([`NodeAnswer::claims_press`]), offer the same press to each ancestor
/// in turn ([`FrameTree::parent_of`]'s chain, resolved back to a widget
/// via [`crate::frame_tree::resolve_in_node`]) before falling back to the
/// innermost flat clickable container ([`FrameTree::container_at`]) —
/// [`crate::primitives::container::Container::clickable`]'s own report
/// and a flat [`FrameTree::push_container`]'s report both arrive as
/// [`UiEvent::ContainerClicked`] through this one path
/// (`docs/decisions/DECISIONS.md` D-041). Whichever ancestor first claims
/// it stops the walk; none claiming it folds every side effect along the
/// way into the flat container's own handling, or, when no container
/// claims it either, into a final result that stays `Claimed` if the node
/// or any ancestor already answered `Handled::Consumed`/`Handled::Event`
/// without `claims_press` (a non-focusable widget like a button-less
/// `Dialog` intercepting a click), and is `Bubble` only when every step —
/// node, ancestor and flat container — truly ignored the press.
fn route_press<B, A>(
    position: Point,
    kind: PointerKind,
    mods: Modifiers,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let (button, double_click) = match kind {
        PointerKind::Down(button) => (button, false),
        PointerKind::DoubleClick(button) => (button, true),
        _ => unreachable!("route_press only routes presses"),
    };
    let Some(node) = tree.hit_test(position) else {
        return bubble_to_flat_container(
            position,
            button,
            double_click,
            WidgetRouteOutcome::Bubble(Reaction::Continue),
            backend,
            app,
            tree,
        );
    };
    // Descend into the hit node's own `DynWidget::children()` (a
    // no-op for a childless widget, so a flat tree's `id`/`rect`
    // below are `node`'s own) for the deepest one `position`
    // actually lands on — the nested child it is, or `node`
    // itself for a gap none of its children cover.
    let layout = crate::backend::layout_like_paint(&*backend, node.widget.as_ref(), node.rect);
    let hit = crate::frame_tree::deepest_in_node(
        tree,
        node.id,
        node.rect,
        node.widget.as_ref(),
        layout.as_ref(),
        position,
    );
    let id = hit.id;
    let focusable = !matches!(hit.widget.focus(), FocusSpec::None);
    if focusable && !double_click {
        backend.set_focus(Some(id));
    }
    let routed = RoutedEvent::Pointer {
        kind,
        sub: None,
        local: local_point(position, hit.rect),
        mods,
    };
    let (outcome, answer) = dispatch_widget_press(id, hit.rect, hit.widget, &routed, backend, app);
    if answer.claims_press(focusable) {
        return outcome;
    }

    // The deepest node ignored the press: offer it to each ancestor in
    // turn, outermost-bound, resolving every ancestor's current widget
    // value back from the same root `node`/`layout` `deepest_in_node`
    // just descended from. An ancestor is never a focus target of its
    // own for this walk (`focusable = false` below) — only the deepest
    // node's own `focus()` answer, already handled above, ever moves
    // focus on a press.
    //
    // A step that is `Claimed` but whose `NodeAnswer` still didn't
    // `claims_press` (a non-focusable, non-capturing widget that answered
    // `Handled::Consumed` — e.g. a modal `Dialog` with no buttons
    // intercepting a click on its box) keeps bubbling to find a more
    // specific claimant, but it already consumed the press: `accumulated`
    // tracks the claimed/bubbled kind across the whole walk, merging in
    // every step's `Reaction` along the way, so the final fallback doesn't
    // hand the same press to `app.handle` as if nothing had touched it.
    let mut accumulated = outcome;
    let mut current = id;
    // `visited` guards against `parent_of`'s index ever pointing the walk
    // back on itself (a reused `WidgetId` across two branches, or an
    // ancestor sharing an id with its own descendant) — a cycle there
    // would otherwise hang event routing. One entry per node actually
    // visited keeps this O(depth) on the ordinary, acyclic tree.
    let mut visited = vec![current];
    while let Some(parent_id) = tree.parent_of(&current) {
        if visited.contains(&parent_id) {
            break;
        }
        let Some((parent_rect, parent_widget, _)) = crate::frame_tree::resolve_in_node(
            tree,
            node.id,
            node.rect,
            node.widget.as_ref(),
            layout.as_ref(),
            &parent_id,
        ) else {
            break;
        };
        let routed = RoutedEvent::Pointer {
            kind,
            sub: None,
            local: local_point(position, parent_rect),
            mods,
        };
        let (parent_outcome, parent_answer) =
            dispatch_widget_press(parent_id, parent_rect, parent_widget, &routed, backend, app);
        if parent_answer.claims_press(false) {
            return parent_outcome;
        }
        accumulated = match (accumulated, parent_outcome) {
            (WidgetRouteOutcome::Bubble(a), WidgetRouteOutcome::Bubble(b)) => {
                WidgetRouteOutcome::Bubble(a.merge(b))
            }
            (WidgetRouteOutcome::Claimed(a), other) | (other, WidgetRouteOutcome::Claimed(a)) => {
                WidgetRouteOutcome::Claimed(a.merge(other.reaction()))
            }
        };
        visited.push(parent_id);
        current = parent_id;
    }

    bubble_to_flat_container(
        position,
        button,
        double_click,
        accumulated,
        backend,
        app,
        tree,
    )
}

/// [`route_press`]'s last fallback: the innermost flat clickable
/// container ([`FrameTree::container_at`]) containing `position` — the
/// flat form of the same bubbling mechanism the nested ancestor walk
/// above runs, for a container pushed via [`FrameTree::push_container`]
/// rather than held as a [`crate::primitives::container::Container`]
/// node in the tree. `accumulated` carries the claimed/bubbled kind and
/// every side effect the node and its ancestors already produced while
/// declining the press (`Claimed` if any of them already answered
/// `Handled::Consumed`/`Handled::Event` without `claims_press` — e.g. a
/// non-focusable widget like a button-less `Dialog` intercepting a
/// click — `Bubble` only when every one of them truly ignored it). A
/// container that claims it folds `accumulated`'s `Reaction` into its own
/// [`UiEvent::ContainerClicked`] handling; when none does, `accumulated`
/// is returned as-is, so a press already `Claimed` upstream never leaks
/// through to `app.handle` as a raw, unrouted event.
fn bubble_to_flat_container<B, A>(
    position: Point,
    button: MouseButton,
    double_click: bool,
    accumulated: WidgetRouteOutcome,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let Some(container) = tree.container_at(position) else {
        return accumulated;
    };
    let clicked = UiEvent::ContainerClicked {
        container: container.id,
        button,
        double_click,
    };
    WidgetRouteOutcome::Claimed(accumulated.reaction().merge(app.handle(clicked, backend)))
}

/// `DoubleClick` arm of [`route_widget_event`]: hit-test, then deliver
/// [`PointerKind::DoubleClick`] with the event's own `button` — the same
/// hit-test-and-deliver shape as [`route_widget_pointer_down`], with
/// [`Modifiers::default`] since [`UiEvent::DoubleClick`] carries no
/// modifiers, and the same fallback to a clickable container.
/// `Bubble(Continue)` when the click landed on no widget and no
/// container.
fn route_widget_double_click<B, A>(
    position: Point,
    button: MouseButton,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    route_press(
        position,
        PointerKind::DoubleClick(button),
        Modifiers::default(),
        backend,
        app,
        tree,
    )
}

/// `Scroll` arm of [`route_widget_event`]: hit-test and deliver
/// [`RoutedEvent::Wheel`] to the widget under the cursor, the same
/// hit-test-and-deliver shape as [`route_widget_pointer_down`].
///
/// A wheel gesture carries no button transition, so it never takes focus
/// and never looks at the pointer capture — a wheel over a widget is
/// about whatever is *under the cursor*, which is also what
/// [`crate::UiEvent::Scroll`]'s own routing rule says. `Bubble(Continue)`
/// when the gesture landed on no widget, so an app that scrolls its own
/// non-contract surfaces still sees the plain event.
fn route_widget_wheel<B, A>(
    position: Point,
    delta: crate::ScrollDelta,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let Some(node) = tree.hit_test(position) else {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    };
    // The same deepest-match descent `route_press` runs — a wheel over a
    // nested child scrolls the child, not its container.
    let layout = crate::backend::layout_like_paint(&*backend, node.widget.as_ref(), node.rect);
    let hit = crate::frame_tree::deepest_in_node(
        tree,
        node.id,
        node.rect,
        node.widget.as_ref(),
        layout.as_ref(),
        position,
    );
    let id = hit.id;
    let local = local_point(position, hit.rect);
    let routed = RoutedEvent::Wheel {
        dx: delta.x,
        dy: delta.y,
        local,
        mods: Modifiers::default(),
    };
    dispatch_widget_routed_event(id, hit.rect, hit.widget, &routed, backend, app)
}

/// `MouseUp` arm of [`route_widget_event`]: deliver [`PointerKind::Up`] to
/// whichever widget currently holds the pointer capture (see
/// [`EventHost::capture_pointer`]), the same capture-bypasses-hit-test rule
/// [`route_widget_move`] follows — a release has to reach the widget that
/// is still dragging even if the pointer has since left its bounds.
/// Resolved through [`dispatch_to_id`], so a capture held by a nested
/// descendant (reached only through its container's own
/// [`DynWidget::children`]) still receives its `Up` and can release
/// itself. `Bubble(Continue)` when nothing is captured, including a
/// capture whose widget id this frame's tree doesn't have, at any depth —
/// there is nothing to release either way.
fn route_widget_pointer_up<B, A>(
    position: Point,
    button: MouseButton,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let Some(captured_id) = backend.widget_routing_mut().and_then(|r| r.captured) else {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    };
    dispatch_to_id(
        tree,
        captured_id,
        backend,
        app,
        |_| true,
        |rect| RoutedEvent::Pointer {
            kind: PointerKind::Up(button),
            sub: None,
            local: local_point(position, rect),
            mods: Modifiers::default(),
        },
    )
    .unwrap_or(WidgetRouteOutcome::Bubble(Reaction::Continue))
}

/// `KeyPressed` arm of [`route_widget_event`]: route to whichever widget
/// currently holds keyboard focus, if any, and if this frame's
/// [`FrameTree`] still names it — `Bubble(Continue)` when either is
/// missing.
///
/// Reads [`crate::Backend::focus_tree`], which already carries a
/// composite widget's focused sub-target rather than only the whole
/// widget's id — the seam a future hit-test can use to route a key to
/// the right address instead of always `None`.
fn route_widget_key<B, A>(
    key: Key,
    modifiers: Modifiers,
    repeat: bool,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let Some(&(focused, _)) = backend.focus_tree().focused() else {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    };
    let Some(node) = tree.find(&focused) else {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    };
    if tab_leaves_children(&key, modifiers, node, backend, app) {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    }
    let routed = RoutedEvent::Key(KeyEvent {
        key,
        modifiers,
        repeat,
    });
    dispatch_widget_routed_event(
        focused,
        node.rect,
        node.widget.as_ref(),
        &routed,
        backend,
        app,
    )
}

/// `CompositionStarted`/`CompositionUpdated`/`CompositionCommitted`/
/// `CompositionCancelled` arm of [`route_widget_event`]: route `routed` to
/// whichever widget currently holds keyboard focus, if any, and if this
/// frame's [`FrameTree`] still names it — `Bubble(Continue)` when either
/// is missing, the same fallback [`route_widget_key`] uses.
///
/// No `tab_leaves_children` check here: a composition in progress has no
/// tab-key meaning of its own to defer to.
fn route_widget_composition<B, A>(
    routed: RoutedEvent,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let Some(&(focused, _)) = backend.focus_tree().focused() else {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    };
    let Some(node) = tree.find(&focused) else {
        return WidgetRouteOutcome::Bubble(Reaction::Continue);
    };
    dispatch_widget_routed_event(
        focused,
        node.rect,
        node.widget.as_ref(),
        &routed,
        backend,
        app,
    )
}

/// [`preprocess_event`]'s step 2b: move keyboard focus `delta` stops
/// through the focused widget's own
/// [`crate::interactive::FocusSpec::Children`] stops
/// ([`crate::focus::step_child_stop`]) and deliver
/// [`RoutedEvent::FocusIn`] for the child it lands on. `None` — the key
/// carries on to the later steps — when widget routing is off, a modal
/// is open, focus names no child of a widget in this frame's tree, or
/// that child is the widget's first/last stop in the `delta` direction.
fn step_widget_child_focus<B, A>(backend: &mut B, app: &mut A, delta: isize) -> Option<EventOutcome>
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    backend.widget_routing_mut()?;
    if !backend.modal_stack_handle().borrow().is_empty() {
        return None;
    }
    let &(id, Some(sub)) = backend.focus_tree().focused()? else {
        return None;
    };
    let tree = app.frame_tree(A::AreaId::default());
    let node = tree.find(&id)?;
    let next = crate::focus::step_child_stop(&node.widget.focus(), sub, delta)?;
    let tree_focus = backend.focus_tree_mut();
    tree_focus.set_focus(Some((id, Some(next))));
    tree_focus.set_focus_visible(true);
    let routed = RoutedEvent::FocusIn(Some(next));
    Some(
        match dispatch_widget_routed_event(
            id,
            node.rect,
            node.widget.as_ref(),
            &routed,
            backend,
            app,
        ) {
            WidgetRouteOutcome::Claimed(outcome) => outcome,
            WidgetRouteOutcome::Bubble(reaction) => reaction.merge(EventOutcome::Redraw),
        },
    )
}

/// A plain Tab (or Shift+Tab) on a focused widget with per-child focus
/// stops whose focused child is its last (or first) stop, while the
/// app's tab order names the widget among other stops: the key skips the
/// widget so the Tab focus-cycling step moves focus on to the next stop,
/// rather than the widget wrapping round its own children.
fn tab_leaves_children<B, A>(
    key: &Key,
    modifiers: Modifiers,
    node: &FrameTreeNode,
    backend: &B,
    app: &A,
) -> bool
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let forward = match key {
        Key::Named(NamedKey::Tab) => !modifiers.shift,
        Key::Named(NamedKey::BackTab) => false,
        _ => return false,
    };
    if modifiers.ctrl || modifiers.alt || modifiers.cmd {
        return false;
    }
    let Some(&(_, sub)) = backend.focus_tree().focused() else {
        return false;
    };
    if !node.widget.focus().child_at_edge(sub, forward) {
        return false;
    }
    let stops = all_tab_stops(app, A::AreaId::default());
    stops.len() > 1 && stops.iter().any(|(id, _)| *id == node.id)
}

/// `MouseMoved` arm of [`route_widget_event`]: while a widget holds an
/// active pointer capture (see [`EventHost::capture_pointer`]), every
/// move routes to it directly — [`PointerKind::Move`], bypassing
/// hit-testing and hover tracking entirely, the standard "everything
/// goes to the captured widget regardless of where the pointer is" rule
/// a drag/resize/scrollbar-track gesture depends on. Otherwise falls
/// through to [`route_widget_hover`] for plain Enter/Leave tracking.
///
/// Resolved through [`dispatch_to_id`], so a capture held by a nested
/// descendant still receives every `Move` while captured, not just the
/// root node it is reached through.
///
/// Returns the `Reaction` [`dispatch_widget_routed_event`] produced
/// (`Reaction::Continue` when nothing was dispatched, e.g. the captured
/// id doesn't name a live node anymore) — the move is never *claimed*
/// (see [`route_widget_event`]'s doc), but this side effect still needs
/// to reach [`preprocess_event`]'s final result via
/// [`WidgetRouteOutcome::Bubble`].
fn route_widget_move<B, A>(
    position: Point,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> Reaction
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    if let Some(captured_id) = backend.widget_routing_mut().and_then(|r| r.captured) {
        if let Some(outcome) = dispatch_to_id(
            tree,
            captured_id,
            backend,
            app,
            |_| true,
            |rect| RoutedEvent::Pointer {
                kind: PointerKind::Move,
                sub: None,
                local: local_point(position, rect),
                mods: Modifiers::default(),
            },
        ) {
            return outcome.reaction();
        }
    }
    route_widget_hover(position, backend, app, tree)
}

/// Dispatch `make_routed(rect)` to whichever node currently addresses
/// `target`: a root node ([`FrameTree::find`]'s already-flat, already-fast
/// path), or — when no root names it — a descendant reached through one
/// of them via [`DynWidget::children`], resolved by id the same way
/// [`deepest_in_node`][crate::frame_tree::deepest_in_node] resolves by
/// point. Skips the dispatch (answering `None`, same as not finding
/// `target` at all) when `guard` declines the widget it found — e.g.
/// [`route_widget_hover_move`]'s `RECEIVES_HOVER_MOVES` opt-in. `None`
/// when neither a root nor a descendant names `target` (the widget left
/// this frame's tree entirely).
fn dispatch_to_id<B, A>(
    tree: &FrameTree,
    target: WidgetId,
    backend: &mut B,
    app: &mut A,
    guard: impl Fn(&dyn crate::primitive::DynWidget) -> bool,
    make_routed: impl FnOnce(crate::event::Rect) -> RoutedEvent,
) -> Option<WidgetRouteOutcome>
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    if let Some(node) = tree.find(&target) {
        if !guard(node.widget.as_ref()) {
            return None;
        }
        let routed = make_routed(node.rect);
        return Some(dispatch_widget_routed_event(
            target,
            node.rect,
            node.widget.as_ref(),
            &routed,
            backend,
            app,
        ));
    }
    for node in tree.nodes() {
        let layout = crate::backend::layout_like_paint(&*backend, node.widget.as_ref(), node.rect);
        if let Some((rect, widget, _layout)) = crate::frame_tree::resolve_in_node(
            tree,
            node.id,
            node.rect,
            node.widget.as_ref(),
            layout.as_ref(),
            &target,
        ) {
            if !guard(widget) {
                return None;
            }
            let routed = make_routed(rect);
            return Some(dispatch_widget_routed_event(
                target, rect, widget, &routed, backend, app,
            ));
        }
    }
    None
}

/// [`route_widget_move`]'s no-capture path: synthesize
/// [`PointerKind::Leave`]/[`PointerKind::Enter`] for whichever widgets'
/// hover state changed, then record the new hover target. A move that
/// stays on the same widget reaches it as [`PointerKind::Move`] only if
/// it opts in — see [`route_widget_hover_move`]. The
/// [`Handled::Event`]/[`Handled::Consumed`] outcome from either synthetic
/// delivery is never routed further as a gesture — hover is a side effect
/// a real mouse move causes, not something the app itself handles — but
/// it is folded ([`Reaction::merge`]) into the `Reaction` this function
/// returns, so a hover highlight still repaints even though the move
/// itself is never claimed.
fn route_widget_hover<B, A>(
    position: Point,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> Reaction
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    // Descend into the hit node's own `DynWidget::children()` — a no-op
    // for a childless widget, so a flat tree hovers exactly the node
    // `tree.hit` already names — for the deepest one `position` actually
    // lands on, so a nested child is what gets tracked as hovered, not
    // its container.
    let hit_id = match tree.hit(position) {
        Some(crate::frame_tree::FrameHit::Node(node)) => {
            let layout =
                crate::backend::layout_like_paint(&*backend, node.widget.as_ref(), node.rect);
            Some(
                crate::frame_tree::deepest_in_node(
                    tree,
                    node.id,
                    node.rect,
                    node.widget.as_ref(),
                    layout.as_ref(),
                    position,
                )
                .id,
            )
        }
        _ => None,
    };
    let Some(routing) = backend.widget_routing_mut() else {
        return Reaction::Continue;
    };
    let previous = routing.hovered;
    if previous == hit_id {
        return route_widget_hover_move(hit_id, position, backend, app, tree);
    }

    let mut reaction = Reaction::Continue;
    if let Some(prev_id) = previous {
        reaction = reaction.merge(
            dispatch_to_id(
                tree,
                prev_id,
                backend,
                app,
                |_| true,
                |rect| RoutedEvent::Pointer {
                    kind: PointerKind::Leave,
                    sub: None,
                    local: local_point(position, rect),
                    mods: Modifiers::default(),
                },
            )
            .map(|outcome| outcome.reaction())
            .unwrap_or(Reaction::Continue),
        );
    }
    if let Some(new_id) = hit_id {
        reaction = reaction.merge(
            dispatch_to_id(
                tree,
                new_id,
                backend,
                app,
                |_| true,
                |rect| RoutedEvent::Pointer {
                    kind: PointerKind::Enter,
                    sub: None,
                    local: local_point(position, rect),
                    mods: Modifiers::default(),
                },
            )
            .map(|outcome| outcome.reaction())
            .unwrap_or(Reaction::Continue),
        );
    }
    if let Some(routing) = backend.widget_routing_mut() {
        routing.hovered = hit_id;
    }
    reaction
}

/// [`route_widget_hover`]'s same-target path: a move that stays on the
/// hovered widget reaches it as [`PointerKind::Move`] when the widget
/// opts in ([`crate::interactive::Interactive::RECEIVES_HOVER_MOVES`]),
/// and changes nothing otherwise.
fn route_widget_hover_move<B, A>(
    hovered: Option<WidgetId>,
    position: Point,
    backend: &mut B,
    app: &mut A,
    tree: &FrameTree,
) -> Reaction
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    let Some(id) = hovered else {
        return Reaction::Continue;
    };
    dispatch_to_id(
        tree,
        id,
        backend,
        app,
        |widget| widget.receives_hover_moves(),
        |rect| RoutedEvent::Pointer {
            kind: PointerKind::Move,
            sub: None,
            local: local_point(position, rect),
            mods: Modifiers::default(),
        },
    )
    .map(|outcome| outcome.reaction())
    .unwrap_or(Reaction::Continue)
}

/// `local` coordinates for a point relative to `rect`'s origin — what
/// [`RoutedEvent::Pointer`]'s `local` field carries, per that variant's
/// own doc.
fn local_point(position: Point, rect: crate::event::Rect) -> Point {
    Point::new(position.x - rect.x, position.y - rect.y)
}

/// Deferred side effects an [`EventHost`] impl records during one
/// [`crate::primitive::DynWidget::handle`] call, applied to `backend` only after that call
/// returns — see [`dispatch_widget_routed_event`]'s doc for why: both
/// `state` (borrowed from [`crate::widget_state::WidgetRoutingState`])
/// and an [`EventHost`] that could call back into `backend` directly
/// would need two live mutable borrows of the same backend at once,
/// which Rust's borrow checker (correctly) rejects. Recording intents
/// here instead and applying them afterward, sequentially, needs only one
/// borrow at a time.
#[derive(Default)]
struct WidgetHostIntents {
    focus_request: Option<crate::focus::FocusAddress>,
    capture_request: Option<Option<WidgetId>>,
    cursor_request: Option<PointerShape>,
    redraw: bool,
    emitted: Vec<UiEvent>,
}

/// [`EventHost`] impl backing one [`crate::primitive::DynWidget::handle`] call — see
/// [`WidgetHostIntents`] for why this holds no backend reference, only a
/// snapshot of what [`EventHost::is_focused`]/[`EventHost::units`] need to
/// answer, the backend's paint surface for [`EventHost::text_surface`],
/// and an outbox for everything else.
///
/// `currently_focused` is a [`crate::focus::FocusAddress`] — sourced from
/// [`crate::Backend::focus_tree`], which carries a composite widget's
/// own sub-target — so [`EventHost::is_focused`] can tell its
/// individually-addressed children apart instead of answering every
/// `sub` identically for one focused id.
struct WidgetEventHost<'a> {
    currently_focused: Option<crate::focus::FocusAddress>,
    units: Units,
    intents: &'a mut WidgetHostIntents,
    text_surface: Option<&'a mut dyn crate::PaintSurface>,
}

impl EventHost for WidgetEventHost<'_> {
    fn is_focused(&self, id: &WidgetId, sub: Option<crate::interactive::SubTarget>) -> bool {
        self.currently_focused == Some((*id, sub))
    }

    fn request_focus(&mut self, id: &WidgetId, sub: Option<crate::interactive::SubTarget>) {
        self.intents.focus_request = Some((*id, sub));
    }

    fn capture_pointer(&mut self, id: &WidgetId) {
        self.intents.capture_request = Some(Some(*id));
    }

    fn release_pointer(&mut self) {
        self.intents.capture_request = Some(None);
    }

    fn set_cursor(&mut self, cursor: PointerShape) {
        self.intents.cursor_request = Some(cursor);
    }

    fn request_redraw(&mut self) {
        self.intents.redraw = true;
    }

    fn emit(&mut self, event: UiEvent) {
        self.intents.emitted.push(event);
    }

    fn units(&self) -> Units {
        self.units
    }

    fn text_surface(&mut self) -> Option<&mut dyn crate::PaintSurface> {
        let surface: &mut dyn crate::PaintSurface = self.text_surface.as_deref_mut()?;
        Some(surface)
    }
}

/// Call `node.widget`'s [`crate::primitive::DynWidget::handle`] against `routed`, applying
/// every [`EventHost`] side effect ([`EventHost::request_focus`],
/// [`EventHost::capture_pointer`]/`release_pointer`,
/// [`EventHost::set_cursor`], [`EventHost::emit`]) to `backend`/`app`
/// afterward, then translates the outcome:
///
/// - [`Handled::Event`] — the widget's action, already turned into a
///   [`UiEvent`] by [`crate::interactive::WidgetAction::into_ui_event`] —
///   is routed through `app.handle`, same as every other synthetic
///   `UiEvent` [`preprocess_event`]'s other steps dispatch. This is the
///   "bubbling" half of the contract: a widget that *does* produce a
///   semantic event hands it up to the app exactly the way a DOM event
///   bubbles from a target to its listeners.
/// - [`Handled::Consumed`] — the widget changed its own state with
///   nothing further to route; `Some(`[`EventOutcome::Redraw`]`)`.
/// - [`Handled::Ignored`] — "not mine";
///   [`WidgetRouteOutcome::Bubble`], so the event bubbles down to
///   `preprocess_event`'s remaining steps (and eventually `app.handle` with
///   the *original*, un-routed event) exactly as if this widget didn't
///   exist. Bubbling is *not* the same as producing no `Reaction`, though:
///   a widget can answer `Ignored` having already called
///   [`EventHost::emit`], and the merged `Reaction` from those emitted
///   events rides back as `Bubble`'s payload rather than being dropped —
///   otherwise an `Exit` or a short `RedrawAfter` deadline one of them
///   asked for would be silently swallowed by the very arm that means
///   "carry on as if I weren't here".
///
/// `state`/`layout` are resolved fresh for this one call:
/// [`crate::widget_state::WidgetStateStore::state_for`] for the former
/// (created via [`crate::primitive::DynWidget::new_state`] on first use, then persisted —
/// see that store's own doc), [`crate::primitive::DynWidget::layout`] against `node.rect`
/// for the latter (cheap to recompute; `Interactive`'s whole contract is
/// that `Self::Layout` is already the value [`crate::primitive::DynWidget::paint`] would
/// have used this frame).
fn dispatch_widget_routed_event<B, A>(
    id: WidgetId,
    rect: crate::event::Rect,
    widget: &dyn crate::primitive::DynWidget,
    routed: &RoutedEvent,
    backend: &mut B,
    app: &mut A,
) -> WidgetRouteOutcome
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    dispatch_widget_press(id, rect, widget, routed, backend, app).0
}

/// How a node answered a routed event: the [`Handled`] variant it
/// returned, and whether it took the pointer capture while doing so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeAnswer {
    /// It reported a semantic event.
    Event,
    /// It consumed the event without reporting one.
    Consumed { captured: bool },
    /// It declined the event.
    Ignored,
}

impl NodeAnswer {
    /// Whether this answer to a press keeps it from an enclosing
    /// clickable container. A reported event, a taken capture (a press
    /// that starts a drag or a press-and-release gesture) and a focus
    /// target's press all claim it. A passive node that is no focus
    /// target and consumed the press without reporting anything (a
    /// plain label) does not, nor does one that declined it.
    fn claims_press(self, focusable: bool) -> bool {
        match self {
            Self::Event => true,
            Self::Consumed { captured } => captured || focusable,
            Self::Ignored => false,
        }
    }
}

/// [`dispatch_widget_routed_event`], also returning how the node
/// answered, for the press arms that fall back to a clickable container.
fn dispatch_widget_press<B, A>(
    id: WidgetId,
    rect: crate::event::Rect,
    widget: &dyn crate::primitive::DynWidget,
    routed: &RoutedEvent,
    backend: &mut B,
    app: &mut A,
) -> (WidgetRouteOutcome, NodeAnswer)
where
    B: PreprocessBackend + crate::Backend,
    A: AppLogic,
{
    // Built by the same helper
    // [`crate::backend::DrawsPrimitives::draw_primitive`] uses, so the
    // scalars — including `line_height`'s row-height floor — match the
    // paint pass exactly.
    let units = crate::backend::primitive_layout_ctx(backend).units();
    // The same measurer, style and recorded paint state
    // [`crate::backend::DrawsPrimitives::draw_dyn`] laid the widget out
    // with, so this hit-test runs against the geometry that was painted —
    // text measured as it was drawn, rows shifted by the scroll they
    // were drawn at.
    let layout = crate::backend::layout_like_paint(&*backend, widget, rect);
    let currently_focused = backend.focus_tree().focused().copied();

    let mut intents = WidgetHostIntents::default();
    let text_surface = backend.paint_surface();
    let outcome = crate::widget_state::with_widget_states(|states| {
        let state = states.state_for(id, widget);
        let mut host = WidgetEventHost {
            currently_focused,
            units,
            intents: &mut intents,
            text_surface,
        };
        let mut cx = EventCx::new(id, &mut host);
        widget.handle(state, routed, &*layout, &mut cx)
    });

    if let Some((focus_id, sub)) = intents.focus_request {
        // Set the tree directly with the widget's own `sub` — letting a
        // composite widget request focus for one of its own children
        // precisely, which `Backend::set_focus`'s flat `WidgetId`
        // signature can't express.
        backend.focus_tree_mut().set_focus(Some((focus_id, sub)));
    }
    let captured = matches!(intents.capture_request, Some(Some(_)));
    if let Some(capture) = intents.capture_request {
        if let Some(routing) = backend.widget_routing_mut() {
            routing.captured = capture;
        }
    }
    if let Some(cursor) = intents.cursor_request {
        backend.set_cursor(cursor);
    }
    // Every `Reaction` produced while applying this one routed event — one
    // per `EventHost::emit`ed extra `UiEvent`, plus whichever of
    // `Handled::Event`'s own dispatch or `Handled::Consumed`'s `Redraw`
    // baseline applies — is folded with `Reaction::merge`, never
    // last-write-wins: an `Exit` from an earlier emitted event must not be
    // overwritten by a later `Continue`, and `Handled::Consumed`'s `Redraw`
    // must survive a `Continue` from an emitted event the same way
    // `control/mod.rs`'s batch dispatch already folds multiple `Reaction`s
    // from one gesture.
    let mut extra_reaction = EventOutcome::Continue;
    for extra in intents.emitted {
        extra_reaction = extra_reaction.merge(app.handle(extra, backend));
    }

    // `Handled::Ignored` bubbles, but it carries `extra_reaction` with it
    // instead of discarding it: "this widget didn't claim the event" and
    // "nothing happened while it decided that" are different statements,
    // and only the first one is what `Ignored` means. Whatever the emitted
    // events produced is merged into `preprocess_event`'s final `Reaction`
    // via `WidgetRouteOutcome::Bubble` — the same channel a hover
    // Enter/Leave repaint already travels back on — so the original,
    // un-routed event still reaches every later step and `app.handle`.
    // The content the input just brought into view
    // (`Interactive::data_requested`), asked against a layout of the state
    // `handle` wrote and delivered after the widget's own event.
    let requested = if matches!(outcome, Handled::Ignored) {
        None
    } else {
        let after = crate::backend::layout_like_paint(&*backend, widget, rect);
        crate::widget_state::with_widget_states(|states| {
            let state = states.state_for(id, widget);
            widget.data_requested(state, &*after)
        })
    };
    let answer = match &outcome {
        Handled::Event(_) => NodeAnswer::Event,
        Handled::Consumed => NodeAnswer::Consumed { captured },
        Handled::Ignored => NodeAnswer::Ignored,
    };
    let result = match outcome {
        Handled::Event(ui_event) => {
            WidgetRouteOutcome::Claimed(extra_reaction.merge(app.handle(ui_event, backend)))
        }
        Handled::Consumed => {
            WidgetRouteOutcome::Claimed(extra_reaction.merge(EventOutcome::Redraw))
        }
        Handled::Ignored => WidgetRouteOutcome::Bubble(extra_reaction),
    };
    let result = match (result, requested) {
        (WidgetRouteOutcome::Claimed(outcome), Some(requested)) => {
            WidgetRouteOutcome::Claimed(outcome.merge(app.handle(requested, backend)))
        }
        (result, _) => result,
    };

    // `EventHost::request_redraw` is a request made *during* `handle`,
    // independent of which of the three outcomes above it ended up
    // returning — force at least a `Redraw` the same way `preprocess_event`'s
    // own `force_redraw` does for `TextSelectionChanged`/`DpiChanged`,
    // but only when this step actually claimed the event: a bubbled
    // `Ignored` must still mean "carry on as if this step didn't run", and
    // upgrading its payload would repaint on a widget's behalf for an
    // event it explicitly declined.
    let result = match result {
        WidgetRouteOutcome::Claimed(outcome) if intents.redraw => {
            WidgetRouteOutcome::Claimed(match outcome {
                EventOutcome::Continue | EventOutcome::RedrawAfter(_) => EventOutcome::Redraw,
                other => other,
            })
        }
        other => other,
    };
    (result, answer)
}

/// [`AppLogic::extra_tab_stops`], defensively deduped by id — the one tab
/// order every caller in this module cycles/scans.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
fn all_tab_stops<A: AppLogic>(app: &A, area: A::AreaId) -> Vec<(WidgetId, crate::event::Rect)> {
    let mut stops = app.extra_tab_stops(area);
    // A duplicate id would otherwise land twice in the cycled order,
    // shortening the effective cycle by one and stranding a later stop
    // unreachable — `FocusTree::step` resolves the *current* position by
    // its first match. Keep the first occurrence and drop any later
    // duplicate.
    let mut seen = std::collections::HashSet::new();
    stops.retain(|(id, _)| seen.insert(*id));
    stops
}

/// The screen [`Rect`] the focus ring traces this frame, or `None` — the
/// per-frame lookup every runner (`gtk::run`, `macos::run`, `win::run`,
/// `tui::run`) performs just before painting the focus-ring convention.
///
/// The focused id (`backend.focus_tree().focused()`) must be a stop this
/// frame: one of [`all_tab_stops`], or a node of [`AppLogic::frame_tree`]
/// that takes focus. When the widget painted through the widget contract
/// this frame, its recorded [`crate::interactive::FocusIndicator`] decides the
/// rect — the control's own extent rather than its whole layout cell, or
/// no ring at all for a widget that shows its own focus
/// ([`crate::primitive::painted_focus_ring`]); otherwise the stop's rect.
///
/// Returns `None` when nothing is focused, when the focused id isn't a
/// stop this frame (e.g. it scrolled out of view), when the widget draws
/// its own focus, and when [`FocusTree::is_focus_visible`] is `false` — a
/// click (`set_focus`) focuses without showing the ring; only a keyboard
/// move (`focus_next`/`focus_prev`) or an explicit `set_focus_visible(true)`
/// does. Callers skip `Backend::draw_focus_ring` for the frame in each case.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub(crate) fn focused_stop_rect<B, A>(
    backend: &B,
    app: &A,
    area: A::AreaId,
) -> Option<crate::event::Rect>
where
    B: crate::Backend,
    A: AppLogic,
{
    if !backend.focus_tree().is_focus_visible() {
        return None;
    }
    let id = backend.focus_tree().focused()?.0;
    let stop = all_tab_stops(app, area)
        .into_iter()
        .find(|(stop_id, _)| *stop_id == id)
        .map(|(_, rect)| rect)
        .or_else(|| {
            app.frame_tree(area)
                .find(&id)
                .filter(|node| !matches!(node.widget.focus(), FocusSpec::None))
                .map(|node| node.rect)
        })?;
    crate::primitive::painted_focus_ring(&id).unwrap_or(Some(stop))
}

/// Trailing-edge debounce settle window for `WindowResized` dispatch.
///
/// A live terminal/window edge-drag delivers a burst of resize
/// notifications (tens per second). Apps with PTY-backed side effects
/// (`TerminalApp::handle` → `TerminalSession::resize` → SIGWINCH) were
/// resizing the child shell on *every* intermediate size. A shell's
/// line-editor (readline/zle) redraws its prompt for the width it was
/// SIGWINCH'd with; if the grid is reflowed to a *different* width
/// before that redraw is parsed, the cursor-relative bytes land in the
/// wrong columns and scatter duplicated prompt fragments that stick
/// until the next resize.
///
/// All four runners coalesce the burst and dispatch a single
/// `WindowResized` at the final settled size once no new resize has
/// arrived for this interval. Painting stays live throughout in all —
/// each runner's frame/draw callback re-reads the real surface size
/// every frame regardless of whether the debounced event has fired yet.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    all(feature = "win", target_os = "windows"),
    all(feature = "macos", target_os = "macos")
))]
pub(crate) const RESIZE_SETTLE: Duration = Duration::from_millis(120);

/// Fallback idle-poll bound for backends that keep a coarse "call `tick`
/// even with nothing scheduled" cadence — TUI, GTK, macOS, and Windows.
///
/// TUI and GTK used to poll unconditionally (TUI every 16ms and GTK every
/// 33ms) — burning CPU waking a fully idle app 60–30 times a second.
/// [`crate::runner::Reaction::RedrawAfter`] +
/// [`crate::backend::Backend::request_frame_in`] replace that for any app
/// that opts in with a *precise* scheduled wake, but this constant stays
/// as the ceiling for apps that don't: an idle-poll fallback is still
/// needed because at least one existing behavior relies on `tick` being
/// called periodically with no explicit request — `examples/common/
/// terminal_app.rs`'s embedded terminal notices new PTY output by
/// polling from `tick`, and that background reader thread has no
/// `Backend::waker` wired to it. 250ms is a deliberate, order-of-magnitude
/// reduction from both old constants (6x fewer wakes than TUI's 16ms, 7x
/// fewer than GTK's 33ms) while keeping that fallback path — and
/// `Backend::waker`'s own latency on TUI specifically, which has no
/// native way to interrupt a blocked `crossterm::event::poll` early, see
/// that method's doc — bounded to a quarter second instead of unbounded.
///
/// **macOS and Windows** have no other cadence of their own: on both,
/// `AppLogic::tick` otherwise only ever runs off a
/// [`crate::backend::Backend::request_frame_in`] deadline or a native
/// event, so a host that queues deferred work (a file dialog request, a
/// dirty-frame flag) with no further input would have it stranded
/// forever without this fallback. Both platforms install a repeating
/// timer at this same ceiling to ensure periodic `tick` calls.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    all(feature = "macos", target_os = "macos"),
    all(feature = "win", target_os = "windows")
))]
pub(crate) const IDLE_POLL_CEILING: Duration = Duration::from_millis(250);

/// Trailing-edge resize-event coalescing: stores the most recent
/// viewport from a burst of resize events, superseding any earlier one,
/// until the caller decides the burst has settled and takes it.
///
/// Mechanism-agnostic by design — this struct only coalesces the
/// *value*, not the *timing*. Each backend owns how it decides "has this
/// settled": TUI polls an `Instant` deadline once per loop iteration;
/// macOS cancels and reschedules a one-shot `NSTimer` targeting the view
/// itself per resize; Windows relies on `SetTimer` replacing an
/// already-armed timer of the same id rather than stacking a new one, so
/// a live drag keeps rescheduling the same `WM_TIMER`. GTK cancels and
/// reschedules a `glib::SourceId` timer per resize and doesn't need this
/// struct at all, since GLib's timer already gives it exactly-once-after-
/// settle semantics and it re-reads the DA's live size at fire time
/// rather than storing a pending value.
#[cfg(any(
    feature = "tui",
    all(feature = "win", target_os = "windows"),
    all(feature = "macos", target_os = "macos")
))]
pub(crate) struct ResizeDebouncer {
    pending: Option<Viewport>,
}

#[cfg(any(
    feature = "tui",
    all(feature = "win", target_os = "windows"),
    all(feature = "macos", target_os = "macos")
))]
impl ResizeDebouncer {
    /// No resize pending.
    pub(crate) const fn new() -> Self {
        Self { pending: None }
    }

    /// Record a new resize, superseding any not-yet-settled one.
    pub(crate) fn note(&mut self, viewport: Viewport) {
        self.pending = Some(viewport);
    }

    /// Take the pending viewport, if any, clearing it. Call once the
    /// caller's own timer has determined the burst settled.
    pub(crate) fn take(&mut self) -> Option<Viewport> {
        self.pending.take()
    }
}

/// TUI's [`Backend::request_frame_in`] bookkeeping.
///
/// TUI has no native run loop of its own to arm a timer against — its
/// "event loop" is [`tui::run::run_inner`]'s own `loop {}` blocking on
/// `crossterm::event::poll(timeout)` — so unlike GTK/macOS/Windows
/// (each of which schedules a real one-shot native timer,
/// `glib::timeout_add_local_once`/`dispatch_after`/`SetTimer`, from
/// inside `Backend::request_frame_in` itself), TUI's implementation just
/// records the deadline here and folds it into the *next* `poll_timeout`
/// call — the run loop is what actually "waits" for it.
///
/// Coalesces to the earliest outstanding deadline: a later call never
/// pushes a sooner one back, matching
/// [`crate::runner::Reaction::RedrawAfter`]'s documented contract.
///
/// `Cell`-based (not a plain field) so every method takes `&self`, not
/// `&mut self` — matching [`Backend::request_frame_in`]'s own `&self`
/// (the same shape as [`Backend::waker`], and required so its GTK/macOS
/// implementations, which need only a *shared* backend reference, and
/// TUI's, which needs to mutate this deadline, can share one trait
/// signature).
///
/// [`Backend::request_frame_in`]: crate::backend::Backend::request_frame_in
/// [`Backend::waker`]: crate::backend::Backend::waker
/// [`tui::run::run_inner`]: crate::tui::run
///
/// Also used by [`crate::win::backend::WinBackend`] —
/// not because Windows lacks a native timer (it has one, `SetTimer`/
/// `WM_TIMER`, armed directly from `WinBackend::request_frame_in`, same
/// as GTK/macOS), but because that real timer is a no-op before
/// `attach_surface` has ever run (no `HWND` to arm it against — see
/// that method's doc), which makes it unobservable from a headless
/// `WinDriver` test that never attaches a live window. `WinBackend`
/// records into this scheduler unconditionally, `hwnd` or not, purely
/// as a test-facing call-count/deadline accessor
/// (`WinBackend::frame_requests`/`pending_frame_delay`) mirroring
/// `TuiBackend`'s — the live Win32 timer arm is untouched and still
/// gated on `hwnd` being `Some`.
#[cfg(any(feature = "tui", feature = "win"))]
pub(crate) struct FrameScheduler {
    deadline: std::cell::Cell<Option<std::time::Instant>>,
    /// Total number of [`Self::request`] calls since construction — the
    /// observable behind [`crate::tui::TuiBackend::frame_requests`]. A
    /// monotonic counter rather than a "was a frame requested" flag
    /// because the behaviour worth testing is the *chained re-arm* (an
    /// app that asks again on every tick while its animation runs, and
    /// stops asking when it finishes); `deadline` alone can't show that,
    /// since coalescing means four requests at the same interval leave
    /// exactly the same deadline one request would.
    requests: std::cell::Cell<u64>,
}

#[cfg(any(feature = "tui", feature = "win"))]
impl FrameScheduler {
    pub(crate) const fn new() -> Self {
        Self {
            deadline: std::cell::Cell::new(None),
            requests: std::cell::Cell::new(0),
        }
    }

    /// Arm (or tighten) the pending deadline to `delay` from now.
    pub(crate) fn request(&self, delay: Duration) {
        self.requests.set(self.requests.get().saturating_add(1));
        let candidate = std::time::Instant::now() + delay;
        self.deadline.set(Some(match self.deadline.get() {
            Some(d) if d <= candidate => d,
            _ => candidate,
        }));
    }

    /// How many times [`Self::request`] has been called since
    /// construction. Never reset — [`Self::clear_if_due`] clears the
    /// deadline, not the count.
    pub(crate) fn requests(&self) -> u64 {
        self.requests.get()
    }

    /// Time remaining until the pending deadline, or `None` when nothing
    /// is armed. Unlike [`Self::poll_timeout`] this doesn't clamp to a
    /// ceiling and doesn't conflate "nothing scheduled" with "scheduled
    /// far out" — the distinction a test needs.
    pub(crate) fn pending_delay(&self) -> Option<Duration> {
        self.deadline
            .get()
            .map(|d| d.saturating_duration_since(std::time::Instant::now()))
    }
}

// TUI is the only backend that needs these two: it has no native run
// loop to arm a timer against (see this type's module doc), so its live
// runner has to fold the pending deadline into its own `wait_events`
// timeout (`poll_timeout`) and clear it itself once due
// (`clear_if_due`). GTK/macOS/Windows arm a real native timer directly
// from `request_frame_in` instead and never call either — under a
// `win`-only build (no `tui`) these would be unused and trip `dead_code`
// under this crate's workflow-wide `-D warnings`.
#[cfg(feature = "tui")]
impl FrameScheduler {
    /// How long the run loop may safely block in `wait_events` before it
    /// needs to re-check state: the time remaining until the pending
    /// deadline, clamped to `ceiling` — or `ceiling` itself if nothing is
    /// pending.
    pub(crate) fn poll_timeout(&self, ceiling: Duration) -> Duration {
        match self.deadline.get() {
            Some(d) => d
                .saturating_duration_since(std::time::Instant::now())
                .min(ceiling),
            None => ceiling,
        }
    }

    /// Clear the deadline if it has passed. Call once per loop iteration
    /// right after `wait_events` returns, *before* dispatching that
    /// batch's events or calling `tick` — so a fresh `request` made from
    /// either can't be immediately clobbered by this clearing a deadline
    /// it already fired.
    pub(crate) fn clear_if_due(&self) {
        if self
            .deadline
            .get()
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            self.deadline.set(None);
        }
    }
}

/// Thread-safe inbox for [`UiEvent::User`] payloads.
///
/// Every backend's own event queue — `GtkBackend::events` /
/// `MacBackend::events` / `WinBackend::events`, all
/// `Rc<RefCell<VecDeque<UiEvent>>>` — is deliberately `!Send`: nothing
/// outside the owning thread can touch it. `UserEventQueue` is the
/// `Send + Sync` staging area a background thread *can* touch. Each
/// backend owns one `Arc<Self>`, clones it into the closure
/// [`crate::Backend::waker`] hands out, and drains it back into
/// `UiEvent::User` on the owning thread — the same place it already
/// drains its native event source (TUI's `poll_events`/`wait_events`;
/// GTK/macOS/Windows' live dispatch path).
///
/// TUI is the only backend that can drain this purely by polling more
/// often — see `Backend::waker`'s doc for why GTK/macOS/Windows also need
/// a native "run this on the UI thread" nudge (`glib::MainContext::invoke`,
/// `dispatch2::DispatchQueue::main`, `PostMessageW`) alongside the queue
/// itself.
///
/// **Nothing `!Send` is stored here or anywhere else on the `waker()`
/// path in this module.** The nudge a backend schedules needs a handle to
/// something the UI thread owns, and every such handle (`Rc<RefCell<_>>`,
/// a GTK/GObject wrapper) is `!Send`. Each backend keeps that handle on
/// its own side of the boundary rather than smuggling it through a
/// hand-rolled `unsafe impl Send` wrapper here:
/// - **GTK** parks the `Rc<dyn Fn()>` in a thread-local keyed by an
///   integer id (`gtk::backend::WAKE_CALLBACKS`) and lets `waker()`'s
///   closure carry only the id.
/// - **macOS** uses upstream `dispatch2::MainThreadBound`, which carries
///   an `MainThreadMarker` proof and re-dispatches its own `Drop` back to
///   the main thread.
/// - **Windows** needs no indirection at all: `wndproc` already holds the
///   app/backend state when the posted `WM_QUADRAUI_USER_EVENT` is
///   dispatched.
///
/// An earlier approach did have `MainThreadBound` here — a bare
/// `unsafe impl Send/Sync` over an `Rc`. It was removed rather than
/// repaired: with the derived `Drop` it raced `Rc`'s non-atomic refcount
/// whenever the last handle died on a background thread, and forwarding
/// that drop back through `MainContext::invoke` traded the race for a
/// hang any time the GTK main loop wasn't running to dispatch the
/// forwarded drop. Don't reintroduce it; keep `!Send` state on the thread
/// that owns it.
pub(crate) struct UserEventQueue {
    inbox: std::sync::Mutex<
        std::collections::VecDeque<std::sync::Arc<dyn std::any::Any + Send + Sync>>,
    >,
}

impl UserEventQueue {
    pub(crate) fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            inbox: std::sync::Mutex::new(std::collections::VecDeque::new()),
        })
    }

    /// Push one payload. Called from the closure `Backend::waker` hands
    /// out — may run on any thread, including the owning one.
    pub(crate) fn push(&self, payload: std::sync::Arc<dyn std::any::Any + Send + Sync>) {
        // A poisoned lock means some other thread panicked while holding
        // it; recovering the inner guard is safe here since a
        // `VecDeque::push_back` can't leave the queue torn.
        let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        inbox.push_back(payload);
    }

    /// Drain every queued payload into `UiEvent::User`, appended to `out`
    /// in FIFO order. Called on the backend's owning thread only.
    pub(crate) fn drain_into(&self, out: &mut Vec<UiEvent>) {
        let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(
            inbox
                .drain(..)
                .map(|payload| UiEvent::User(crate::event::UserPayload::from_arc(payload))),
        );
    }
}

#[cfg(test)]
mod user_event_queue_tests {
    use super::UserEventQueue;
    use crate::UiEvent;
    use std::sync::Arc;

    #[test]
    fn drain_into_is_empty_when_nothing_pushed() {
        let q = UserEventQueue::new();
        let mut out = Vec::new();
        q.drain_into(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn push_then_drain_round_trips_fifo() {
        let q = UserEventQueue::new();
        q.push(Arc::new(1_i32));
        q.push(Arc::new(2_i32));

        let mut out = Vec::new();
        q.drain_into(&mut out);
        assert_eq!(out.len(), 2);
        let values: Vec<i32> = out
            .iter()
            .map(|ev| match ev {
                UiEvent::User(payload) => *payload.downcast_ref::<i32>().unwrap(),
                other => panic!("expected UiEvent::User, got {other:?}"),
            })
            .collect();
        assert_eq!(values, vec![1, 2], "payloads must drain in push order");

        // Draining clears the queue.
        let mut out2 = Vec::new();
        q.drain_into(&mut out2);
        assert!(out2.is_empty());
    }

    /// A payload pushed from a background thread must be observable on
    /// another thread via `drain_into` — this is the plumbing every
    /// backend's `waker()` closure relies on.
    #[test]
    fn push_from_background_thread_is_observed_after_join() {
        let q = UserEventQueue::new();
        let q2 = Arc::clone(&q);
        let handle = std::thread::spawn(move || {
            q2.push(Arc::new("from background".to_string()));
        });
        handle.join().unwrap();

        let mut out = Vec::new();
        q.drain_into(&mut out);
        assert_eq!(out.len(), 1);
        match &out[0] {
            UiEvent::User(payload) => {
                assert_eq!(
                    payload.downcast_ref::<String>().map(String::as_str),
                    Some("from background")
                );
            }
            other => panic!("expected UiEvent::User, got {other:?}"),
        }
    }
}

// `ReactionSink` / `apply_outcome` only exist under the same gate as their
// definitions above (`gtk`, or `macos` on a real macOS host) — see those
// items' doc comments for why. Kept as a separate `mod` (rather than
// `#[cfg(test)]` alone on each `#[test]` fn) so a `tui`-only `cargo test`
// doesn't try to compile a `RecordingSink` against a trait that isn't
// there.
#[cfg(all(
    test,
    any(feature = "gtk", all(feature = "macos", target_os = "macos"))
))]
mod reaction_sink_tests {
    use super::*;

    struct RecordingSink {
        redraws: std::cell::Cell<u32>,
        exits: std::cell::Cell<u32>,
        frame_requests: std::cell::RefCell<Vec<Duration>>,
    }

    impl RecordingSink {
        fn new() -> Self {
            Self {
                redraws: std::cell::Cell::new(0),
                exits: std::cell::Cell::new(0),
                frame_requests: std::cell::RefCell::new(Vec::new()),
            }
        }
    }

    impl ReactionSink for RecordingSink {
        fn request_redraw(&self) {
            self.redraws.set(self.redraws.get() + 1);
        }
        fn request_exit(&self) {
            self.exits.set(self.exits.get() + 1);
        }
        fn request_frame_in(&self, delay: Duration) {
            self.frame_requests.borrow_mut().push(delay);
        }
    }

    #[test]
    fn apply_outcome_continue_touches_nothing() {
        let sink = RecordingSink::new();
        apply_outcome(EventOutcome::Continue, &sink);
        assert_eq!(sink.redraws.get(), 0);
        assert_eq!(sink.exits.get(), 0);
        assert!(sink.frame_requests.borrow().is_empty());
    }

    #[test]
    fn apply_outcome_redraw_calls_request_redraw() {
        let sink = RecordingSink::new();
        apply_outcome(EventOutcome::Redraw, &sink);
        assert_eq!(sink.redraws.get(), 1);
        assert_eq!(sink.exits.get(), 0);
    }

    #[test]
    fn apply_outcome_exit_calls_request_exit() {
        let sink = RecordingSink::new();
        apply_outcome(EventOutcome::Exit, &sink);
        assert_eq!(sink.redraws.get(), 0);
        assert_eq!(sink.exits.get(), 1);
    }

    /// `RedrawAfter` must reach `request_frame_in`, not
    /// `request_redraw` — the whole point is *not* forcing a repaint now.
    #[test]
    fn apply_outcome_redraw_after_calls_request_frame_in_not_redraw() {
        let sink = RecordingSink::new();
        apply_outcome(EventOutcome::RedrawAfter(Duration::from_millis(100)), &sink);
        assert_eq!(
            sink.redraws.get(),
            0,
            "RedrawAfter must not force an immediate redraw"
        );
        assert_eq!(
            *sink.frame_requests.borrow(),
            vec![Duration::from_millis(100)]
        );
    }
}

// `ResizeDebouncer` exists under `feature = "tui"`, `"win"` (on a real
// Windows host), or `"macos"` (on a real macOS host) — see its doc
// comment for why GTK doesn't need it.
#[cfg(all(
    test,
    any(
        feature = "tui",
        all(feature = "win", target_os = "windows"),
        all(feature = "macos", target_os = "macos")
    )
))]
mod resize_debouncer_tests {
    use super::*;

    #[test]
    fn resize_debouncer_starts_empty() {
        let mut d = ResizeDebouncer::new();
        assert!(d.take().is_none());
    }

    #[test]
    fn resize_debouncer_take_clears_pending() {
        let mut d = ResizeDebouncer::new();
        d.note(Viewport::new(100.0, 50.0, 1.0));
        assert_eq!(d.take(), Some(Viewport::new(100.0, 50.0, 1.0)));
        assert!(d.take().is_none(), "take() must clear the pending value");
    }

    #[test]
    fn resize_debouncer_later_note_supersedes_earlier() {
        let mut d = ResizeDebouncer::new();
        d.note(Viewport::new(100.0, 50.0, 1.0));
        d.note(Viewport::new(200.0, 80.0, 1.0));
        assert_eq!(d.take(), Some(Viewport::new(200.0, 80.0, 1.0)));
    }

    /// A test that drives a burst of resize events and asserts the
    /// dispatched count collapses. Simulates exactly what every native-timer-
    /// driven caller (macOS's `viewFrameDidChange:`, Windows' `WM_SIZE`) does
    /// per event — `note()`, never `take()` — for a burst of intermediate
    /// sizes a live drag would deliver, then fires the settle timer once, the
    /// way `resizeDebounceFired:`/`WM_TIMER` do. However large the burst,
    /// exactly one `WindowResized` worth of dispatch data (the final size)
    /// survives to be taken — the rest never reach `AppLogic::handle` at all,
    /// which is the collapse this debouncer exists to guarantee.
    #[test]
    fn burst_of_resize_events_collapses_to_one_dispatch() {
        let mut d = ResizeDebouncer::new();
        let mut dispatched = 0u32;

        // A live edge-drag burst: many intermediate sizes, no settle
        // between them.
        for i in 1..=50u32 {
            d.note(Viewport::new(i as f32, i as f32, 1.0));
            // No timer fired yet during the burst — nothing to take.
        }

        // The drag settles: the native timer fires exactly once and
        // the caller takes whatever is pending.
        if let Some(viewport) = d.take() {
            dispatched += 1;
            assert_eq!(
                viewport,
                Viewport::new(50.0, 50.0, 1.0),
                "the settled dispatch must carry the final size, not an \
                 intermediate one"
            );
        }

        assert_eq!(
            dispatched, 1,
            "a 50-event resize burst must collapse to exactly one \
             dispatched WindowResized"
        );
        assert!(
            d.take().is_none(),
            "take() must not yield a second dispatch for the same burst"
        );
    }
}

/// `FrameScheduler` exists only under `feature = "tui"` — see its doc for
/// why GTK/macOS/Windows use a real native one-shot timer instead.
#[cfg(all(test, feature = "tui"))]
mod frame_scheduler_tests {
    use super::*;

    #[test]
    fn no_request_polls_the_full_ceiling() {
        let s = FrameScheduler::new();
        assert_eq!(
            s.poll_timeout(Duration::from_millis(250)),
            Duration::from_millis(250)
        );
    }

    #[test]
    fn a_request_shorter_than_the_ceiling_shortens_the_poll_timeout() {
        let s = FrameScheduler::new();
        s.request(Duration::from_millis(10));
        // The exact remaining duration is timing-sensitive (a few
        // microseconds elapse between `request` and `poll_timeout`), but
        // it must be positive and well under the ceiling.
        let timeout = s.poll_timeout(Duration::from_millis(250));
        assert!(
            timeout <= Duration::from_millis(10) && timeout > Duration::ZERO,
            "expected a short bounded timeout, got {timeout:?}"
        );
    }

    #[test]
    fn a_request_longer_than_the_ceiling_is_clamped_to_it() {
        let s = FrameScheduler::new();
        s.request(Duration::from_secs(10));
        assert_eq!(
            s.poll_timeout(Duration::from_millis(250)),
            Duration::from_millis(250)
        );
    }

    /// A later, *sooner* request must win — the earliest deadline always
    /// governs, matching `Reaction::RedrawAfter`'s documented contract.
    #[test]
    fn coalesces_to_the_earliest_deadline() {
        let s = FrameScheduler::new();
        s.request(Duration::from_secs(10));
        s.request(Duration::from_millis(5));
        let timeout = s.poll_timeout(Duration::from_secs(60));
        assert!(
            timeout <= Duration::from_millis(5),
            "a sooner request must shorten the deadline, got {timeout:?}"
        );
    }

    /// A later, *later* request must not push a sooner one back.
    #[test]
    fn a_later_looser_request_does_not_override_a_sooner_one() {
        let s = FrameScheduler::new();
        s.request(Duration::from_millis(5));
        s.request(Duration::from_secs(10));
        let timeout = s.poll_timeout(Duration::from_secs(60));
        assert!(
            timeout <= Duration::from_millis(5),
            "the earlier, sooner deadline must still govern, got {timeout:?}"
        );
    }

    #[test]
    fn clear_if_due_is_a_noop_before_the_deadline() {
        let s = FrameScheduler::new();
        s.request(Duration::from_secs(60));
        s.clear_if_due();
        // Still armed — the ceiling-clamped timeout stays short of the
        // ceiling (i.e. governed by the still-pending deadline), not the
        // full ceiling a cleared scheduler would report.
        assert!(s.poll_timeout(Duration::from_millis(1)) <= Duration::from_millis(1));
        assert!(s.deadline.get().is_some());
    }

    #[test]
    fn clear_if_due_clears_a_past_deadline() {
        let s = FrameScheduler::new();
        // A zero-length request is due immediately.
        s.request(Duration::ZERO);
        std::thread::sleep(Duration::from_millis(1));
        s.clear_if_due();
        assert!(s.deadline.get().is_none());
        assert_eq!(
            s.poll_timeout(Duration::from_millis(250)),
            Duration::from_millis(250)
        );
    }

    /// With nothing scheduled, the number of wake-ups over a fixed interval
    /// is bounded by the (much coarser) idle ceiling, not the unconditional
    /// 16ms poll: this verifies the tighter wake bound against the idle
    /// polling ceiling.
    #[test]
    fn idle_wakeups_over_one_second_are_bounded_by_the_ceiling_not_the_old_16ms_poll() {
        let s = FrameScheduler::new();
        let ceiling = IDLE_POLL_CEILING;
        let interval = Duration::from_secs(1);

        let old_poll_timeout_ms = 16u128; // pre-#832 `tui::run::POLL_TIMEOUT`
        let old_wakeups = interval.as_millis() / old_poll_timeout_ms;
        let new_wakeups = interval.as_millis() / s.poll_timeout(ceiling).as_millis();

        assert_eq!(old_wakeups, 62, "sanity check on the pre-#832 baseline");
        assert!(
            new_wakeups < old_wakeups / 4,
            "expected the new idle ceiling ({ceiling:?}) to cut wakeups \
             over {interval:?} to well under a quarter of the old \
             unconditional-poll baseline ({old_wakeups}); got {new_wakeups}"
        );
    }
}

/// [`EventOutcome::merge`] — the fix for a review finding: every
/// batch-dispatch loop across all backends used to keep the *first*
/// non-`Continue` outcome seen in a batch rather than the *earliest*
/// `RedrawAfter` deadline, which could silently drop a shorter, more
/// urgent wake requested by a later event in the same batch. These tests
/// pin the corrected, order-independent semantics directly, since the
/// batches that would exercise this in a live runner (multiple synthetic
/// events from one drag gesture, each separately requesting a different
/// `RedrawAfter`) are awkward to synthesize end-to-end.
#[cfg(test)]
mod event_outcome_merge_tests {
    use super::*;

    #[test]
    fn exit_beats_everything_either_order() {
        assert!(matches!(
            EventOutcome::Continue.merge(EventOutcome::Exit),
            EventOutcome::Exit
        ));
        assert!(matches!(
            EventOutcome::Exit.merge(EventOutcome::Redraw),
            EventOutcome::Exit
        ));
        assert!(matches!(
            EventOutcome::RedrawAfter(Duration::from_millis(5)).merge(EventOutcome::Exit),
            EventOutcome::Exit
        ));
    }

    #[test]
    fn redraw_beats_redraw_after_either_order() {
        assert!(matches!(
            EventOutcome::RedrawAfter(Duration::from_millis(5)).merge(EventOutcome::Redraw),
            EventOutcome::Redraw
        ));
        assert!(matches!(
            EventOutcome::Redraw.merge(EventOutcome::RedrawAfter(Duration::from_millis(5))),
            EventOutcome::Redraw
        ));
    }

    #[test]
    fn continue_is_the_identity() {
        assert!(matches!(
            EventOutcome::Continue.merge(EventOutcome::Continue),
            EventOutcome::Continue
        ));
        assert!(matches!(
            EventOutcome::Continue.merge(EventOutcome::RedrawAfter(Duration::from_millis(5))),
            EventOutcome::RedrawAfter(d) if d == Duration::from_millis(5)
        ));
    }

    /// The actual regression: a shorter deadline arriving *after* a longer
    /// one in the same batch must still win — "first wins" would have kept
    /// the 100ms request and dropped the 5ms one.
    #[test]
    fn two_redraw_afters_keep_the_earlier_deadline_regardless_of_arrival_order() {
        let long = EventOutcome::RedrawAfter(Duration::from_millis(100));
        let short = EventOutcome::RedrawAfter(Duration::from_millis(5));

        assert!(matches!(
            long.merge(short),
            EventOutcome::RedrawAfter(d) if d == Duration::from_millis(5)
        ));
        assert!(matches!(
            short.merge(long),
            EventOutcome::RedrawAfter(d) if d == Duration::from_millis(5)
        ));
    }
}

/// End-to-end proof of the widget-contract routing engine (step 2 of
/// [`preprocess_event`]) against a real [`crate::tui::TuiBackend`] — the
/// "TUI-proven" half of this module's widget routing. Exercises the exact
/// scenarios the engine exists for: click→focus, key→state-change→
/// semantic event, hover→Enter/Leave, a modal blocking all of the above,
/// and [`crate::a11y::route_widget_action`] producing the identical
/// semantic event a direct keystroke would.
#[cfg(all(test, feature = "tui"))]
mod widget_routing_tests {
    use super::*;
    use crate::a11y::{A11yInfo, A11yPrimitive};
    use crate::event::Rect;
    use crate::interactive::{Interactive, WidgetAction};
    use crate::primitive::{LayoutCtx, Primitive};
    use crate::runner::Reaction;
    use crate::tui::TuiBackend;
    use crate::Backend;

    const COUNTER_RECT: Rect = Rect::new(0.0, 0.0, 10.0, 3.0);

    /// Mirrors `crate::interactive`'s own `Counter` test fixture, extended
    /// with a `hovered` flag so [`PointerKind::Enter`]/[`PointerKind::Leave`]
    /// are independently observable from `count`.
    #[derive(Debug)]
    struct Counter {
        id: WidgetId,
    }

    #[derive(Debug, Default, Clone, PartialEq)]
    struct CounterState {
        count: i32,
        hovered: bool,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Activated;

    impl WidgetAction for Activated {
        fn into_ui_event(self, id: WidgetId) -> UiEvent {
            UiEvent::DoubleClick {
                widget: Some(id),
                button: crate::MouseButton::Left,
                position: Point::default(),
            }
        }
    }

    impl A11yPrimitive for Counter {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for Counter {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }
    }

    impl Interactive for Counter {
        type State = CounterState;
        type Action = Activated;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Stop
        }

        fn handle(
            &self,
            state: &mut CounterState,
            event: &RoutedEvent,
            _layout: &Rect,
            cx: &mut EventCx,
        ) -> Handled<Activated> {
            use crate::event::NamedKey;
            match event {
                // Shift-click: emits an extra `UiEvent` the test app maps
                // to `Reaction::Continue`, then answers `Consumed` — the
                // `dispatch_widget_routed_event` merge-not-last-write-wins
                // regression fixture (see
                // `consumed_merges_with_an_emitted_events_reaction_not_last_write_wins`).
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(_),
                    mods,
                    ..
                } if mods.shift => {
                    cx.emit(UiEvent::MouseMoved {
                        position: Point::default(),
                        buttons: Default::default(),
                    });
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(_),
                    ..
                } => {
                    state.count += 1;
                    cx.request_redraw();
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::DoubleClick(_),
                    ..
                } => Handled::Event(Activated),
                RoutedEvent::Pointer {
                    kind: PointerKind::Enter,
                    ..
                } => {
                    state.hovered = true;
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Leave,
                    ..
                } => {
                    state.hovered = false;
                    Handled::Consumed
                }
                RoutedEvent::Key(KeyEvent {
                    key: Key::Named(NamedKey::Up),
                    ..
                }) => {
                    state.count += 1;
                    Handled::Consumed
                }
                RoutedEvent::Key(KeyEvent {
                    key: Key::Named(NamedKey::Down),
                    ..
                }) => {
                    state.count -= 1;
                    Handled::Consumed
                }
                RoutedEvent::Key(KeyEvent {
                    key: Key::Named(NamedKey::Enter),
                    ..
                }) => Handled::Event(Activated),
                RoutedEvent::Action(crate::a11y::A11yAction::Click) => Handled::Event(Activated),
                // The three arms below drive `EventHost::emit`'s reaction
                // merging through the `Handled::Ignored` and
                // `Handled::Event` arms: each emits one or two marker
                // `UiEvent::TextCopied`s, which `CounterApp::handle`
                // decodes into a specific `Reaction`, so the merge is
                // observable from what widget routing hands back rather
                // than only from a `Reaction::merge` unit test.
                RoutedEvent::Key(KeyEvent {
                    key: Key::Named(NamedKey::Escape),
                    ..
                }) => {
                    cx.emit(UiEvent::TextCopied("exit-marker".into()));
                    Handled::Ignored
                }
                RoutedEvent::Key(KeyEvent {
                    key: Key::Char('e'),
                    ..
                }) => {
                    cx.emit(UiEvent::TextCopied("exit-marker".into()));
                    Handled::Event(Activated)
                }
                RoutedEvent::Key(KeyEvent {
                    key: Key::Char('b'),
                    ..
                }) => {
                    cx.emit(UiEvent::TextCopied("redraw-after:100".into()));
                    cx.emit(UiEvent::TextCopied("redraw-after:5".into()));
                    Handled::Ignored
                }
                _ => Handled::Ignored,
            }
        }
    }

    fn counter_tree(id: WidgetId) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(id, COUNTER_RECT, Box::new(Counter { id }));
        tree
    }

    /// An [`AppLogic`] whose only widget is one [`Counter`], and which
    /// records every [`UiEvent`] `handle` receives — the "did the semantic
    /// event actually bubble to the app" half of each assertion below.
    struct CounterApp {
        id: WidgetId,
        received: Vec<UiEvent>,
    }

    impl AppLogic for CounterApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::Backend, _area: ()) {}

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            // `MouseMoved` answers `Continue` on purpose — the widget
            // routing engine's hover-redraw merge test below relies on
            // this being the *only* source of `Reaction::Continue` in the
            // batch, so a `Redraw` observed for that event can only have
            // come from the hover Enter/Leave dispatch's own outcome.
            //
            // `TextCopied` carries the markers `Counter::handle`'s
            // `cx.emit` arms produce, decoded here into the specific
            // `Reaction` each test wants that emitted event to contribute
            // to the merge.
            let reaction = match &event {
                UiEvent::MouseMoved { .. } => Reaction::Continue,
                UiEvent::TextCopied(text) if text == "exit-marker" => Reaction::Exit,
                UiEvent::TextCopied(text) => text
                    .strip_prefix("redraw-after:")
                    .and_then(|ms| ms.parse::<u64>().ok())
                    .map_or(Reaction::Redraw, |ms| {
                        Reaction::RedrawAfter(Duration::from_millis(ms))
                    }),
                _ => Reaction::Redraw,
            };
            self.received.push(event);
            reaction
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            counter_tree(self.id)
        }
    }

    fn harness() -> (TuiBackend, CounterApp) {
        let id = WidgetId::new("counter");
        (
            TuiBackend::new(),
            CounterApp {
                id,
                received: Vec::new(),
            },
        )
    }

    fn mouse_down_at(x: f32, y: f32) -> UiEvent {
        UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
            modifiers: Modifiers::default(),
        }
    }

    fn double_click_at(x: f32, y: f32) -> UiEvent {
        UiEvent::DoubleClick {
            widget: None,
            button: crate::MouseButton::Left,
            position: Point::new(x, y),
        }
    }

    fn key(named: crate::event::NamedKey) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Named(named),
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    fn char_key(c: char) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char(c),
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    /// Click → focus: a `MouseDown` landing inside the counter's rect
    /// moves keyboard focus to it, with no app code at all.
    #[test]
    fn click_moves_focus_to_the_hit_widget() {
        let (mut backend, mut app) = harness();
        assert_eq!(backend.focus_tree().focused(), None);

        preprocess_event(mouse_down_at(1.0, 1.0), &mut backend, &mut app);

        assert_eq!(backend.focus_tree().focused(), Some(&(app.id, None)));
    }

    /// `UiEvent::DoubleClick` reaches a hit widget as
    /// [`PointerKind::DoubleClick`] — the gap the widget-contract adversarial
    /// review flagged: before `route_widget_event` grew this arm, a
    /// double-click never reached `Interactive::handle` at all, so
    /// `PointerKind::DoubleClick(_)` was dead on every `Surface::Widget`.
    #[test]
    fn double_click_reaches_the_hit_widget_as_pointer_double_click() {
        let (mut backend, mut app) = harness();

        let outcome = preprocess_event(double_click_at(1.0, 1.0), &mut backend, &mut app);

        assert_eq!(outcome, Reaction::Redraw);
        assert_eq!(
            app.received,
            vec![UiEvent::DoubleClick {
                widget: Some(app.id),
                button: crate::MouseButton::Left,
                position: Point::default(),
            }]
        );
    }

    /// A double-click landing outside every widget's bounds never reaches
    /// `Counter::handle` — widget routing bubbles it (`WidgetRouteOutcome::Bubble`)
    /// rather than claiming it, so the original, unclaimed `UiEvent` still
    /// reaches `app.handle` through `preprocess_event`'s later steps, the
    /// same as any other event no widget wanted.
    #[test]
    fn double_click_outside_any_widget_bubbles() {
        let (mut backend, mut app) = harness();

        preprocess_event(double_click_at(100.0, 100.0), &mut backend, &mut app);

        assert_eq!(app.received, vec![double_click_at(100.0, 100.0)]);
    }

    /// Key → state-change → semantic event: `Up` mutates the counter's
    /// persisted state (observable across calls, proving
    /// `WidgetStateStore` — not the rebuilt `Counter` descriptor — is what
    /// survives), and a focused `Enter` bubbles `Activated`'s `UiEvent` to
    /// `app.handle`.
    #[test]
    fn key_changes_state_and_enter_bubbles_a_semantic_event() {
        let (mut backend, mut app) = harness();
        backend.set_focus(Some(app.id));

        let outcome = preprocess_event(key(crate::event::NamedKey::Up), &mut backend, &mut app);
        assert_eq!(outcome, Reaction::Redraw);

        let count = crate::widget_state::with_widget_states(|states| {
            states
                .state_for(app.id, &Counter { id: app.id })
                .downcast_mut::<CounterState>()
                .unwrap()
                .count
        });
        assert_eq!(count, 1);

        preprocess_event(key(crate::event::NamedKey::Enter), &mut backend, &mut app);
        assert_eq!(
            app.received,
            vec![UiEvent::DoubleClick {
                widget: Some(app.id),
                button: crate::MouseButton::Left,
                position: Point::default(),
            }]
        );
    }

    /// Hover → Enter/Leave: moving the pointer into, then out of, the
    /// counter's rect flips `CounterState::hovered` both ways, and the
    /// `MouseMoved` event itself still bubbles to `app.handle` afterward
    /// (hover tracking is a side effect, not a consumption).
    #[test]
    fn hover_synthesizes_enter_then_leave() {
        let (mut backend, mut app) = harness();

        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(1.0, 1.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        let hovered = |_backend: &mut TuiBackend, app: &CounterApp| {
            crate::widget_state::with_widget_states(|states| {
                states
                    .state_for(app.id, &Counter { id: app.id })
                    .downcast_mut::<CounterState>()
                    .unwrap()
                    .hovered
            })
        };
        assert!(hovered(&mut backend, &app));
        assert!(app
            .received
            .iter()
            .any(|e| matches!(e, UiEvent::MouseMoved { .. })));

        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(100.0, 100.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        assert!(!hovered(&mut backend, &app));
    }

    /// The hover Enter's `Handled::Consumed` (→ `Redraw`) is folded into
    /// `preprocess_event`'s final `Reaction` via `Reaction::merge`, even
    /// though step 2 never claims `MouseMoved` itself (it always bubbles)
    /// and `CounterApp::handle` answers `Reaction::Continue` for this
    /// event — so the only way the result can be `Redraw` is the merge,
    /// not last-write-wins.
    #[test]
    fn hover_redraw_merges_into_the_bubbled_mousemoved_outcome() {
        let (mut backend, mut app) = harness();

        let outcome = preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(1.0, 1.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );

        assert_eq!(outcome, Reaction::Redraw);
    }

    /// A pointer move onto a widget painted this frame redraws even when
    /// nothing routes or claims the move: the ambient hover changed. The
    /// same move again changes nothing and stays `Continue`.
    #[test]
    fn a_move_onto_a_painted_widget_redraws_for_ambient_hover() {
        let (mut backend, mut app) = harness();
        crate::interaction::reset_ambient_interaction();
        let painted = WidgetId::new("painted-only");
        crate::primitive::record_painted_widget(crate::primitive::PaintedWidget {
            id: painted,
            rect: Rect::new(40.0, 0.0, 10.0, 3.0),
            layout: Box::new(()),
            sub_regions: Vec::new(),
            hover_targets: None,
            paint_state: Default::default(),
            focus_ring: None,
            caret_rect: None,
        });
        let move_to = |x: f32| UiEvent::MouseMoved {
            position: Point::new(x, 1.0),
            buttons: Default::default(),
        };

        assert_eq!(
            preprocess_event(move_to(45.0), &mut backend, &mut app),
            Reaction::Redraw
        );
        assert_eq!(
            crate::interaction::ambient_interaction().hovered(),
            Some(&painted)
        );
        assert_eq!(
            preprocess_event(move_to(46.0), &mut backend, &mut app),
            Reaction::Continue
        );
        assert_eq!(
            preprocess_event(move_to(80.0), &mut backend, &mut app),
            Reaction::Redraw
        );
        assert_eq!(crate::interaction::ambient_interaction().hovered(), None);
        crate::primitive::clear_painted_widgets();
    }

    /// `dispatch_widget_routed_event` folds `Handled::Consumed`'s `Redraw`
    /// baseline with the `Reaction` an emitted `UiEvent` produced via
    /// `Reaction::merge`, not last-write-wins: a shift-click emits one
    /// extra event that `CounterApp::handle` answers with `Continue`, and
    /// the widget itself answers `Consumed` — the merged result must stay
    /// `Redraw`, never be overwritten down to `Continue`.
    #[test]
    fn consumed_merges_with_an_emitted_events_reaction_not_last_write_wins() {
        let (mut backend, mut app) = harness();

        let outcome = preprocess_event(
            UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(1.0, 1.0),
                modifiers: Modifiers {
                    shift: true,
                    ..Default::default()
                },
            },
            &mut backend,
            &mut app,
        );

        assert_eq!(outcome, Reaction::Redraw);
    }

    /// `Handled::Ignored` means "bubble", not "nothing happened": the
    /// widget declines the `Escape` — so the raw key still reaches
    /// `app.handle` after the marker event it emitted, exactly as if this
    /// step hadn't run — while the `Reaction::Exit` that marker's handler
    /// returned still reaches `preprocess_event`'s result instead of being
    /// dropped by the declining arm. `CounterApp::handle` answers the
    /// bubbled key with `Reaction::Redraw`, so only the merge can make the
    /// final outcome `Exit`.
    #[test]
    fn ignored_bubbles_the_event_and_still_surfaces_an_emitted_exit() {
        let (mut backend, mut app) = harness();
        backend.set_focus(Some(app.id));

        let outcome = preprocess_event(key(crate::event::NamedKey::Escape), &mut backend, &mut app);

        assert_eq!(outcome, Reaction::Exit);
        assert_eq!(
            app.received,
            vec![
                UiEvent::TextCopied("exit-marker".into()),
                key(crate::event::NamedKey::Escape),
            ]
        );
    }

    /// `Handled::Event` merges the emitted reaction into the widget's own
    /// bubbled action rather than replacing it: the emitted marker asks to
    /// exit while the `Activated` action (bubbled as `UiEvent::DoubleClick`)
    /// would only have produced `Reaction::Redraw` — `Exit` must win.
    #[test]
    fn event_arm_merges_with_an_emitted_exit_instead_of_dropping_it() {
        let (mut backend, mut app) = harness();
        backend.set_focus(Some(app.id));

        let outcome = preprocess_event(char_key('e'), &mut backend, &mut app);

        assert_eq!(outcome, Reaction::Exit);
        assert_eq!(
            app.received,
            vec![
                UiEvent::TextCopied("exit-marker".into()),
                UiEvent::DoubleClick {
                    widget: Some(app.id),
                    button: crate::MouseButton::Left,
                    position: Point::default(),
                },
            ]
        );
    }

    /// A batch of emitted events folds with [`Reaction::merge`], not "last
    /// one wins": the widget emits a 100ms `RedrawAfter` request and then a
    /// 5ms one before answering `Handled::Ignored`, and the *earlier*
    /// deadline has to survive both the fold and the declining arm.
    ///
    /// Asserted on `route_widget_event`'s own `WidgetRouteOutcome` rather
    /// than `preprocess_event`'s final `Reaction` because the two halves of
    /// the contract are only separable here: the outcome must be `Bubble`
    /// (so the key goes on to reach `app.handle`, whose `Redraw` for it
    /// would otherwise mask any `RedrawAfter` in the end result) and its
    /// payload must be the merged 5ms deadline.
    #[test]
    fn a_batch_of_emitted_events_bubbles_with_the_earliest_deadline() {
        let (mut backend, mut app) = harness();
        backend.set_focus(Some(app.id));

        match route_widget_event(&char_key('b'), &mut backend, &mut app) {
            WidgetRouteOutcome::Bubble(reaction) => {
                assert_eq!(reaction, Reaction::RedrawAfter(Duration::from_millis(5)));
            }
            WidgetRouteOutcome::Claimed(outcome) => {
                panic!("Handled::Ignored must bubble, not claim; got Claimed({outcome:?})")
            }
        }
        assert_eq!(
            app.received,
            vec![
                UiEvent::TextCopied("redraw-after:100".into()),
                UiEvent::TextCopied("redraw-after:5".into()),
            ]
        );
    }

    /// A minimal widget that captures the pointer on `Down` and releases
    /// it on `Up` — isolated from `Counter`'s unrelated arms so
    /// [`route_widget_pointer_up`]'s own effect (capture release) is the
    /// only thing under test.
    #[derive(Debug)]
    struct CaptureWidget {
        id: WidgetId,
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq)]
    struct CaptureState {
        /// How many `PointerKind::Move`s this widget saw while it held
        /// the capture — zero once a `MouseUp` has released it, proving
        /// a later move fell through to plain hover tracking instead.
        moves_while_captured: u32,
    }

    impl A11yPrimitive for CaptureWidget {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for CaptureWidget {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }
    }

    impl Interactive for CaptureWidget {
        type State = CaptureState;
        type Action = Activated;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Stop
        }

        fn handle(
            &self,
            state: &mut CaptureState,
            event: &RoutedEvent,
            _layout: &Rect,
            cx: &mut EventCx,
        ) -> Handled<Activated> {
            match event {
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(_),
                    ..
                } => {
                    cx.capture_pointer();
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Move,
                    ..
                } => {
                    state.moves_while_captured += 1;
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Up(_),
                    ..
                } => {
                    cx.release_pointer();
                    Handled::Consumed
                }
                _ => Handled::Ignored,
            }
        }
    }

    fn capture_tree(id: WidgetId) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(id, COUNTER_RECT, Box::new(CaptureWidget { id }));
        tree
    }

    struct CaptureApp {
        id: WidgetId,
    }

    impl AppLogic for CaptureApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::Backend, _area: ()) {}

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            Reaction::Redraw
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            capture_tree(self.id)
        }
    }

    /// The real-runtime regression this module's `MouseUp` arm fixes: a
    /// left press captures the pointer, and only `MouseUp` routing (not
    /// the `PointerKind::Up` a hand-built `Interactive::handle` call could
    /// fabricate) can run the widget's own `EventHost::release_pointer`.
    /// Without it, a later `MouseMoved` keeps routing to the captured
    /// widget forever instead of falling through to plain hover tracking.
    #[test]
    fn mouse_up_releases_the_capture_so_a_later_move_is_not_routed_to_it() {
        let id = WidgetId::new("capture-widget");
        let mut backend = TuiBackend::new();
        let mut app = CaptureApp { id };

        preprocess_event(mouse_down_at(1.0, 1.0), &mut backend, &mut app);
        assert_eq!(
            backend.widget_routing_mut().unwrap().captured,
            Some(id),
            "a left press must capture the pointer"
        );

        preprocess_event(
            UiEvent::MouseUp {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(1.0, 1.0),
            },
            &mut backend,
            &mut app,
        );
        assert_eq!(
            backend.widget_routing_mut().unwrap().captured,
            None,
            "MouseUp must route to the captured widget so its own release_pointer call takes effect"
        );

        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(1.0, 1.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        let moves = crate::widget_state::with_widget_states(|states| {
            states
                .state_for(id, &CaptureWidget { id })
                .downcast_mut::<CaptureState>()
                .unwrap()
                .moves_while_captured
        });
        assert_eq!(
            moves, 0,
            "a move after release must never reach the widget as PointerKind::Move again"
        );
    }

    /// Modal scope blocks it: with a modal pushed, a click that would
    /// otherwise focus the counter does nothing — the widget never sees
    /// the event.
    #[test]
    fn open_modal_blocks_widget_routing_entirely() {
        let (mut backend, mut app) = harness();
        backend.modal_stack_handle().borrow_mut().push(
            WidgetId::new("some-modal"),
            Rect::new(50.0, 50.0, 10.0, 10.0),
        );

        preprocess_event(mouse_down_at(1.0, 1.0), &mut backend, &mut app);

        assert_eq!(backend.focus_tree().focused(), None);
    }

    /// `route_widget_action` produces the identical semantic event a
    /// direct keystroke would: an `A11yAction::Click` through the a11y
    /// path and a direct `Enter` keypress through `preprocess_event` both
    /// end up calling the same `Counter::handle` arm, producing the same
    /// `UiEvent`.
    #[test]
    fn a11y_route_widget_action_matches_direct_input() {
        let id = WidgetId::new("counter:a11y");
        let tree = counter_tree(id);
        let mut states = crate::widget_state::WidgetStateStore::new();
        let ctx = LayoutCtx::new(1.0, 1.0, false);

        let via_a11y = crate::a11y::route_widget_action(
            &tree,
            &mut states,
            &ctx,
            id,
            crate::a11y::A11yAction::Click,
        );

        let (mut backend, mut app) = harness();
        app.id = id;
        backend.set_focus(Some(id));
        preprocess_event(key(crate::event::NamedKey::Enter), &mut backend, &mut app);

        assert_eq!(via_a11y, app.received);
    }

    /// An [`AppLogic`] with independently configurable
    /// [`AppLogic::extra_tab_stops`]/[`AppLogic::frame_tree`] — the
    /// step-4 Tab/Shift+Tab-cycling counterpart to [`CounterApp`], which
    /// never overrides either.
    struct TabCycleApp {
        id: WidgetId,
        received: Vec<UiEvent>,
        extra_tab_stops: Vec<(WidgetId, Rect)>,
        frame_tree: bool,
    }

    impl AppLogic for TabCycleApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::Backend, _area: ()) {}

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            self.received.push(event);
            Reaction::Redraw
        }

        fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
            self.extra_tab_stops.clone()
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            if self.frame_tree {
                counter_tree(self.id)
            } else {
                FrameTree::new()
            }
        }
    }

    /// `AppLogic::extra_tab_stops` drives step 4's Tab cycling.
    #[test]
    fn extra_tab_stops_drives_tab_cycling() {
        let id = WidgetId::new("extra-only");
        let mut backend = TuiBackend::new();
        let mut app = TabCycleApp {
            id,
            received: Vec::new(),
            extra_tab_stops: vec![(id, COUNTER_RECT)],
            frame_tree: false,
        };

        let outcome = preprocess_event(key(crate::event::NamedKey::Tab), &mut backend, &mut app);

        assert_eq!(outcome, Reaction::Redraw);
        assert_eq!(backend.focus_tree().focused(), Some(&(id, None)));
        assert_eq!(app.received, vec![UiEvent::FocusChanged(Some(id))]);
    }

    /// Two stops in [`AppLogic::extra_tab_stops`] cycle in order and wrap.
    #[test]
    fn extra_tab_stops_cycles_every_stop_in_order() {
        let a = WidgetId::new("a");
        let b = WidgetId::new("b");
        let mut backend = TuiBackend::new();
        let mut app = TabCycleApp {
            id: a,
            received: Vec::new(),
            extra_tab_stops: vec![(a, COUNTER_RECT), (b, Rect::new(0.0, 3.0, 10.0, 3.0))],
            frame_tree: false,
        };

        preprocess_event(key(crate::event::NamedKey::Tab), &mut backend, &mut app);
        assert_eq!(backend.focus_tree().focused(), Some(&(a, None)));

        preprocess_event(key(crate::event::NamedKey::Tab), &mut backend, &mut app);
        assert_eq!(backend.focus_tree().focused(), Some(&(b, None)));
    }

    /// `focused_stop_rect` must track
    /// [`crate::focus::FocusTree::is_focus_visible`], not just which stop
    /// is focused: `None` right after [`crate::focus::FocusTree::set_focus`]
    /// (a click), `Some` once a keyboard move
    /// ([`crate::focus::FocusTree::focus_next`]) earns the ring. The
    /// `tui_*` driver counterpart (`FocusDemo`, click vs. Tab) lives in
    /// `tests/tui_example_driver.rs`.
    #[test]
    fn focused_stop_rect_tracks_focus_visible_not_just_focused() {
        let id = WidgetId::new("stop");
        let mut backend = TuiBackend::new();
        let app = TabCycleApp {
            id,
            received: Vec::new(),
            extra_tab_stops: vec![(id, COUNTER_RECT)],
            frame_tree: false,
        };
        backend
            .focus_tree_mut()
            .sync_tab_order(&app.extra_tab_stops);

        backend.focus_tree_mut().set_focus(Some((id, None)));
        assert!(!backend.focus_tree().is_focus_visible());
        assert_eq!(
            focused_stop_rect(&backend, &app, ()),
            None,
            "a click focuses the stop without showing the ring"
        );

        backend.focus_tree_mut().focus_next();
        assert!(backend.focus_tree().is_focus_visible());
        assert_eq!(
            focused_stop_rect(&backend, &app, ()),
            Some(COUNTER_RECT),
            "a keyboard move shows the ring"
        );
    }

    /// The regression this guards against: an app that overrides both
    /// [`AppLogic::frame_tree`] (so widget-contract routing and
    /// `FocusTree` apply) and [`AppLogic::extra_tab_stops`] (so step 4's
    /// Tab cycling also applies) must have a Tab-cycled focus actually
    /// reachable by the very next key.
    #[test]
    fn tab_cycled_focus_reaches_the_widget_on_the_next_key() {
        let id = WidgetId::new("counter");
        let mut backend = TuiBackend::new();
        let mut app = TabCycleApp {
            id,
            received: Vec::new(),
            extra_tab_stops: vec![(id, COUNTER_RECT)],
            frame_tree: true,
        };

        preprocess_event(key(crate::event::NamedKey::Tab), &mut backend, &mut app);
        assert_eq!(backend.focus_tree().focused(), Some(&(id, None)));

        preprocess_event(key(crate::event::NamedKey::Up), &mut backend, &mut app);

        let count = crate::widget_state::with_widget_states(|states| {
            states
                .state_for(id, &Counter { id })
                .downcast_mut::<CounterState>()
                .unwrap()
                .count
        });
        assert_eq!(
            count, 1,
            "Up must reach the Tab-cycled widget through FocusTree"
        );
    }

    /// A composite widget's children, declared via [`FocusSpec::Children`].
    /// `handle` records which [`SubTarget`](crate::interactive::SubTarget)
    /// it was asked about via [`EventCx::is_focused`] — the direct probe
    /// for whether [`WidgetEventHost::is_focused`] actually discriminates
    /// by sub-target instead of answering every child identically for one
    /// focused id.
    #[derive(Debug)]
    struct TwoCellTable {
        id: WidgetId,
    }

    #[derive(Debug, Default, Clone, PartialEq)]
    struct TwoCellState {
        zero_hits: i32,
        one_hits: i32,
    }

    impl A11yPrimitive for TwoCellTable {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for TwoCellTable {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }
    }

    impl Interactive for TwoCellTable {
        type State = TwoCellState;
        type Action = crate::interactive::Never;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Children(vec![
                crate::interactive::FocusStop {
                    sub: crate::interactive::SubTarget(0),
                },
                crate::interactive::FocusStop {
                    sub: crate::interactive::SubTarget(1),
                },
            ])
        }

        fn handle(
            &self,
            state: &mut TwoCellState,
            event: &RoutedEvent,
            _layout: &Rect,
            cx: &mut EventCx,
        ) -> Handled<crate::interactive::Never> {
            if !matches!(event, RoutedEvent::Key(_)) {
                return Handled::Ignored;
            }
            if cx.is_focused(Some(crate::interactive::SubTarget(0))) {
                state.zero_hits += 1;
            }
            if cx.is_focused(Some(crate::interactive::SubTarget(1))) {
                state.one_hits += 1;
            }
            Handled::Consumed
        }
    }

    struct TwoCellApp {
        id: WidgetId,
    }

    impl AppLogic for TwoCellApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::Backend, _area: ()) {}

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            Reaction::Redraw
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            let mut tree = FrameTree::new();
            tree.push(
                self.id,
                COUNTER_RECT,
                Box::new(TwoCellTable { id: self.id }),
            );
            tree
        }
    }

    /// `WidgetEventHost::is_focused` (backing `EventCx::is_focused`) tells
    /// a composite widget's own children apart by
    /// [`SubTarget`](crate::interactive::SubTarget) instead of answering
    /// every child identically for one focused id — the stated point of
    /// `dispatch_widget_routed_event` reading `FocusTree`, which carries
    /// the sub-target.
    #[test]
    fn composite_widget_children_are_told_apart_by_sub_target() {
        let id = WidgetId::new("table");
        let mut backend = TuiBackend::new();
        let mut app = TwoCellApp { id };

        backend
            .focus_tree_mut()
            .set_focus(Some((id, Some(crate::interactive::SubTarget(0)))));
        preprocess_event(key(crate::event::NamedKey::Up), &mut backend, &mut app);

        let hits = |_backend: &mut TuiBackend| {
            crate::widget_state::with_widget_states(|states| {
                let state = states
                    .state_for(id, &TwoCellTable { id })
                    .downcast_mut::<TwoCellState>()
                    .unwrap();
                (state.zero_hits, state.one_hits)
            })
        };
        assert_eq!(
            hits(&mut backend),
            (1, 0),
            "sub-target 0 is focused; 1 must not see itself as focused too"
        );

        backend
            .focus_tree_mut()
            .set_focus(Some((id, Some(crate::interactive::SubTarget(1)))));
        preprocess_event(key(crate::event::NamedKey::Up), &mut backend, &mut app);

        assert_eq!(
            hits(&mut backend),
            (1, 1),
            "sub-target 1's own key must not also register for 0"
        );
    }

    /// A widget that records every pointer hover kind it receives, opted
    /// into [`Interactive::RECEIVES_HOVER_MOVES`] when `MOVES` is set.
    #[derive(Debug)]
    struct HoverLog<const MOVES: bool> {
        id: WidgetId,
    }

    impl<const MOVES: bool> A11yPrimitive for HoverLog<MOVES> {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl<const MOVES: bool> Primitive for HoverLog<MOVES> {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }
    }

    impl<const MOVES: bool> Interactive for HoverLog<MOVES> {
        type State = Vec<(&'static str, Point)>;
        type Action = Activated;

        const RECEIVES_HOVER_MOVES: bool = MOVES;

        fn handle(
            &self,
            state: &mut Self::State,
            event: &RoutedEvent,
            _layout: &Rect,
            _cx: &mut EventCx,
        ) -> Handled<Activated> {
            let RoutedEvent::Pointer { kind, local, .. } = event else {
                return Handled::Ignored;
            };
            let name = match kind {
                PointerKind::Enter => "enter",
                PointerKind::Move => "move",
                PointerKind::Leave => "leave",
                _ => return Handled::Ignored,
            };
            state.push((name, *local));
            Handled::Consumed
        }
    }

    struct HoverLogApp<const MOVES: bool> {
        id: WidgetId,
    }

    impl<const MOVES: bool> AppLogic for HoverLogApp<MOVES> {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::Backend, _area: ()) {}

        fn handle(&mut self, _event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            Reaction::Continue
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            let mut tree = FrameTree::new();
            tree.push(
                self.id,
                COUNTER_RECT,
                Box::new(HoverLog::<MOVES> { id: self.id }),
            );
            tree
        }
    }

    /// Moves the pointer onto the widget, twice within it, then off it,
    /// answering each move's `Reaction` and the kinds the widget saw.
    fn hover_log_across<const MOVES: bool>(
        name: &str,
    ) -> (Vec<Reaction>, Vec<(&'static str, Point)>) {
        let id = WidgetId::new(name);
        let mut backend = TuiBackend::new();
        let mut app = HoverLogApp::<MOVES> { id };
        let reactions = [(1.0, 1.0), (2.0, 1.0), (4.0, 2.0), (100.0, 100.0)]
            .into_iter()
            .map(|(x, y)| {
                preprocess_event(
                    UiEvent::MouseMoved {
                        position: Point::new(x, y),
                        buttons: Default::default(),
                    },
                    &mut backend,
                    &mut app,
                )
            })
            .collect();
        let kinds = crate::widget_state::with_widget_states(|states| {
            states
                .state_for(id, &HoverLog::<MOVES> { id })
                .downcast_mut::<Vec<(&'static str, Point)>>()
                .unwrap()
                .clone()
        });
        (reactions, kinds)
    }

    /// A widget that opts into hover moves sees `Move`, at the pointer's
    /// widget-local point, for each move that stays on it; the move that
    /// brings the pointer on is still `Enter` and the one that takes it
    /// off is still `Leave`. Each `Move` the widget consumes repaints.
    #[test]
    fn an_opted_in_widget_receives_every_move_while_hovered() {
        let (reactions, kinds) = hover_log_across::<true>("hover-log:moves");
        assert_eq!(
            kinds,
            vec![
                ("enter", Point::new(1.0, 1.0)),
                ("move", Point::new(2.0, 1.0)),
                ("move", Point::new(4.0, 2.0)),
                ("leave", Point::new(100.0, 100.0)),
            ]
        );
        assert_eq!(reactions, vec![Reaction::Redraw; 4]);
    }

    /// A widget that does not opt in gets only `Enter` and `Leave`: a
    /// move that stays on it reaches nothing and repaints nothing.
    #[test]
    fn a_widget_that_does_not_opt_in_receives_only_enter_and_leave() {
        let (reactions, kinds) = hover_log_across::<false>("hover-log:plain");
        assert_eq!(
            kinds,
            vec![
                ("enter", Point::new(1.0, 1.0)),
                ("leave", Point::new(100.0, 100.0)),
            ]
        );
        assert_eq!(
            reactions,
            vec![
                Reaction::Redraw,
                Reaction::Continue,
                Reaction::Continue,
                Reaction::Redraw,
            ]
        );
    }
}

/// End-to-end proof that the widget-contract routing engine recurses into
/// a pushed node's own [`crate::primitive::DynWidget::children`] — the
/// [`Container`] nesting case, against the real [`crate::tui::TuiBackend`]
/// exactly as [`widget_routing_tests`] proves the flat case.
#[cfg(all(test, feature = "tui"))]
mod container_routing_tests {
    use super::*;
    use crate::a11y::{A11yInfo, A11yPrimitive};
    use crate::event::Rect;
    use crate::interactive::{Interactive, WidgetAction};
    use crate::layout::stack::StackChild;
    use crate::primitive::{LayoutCtx, Primitive};
    use crate::runner::Reaction;
    use crate::tui::TuiBackend;
    use crate::{Backend, Child, Container, Flow, SectionSize};

    /// A focusable leaf with a persistent `hovered`/`pressed` flag, a
    /// tooltip for itself, and a pointer capture it takes on press and
    /// releases on the matching `Up` — the minimal [`Interactive`] widget
    /// needed to prove a press, hover, tooltip and capture/release all
    /// reach *this exact value*, under *its own* id, rather than the
    /// [`Container`] wrapping it.
    #[derive(Debug)]
    struct Leaf {
        id: WidgetId,
        tooltip: Option<&'static str>,
    }

    impl Leaf {
        fn new(id: WidgetId) -> Self {
            Self { id, tooltip: None }
        }

        fn with_tooltip(id: WidgetId, tooltip: &'static str) -> Self {
            Self {
                id,
                tooltip: Some(tooltip),
            }
        }
    }

    #[derive(Debug, Default, Clone, PartialEq)]
    struct LeafState {
        pressed: bool,
        hovered: bool,
        released: bool,
        moved: bool,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Pressed;

    impl WidgetAction for Pressed {
        fn into_ui_event(self, id: WidgetId) -> UiEvent {
            UiEvent::FocusChanged(Some(id))
        }
    }

    impl A11yPrimitive for Leaf {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for Leaf {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }
    }

    impl Interactive for Leaf {
        type State = LeafState;
        type Action = Pressed;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Stop
        }

        fn handle(
            &self,
            state: &mut LeafState,
            event: &RoutedEvent,
            _layout: &Rect,
            cx: &mut EventCx,
        ) -> Handled<Pressed> {
            match event {
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(_),
                    ..
                } => {
                    state.pressed = true;
                    cx.capture_pointer();
                    Handled::Event(Pressed)
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Up(_),
                    ..
                } => {
                    state.released = true;
                    cx.release_pointer();
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Enter,
                    ..
                } => {
                    state.hovered = true;
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Leave,
                    ..
                } => {
                    state.hovered = false;
                    Handled::Consumed
                }
                RoutedEvent::Pointer {
                    kind: PointerKind::Move,
                    ..
                } => {
                    state.moved = true;
                    Handled::Consumed
                }
                _ => Handled::Ignored,
            }
        }

        /// One self-addressed sub-region covering the whole widget, in
        /// widget-local coordinates (matching every other
        /// `sub_regions` impl's own convention) — lets [`Leaf`] describe
        /// a tooltip for *itself* through the same
        /// [`Interactive::sub_region_tooltip`] mechanism a composite
        /// uses for one of its parts, so
        /// [`crate::frame_tree::FrameTree::tooltip_at`] has something to
        /// resolve for a plain leaf with no sub-parts of its own.
        fn sub_regions(&self, layout: &Rect) -> Vec<(Rect, crate::interactive::SubTarget)> {
            vec![(
                Rect::new(0.0, 0.0, layout.width, layout.height),
                crate::interactive::SubTarget(0),
            )]
        }

        fn sub_region_id(
            &self,
            _layout: &Rect,
            _sub: crate::interactive::SubTarget,
        ) -> Option<WidgetId> {
            Some(self.id)
        }

        fn sub_region_tooltip(
            &self,
            _layout: &Rect,
            _sub: crate::interactive::SubTarget,
        ) -> Option<String> {
            self.tooltip.map(str::to_string)
        }
    }

    /// The tooltip [`nested_tree`]'s leaf answers for itself.
    const LEAF_TOOLTIP: &str = "leaf tooltip";

    /// `Row(row) [ Column(column) [ Leaf(leaf), fixed to its own single
    /// top row of the column's 10 ]]` — the column's own rect
    /// (0,0,20,10) has rows below the leaf that neither it nor any
    /// other child covers, the gap-between-children case. `row_clickable`
    /// makes the outermost `Row` a clickable container, for the
    /// ancestor-bubbling tests below; `false` reproduces the plain tree
    /// every other test in this module uses.
    fn nested_tree(
        row: WidgetId,
        column: WidgetId,
        leaf: WidgetId,
        row_clickable: bool,
    ) -> FrameTree {
        let column_widget = Container::new(column, Flow::Column).with_children([Child::new(
            Leaf::with_tooltip(leaf, LEAF_TOOLTIP),
        )
        .with_size(StackChild {
            size: SectionSize::Fixed(1),
            min: None,
            max: None,
        })]);
        let row_widget = Container::new(row, Flow::Row)
            .with_children([Child::new(column_widget)])
            .with_clickable(row_clickable);
        let mut tree = FrameTree::new();
        tree.push(row, Rect::new(0.0, 0.0, 20.0, 10.0), Box::new(row_widget));
        tree
    }

    struct NestedApp {
        row: WidgetId,
        column: WidgetId,
        leaf: WidgetId,
        row_clickable: bool,
        received: Vec<UiEvent>,
    }

    impl AppLogic for NestedApp {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::Backend, _area: ()) {}

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            let reaction = match &event {
                UiEvent::MouseMoved { .. } => Reaction::Continue,
                _ => Reaction::Redraw,
            };
            self.received.push(event);
            reaction
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            nested_tree(self.row, self.column, self.leaf, self.row_clickable)
        }
    }

    fn harness() -> (TuiBackend, NestedApp) {
        (
            TuiBackend::new(),
            NestedApp {
                row: WidgetId::new("row"),
                column: WidgetId::new("column"),
                leaf: WidgetId::new("leaf"),
                row_clickable: false,
                received: Vec::new(),
            },
        )
    }

    /// [`harness`], with the outermost `Row` made a clickable container —
    /// the ancestor-bubbling tests' own fixture.
    fn clickable_row_harness() -> (TuiBackend, NestedApp) {
        let (backend, mut app) = harness();
        app.row_clickable = true;
        (backend, app)
    }

    fn mouse_down_at(x: f32, y: f32) -> UiEvent {
        UiEvent::MouseDown {
            widget: None,
            button: MouseButton::Left,
            position: Point::new(x, y),
            modifiers: Modifiers::default(),
        }
    }

    fn leaf_state(app: &NestedApp) -> LeafState {
        crate::widget_state::with_widget_states(|states| {
            states
                .state_for(app.leaf, &Leaf::new(app.leaf))
                .downcast_mut::<LeafState>()
                .unwrap()
                .clone()
        })
    }

    /// A click inside the leaf's own rect, however deep it is nested,
    /// focuses and reaches it under its own id — never the `Row`/`Column`
    /// wrapping it.
    #[test]
    fn a_click_reaches_the_nested_leaf_under_its_own_id() {
        let (mut backend, mut app) = harness();

        preprocess_event(mouse_down_at(1.0, 0.0), &mut backend, &mut app);

        assert_eq!(backend.focus_tree().focused(), Some(&(app.leaf, None)));
        assert!(leaf_state(&app).pressed);
        assert_eq!(
            app.received,
            vec![UiEvent::FocusChanged(Some(app.leaf))],
            "the leaf's own `Pressed` action, not a Row/Column event"
        );
    }

    /// Hovering the leaf's own rect flips its own persisted `hovered`
    /// flag — the same `Enter`/`Leave` synthesis [`widget_routing_tests`]
    /// proves flat, now through two levels of `Container` nesting.
    #[test]
    fn hovering_the_nested_leaf_flips_its_own_hovered_flag() {
        let (mut backend, mut app) = harness();

        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(1.0, 0.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        assert!(
            leaf_state(&app).hovered,
            "a point inside the leaf's own rect must hover the leaf, not its container"
        );

        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(1.0, 5.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        assert!(
            !leaf_state(&app).hovered,
            "moving into the column's own gap below the leaf must leave it"
        );
    }

    /// A click in the column's own gap — inside its rect but below the
    /// leaf's fixed top 1 row — reaches neither the leaf nor any other
    /// child: hit-testing answers the `Row`/`Column` nodes themselves,
    /// which are `non_interactive!` and so report nothing, leaving the
    /// raw event to bubble to the app untouched. A hover into the same
    /// gap proves the deepest-match descent actually landed on the
    /// `Column`, not just that it missed the `Leaf`.
    #[test]
    fn a_click_in_the_gap_between_children_answers_the_container_not_the_leaf() {
        let (mut backend, mut app) = harness();

        preprocess_event(mouse_down_at(1.0, 5.0), &mut backend, &mut app);

        assert_eq!(backend.focus_tree().focused(), None);
        assert!(!leaf_state(&app).pressed);
        assert_eq!(app.received, vec![mouse_down_at(1.0, 5.0)]);

        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(1.0, 5.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        assert_eq!(
            backend.widget_routing_mut().unwrap().hovered,
            Some(app.column),
            "the gap's deepest match is the Column itself, not the Row or the Leaf"
        );
    }

    /// The gap click from the test above, against [`clickable_row_harness`]:
    /// the deepest match (the `Column`) still ignores it — it is not
    /// clickable — but the ancestor-bubbling walk offers the same press
    /// to its parent, the clickable `Row`, two levels up, which claims it
    /// as [`UiEvent::ContainerClicked`]. The press never reaches the
    /// `Leaf`, which this click's position doesn't even cover.
    #[test]
    fn a_child_ignoring_a_press_lets_its_clickable_grandparent_claim_it() {
        let (mut backend, mut app) = clickable_row_harness();

        preprocess_event(mouse_down_at(1.0, 5.0), &mut backend, &mut app);

        assert_eq!(
            backend.focus_tree().focused(),
            None,
            "a clickable container is never a focus target"
        );
        assert!(!leaf_state(&app).pressed);
        assert_eq!(
            app.received,
            vec![UiEvent::ContainerClicked {
                container: app.row,
                button: MouseButton::Left,
                double_click: false,
            }],
            "the Row two levels up claims the press the Column ignored"
        );
    }

    /// The same [`clickable_row_harness`], but the press lands on the
    /// `Leaf` itself: the `Leaf` claims it (it always does, for a `Down`),
    /// so the ancestor walk never starts — the clickable `Row` sees
    /// nothing, even though it encloses the point too.
    #[test]
    fn a_child_that_claims_the_press_stops_the_bubble() {
        let (mut backend, mut app) = clickable_row_harness();

        preprocess_event(mouse_down_at(1.0, 0.0), &mut backend, &mut app);

        assert_eq!(backend.focus_tree().focused(), Some(&(app.leaf, None)));
        assert!(leaf_state(&app).pressed);
        assert_eq!(
            app.received,
            vec![UiEvent::FocusChanged(Some(app.leaf))],
            "the Leaf's own claimed press, no ContainerClicked from the Row above it"
        );
    }

    /// The leaf's own [`Interactive::sub_region_tooltip`] answers under
    /// its own id — the "tooltip works per child" half of the
    /// container-routing contract — resolved by [`FrameTree::tooltip_at`]
    /// through the same deepest-match descent press and hover use.
    /// Outside the leaf's rect, the deepest match is the `Column`, which
    /// has no sub-regions of its own, so there is no tooltip.
    #[test]
    fn a_tooltip_reaches_the_nested_leaf_under_its_own_id() {
        let (backend, app) = harness();

        let tree = app.frame_tree(());
        let (id, text, rect) = tree
            .tooltip_at(Point::new(1.0, 0.0), &backend)
            .expect("the leaf's own tooltip");
        assert_eq!(id, app.leaf);
        assert_eq!(text, LEAF_TOOLTIP);
        assert_eq!(rect, Rect::new(0.0, 0.0, 20.0, 1.0));

        assert!(
            tree.tooltip_at(Point::new(1.0, 5.0), &backend).is_none(),
            "the Column the gap answers has no tooltip of its own"
        );

        // The descent `tooltip_at` just ran through recorded every level,
        // not just the leaf's own immediate parent — the internal index a
        // later ancestor-bubbling walk (D-041) climbs with.
        assert_eq!(tree.parent_of(&app.leaf), Some(app.column));
        assert_eq!(tree.parent_of(&app.column), Some(app.row));
        assert_eq!(tree.parent_of(&app.row), None, "a root node has no parent");
    }

    /// A nested descendant that captures the pointer on press still
    /// receives its matching `Up` (and can release itself with it),
    /// resolved by [`dispatch_to_id`] the same way a root capture
    /// already was. Without that resolution the capture can never be
    /// released: `tree.find` only sees root nodes, never the `Leaf`
    /// nested two levels inside `Row`/`Column`.
    #[test]
    fn a_nested_capture_releases_on_its_own_pointer_up() {
        let (mut backend, mut app) = harness();

        preprocess_event(mouse_down_at(1.0, 0.0), &mut backend, &mut app);
        assert_eq!(
            backend.widget_routing_mut().unwrap().captured,
            Some(app.leaf),
            "the Leaf's own `capture_pointer` call must be recorded under its own id"
        );

        preprocess_event(
            UiEvent::MouseUp {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(1.0, 0.0),
            },
            &mut backend,
            &mut app,
        );
        assert!(
            leaf_state(&app).released,
            "the nested Leaf must receive its own PointerKind::Up to release itself"
        );
        assert_eq!(
            backend.widget_routing_mut().unwrap().captured,
            None,
            "the Leaf's own `release_pointer` call must clear the capture"
        );
    }

    /// A drag that starts on the nested `Leaf` (captured on press) keeps
    /// routing to it by id once the pointer moves outside the `Row`'s own
    /// rect entirely — `route_widget_move`'s captured branch dispatches
    /// by id ([`dispatch_to_id`]) with no rect-containment check, so a
    /// drag already in progress never loses its target just because the
    /// pointer left the container it started in.
    #[test]
    fn a_drag_on_the_nested_leaf_keeps_routing_outside_the_containers_rect() {
        let (mut backend, mut app) = harness();

        preprocess_event(mouse_down_at(1.0, 0.0), &mut backend, &mut app);
        assert_eq!(
            backend.widget_routing_mut().unwrap().captured,
            Some(app.leaf)
        );

        // `nested_tree`'s Row is only `Rect::new(0.0, 0.0, 20.0, 10.0)` —
        // this point is well outside it.
        preprocess_event(
            UiEvent::MouseMoved {
                position: Point::new(500.0, 500.0),
                buttons: Default::default(),
            },
            &mut backend,
            &mut app,
        );
        assert!(
            leaf_state(&app).moved,
            "the captured Leaf must still receive PointerKind::Move outside the Row's rect"
        );
        assert_eq!(
            backend.widget_routing_mut().unwrap().captured,
            Some(app.leaf),
            "the capture survives a move outside the container entirely"
        );
    }

    /// [`crate::focus::FocusTree::from_frame_tree_recursive`] expands a
    /// `Row > Column > Leaf` tree's stops through [`DynWidget::children`]
    /// the same way hit-testing/hover/press already recurse: the nested
    /// `Leaf`'s own [`FocusSpec::Stop`] is a real stop, addressed under
    /// its own id, even though neither `Row` nor `Column` contributes one
    /// of their own (both are `non_interactive`-shaped — `focus()`
    /// answers [`FocusSpec::None`]).
    #[test]
    fn recursive_focus_stops_reach_the_nested_leaf_across_three_levels() {
        let (backend, app) = harness();
        let tree = app.frame_tree(());

        let stops = crate::focus::FocusTree::from_frame_tree_recursive(&tree, &backend);

        assert_eq!(
            stops.tab_order(),
            vec![(app.leaf, None)],
            "only the nested Leaf contributes a stop, across Row > Column > Leaf"
        );
    }

    /// `Row[Column[a, b], Column[c, d]]`: the recursive walk's tab order
    /// is full tree/DFS order (`a, b, c, d`), not a flat sort of every
    /// stop's own rect. Both columns' first leaf lands on the row's top
    /// half and its second leaf on the bottom half, so `b` and `c` share
    /// a row — a reading-order sort over every individual stop would
    /// interleave the two columns into `a, c, b, d`.
    #[test]
    fn recursive_focus_stops_follow_tree_order_not_a_flat_reading_order_sort() {
        let a = WidgetId::new("a");
        let b = WidgetId::new("b");
        let c = WidgetId::new("c");
        let d = WidgetId::new("d");
        let column_1 = Container::new(WidgetId::new("col1"), Flow::Column)
            .with_children([Child::new(Leaf::new(a)), Child::new(Leaf::new(b))]);
        let column_2 = Container::new(WidgetId::new("col2"), Flow::Column)
            .with_children([Child::new(Leaf::new(c)), Child::new(Leaf::new(d))]);
        let row = Container::new(WidgetId::new("row"), Flow::Row)
            .with_children([Child::new(column_1), Child::new(column_2)]);

        let mut tree = FrameTree::new();
        tree.push(
            WidgetId::new("row"),
            Rect::new(0.0, 0.0, 20.0, 10.0),
            Box::new(row),
        );

        let backend = TuiBackend::new();
        let stops = crate::focus::FocusTree::from_frame_tree_recursive(&tree, &backend);

        assert_eq!(
            stops.tab_order(),
            vec![(a, None), (b, None), (c, None), (d, None)],
            "tree order must not be broken up by a flat rect sort: {:?}",
            stops.tab_order()
        );
    }

    /// [`crate::FocusPolicy::Skip`] on a nested `Container` excludes its
    /// whole subtree from the recursive focus-stop walk — the `Leaf`
    /// nested under a `Skip`-policy `Column` is unreachable by Tab, even
    /// though it is still painted, hit-tested and routable by mouse
    /// exactly as before (this only governs keyboard tab order).
    #[test]
    fn focus_policy_skip_excludes_the_whole_nested_subtree() {
        let row = WidgetId::new("row");
        let column = WidgetId::new("column");
        let leaf = WidgetId::new("leaf");
        let column_widget = Container::new(column, Flow::Column)
            .with_focus(crate::interactive::FocusPolicy::Skip)
            .with_children([Child::new(Leaf::new(leaf)).with_size(StackChild {
                size: SectionSize::Fixed(1),
                min: None,
                max: None,
            })]);
        let row_widget = Container::new(row, Flow::Row).with_children([Child::new(column_widget)]);
        let mut tree = FrameTree::new();
        tree.push(row, Rect::new(0.0, 0.0, 20.0, 10.0), Box::new(row_widget));

        let backend = TuiBackend::new();
        let stops = crate::focus::FocusTree::from_frame_tree_recursive(&tree, &backend);

        assert!(
            stops.tab_order().is_empty(),
            "Skip on the Column must exclude the Leaf nested under it: {:?}",
            stops.tab_order()
        );
    }
}

/// Widget-owned popups through the real runtime: painted above the frame
/// by the runner, hit-tested before every node, dismissed by an outside
/// press or Escape — plus the per-widget state those popups lean on,
/// which persists across frames, reaches paint, and resets when its
/// widget leaves the frame.
#[cfg(all(test, feature = "tui"))]
mod popup_routing_tests {
    use super::*;
    use crate::a11y::{A11yInfo, A11yPrimitive};
    use crate::cell_surface::{CellStyle, CellSurface};
    use crate::event::Rect;
    use crate::interactive::{Interactive, SubTarget, WidgetAction};
    use crate::popup::{DismissReason, Popup, PopupKey};
    use crate::primitive::{LayoutCtx, Primitive, Size};
    use crate::runner::Reaction;
    use crate::tui::testing::TuiDriver;
    use crate::DrawsPrimitives;
    use std::cell::Cell;

    const DROPDOWN_KEY: PopupKey = PopupKey(7);

    thread_local! {
        /// The `presses` the last painted [`Dropdown`] read from
        /// [`crate::PaintEnv::widget_state`], or `None` when it had no state.
        static PAINTED_PRESSES: Cell<Option<Option<u32>>> = const { Cell::new(None) };
    }

    fn fill_cells(cells: &mut dyn CellSurface, rect: Rect, ch: char) {
        for y in rect.y as u16..(rect.y + rect.height) as u16 {
            for x in rect.x as u16..(rect.x + rect.width) as u16 {
                cells.put_char(x, y, ch, CellStyle::default());
            }
        }
    }

    /// Fills its rect with `ch` and names one sub-part per row. A press
    /// on it emits `"<id>:pressed"`.
    struct Fill {
        id: WidgetId,
        ch: char,
    }

    impl A11yPrimitive for Fill {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for Fill {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }

        fn paint_cells(&self, layout: &Rect, cells: &mut dyn CellSurface, _env: &crate::PaintEnv) {
            fill_cells(cells, *layout, self.ch);
        }
    }

    struct Pressed;

    impl WidgetAction for Pressed {
        fn into_ui_event(self, id: WidgetId) -> UiEvent {
            UiEvent::TextCopied(format!("{id}:pressed"))
        }
    }

    impl Interactive for Fill {
        type State = ();
        type Action = Pressed;

        fn handle(
            &self,
            _state: &mut (),
            event: &RoutedEvent,
            _layout: &Rect,
            _cx: &mut EventCx,
        ) -> Handled<Pressed> {
            match event {
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(_),
                    ..
                } => Handled::Event(Pressed),
                _ => Handled::Ignored,
            }
        }

        fn sub_regions(&self, layout: &Rect) -> Vec<(Rect, SubTarget)> {
            (0..layout.height as u64)
                .map(|row| {
                    (
                        Rect::new(0.0, row as f32, layout.width, 1.0),
                        SubTarget(row),
                    )
                })
                .collect()
        }
    }

    /// A one-row field whose three-row list drops below it while the
    /// app's `open` is set — controlled mode, the shape a `ComboBox`
    /// takes.
    struct Dropdown {
        id: WidgetId,
        open: bool,
        list_ch: char,
        z: i32,
        submenu: bool,
    }

    #[derive(Default)]
    struct DropdownState {
        presses: u32,
        popup_moves: u32,
    }

    enum DropdownAction {
        Toggle,
        Picked(Option<SubTarget>),
        SubPicked(Option<SubTarget>),
        Dismissed(DismissReason),
    }

    impl WidgetAction for DropdownAction {
        fn into_ui_event(self, id: WidgetId) -> UiEvent {
            UiEvent::TextCopied(match self {
                DropdownAction::Toggle => format!("{id}:toggle"),
                DropdownAction::Picked(sub) => format!("{id}:picked:{:?}", sub.map(|s| s.0)),
                DropdownAction::SubPicked(sub) => {
                    format!("{id}:subpicked:{:?}", sub.map(|s| s.0))
                }
                DropdownAction::Dismissed(reason) => format!("{id}:dismissed:{reason:?}"),
            })
        }
    }

    impl A11yPrimitive for Dropdown {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for Dropdown {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }

        fn paint_cells(&self, layout: &Rect, cells: &mut dyn CellSurface, env: &crate::PaintEnv) {
            fill_cells(cells, *layout, 'D');
            let presses = env.widget_state_as::<DropdownState>().map(|s| s.presses);
            PAINTED_PRESSES.with(|p| p.set(Some(presses)));
        }
    }

    impl Interactive for Dropdown {
        type State = DropdownState;
        type Action = DropdownAction;

        const OPENS_POPUPS: bool = true;

        fn focus(&self) -> FocusSpec {
            FocusSpec::Stop
        }

        fn handle(
            &self,
            state: &mut DropdownState,
            event: &RoutedEvent,
            _layout: &Rect,
            _cx: &mut EventCx,
        ) -> Handled<DropdownAction> {
            match event {
                RoutedEvent::Pointer {
                    kind: PointerKind::Down(_) | PointerKind::DoubleClick(_),
                    ..
                } => {
                    state.presses += 1;
                    Handled::Event(DropdownAction::Toggle)
                }
                RoutedEvent::PopupEvent { popup, event } if *popup == DROPDOWN_KEY => {
                    match event.as_ref() {
                        RoutedEvent::Pointer {
                            kind: PointerKind::Down(_),
                            sub,
                            ..
                        } => Handled::Event(DropdownAction::Picked(*sub)),
                        RoutedEvent::Pointer {
                            kind: PointerKind::Move,
                            ..
                        } => {
                            state.popup_moves += 1;
                            Handled::Consumed
                        }
                        _ => Handled::Ignored,
                    }
                }
                RoutedEvent::PopupEvent { popup, event } if *popup == SUBMENU_KEY => {
                    match event.as_ref() {
                        RoutedEvent::Pointer {
                            kind: PointerKind::Down(_),
                            sub,
                            ..
                        } => Handled::Event(DropdownAction::SubPicked(*sub)),
                        _ => Handled::Consumed,
                    }
                }
                RoutedEvent::PopupDismissed { reason, .. } => {
                    Handled::Event(DropdownAction::Dismissed(*reason))
                }
                _ => Handled::Ignored,
            }
        }

        fn popups(&self, _state: &DropdownState, layout: &Rect) -> Vec<Popup> {
            if !self.open {
                return Vec::new();
            }
            let fill = Fill {
                id: WidgetId::new(format!("{}:list", self.id)),
                ch: self.list_ch,
            };
            let anchor = Rect::new(0.0, 0.0, layout.width, 1.0);
            let size = Size::new(layout.width, 3.0);
            let popup = if self.submenu {
                Popup::new(DROPDOWN_KEY, anchor, size, Menu { fill })
            } else {
                Popup::new(DROPDOWN_KEY, anchor, size, fill)
            };
            vec![popup.z(self.z)]
        }
    }

    const SUBMENU_KEY: PopupKey = PopupKey(8);

    /// A [`Fill`] list whose first row opens a six-wide `'S'` submenu
    /// beside it, as a popup of its own.
    struct Menu {
        fill: Fill,
    }

    impl A11yPrimitive for Menu {
        fn a11y_info(&self) -> A11yInfo {
            A11yInfo::default()
        }
    }

    impl Primitive for Menu {
        type Layout = Rect;
        type Event = ();

        fn id(&self) -> Option<&WidgetId> {
            Some(&self.fill.id)
        }

        fn layout(&self, _ctx: &LayoutCtx, rect: Rect) -> Rect {
            rect
        }

        fn paint(
            &self,
            _layout: &Rect,
            _surface: &mut dyn crate::paint_surface::PaintSurface,
            _env: &crate::PaintEnv,
        ) {
        }

        fn paint_cells(&self, layout: &Rect, cells: &mut dyn CellSurface, env: &crate::PaintEnv) {
            self.fill.paint_cells(layout, cells, env);
        }
    }

    impl Interactive for Menu {
        type State = ();
        type Action = crate::Never;

        const OPENS_POPUPS: bool = true;

        fn handle(
            &self,
            _state: &mut (),
            _event: &RoutedEvent,
            _layout: &Rect,
            _cx: &mut EventCx,
        ) -> Handled<crate::Never> {
            Handled::Ignored
        }

        fn sub_regions(&self, layout: &Rect) -> Vec<(Rect, SubTarget)> {
            self.fill.sub_regions(layout)
        }

        fn popups(&self, _state: &(), layout: &Rect) -> Vec<Popup> {
            let sub = Fill {
                id: WidgetId::new(format!("{}:sub", self.fill.id)),
                ch: 'S',
            };
            let anchor = Rect::new(0.0, 0.0, layout.width, 1.0);
            vec![Popup::new(SUBMENU_KEY, anchor, Size::new(6.0, 3.0), sub)
                .side(crate::popup::PopupSide::After)]
        }
    }

    struct DropdownSpec {
        id: WidgetId,
        rect: Rect,
        open: bool,
        shown: bool,
        list_ch: char,
        z: i32,
        submenu: bool,
    }

    /// Owns each dropdown's `open` flag and applies the events they emit;
    /// paints and routes the same nodes: every dropdown, then a `Fill`
    /// node over the area their lists drop into.
    struct PopupApp {
        dropdowns: Vec<DropdownSpec>,
        received: Vec<UiEvent>,
    }

    impl PopupApp {
        fn one(open: bool) -> Self {
            Self {
                dropdowns: vec![DropdownSpec {
                    id: WidgetId::new("dd"),
                    rect: Rect::new(0.0, 0.0, 10.0, 1.0),
                    open,
                    shown: true,
                    list_ch: 'P',
                    z: 0,
                    submenu: false,
                }],
                received: Vec::new(),
            }
        }

        fn texts(&self) -> Vec<String> {
            self.received
                .iter()
                .filter_map(|e| match e {
                    UiEvent::TextCopied(t) => Some(t.clone()),
                    _ => None,
                })
                .collect()
        }

        fn nodes(&self) -> Vec<(WidgetId, Rect, Box<dyn crate::primitive::DynWidget>)> {
            let mut nodes: Vec<(WidgetId, Rect, Box<dyn crate::primitive::DynWidget>)> = self
                .dropdowns
                .iter()
                .filter(|d| d.shown)
                .map(|d| {
                    let widget: Box<dyn crate::primitive::DynWidget> = Box::new(Dropdown {
                        id: d.id,
                        open: d.open,
                        list_ch: d.list_ch,
                        z: d.z,
                        submenu: d.submenu,
                    });
                    (d.id, d.rect, widget)
                })
                .collect();
            let base = WidgetId::new("base");
            nodes.push((
                base,
                Rect::new(0.0, 1.0, 20.0, 5.0),
                Box::new(Fill { id: base, ch: 'B' }),
            ));
            nodes
        }
    }

    impl AppLogic for PopupApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn crate::Backend, _area: ()) {
            for (_, rect, widget) in self.nodes() {
                let _ = backend.draw_dyn(rect, widget.as_ref(), &());
            }
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn crate::Backend) -> Reaction {
            if let UiEvent::TextCopied(text) = &event {
                for d in &mut self.dropdowns {
                    let prefix = format!("{}:", d.id);
                    match text.strip_prefix(&prefix) {
                        Some("toggle") => d.open = !d.open,
                        Some(rest) if rest.starts_with("dismissed") => d.open = false,
                        _ => {}
                    }
                }
            }
            self.received.push(event);
            Reaction::Redraw
        }

        fn frame_tree(&self, _area: ()) -> FrameTree {
            let mut tree = FrameTree::new();
            for (id, rect, widget) in self.nodes() {
                tree.push(id, rect, widget);
            }
            tree
        }
    }

    fn row(driver: &TuiDriver<PopupApp>, y: usize) -> String {
        driver
            .screen()
            .lines()
            .nth(y)
            .unwrap_or_default()
            .to_string()
    }

    fn escape() -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    #[test]
    fn an_open_popup_paints_above_a_node_painted_after_its_owner() {
        let mut driver = TuiDriver::new(PopupApp::one(true), 30, 10);
        driver.render();

        assert!(
            row(&driver, 1).starts_with("PPPPPPPPPPBBBBBBBBBB"),
            "the list covers the base node it overlaps:\n{}",
            driver.screen()
        );
        assert!(row(&driver, 4).starts_with("BBBBBBBBBBBBBBBBBBBB"));
        let painted = crate::popup::painted_popups();
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].owner, WidgetId::new("dd"));
        assert_eq!(painted[0].rect, Rect::new(0.0, 1.0, 10.0, 3.0));
    }

    #[test]
    fn a_closed_popup_paints_and_routes_nothing() {
        let mut driver = TuiDriver::new(PopupApp::one(false), 30, 10);
        driver.render();
        assert!(row(&driver, 1).starts_with("BBBBBBBBBBBBBBBBBBBB"));

        driver.click(2.0, 2.0);
        assert_eq!(driver.app().texts(), vec!["base:pressed".to_string()]);
    }

    #[test]
    fn a_press_on_a_popup_reaches_its_owner_and_not_the_node_below() {
        let mut driver = TuiDriver::new(PopupApp::one(true), 30, 10);
        driver.render();

        driver.click(2.0, 2.0);

        assert_eq!(
            driver.app().texts(),
            vec!["dd:picked:Some(1)".to_string()],
            "row 2 is the list's second row, sub-target 1"
        );
    }

    #[test]
    fn an_outside_press_dismisses_the_popup_and_still_reaches_its_target() {
        let mut driver = TuiDriver::new(PopupApp::one(true), 30, 10);
        driver.render();

        driver.click(15.0, 3.0);

        assert_eq!(
            driver.app().texts(),
            vec![
                "dd:dismissed:OutsideClick".to_string(),
                "base:pressed".to_string()
            ]
        );
        assert!(!driver.app().dropdowns[0].open);
        assert!(row(&driver, 1).starts_with("BBBBBBBBBBBBBBBBBBBB"));
    }

    #[test]
    fn a_press_on_the_owner_itself_does_not_dismiss() {
        let mut driver = TuiDriver::new(PopupApp::one(true), 30, 10);
        driver.render();

        driver.click(2.0, 0.0);

        assert_eq!(driver.app().texts(), vec!["dd:toggle".to_string()]);
    }

    #[test]
    fn escape_dismisses_the_popup_and_is_claimed() {
        let mut driver = TuiDriver::new(PopupApp::one(true), 30, 10);
        driver.render();

        driver.dispatch(escape());

        assert_eq!(
            driver.app().received.len(),
            1,
            "{:?}",
            driver.app().received
        );
        assert_eq!(
            driver.app().texts(),
            vec!["dd:dismissed:Escape".to_string()]
        );
    }

    #[test]
    fn a_move_over_a_popup_reaches_its_owner() {
        let mut driver = TuiDriver::new(PopupApp::one(true), 30, 10);
        driver.render();

        driver.dispatch(UiEvent::MouseMoved {
            position: Point::new(3.0, 2.0),
            buttons: Default::default(),
        });

        let moves = crate::widget_state::with_widget_states(|s| {
            s.get(&WidgetId::new("dd"))
                .and_then(|s| s.downcast_ref::<DropdownState>())
                .map(|s| s.popup_moves)
        });
        assert_eq!(moves, Some(1));
    }

    /// Two open lists overlap; the higher `z` paints on top and takes the
    /// press, though its owner is the earlier node.
    #[test]
    fn the_higher_z_popup_paints_on_top_and_wins_the_hit() {
        let mut app = PopupApp::one(true);
        app.dropdowns[0].z = 1;
        app.dropdowns.push(DropdownSpec {
            id: WidgetId::new("dd2"),
            rect: Rect::new(4.0, 0.0, 10.0, 1.0),
            open: true,
            shown: true,
            list_ch: 'Q',
            z: 0,
            submenu: false,
        });
        let mut driver = TuiDriver::new(app, 30, 10);
        driver.render();

        assert!(
            row(&driver, 2).starts_with("PPPPPPPPPPQQQQBBBBBB"),
            "dd's z=1 list covers dd2's z=0 list where they overlap:\n{}",
            driver.screen()
        );

        driver.click(6.0, 2.0);
        assert_eq!(driver.app().texts(), vec!["dd:picked:Some(1)".to_string()]);
    }

    /// A popup opened by a popup's content paints above it, is
    /// hit-tested like it, and its events reach the root owner.
    #[test]
    fn a_nested_popup_paints_and_routes_to_the_root_owner() {
        let mut app = PopupApp::one(true);
        app.dropdowns[0].submenu = true;
        let mut driver = TuiDriver::new(app, 30, 10);
        driver.render();

        assert!(
            row(&driver, 2).starts_with("PPPPPPPPPPSSSSSSBBBB"),
            "the submenu sits beside the list, over the base node:\n{}",
            driver.screen()
        );
        let painted = crate::popup::painted_popups();
        assert_eq!(painted.len(), 2);
        assert!(painted.iter().all(|p| p.owner == WidgetId::new("dd")));
        assert_eq!(painted[1].key, SUBMENU_KEY);
        assert_eq!(painted[1].rect, Rect::new(10.0, 1.0, 6.0, 3.0));

        driver.click(12.0, 2.0);
        assert_eq!(
            driver.app().texts(),
            vec!["dd:subpicked:Some(1)".to_string()],
            "the press reaches the owner, dismisses nothing and never \
             reaches the base node"
        );
    }

    /// The dropdown's state outlives every per-event rebuild of the
    /// widget, reaches its paint, and starts over once it leaves the
    /// frame and comes back.
    #[test]
    fn widget_state_persists_across_frames_reaches_paint_and_resets_on_removal() {
        let mut driver = TuiDriver::new(PopupApp::one(false), 30, 10);
        driver.render();
        assert_eq!(
            PAINTED_PRESSES.with(Cell::get),
            Some(None),
            "no state before the first event"
        );

        driver.click(2.0, 0.0);
        driver.render();
        driver.click(2.0, 0.0);
        driver.render();
        assert_eq!(PAINTED_PRESSES.with(Cell::get), Some(Some(2)));

        driver.app_mut().dropdowns[0].shown = false;
        driver.dispatch(UiEvent::MouseMoved {
            position: Point::new(25.0, 9.0),
            buttons: Default::default(),
        });
        assert!(
            !crate::widget_state::with_widget_states(|s| s.contains(&WidgetId::new("dd"))),
            "a widget missing from the frame loses its state"
        );

        driver.app_mut().dropdowns[0].shown = true;
        driver.render();
        assert_eq!(PAINTED_PRESSES.with(Cell::get), Some(None));
        driver.click(2.0, 0.0);
        driver.render();
        assert_eq!(PAINTED_PRESSES.with(Cell::get), Some(Some(1)));
    }
}
