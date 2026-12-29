//! Pure layout geometry behind `ShellView`'s title-bar / status-bar /
//! command-line / activity-bar / sidebar / divider / main-content carve.
//!
//! Split out of `app_shell.rs` so the carve reads as one function in its
//! own file instead of sitting in the middle of `ShellView`'s builder,
//! event and keyboard-navigation methods. [`compute_layout`] takes a
//! read-only snapshot of exactly the `ShellView` fields it needs
//! ([`ShellLayoutConfig`]) rather than `&ShellView` itself, so this module
//! owns no shell state of its own — `ShellView::shell_layout` builds the
//! snapshot fresh on every call and is this function's only caller.

use crate::types::WidgetId;
use crate::{Rect, Style};

use super::app_shell::{BottomBand, ShellLayout, ShellPosition};

/// Read-only snapshot of the `ShellView` fields [`compute_layout`] reads.
/// Borrows `bottom_bands` rather than cloning it — the carve only ever
/// iterates it once, in bottom-up order.
pub(crate) struct ShellLayoutConfig<'a> {
    pub(crate) activity_bar_width_px: Option<f32>,
    pub(crate) title_bar_min_px: Option<f32>,
    pub(crate) status_bar_height_px: Option<f32>,
    pub(crate) has_title_bar: bool,
    pub(crate) title_bar_height_lh: f32,
    pub(crate) has_status_bar: bool,
    pub(crate) status_bar_under_main_column: bool,
    pub(crate) has_command_line: bool,
    pub(crate) has_bottom_panel: bool,
    pub(crate) bottom_panel_visible: bool,
    pub(crate) bottom_panel_height_lh: f32,
    pub(crate) min_bottom_panel_height_lh: f32,
    pub(crate) max_bottom_panel_height_lh: f32,
    pub(crate) bottom_bands: &'a [BottomBand],
    pub(crate) sidebar_visible: bool,
    pub(crate) panels_empty: bool,
    pub(crate) position: ShellPosition,
    pub(crate) activity_bar_width: f32,
    pub(crate) sidebar_width: f32,
    pub(crate) min_sidebar_width: f32,
    pub(crate) max_sidebar_width: f32,
}

