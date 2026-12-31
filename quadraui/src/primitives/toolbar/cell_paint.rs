//! Cell-grid rasteriser for [`Toolbar`] — the glyph-picking half of this
//! widget's TUI story, painting whatever [`super::cell_layout`]
//! resolved.
//!
//! Paints a single-row strip of `[icon label (key)]` cells with hit
//! zones per `Action`. Separators render as a dim ` │ ` cell; non-
//! clickable `Label` items paint their text in `theme.muted_fg`. A
//! `Group` paints one shared `[ … ]` bracket pair around its children,
//! with a `│` divider between them and no bracket of its own per child —
//! see [`draw_group_horizontal`]. When the bar is narrower than a `Group`
//! needs, it degrades through [`super::cell_layout`]'s own
//! `GroupDegradeTier`: full labels, then icon-only children, then flat
//! (ungrouped) items.
//!
//! ## Per-state colouring
//!
//! Priority (highest first): pressed → hovered → focused → is_active → enabled.
//!
//! | State                      | Foreground              | Background           |
//! |-----------------------------|-------------------------|----------------------|
//! | Action, enabled             | `theme.foreground`      | `bar_bg`             |
//! | Action, disabled            | `theme.muted_fg`        | `bar_bg`             |
//! | Action, is_active           | `theme.foreground`      | `theme.selected_bg`  |
//! | Action, focused             | `theme.foreground`      | `theme.accent_bg`    |
//! | Action, hovered             | `theme.hover_fg`        | `theme.hover_bg`     |
//! | Action, pressed             | `theme.foreground`      | `theme.selected_bg`  |
//! | Separator                   | `theme.muted_fg`        | `bar_bg`             |
//! | Label                       | `Label.fg` or `muted_fg`| `bar_bg`             |
//! | Group interior, resting/disabled | enabled/muted as above | `group_bg`       |
//! | Group interior, hovered/active   | same as Action above   | unchanged (own fill) |
//!
//! `bar_bg` is `Toolbar.bg.unwrap_or(theme.header_bg)`. `group_bg` is
//! `bar_bg.darken(0.15)` ([`draw_group_horizontal`]) — the brackets,
//! inter-child dividers, and a resting or disabled child's own
//! background all paint this slightly darker tint instead of `bar_bg`,
//! distinguishing a group's interior from the rest of the bar (the TUI
//! counterpart of `native_surface_paint::paint_group`'s GUI fill).
//! Hovered/pressed/active states inside a group keep their own existing
//! background (`hover_bg`/`active_bg`), unaffected by the tint.
//!
//! Focus is [`Toolbar::focused_index`], which the host advances with
//! Tab / Shift-Tab and activates with Enter / Space (or, on the widget
//! contract, [`crate::interactive::Interactive::handle`]'s own
//! `ToolbarState` cursor); this rasteriser is purely declarative.
//! [`Toolbar::hovered_index`] is the same shape for hover: a host that
//! drives this widget directly, bypassing the ambient `hovered_id`
//! altogether, names the hovered button by index instead. A button
//! paints hovered when either source names it.
//!
//! Paints through [`crate::CellSurface`] rather than a
//! [`crate::paint_surface::PaintSurface`]: a terminal rasteriser picks
//! individual glyphs (`[`, `]`, `│`, `▾`, `»`) and reckons in
//! [`char_cell_width`] columns, neither of which a pixel-shaped verb can
//! express.

use ratatui::layout::Rect;

use super::cell_layout::{
    group_caption_row, rail_layout_options, tui_text_row, tui_toolbar_effective_layout,
    tui_toolbar_layout_with_options, tui_toolbar_layout_with_overflow,
};
use super::{
    is_large_action, overflow_indicator_button, Toolbar, ToolbarButton, ToolbarItemKind,
    ToolbarLayout, ToolbarLayoutOptions, ToolbarOrientation, ToolbarOverflow,
    ToolbarOverflowPriorities, ToolbarPaintOptions, ToolbarRailStyle, VisibleToolbarItem,
};
use crate::cell_surface::{solid_style, CellModifier, CellStyle, CellSurface};
use crate::text_util::{char_cell_width, display_width, fit_chars_to_cells};
use crate::theme::Theme;
use crate::types::{Color, WidgetId};

/// Minimum cell width for a [`ToolbarButton::Field`] to paint its full
/// `[icon value ×]` box. Narrower than this (only reachable via a
/// [`ToolbarOverflow::Menu`] layout that couldn't fit even `width`'s own
/// minimum once every droppable item was gone), it paints a single
/// centred magnifier glyph instead — the "icon-only search action" that
/// variant's own doc describes. Mirrors the GUI rasteriser's own
/// `FIELD_ICON_ONLY_PX` floor in spirit, not value — a cell and a px/DIP
/// aren't the same unit.
const FIELD_ICON_ONLY_CELLS: u16 = 3;

/// Char sequence for one button's `icon label (key hint)` content, with
/// the same icon-only compaction [`super::cell_item_width`]'s `Action` arm
/// measures against (drop the trailing space after the icon when there's
/// no label to separate it from). Shared by every call site that paints
/// this exact content — a flat `Action`, a `Group` child, and the
/// vertical rail's own one-row `Action` — so the three can't drift.
/// Callers wrap the result with their own leading/trailing cells: a
/// `[`/`]` bracket pair for a standalone button, or two blank cells for a
/// `Group` child painting inside the group's own shared bracket.
fn action_content_cells(icon: Option<&str>, label: &str, key_hint: Option<&str>) -> Vec<char> {
    let label_w = display_width(label);
    let icon_only = icon.is_some() && label_w == 0;
    let mut cells = Vec::new();
    if let Some(icon) = icon {
        for ch in icon.chars() {
            cells.push(ch);
        }
        if !icon_only {
            cells.push(' ');
        }
    }
    for ch in label.chars() {
        cells.push(ch);
    }
    if let Some(hint) = key_hint {
        cells.push(' ');
        cells.push('(');
        for ch in hint.chars() {
            cells.push(ch);
        }
        cells.push(')');
    }
    cells
}

/// A non-`Large` [`ToolbarButton::SplitButton`]'s cells: its primary
/// action's `[ icon label ` then `│▾]` — the divider, then the chevron
/// in the two-cell strip [`super::SPLIT_CHEVRON_CELLS`] reserves.
fn split_button_cells(icon: Option<&str>, label: &str) -> Vec<char> {
    let mut cells = vec!['[', ' '];
    cells.extend(action_content_cells(icon, label, None));
    cells.extend([' ', '\u{2502}', '\u{25BE}', ']']);
    cells
}

/// A [`ToolbarButton::Combo`]'s `[value ▾]` cells, exactly `width` cells
/// wide: the value (cut short with `…` when it doesn't fit) padded so the
/// chevron and closing bracket always sit on the slot's trailing edge.
/// A slot narrower than four cells paints only as much of `[▾]` as fits.
fn combo_cells(value: &str, width: u16) -> Vec<char> {
    if width < 4 {
        return ['[', '\u{25BE}', ']']
            .into_iter()
            .take(width as usize)
            .collect();
    }
    let budget = width - 4;
    let (count, truncated, used) = fit_chars_to_cells(value, budget);
    let mut cells = vec!['['];
    cells.extend(value.chars().take(count as usize));
    if truncated {
        cells.push('\u{2026}');
    }
    let used = if truncated { used } else { used.min(budget) };
    cells.extend(std::iter::repeat_n(
        ' ',
        budget.saturating_sub(used) as usize,
    ));
    cells.extend([' ', '\u{25BE}', ']']);
    cells
}

/// Put `cells` on `row` from `x`, wide-char aware, stopping before the
/// first glyph that would cross `max_w` cells.
fn put_cells(
    surface: &mut dyn CellSurface,
    x: u16,
    row: u16,
    max_w: u16,
    cells: impl IntoIterator<Item = char>,
    style: CellStyle,
) {
    let mut col: u16 = 0;
    for ch in cells {
        let cw = char_cell_width(ch);
        if col + cw > max_w {
            break;
        }
        surface.put_char(x + col, row, ch, style);
        col += cw;
    }
}

/// Draw a [`Toolbar`] into `area` on `surface`. Returns the layout for host
/// click dispatch.
///
/// Equivalent to [`draw_toolbar_with_options`] with
/// [`ToolbarPaintOptions::default()`] — kept as a separate, **unchanged**
/// function (rather than growing this one's argument list) so every
/// existing caller of this re-exported `pub fn` keeps compiling
/// untouched. See [`ToolbarPaintOptions`] and `CLAUDE.md`'s *Downstream
/// consumers* rule 2.
pub fn draw_toolbar(
    surface: &mut dyn CellSurface,
    area: Rect,
    bar: &Toolbar,
    theme: &Theme,
    hovered_id: Option<&WidgetId>,
    pressed_id: Option<&WidgetId>,
) -> ToolbarLayout {
    draw_toolbar_with_options(
        surface,
        area,
        bar,
        theme,
        hovered_id,
        pressed_id,
        ToolbarPaintOptions::default(),
    )
}

/// [`draw_toolbar`], plus [`ToolbarPaintOptions`]: `options.valign`
/// resolves which row button/label text paints on when
/// `area.height > 1` — see [`tui_text_row`].
pub fn draw_toolbar_with_options(
    surface: &mut dyn CellSurface,
    area: Rect,
    bar: &Toolbar,
    theme: &Theme,
    hovered_id: Option<&WidgetId>,
    pressed_id: Option<&WidgetId>,
    options: ToolbarPaintOptions,
) -> ToolbarLayout {
    if area.width == 0 || area.height == 0 {
        // A zero-height area should not produce clickable buttons for a row
        // that was never painted; return an empty layout instead.
        return ToolbarLayout::empty(crate::event::Rect::new(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
        ));
    }

    let (effective, layout) =
        tui_toolbar_effective_layout(bar, area, bar.layout_options(), options.valign);

    let bar_bg = bar.bg.unwrap_or(theme.header_bg);
    let fg = theme.foreground;
    let muted = theme.muted_fg;
    let hover_bg = theme.hover_bg;
    let hover_fg = theme.hover_fg;
    let active_bg = theme.selected_bg;
    let focus_bg = theme.accent_bg;

    // Resolve the text row per `options.valign`. On a
    // 1-row slot every variant resolves to `area.y`.
    let text_row = tui_text_row(options.valign, area);

    // Fill every row of the bar background so multi-row hosts (Gap 1)
    // get a uniform-coloured strip rather than 1 row painted + N-1
    // rows of stale buffer.
    for dy in 0..area.height {
        for dx in 0..area.width {
            surface.put_char(area.x + dx, area.y + dy, ' ', solid_style(fg, bar_bg));
        }
    }

    for vis in &layout.visible_items {
        let btn = &effective.buttons[vis.item_idx];
        let is_focused = effective.focused_index == Some(vis.item_idx);
        let is_hovered = effective.hovered_index == Some(vis.item_idx);
        draw_toolbar_item(
            surface,
            area.y..area.y + area.height,
            text_row,
            vis,
            btn,
            is_focused,
            is_hovered,
            theme,
            hovered_id,
            pressed_id,
            bar_bg,
            fg,
            muted,
            hover_bg,
            hover_fg,
            active_bg,
            focus_bg,
            effective.hovered_group_child,
            effective.focused_group_child,
        );
    }

    layout
}

