//! `Select` primitive: a standalone single-choice option picker, on the
//! widget contract (`Primitive` + `Interactive`).
//!
//! A select is the standalone form of [`FieldKind::Dropdown`]: it paints
//! through the same per-kind control painter a label-less `Form` row of
//! that kind uses, and Up/Down move and commit the choice in one step
//! with no separate open step — the [`step_for_key`] a `Form` dropdown
//! row uses too. On a cell grid a left press advances to the next option
//! directly, the same one-step move; on a pixel backend a field press
//! only opens the option list (see below) and a row pick in it commits
//! the choice. Every change reaches the host as
//! `UiEvent::Form(id, FormEvent::DropdownChanged { .. })`, the event a
//! `Form` dropdown row already reports.
//!
//! # The open popup is widget-owned
//!
//! [`Select::popups`]'s option list shows while *either* the app sets
//! [`Select::focused`] *or* [`SelectState`]'s own `open` latch is set —
//! the same OR-in a `Form`'s own `live()` uses to adopt `Form.focused_field`
//! from its persistent state, applied here to a plain `bool` instead of
//! an `Option`. On a pixel backend, [`Select`]'s
//! [`crate::interactive::Interactive::handle`] toggles that latch on a
//! field press or an assistive-technology click, and sets it on
//! Enter/Space/Alt+Down while this select already has routing focus, so
//! the list opens on the very next frame with no app round-trip and no
//! change to [`Select::selected_idx`]; a row pick, an outside dismiss
//! ([`crate::interactive::RoutedEvent::PopupDismissed`]) or losing focus
//! clears it again. On a cell grid the latch is set but never read back
//! by [`Select::popups`] (gated on `!layout.cells`, since
//! `cell_paint::draw_field_dropdown` already paints the same list past
//! this layout's own one-row area).

use serde::{Deserialize, Serialize};

use crate::event::{Key, NamedKey, Rect};
use crate::primitives::form::{BareFieldLayout, FieldKind, FormEvent};
use crate::types::{StyledText, WidgetId};
use crate::Handled;

/// A standalone single-choice option picker.
///
/// # Examples
///
/// ```
/// use quadraui::{Select, WidgetId};
///
/// let select = Select::new(WidgetId::new("theme"), vec!["Light".into(), "Dark".into()]);
/// assert_eq!(select.selected_idx, 0);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Select {
    pub id: WidgetId,
    /// The options, in order.
    pub options: Vec<String>,
    /// The chosen option's index into `options`.
    #[serde(default)]
    pub selected_idx: usize,
    /// A disabled select paints dimmed and ignores every gesture.
    #[serde(default)]
    pub disabled: bool,
    /// Whether to paint the focused-row wash. The app owns it; a click,
    /// a key or an outside dismiss never writes it back — that latch
    /// lives in [`SelectState`] instead, OR'd into [`Select::popups`]'s
    /// own open condition.
    #[serde(default)]
    pub focused: bool,
}

impl Select {
    /// An enabled, unfocused select over `options` with the first chosen.
    pub fn new(id: WidgetId, options: Vec<String>) -> Self {
        Self {
            id,
            options,
            selected_idx: 0,
            disabled: false,
            focused: false,
        }
    }

    /// The [`FieldKind`] this select paints as.
    pub(crate) fn field_kind(&self) -> FieldKind {
        FieldKind::Dropdown {
            options: self
                .options
                .iter()
                .map(|o| StyledText::plain(o.clone()))
                .collect(),
            selected_idx: self.selected_idx,
        }
    }

    /// `idx` as a change, or `None` when disabled, empty or already
    /// chosen.
    fn choose(&self, idx: Option<usize>) -> Handled<SelectAction> {
        match idx {
            Some(idx) if !self.disabled && idx != self.selected_idx => {
                Handled::Event(SelectAction::Changed(idx))
            }
            _ => Handled::Ignored,
        }
    }
}

/// The option one key moves a choice at `selected` among `len` options
/// to: Up the previous, Down the next, clamped (never wrapping). `None`
/// for any other key, an empty list, or a move already at that end.
/// Shared by [`Select`] and a `Form`'s `Dropdown` row.
pub(crate) fn step_for_key(selected: usize, len: usize, key: &Key) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let next = match key {
        Key::Named(NamedKey::Up) => selected.saturating_sub(1),
        Key::Named(NamedKey::Down) => (selected + 1).min(last),
        _ => return None,
    }
    .min(last);
    (next != selected).then_some(next)
}