/// Carve `area` into the shell's chrome bands.
///
/// `snap` quantizes a native-unit extent to what the caller's backend
/// actually paints: the identity function on pixel backends (GUI paints
/// fractional heights exactly), `.round()` on a cell grid (TUI, which
/// snaps to whole rows). `ShellView::shell_layout` derives this from `line_height`
/// alone (no [`crate::Backend`] in hand); `ShellView::render`/
/// `ShellView::handle_event` pass `backend.snap_height` directly — the two agree
/// because both apply the same above-one-line-height threshold.
///
/// Returns the resolved layout plus the per-band bottom-band bounds in the
/// same bottom-up order `cfg.bottom_bands` was given, for the caller to
/// cache (`ShellView::cached_bottom_band_bounds`).
pub(crate) fn compute_layout(
    cfg: &ShellLayoutConfig<'_>,
    area: Rect,
    line_height: f32,
    style: &Style,
    snap: &dyn Fn(f32) -> f32,
) -> (ShellLayout, Vec<(WidgetId, Rect)>) {
    // `activity_bar_width_px`, `title_bar_min_px` and `status_bar_height_px`
    // are literal screen pixels. On a cell grid (TUI), `line_height` is
    // architecturally always exactly `1.0` — one character cell, never a
    // real pixel measurement — so a "48px" override would silently become
    // "48 columns". Suppress the three px fields on that backend so the
    // line-height-multiple fields (`activity_bar_width`,
    // `title_bar_height_lh`, and the implicit `snap(lh)` status-bar
    // fallback) keep driving TUI's layout instead.
    //
    // The same threshold also picks the *unset-override* defaults for
    // `status_h`, `ab_w` and `header_h` below: a pixel backend (GUI)
    // defaults to the matching VS Code `Style` chrome metric instead of a
    // `line_height` multiple, while TUI's cell grid keeps the pre-existing
    // `snap(lh)`/`activity_bar_width`-multiple behaviour (`Style`'s own
    // tokens are a documented no-op there — see that module's "Where each
    // token maps on TUI").
    let is_cell_grid = line_height <= 1.0;
    let activity_bar_width_px = cfg.activity_bar_width_px.filter(|_| !is_cell_grid);
    let title_bar_min_px = cfg.title_bar_min_px.filter(|_| !is_cell_grid);
    let status_bar_height_px = cfg.status_bar_height_px.filter(|_| !is_cell_grid);

    let lh = line_height.max(1.0);

    // ── Vertical carve: title bar (top), then status/cmd/bottom (bottom) ──

    let mut band_y = area.y;
    let mut band_h = area.height;

    let title_bar_bounds = if cfg.has_title_bar {
        // `title_bar_height_lh`'s default (1.5) is a pixel-backend value —
        // VS Code's title bar sits between one and two text rows tall. On
        // a cell grid that same multiple has to resolve to a whole number
        // of rows, and rounding snaps 1.5 up to 2, leaving a blank row
        // under a one-row title bar (a `MenuBar`, say) in every TUI app
        // that keeps the default. Floor instead, so the default lands on
        // one row; an app that wants more rows still gets them by setting
        // `title_bar_height_lh` to a value whose floor is that count (2.0,
        // 3.0, …). Pixel backends are unaffected: `snap` is the identity
        // there, exactly as before.
        let raw = cfg.title_bar_height_lh * lh;
        let h = if is_cell_grid {
            // Never floor to zero when a title bar is reserved at all.
            raw.max(lh).floor()
        } else {
            snap(raw)
        }
        .max(title_bar_min_px.unwrap_or(0.0));
        let r = Rect::new(area.x, band_y, area.width, h);
        band_y += h;
        band_h -= h;
        Some(r)
    } else {
        None
    };

    let status_h = if cfg.has_status_bar {
        status_bar_height_px.unwrap_or_else(|| {
            if is_cell_grid {
                snap(lh)
            } else {
                // Floored at `lh`, never shrunk below it — a chrome font
                // taller than the VS Code default must not be clipped
                // against a fixed strip.
                snap(lh.max(style.status_bar_height))
            }
        })
    } else {
        0.0
    };
    let cmd_h = if cfg.has_command_line { snap(lh) } else { 0.0 };

    // Default carve: the status bar and command line consume height from
    // the shared band before the activity bar/sidebar/main split below,
    // full window width — so those columns stop above them. Opted into
    // `status_bar_under_main_column`, the band stays full height here (the
    // activity bar and sidebar run to the area's bottom edge) and the two
    // bars are instead carved from each branch's own main-column rect
    // below, via `carve_status_chrome`.
    let (status_bar_bounds, command_line_bounds) = if cfg.status_bar_under_main_column {
        (None, None)
    } else {
        band_h -= status_h;
        let sb = cfg
            .has_status_bar
            .then(|| Rect::new(area.x, band_y + band_h, area.width, status_h));
        band_h -= cmd_h;
        let cl = cfg
            .has_command_line
            .then(|| Rect::new(area.x, band_y + band_h, area.width, cmd_h));
        (sb, cl)
    };

    // Bottom panel height — computed here but *not* subtracted from the
    // band. The panel docks only under main content (full width minus the
    // sidebar), so it is carved from the main column after the horizontal
    // split below. The sidebar and activity bar run the full band height.
    // In `status_bar_under_main_column` mode `band_h` has not yet lost the
    // status bar/command line height either (that happens per-branch
    // below), so the 60%-of-band clamp is sized against what the main
    // column will actually have left, not the taller shared band.
    let main_column_h = (band_h
        - if cfg.status_bar_under_main_column {
            status_h + cmd_h
        } else {
            0.0
        })
    .max(0.0);
    let bottom_panel_h = if cfg.has_bottom_panel && cfg.bottom_panel_visible {
        let h = snap(
            cfg.bottom_panel_height_lh.clamp(
                cfg.min_bottom_panel_height_lh,
                cfg.max_bottom_panel_height_lh,
            ) * lh,
        );
        Some(h.min(main_column_h * 0.6))
    } else {
        None
    };

    let band_h = band_h.max(0.0);

    // Carve the status bar then the command line from the bottom of a
    // main-column rect — used only in `status_bar_under_main_column` mode.
    // In the default mode those bars were already removed from `band_h`
    // above, at full window width, before this rect existed.
    let carve_status_chrome = |main: Rect| -> (Rect, Option<Rect>, Option<Rect>) {
        let mut remaining = main;
        let status = if cfg.has_status_bar {
            let h = status_h.min(remaining.height);
            let above_h = (remaining.height - h).max(0.0);
            let rect = Rect::new(remaining.x, remaining.y + above_h, remaining.width, h);
            remaining = Rect::new(remaining.x, remaining.y, remaining.width, above_h);
            Some(rect)
        } else {
            None
        };
        let cmd = if cfg.has_command_line {
            let h = cmd_h.min(remaining.height);
            let above_h = (remaining.height - h).max(0.0);
            let rect = Rect::new(remaining.x, remaining.y + above_h, remaining.width, h);
            remaining = Rect::new(remaining.x, remaining.y, remaining.width, above_h);
            Some(rect)
        } else {
            None
        };
        (remaining, status, cmd)
    };

    // Split a main-column rect into (content_above, bottom_panel + N
    // bottom_bands). Bottom bands are carved first, stacked bottom-up
    // flush against `main`'s bottom edge in list order (index 0 lowest);
    // the legacy single bottom-panel drawer is then carved from what
    // remains, so it always sits directly above every band — i.e. it
    // behaves as one more, implicit band on top of the list.
    let carve_bottom_chrome = |main: Rect| -> (Rect, Vec<(WidgetId, Rect)>, Option<Rect>) {
        let mut remaining = main;
        let mut band_bounds = Vec::new();
        for band in cfg.bottom_bands {
            if !band.visible {
                continue;
            }
            let h = snap(band.height_lh * lh).clamp(0.0, remaining.height);
            let above_h = (remaining.height - h).max(0.0);
            let rect = Rect::new(remaining.x, remaining.y + above_h, remaining.width, h);
            remaining = Rect::new(remaining.x, remaining.y, remaining.width, above_h);
            band_bounds.push((band.id, rect));
        }
        let bottom_panel_bounds = match bottom_panel_h {
            Some(h) => {
                let h = h.min(remaining.height);
                let above_h = (remaining.height - h).max(0.0);
                let panel = Rect::new(remaining.x, remaining.y + above_h, remaining.width, h);
                remaining = Rect::new(remaining.x, remaining.y, remaining.width, above_h);
                Some(panel)
            }
            None => None,
        };
        (remaining, band_bounds, bottom_panel_bounds)
    };

    // Combine the two carves above into the one step every branch below
    // runs on its own `main_bounds` rect: in `status_bar_under_main_column`
    // mode this carves the status bar and command line from the main
    // column first, then the bottom bands/panel above them, so the full
    // bottom-up stack (status bar, command line, bands, panel) lives
    // entirely within the main column; otherwise the status bar and
    // command line bounds computed above (full window width) pass through
    // untouched and only the bottom bands/panel are carved here.
    // (remaining main column, status bar bounds, command line bounds,
    // bottom band bounds, bottom panel bounds).
    type MainColumnChrome = (
        Rect,
        Option<Rect>,
        Option<Rect>,
        Vec<(WidgetId, Rect)>,
        Option<Rect>,
    );
    let finish_main_column = |main: Rect| -> MainColumnChrome {
        let (main, status, cmd) = if cfg.status_bar_under_main_column {
            carve_status_chrome(main)
        } else {
            (main, status_bar_bounds, command_line_bounds)
        };
        let (main, bands, panel) = carve_bottom_chrome(main);
        (main, status, cmd, bands, panel)
    };

    // ── Horizontal carve: activity bar + sidebar + divider + main ──
    //
    // Band widths (`ab_w`, `sidebar_w`, `divider_w`, `main_w`) are still
    // decided by hand — they depend on clamping/min/max rules that are
    // ShellView's own policy, not a layout concern. Once the widths are
    // known, `row_x_positions` turns them into left-to-right x-positions.

    let ab_w = activity_bar_width_px.unwrap_or_else(|| {
        if is_cell_grid {
            snap(cfg.activity_bar_width * lh)
        } else {
            snap(style.activity_bar_width)
        }
    });
    // This is the *hit-testable* drag band — wider than one pixel so the
    // resize cursor has room to grab. The shell paints only the thin sash
    // `primitives::split::sash_paint_rect` centres inside it, the same
    // line a `Split` divider paints.
    let divider_w = snap(lh * 0.25).clamp(1.0, 4.0);

    if !cfg.sidebar_visible || cfg.panels_empty {
        let main_w = (area.width - ab_w).max(0.0);
        let (ab_bounds, main_bounds) = match cfg.position {
            ShellPosition::Left => {
                let x = row_x_positions(area.x, &[ab_w, main_w]);
                (
                    Rect::new(x[0], band_y, ab_w, band_h),
                    Rect::new(x[1], band_y, main_w, band_h),
                )
            }
            ShellPosition::Right => {
                let x = row_x_positions(area.x, &[main_w, ab_w]);
                (
                    Rect::new(x[1], band_y, ab_w, band_h),
                    Rect::new(x[0], band_y, main_w, band_h),
                )
            }
        };
        let (
            main_bounds,
            status_bar_bounds,
            command_line_bounds,
            bottom_band_bounds,
            bottom_panel_bounds,
        ) = finish_main_column(main_bounds);
        return (
            ShellLayout {
                window_bounds: area,
                title_bar_bounds,
                activity_bar_bounds: ab_bounds,
                sidebar_header_bounds: None,
                sidebar_content_bounds: None,
                divider_bounds: None,
                main_content_bounds: main_bounds,
                bottom_panel_bounds,
                command_line_bounds,
                status_bar_bounds,
            },
            bottom_band_bounds,
        );
    }

    let sidebar_w = snap(
        cfg.sidebar_width
            .clamp(cfg.min_sidebar_width, cfg.max_sidebar_width)
            * lh,
    );
    let remaining = (area.width - ab_w - divider_w).max(0.0);
    let sidebar_w = sidebar_w.min(remaining * 0.8);
    // The sidebar header strip (e.g. "EXPLORER") paints through the same
    // chrome rendering as a tab strip, so a pixel backend sizes it off
    // `Style::tab_height` instead of the raw chrome line height — floored
    // at `lh` so a chrome font taller than the token isn't clipped; TUI's
    // cell grid keeps the one-row default.
    let header_h = if is_cell_grid {
        lh
    } else {
        snap(lh.max(style.tab_height))
    };

    let main_w = (area.width - ab_w - sidebar_w - divider_w).max(0.0);

    match cfg.position {
        ShellPosition::Left => {
            let x = row_x_positions(area.x, &[ab_w, sidebar_w, divider_w, main_w]);
            let ab_bounds = Rect::new(x[0], band_y, ab_w, band_h);
            let sidebar_x = x[1];
            let header_bounds = Rect::new(sidebar_x, band_y, sidebar_w, header_h);
            let content_y = band_y + header_h;
            let content_h = (band_h - header_h).max(0.0);
            let content_bounds = Rect::new(sidebar_x, content_y, sidebar_w, content_h);
            let div_bounds = Rect::new(x[2], band_y, divider_w, band_h);
            let main_bounds = Rect::new(x[3], band_y, main_w, band_h);
            let (
                main_bounds,
                status_bar_bounds,
                command_line_bounds,
                bottom_band_bounds,
                bottom_panel_bounds,
            ) = finish_main_column(main_bounds);

            (
                ShellLayout {
                    window_bounds: area,
                    title_bar_bounds,
                    activity_bar_bounds: ab_bounds,
                    sidebar_header_bounds: Some(header_bounds),
                    sidebar_content_bounds: Some(content_bounds),
                    divider_bounds: Some(div_bounds),
                    main_content_bounds: main_bounds,
                    bottom_panel_bounds,
                    command_line_bounds,
                    status_bar_bounds,
                },
                bottom_band_bounds,
            )
        }
        ShellPosition::Right => {
            let x = row_x_positions(area.x, &[main_w, divider_w, sidebar_w, ab_w]);
            let ab_bounds = Rect::new(x[3], band_y, ab_w, band_h);
            let sidebar_x = x[2];
            let header_bounds = Rect::new(sidebar_x, band_y, sidebar_w, header_h);
            let content_y = band_y + header_h;
            let content_h = (band_h - header_h).max(0.0);
            let content_bounds = Rect::new(sidebar_x, content_y, sidebar_w, content_h);
            let div_bounds = Rect::new(x[1], band_y, divider_w, band_h);
            let main_bounds = Rect::new(x[0], band_y, main_w, band_h);
            let (
                main_bounds,
                status_bar_bounds,
                command_line_bounds,
                bottom_band_bounds,
                bottom_panel_bounds,
            ) = finish_main_column(main_bounds);

            (
                ShellLayout {
                    window_bounds: area,
                    title_bar_bounds,
                    activity_bar_bounds: ab_bounds,
                    sidebar_header_bounds: Some(header_bounds),
                    sidebar_content_bounds: Some(content_bounds),
                    divider_bounds: Some(div_bounds),
                    main_content_bounds: main_bounds,
                    bottom_panel_bounds,
                    command_line_bounds,
                    status_bar_bounds,
                },
                bottom_band_bounds,
            )
        }
    }
}