/// Paint one [`VisibleToolbarItem`]/[`ToolbarButton`] pair — the body every
/// per-item match arm in [`draw_toolbar_with_options`] and
/// [`draw_toolbar_with_overflow`] shares. `rows` is the terminal rows the
/// caller has room to paint this item into; `text_row` (within `rows`) is
/// where the label/key-hint text lands. `item_focused`/`item_hovered` are
/// precomputed by the caller, since the two callers compare `vis.item_idx`
/// against two different focus/[`Toolbar::hovered_index`] sources.
/// `hovered_group_child`/`focused_group_child` are forwarded unchanged to
/// [`draw_group_horizontal`] when `btn` is a [`ToolbarButton::Group`].
#[allow(clippy::too_many_arguments)]
fn draw_toolbar_item(
    surface: &mut dyn CellSurface,
    rows: std::ops::Range<u16>,
    text_row: u16,
    vis: &VisibleToolbarItem,
    btn: &ToolbarButton,
    item_focused: bool,
    item_hovered: bool,
    theme: &Theme,
    hovered_id: Option<&WidgetId>,
    pressed_id: Option<&WidgetId>,
    bar_bg: Color,
    fg: Color,
    muted: Color,
    hover_bg: Color,
    hover_fg: Color,
    active_bg: Color,
    focus_bg: Color,
    hovered_group_child: Option<(usize, usize)>,
    focused_group_child: Option<(usize, usize)>,
) {
    let item_x = vis.bounds.x.round() as u16;
    let item_w = vis.bounds.width.round() as u16;
    if item_w == 0 {
        return;
    }

    match btn {
        ToolbarButton::Action {
            id,
            label,
            icon,
            key_hint,
            enabled,
            is_active,
            spec,
            ..
        } => {
            let is_hovered = *enabled && (hovered_id == Some(id) || item_hovered);
            let is_pressed = *enabled && pressed_id == Some(id);
            let is_focused = *enabled && item_focused;
            // An explicit `spec` override's `variant` tints the
            // resting foreground the same way `crate::tui::button`
            // paints a standalone `Danger`/`Warning` `Button` — see
            // that module's doc. Lowest priority: pressed/hovered/
            // focused/is_active all still win, same as a focused
            // `Button` wins over its own intent colour. `variant` and
            // `size` are honoured here; `icon`/`icon_position`/
            // `icon_gap`/`tooltip`/`disabled` on the spec have no TUI
            // toolbar effect yet — this button keeps painting through
            // its own legacy `icon`/`enabled` fields.
            let intent_fg = spec.as_ref().and_then(|s| match s.variant {
                crate::primitives::button::ButtonVariant::Danger => Some(theme.error_fg),
                crate::primitives::button::ButtonVariant::Warning => Some(theme.warning_fg),
                _ => None,
            });
            // `ButtonSpec::indicator`'s cell degrade: tint the icon's
            // own cell background rather than painting a spare row — see
            // `button::cell_paint::paint`'s matching treatment for a
            // standalone `Button`. Suppressed while disabled, same as
            // that painter.
            let indicator = spec.as_ref().and_then(|s| s.indicator).filter(|_| *enabled);
            // Priority: pressed > hovered > focused > is_active > enabled > intent.
            let (cell_fg, cell_bg) = if !*enabled {
                (muted, bar_bg)
            } else if is_pressed || *is_active {
                (fg, active_bg)
            } else if is_hovered {
                (hover_fg, hover_bg)
            } else if is_focused {
                (fg, focus_bg)
            } else if let Some(intent) = intent_fg {
                (intent, bar_bg)
            } else {
                (fg, bar_bg)
            };

            // Paint background across every row of the item so the
            // hover/active highlight reads as one solid button on
            // multi-row toolbars (Gap 1).
            for y in rows.clone() {
                for dx in 0..item_w {
                    surface.put_char(item_x + dx, y, ' ', solid_style(cell_fg, cell_bg));
                }
            }

            // `ButtonSize::Large` stacks the icon above the label on
            // its own second row when the toolbar's own area actually
            // has one (`label_row` past `rows.end`, e.g. a 1-row bar,
            // falls back to a single-row `[ icon label ]` fitted into
            // the same narrow, stack-sized slot `cell_item_width`
            // already gave it instead).
            if is_large_action(spec) {
                if text_row + 1 < rows.end {
                    draw_stacked_action_rows(
                        surface,
                        item_x,
                        item_w,
                        text_row,
                        text_row + 1,
                        icon.as_deref(),
                        label,
                        cell_fg,
                        cell_bg,
                        indicator,
                    );
                } else {
                    draw_stacked_action_fallback_row(
                        surface,
                        item_x,
                        item_w,
                        text_row,
                        icon.as_deref(),
                        label,
                        cell_fg,
                        cell_bg,
                    );
                }
                return;
            }

            // Build the rendered cells. Icon-only buttons compact
            // to `[ icon ]` (no trailing space after the icon).
            let mut cells: Vec<char> = Vec::with_capacity(item_w as usize);
            cells.push('[');
            cells.push(' ');
            cells.extend(action_content_cells(
                icon.as_deref(),
                label,
                key_hint.as_deref(),
            ));
            cells.push(' ');
            cells.push(']');

            // The icon's own cell range within `cells` -- always leading
            // right after `[ ` (index 2), since this path never honours
            // `ButtonIconPosition::Trailing` (see `intent_fg`'s own doc
            // above). `indicator`'s bar degrades to tinting just these
            // cells' background, the same treatment the stacked `Large`
            // painter below and `button::cell_paint::paint` both use.
            let icon_cells = 2..2 + icon.as_deref().map_or(0, |s| s.chars().count());

            // Paint text on the vertically-centred row, advancing
            // by the wide-char-aware cell width of each glyph.
            let mut col: u16 = 0;
            for (i, ch) in cells.into_iter().enumerate() {
                let cw = char_cell_width(ch);
                if col + cw > item_w {
                    break;
                }
                let bg = if icon_cells.contains(&i) {
                    indicator.unwrap_or(cell_bg)
                } else {
                    cell_bg
                };
                surface.put_char(item_x + col, text_row, ch, solid_style(cell_fg, bg));
                col += cw;
            }
        }
        ToolbarButton::Separator => {
            // 2 cells: ` │`, drawn through every row of the bar so
            // the divider reads as a single full-height rule on
            // multi-row toolbars.
            for y in rows.clone() {
                if item_w >= 1 {
                    surface.put_char(item_x, y, ' ', solid_style(muted, bar_bg));
                }
                if item_w >= 2 {
                    surface.put_char(item_x + 1, y, '│', solid_style(muted, bar_bg));
                }
            }
        }
        ToolbarButton::Label { text, fg: label_fg } => {
            let color = label_fg.unwrap_or(muted);
            let mut col: u16 = 0;
            for ch in text.chars() {
                let cw = char_cell_width(ch);
                if col + cw > item_w {
                    break;
                }
                surface.put_char(item_x + col, text_row, ch, solid_style(color, bar_bg));
                col += cw;
            }
        }
        // A `Spacer`'s slot is painted already (the bar-background
        // fill loop above), and it is never clickable, so there is
        // nothing further to draw here. A top-level `Stack` is inert the
        // same way; it paints only as a `Group` child.
        ToolbarButton::Spacer | ToolbarButton::Stack { .. } => {}
        ToolbarButton::Group { items, caption, .. } => {
            draw_group_horizontal(
                surface,
                rows,
                vis,
                items,
                hovered_id,
                pressed_id,
                text_row,
                bar_bg,
                fg,
                muted,
                hover_bg,
                hover_fg,
                active_bg,
                focus_bg,
                hovered_group_child,
                focused_group_child,
                caption.as_deref(),
            );
        }
        ToolbarButton::Field { field, .. } => {
            if item_w < FIELD_ICON_ONLY_CELLS {
                let glyph = field
                    .leading_icon
                    .as_ref()
                    .and_then(|icon| icon.resolve(false).chars().next())
                    .unwrap_or('\u{1F50D}');
                for y in rows.clone() {
                    for dx in 0..item_w {
                        surface.put_char(item_x + dx, y, ' ', solid_style(muted, bar_bg));
                    }
                }
                let gx = item_x + item_w.saturating_sub(1) / 2;
                surface.put_char(gx, text_row, glyph, solid_style(muted, bar_bg));
            } else {
                let field_rect = Rect::new(item_x, text_row, item_w, 1);
                // Nerd Fonts default off on TUI — same documented
                // default `tui::toolbar`'s own `Action` icons already
                // assume (they arrive pre-resolved by the host, which
                // picks the fallback half on this backend).
                draw_embedded_text_field(surface, field_rect, field, theme);
            }
        }
        // `[Calibri ▾]` on the text row, tinted like a pull-down button.
        ToolbarButton::Combo { id, combo, .. } => {
            let is_hovered = !combo.disabled && (hovered_id == Some(id) || item_hovered);
            let is_pressed = !combo.disabled && pressed_id == Some(id);
            let (cell_fg, cell_bg) = if combo.disabled {
                (muted, bar_bg)
            } else if is_pressed || combo.open {
                (fg, active_bg)
            } else if is_hovered {
                (hover_fg, hover_bg)
            } else if item_focused {
                (fg, focus_bg)
            } else {
                (fg, bar_bg)
            };
            let style = solid_style(cell_fg, cell_bg);
            for y in rows.clone() {
                for dx in 0..item_w {
                    surface.put_char(item_x + dx, y, ' ', style);
                }
            }
            put_cells(
                surface,
                item_x,
                text_row,
                item_w,
                combo_cells(&combo.text, item_w),
                style,
            );
        }
        // A `Large` split paints as the stacked action whose label row
        // carries the chevron; any other size as one `[ label │▾]` row.
        // Both halves share the one id, so a hover or press on either
        // tints the whole button.
        ToolbarButton::SplitButton {
            id,
            label,
            icon,
            enabled,
            is_active,
            spec,
            ..
        } => {
            if let Some(large) = super::split_large_action(btn) {
                draw_toolbar_item(
                    surface,
                    rows,
                    text_row,
                    vis,
                    &large,
                    item_focused,
                    item_hovered,
                    theme,
                    hovered_id,
                    pressed_id,
                    bar_bg,
                    fg,
                    muted,
                    hover_bg,
                    hover_fg,
                    active_bg,
                    focus_bg,
                    hovered_group_child,
                    focused_group_child,
                );
                return;
            }
            let is_hovered = *enabled && (hovered_id == Some(id) || item_hovered);
            let is_pressed = *enabled && pressed_id == Some(id);
            let (cell_fg, cell_bg) = if !*enabled {
                (muted, bar_bg)
            } else if is_pressed || *is_active {
                (fg, active_bg)
            } else if is_hovered {
                (hover_fg, hover_bg)
            } else if *enabled && item_focused {
                (fg, focus_bg)
            } else {
                (fg, bar_bg)
            };
            let style = solid_style(cell_fg, cell_bg);
            for y in rows.clone() {
                for dx in 0..item_w {
                    surface.put_char(item_x + dx, y, ' ', style);
                }
            }
            // `ButtonSpec::indicator`'s cell degrade, same treatment as
            // the `Action` arm above: tint the icon's own cells'
            // background rather than painting a spare row. The icon
            // sits right after the opening `[ ` (index 2), same as
            // `split_button_cells` builds it.
            let indicator = spec.as_ref().and_then(|s| s.indicator).filter(|_| *enabled);
            let icon_cells = 2..2 + icon.as_deref().map_or(0, |s| s.chars().count());
            let mut col: u16 = 0;
            for (i, ch) in split_button_cells(icon.as_deref(), label)
                .into_iter()
                .enumerate()
            {
                let cw = char_cell_width(ch);
                if col + cw > item_w {
                    break;
                }
                let bg = if icon_cells.contains(&i) {
                    indicator.unwrap_or(cell_bg)
                } else {
                    cell_bg
                };
                surface.put_char(item_x + col, text_row, ch, solid_style(cell_fg, bg));
                col += cw;
            }
        }
        ToolbarButton::MenuButton {
            id, label, icon, ..
        } => {
            let is_hovered = hovered_id == Some(id) || item_hovered;
            let is_pressed = pressed_id == Some(id);
            let (cell_fg, cell_bg) = if is_pressed {
                (fg, active_bg)
            } else if is_hovered {
                (hover_fg, hover_bg)
            } else if item_focused {
                (fg, focus_bg)
            } else {
                (fg, bar_bg)
            };

            let mut cells: Vec<char> = Vec::with_capacity(item_w as usize);
            cells.push('[');
            cells.push(' ');
            cells.extend(action_content_cells(icon.as_deref(), label, None));
            cells.push(' ');
            cells.push('\u{25BE}');
            cells.push(' ');
            cells.push(']');

            for y in rows.clone() {
                for dx in 0..item_w {
                    surface.put_char(item_x + dx, y, ' ', solid_style(cell_fg, cell_bg));
                }
            }
            let mut col: u16 = 0;
            for ch in cells {
                let cw = char_cell_width(ch);
                if col + cw > item_w {
                    break;
                }
                surface.put_char(item_x + col, text_row, ch, solid_style(cell_fg, cell_bg));
                col += cw;
            }
        }
    }
}

/// Paint a [`crate::primitives::button::ButtonSize::Large`] `Action`'s
/// two content rows: `icon` centred on `icon_row`, `label` centred
/// (truncated with `…` via [`fit_chars_to_cells`]) on `label_row`, each
/// wrapped in its own `[`/`]` pair so the stacked item still reads as
/// one bracketed button. The caller ([`draw_toolbar_item`]) has already
/// painted `fg`/`bg` across both rows — this only places the chrome and
/// glyphs inside them.
#[allow(clippy::too_many_arguments)]
fn draw_stacked_action_rows(
    surface: &mut dyn CellSurface,
    item_x: u16,
    item_w: u16,
    icon_row: u16,
    label_row: u16,
    icon: Option<&str>,
    label: &str,
    fg: Color,
    bg: Color,
    indicator: Option<Color>,
) {
    let style = solid_style(fg, bg);
    for row in [icon_row, label_row] {
        if item_w >= 1 {
            surface.put_char(item_x, row, '[', style);
        }
        if item_w >= 2 {
            surface.put_char(item_x + item_w - 1, row, ']', style);
        }
    }
    let inner_w = item_w.saturating_sub(2);
    let inner_x = item_x + 1;
    paint_stacked_action_content(
        surface, inner_x, inner_w, icon_row, label_row, icon, label, style, indicator,
    );
}

/// Paint `icon` centred on `icon_row` and `label` centred (truncated
/// with `…` via [`fit_chars_to_cells`]) on `label_row`, both within
/// `[inner_x, inner_x + inner_w)` — the two-row content every
/// [`crate::primitives::button::ButtonSize::Large`] stacked slot paints,
/// shared by [`draw_stacked_action_rows`] (a top-level action, whose own
/// bracket pair the caller paints around this) and
/// [`draw_group_horizontal`] (a `Large` [`ToolbarButton::Group`] child,
/// with no bracket of its own — see that function's own doc).
///
/// `indicator`, when set, tints the icon glyph's own cells' background
/// instead of `style`'s — [`ButtonSpec::indicator`]'s cell degrade, same
/// treatment [`draw_toolbar_item`]'s `Normal`-size `Action` arm and
/// `button::cell_paint::paint` both give a standalone `Button`'s icon
/// cell. [`draw_group_horizontal`] always passes `None` — a `Large`
/// `Group` child has no `indicator` story yet.
#[allow(clippy::too_many_arguments)]
fn paint_stacked_action_content(
    surface: &mut dyn CellSurface,
    inner_x: u16,
    inner_w: u16,
    icon_row: u16,
    label_row: u16,
    icon: Option<&str>,
    label: &str,
    style: CellStyle,
    indicator: Option<Color>,
) {
    if inner_w == 0 {
        return;
    }

    if let Some(icon) = icon {
        let icon_w = display_width(icon) as u16;
        if icon_w <= inner_w {
            let icon_style = match indicator {
                Some(color) => CellStyle {
                    bg: Some(color),
                    ..style
                },
                None => style,
            };
            let mut col = inner_x + (inner_w - icon_w) / 2;
            for ch in icon.chars() {
                surface.put_char(col, icon_row, ch, icon_style);
                col += char_cell_width(ch);
            }
        }
    }

    let (fit_chars, ellipsis, fit_w) = fit_chars_to_cells(label, inner_w);
    let mut col = inner_x + inner_w.saturating_sub(fit_w) / 2;
    for (i, ch) in label.chars().enumerate() {
        if i as u16 >= fit_chars {
            break;
        }
        surface.put_char(col, label_row, ch, style);
        col += char_cell_width(ch);
    }
    if ellipsis {
        surface.put_char(col, label_row, '…', style);
    }
}

/// Paint a [`crate::primitives::button::ButtonSize::Large`] `Action`
/// on a single row — the fallback [`draw_toolbar_item`] takes when the
/// bar has no second row to stack `icon` over `label` into.
///
/// `item_w` is [`super::cell_item_width`]'s `Large` arm width (the
/// *stacked* width: `4 + max(icon_w, label_w, 1)`), sized to fit
/// whichever of `icon`/`label` is wider, not both side by side. So
/// this always paints the leading `[` and trailing `]` first, then
/// prefers `label` as the slot's primary content — the label always
/// fits in full, since the slot is at least `label_w` wide by
/// construction — and only adds `icon` ahead of it when there is
/// still room for both. When there isn't, the label is truncated with
/// an ellipsis via [`fit_chars_to_cells`] rather than letting the
/// closing `]` run off the end of the slot the way building
/// `"[ " + content + " ]"` and clipping it to `item_w` would.
/// `key_hint` is never shown here, matching
/// [`draw_stacked_action_rows`]'s two-row layout.
#[allow(clippy::too_many_arguments)]
fn draw_stacked_action_fallback_row(
    surface: &mut dyn CellSurface,
    item_x: u16,
    item_w: u16,
    text_row: u16,
    icon: Option<&str>,
    label: &str,
    fg: Color,
    bg: Color,
) {
    let style = solid_style(fg, bg);
    if item_w >= 1 {
        surface.put_char(item_x, text_row, '[', style);
    }
    if item_w >= 2 {
        surface.put_char(item_x + item_w - 1, text_row, ']', style);
    }
    // Content sits between `[ ` and ` ]` — 4 cells of chrome either
    // side of whatever's left.
    let content_w = item_w.saturating_sub(4);
    if content_w == 0 {
        return;
    }
    let mut col = item_x + 2;
    for ch in stacked_action_fallback_content(icon, label, content_w) {
        surface.put_char(col, text_row, ch, style);
        col += char_cell_width(ch);
    }
}

/// The content cells a [`crate::primitives::button::ButtonSize::Large`]
/// `Action` paints on a single row inside its stack-sized slot, with
/// `content_w` cells left once the slot's 2-cell padding on either side
/// is taken out — shared by [`draw_stacked_action_fallback_row`] (a
/// top-level action on a 1-row bar) and [`draw_group_horizontal`]'s own
/// fallback (a `Large` child of a [`ToolbarButton::Group`] with no
/// second row to stack into, whose child slot [`super::cell_item_width`]
/// also measures at the stacked width).
///
/// `icon label` side by side when both fit in `content_w`; otherwise
/// `label` alone, truncated with `…` by [`fit_chars_to_cells`] only if
/// it is wider than `content_w`. `key_hint` is never included. The
/// returned cells never span more than `content_w` columns.
fn stacked_action_fallback_content(icon: Option<&str>, label: &str, content_w: u16) -> Vec<char> {
    if content_w == 0 {
        return Vec::new();
    }
    let label_w = display_width(label) as u16;
    let icon_w = icon.map(|s| display_width(s) as u16).unwrap_or(0);
    // Mirrors `action_content_cells`'s icon-only compaction: no label
    // means no trailing space after the icon.
    let icon_and_label_fit = icon.is_some()
        && if label_w == 0 {
            icon_w <= content_w
        } else {
            icon_w + 1 + label_w <= content_w
        };
    if icon_and_label_fit {
        return action_content_cells(icon, label, None);
    }

    let (fit_chars, ellipsis, _fit_w) = fit_chars_to_cells(label, content_w);
    let mut out: Vec<char> = label.chars().take(fit_chars as usize).collect();
    if ellipsis {
        out.push('…');
    }
    out
}