/// The option a wheel notch over the open option list moves a choice at
/// `selected` among `len` options to, clamped (never wrapping). `None`
/// for a sub-row gesture, an empty list, or a move already at that end.
///
/// Neither [`Select`] nor a `Form`'s `Dropdown` row keeps a highlighted
/// row separate from the committed selection (see [`FieldKind::Dropdown`]'s
/// doc), so there is no independent "scroll the view without choosing"
/// state to scroll instead — the wheel moves the same selection Up/Down
/// already does, which is also what keeps options past
/// [`super::form::MAX_DROPDOWN_OPTION_ROWS`] reachable with the mouse.
/// Shared by [`Select`] and a `Form`'s `Dropdown` row.
pub(crate) fn wheel_step(selected: usize, len: usize, dy: f32) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let delta = crate::primitives::scrollbar::wheel_row_delta(dy, 1.0);
    if delta == 0 {
        return None;
    }
    let next = (selected as isize + delta).clamp(0, last as isize) as usize;
    (next != selected).then_some(next)
}

/// What a [`Select`]'s [`crate::interactive::Interactive::handle`]
/// resolves one gesture to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectAction {
    /// The choice moved; carries the new index into `options`.
    Changed(usize),
}

impl crate::interactive::WidgetAction for SelectAction {
    fn into_ui_event(self, id: WidgetId) -> crate::UiEvent {
        match self {
            SelectAction::Changed(selected_idx) => {
                crate::UiEvent::Form(id, FormEvent::DropdownChanged { id, selected_idx })
            }
        }
    }
}

impl crate::primitive::Primitive for Select {
    type Layout = BareFieldLayout;
    type Event = ();

    fn id(&self) -> Option<&WidgetId> {
        Some(&self.id)
    }

    /// One row tall; no natural width — the box fills the width it is
    /// given.
    fn measure(
        &self,
        ctx: &crate::primitive::LayoutCtx,
        _avail: crate::primitive::Size,
    ) -> crate::NaturalSize {
        crate::NaturalSize::new(None, Some(ctx.line_height.max(1.0)))
    }

    fn layout(&self, ctx: &crate::primitive::LayoutCtx, rect: Rect) -> BareFieldLayout {
        let cells = matches!(ctx.units(), crate::primitive::Units::Cells);
        let area = if cells {
            crate::primitive::cell_grid_rect(rect)
        } else {
            rect
        };
        BareFieldLayout {
            area,
            track: None,
            cells,
            row_height: if ctx.line_height > 0.0 {
                ctx.line_height
            } else {
                1.0
            },
        }
    }

    fn paint(
        &self,
        layout: &BareFieldLayout,
        surface: &mut dyn crate::paint_surface::PaintSurface,
        env: &crate::PaintEnv,
    ) {
        crate::primitives::form::paint_bare_field_pixels(
            surface,
            layout,
            &self.field_kind(),
            self.disabled,
            self.focused,
            env.theme(),
        );
    }

    #[cfg(feature = "tui")]
    fn paint_cells(
        &self,
        layout: &BareFieldLayout,
        cells: &mut dyn crate::CellSurface,
        env: &crate::PaintEnv,
    ) {
        crate::primitives::form::paint_bare_field_cells(
            cells,
            layout,
            &self.field_kind(),
            self.disabled,
            self.focused,
            env.theme(),
        );
    }
}

/// [`Select`]'s persistent interaction state: the open/focus latch
/// [`Interactive::handle`] sets on a click or an open key, read back by
/// [`Select::popups`] on the very next frame so the host needs no
/// round-trip through [`Select::focused`] to show the list.
#[derive(Debug, Default)]
pub struct SelectState {
    /// Whether the option list is latched open, independent of
    /// [`Select::focused`] (which [`Select::popups`] still OR's in, for
    /// an app that wants to force it open itself).
    open: bool,
}

impl crate::interactive::Interactive for Select {
    type State = SelectState;
    type Action = SelectAction;

    fn focus(&self) -> crate::interactive::FocusSpec {
        crate::interactive::FocusSpec::Stop
    }