/// `title_bar`'s leading edge, shrunk past the backend's own native
/// window-control inset ([`crate::Backend::titlebar_control_inset`], in
/// window coordinates) plus `leading_padding_px` of extra breathing room,
/// clamped to zero width. `y`/`height` pass through unchanged.
///
/// This is the rect [`super::app_shell::ShellLayout::title_bar_content_bounds`]
/// hands back for an app's title-bar content to paint into, instead of a
/// hand-measured spacer label. `inset.height <= 0.0` means the backend's
/// window controls don't actually sit inside the paintable title-bar band
/// — macOS reports this whenever `ShellConfig::client_side_titlebar` is
/// off, because the traffic lights then live in AppKit's own native strip
/// above the content view, not over `title_bar_bounds` — so `inset.width`
/// is ignored in that case: carving leading space past a horizontal
/// extent that isn't present in this band would just steal room from the
/// app for nothing behind it. A zero `leading_padding_px` (the default)
/// on top of that makes this a no-op, returning `title_bar` untouched on
/// every backend but macOS's client-side titlebar.
pub(crate) fn carve_title_bar_leading(
    title_bar: Rect,
    inset: Rect,
    leading_padding_px: f32,
) -> Rect {
    let inset_extent = if inset.height > 0.0 {
        (inset.x + inset.width).max(0.0)
    } else {
        0.0
    };
    let extent = inset_extent + leading_padding_px.max(0.0);
    let carve = (extent - title_bar.x).max(0.0).min(title_bar.width);
    Rect::new(
        title_bar.x + carve,
        title_bar.y,
        title_bar.width - carve,
        title_bar.height,
    )
}