/// Paint one [`ToolbarButton::Group`] slot (`vis`, whose `kind` is
/// [`ToolbarItemKind::Group`]) as one shared `[ a │ b │ c ]` frame: the
/// group's own leading/trailing bracket cells, plus a `│` divider
/// between children — no child draws a bracket of its own, matching
/// `crate::tui::form`'s `draw_field_segmented_control`.
/// `vis.group_children`'s bounds already reserve exactly these gaps (see
/// [`super::cell_item_width`]'s `Group` arm), so this paints into them rather
/// than re-deriving positions. Each child keeps the per-state colouring
/// priority order (`enabled`/`is_active`/`hovered`/`focused`)
/// [`ToolbarButton::Action`]'s own arm above uses: hover/press match by
/// `child.action_id` against the ambient `hovered_id`/`pressed_id`, same
/// as a top-level button, with `hovered_group_child`/`focused_group_child`
/// (`vis.item_idx`, `child.item_idx`) as the [`Toolbar::hovered_index`]/
/// [`Toolbar::focused_index`] counterpart for a host that drives this
/// widget directly — either source naming the child is enough.
///
/// `caption` is the group's own visible caption (see
/// [`ToolbarButton::Group`]'s `caption` field) — painted in
/// `theme.muted_fg`, inset one cell from each bracket, on
/// [`group_caption_row`]'s pick within `rows`. A caller painting a
/// single-row slot (every bar without
/// [`Toolbar::measure`]'s extra caption row, or one that ignores it)
/// still paints the bracket/children unchanged; the caption just has
/// nowhere to go.
///
/// The caption's own row is excluded from the bracket/divider/child fill
/// below — it is a row of its own, not a surface the children's
/// background or the bracket frame also claims — via `content_rows`
/// (see [`caption_rows_excluding`]). [`tui_toolbar_effective_layout`]
/// carves the matching hit-test region (each child's own
/// [`GroupChildBounds::bounds`]) the same way, so a click on the caption
/// text never resolves to a child, and an active/hovered child's
/// highlight never shows a `bar_bg` gap where the caption paints.
///
/// A [`crate::primitives::button::ButtonSize::Large`] child stacks its
/// icon and label into two of `content_rows`, the same shape a
/// top-level `Large` action gets on a two-row bar — see
/// [`paint_stacked_action_content`]. `Toolbar::measure`'s cell-grid arm
/// reports that extra row for any bar holding a `Group` with a `Large`
/// child, the same way it already does for a captioned `Group`'s own
/// caption row — and three rows when a single `Group` has both, since
/// [`group_caption_row`] then moves the caption below the stacked pair
/// instead of onto its first row. A child narrower than two
/// `content_rows` (no caller reserved the extra one, or this group's own
/// caption took the only spare row) falls back to the single-row fit
/// [`stacked_action_fallback_content`] also gives a top-level `Large`
/// action with no second row to stack into.
///
/// A [`ToolbarButton::Stack`] child's buttons each fill only their own
/// row(s) of `content_rows` (their [`GroupChildBounds::bounds`]), paint
/// their text on the first of them, and draw their `│` divider along
/// those rows only — so a column of three reads as three one-row buttons
/// beside a full-height neighbour.
#[allow(clippy::too_many_arguments)]
fn draw_group_horizontal(
    surface: &mut dyn CellSurface,
    rows: std::ops::Range<u16>,
    vis: &VisibleToolbarItem,
    items: &[ToolbarButton],
    hovered_id: Option<&WidgetId>,
    pressed_id: Option<&WidgetId>,
    text_row: u16,
    bar_bg: Color,
    fg: Color,
    muted: Color,
    hover_bg: Color,
    hover_fg: Color,
    active_bg: Color,
    focus_bg: Color,
    hovered_group_child: Option<(usize, usize)>,
    focused_group_child: Option<(usize, usize)>,
    caption: Option<&str>,
) {
    let item_x = vis.bounds.x.round() as u16;
    let item_w = vis.bounds.width.round() as u16;
    if item_w == 0 {
        return;
    }

    // The GUI group fill (`native_surface_paint::paint_group`) washes
    // the group's own background 15% toward black
    // (`Color::rgba(0, 0, 0, 38)` alpha-blended over `bar_bg`); `darken`
    // is the exact solid-colour equivalent of that blend, so a terminal
    // cell (no alpha) reads the same relative tint.
    let group_bg = bar_bg.darken(0.15);

    // A `Large` child's content is the stacked icon+label pair
    // (`text_row`, `text_row + 1`), so a caption on a group that holds
    // one lands two rows under `text_row` instead of one — see
    // `group_caption_row`'s own doc.
    let caption_row = caption
        .and_then(|_| group_caption_row(text_row, &rows, super::group_content_rows(items) as u16));
    let content_rows = caption_rows_excluding(&rows, text_row, caption_row);
    let leaves = super::group_leaves(items);
    let leaf_rows = super::group_leaf_rows(items);

    // The group's own leading/trailing bracket cells.
    for y in content_rows.clone() {
        surface.put_char(item_x, y, '[', solid_style(muted, group_bg));
        if item_w >= 2 {
            surface.put_char(item_x + item_w - 1, y, ']', solid_style(muted, group_bg));
        }
    }

    let first_x = vis
        .group_children
        .first()
        .map_or(item_x, |c| c.bounds.x.round() as u16);
    for child in &vis.group_children {
        let cx = child.bounds.x.round() as u16;
        let cw = child.bounds.width.round() as u16;
        if cw == 0 {
            continue;
        }

        // A stacked button owns only its own row(s) of the content span,
        // and paints its text on the first of them; every other child
        // owns the whole span and paints on the bar's `text_row`.
        let stacked = matches!(leaf_rows.get(child.item_idx), Some(Some(_)));
        let (child_rows, child_text_row) = if stacked {
            let top = (child.bounds.y.round() as u16).max(content_rows.start);
            let bottom = ((child.bounds.y + child.bounds.height).round() as u16)
                .min(content_rows.end)
                .max(top);
            (top..bottom, top)
        } else {
            (content_rows.clone(), text_row)
        };
        if child_rows.is_empty() {
            continue;
        }

        // Divider cell immediately before this child — every child with
        // a neighbour to its left, so not the first child, nor any
        // button in a leading Stack's first column.
        if cx > first_x && cx > item_x {
            for y in child_rows.clone() {
                surface.put_char(cx - 1, y, '│', solid_style(muted, group_bg));
            }
        }

        let Some(leaf) = leaves.get(child.item_idx).copied() else {
            continue;
        };
        // A `Large` split child paints as the `Large` action whose label
        // carries the chevron.
        let large_split = super::split_large_action(leaf);
        let btn = large_split.as_ref().unwrap_or(leaf);
        // The pull-down affordance a menu or split child appends after
        // its content, inside the cells its own measure reserved.
        let mut chevron: &[char] = &[];
        let (label, icon, key_hint, enabled, large): (
            &str,
            Option<&str>,
            Option<&str>,
            bool,
            bool,
        ) = match btn {
            ToolbarButton::MenuButton { label, icon, .. } => {
                chevron = &[' ', '\u{25BE}'];
                (label.as_str(), icon.as_deref(), None, true, false)
            }
            ToolbarButton::SplitButton {
                label,
                icon,
                enabled,
                ..
            } => {
                chevron = &[' ', '\u{2502}', '\u{25BE}'];
                (label.as_str(), icon.as_deref(), None, *enabled, false)
            }
            ToolbarButton::Action {
                label,
                icon,
                key_hint,
                enabled,
                spec,
                ..
            } => (
                label.as_str(),
                icon.as_deref(),
                key_hint.as_deref(),
                *enabled,
                is_large_action(spec) && !stacked,
            ),
            ToolbarButton::Label { text, .. } => (text.as_str(), None, None, true, false),
            _ => continue,
        };

        let this_child = (vis.item_idx, child.item_idx);
        let is_hovered = enabled
            && (child.action_id.as_ref() == hovered_id || hovered_group_child == Some(this_child));
        let is_pressed = enabled && child.action_id.as_ref() == pressed_id;
        let is_focused = enabled && focused_group_child == Some(this_child);
        let (cell_fg, cell_bg) = if !enabled {
            (muted, group_bg)
        } else if is_pressed || child.is_active {
            (fg, active_bg)
        } else if is_hovered {
            (hover_fg, hover_bg)
        } else if is_focused {
            (fg, focus_bg)
        } else {
            (fg, group_bg)
        };

        for y in child_rows.clone() {
            for dx in 0..cw {
                surface.put_char(cx + dx, y, ' ', solid_style(cell_fg, cell_bg));
            }
        }

        // A `Large` child stacks icon over label into its own two
        // `content_rows`, the same shape a top-level `Large` action gets
        // once the bar has a spare row to grow into — `Toolbar::measure`'s
        // cell-grid arm reports that extra row whenever a top-level
        // `Group` holds one. Narrower than two rows (no caller reserved
        // the extra one, or a caption row already claimed it), it falls
        // back to the single-row fit below instead.
        if large && text_row + 1 < content_rows.end {
            paint_stacked_action_content(
                surface,
                cx + 2,
                cw.saturating_sub(4),
                text_row,
                text_row + 1,
                icon,
                label,
                solid_style(cell_fg, cell_bg),
                None,
            );
            continue;
        }

        // A `Label` child paints bare (no padding, matching the flat
        // `Label` arm above); an `Action` child paints the same content a
        // standalone button would, but with two blank cells where its
        // own `[ `/` ]` would otherwise go — the group's single shared
        // bracket pair (painted above) and the `│` divider between
        // children are the only brackets drawn, matching
        // `crate::tui::form`'s `draw_field_segmented_control`.
        //
        // A `Large` child with no second row to stack into fits the same
        // way a top-level `Large` action's own 1-row fallback does.
        let is_action = matches!(
            btn,
            ToolbarButton::Action { .. }
                | ToolbarButton::MenuButton { .. }
                | ToolbarButton::SplitButton { .. }
        );
        let mut cells: Vec<char> = Vec::with_capacity(cw as usize);
        if large {
            cells.push(' ');
            cells.push(' ');
            cells.extend(stacked_action_fallback_content(
                icon,
                label,
                cw.saturating_sub(4),
            ));
        } else if is_action {
            cells.push(' ');
            cells.push(' ');
            cells.extend(action_content_cells(icon, label, key_hint));
            cells.extend_from_slice(chevron);
            cells.push(' ');
            cells.push(' ');
        } else {
            cells.extend(label.chars());
        }

        let mut col: u16 = 0;
        for ch in cells {
            let cw2 = char_cell_width(ch);
            if col + cw2 > cw {
                break;
            }
            surface.put_char(cx + col, child_text_row, ch, solid_style(cell_fg, cell_bg));
            col += cw2;
        }
    }

    // The caption row, inset one cell from each bracket so it never
    // overwrites them. Painted last, but onto a row the fill loops above
    // never touch (see `content_rows`), so it never lands on top of a
    // child's own background — the row stays whatever the caller's own
    // bar-background fill already painted it.
    if let (Some(caption), Some(caption_row), true) = (caption, caption_row, item_w >= 3) {
        let start_x = item_x + 1;
        let max_w = item_w - 2;
        let mut col: u16 = 0;
        for ch in caption.chars() {
            let cw = char_cell_width(ch);
            if col + cw > max_w {
                break;
            }
            surface.put_char(start_x + col, caption_row, ch, solid_style(muted, bar_bg));
            col += cw;
        }
    }
}

/// `rows` shrunk down to whichever side of `caption_row` holds
/// `text_row` — the range [`draw_group_horizontal`] actually paints the
/// bracket frame, dividers and child fills into, so none of them touch
/// the caption's own row. `None` falls back to `rows` unchanged (no
/// caption to exclude).
///
/// A `Range` can express only one contiguous span, so on a bar taller
/// than the 2 rows a caption needs, whichever padding rows sit on the
/// far side of `caption_row` from `text_row` are dropped too, along with
/// `caption_row` itself. [`super::cell_layout`]'s own layout-time caption
/// exclusion (run before this ever paints) carves the matching
/// hit-test region the same way, so paint and hit-test agree on exactly
/// this span.
fn caption_rows_excluding(
    rows: &std::ops::Range<u16>,
    text_row: u16,
    caption_row: Option<u16>,
) -> std::ops::Range<u16> {
    match caption_row {
        Some(r) if r > text_row => rows.start..r,
        Some(r) if r < text_row => r + 1..rows.end,
        _ => rows.clone(),
    }
}

/// [`draw_toolbar`], plus [`ToolbarLayoutOptions`]: `options.orientation`
/// picks whether buttons flow left-to-right (delegates straight to
/// [`draw_toolbar`]) or top-to-bottom, one item per terminal row (see
/// [`ToolbarOrientation::Vertical`] and [`tui_toolbar_layout_with_options`]).
///
/// No `ToolbarPaintOptions`/`valign` parameter: a [`ToolbarVAlign`] choice
/// only affects a slot taller than one text row, and every vertical item
/// here is exactly one row tall, so threading it through would be a
/// knob with no effect — a caller that wants `valign` on a `Horizontal`
/// bar calls [`draw_toolbar_with_options`] directly instead of this fn.
///
/// The vertical degrade paints the same `[ icon label (key) ]` bracket
/// cells and per-state colouring [`draw_toolbar_with_options`] uses —
/// just one full-width row per item instead of one column-packed cell
/// run — so a host that switches a toolbar's orientation keeps its
/// existing hover/pressed/focused/active/disabled visuals.
pub fn draw_toolbar_oriented(
    surface: &mut dyn CellSurface,
    area: Rect,
    bar: &Toolbar,
    theme: &Theme,
    hovered_id: Option<&WidgetId>,
    pressed_id: Option<&WidgetId>,
    layout_options: ToolbarLayoutOptions,
) -> ToolbarLayout {
    if layout_options.orientation == ToolbarOrientation::Horizontal {
        return draw_toolbar(surface, area, bar, theme, hovered_id, pressed_id);
    }

    if area.width == 0 || area.height == 0 {
        return ToolbarLayout::empty(crate::event::Rect::new(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
        ));
    }

    let layout = tui_toolbar_layout_with_options(bar, area, layout_options);

    let bar_bg = bar.bg.unwrap_or(theme.header_bg);
    let fg = theme.foreground;
    let muted = theme.muted_fg;
    let hover_bg = theme.hover_bg;
    let hover_fg = theme.hover_fg;
    let active_bg = theme.selected_bg;
    let focus_bg = theme.accent_bg;

    for dy in 0..area.height {
        for dx in 0..area.width {
            surface.put_char(area.x + dx, area.y + dy, ' ', solid_style(fg, bar_bg));
        }
    }

    for vis in &layout.visible_items {
        let row = vis.bounds.y.round() as u16;
        let row_h = vis.bounds.height.round() as u16;
        if row_h == 0 {
            continue;
        }
        let btn = &bar.buttons[vis.item_idx];

        match btn {
            ToolbarButton::Action {
                id,
                label,
                icon,
                key_hint,
                enabled,
                is_active,
                spec,
                ..
            } => {
                let is_hovered =
                    *enabled && (hovered_id == Some(id) || bar.hovered_index == Some(vis.item_idx));
                let is_pressed = *enabled && pressed_id == Some(id);
                let is_focused = *enabled && bar.focused_index == Some(vis.item_idx);
                let intent_fg = spec.as_ref().and_then(|s| match s.variant {
                    crate::primitives::button::ButtonVariant::Danger => Some(theme.error_fg),
                    crate::primitives::button::ButtonVariant::Warning => Some(theme.warning_fg),
                    _ => None,
                });
                let (cell_fg, cell_bg) = if !*enabled {
                    (muted, bar_bg)
                } else if is_pressed || *is_active {
                    (fg, active_bg)
                } else if is_hovered {
                    (hover_fg, hover_bg)
                } else if is_focused {
                    (fg, focus_bg)
                } else if let Some(intent) = intent_fg {
                    (intent, bar_bg)
                } else {
                    (fg, bar_bg)
                };

                let mut cells: Vec<char> = Vec::new();
                cells.push('[');
                cells.push(' ');
                cells.extend(action_content_cells(
                    icon.as_deref(),
                    label,
                    key_hint.as_deref(),
                ));
                cells.push(' ');
                cells.push(']');

                for dx in 0..area.width {
                    surface.put_char(area.x + dx, row, ' ', solid_style(cell_fg, cell_bg));
                }
                let mut col: u16 = 0;
                for ch in cells {
                    let cw = char_cell_width(ch);
                    if col + cw > area.width {
                        break;
                    }
                    surface.put_char(area.x + col, row, ch, solid_style(cell_fg, cell_bg));
                    col += cw;
                }
            }
            ToolbarButton::Separator => {
                for dx in 0..area.width {
                    surface.put_char(area.x + dx, row, '─', solid_style(muted, bar_bg));
                }
            }
            ToolbarButton::Label { text, fg: label_fg } => {
                let color = label_fg.unwrap_or(muted);
                let mut col: u16 = 0;
                for ch in text.chars() {
                    let cw = char_cell_width(ch);
                    if col + cw > area.width {
                        break;
                    }
                    surface.put_char(area.x + col, row, ch, solid_style(color, bar_bg));
                    col += cw;
                }
            }
            // The spacer's rows are already bar-background from the fill
            // loop above; nothing more to paint, and it's never clickable.
            ToolbarButton::Spacer | ToolbarButton::Stack { .. } => {}
            // A vertical rail's `row_h` is always 1 (one item per row —
            // see this function's own doc), so `draw_group_horizontal`'s
            // caption row never finds the extra row it needs here; the
            // group's own `caption` is still threaded through so a
            // future taller rail slot gets it for free.
            ToolbarButton::Group { items, caption, .. } => {
                draw_group_horizontal(
                    surface,
                    row..row + row_h,
                    vis,
                    items,
                    hovered_id,
                    pressed_id,
                    row,
                    bar_bg,
                    fg,
                    muted,
                    hover_bg,
                    hover_fg,
                    active_bg,
                    focus_bg,
                    bar.hovered_group_child,
                    bar.focused_group_child,
                    caption.as_deref(),
                );
            }
            // Neither shape a vertical icon-rail (`ActivityBar`'s own
            // use of this orientation) ever embeds in practice — both
            // paint the same single-row content their horizontal arm
            // does, just inside this one `area.width`-wide row.
            ToolbarButton::Field { field, .. } => {
                let field_rect = Rect::new(area.x, row, area.width, 1);
                draw_embedded_text_field(surface, field_rect, field, theme);
            }
            ToolbarButton::Combo { combo, .. } => {
                let fg = if combo.disabled { muted } else { fg };
                let style = solid_style(fg, bar_bg);
                for dx in 0..area.width {
                    surface.put_char(area.x + dx, row, ' ', style);
                }
                put_cells(
                    surface,
                    area.x,
                    row,
                    area.width,
                    combo_cells(&combo.text, area.width),
                    style,
                );
            }
            // One row per item on a rail, so a `Large` split paints its
            // one-row form too.
            ToolbarButton::SplitButton {
                id,
                label,
                icon,
                enabled,
                is_active,
                ..
            } => {
                let is_hovered =
                    *enabled && (hovered_id == Some(id) || bar.hovered_index == Some(vis.item_idx));
                let is_pressed = *enabled && pressed_id == Some(id);
                let is_focused = *enabled && bar.focused_index == Some(vis.item_idx);
                let (cell_fg, cell_bg) = if !*enabled {
                    (muted, bar_bg)
                } else if is_pressed || *is_active {
                    (fg, active_bg)
                } else if is_hovered {
                    (hover_fg, hover_bg)
                } else if is_focused {
                    (fg, focus_bg)
                } else {
                    (fg, bar_bg)
                };
                let style = solid_style(cell_fg, cell_bg);
                for dx in 0..area.width {
                    surface.put_char(area.x + dx, row, ' ', style);
                }
                put_cells(
                    surface,
                    area.x,
                    row,
                    area.width,
                    split_button_cells(icon.as_deref(), label),
                    style,
                );
            }
            ToolbarButton::MenuButton { icon, label, .. } => {
                let mut cells: Vec<char> = Vec::new();
                cells.push('[');
                cells.push(' ');
                cells.extend(action_content_cells(icon.as_deref(), label, None));
                cells.push(' ');
                cells.push('\u{25BE}');
                cells.push(' ');
                cells.push(']');
                for dx in 0..area.width {
                    surface.put_char(area.x + dx, row, ' ', solid_style(fg, bar_bg));
                }
                let mut col: u16 = 0;
                for ch in cells {
                    let cw = char_cell_width(ch);
                    if col + cw > area.width {
                        break;
                    }
                    surface.put_char(area.x + col, row, ch, solid_style(fg, bar_bg));
                    col += cw;
                }
            }
        }
    }

    layout
}