    const OPENS_POPUPS: bool = true;

    /// The full option list, below the control, while [`Select::focused`]
    /// or [`SelectState::open`] is latched — on a pixel backend only (see
    /// [`BareFieldLayout::cells`]'s doc; on a cell grid
    /// `cell_paint::draw_field_dropdown` already paints the same list past
    /// this layout's own one-row `area`).
    fn popups(&self, state: &SelectState, layout: &BareFieldLayout) -> Vec<crate::popup::Popup> {
        if layout.cells || self.disabled || self.options.is_empty() || !(self.focused || state.open)
        {
            return Vec::new();
        }
        let options: Vec<StyledText> = self
            .options
            .iter()
            .map(|o| StyledText::plain(o.clone()))
            .collect();
        let anchor = Rect::new(0.0, 0.0, layout.area.width, layout.area.height);
        vec![crate::primitives::form::dropdown_options_popup(
            dropdown_popup_id(self.id),
            &options,
            self.selected_idx,
            anchor,
            layout.row_height,
        )]
    }

    fn a11y_actions(&self, _state: &SelectState) -> Vec<crate::a11y::A11yAction> {
        if self.disabled {
            Vec::new()
        } else {
            vec![
                crate::a11y::A11yAction::Focus,
                crate::a11y::A11yAction::Click,
            ]
        }
    }

    /// Up/Down move and commit the choice. On a cell grid, a field press
    /// (or the assistive-technology click) advances to the next option
    /// directly, the same one-step move, and latches [`SelectState::open`]
    /// though nothing reads it back there. On a pixel backend, a field
    /// press (or the click) only toggles [`SelectState::open`], taking
    /// focus but never moving the choice, so [`Self::popups`] shows or
    /// hides the list on the very next frame with no app round-trip.
    /// Enter, Space and Alt+Down latch it open the same way without
    /// moving the choice, while this select already holds routing focus
    /// (a [`RoutedEvent::Key`] only ever reaches the widget that does). A
    /// press on [`Self::popups`]'s open list ([`RoutedEvent::PopupEvent`])
    /// commits that row directly and clears the latch, the same close a
    /// click elsewhere already triggers; a wheel notch over it moves the
    /// choice the same way Up/Down does without closing it, so an option
    /// past the popup's visible window is still reachable with the mouse;
    /// dismissing it ([`RoutedEvent::PopupDismissed`]) or losing focus
    /// ([`RoutedEvent::FocusOut`]) has no selection to roll back, so
    /// either only clears the latch.
    fn handle(
        &self,
        state: &mut SelectState,
        event: &crate::interactive::RoutedEvent,
        layout: &BareFieldLayout,
        cx: &mut crate::interactive::EventCx,
    ) -> Handled<SelectAction> {
        use crate::interactive::{PointerKind, RoutedEvent};

        let next = || {
            step_for_key(
                self.selected_idx,
                self.options.len(),
                &Key::Named(NamedKey::Down),
            )
        };
        // On a cell grid the popup is still suppressed (`Self::popups`
        // returns nothing for `layout.cells`), so `cell_paint`'s own
        // dropdown painter is the only option list this press can reach;
        // advancing to the next option in one step is how a TUI select
        // has always worked (`tests/tui_widgets_b/widget_contract_select.rs`). On a
        // pixel backend the popup is real, so a field press only toggles
        // `state.open` — the `ComboBox` field-press contract this slice
        // matches — and leaves the choice untouched until a row in the
        // open list is pressed.
        let mut toggle_open_or_advance = || {
            if layout.cells {
                state.open = !self.disabled;
                match self.choose(next()) {
                    Handled::Ignored => Handled::Consumed,
                    other => other,
                }
            } else if self.disabled {
                Handled::Ignored
            } else {
                state.open = !state.open;
                Handled::Consumed
            }
        };
        match event {
            RoutedEvent::Key(key) => {
                let opens = !self.disabled
                    && match key.key {
                        Key::Named(NamedKey::Down) => key.modifiers.alt,
                        Key::Named(NamedKey::Enter) | Key::Char(' ') => !state.open,
                        _ => false,
                    };
                if opens {
                    state.open = true;
                    Handled::Consumed
                } else {
                    self.choose(step_for_key(
                        self.selected_idx,
                        self.options.len(),
                        &key.key,
                    ))
                }
            }
            RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::MouseButton::Left),
                ..
            } => {
                cx.request_focus(None);
                toggle_open_or_advance()
            }
            RoutedEvent::Action(crate::a11y::A11yAction::Click) => toggle_open_or_advance(),
            RoutedEvent::Action(crate::a11y::A11yAction::Focus) => {
                cx.request_focus(None);
                Handled::Consumed
            }
            RoutedEvent::FocusOut => {
                state.open = false;
                Handled::Ignored
            }
            RoutedEvent::PopupEvent { popup, event }
                if *popup == crate::primitives::form::DROPDOWN_OPTIONS =>
            {
                match event.as_ref() {
                    RoutedEvent::Pointer {
                        kind: PointerKind::Down(crate::MouseButton::Left),
                        sub: Some(crate::interactive::SubTarget(idx)),
                        ..
                    } => {
                        let result = self.choose(Some(*idx as usize));
                        state.open = false;
                        match result {
                            Handled::Ignored => Handled::Consumed,
                            other => other,
                        }
                    }
                    RoutedEvent::Wheel { dy, .. } => {
                        match self.choose(wheel_step(self.selected_idx, self.options.len(), *dy)) {
                            Handled::Ignored => Handled::Consumed,
                            other => other,
                        }
                    }
                    _ => Handled::Consumed,
                }
            }
            RoutedEvent::PopupDismissed { popup, .. }
                if *popup == crate::primitives::form::DROPDOWN_OPTIONS =>
            {
                state.open = false;
                Handled::Consumed
            }
            _ => Handled::Ignored,
        }
    }
}