/// Turn a run of `sizes` into left-to-right x-positions starting at
/// `origin`, each the previous slot's x plus its width.
fn row_x_positions(origin: f32, sizes: &[f32]) -> Vec<f32> {
    let mut x = origin;
    let mut xs = Vec::with_capacity(sizes.len());
    for &s in sizes {
        xs.push(x);
        x += s;
    }
    xs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::split::{sash_paint_rect, SplitDirection, SASH_PAINT_WIDTH};

    fn divider_paint_bounds(band: Rect) -> Rect {
        sash_paint_rect(band, SplitDirection::Horizontal)
    }

    /// A pixel backend's wide hit band (e.g. 4px, as `lh * 0.25` resolves
    /// to on a typical chrome line height) paints only a 1px line,
    /// horizontally centred inside it.
    #[test]
    fn divider_paint_bounds_thins_a_wide_band_to_one_pixel_centred() {
        let band = Rect::new(10.0, 20.0, 4.0, 300.0);
        let line = divider_paint_bounds(band);
        assert_eq!(line.width, SASH_PAINT_WIDTH);
        assert_eq!(line.y, band.y);
        assert_eq!(line.height, band.height);
        assert!(
            line.x >= band.x && line.x + line.width <= band.x + band.width,
            "painted line {line:?} must stay inside the hit band {band:?}"
        );
        let band_center = band.x + band.width / 2.0;
        let line_center = line.x + line.width / 2.0;
        assert!(
            (line_center - band_center).abs() <= 1.0,
            "painted line {line:?} should be centred in band {band:?}"
        );
    }

    /// A band already at or below the paint width (TUI's single-cell
    /// divider) is left untouched rather than shrunk to zero.
    #[test]
    fn divider_paint_bounds_leaves_a_single_pixel_band_unchanged() {
        let band = Rect::new(5.0, 0.0, 1.0, 10.0);
        let line = divider_paint_bounds(band);
        assert_eq!(line, band);
    }

    // ── carve_title_bar_leading ─────────────────────────────────────

    /// A zero inset and zero padding — every backend but macOS's
    /// client-side titlebar, with no leading padding configured — is a
    /// byte-for-byte no-op.
    #[test]
    fn carve_title_bar_leading_is_a_no_op_with_no_inset_and_no_padding() {
        let tb = Rect::new(0.0, 0.0, 800.0, 30.0);
        assert_eq!(carve_title_bar_leading(tb, Rect::default(), 0.0), tb);
    }

    /// A non-empty inset (the macOS traffic-light union rect) carves the
    /// title bar's leading edge exactly to the inset's trailing x.
    #[test]
    fn carve_title_bar_leading_carves_to_the_inset_trailing_edge() {
        let tb = Rect::new(0.0, 0.0, 800.0, 30.0);
        let inset = Rect::new(0.0, 0.0, 70.0, 22.0);
        let carved = carve_title_bar_leading(tb, inset, 0.0);
        assert_eq!(carved, Rect::new(70.0, 0.0, 730.0, 30.0));
    }

    /// `leading_padding_px` adds breathing room beyond the inset's own
    /// trailing edge, not instead of it.
    #[test]
    fn carve_title_bar_leading_adds_padding_beyond_the_inset() {
        let tb = Rect::new(0.0, 0.0, 800.0, 30.0);
        let inset = Rect::new(0.0, 0.0, 70.0, 22.0);
        let carved = carve_title_bar_leading(tb, inset, 10.0);
        assert_eq!(carved, Rect::new(80.0, 0.0, 720.0, 30.0));
    }

    /// Padding alone (no native inset) still carves — a backend with no
    /// window controls of its own can still opt into extra leading room.
    #[test]
    fn carve_title_bar_leading_padding_alone_still_carves() {
        let tb = Rect::new(0.0, 0.0, 800.0, 30.0);
        let carved = carve_title_bar_leading(tb, Rect::default(), 12.0);
        assert_eq!(carved, Rect::new(12.0, 0.0, 788.0, 30.0));
    }

    /// An inset wider than the title bar itself clamps to zero width
    /// rather than going negative.
    #[test]
    fn carve_title_bar_leading_clamps_an_oversized_inset() {
        let tb = Rect::new(0.0, 0.0, 50.0, 30.0);
        let inset = Rect::new(0.0, 0.0, 200.0, 22.0);
        let carved = carve_title_bar_leading(tb, inset, 0.0);
        assert_eq!(carved, Rect::new(50.0, 0.0, 0.0, 30.0));
    }

    /// The carve is relative to the title bar's own origin, matching
    /// [`super::compute_layout`]'s window-coordinate convention — an
    /// inset reported in absolute window coordinates and a title bar that
    /// doesn't start at `x == 0.0` still carve correctly.
    #[test]
    fn carve_title_bar_leading_is_relative_to_the_title_bar_origin() {
        let tb = Rect::new(100.0, 0.0, 400.0, 30.0);
        let inset = Rect::new(0.0, 0.0, 130.0, 22.0);
        let carved = carve_title_bar_leading(tb, inset, 0.0);
        assert_eq!(carved, Rect::new(130.0, 0.0, 370.0, 30.0));
    }

    /// A non-empty-*width* but zero-*height* inset — exactly what
    /// `MacBackend::titlebar_control_inset` reports with
    /// `ShellConfig::client_side_titlebar` left at its default `false`
    /// (the traffic-light union never reaches the content view's
    /// coordinate range there) — carves nothing: the button cluster isn't
    /// actually inside this band, so there's no reason to steal leading
    /// space from the app on its account.
    #[test]
    fn carve_title_bar_leading_ignores_a_zero_height_inset() {
        let tb = Rect::new(0.0, 0.0, 800.0, 30.0);
        let inset = Rect::new(0.0, 0.0, 70.0, 0.0);
        assert_eq!(carve_title_bar_leading(tb, inset, 0.0), tb);
    }

    /// `leading_padding_px` is an app opt-in independent of the native
    /// inset, so it still carves even when the inset's height is zero
    /// (and is therefore itself ignored, per the test above).
    #[test]
    fn carve_title_bar_leading_padding_alone_still_carves_with_a_zero_height_inset() {
        let tb = Rect::new(0.0, 0.0, 800.0, 30.0);
        let inset = Rect::new(0.0, 0.0, 70.0, 0.0);
        let carved = carve_title_bar_leading(tb, inset, 12.0);
        assert_eq!(carved, Rect::new(12.0, 0.0, 788.0, 30.0));
    }
}