/// [`draw_toolbar_with_options`], plus [`ToolbarOverflow`]:
/// `options.overflow` picks how items that don't fit are handled.
///
/// - [`ToolbarOverflow::Clip`] paints identically to
///   [`draw_toolbar_with_options`] (same single-row geometry).
/// - [`ToolbarOverflow::Wrap`] paints each wrapped line on its own
///   terminal row below `area.y`, clipped to `area.height` — call
///   [`tui_toolbar_layout_with_overflow`] first and grow `area` to its
///   `ToolbarLayout::cross_extent` so every row actually paints.
/// - [`ToolbarOverflow::Menu`] paints a trailing `[ » ]` cell in the same
///   bracket format as a plain `Action` — the `»` affordance has no
///   `WidgetId` a host can compare against `hovered_id`/`pressed_id`, so
///   it always paints in the resting `fg`/`bar_bg` pair. A click on it
///   hit-tests to [`super::ToolbarHit::Overflow`];
///   open a [`crate::ContextMenu`] built from
///   [`ToolbarLayout::overflowed_items`].
///
/// `priorities` is read only when `options.overflow` is
/// [`ToolbarOverflow::Menu`] — pass [`ToolbarOverflowPriorities::new`]
/// for the other two variants.
#[allow(clippy::too_many_arguments)]
pub fn draw_toolbar_with_overflow(
    surface: &mut dyn CellSurface,
    area: Rect,
    bar: &Toolbar,
    theme: &Theme,
    hovered_id: Option<&WidgetId>,
    pressed_id: Option<&WidgetId>,
    options: ToolbarLayoutOptions,
    priorities: &ToolbarOverflowPriorities,
) -> ToolbarLayout {
    if area.width == 0 || area.height == 0 {
        return ToolbarLayout::empty(crate::event::Rect::new(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
        ));
    }

    // `Clip` paints identically to `draw_toolbar_oriented` (see this fn's
    // own doc) — delegate rather than re-deriving the same geometry, so
    // the group-degrade tiers can't drift out of step with what paints.
    if options.overflow == ToolbarOverflow::Clip {
        return draw_toolbar_oriented(surface, area, bar, theme, hovered_id, pressed_id, options);
    }

    let layout = tui_toolbar_layout_with_overflow(bar, area, options, priorities);

    let bar_bg = bar.bg.unwrap_or(theme.header_bg);
    let fg = theme.foreground;
    let muted = theme.muted_fg;
    let hover_bg = theme.hover_bg;
    let hover_fg = theme.hover_fg;
    let active_bg = theme.selected_bg;
    let focus_bg = theme.accent_bg;

    let area_bottom = area.y + area.height;
    for dy in area.y..area_bottom {
        for dx in area.x..area.x + area.width {
            surface.put_char(dx, dy, ' ', solid_style(fg, bar_bg));
        }
    }

    for vis in &layout.visible_items {
        let item_y = vis.bounds.y.round() as u16;
        let item_w = vis.bounds.width.round() as u16;
        let item_h = (vis.bounds.height.round() as u16).max(1);
        if item_w == 0 || item_y >= area_bottom {
            continue;
        }
        let row_h = item_h.min(area_bottom - item_y);
        let rows = item_y..item_y + row_h;
        let text_row = item_y;

        // The `»` affordance has no `Toolbar::buttons` entry of its own —
        // paint it as the same `[ » ]` `Action` `Toolbar::layout_menu`
        // already measured it as, through the ordinary `Action` arm.
        let overflow_btn = if vis.kind == ToolbarItemKind::Overflow {
            Some(overflow_indicator_button())
        } else {
            None
        };
        let btn = match &overflow_btn {
            Some(b) => b,
            None => match bar.buttons.get(vis.item_idx) {
                Some(b) => b,
                None => continue,
            },
        };
        let is_focused = overflow_btn.is_none() && bar.focused_index == Some(vis.item_idx);
        let is_hovered = overflow_btn.is_none() && bar.hovered_index == Some(vis.item_idx);

        draw_toolbar_item(
            surface,
            rows,
            text_row,
            vis,
            btn,
            is_focused,
            is_hovered,
            theme,
            hovered_id,
            pressed_id,
            bar_bg,
            fg,
            muted,
            hover_bg,
            hover_fg,
            active_bg,
            focus_bg,
            bar.hovered_group_child,
            bar.focused_group_child,
        );
    }

    layout
}