/// The id [`Select::popups`] gives its open-option-list content —
/// distinct from `id` itself so an a11y tree built from both never
/// collides two nodes under one key.
fn dropdown_popup_id(id: WidgetId) -> WidgetId {
    WidgetId::new(format!("{}__dropdown-options", id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interactive::{Interactive, KeyEvent, RoutedEvent};

    fn key(k: Key) -> RoutedEvent {
        RoutedEvent::Key(KeyEvent {
            key: k,
            modifiers: Default::default(),
            repeat: false,
        })
    }

    fn handle(select: &Select, event: RoutedEvent) -> Handled<SelectAction> {
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 10.0, 1.0),
            track: None,
            ..Default::default()
        };
        crate::compose::widget_host::with_cx(select.id, crate::primitive::Units::Cells, |cx| {
            select.handle(&mut SelectState::default(), &event, &layout, cx)
        })
        .0
    }

    fn three() -> Select {
        Select::new(WidgetId::new("s"), vec!["a".into(), "b".into(), "c".into()])
    }

    #[test]
    fn up_and_down_move_and_commit_clamped_at_the_ends() {
        let mut select = three();
        assert_eq!(
            handle(&select, key(Key::Named(NamedKey::Down))),
            Handled::Event(SelectAction::Changed(1))
        );
        assert_eq!(
            handle(&select, key(Key::Named(NamedKey::Up))),
            Handled::Ignored
        );
        select.selected_idx = 2;
        assert_eq!(
            handle(&select, key(Key::Named(NamedKey::Down))),
            Handled::Ignored
        );
    }

    /// Enter and Space don't move the choice, but latch
    /// [`SelectState::open`] open while the select isn't already — the
    /// list then opens on the very next frame with no app round-trip.
    /// Alt+Down does the same, regardless of the current latch.
    #[test]
    fn enter_space_and_alt_down_latch_the_list_open() {
        let select = three();
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 10.0, 1.0),
            track: None,
            ..Default::default()
        };
        let handle_with_state = |state: &mut SelectState, event: RoutedEvent| {
            crate::compose::widget_host::with_cx(select.id, crate::primitive::Units::Cells, |cx| {
                select.handle(state, &event, &layout, cx)
            })
            .0
        };

        let mut state = SelectState::default();
        assert_eq!(
            handle_with_state(&mut state, key(Key::Named(NamedKey::Enter))),
            Handled::Consumed
        );
        assert!(state.open);
        assert_eq!(select.selected_idx, 0, "Enter never moves the choice");

        // Already open: Enter is left for the app (no second open to
        // latch, nothing else to do with it here).
        assert_eq!(
            handle_with_state(&mut state, key(Key::Named(NamedKey::Enter))),
            Handled::Ignored
        );

        let mut state = SelectState::default();
        assert_eq!(
            handle_with_state(&mut state, key(Key::Char(' '))),
            Handled::Consumed
        );
        assert!(state.open);

        let mut state = SelectState::default();
        let alt_down = RoutedEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Down),
            modifiers: crate::types::Modifiers {
                alt: true,
                ..Default::default()
            },
            repeat: false,
        });
        assert_eq!(handle_with_state(&mut state, alt_down), Handled::Consumed);
        assert!(state.open);
        assert_eq!(select.selected_idx, 0, "Alt+Down opens without moving");
    }

    /// A disabled select never latches the list open, matching every
    /// other method's "disabled means inert" contract.
    #[test]
    fn a_disabled_select_never_latches_open() {
        let mut disabled = three();
        disabled.disabled = true;
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 10.0, 1.0),
            track: None,
            ..Default::default()
        };
        let mut state = SelectState::default();
        let _ = crate::compose::widget_host::with_cx(
            disabled.id,
            crate::primitive::Units::Cells,
            |cx| {
                disabled.handle(
                    &mut state,
                    &RoutedEvent::Pointer {
                        kind: crate::interactive::PointerKind::Down(crate::MouseButton::Left),
                        sub: None,
                        local: crate::event::Point::new(0.0, 0.0),
                        mods: Default::default(),
                    },
                    &layout,
                    cx,
                )
            },
        );
        assert!(!state.open);
    }

    #[test]
    fn an_empty_or_disabled_select_never_changes() {
        let empty = Select::new(WidgetId::new("s"), Vec::new());
        assert_eq!(
            handle(&empty, key(Key::Named(NamedKey::Down))),
            Handled::Ignored
        );
        let mut disabled = three();
        disabled.disabled = true;
        assert_eq!(
            handle(&disabled, key(Key::Named(NamedKey::Down))),
            Handled::Ignored
        );
    }

    /// The assistive-technology leg of the group-F event parity
    /// (`tests/group_f_event_parity.rs`): a `Click` action routed through
    /// [`crate::a11y::route_widget_action`] reports the same event a
    /// mouse click on the field does.
    #[test]
    fn a_click_action_matches_the_parity_event() {
        let id = WidgetId::new("sel");
        let select = Select::new(id, vec!["One".into(), "Two".into(), "Three".into()]);
        let mut tree = crate::frame_tree::FrameTree::new();
        tree.push(id, Rect::new(0.0, 0.0, 16.0, 1.0), Box::new(select));
        let mut states = crate::widget_state::WidgetStateStore::new();
        let ctx = crate::primitive::LayoutCtx::new(1.0, 1.0, false);
        let events = crate::a11y::route_widget_action(
            &tree,
            &mut states,
            &ctx,
            id,
            crate::a11y::A11yAction::Click,
        );
        assert_eq!(
            events,
            vec![crate::UiEvent::Form(
                id,
                crate::FormEvent::DropdownChanged {
                    id,
                    selected_idx: 1
                }
            )]
        );
    }

    fn focused_three() -> (WidgetId, Select) {
        let id = WidgetId::new("env");
        let mut select = Select::new(id, vec!["local".into(), "staging".into(), "prod".into()]);
        select.focused = true;
        (id, select)
    }

    fn popups_at(
        select: &Select,
        state: &SelectState,
        ctx: &crate::primitive::LayoutCtx,
    ) -> Vec<crate::popup::Popup> {
        use crate::interactive::Interactive;
        let layout =
            crate::primitive::Primitive::layout(select, ctx, Rect::new(0.0, 0.0, 80.0, 1.0));
        Interactive::popups(select, state, &layout)
    }

    /// A focused select opens its option-list popup, sized to its three
    /// choices at the layout's own row pitch — on a pixel backend only;
    /// unfocused, disabled or on a cell grid, there is nothing to open.
    #[test]
    fn a_focused_select_opens_its_option_list_on_pixel_but_not_on_cells() {
        let (_, select) = focused_three();
        let state = SelectState::default();
        let pixel_ctx = crate::primitive::LayoutCtx::new(20.0, 10.0, false);
        let popups = popups_at(&select, &state, &pixel_ctx);
        assert_eq!(popups.len(), 1);
        assert_eq!(popups[0].size.height, 3.0 * 20.0);

        let cell_ctx = crate::primitive::LayoutCtx::new(1.0, 1.0, false);
        assert!(popups_at(&select, &state, &cell_ctx).is_empty());

        let mut unfocused = select.clone();
        unfocused.focused = false;
        assert!(popups_at(&unfocused, &state, &pixel_ctx).is_empty());
    }

    /// The open latch stands in for [`Select::focused`] on its own: a
    /// select the app never flags `focused` still opens its popup once
    /// [`Interactive::handle`] latches [`SelectState::open`] — the click
    /// (or Enter/Space/Alt+Down) round-trips through no app state at
    /// all before the very next frame's [`Select::popups`] sees it.
    #[test]
    fn the_open_latch_opens_the_popup_with_no_app_round_trip() {
        let (_, select) = focused_three();
        let mut unfocused = select.clone();
        unfocused.focused = false;
        let pixel_ctx = crate::primitive::LayoutCtx::new(20.0, 10.0, false);

        let closed = SelectState::default();
        assert!(popups_at(&unfocused, &closed, &pixel_ctx).is_empty());

        let latched = SelectState { open: true };
        assert_eq!(popups_at(&unfocused, &latched, &pixel_ctx).len(), 1);
    }

    /// A press on the open list's 2nd or 3rd row jumps straight to it —
    /// the same commit a left press on the control would reach only by
    /// cycling through every option in between.
    #[test]
    fn a_press_on_the_second_or_third_row_commits_it() {
        use crate::interactive::{EventCx, PointerKind, SubTarget};

        let (id, select) = focused_three();
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 80.0, 1.0),
            track: None,
            cells: false,
            row_height: 20.0,
        };
        let row_click = |idx: u64| RoutedEvent::PopupEvent {
            popup: crate::primitives::form::DROPDOWN_OPTIONS,
            event: Box::new(RoutedEvent::Pointer {
                kind: PointerKind::Down(crate::MouseButton::Left),
                sub: Some(SubTarget(idx)),
                local: crate::event::Point::new(0.0, 0.0),
                mods: Default::default(),
            }),
        };
        let handle = |event: RoutedEvent| -> Handled<SelectAction> {
            crate::compose::widget_host::with_cx(
                id,
                crate::primitive::Units::Pixels,
                |cx: &mut EventCx| select.handle(&mut SelectState::default(), &event, &layout, cx),
            )
            .0
        };

        assert_eq!(
            handle(row_click(1)),
            Handled::Event(SelectAction::Changed(1))
        );
        assert_eq!(
            handle(row_click(2)),
            Handled::Event(SelectAction::Changed(2))
        );
        // The already-selected row's own press is a no-op, same as every
        // other `choose` path.
        assert_eq!(handle(row_click(0)), Handled::Consumed);
    }

    /// A field press on a pixel backend only latches [`SelectState::open`]
    /// open, taking focus but never touching [`Select::selected_idx`] —
    /// the "click to see the options" gesture the parent spec requires
    /// not to change the value. Escape closing the popup
    /// ([`RoutedEvent::PopupDismissed`]) clears the latch the same way,
    /// also leaving the choice untouched.
    #[test]
    fn a_pixel_press_latches_open_without_choosing_and_escape_closes_without_choosing() {
        use crate::interactive::{EventCx, PointerKind};

        let (id, select) = focused_three();
        let mut unfocused = select.clone();
        unfocused.focused = false;
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 80.0, 1.0),
            track: None,
            cells: false,
            row_height: 20.0,
        };
        let press = RoutedEvent::Pointer {
            kind: PointerKind::Down(crate::MouseButton::Left),
            sub: None,
            local: crate::event::Point::new(0.0, 0.0),
            mods: Default::default(),
        };
        let mut state = SelectState::default();
        let result = crate::compose::widget_host::with_cx(
            id,
            crate::primitive::Units::Pixels,
            |cx: &mut EventCx| unfocused.handle(&mut state, &press, &layout, cx),
        )
        .0;
        assert_eq!(result, Handled::Consumed);
        assert!(state.open, "a field press latches the list open");
        assert_eq!(
            unfocused.selected_idx, 0,
            "a field press never moves the choice on a pixel backend"
        );

        let dismiss = RoutedEvent::PopupDismissed {
            popup: crate::primitives::form::DROPDOWN_OPTIONS,
            reason: crate::popup::DismissReason::Escape,
        };
        let result = crate::compose::widget_host::with_cx(
            id,
            crate::primitive::Units::Pixels,
            |cx: &mut EventCx| unfocused.handle(&mut state, &dismiss, &layout, cx),
        )
        .0;
        assert_eq!(result, Handled::Consumed);
        assert!(!state.open, "Escape closes the latch");
        assert_eq!(
            unfocused.selected_idx, 0,
            "Escape never moves the choice either"
        );
    }

    /// A second field press while the list is already open closes it
    /// again instead of cycling to the next option — the same
    /// open/close toggle a combo box's own field press is.
    #[test]
    fn a_second_pixel_press_closes_the_list_instead_of_cycling() {
        use crate::interactive::{EventCx, PointerKind};

        let (id, select) = focused_three();
        let mut unfocused = select.clone();
        unfocused.focused = false;
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 80.0, 1.0),
            track: None,
            cells: false,
            row_height: 20.0,
        };
        let press = RoutedEvent::Pointer {
            kind: PointerKind::Down(crate::MouseButton::Left),
            sub: None,
            local: crate::event::Point::new(0.0, 0.0),
            mods: Default::default(),
        };
        let mut state = SelectState { open: true };
        let result = crate::compose::widget_host::with_cx(
            id,
            crate::primitive::Units::Pixels,
            |cx: &mut EventCx| unfocused.handle(&mut state, &press, &layout, cx),
        )
        .0;
        assert_eq!(result, Handled::Consumed);
        assert!(!state.open, "a second press on an open select closes it");
        assert_eq!(unfocused.selected_idx, 0);
    }

    /// Losing routing focus while the list is latched open clears the
    /// latch too, so an open popup never outlives the focus that opened
    /// it (the way `activity_bar` and `toast` already reset their own
    /// transient state on `FocusOut`).
    #[test]
    fn losing_focus_clears_the_open_latch() {
        let select = three();
        let mut state = SelectState { open: true };
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 10.0, 1.0),
            track: None,
            ..Default::default()
        };
        let _ = crate::compose::widget_host::with_cx(
            select.id,
            crate::primitive::Units::Pixels,
            |cx| select.handle(&mut state, &RoutedEvent::FocusOut, &layout, cx),
        );
        assert!(!state.open);
    }

    /// A wheel notch over the open list moves the choice the same way
    /// Up/Down already does, clamped at either end — the mouse-only path
    /// to an option past the popup's visible window.
    #[test]
    fn a_wheel_notch_over_the_popup_moves_the_choice_and_clamps() {
        use crate::interactive::EventCx;

        let (id, mut select) = focused_three();
        let layout = BareFieldLayout {
            area: Rect::new(0.0, 0.0, 80.0, 1.0),
            track: None,
            cells: false,
            row_height: 20.0,
        };
        let wheel = |dy: f32| RoutedEvent::PopupEvent {
            popup: crate::primitives::form::DROPDOWN_OPTIONS,
            event: Box::new(RoutedEvent::Wheel {
                dx: 0.0,
                dy,
                local: crate::event::Point::new(0.0, 0.0),
                mods: Default::default(),
            }),
        };
        let handle = |select: &Select, event: RoutedEvent| -> Handled<SelectAction> {
            crate::compose::widget_host::with_cx(
                id,
                crate::primitive::Units::Pixels,
                |cx: &mut EventCx| select.handle(&mut SelectState::default(), &event, &layout, cx),
            )
            .0
        };

        assert_eq!(
            handle(&select, wheel(-1.0)),
            Handled::Event(SelectAction::Changed(1))
        );
        select.selected_idx = 1;
        assert_eq!(
            handle(&select, wheel(-1.0)),
            Handled::Event(SelectAction::Changed(2))
        );
        select.selected_idx = 2;
        // Already at the last option: scrolling further the same way is
        // a no-op, same as Down at the end.
        assert_eq!(handle(&select, wheel(-1.0)), Handled::Consumed);
        assert_eq!(
            handle(&select, wheel(1.0)),
            Handled::Event(SelectAction::Changed(1))
        );
    }
}