/// Draw a [`Toolbar`] shaped as a vertical icon rail — the shape
/// [`crate::primitives::activity_bar::ActivityBar::to_toolbar_parts`]
/// produces — honouring its [`ToolbarRailStyle`] sidecar: the active-row
/// background fill, the leading-edge `'▎'` accent glyph, the explicit (or
/// [`CellModifier::Reverse`] fallback) keyboard-selection fill, and the
/// trailing-edge separator column. None of those four are something
/// [`draw_toolbar_with_options`] knows about — a plain `Toolbar` has no
/// concept of a row fill, an accent line, a selection fill distinct from
/// hover, or a separator column.
///
/// Always lays out [`ToolbarOrientation::Vertical`], one item per row,
/// via [`rail_layout_options`] — the fixed shape every rail-style
/// `Toolbar` uses — so this function takes no `ToolbarLayoutOptions` of
/// its own. `bar.focused_index` is read as the keyboard-selected item;
/// `hovered_id` and each button's own `is_active` resolve the rest of
/// the per-row state. Only [`ToolbarButton::Action`] rows paint anything
/// beyond the bar background; a [`ToolbarButton::Spacer`] row (the only
/// other variant a rail-shaped `Toolbar` contains) is left as the plain
/// background fill.
///
/// `bar.bg` is the rail's background (`None` falls back to
/// `theme.header_bg`, same default [`draw_toolbar_with_options`] uses).
/// The hover tint lightens that background by 10% — the TUI activity-bar
/// painter's own `theme.tab_bar_bg.lighten(0.10)` formula, carried
/// through unchanged since `bar.bg` is `theme.tab_bar_bg` for every
/// caller today.
///
/// The leading column (`area.x`) is always reserved for the accent glyph,
/// whether or not [`ToolbarRailStyle::active_accent`] is set — same
/// unconditional reservation as the trailing separator column, when
/// [`ToolbarRailStyle::trailing_separator`] is `Some`. Icon glyphs centre
/// within the room left between those two columns (or between the
/// leading column and the bar's trailing edge, when no separator is
/// requested).
pub fn draw_toolbar_with_rail_style(
    surface: &mut dyn CellSurface,
    area: Rect,
    bar: &Toolbar,
    rail_style: &ToolbarRailStyle,
    theme: &Theme,
    hovered_id: Option<&WidgetId>,
) -> ToolbarLayout {
    if area.width == 0 || area.height == 0 {
        return ToolbarLayout::empty(crate::event::Rect::new(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
        ));
    }

    let layout = tui_toolbar_layout_with_options(bar, area, rail_layout_options());

    let bg = bar.bg.unwrap_or(theme.header_bg);
    let sep_color = rail_style.trailing_separator;
    let accent = rail_style.active_accent;
    let active_bg = rail_style.active_bg;
    let active_fg = theme.foreground;
    let inactive_fg = theme.inactive_fg;
    let hover_bg = theme.tab_bar_bg.lighten(0.10);
    // Explicit keyboard-selection background, when the sidecar sets one.
    // `None` falls back to [`CellModifier::Reverse`] after the icon paint —
    // terminal-agnostic inversion that works in every colour scheme.
    let sel_explicit_bg = rail_style.selection_bg;

    // Fill background across the whole area.
    for row in area.y..area.y + area.height {
        for col in area.x..area.x + area.width {
            surface.put_char(col, row, ' ', solid_style(bg, bg));
        }
    }

    // Trailing-edge separator column — only when the sidecar requests one.
    let sep_col = sep_color.map(|_| area.x + area.width - 1);
    if let (Some(col), Some(color)) = (sep_col, sep_color) {
        for row in area.y..area.y + area.height {
            surface.put_char(col, row, '│', solid_style(color, bg));
        }
    }
    let content_start = area.x + 1; // after the leading accent column
    let content_end = sep_col.unwrap_or(area.x + area.width);

    for vis in &layout.visible_items {
        if vis.kind != ToolbarItemKind::Action || vis.bounds.height <= 0.0 {
            continue;
        }
        let y = vis.bounds.y.round() as u16;
        if y >= area.y + area.height {
            continue;
        }
        let (id, icon, is_active) = match &bar.buttons[vis.item_idx] {
            ToolbarButton::Action {
                id,
                icon,
                is_active,
                ..
            } => (id, icon, *is_active),
            _ => continue,
        };

        let is_hovered = hovered_id == Some(id);
        let is_keyboard_selected = bar.focused_index == Some(vis.item_idx);

        // Effective row background priority: explicit keyboard-selection >
        // hover > the active-row fill. When keyboard-selected with no
        // explicit `selection_bg`, the row keeps the default/hover
        // background and [`CellModifier::Reverse`] is applied after the icon
        // paint instead (so every cell inverts, giving a clear cursor in
        // any terminal colour scheme).
        let row_bg = if is_keyboard_selected {
            sel_explicit_bg.unwrap_or(if is_hovered { hover_bg } else { bg })
        } else if is_hovered {
            hover_bg
        } else if is_active {
            active_bg.unwrap_or(bg)
        } else {
            bg
        };
        let fg = if is_active || is_hovered || is_keyboard_selected {
            active_fg
        } else {
            inactive_fg
        };

        // Row background fill (hover tint, explicit keyboard-selection
        // bg, or the active-row fill) — only when there is actually a
        // tint to apply over the plain bar background.
        if is_hovered
            || (is_keyboard_selected && sel_explicit_bg.is_some())
            || (is_active && active_bg.is_some())
        {
            for col in area.x..content_end {
                surface.put_char(col, y, ' ', solid_style(fg, row_bg));
            }
        }

        // Leading-edge accent glyph for active items — only when the
        // sidecar opts in via `active_accent`. `None` paints zero
        // accent-line pixels.
        if is_active {
            if let Some(ac) = accent {
                surface.put_char(area.x, y, '▎', solid_style(ac, row_bg));
            }
        }

        // Icon glyph — centred in the room between the leading accent
        // column and the trailing edge (separator column, when present).
        let icon_str = icon.as_deref().unwrap_or("");
        let icon_ch = icon_str.chars().next().unwrap_or(' ');
        let content_w = content_end.saturating_sub(content_start);
        let icon_w = char_cell_width(icon_ch).max(1);
        if content_w >= icon_w {
            let icon_x = content_start + (content_w - icon_w) / 2;
            if icon_w >= 2 {
                surface.put_wide(icon_x, y, icon_ch, solid_style(fg, row_bg));
            } else {
                surface.put_char(icon_x, y, icon_ch, solid_style(fg, row_bg));
            }
        }

        // Keyboard-selection highlight — [`CellModifier::Reverse`] fallback
        // when the sidecar sets no explicit `selection_bg`. Applied last
        // so it overrides any earlier colour.
        if is_keyboard_selected && sel_explicit_bg.is_none() {
            for col in area.x..content_end {
                surface.add_modifier(col, y, CellModifier::Reverse);
            }
        }
    }

    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::toolbar::{
        ToolbarButton, ToolbarHit, ToolbarVAlign, TOOLBAR_OVERFLOW_ITEM_IDX,
    };
    use crate::tui::ratatui_color as qc;
    use crate::types::WidgetId;
    use ratatui::buffer::Buffer;

    fn cell_char(buf: &Buffer, x: u16, y: u16) -> char {
        buf[(x, y)].symbol().chars().next().unwrap_or(' ')
    }

    fn mk_action(id: &str, label: &str, enabled: bool) -> ToolbarButton {
        ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            key_hint: None,
            enabled,
            is_active: false,
            tooltip: String::new(),
        }
    }

    fn mk_action_with_icon(id: &str, label: &str, icon: &str) -> ToolbarButton {
        ToolbarButton::Action {
            spec: None,
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: Some(icon.to_string()),
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
        }
    }

    /// [`Toolbar::hovered_index`] paints the named button's cells in
    /// `theme.hover_bg` with no `hovered_id` passed in at all — the
    /// host-driven path a `CalcApp`-style ribbon that bypasses
    /// `Interactive`/`frame_tree` routing relies on, mirroring how
    /// `focused_index` already reaches this painter with no env.
    #[test]
    fn hovered_index_tints_the_cell_with_no_hovered_id() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Refine", true), mk_action("b", "Drop", true)],
            bg: None,
            hovered_index: Some(1),
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        let b = layout.visible_items[1].bounds;
        let theme = Theme::default();
        assert_eq!(
            cell_bg(&buf, b.x.round() as u16, 0),
            crate::tui::ratatui_color(theme.hover_bg),
            "the button named by hovered_index must paint theme.hover_bg \
             with no hovered_id passed in",
        );
        let a = layout.visible_items[0].bounds;
        assert_ne!(
            cell_bg(&buf, a.x.round() as u16, 0),
            crate::tui::ratatui_color(theme.hover_bg),
            "only the hovered_index button tints, not every button",
        );
    }

    #[test]
    fn draws_action_buttons_with_brackets() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Refine", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        // First two cells should be `[` then ` `.
        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_eq!(cell_char(&buf, 1, 0), ' ');
    }

    // Parametrized over the area's origin — LESSONS.md "Layout helpers
    // must return coords in the same frame across backends".
    // `tui_toolbar_layout` bakes `area.x`/`area.y` straight into
    // `bar.layout`'s returned bounds (absolute frame), so the regression
    // guard is a full paint+hit_test round trip re-run at a non-zero
    // origin.
    fn click_round_trip_at(origin_x: u16, origin_y: u16) {
        let area = Rect::new(origin_x, origin_y, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Refine", true), mk_action("b", "Drop", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        // Click inside the first button.
        let b = layout.visible_items[0].bounds;
        assert_eq!(
            b.x, origin_x as f32,
            "bounds should be absolute (area.x baked in)"
        );
        assert_eq!(
            b.y, origin_y as f32,
            "bounds should be absolute (area.y baked in)"
        );
        let hit = layout.hit_test(b.x + 1.0, b.y);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "a"),
            _ => panic!("expected button-a hit"),
        }
        // Click inside the second.
        let b = layout.visible_items[1].bounds;
        let hit = layout.hit_test(b.x + 1.0, b.y);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "b"),
            _ => panic!("expected button-b hit"),
        }
    }

    #[test]
    fn click_round_trip_through_layout() {
        click_round_trip_at(0, 0);
    }

    /// Verify that the same click round trip holds when the toolbar isn't
    /// painted at the screen origin.
    #[test]
    fn click_round_trip_through_layout_at_nonzero_origin() {
        click_round_trip_at(7, 13);
    }

    /// The painted glyphs of row `y`, `width` cells starting at `x` —
    /// trimmed of trailing spaces so a test's expected string doesn't
    /// have to pad out to the full row width.
    fn row_text(buf: &Buffer, x: u16, y: u16, width: u16) -> String {
        (x..x + width)
            .map(|cx| cell_char(buf, cx, y))
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    fn cell_bg(buf: &Buffer, x: u16, y: u16) -> ratatui::style::Color {
        buf[(x, y)]
            .style()
            .bg
            .unwrap_or(ratatui::style::Color::Reset)
    }

    fn mk_group(id: &str, exclusive: bool, items: Vec<ToolbarButton>) -> ToolbarButton {
        ToolbarButton::Group {
            id: WidgetId::new(id),
            exclusive,
            label: None,
            caption: None,
            items,
        }
    }

    /// A `[ a │ b │ c ]`-style exclusive group: one shared bracket pair
    /// around the whole cluster, `│` dividers between children, a click
    /// on the third segment's own body resolves through `hit_test` to
    /// *its* id (never the group's), and the active child paints
    /// `theme.selected_bg` while its siblings don't.
    #[test]
    fn group_click_round_trip_resolves_to_the_clicked_child_and_paints_it_active() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_group(
                "view",
                true,
                vec![
                    mk_action("icons", "Icons", true),
                    mk_action("list", "List", true),
                    mk_action("columns", "Columns", true),
                ],
            )],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        let group = &layout.visible_items[0];
        assert_eq!(group.group_children.len(), 3);
        let group_x = group.bounds.x.round() as u16;
        let group_right = group_x + group.bounds.width.round() as u16 - 1;
        assert_eq!(
            cell_char(&buf, group_x, 0),
            '[',
            "group's own leading bracket"
        );
        assert_eq!(
            cell_char(&buf, group_right, 0),
            ']',
            "group's own trailing bracket"
        );

        let columns = &group.group_children[2];
        let divider_x = columns.bounds.x.round() as u16 - 1;
        assert_eq!(
            cell_char(&buf, divider_x, 0),
            '│',
            "divider before the third segment"
        );

        // The whole row is one shared bracket pair with one `│` between
        // each child and no bracket of any child's own — not
        // `[[ Icons ]│[ List ]│[ Columns ]]`.
        assert_eq!(
            row_text(&buf, 0, 0, area.width),
            "[  Icons  │  List  │  Columns  ]"
        );

        // A click anywhere in "Columns"'s own body resolves to *its* id,
        // not the group's ("view").
        let hit = layout.hit_test(columns.bounds.x + 1.0, columns.bounds.y);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "columns"),
            _ => panic!("expected the third segment's own id, got {:?}", hit),
        }

        // No child carries `is_active` yet, so none of them paint
        // `selected_bg`.
        assert_ne!(
            cell_bg(&buf, columns.bounds.x.round() as u16, 0),
            qc(theme.selected_bg)
        );

        // Re-render with "Columns" the only active child (the host's own
        // response to the click above) and confirm the reversed/selected
        // treatment follows it, leaving "Icons" plain.
        let mut buf2 = Buffer::empty(area);
        let bar_active = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_group(
                "view",
                true,
                vec![
                    {
                        let mut a = mk_action("icons", "Icons", true);
                        if let ToolbarButton::Action { is_active, .. } = &mut a {
                            *is_active = false;
                        }
                        a
                    },
                    mk_action("list", "List", true),
                    {
                        let mut a = mk_action("columns", "Columns", true);
                        if let ToolbarButton::Action { is_active, .. } = &mut a {
                            *is_active = true;
                        }
                        a
                    },
                ],
            )],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout2 = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf2),
            area,
            &bar_active,
            &theme,
            None,
            None,
        );
        let columns2 = &layout2.visible_items[0].group_children[2];
        let icons2 = &layout2.visible_items[0].group_children[0];
        assert_eq!(
            cell_bg(&buf2, columns2.bounds.x.round() as u16, 0),
            qc(theme.selected_bg),
            "the now-active \"Columns\" segment must paint theme.selected_bg"
        );
        assert_ne!(
            cell_bg(&buf2, icons2.bounds.x.round() as u16, 0),
            qc(theme.selected_bg),
            "\"Icons\" must lose the active fill once it's no longer the active child"
        );
    }

    /// A group's bracket cells, its inter-child dividers, and a resting
    /// (not hovered/pressed/active/disabled) child's own background all
    /// paint `bar_bg.darken(0.15)`, distinguishing the group's interior
    /// from the rest of the bar -- the TUI equivalent of
    /// `native_surface_paint::paint_group`'s GUI fill. A flat (ungrouped)
    /// button right next to it keeps painting the plain `bar_bg`
    /// unchanged, so the contrast is real, not a global background
    /// change in disguise.
    #[test]
    fn group_interior_paints_a_darker_background_than_the_flat_bar() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let bar_bg = theme.header_bg;
        let group_bg = bar_bg.darken(0.15);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                mk_group(
                    "view",
                    true,
                    vec![
                        mk_action("icons", "Icons", true),
                        mk_action("list", "List", true),
                    ],
                ),
                mk_action("flat", "Flat", true),
            ],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        let group = &layout.visible_items[0];
        let group_x = group.bounds.x.round() as u16;
        let group_right = group_x + group.bounds.width.round() as u16 - 1;
        assert_eq!(
            cell_bg(&buf, group_x, 0),
            qc(group_bg),
            "the group's own leading bracket must paint the darkened tint"
        );
        assert_eq!(
            cell_bg(&buf, group_right, 0),
            qc(group_bg),
            "the group's own trailing bracket must paint the darkened tint"
        );

        let icons = &group.group_children[0];
        assert_eq!(
            cell_bg(&buf, icons.bounds.x.round() as u16, 0),
            qc(group_bg),
            "a resting grouped child must paint the darkened tint, not the plain bar_bg"
        );

        let flat = &layout.visible_items[1];
        assert_eq!(
            cell_bg(&buf, flat.bounds.x.round() as u16, 0),
            qc(bar_bg),
            "a flat (ungrouped) button must keep painting the plain bar_bg"
        );
        assert_ne!(
            cell_bg(&buf, icons.bounds.x.round() as u16, 0),
            cell_bg(&buf, flat.bounds.x.round() as u16, 0),
            "the group's interior must read as visibly distinct from the flat bar"
        );
    }

    /// Hover and active states on a grouped child keep their own
    /// distinct backgrounds (`theme.hover_bg`/`theme.selected_bg`) --
    /// the group's resting-state tint must not overwrite them.
    #[test]
    fn group_hover_and_active_states_keep_their_own_background_not_the_group_tint() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_group(
                "view",
                true,
                vec![
                    {
                        let mut a = mk_action("icons", "Icons", true);
                        if let ToolbarButton::Action { is_active, .. } = &mut a {
                            *is_active = true;
                        }
                        a
                    },
                    mk_action("list", "List", true),
                ],
            )],
            bg: None,
            hovered_index: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );
        let icons = &layout.visible_items[0].group_children[0];
        assert_eq!(
            cell_bg(&buf, icons.bounds.x.round() as u16, 0),
            qc(theme.selected_bg),
            "the active grouped child must keep painting theme.selected_bg, \
             not the group's resting-state tint"
        );
    }

    /// [`Toolbar::hovered_group_child`] and [`Toolbar::focused_group_child`]
    /// name a `Group` child by `(group's own top-level index, child's
    /// index within the group)`, the same shape
    /// [`Toolbar::hovered_index`]/[`Toolbar::focused_index`] use for a
    /// top-level button — a host that drives this widget directly (no
    /// ambient `hovered_id`/`pressed_id`, no `Interactive` routing) can
    /// still paint a grouped button hovered or keyboard-focused.
    #[test]
    fn hovered_and_focused_group_child_paint_through_the_plain_fields() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_group(
                "view",
                false,
                vec![
                    mk_action("icons", "Icons", true),
                    mk_action("list", "List", true),
                ],
            )],
            bg: None,
            hovered_group_child: Some((0, 0)),
            focused_group_child: Some((0, 1)),
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        let icons = &layout.visible_items[0].group_children[0];
        let list = &layout.visible_items[0].group_children[1];
        assert_eq!(
            cell_bg(&buf, icons.bounds.x.round() as u16, 0),
            qc(theme.hover_bg),
            "hovered_group_child must paint the named child hovered with \
             no ambient hovered_id at all"
        );
        assert_eq!(
            cell_bg(&buf, list.bounds.x.round() as u16, 0),
            qc(theme.accent_bg),
            "focused_group_child must paint the named child's focus tint"
        );
    }

    /// A [`Toolbar::hovered_group_child`]/[`Toolbar::focused_group_child`]
    /// naming a different `Group`'s index than the one actually holding
    /// `child.item_idx` paints nothing — the pair addresses one specific
    /// group, not any group's child at that position.
    #[test]
    fn group_child_paint_state_does_not_leak_across_groups() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                mk_group("view", false, vec![mk_action("icons", "Icons", true)]),
                mk_group("edit", false, vec![mk_action("undo", "Undo", true)]),
            ],
            bg: None,
            // Names child 0 of group 0 ("view"/"icons"); group 1
            // ("edit"/"undo") also has a child at index 0, but must stay
            // unpainted since the pair's first element doesn't match it.
            hovered_group_child: Some((0, 0)),
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        let undo = &layout.visible_items[1].group_children[0];
        assert_ne!(
            cell_bg(&buf, undo.bounds.x.round() as u16, 0),
            qc(theme.hover_bg),
            "hovered_group_child must not match a same-positioned child in another group"
        );
    }

    /// A [`ToolbarButton::Group`] with a `caption` set paints it one row
    /// under the bracket row when the toolbar's own area has a spare
    /// row — top `valign` (the default) leaves `text_row` at row 0, so
    /// the caption lands on row 1, inset one cell from each bracket.
    #[test]
    fn group_caption_paints_under_the_bracket_when_the_slot_has_room() {
        let area = Rect::new(0, 0, 20, 2);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("align"),
                exclusive: false,
                label: None,
                caption: Some("Align".to_string()),
                items: vec![
                    mk_action("left", "Left", true),
                    mk_action("right", "Right", true),
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _ = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row0 = row_text(&buf, 0, 0, area.width);
        let row1 = row_text(&buf, 0, 1, area.width);
        assert!(row0.contains('['), "bracket must paint on row 0: {row0:?}");
        assert!(row0.contains("Left"), "children paint on row 0: {row0:?}");
        assert!(
            row1.contains("Align"),
            "caption must paint on row 1, got {row1:?}"
        );
        assert!(
            !row0.contains("Align"),
            "caption must not also paint on the content row: {row0:?}"
        );
    }

    /// With no spare row (a single-row toolbar, the common case), the
    /// caption has nowhere to paint — the bracket and children still
    /// paint exactly as they would with `caption: None`.
    #[test]
    fn group_caption_is_skipped_without_a_second_row() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("align"),
                exclusive: false,
                label: None,
                caption: Some("Align".to_string()),
                items: vec![
                    mk_action("left", "Left", true),
                    mk_action("right", "Right", true),
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _ = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row0 = row_text(&buf, 0, 0, area.width);
        assert!(row0.contains('['), "bracket must still paint: {row0:?}");
        assert!(row0.contains("Left"), "children must still paint: {row0:?}");
        assert!(
            !row0.contains("Align"),
            "caption must not overwrite the one content row: {row0:?}"
        );
    }

    /// `ToolbarVAlign::Bottom` puts `text_row` on the slot's last row, so
    /// the caption falls back to the row *over* it instead (there's no
    /// room under) — the "under, else over" rule
    /// [`super::cell_layout::group_caption_row`] documents.
    #[test]
    fn group_caption_falls_back_to_painting_over_the_bracket_when_bottom_aligned() {
        let area = Rect::new(0, 0, 20, 2);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("align"),
                exclusive: false,
                label: None,
                caption: Some("Align".to_string()),
                items: vec![
                    mk_action("left", "Left", true),
                    mk_action("right", "Right", true),
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarPaintOptions {
            valign: ToolbarVAlign::Bottom,
        };
        let _ = draw_toolbar_with_options(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
        );

        let row0 = row_text(&buf, 0, 0, area.width);
        let row1 = row_text(&buf, 0, 1, area.width);
        assert!(
            row0.contains("Align"),
            "bottom valign must put the caption on the row above, got {row0:?}"
        );
        assert!(
            row1.contains("Left"),
            "content paints on the bottom row, got {row1:?}"
        );
    }

    /// A click on the caption's own row must never resolve to a child —
    /// the caption is a row of its own, not a surface the child painted
    /// under it also claims. Covers the review finding that the
    /// caption's cells sat inside the first child's hit rect.
    #[test]
    fn clicking_the_caption_row_hits_nothing() {
        let area = Rect::new(0, 0, 20, 2);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("align"),
                exclusive: false,
                label: None,
                caption: Some("Align".to_string()),
                items: vec![
                    mk_action("left", "Left", true),
                    mk_action("right", "Right", true),
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row1 = row_text(&buf, 0, 1, area.width);
        assert!(row1.contains("Align"), "caption must paint: {row1:?}");

        // Every cell on the caption's own row (row 1, top valign) misses
        // every child, including the leading/trailing bracket columns.
        for x in 0..area.width {
            assert_eq!(
                layout.hit_test(x as f32, 1.0),
                ToolbarHit::Empty,
                "clicking caption cell x={x} must not hit a child"
            );
        }
        // The content row (row 0) still hits its own children normally.
        let group = &layout.visible_items[0];
        let left = &group.group_children[0];
        let hit = layout.hit_test(left.bounds.x + 1.0, left.bounds.y);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "left"),
            _ => panic!("expected the \"left\" child's own id, got {hit:?}"),
        }
    }

    /// A bar taller than the 2 rows a caption needs (the `tui_toolbar`
    /// demo reserves 3, so `v` can also cycle `Center`/`Bottom`) still
    /// excludes the caption's row from every child's hit bounds — top
    /// `valign` puts `text_row` on row 0 and the caption on row 1, the
    /// *middle* row, not an edge of `rows`. Covers the case
    /// [`clicking_the_caption_row_hits_nothing`]'s 2-row area can't: the
    /// caption row isn't adjacent to either end of the painted area.
    #[test]
    fn clicking_the_caption_row_hits_nothing_on_a_three_row_bar() {
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("align"),
                exclusive: false,
                label: None,
                caption: Some("Align".to_string()),
                items: vec![
                    mk_action("left", "Left", true),
                    mk_action("right", "Right", true),
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row1 = row_text(&buf, 0, 1, area.width);
        assert!(
            row1.contains("Align"),
            "caption must paint on row 1 (the middle row): {row1:?}"
        );

        for x in 0..area.width {
            assert_eq!(
                layout.hit_test(x as f32, 1.0),
                ToolbarHit::Empty,
                "clicking the caption's row (x={x}) must not hit a child"
            );
        }
        // Row 0 (the content row) and row 2 (padding on the far side of
        // the caption from the content row) are unaffected: row 0 still
        // hits its children.
        let group = &layout.visible_items[0];
        let left = &group.group_children[0];
        let hit = layout.hit_test(left.bounds.x + 1.0, 0.0);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "left"),
            _ => panic!("expected the \"left\" child's own id, got {hit:?}"),
        }
    }

    /// A captioned [`ToolbarButton::Group`] holding a `Large` child
    /// carves the hit-test caption row the same way paint does: clicking
    /// row 2 (the caption, below the stacked pair) hits nothing, while
    /// clicking either row 0 (icon) or row 1 (label) of the `Large`
    /// child's own slot resolves to that child — the stacked pair is one
    /// clickable target spanning both its rows.
    #[test]
    fn clicking_the_caption_row_hits_nothing_with_a_large_group_child() {
        let area = Rect::new(0, 0, 30, 3);
        let mut buf = Buffer::empty(area);
        let bar = captioned_group_with_large_child_bar();

        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row2 = row_text(&buf, 0, 2, area.width);
        assert!(
            row2.contains("File"),
            "caption must paint on row 2, got {row2:?}"
        );
        for x in 0..area.width {
            assert_eq!(
                layout.hit_test(x as f32, 2.0),
                ToolbarHit::Empty,
                "clicking the caption's row (x={x}) must not hit a child"
            );
        }

        let open_child = &layout.visible_items[0].group_children[0];
        let hit_x = open_child.bounds.x + 1.0;
        for y in [0.0_f32, 1.0] {
            match layout.hit_test(hit_x, y) {
                ToolbarHit::Button(id) => assert_eq!(id.as_str(), "open"),
                other => panic!("row {y}: expected the \"open\" child's own id, got {other:?}"),
            }
        }
    }

    /// An active child's `selected_bg` highlight must stop at the content
    /// row — the caption row stays `bar_bg` underneath `theme.muted_fg`
    /// text, never a `selected_bg` strip with a `bar_bg` hole cut where
    /// the caption text paints. Covers the review finding that an
    /// active/hovered child's column painted `selected_bg`/`hover_bg`
    /// clear through the caption row too.
    #[test]
    fn active_child_highlight_never_reaches_the_caption_row() {
        let area = Rect::new(0, 0, 20, 2);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let mut left = mk_action("left", "Left", true);
        if let ToolbarButton::Action { is_active, .. } = &mut left {
            *is_active = true;
        }
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("align"),
                exclusive: true,
                label: None,
                caption: Some("Align".to_string()),
                items: vec![left, mk_action("right", "Right", true)],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        let group = &layout.visible_items[0];
        let active_x = group.group_children[0].bounds.x.round() as u16;
        assert_eq!(
            cell_bg(&buf, active_x, 0),
            qc(theme.selected_bg),
            "the active child still paints selected_bg on its own content row"
        );
        let bar_bg = bar.bg.unwrap_or(theme.header_bg);
        for x in 0..area.width {
            assert_eq!(
                cell_bg(&buf, x, 1),
                qc(bar_bg),
                "caption row (x={x}) must stay bar_bg, never selected_bg"
            );
        }
        let row1 = row_text(&buf, 0, 1, area.width);
        assert!(row1.contains("Align"), "caption must still paint: {row1:?}");
        // The caption's own text cells paint `theme.muted_fg`, not the
        // active child's `fg`/`selected_bg` pair.
        let group_x = group.bounds.x.round() as u16;
        assert_eq!(
            cell_fg(&buf, group_x + 1, 1),
            qc(theme.muted_fg),
            "caption text must paint theme.muted_fg"
        );
    }

    #[test]
    fn disabled_action_not_clickable_after_paint() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Refine", false)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        let b = layout.visible_items[0].bounds;
        assert_eq!(layout.hit_test(b.x + 1.0, b.y), ToolbarHit::Empty);
    }

    #[test]
    fn separator_draws_pipe() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Separator],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        // First cell is space, second is the pipe char.
        assert_eq!(cell_char(&buf, 0, 0), ' ');
        assert_eq!(cell_char(&buf, 1, 0), '│');
    }

    #[test]
    fn label_draws_text() {
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Label {
                text: "2/5".into(),
                fg: None,
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(cell_char(&buf, 0, 0), '2');
        assert_eq!(cell_char(&buf, 1, 0), '/');
        assert_eq!(cell_char(&buf, 2, 0), '5');
    }

    #[test]
    fn zero_size_area_is_noop() {
        let buf_area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(buf_area);
        let area = Rect::new(0, 0, 0, 0);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "X", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(cell_char(&buf, 0, 0), ' ');
        assert!(layout.visible_items.is_empty());
        assert_eq!(layout.hit_test(0.0, 0.0), ToolbarHit::Empty);
    }

    /// A zero-height area must not produce hit-testable buttons. Even though
    /// `tui_toolbar_layout` forces `bar_height` to `area.height.max(1)`, a
    /// `height == 0` area should return an empty layout with no clickable
    /// buttons, not invisible-but-clickable buttons for a row that was never painted.
    #[test]
    fn zero_height_area_has_no_hit_testable_buttons() {
        let buf_area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(buf_area);
        let area = Rect::new(0, 0, 10, 0);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "X", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert!(layout.visible_items.is_empty());
        // Pre-fix, the forced `bar_height.max(1)` row band at y == 0
        // would hit-test the button here even though nothing painted.
        assert_eq!(layout.hit_test(1.0, 0.0), ToolbarHit::Empty);
    }

    // ── Gap 1: multi-row rasteriser ─────────────────────────────────────

    #[test]
    fn multi_row_fills_background_across_all_rows() {
        // 3-row bar with a single action button. Every cell of every
        // row must be painted (not just row 0).
        let area = Rect::new(0, 0, 12, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Go", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _ = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        // Row 0 (top): button text painted in centre — but the bg
        // outside the button text still fills.
        // Row 1 (middle): button text is here (centred vertically).
        // Row 2 (bottom): background fill only.
        //
        // Pre-Gap-1 behaviour would leave row 1 and row 2 untouched
        // (default Buffer cell symbol = " " but with default colours
        // not the bar's). Use any non-text cell (last column past the
        // button) — it should carry the bar bg every row.
        for y in 0..area.height {
            let cell = &buf[(area.width - 1, y)];
            assert_eq!(
                cell.symbol(),
                " ",
                "row {} last column not background-filled",
                y
            );
        }
    }

    #[test]
    fn multi_row_center_valign_centres_button_text_vertically() {
        // Height 3, `ToolbarVAlign::Center` → text on row 1 (middle).
        let area = Rect::new(0, 0, 12, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Go", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarPaintOptions {
            valign: ToolbarVAlign::Center,
        };
        let _ = draw_toolbar_with_options(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
        );
        // Row 1 col 0 should be `[`.
        assert_eq!(cell_char(&buf, 0, 1), '[');
        // Rows 0 and 2 should not have the bracket.
        assert_ne!(cell_char(&buf, 0, 0), '[');
        assert_ne!(cell_char(&buf, 0, 2), '[');
    }

    #[test]
    fn multi_row_default_valign_is_top() {
        // `ToolbarPaintOptions::default()` → `ToolbarVAlign::Top` → text
        // on row 0, padding below (the default).
        let area = Rect::new(0, 0, 12, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Go", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _ = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_ne!(cell_char(&buf, 0, 1), '[');
        assert_ne!(cell_char(&buf, 0, 2), '[');
    }

    #[test]
    fn multi_row_bottom_valign_puts_text_on_last_row() {
        // `ToolbarVAlign::Bottom` → text on the last row, padding above.
        let area = Rect::new(0, 0, 12, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Go", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarPaintOptions {
            valign: ToolbarVAlign::Bottom,
        };
        let _ = draw_toolbar_with_options(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
        );
        assert_eq!(cell_char(&buf, 0, 2), '[');
        assert_ne!(cell_char(&buf, 0, 0), '[');
        assert_ne!(cell_char(&buf, 0, 1), '[');
    }

    #[test]
    fn one_row_slot_every_valign_resolves_identically() {
        // On a 1-row slot there's only one row to paint on — Top,
        // Center, and Bottom must all resolve to it, so this is
        // purely a multi-row concern (per `ToolbarVAlign`'s own doc).
        for valign in [
            ToolbarVAlign::Top,
            ToolbarVAlign::Center,
            ToolbarVAlign::Bottom,
        ] {
            let area = Rect::new(0, 0, 12, 1);
            let mut buf = Buffer::empty(area);
            let bar = Toolbar {
                id: WidgetId::new("tb"),
                buttons: vec![mk_action("a", "Go", true)],
                bg: None,
                focused_index: None,
                ..Default::default()
            };
            let _ = draw_toolbar_with_options(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &bar,
                &Theme::default(),
                None,
                None,
                ToolbarPaintOptions { valign },
            );
            assert_eq!(cell_char(&buf, 0, 0), '[', "valign={valign:?}");
        }
    }

    #[test]
    fn toolbar_valign_defaults_to_top_when_omitted_from_serde() {
        // An object that omits `valign` must deserialise to `Top`.
        #[derive(serde::Deserialize)]
        struct Wrapper {
            #[serde(default)]
            valign: ToolbarVAlign,
        }
        let w: Wrapper = serde_json::from_str("{}").unwrap();
        assert_eq!(w.valign, ToolbarVAlign::Top);

        // Serialises back to a tagged string the same wrapper can
        // round-trip.
        let json = serde_json::to_string(&ToolbarVAlign::Bottom).unwrap();
        let back: ToolbarVAlign = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ToolbarVAlign::Bottom);
    }

    #[test]
    fn multi_row_click_in_any_row_hits_button() {
        let area = Rect::new(0, 0, 20, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Go", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        let r = layout.visible_items[0].bounds;
        // Click in each row of the button bounds — every row should
        // resolve to the button.
        for dy in 0..3 {
            let hit = layout.hit_test(r.x + 1.0, r.y + dy as f32);
            match hit {
                ToolbarHit::Button(ref id) => assert_eq!(id.as_str(), "a"),
                _ => panic!("row {dy} did not hit button"),
            }
        }
    }

    #[test]
    fn multi_row_separator_extends_full_height() {
        let area = Rect::new(0, 0, 10, 3);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Separator],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let _ = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        // The │ glyph should appear on every row at column 1.
        for y in 0..area.height {
            assert_eq!(cell_char(&buf, 1, y), '│', "row {y} missing pipe");
        }
    }

    // ── Gap 4: icon-only buttons + wide-glyph icons ─────────────────────

    #[test]
    fn icon_only_button_compacts_to_three_plus_icon() {
        // Icon-only button: `[ X ]` = 5 cells (4 wrapper + 1-cell icon).
        // The pre-Gap-4 layout would emit `[ X  ]` = 6 cells (trailing
        // space after the icon).
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("a"),
                label: "".into(),
                icon: Some("X".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(layout.visible_items[0].bounds.width, 5.0);
        // Painted: `[ X ]`
        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_eq!(cell_char(&buf, 1, 0), ' ');
        assert_eq!(cell_char(&buf, 2, 0), 'X');
        assert_eq!(cell_char(&buf, 3, 0), ' ');
        assert_eq!(cell_char(&buf, 4, 0), ']');
    }

    #[test]
    fn double_width_icon_reserves_two_cells() {
        // CJK or emoji glyphs occupy 2 cells. The measurer must
        // reserve that width so the right bracket lands at the
        // expected column. Use 一 (U+4E00) — explicit 2-cell width.
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: None,
                id: WidgetId::new("a"),
                label: "Go".into(),
                icon: Some("一".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        // "[ " (2) + icon (2 cells) + " " (1) + "Go" (2) + " ]" (2) = 9
        assert_eq!(layout.visible_items[0].bounds.width, 9.0);
    }

    fn cell_fg(buf: &Buffer, x: u16, y: u16) -> ratatui::style::Color {
        buf[(x, y)]
            .style()
            .fg
            .unwrap_or(ratatui::style::Color::Reset)
    }

    /// An `Action` with an explicit `Danger` spec paints its resting
    /// foreground in `theme.error_fg` instead of the plain
    /// `theme.foreground` — same intent-colour convention
    /// `crate::tui::button` uses for a standalone `Button`.
    #[test]
    fn action_with_danger_spec_paints_error_fg_at_rest() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let mut spec = crate::primitives::button::ButtonSpec::new("Delete");
        spec.variant = crate::primitives::button::ButtonVariant::Danger;
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: "Delete".into(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        assert_eq!(cell_fg(&buf, 2, 0), qc(theme.error_fg));
    }

    /// A legacy-only `Action` (`spec: None`, every pre-existing
    /// construction site) keeps painting `theme.foreground` at rest,
    /// unaffected by the intent-colour path above.
    #[test]
    fn action_without_spec_paints_plain_foreground_at_rest() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Delete", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        assert_eq!(cell_fg(&buf, 2, 0), qc(theme.foreground));
    }

    /// A `Normal`-size spec-backed `Action`'s [`ButtonSpec::indicator`]
    /// degrades to tinting the icon's own cell background — the cell
    /// grid has no spare row for a real bar — leaving every other cell
    /// at the item's own resting background.
    #[test]
    fn action_indicator_tints_only_the_icon_cell() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let indicator = crate::types::Color::rgb(220, 20, 20);
        let mut spec = crate::primitives::button::ButtonSpec::new("Delete");
        spec.indicator = Some(indicator);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: "Delete".into(),
                icon: Some("S".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        // `[ S Delete ]` — the icon glyph lands at column 2.
        assert_eq!(cell_char(&buf, 2, 0), 'S');
        assert_eq!(cell_bg(&buf, 2, 0), qc(indicator));
        assert_eq!(cell_bg(&buf, 4, 0), qc(theme.header_bg));
    }

    /// A disabled `Action` never shows its indicator, same as a
    /// disabled standalone `Button`.
    #[test]
    fn disabled_action_indicator_is_suppressed() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let indicator = crate::types::Color::rgb(220, 20, 20);
        let mut spec = crate::primitives::button::ButtonSpec::new("Delete");
        spec.indicator = Some(indicator);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: "Delete".into(),
                icon: Some("S".into()),
                key_hint: None,
                enabled: false,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        assert_ne!(cell_bg(&buf, 2, 0), qc(indicator));
    }

    // ── `ButtonSize::Large` stacked `Action` ────────────────────────────

    /// A [`crate::primitives::button::ButtonSize::Large`] `Action`
    /// painted into a 2-row area puts its icon on the first row and
    /// its label on the second, both inside their own `[`/`]` pair.
    #[test]
    fn large_action_stacks_icon_over_label_on_a_two_row_bar() {
        let area = Rect::new(0, 0, 10, 2);
        let mut buf = Buffer::empty(area);
        let mut spec = crate::primitives::button::ButtonSpec::new("Save");
        spec.size = crate::primitives::button::ButtonSize::Large;
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: "Save".into(),
                icon: Some("S".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row0: String = (0..area.width).map(|x| cell_char(&buf, x, 0)).collect();
        let row1: String = (0..area.width).map(|x| cell_char(&buf, x, 1)).collect();
        assert!(
            row0.contains('S'),
            "icon row must show the glyph, got {row0:?}"
        );
        assert!(
            row1.contains("Save"),
            "label row must show the label, got {row1:?}"
        );
        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_eq!(cell_char(&buf, 0, 1), '[');
    }

    /// [`ButtonSpec::indicator`] on a stacked `Large` action tints the
    /// icon glyph's own cell on the icon row, leaving the label row's
    /// cells (and every other icon-row cell) at the item's own resting
    /// background.
    #[test]
    fn large_action_indicator_tints_only_the_icon_cell() {
        let area = Rect::new(0, 0, 10, 2);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let indicator = crate::types::Color::rgb(220, 20, 20);
        let mut spec = crate::primitives::button::ButtonSpec::new("Save");
        spec.size = crate::primitives::button::ButtonSize::Large;
        spec.indicator = Some(indicator);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: "Save".into(),
                icon: Some("S".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        let row0: String = (0..area.width).map(|x| cell_char(&buf, x, 0)).collect();
        let icon_col = row0.find('S').expect("icon glyph must paint") as u16;
        assert_eq!(cell_bg(&buf, icon_col, 0), qc(indicator));
        assert_eq!(cell_bg(&buf, icon_col + 1, 0), qc(theme.header_bg));
        assert_eq!(cell_bg(&buf, 2, 1), qc(theme.header_bg));
    }

    /// A `Normal`-size [`ToolbarButton::SplitButton`]'s
    /// [`ButtonSpec::indicator`] degrades the same way a plain `Action`'s
    /// does: tint the icon glyph's own cell, leave the rest of the pill
    /// (including the trailing chevron) at the item's own resting
    /// background. This is the Excel Font-colour/Fill-colour button's
    /// own shape — a split button whose `spec` carries the current
    /// colour.
    #[test]
    fn split_button_indicator_tints_only_the_icon_cell() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let theme = Theme::default();
        let indicator = crate::types::Color::rgb(220, 20, 20);
        let mut spec = crate::primitives::button::ButtonSpec::new("Font Color");
        spec.indicator = Some(indicator);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::SplitButton {
                id: WidgetId::new("a"),
                label: "Font Color".into(),
                icon: Some("A".into()),
                menu: Vec::new(),
                enabled: true,
                is_active: false,
                tooltip: String::new(),
                spec: Some(spec),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &theme,
            None,
            None,
        );

        // `[ A Font Color │▾]` — the icon glyph lands at column 2.
        assert_eq!(cell_char(&buf, 2, 0), 'A');
        assert_eq!(cell_bg(&buf, 2, 0), qc(indicator));
        assert_eq!(cell_bg(&buf, 4, 0), qc(theme.header_bg));
    }

    /// A disabled `SplitButton` never shows its indicator, same as a
    /// disabled `Action`.
    #[test]
    fn disabled_split_button_indicator_is_suppressed() {
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let indicator = crate::types::Color::rgb(220, 20, 20);
        let mut spec = crate::primitives::button::ButtonSpec::new("Font Color");
        spec.indicator = Some(indicator);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::SplitButton {
                id: WidgetId::new("a"),
                label: "Font Color".into(),
                icon: Some("A".into()),
                menu: Vec::new(),
                enabled: false,
                is_active: false,
                tooltip: String::new(),
                spec: Some(spec),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        assert_ne!(cell_bg(&buf, 2, 0), qc(indicator));
    }

    /// The same [`crate::primitives::button::ButtonSize::Large`] action
    /// on a 1-row bar has no second row to stack into, so it falls back
    /// to a single-row layout fitted into its own stack-sized slot
    /// (`4 + max(icon_w, label_w, 1)` = 8 cells here): the full label,
    /// bracketed on both ends, with the icon dropped since `"S Save"`
    /// side by side would not fit — never two rows of content folded
    /// onto the single row it has, and never a slot with no closing
    /// `]`.
    #[test]
    fn large_action_falls_back_to_one_row_when_the_bar_has_no_second_row() {
        let area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(area);
        let mut spec = crate::primitives::button::ButtonSpec::new("Save");
        spec.size = crate::primitives::button::ButtonSize::Large;
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: "Save".into(),
                icon: Some("S".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        // `cell_stacked_action_width("Save", Some("S"))` = 4 + max(4, 1)
        // = 8, so the item's own slot is 8 cells wide: `[`/`]` at 0/7,
        // "Save" fully visible in between.
        let item_w = 8u16;
        let row0: String = (0..area.width).map(|x| cell_char(&buf, x, 0)).collect();
        assert!(row0.contains("Save"), "got {row0:?}");
        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_eq!(
            cell_char(&buf, item_w - 1, 0),
            ']',
            "closing bracket must land at item_w - 1, got {row0:?}"
        );
    }

    /// Builds the one-[`ToolbarButton::Group`] bar
    /// [`large_action_inside_a_group_stacks_icon_over_label_on_a_two_row_bar`]
    /// and [`large_action_inside_a_group_falls_back_to_one_row_with_no_second_row`]
    /// both paint, varying only `area.height`: a [`ButtonSize::Large`]
    /// "Open" child with an icon and a key hint, plus a plain "Save"
    /// sibling.
    fn group_with_large_child_bar() -> Toolbar {
        let mut spec = crate::primitives::button::ButtonSpec::new("Open");
        spec.size = crate::primitives::button::ButtonSize::Large;
        Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Group {
                id: WidgetId::new("g"),
                exclusive: false,
                label: None,
                caption: None,
                items: vec![
                    ToolbarButton::Action {
                        spec: Some(spec),
                        id: WidgetId::new("open"),
                        label: "Open".into(),
                        icon: Some("\u{1F4C2}".into()),
                        key_hint: Some("Ctrl+O".into()),
                        enabled: true,
                        is_active: false,
                        tooltip: String::new(),
                    },
                    ToolbarButton::Action {
                        spec: None,
                        id: WidgetId::new("save"),
                        label: "Save".into(),
                        icon: None,
                        key_hint: None,
                        enabled: true,
                        is_active: false,
                        tooltip: String::new(),
                    },
                ],
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        }
    }

    /// A [`crate::primitives::button::ButtonSize::Large`] child of a
    /// [`ToolbarButton::Group`] stacks its icon above its label on a
    /// two-row bar — the same shape [`Toolbar::measure`]'s cell-grid arm
    /// now reserves this extra row for. The key hint is still never
    /// shown, and the group's own plain `Action` sibling keeps painting
    /// on the single `text_row` it always has.
    #[test]
    fn large_action_inside_a_group_stacks_icon_over_label_on_a_two_row_bar() {
        let area = Rect::new(0, 0, 30, 2);
        let mut buf = Buffer::empty(area);
        let bar = group_with_large_child_bar();

        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let open_child = &layout.visible_items[0].group_children[0];
        let cx = open_child.bounds.x.round() as u16;
        let cw = open_child.bounds.width.round() as u16;
        let row0: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 0)).collect();
        let row1: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 1)).collect();
        assert!(
            row0.contains('\u{1F4C2}'),
            "icon row must show the glyph, got {row0:?}"
        );
        assert!(
            row1.contains("Open"),
            "label row must show the label, got {row1:?}"
        );
        assert!(
            !row0.contains("Ctrl") && !row1.contains("Ctrl"),
            "key hint must not paint, got {row0:?} / {row1:?}"
        );

        let save_child = &layout.visible_items[0].group_children[1];
        let scx = save_child.bounds.x.round() as u16;
        let scw = save_child.bounds.width.round() as u16;
        let save_row0: String = (scx..scx + scw).map(|x| cell_char(&buf, x, 0)).collect();
        assert!(
            save_row0.contains("Save"),
            "a plain Action child never stacks, got {save_row0:?}"
        );
    }

    /// The same bar on a 1-row area has no second row to stack into, so
    /// its `Large` child falls back to the single-row fit — full label,
    /// its multi-cell icon dropped rather than pushing the label past
    /// the slot, key hint never shown — matching a top-level `Large`
    /// action's own 1-row fallback.
    #[test]
    fn large_action_inside_a_group_falls_back_to_one_row_with_no_second_row() {
        let area = Rect::new(0, 0, 30, 1);
        let mut buf = Buffer::empty(area);
        let bar = group_with_large_child_bar();

        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let row0: String = (0..area.width).map(|x| cell_char(&buf, x, 0)).collect();
        assert!(
            row0.contains("Open"),
            "full label must be visible, got {row0:?}"
        );
        assert!(row0.contains("Save"), "got {row0:?}");
        assert!(
            !row0.contains("Ctrl"),
            "key hint must not paint, got {row0:?}"
        );

        // "Open" sits wholly inside the Large child's own slot.
        let child = &layout.visible_items[0].group_children[0];
        let cx = child.bounds.x.round() as u16;
        let cw = child.bounds.width.round() as u16;
        let slot: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 0)).collect();
        assert!(slot.contains("Open"), "got slot {slot:?} in {row0:?}");
    }

    /// Builds [`group_with_large_child_bar`]'s own bar with a `caption`
    /// added — an Excel-style boxed, captioned ribbon group whose `Large`
    /// child still stacks icon over label.
    fn captioned_group_with_large_child_bar() -> Toolbar {
        let mut bar = group_with_large_child_bar();
        let ToolbarButton::Group { caption, .. } = &mut bar.buttons[0] else {
            unreachable!("group_with_large_child_bar always returns one Group button");
        };
        *caption = Some("File".to_string());
        bar
    }

    /// A captioned [`ToolbarButton::Group`] holding a
    /// [`crate::primitives::button::ButtonSize::Large`] child needs three
    /// rows — icon, label, caption — and still stacks the child's icon
    /// over its label, with the caption painting on its own row *below*
    /// the stacked pair rather than displacing it. This is exactly the
    /// three-row height [`Toolbar::measure`]'s cell-grid arm now reports
    /// for this shape.
    #[test]
    fn group_caption_with_large_child_paints_below_the_stacked_pair() {
        let area = Rect::new(0, 0, 30, 3);
        let mut buf = Buffer::empty(area);
        let bar = captioned_group_with_large_child_bar();

        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let open_child = &layout.visible_items[0].group_children[0];
        let cx = open_child.bounds.x.round() as u16;
        let cw = open_child.bounds.width.round() as u16;
        let row0: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 0)).collect();
        let row1: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 1)).collect();
        let row2 = row_text(&buf, 0, 2, area.width);
        assert!(
            row0.contains('\u{1F4C2}'),
            "icon row must show the glyph, got {row0:?}"
        );
        assert!(
            row1.contains("Open"),
            "label row must show the label, got {row1:?}"
        );
        assert!(
            row2.contains("File"),
            "caption must paint on its own row below the stacked pair, got {row2:?}"
        );
        assert!(
            !row0.contains("File") && !row1.contains("File"),
            "caption must not land on either row of the stacked pair: {row0:?} / {row1:?}"
        );
    }

    /// With only two rows — not enough for icon, label *and* caption —
    /// the caption has nowhere to go and is skipped, but the `Large`
    /// child still stacks: a caller that under-reserves degrades the
    /// caption first, never the stacking this issue exists to fix.
    #[test]
    fn group_caption_with_large_child_is_skipped_without_three_rows() {
        let area = Rect::new(0, 0, 30, 2);
        let mut buf = Buffer::empty(area);
        let bar = captioned_group_with_large_child_bar();

        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let open_child = &layout.visible_items[0].group_children[0];
        let cx = open_child.bounds.x.round() as u16;
        let cw = open_child.bounds.width.round() as u16;
        let row0: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 0)).collect();
        let row1: String = (cx..cx + cw).map(|x| cell_char(&buf, x, 1)).collect();
        assert!(
            row0.contains('\u{1F4C2}'),
            "the child still stacks its icon, got {row0:?}"
        );
        assert!(
            row1.contains("Open"),
            "the child still stacks its label, got {row1:?}"
        );
        assert!(
            !row0.contains("File") && !row1.contains("File"),
            "no spare row for the caption: {row0:?} / {row1:?}"
        );
    }

    /// A [`crate::primitives::button::ButtonSize::Large`] action with no
    /// label falls back the same way — icon-only, bracketed, on the one
    /// row it has.
    #[test]
    fn large_icon_only_action_falls_back_to_one_row_bracketed() {
        let area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(area);
        let mut spec = crate::primitives::button::ButtonSpec::new("");
        spec.size = crate::primitives::button::ButtonSize::Large;
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![ToolbarButton::Action {
                spec: Some(spec),
                id: WidgetId::new("a"),
                label: String::new(),
                icon: Some("S".into()),
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            }],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        // `cell_stacked_action_width("", Some("S"))` = 4 + max(0, 1, 1) = 5.
        let item_w = 5u16;
        let row0: String = (0..area.width).map(|x| cell_char(&buf, x, 0)).collect();
        assert!(row0.contains('S'), "got {row0:?}");
        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_eq!(
            cell_char(&buf, item_w - 1, 0),
            ']',
            "closing bracket must land at item_w - 1, got {row0:?}"
        );
    }

    // ── `ToolbarOrientation::Vertical` / `ToolbarButton::Spacer` ───────

    /// `draw_toolbar_oriented` with the default `Horizontal` orientation
    /// paints byte-for-byte the same buffer as `draw_toolbar` — no
    /// behaviour change for every existing horizontal caller.
    #[test]
    fn oriented_horizontal_matches_plain_draw_toolbar() {
        let area = Rect::new(0, 0, 40, 1);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Refine", true), mk_action("b", "Drop", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        let mut plain_buf = Buffer::empty(area);
        let plain_layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut plain_buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );

        let mut oriented_buf = Buffer::empty(area);
        let oriented_layout = draw_toolbar_oriented(
            &mut crate::tui::BufferCellSurface::new(&mut oriented_buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            ToolbarLayoutOptions::default(),
        );

        assert_eq!(plain_buf, oriented_buf);
        assert_eq!(plain_layout, oriented_layout);
    }

    /// [`tui_toolbar_layout_with_options`]'s default (`Horizontal` +
    /// `Clip`) path honours the caller's own `ToolbarLayoutOptions::item_gap`
    /// rather than only the descriptor's own [`Toolbar::item_gap`] — the
    /// gap passed in here opens real cell-grid space between the two
    /// items even though the bar itself was built with no gap at all.
    #[test]
    fn item_gap_option_applies_on_horizontal_clip_path() {
        let area = Rect::new(0, 0, 40, 1);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "A", true), mk_action("b", "B", true)],
            bg: None,
            ..Default::default()
        };

        let gapless = tui_toolbar_layout_with_options(&bar, area, ToolbarLayoutOptions::new());
        let gapped = tui_toolbar_layout_with_options(
            &bar,
            area,
            ToolbarLayoutOptions::new().with_item_gap(3.0),
        );

        assert_eq!(gapless.visible_items[0].bounds.x, 0.0);
        assert_eq!(gapped.visible_items[0].bounds.x, 0.0);
        assert_eq!(
            gapped.visible_items[1].bounds.x - gapless.visible_items[1].bounds.x,
            3.0
        );
    }

    /// `ToolbarOrientation::Vertical` degrades to one item per terminal
    /// row — the first action's bracket cells paint on row 0, the
    /// second's on row 1.
    #[test]
    fn vertical_degrades_to_one_item_per_row() {
        let area = Rect::new(0, 0, 20, 5);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "Run", true), mk_action("b", "Stop", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarLayoutOptions::new().with_orientation(ToolbarOrientation::Vertical);

        let layout = draw_toolbar_oriented(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
        );

        assert_eq!(layout.visible_items.len(), 2);
        assert_eq!(layout.visible_items[0].bounds.y, 0.0);
        assert_eq!(layout.visible_items[1].bounds.y, 1.0);
        // Every row spans the full area width.
        assert_eq!(layout.visible_items[0].bounds.width, 20.0);

        assert_eq!(cell_char(&buf, 0, 0), '[');
        assert_eq!(cell_char(&buf, 0, 1), '[');
        // Unused rows stay blank (no stray brackets below the items).
        assert_ne!(cell_char(&buf, 0, 2), '[');

        let hit = layout.hit_test(1.0, 1.0);
        match hit {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "b"),
            _ => panic!("expected row 1 to hit button b, got {hit:?}"),
        }
    }

    /// A `Spacer` in a vertical bar still pushes the trailing item to the
    /// bottom row, same push semantics as the horizontal case.
    #[test]
    fn vertical_spacer_pushes_trailing_item_to_the_bottom_row() {
        let area = Rect::new(0, 0, 10, 5);
        let mut buf = Buffer::empty(area);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                mk_action("a", "Top", true),
                ToolbarButton::Spacer,
                mk_action("b", "Bottom", true),
            ],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarLayoutOptions::new().with_orientation(ToolbarOrientation::Vertical);

        let layout = draw_toolbar_oriented(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
        );

        assert_eq!(layout.visible_items[0].bounds.y, 0.0);
        assert_eq!(
            layout.visible_items[2].bounds.y, 4.0,
            "flush to the last row"
        );
        assert_eq!(cell_char(&buf, 0, 4), '[');
    }

    /// A `Group` too wide for its area degrades in steps: full labels
    /// when there's room, icon-only children when there isn't, and flat
    /// (ungrouped) items — each its own independently bracketed, flush
    /// top-level item — as the last resort. Never just clipped mid-glyph.
    #[test]
    fn narrow_group_degrades_icon_only_then_flat() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_group(
                "nav",
                false,
                vec![
                    mk_action_with_icon("back", "Back", "◀"),
                    mk_action_with_icon("forward", "Forward", "▶"),
                ],
            )],
            bg: None,
            focused_index: None,
            ..Default::default()
        };

        // Full width (26 cells needed): both children keep their labels
        // inside one shared group.
        let area = Rect::new(0, 0, 30, 1);
        let mut buf = Buffer::empty(area);
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(layout.visible_items.len(), 1);
        assert_eq!(layout.visible_items[0].kind, ToolbarItemKind::Group);
        let row = row_text(&buf, 0, 0, area.width);
        assert!(row.contains("Back"), "{row:?}");
        assert!(row.contains("Forward"), "{row:?}");

        // Narrower (13 cells needed at icon-only, 26 at full): labels
        // drop, icons stay, still one shared group.
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(layout.visible_items.len(), 1);
        assert_eq!(layout.visible_items[0].kind, ToolbarItemKind::Group);
        let row = row_text(&buf, 0, 0, area.width);
        assert!(!row.contains("Back"), "label should drop: {row:?}");
        assert!(row.contains('◀'), "icon should stay: {row:?}");

        // Narrower still (below the 13-cell icon-only floor): the group
        // itself disappears — each child becomes its own flat,
        // independently bracketed top-level item.
        let area = Rect::new(0, 0, 12, 1);
        let mut buf = Buffer::empty(area);
        let layout = draw_toolbar(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
        );
        assert_eq!(
            layout.visible_items.len(),
            2,
            "the group's 2 children flatten into 2 top-level items"
        );
        assert_eq!(layout.visible_items[0].kind, ToolbarItemKind::Action);
        assert_eq!(layout.visible_items[1].kind, ToolbarItemKind::Action);
        assert_eq!(
            cell_char(&buf, 0, 0),
            '[',
            "the first flattened child gets its own bracket"
        );
        match layout.hit_test(1.0, 0.0) {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "back"),
            other => panic!("expected the flattened child's own id, got {other:?}"),
        }
    }

    /// A zero-height vertical area returns an empty, non-hit-testable
    /// layout — same degenerate-area contract `draw_toolbar_with_options`
    /// already has for a zero-height horizontal bar.
    #[test]
    fn vertical_zero_height_area_is_noop() {
        let buf_area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(buf_area);
        let area = Rect::new(0, 0, 10, 0);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_action("a", "X", true)],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarLayoutOptions::new().with_orientation(ToolbarOrientation::Vertical);

        let layout = draw_toolbar_oriented(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
        );

        assert!(layout.visible_items.is_empty());
        assert_eq!(layout.hit_test(0.0, 0.0), ToolbarHit::Empty);
    }

    // ── ToolbarOverflow ─────────────────────────────────────────────────

    /// `ToolbarOverflow::Wrap` on a bar too narrow for one row paints the
    /// overflow buttons on additional terminal rows below the first, and
    /// `cross_extent` reports exactly how many rows that took — the value
    /// a host reads before growing `area` to fit.
    #[test]
    fn overflow_wrap_paints_extra_terminal_rows() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                mk_action("a", "AAAA", true),
                mk_action("b", "BBBB", true),
                mk_action("c", "CCCC", true),
            ],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarLayoutOptions::new().with_overflow(ToolbarOverflow::Wrap);
        let priorities = ToolbarOverflowPriorities::new();

        // Each `[ XXXX ]` button is 8 cells; a 10-cell-wide bar fits one
        // per row, so 3 buttons need 3 rows.
        let probe_area = Rect::new(0, 0, 10, 1);
        let probe = tui_toolbar_layout_with_overflow(&bar, probe_area, options, &priorities);
        let rows_needed = probe.cross_extent(ToolbarOrientation::Horizontal) as u16;
        assert_eq!(rows_needed, 3, "one button per row at this width");

        let area = Rect::new(0, 0, 10, rows_needed);
        let mut buf = Buffer::empty(area);
        let layout = draw_toolbar_with_overflow(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
            &priorities,
        );

        assert_eq!(cell_char(&buf, 0, 0), '[', "row 0 has a button");
        assert_eq!(cell_char(&buf, 0, 1), '[', "row 1 has a button");
        assert_eq!(cell_char(&buf, 0, 2), '[', "row 2 has a button");
        match layout.hit_test(1.0, 2.0) {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "c"),
            other => panic!("expected the third button on row 2, got {other:?}"),
        }
    }

    /// A host that skips the resize step and hands `area.height` smaller
    /// than `cross_extent` reports still gets every wrapped item back (so
    /// a probing caller can measure the full extent), but only row 0 is
    /// clickable — matching `draw_toolbar_with_overflow`'s own clip, which
    /// never paints past `area_bottom`.
    #[test]
    fn overflow_wrap_hit_test_agrees_with_the_rows_actually_painted() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                mk_action("a", "AAAA", true),
                mk_action("b", "BBBB", true),
                mk_action("c", "CCCC", true),
            ],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarLayoutOptions::new().with_overflow(ToolbarOverflow::Wrap);
        let priorities = ToolbarOverflowPriorities::new();

        // 3 buttons need 3 rows at this width, but this host only offers 1.
        let area = Rect::new(0, 0, 10, 1);
        let layout = tui_toolbar_layout_with_overflow(&bar, area, options, &priorities);

        assert_eq!(layout.visible_items.len(), 3, "kept for cross_extent");
        let rows_needed = layout.cross_extent(ToolbarOrientation::Horizontal) as u16;
        assert_eq!(rows_needed, 3);
        match layout.hit_test(1.0, 0.0) {
            ToolbarHit::Button(id) => assert_eq!(id.as_str(), "a"),
            other => panic!("expected the first button on row 0, got {other:?}"),
        }
        assert_eq!(layout.hit_test(1.0, 1.0), ToolbarHit::Empty);
        assert_eq!(layout.hit_test(1.0, 2.0), ToolbarHit::Empty);

        let mut buf = Buffer::empty(area);
        draw_toolbar_with_overflow(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
            &priorities,
        );
        assert_eq!(cell_char(&buf, 0, 0), '[', "row 0 is the only row painted");
    }

    /// `ToolbarOverflow::Menu` on a bar too narrow for every button paints
    /// a trailing `[ » ]` cell in place of whatever it dropped, and a
    /// click there hit-tests to `ToolbarHit::Overflow`.
    #[test]
    fn overflow_menu_paints_bracket_and_hit_tests_overflow() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![
                mk_action("a", "AAAA", true),
                mk_action("b", "BBBB", true),
                mk_action("c", "CCCC", true),
            ],
            bg: None,
            focused_index: None,
            ..Default::default()
        };
        let options = ToolbarLayoutOptions::new().with_overflow(ToolbarOverflow::Menu);
        let priorities = ToolbarOverflowPriorities::new();

        // Each `[ XXXX ]` button is 8 cells and the `[ » ]` affordance is
        // 5 — only one button plus the affordance fits in 14 cells, so
        // two of the three buttons must drop.
        let area = Rect::new(0, 0, 14, 1);
        let mut buf = Buffer::empty(area);
        let layout = draw_toolbar_with_overflow(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &bar,
            &Theme::default(),
            None,
            None,
            options,
            &priorities,
        );

        let overflow_vis = layout
            .visible_items
            .iter()
            .find(|v| v.kind == ToolbarItemKind::Overflow)
            .expect("overflow affordance present");
        assert_eq!(overflow_vis.item_idx, TOOLBAR_OVERFLOW_ITEM_IDX);
        let ox = overflow_vis.bounds.x.round() as u16;
        assert_eq!(cell_char(&buf, ox, 0), '[');
        assert_eq!(cell_char(&buf, ox + 1, 0), ' ');
        assert_eq!(cell_char(&buf, ox + 2, 0), '»');
        assert_eq!(
            layout.hit_test(overflow_vis.bounds.x, overflow_vis.bounds.y),
            ToolbarHit::Overflow
        );
        assert_eq!(layout.overflowed_items().len(), 2);
    }

    /// Every toolbar painter, over one fixture of each item shape and
    /// each paint state, cell-for-cell against the golden.
    #[test]
    fn cell_paint_matches_the_golden() {
        use crate::primitives::toolbar::{
            ToolbarItemWidth, ToolbarLayoutOptions, ToolbarOrientation, ToolbarOverflow,
            ToolbarOverflowPriorities, ToolbarPaintOptions, ToolbarRailStyle, ToolbarVAlign,
        };
        use crate::tui::cell_surface::oracle;

        let theme = Theme::default();
        let mut danger = crate::primitives::button::ButtonSpec::new("Del");
        danger.variant = crate::primitives::button::ButtonVariant::Danger;
        let mut active = mk_action_with_icon("act", "Run", "\u{25b6}");
        if let ToolbarButton::Action {
            is_active,
            key_hint,
            ..
        } = &mut active
        {
            *is_active = true;
            *key_hint = Some("F5".into());
        }
        let buttons = vec![
            mk_action("a", "Open", true),
            ToolbarButton::Separator,
            mk_action("b", "Off", false),
            active,
            ToolbarButton::Action {
                spec: Some(danger),
                id: WidgetId::new("del"),
                label: "Del".into(),
                icon: None,
                key_hint: None,
                enabled: true,
                is_active: false,
                tooltip: String::new(),
            },
            ToolbarButton::Label {
                text: "lbl".into(),
                fg: Some(crate::Color::rgb(10, 200, 30)),
            },
            mk_group(
                "g",
                true,
                vec![
                    mk_action("g1", "x", true),
                    {
                        let mut c = mk_action("g2", "y", true);
                        if let ToolbarButton::Action { is_active, .. } = &mut c {
                            *is_active = true;
                        }
                        c
                    },
                    mk_action_with_icon("g3", "", "\u{4e2d}"),
                ],
            ),
            ToolbarButton::Spacer,
            ToolbarButton::Field {
                id: WidgetId::new("f"),
                field: crate::TextField::new(WidgetId::new("f")).with_value("query"),
                width: ToolbarItemWidth::Fixed(10.0),
            },
            ToolbarButton::MenuButton {
                id: WidgetId::new("m"),
                label: "More".into(),
                icon: Some("\u{2630}".into()),
                menu: vec![],
            },
        ];
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: buttons.clone(),
            bg: None,
            focused_index: Some(0),
            ..Default::default()
        };
        let bg_bar = Toolbar {
            bg: Some(crate::Color::rgb(40, 40, 90)),
            focused_index: None,
            ..bar.clone()
        };
        let hovered = WidgetId::new("a");
        let pressed = WidgetId::new("g1");
        let none = ToolbarOverflowPriorities::default();

        let plain = oracle::paint(90, 1, |s| {
            draw_toolbar(s, Rect::new(0, 0, 90, 1), &bar, &theme, None, None);
        });
        let states = oracle::paint(90, 1, |s| {
            draw_toolbar(
                s,
                Rect::new(0, 0, 90, 1),
                &bg_bar,
                &theme,
                Some(&hovered),
                Some(&pressed),
            );
        });
        let offset = oracle::paint(96, 4, |s| {
            draw_toolbar(
                s,
                Rect::new(3, 2, 90, 1),
                &bar,
                &theme,
                None,
                Some(&hovered),
            );
        });
        let narrow = oracle::paint(24, 1, |s| {
            draw_toolbar(s, Rect::new(0, 0, 24, 1), &bar, &theme, None, None);
        });
        let centred = oracle::paint(90, 3, |s| {
            draw_toolbar_with_options(
                s,
                Rect::new(0, 0, 90, 3),
                &bar,
                &theme,
                None,
                None,
                ToolbarPaintOptions {
                    valign: ToolbarVAlign::Center,
                },
            );
        });
        let vertical = oracle::paint(16, 14, |s| {
            draw_toolbar_oriented(
                s,
                Rect::new(1, 1, 14, 12),
                &bar,
                &theme,
                Some(&hovered),
                None,
                ToolbarLayoutOptions {
                    orientation: ToolbarOrientation::Vertical,
                    ..Default::default()
                },
            );
        });
        let wrap = oracle::paint(30, 6, |s| {
            draw_toolbar_with_overflow(
                s,
                Rect::new(0, 0, 30, 6),
                &bar,
                &theme,
                None,
                Some(&pressed),
                ToolbarLayoutOptions {
                    overflow: ToolbarOverflow::Wrap,
                    ..Default::default()
                },
                &none,
            );
        });
        let menu = oracle::paint(30, 1, |s| {
            draw_toolbar_with_overflow(
                s,
                Rect::new(0, 0, 30, 1),
                &bar,
                &theme,
                Some(&hovered),
                None,
                ToolbarLayoutOptions {
                    overflow: ToolbarOverflow::Menu,
                    ..Default::default()
                },
                &none,
            );
        });
        let rail_bar = Toolbar {
            id: WidgetId::new("rail"),
            buttons: vec![
                mk_action_with_icon("r1", "", "\u{f07c}"),
                {
                    let mut c = mk_action_with_icon("r2", "", "S");
                    if let ToolbarButton::Action { is_active, .. } = &mut c {
                        *is_active = true;
                    }
                    c
                },
                mk_action_with_icon("r3", "", "\u{4e2d}"),
                ToolbarButton::Spacer,
                mk_action_with_icon("r4", "", "G"),
            ],
            focused_index: Some(2),
            orientation: ToolbarOrientation::Vertical,
            ..Default::default()
        };
        let rail_full = ToolbarRailStyle::default()
            .with_active_bg(crate::Color::rgb(60, 60, 60))
            .with_active_accent(crate::Color::rgb(0, 120, 255))
            .with_selection_bg(crate::Color::rgb(90, 20, 20))
            .with_trailing_separator(crate::Color::rgb(70, 70, 70));
        let hovered_rail = WidgetId::new("r1");
        let rail_styled = oracle::paint(5, 9, |s| {
            draw_toolbar_with_rail_style(
                s,
                Rect::new(1, 0, 3, 9),
                &rail_bar,
                &rail_full,
                &theme,
                Some(&hovered_rail),
            );
        });
        let rail_plain = oracle::paint(3, 9, |s| {
            draw_toolbar_with_rail_style(
                s,
                Rect::new(0, 0, 3, 9),
                &rail_bar,
                &ToolbarRailStyle::default(),
                &theme,
                None,
            );
        });

        oracle::assert_golden(
            "toolbar",
            &[
                ("plain", &plain),
                ("states", &states),
                ("offset", &offset),
                ("narrow", &narrow),
                ("centred", &centred),
                ("vertical", &vertical),
                ("wrap", &wrap),
                ("menu", &menu),
                ("rail_styled", &rail_styled),
                ("rail_plain", &rail_plain),
            ],
        );
    }
}

/// Paint a [`ToolbarButton::Field`]'s embedded [`crate::TextField`] into
/// `rect` through the widget's own cell painter.
///
/// Nerd-Font glyph resolution is off: a toolbar field's own icon column
/// is painted by this module, not by the field.
fn draw_embedded_text_field(
    surface: &mut dyn CellSurface,
    rect: Rect,
    field: &crate::TextField,
    theme: &Theme,
) {
    let area = crate::event::Rect::new(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    );
    let layout = crate::primitives::text_field::cell_layout(field, area);
    crate::primitives::text_field::cell_paint::paint(field, &layout, surface, theme, false);
}
