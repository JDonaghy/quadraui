//! [`StyleOverride`] and [`StyleSets`] — a scoped, mergeable subset of
//! [`crate::Theme`]'s colour tokens and [`crate::Style`]'s metric tokens
//! that a consumer applies over whichever theme/style are already in
//! effect for one subtree, plus a named-class registry (`primary`/
//! `secondary`/`danger`/`subtle` built in) that resolves to the same
//! override shape.
//!
//! Every field left unset (the default, [`StyleOverride::is_empty`])
//! falls through to whatever the base theme/style already carried, so an
//! override only ever narrows what it names — it never resets a field it
//! doesn't mention. [`StyleOverride::apply_theme`]/[`StyleOverride::apply_style`]
//! fold an override onto a live [`crate::Theme`]/[`crate::Style`] value;
//! [`StyleOverride::merged_over`] folds one override onto another
//! (narrower over wider); [`StyleOverride::resolve`] picks whichever of
//! `hover`/`pressed`/`focus` currently applies and folds that branch over
//! the override's own base tokens.
//!
//! This module only computes values — it has no opinion on *when* an
//! override applies, and nothing here reads live pointer/focus state on
//! its own. A caller that wants to vary a subtree's theme/style brackets
//! its own paint call with [`StyleOverride::apply_theme`]/
//! [`StyleOverride::apply_style`] the same way [`crate::Backend::set_theme`]'s
//! own doc already documents for "vary the theme per-pane", and decides
//! for itself which of `is_hovered`/`is_pressed`/`is_focused` to pass to
//! [`StyleOverride::resolve`] — for an app built directly on this crate,
//! that is [`crate::interaction::InteractionState`]'s own
//! `is_hovered`/`is_pressed` plus a focus-ring signal; a binding that
//! decodes its own wire format (for example `quadraui-binding-core`'s
//! `"style"`/`"class"` keys) derives the same three booleans from its own
//! hit-test/focus tracking.
//!
//! # Token mapping
//!
//! Beyond the handful of semantic aliases below, every other
//! [`crate::Theme`] colour field and every [`crate::Style`] metric field
//! is overridable too, under the same name the struct it comes from
//! already uses (`tab_bar_bg`, `selected_bg`, `row_height`,
//! `scrollbar_width`, …) — [`style_override_tokens!`] is the single
//! source of truth this struct and its impls expand from. Adding a field
//! to `Theme`/`Style` and wiring it up here is one appended line to that
//! one table, not a hand-sync across several call sites.
//!
//! | Field | Resolved onto | Typical use |
//! |---|---|---|
//! | `bg` | [`crate::Theme::background`] | plain container areas; an `Icon`-variant `Button`; a non-bordered list/tree |
//! | `fg` | [`crate::Theme::foreground`] | generic chrome text |
//! | `border` | [`crate::Theme::border_fg`] | bordered-surface border glyphs |
//! | `accent` | [`crate::Theme::accent_fg`] | focus/active-state accents |
//! | `surface_bg` | [`crate::Theme::surface_bg`] | a `Secondary`/`Danger`/`Warning`/disabled `Button`, a bordered list, dialog/toast/overlay chrome |
//! | `accent_bg` | [`crate::Theme::accent_bg`] | a `Primary` `Button`'s solid fill, an active progress/switch fill |
//! | `padding` | [`crate::Style::padding`] | inner inset shared by most bordered/overlay primitives |
//! | `corner_radius` | [`crate::Style::corner_radius`] | rounded-rect radius shared by every rounded overlay |
//! | `border_width` | [`crate::Style::border_width`] | border stroke width on a pixel backend (no-op on TUI) |
//!
//! A generic `bg` override does not necessarily change every filled
//! surface's fill: which of `surface_bg`/`accent_bg` a given primitive's
//! own painter reads depends on that primitive (a `Button`'s `Primary`
//! variant reads `accent_bg`, every other variant reads `surface_bg`,
//! neither ever reads `background`) — see the table above for which
//! token a given surface actually paints with before assuming `bg` alone
//! covers it.
//!
//! # Font and interaction-state tokens
//!
//! [`StyleOverride::font_family`]/[`StyleOverride::font_size`]/
//! [`StyleOverride::font_weight`] and [`StyleOverride::hover`]/
//! [`StyleOverride::pressed`]/[`StyleOverride::focus`] are **not**
//! generated from [`style_override_tokens!`]'s table — unlike every
//! other field, none of them maps onto an existing `Theme`/`Style`
//! field, so [`StyleOverride::apply_theme`]/[`StyleOverride::apply_style`]
//! never touch them. They are read straight off a resolved override
//! instead: a paint path calls [`StyleOverride::resolve`] to fold the
//! matching state branch over the base tokens, then either reads
//! `font_family`/`font_size`/`font_weight` off the result directly or
//! builds a [`crate::paint_surface::TextFont`] from it with
//! [`StyleOverride::text_font`] to pass to
//! [`crate::paint_surface::PaintSurface::surface_draw_text_run_font`]/
//! [`crate::paint_surface::PaintSurface::surface_measure_text_font`].
//!
//! A widget reaches the resolved override itself through
//! [`crate::primitive::PaintEnv::style_override`] (paint time) and
//! [`crate::primitive::LayoutCtx::style_override`] (layout time, so a
//! `font_size` override widens the row the same way in both). Both are
//! attached automatically: [`push_ambient_style_override`] pushes a node's
//! override onto a per-thread stack (merged over whatever scope is
//! already active, narrowest wins), and
//! [`crate::backend::DrawsPrimitives::draw_primitive`]/`draw_dyn`/
//! `layout_primitive` read [`ambient_style_override`] and attach its
//! result to the `PaintEnv`/`LayoutCtx` they build for every node painted
//! or laid out inside that scope — the caller that owns the node
//! (`quadraui-binding-core`'s wire-decoded `"style"`/`"class"` keys, for
//! an app built on this crate directly via [`with_scoped_style`]) only
//! has to bracket the subtree's paint with
//! [`push_ambient_style_override`]/[`pop_ambient_style_override`] (or
//! [`with_scoped_style`], which does both plus the `Theme`/`Style`
//! bracket); it never attaches the override to a `PaintEnv`/`LayoutCtx`
//! by hand. A widget that never reads either accessor paints and sizes
//! exactly as if no override existed.
//!
//! **TUI's story for these three is narrower than every other token.**
//! A terminal cell grid has exactly one font at one size: `font_weight:
//! bold` paints bold cells (the same `CellStyle::bold`/`StyledSpan::bold`
//! flag every other bold text already paints with), and `font_size`/
//! `font_family` are silently ignored — there is no terminal escape this
//! crate's TUI backend emits for either.
//!
//! # Built-in style sets
//!
//! [`StyleSets::new`] starts with four sets, each derived from the live
//! [`crate::Theme`] rather than from literal colours, so a built-in
//! tracks whatever palette a consumer's own `set_theme` call installed:
//!
//! | Name | Tokens | Intent |
//! |---|---|---|
//! | `primary` | `accent_bg`/`surface_bg` = [`crate::Theme::accent_bg`], `accent` = [`crate::Theme::accent_fg`] | a `Primary`-variant `Button`'s own resting fill, extended to every filled surface in the subtree |
//! | `secondary` | `accent_bg`/`surface_bg` = [`crate::Theme::surface_bg`], `fg` = [`crate::Theme::surface_fg`] | a `Secondary`-variant `Button`'s own resting fill |
//! | `danger` | `accent_bg`/`surface_bg` = [`crate::Theme::button_danger_bg`], `border`/`accent` = [`crate::Theme::error_fg`] | a `Danger`-variant `Button`'s own resting fill |
//! | `subtle` | `fg`/`border` = [`crate::Theme::muted_fg`], `accent_bg`/`surface_bg` = [`crate::Theme::background`] | de-emphasised chrome: muted text, no raised surface |
//!
//! [`StyleSets::define`] replaces a built-in under the same name, so a
//! consumer that wants its own `primary` simply defines one.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::{Backend, CellOverflow, Color, Style, TextTransform, Theme};

/// Lists every colour field (`$struct_field => $theme_field`, same
/// identifier on both sides except the semantic aliases this module's
/// own doc table calls out), every `Theme` float field, and every metric
/// field (`$field: $ty => $setter => $decode`, `$setter` being the
/// [`crate::Style`] `with_*` builder [`StyleOverride::apply_style`] calls
/// and `$decode` a value-reader identifier a wire-decoding callback uses)
/// exactly once, then hands that table to a callback macro.
/// [`define_style_override`] below is this module's own callback;
/// `quadraui-binding-core`'s wire-decode layer supplies a second callback
/// that builds its own JSON decode from the identical table, so a token a
/// decode accepts and a token this struct carries can never drift apart.
#[macro_export]
macro_rules! style_override_tokens {
    ($callback:ident $(, $extra:tt)*) => {
        $callback! {
            $($extra)*
            colors: [
                bg => background,
                fg => foreground,
                border => border_fg,
                accent => accent_fg,
                surface_bg => surface_bg,
                accent_bg => accent_bg,
                tab_bar_bg => tab_bar_bg,
                tab_active_bg => tab_active_bg,
                tab_active_fg => tab_active_fg,
                tab_inactive_fg => tab_inactive_fg,
                tab_preview_active_fg => tab_preview_active_fg,
                tab_preview_inactive_fg => tab_preview_inactive_fg,
                separator => separator,
                surface_fg => surface_fg,
                selected_bg => selected_bg,
                inactive_selected_bg => inactive_selected_bg,
                title_fg => title_fg,
                header_bg => header_bg,
                header_fg => header_fg,
                muted_fg => muted_fg,
                error_fg => error_fg,
                warning_fg => warning_fg,
                query_fg => query_fg,
                match_fg => match_fg,
                hover_bg => hover_bg,
                hover_fg => hover_fg,
                hover_border => hover_border,
                input_bg => input_bg,
                inactive_fg => inactive_fg,
                selection_bg => selection_bg,
                link_fg => link_fg,
                completion_bg => completion_bg,
                completion_fg => completion_fg,
                completion_border => completion_border,
                completion_selected_bg => completion_selected_bg,
                scrollbar_track => scrollbar_track,
                scrollbar_thumb => scrollbar_thumb,
                editor_active_background => editor_active_background,
                cursorline_bg => cursorline_bg,
                dap_stopped_bg => dap_stopped_bg,
                colorcolumn_bg => colorcolumn_bg,
                diff_added_bg => diff_added_bg,
                diff_removed_bg => diff_removed_bg,
                diff_changed_bg => diff_changed_bg,
                diff_padding_bg => diff_padding_bg,
                line_number_fg => line_number_fg,
                line_number_active_fg => line_number_active_fg,
                diagnostic_error => diagnostic_error,
                diagnostic_warning => diagnostic_warning,
                diagnostic_info => diagnostic_info,
                diagnostic_hint => diagnostic_hint,
                git_added => git_added,
                git_modified => git_modified,
                git_deleted => git_deleted,
                lightbulb => lightbulb,
                spell_error => spell_error,
                cursor => cursor,
                selection => selection,
                yank_highlight_bg => yank_highlight_bg,
                bracket_match_bg => bracket_match_bg,
                indent_guide_fg => indent_guide_fg,
                indent_guide_active_fg => indent_guide_active_fg,
                annotation_fg => annotation_fg,
                ghost_text_fg => ghost_text_fg,
                command_line_bg => command_line_bg,
                command_line_fg => command_line_fg,
                board_selected_card_bg => board_selected_card_bg,
                board_col_header_bg => board_col_header_bg,
                badge_running => badge_running,
                badge_passed => badge_passed,
                badge_warning => badge_warning,
                badge_blocked => badge_blocked,
                card_hint_bg => card_hint_bg,
                card_hint_fg => card_hint_fg,
            ],
            theme_floats: [
                cursor_normal_alpha => cursor_normal_alpha,
                selection_alpha => selection_alpha,
                yank_highlight_alpha => yank_highlight_alpha,
            ],
            metrics: [
                padding: f32 => with_padding => opt_f32,
                corner_radius: f32 => with_corner_radius => opt_f32,
                border_width: f32 => with_border_width => opt_f32,
                focus_ring_width: f32 => with_focus_ring_width => opt_f32,
                button_radius: f32 => with_button_radius => opt_f32,
                shadow_elevation: u8 => with_shadow_elevation => opt_u8,
                control_height: f32 => with_control_height => opt_f32,
                backdrop_opacity: f32 => with_backdrop_opacity => opt_f32,
                tab_height: f32 => with_tab_height => opt_f32,
                status_bar_height: f32 => with_status_bar_height => opt_f32,
                activity_bar_width: f32 => with_activity_bar_width => opt_f32,
                row_height: f32 => with_row_height => opt_f32,
                toolbar_height: f32 => with_toolbar_height => opt_f32,
                scrollbar_width: f32 => with_scrollbar_width => opt_f32,
                row_padding_x: f32 => with_row_padding_x => opt_f32,
                tab_padding_x: f32 => with_tab_padding_x => opt_f32,
                tooltip_delay_ms: u64 => with_tooltip_delay_ms => opt_u64,
                tooltip_auto_dismiss_ms: u64 => with_tooltip_auto_dismiss_ms => opt_u64,
                status_bar_cell_gap: f32 => with_status_bar_cell_gap => opt_f32,
                status_bar_cell_overflow: CellOverflow
                    => with_status_bar_cell_overflow => opt_cell_overflow,
                list_cell_overflow: CellOverflow
                    => with_list_cell_overflow => opt_cell_overflow,
                text_transform: TextTransform
                    => with_text_transform => opt_text_transform,
            ],
        }
    };
}

/// A per-node font-weight override — mirrors the one weight distinction
/// every pixel backend's native font API already exposes through a
/// plain bold flag (e.g. `measure_text_styled(text, bold)`), rather than
/// modelling the full CSS `100`–`900` numeric scale no backend resolves
/// today. A future backend that wants finer weights grows this enum
/// additively; nothing here forecloses that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontWeight {
    Normal,
    Bold,
}

/// [`style_override_tokens!`]'s callback for [`StyleOverride`] itself:
/// the struct (one `Option<Color>` field per colour token, one
/// `Option<$ty>` per metric token) plus every impl this module's own
/// callers need — [`StyleOverride::is_empty`], [`StyleOverride::apply_theme`],
/// [`StyleOverride::apply_style`] and [`StyleOverride::merged_over`].
macro_rules! define_style_override {
    (
        colors: [ $( $cfield:ident => $tfield:ident ),* $(,)? ],
        theme_floats: [ $( $ffield:ident => $tffield:ident ),* $(,)? ],
        metrics: [ $( $mfield:ident : $mty:ty => $setter:ident => $decode:ident ),* $(,)? ],
    ) => {
        /// A scoped subset of [`crate::Theme`]'s colour tokens and
        /// [`crate::Style`]'s metric tokens that a consumer may override
        /// for one subtree — merged onto whichever theme/style were
        /// already in effect above it. See this module's own doc comment
        /// for the full token list, the token-mapping table for the
        /// semantic aliases, and [`FontWeight`]/[`Self::hover`] for the
        /// fields this table doesn't cover.
        ///
        /// `font_family` being an owned `String` (rather than
        /// `Option<Color>`/`Option<f32>`'s plain-data shapes) is why this
        /// struct is `Clone`, not `Copy`, unlike most small token
        /// structs in this crate — [`StyleSets::get`] clones a boxed
        /// `Defined` entry instead of copying it out.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct StyleOverride {
            $(pub $cfield: Option<Color>,)*
            $(pub $ffield: Option<f32>,)*
            $(pub $mfield: Option<$mty>,)*
            /// Per-node font family override (e.g. `"Fira Code"`) — see
            /// this struct's own "Font and interaction-state tokens"
            /// doc for why it isn't merged by [`Self::apply_theme`]/
            /// [`Self::apply_style`].
            pub font_family: Option<String>,
            /// Per-node font size override, in surface-native pixels.
            pub font_size: Option<f32>,
            /// Per-node font weight override.
            pub font_weight: Option<FontWeight>,
            /// Override applied when the subtree is hovered, merged over
            /// this override's own base tokens by [`Self::resolve`].
            /// Boxed for the same reason a `StyleSets` entry is — inlining
            /// a full [`StyleOverride`] three times over would make this
            /// the dominant size of every value that embeds one.
            pub hover: Option<Box<StyleOverride>>,
            /// Override applied when the subtree is pressed. See
            /// [`Self::hover`].
            pub pressed: Option<Box<StyleOverride>>,
            /// Override applied when the subtree has keyboard focus. See
            /// [`Self::hover`].
            pub focus: Option<Box<StyleOverride>>,
        }

        impl StyleOverride {
            /// `true` when every field is `None` — an override that
            /// changes nothing, equivalent to no override at all.
            pub fn is_empty(&self) -> bool {
                *self == Self::default()
            }

            /// A builder starting point, equivalent to [`StyleOverride::default`]
            /// (every token unset). Chain the per-token setters below —
            /// generated one-for-one from [`style_override_tokens!`]'s own
            /// table, under the same name this struct's module doc lists for
            /// each token (`bg`, `padding`, …) — plus
            /// [`Self::font_family`]/[`Self::font_size`]/[`Self::font_weight`]/
            /// [`Self::hover`]/[`Self::pressed`]/[`Self::focus`] below, as a
            /// fluent alternative to a struct literal with
            /// `..StyleOverride::default()`:
            ///
            /// ```
            /// use quadraui::{Color, StyleOverride};
            ///
            /// let over = StyleOverride::new()
            ///     .bg(Color::rgb(10, 20, 30))
            ///     .padding(8.0)
            ///     .hover(|h| h.border(Color::rgb(90, 90, 90)));
            ///
            /// assert_eq!(over.bg, Some(Color::rgb(10, 20, 30)));
            /// assert_eq!(over.padding, Some(8.0));
            /// assert_eq!(
            ///     over.hover.as_deref().and_then(|h| h.border),
            ///     Some(Color::rgb(90, 90, 90)),
            /// );
            /// ```
            pub fn new() -> Self {
                Self::default()
            }

            $(
                #[doc = concat!(
                    "Builder setter for the `", stringify!($cfield),
                    "` token — see this struct's own module doc for which ",
                    "[`Theme`] field it resolves onto."
                )]
                pub fn $cfield(mut self, value: Color) -> Self {
                    self.$cfield = Some(value);
                    self
                }
            )*

            $(
                #[doc = concat!(
                    "Builder setter for the `", stringify!($ffield),
                    "` token — see this struct's own module doc for which ",
                    "[`Theme`] field it resolves onto."
                )]
                pub fn $ffield(mut self, value: f32) -> Self {
                    self.$ffield = Some(value);
                    self
                }
            )*

            $(
                #[doc = concat!(
                    "Builder setter for the `", stringify!($mfield),
                    "` token — see this struct's own module doc for which ",
                    "[`Style`] field it resolves onto."
                )]
                pub fn $mfield(mut self, value: $mty) -> Self {
                    self.$mfield = Some(value);
                    self
                }
            )*

            /// Builder setter for [`Self::font_family`].
            pub fn font_family(mut self, value: impl Into<String>) -> Self {
                self.font_family = Some(value.into());
                self
            }

            /// Builder setter for [`Self::font_size`].
            pub fn font_size(mut self, value: f32) -> Self {
                self.font_size = Some(value);
                self
            }

            /// Builder setter for [`Self::font_weight`].
            pub fn font_weight(mut self, value: FontWeight) -> Self {
                self.font_weight = Some(value);
                self
            }

            /// This override's `font_family`/`font_size`/`font_weight`
            /// as a [`crate::paint_surface::TextFont`] — the shape
            /// [`crate::paint_surface::PaintSurface::surface_draw_text_run_font`]/
            /// [`crate::paint_surface::PaintSurface::surface_measure_text_font`]
            /// take. Call [`Self::resolve`] first (folding whichever of
            /// `hover`/`pressed`/`focus` currently applies over this
            /// override's own base tokens), then this method on the
            /// result — the same two-step this struct's own module doc
            /// describes under "Font and interaction-state tokens".
            pub fn text_font(&self) -> crate::paint_surface::TextFont {
                crate::paint_surface::TextFont {
                    family: self.font_family.clone(),
                    size: self.font_size,
                    weight: self.font_weight,
                }
            }

            /// Builder setter for [`Self::hover`]: `build` receives a fresh
            /// [`StyleOverride::default`] (the same starting point
            /// [`Self::new`] gives) and returns the branch to box and store —
            /// the builder equivalent of
            /// `hover: Some(Box::new(StyleOverride { .. }))`.
            pub fn hover(mut self, build: impl FnOnce(StyleOverride) -> StyleOverride) -> Self {
                self.hover = Some(Box::new(build(StyleOverride::default())));
                self
            }

            /// Builder setter for [`Self::pressed`]. See [`Self::hover`].
            pub fn pressed(mut self, build: impl FnOnce(StyleOverride) -> StyleOverride) -> Self {
                self.pressed = Some(Box::new(build(StyleOverride::default())));
                self
            }

            /// Builder setter for [`Self::focus`]. See [`Self::hover`].
            pub fn focus(mut self, build: impl FnOnce(StyleOverride) -> StyleOverride) -> Self {
                self.focus = Some(Box::new(build(StyleOverride::default())));
                self
            }

            /// Applies this override onto `theme`, leaving every field
            /// this override didn't name unchanged. Every [`Theme`] field
            /// is named by either the colour or `theme_floats` group, so
            /// this struct literal is already exhaustive and needs no
            /// `..theme` base.
            pub fn apply_theme(&self, theme: Theme) -> Theme {
                Theme {
                    $($tfield: self.$cfield.unwrap_or(theme.$tfield),)*
                    $($tffield: self.$ffield.unwrap_or(theme.$tffield),)*
                }
            }

            /// [`Self::apply_theme`]'s [`crate::Style`] counterpart.
            /// `Style` is `#[non_exhaustive]`, so this goes through its
            /// own `with_*` builder methods rather than struct-update
            /// syntax.
            pub fn apply_style(&self, style: Style) -> Style {
                let mut style = style;
                $(
                    if let Some(v) = self.$mfield {
                        style = style.$setter(v);
                    }
                )*
                style
            }

            /// Merges `self` *over* `base`: every token `self` names
            /// wins, every token it leaves `None` falls through to
            /// whatever `base` named (or stays `None` if neither did).
            ///
            /// `hover`/`pressed`/`focus` merge recursively: when both
            /// `self` and `base` name the same state branch, that
            /// branch's own tokens merge the same way (`self`'s branch
            /// over `base`'s), rather than one branch replacing the
            /// other wholesale — so a named set's `hover` tokens and a
            /// subtree's own inline override's `hover` tokens combine
            /// instead of the inline one silently discarding the set's.
            pub fn merged_over(&self, base: StyleOverride) -> StyleOverride {
                StyleOverride {
                    $($cfield: self.$cfield.or(base.$cfield),)*
                    $($ffield: self.$ffield.or(base.$ffield),)*
                    $($mfield: self.$mfield.or(base.$mfield),)*
                    font_family: self.font_family.clone().or(base.font_family),
                    font_size: self.font_size.or(base.font_size),
                    font_weight: self.font_weight.or(base.font_weight),
                    hover: merge_state_branch(self.hover.as_deref(), base.hover.as_deref()),
                    pressed: merge_state_branch(self.pressed.as_deref(), base.pressed.as_deref()),
                    focus: merge_state_branch(self.focus.as_deref(), base.focus.as_deref()),
                }
            }

            /// Resolves this override for the subtree's current
            /// `is_hovered`/`is_pressed`/`is_focused` signals: picks the
            /// matching state-variant branch and merges it *over* `self`'s
            /// own base tokens via [`Self::merged_over`], so a state
            /// branch only ever narrows what it names — a token the
            /// branch leaves unset still falls through to the base
            /// override, exactly like a nested set/inline merge.
            ///
            /// `is_pressed` takes precedence over `is_hovered`, which
            /// takes precedence over `is_focused`, when more than one is
            /// `true` at once — a subtree that is both hovered and
            /// pressed (ordinary mouse-down-while-hovering) reads as
            /// pressed, matching every `Button`-family primitive's own
            /// resting/hover/pressed precedence. Precedence falls through
            /// to the next-highest active state when a higher-ranked one
            /// has no branch of its own set: an override that only
            /// defines `hover` keeps its hover tint once the pointer goes
            /// down, rather than losing it the instant `pressed` (unset)
            /// would otherwise take over. All three `false` returns `self`
            /// unchanged.
            ///
            /// The returned override still carries its own
            /// `hover`/`pressed`/`focus` fields (unlike `font_family`/
            /// `font_size`/`font_weight` and every colour/metric token,
            /// which the chosen branch already folded in) — calling this
            /// method again on the result for a *different* state layers
            /// that state's branch on top of whichever one already got
            /// applied, rather than resolving fresh against the original
            /// base. Call this once per subtree per frame, on the
            /// not-yet-resolved override, not on a previous call's result.
            ///
            /// No call site in this crate or in `quadraui-binding-core`
            /// currently calls this against a live hover/press/focus
            /// signal — treat its current unit-tested behaviour as the
            /// contract this method documents, not as evidence it is
            /// already wired to a real paint path; a caller that wants to
            /// drive it from live interaction state should confirm its
            /// own wiring reaches [`crate::interaction::InteractionState`]
            /// (or the binding's own tracker) rather than assuming an
            /// existing call site already does.
            pub fn resolve(&self, is_hovered: bool, is_pressed: bool, is_focused: bool) -> StyleOverride {
                let resolved = self.clone();
                if is_pressed {
                    if let Some(over) = self.pressed.as_deref() {
                        return over.merged_over(resolved);
                    }
                }
                if is_hovered {
                    if let Some(over) = self.hover.as_deref() {
                        return over.merged_over(resolved);
                    }
                }
                if is_focused {
                    if let Some(over) = self.focus.as_deref() {
                        return over.merged_over(resolved);
                    }
                }
                resolved
            }
        }
    };
}
style_override_tokens!(define_style_override);

/// [`StyleOverride::merged_over`]'s helper for one `hover`/`pressed`/
/// `focus` branch: merges `over` onto `under` when both are set, keeps
/// whichever one is set when only one is, and stays `None` when neither
/// is — the same "narrow, never reset" merge [`StyleOverride::merged_over`]
/// itself documents, applied one level down.
fn merge_state_branch(
    over: Option<&StyleOverride>,
    under: Option<&StyleOverride>,
) -> Option<Box<StyleOverride>> {
    match (over, under) {
        (Some(o), Some(u)) => Some(Box::new(o.merged_over(u.clone()))),
        (Some(o), None) => Some(Box::new(o.clone())),
        (None, Some(u)) => Some(Box::new(u.clone())),
        (None, None) => None,
    }
}

/// One [`BUILTIN_STYLE_SETS`] entry: a name paired with the `Theme`-deriving
/// function it resolves through.
type BuiltinStyleSet = (&'static str, fn(&Theme) -> StyleOverride);

/// Each built-in style-set name paired with the `Theme`-deriving function
/// [`StyleSets::new`] registers it under — the one source both `new()`
/// and [`BUILTIN_STYLE_SET_NAMES`] read from, so a future fifth built-in
/// (or a renamed one) can't update one and forget the other.
const BUILTIN_STYLE_SETS: [BuiltinStyleSet; 4] = [
    ("primary", builtin_primary),
    ("secondary", builtin_secondary),
    ("danger", builtin_danger),
    ("subtle", builtin_subtle),
];

/// The names [`BUILTIN_STYLE_SETS`] registers, in that table's own order —
/// **not** the sorted order [`StyleSets::names`] reports them in. Each
/// maps onto existing `Theme` tokens (and, through them, onto an existing
/// `ButtonVariant`'s own resting fill) rather than onto fixed literal
/// colours, so a built-in set follows a consumer's own `set_theme`
/// palette — see [`StyleSets`]'s own module-doc table.
pub const BUILTIN_STYLE_SET_NAMES: [&str; 4] = [
    BUILTIN_STYLE_SETS[0].0,
    BUILTIN_STYLE_SETS[1].0,
    BUILTIN_STYLE_SETS[2].0,
    BUILTIN_STYLE_SETS[3].0,
];

/// How one named style set produces the [`StyleOverride`] a reference to
/// it resolves to. `Defined` boxes its payload for the same size reason
/// [`StyleOverride::hover`] does — [`StyleSets::get`] reads the boxed
/// value back out with a clone (`StyleOverride` is `Clone`, not `Copy` —
/// see its own doc comment for why).
#[derive(Clone)]
enum StyleSetDef {
    /// A set a consumer defined through [`StyleSets::define`]: fixed
    /// tokens, independent of the active [`Theme`].
    Defined(Box<StyleOverride>),
    /// One of [`BUILTIN_STYLE_SET_NAMES`], derived from whichever `Theme`
    /// is active when it resolves.
    Builtin(fn(&Theme) -> StyleOverride),
}

/// The named style sets a subtree's class reference resolves against —
/// an app-owned registry a consumer builds once (its own `StyleSets`
/// value, not a process-wide global — mirrors how this crate already
/// threads other per-call state explicitly rather than through a static)
/// and defines named overrides on, so a look the consumer wants to apply
/// to many subtrees is stated once rather than repeated inline on every
/// one that wants it. See this module's own doc comment for the four
/// built-in sets [`Self::new`] starts with.
///
/// # Precedence
///
/// [`Self::resolve`] merges the named sets left to right (a later name in
/// the list wins a token an earlier one also named). A consumer that also
/// supports an inline, one-off override on top of a class reference
/// should merge that inline override over [`Self::resolve`]'s result, so
/// inline always wins — the same precedence a CSS `style=` attribute has
/// over a `class=` rule. A name this registry has never heard of
/// contributes nothing and is not an error.
///
/// # Which theme a built-in resolves against
///
/// A built-in resolves against whichever [`Theme`] is passed to
/// [`Self::resolve`]/[`Self::get`] at the point of the call. A consumer
/// that narrows `surface_bg` for one subtree's own override does not
/// thereby change what a descendant's `{"class": "secondary"}` (or
/// equivalent) resolves to unless it also passes the narrowed theme in.
#[derive(Clone)]
pub struct StyleSets {
    sets: HashMap<String, StyleSetDef>,
}

impl Default for StyleSets {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleSets {
    /// A registry holding exactly the [`BUILTIN_STYLE_SETS`] sets.
    pub fn new() -> Self {
        let mut sets: HashMap<String, StyleSetDef> = HashMap::new();
        for (name, derive) in BUILTIN_STYLE_SETS {
            sets.insert(name.to_owned(), StyleSetDef::Builtin(derive));
        }
        Self { sets }
    }

    /// Registers `overrides` under `name`, replacing whatever set (built-in
    /// or previously defined) that name already held. Redefining a name
    /// takes effect on the next resolve: nothing caches a resolved
    /// override, so every class reference re-resolves through this
    /// registry.
    pub fn define(&mut self, name: impl Into<String>, overrides: StyleOverride) {
        self.sets
            .insert(name.into(), StyleSetDef::Defined(Box::new(overrides)));
    }

    /// Every registered set name, sorted so a caller enumerating them gets
    /// a stable order out of the underlying [`HashMap`].
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.sets.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// One set's own [`StyleOverride`], resolved against `theme` if it is a
    /// built-in. `None` for a name this registry has never heard of.
    pub fn get(&self, name: &str, theme: &Theme) -> Option<StyleOverride> {
        self.sets.get(name).map(|def| match def {
            StyleSetDef::Defined(overrides) => (**overrides).clone(),
            StyleSetDef::Builtin(derive) => derive(theme),
        })
    }

    /// Merges every set `names` refers to into one [`StyleOverride`], left
    /// to right — a later name wins any token an earlier one also named.
    /// A name this registry doesn't hold contributes nothing (see this
    /// type's own doc for why that is not an error).
    pub fn resolve(&self, names: &[String], theme: &Theme) -> StyleOverride {
        let mut merged = StyleOverride::default();
        for name in names {
            if let Some(overrides) = self.get(name, theme) {
                merged = overrides.merged_over(merged);
            }
        }
        merged
    }
}

/// The `primary` built-in — see this module's own doc table.
fn builtin_primary(theme: &Theme) -> StyleOverride {
    StyleOverride {
        accent_bg: Some(theme.accent_bg),
        surface_bg: Some(theme.accent_bg),
        accent: Some(theme.accent_fg),
        ..StyleOverride::default()
    }
}

/// The `secondary` built-in — see this module's own doc table.
fn builtin_secondary(theme: &Theme) -> StyleOverride {
    StyleOverride {
        accent_bg: Some(theme.surface_bg),
        surface_bg: Some(theme.surface_bg),
        fg: Some(theme.surface_fg),
        ..StyleOverride::default()
    }
}

/// The `danger` built-in — see this module's own doc table.
fn builtin_danger(theme: &Theme) -> StyleOverride {
    let fill = theme.button_danger_bg();
    StyleOverride {
        accent_bg: Some(fill),
        surface_bg: Some(fill),
        border: Some(theme.error_fg),
        accent: Some(theme.error_fg),
        ..StyleOverride::default()
    }
}

/// The `subtle` built-in — see this module's own doc table.
fn builtin_subtle(theme: &Theme) -> StyleOverride {
    StyleOverride {
        fg: Some(theme.muted_fg),
        border: Some(theme.muted_fg),
        accent_bg: Some(theme.background),
        surface_bg: Some(theme.background),
        ..StyleOverride::default()
    }
}

thread_local! {
    /// The ambient style-override stack: one already-merged
    /// [`StyleOverride`] per nested scope currently in effect, narrowest
    /// (most recently pushed) last. A `thread_local!` for the same reason
    /// [`crate::widget_state`]'s own per-thread store is one — implicit
    /// state a paint/layout call reads back without it being threaded
    /// through every call by hand.
    static AMBIENT_STYLE_OVERRIDE: RefCell<Vec<StyleOverride>> =
        const { RefCell::new(Vec::new()) };
}

/// Pushes `style` onto the ambient style-override stack, merged over
/// whatever scope is already active via [`StyleOverride::merged_over`] —
/// a nested override narrows the outer one (a token it doesn't name
/// falls through to the outer scope's value), it never replaces it
/// wholesale. [`crate::backend::DrawsPrimitives::draw_primitive`]/
/// `draw_dyn`/`layout_primitive` read the top of this stack
/// ([`ambient_style_override`]) and attach it to the `PaintEnv`/
/// `LayoutCtx` they build, so every node painted or laid out anywhere
/// inside the pushed scope sees the override with no further plumbing.
///
/// Pop with [`pop_ambient_style_override`] once that scope's paint/layout
/// is done, in LIFO order — [`with_scoped_style`] does both around its
/// own `Theme`/`Style` bracket, and is the usual way to call this.
pub fn push_ambient_style_override(style: &StyleOverride) {
    AMBIENT_STYLE_OVERRIDE.with(|stack| {
        let mut stack = stack.borrow_mut();
        let merged = match stack.last() {
            Some(outer) => style.clone().merged_over(outer.clone()),
            None => style.clone(),
        };
        stack.push(merged);
    });
}

/// Pops the ambient style-override stack — see
/// [`push_ambient_style_override`]. A no-op if the stack is already
/// empty, matching [`pop_scoped_style`]'s own "restore only what was
/// pushed" contract.
pub fn pop_ambient_style_override() {
    AMBIENT_STYLE_OVERRIDE.with(|stack| {
        stack.borrow_mut().pop();
    });
}

/// The currently active, already-merged ambient style override, or
/// `None` when no scope has pushed one — what
/// [`crate::backend::DrawsPrimitives::draw_primitive`]/`draw_dyn`/
/// `layout_primitive` attach to the `PaintEnv`/`LayoutCtx` they build for
/// the node about to paint or lay out.
pub fn ambient_style_override() -> Option<StyleOverride> {
    AMBIENT_STYLE_OVERRIDE.with(|stack| stack.borrow().last().cloned())
}

/// What [`push_scoped_style`] actually changed on `backend`, so
/// [`pop_scoped_style`] restores only that — never a blind
/// `set_theme`/`set_style` back to the caller's own values, which would
/// cost a backend like GTK's (`Backend::set_theme` there also reloads a
/// CSS provider string and flips `gtk-application-prefer-dark-theme`) a
/// second unnecessary reload even when `style` only ever touched the
/// other domain.
struct ScopedStylePush {
    parent_theme: Option<Theme>,
    parent_style: Option<Style>,
}

/// Applies `style` onto `backend`'s current theme/style, merged via
/// [`StyleOverride::apply_theme`]/[`StyleOverride::apply_style`],
/// skipping the [`Backend::set_theme`]/[`Backend::set_style`] call
/// entirely when the derived value already equals what's active — both
/// [`Theme`] and [`Style`] implement `PartialEq`, so an override that
/// only names one domain's tokens never touches the other domain's
/// backend call, and an override whose named tokens already match the
/// parent's own values touches neither. Returns what (if anything) was
/// actually pushed, for [`pop_scoped_style`] to restore.
///
/// Built the same way `quadraui-binding-core`'s own
/// `push_styled_override`/`pop_styled_override` (`src/render.rs`)
/// already apply a wire-decoded override onto a backend — this is that
/// same mechanism's Rust-native counterpart, over a [`StyleOverride`]
/// a caller resolved directly rather than decoded from JSON.
///
/// Also pushes `style` onto the ambient style-override stack via
/// [`push_ambient_style_override`], unconditionally — unlike the
/// `Theme`/`Style` push below, the font tokens this carries have no
/// "already equal, skip it" shortcut, and every nested scope has to
/// stay on the stack for [`StyleOverride::merged_over`]'s narrowing to
/// stay correct regardless of whether this call's own `Theme`/`Style`
/// changed anything.
fn push_scoped_style(backend: &mut dyn Backend, style: &StyleOverride) -> ScopedStylePush {
    push_ambient_style_override(style);
    let current_theme = backend.theme();
    let derived_theme = style.apply_theme(current_theme);
    let parent_theme = if derived_theme != current_theme {
        backend.set_theme(derived_theme);
        Some(current_theme)
    } else {
        None
    };
    let current_style = backend.style();
    let derived_style = style.apply_style(current_style);
    let parent_style = if derived_style != current_style {
        backend.set_style(derived_style);
        Some(current_style)
    } else {
        None
    };
    ScopedStylePush {
        parent_theme,
        parent_style,
    }
}

/// Restores whatever [`push_scoped_style`] actually changed — a no-op
/// for whichever domain (or both) that push skipped — and pops the
/// ambient style-override stack [`push_scoped_style`] unconditionally
/// pushed onto.
fn pop_scoped_style(backend: &mut dyn Backend, push: ScopedStylePush) {
    if let Some(theme) = push.parent_theme {
        backend.set_theme(theme);
    }
    if let Some(style) = push.parent_style {
        backend.set_style(style);
    }
    pop_ambient_style_override();
}

/// Paints through `paint` with `style` applied over whichever
/// [`Theme`]/[`Style`] `backend` already carries, restoring exactly what
/// changed once `paint` returns — the Rust-native host helper this
/// module's own doc comment describes: wrap a
/// [`crate::backend::DrawsPrimitives::draw_dyn`] (or
/// [`crate::backend::DrawsPrimitives::layout_primitive`]) call in this
/// function instead of hand-calling [`Backend::set_theme`]/
/// [`Backend::set_style`] and restoring them yourself.
///
/// Adds no [`Backend`] method and no [`crate::primitive::Primitive`]/
/// `paint()` hook — `set_theme`/`set_style` already exist on [`Backend`],
/// and this is a plain bracket around an existing `draw_dyn` call at the
/// compose/app call site, the same altitude [`Backend::set_theme`]'s own
/// doc already describes for "vary the theme per-pane", just resolved
/// from a [`StyleOverride`] instead of a hand-built [`Theme`].
///
/// `style` should already be the *resolved* override for this call: fold
/// a class reference and an inline one-off override together with
/// [`StyleOverride::merged_over`], then pick the active `hover`/
/// `pressed`/`focus` branch with [`StyleOverride::resolve`], before
/// calling this — the same order `quadraui-binding-core`'s own
/// `paint_styled` applies for its wire-decoded override.
/// `is_hovered`/`is_pressed`/`is_focused` for that `resolve` call come
/// from the same signals a widget's own `paint`/`paint_cells` already
/// reads — [`crate::primitive::PaintEnv::is_hovered`]/
/// [`crate::primitive::PaintEnv::is_pressed`], or, for a caller that
/// hasn't built a [`crate::primitive::PaintEnv`] yet,
/// [`crate::interaction::InteractionState::is_hovered`]/`is_pressed`
/// against [`crate::interaction::ambient_interaction`] — never a second
/// hit-test or focus tracker of this helper's own.
///
/// # Examples
///
/// ```
/// use quadraui::{Backend, Button, DrawsPrimitives, Rect, StyleSets};
///
/// fn render(backend: &mut dyn Backend, sets: &StyleSets, button: &Button) {
///     let theme = backend.theme();
///     let class = sets.resolve(&["primary".to_string()], &theme);
///     let resolved = class.resolve(/* is_hovered */ false, /* is_pressed */ false, /* is_focused */ false);
///     let _ = quadraui::with_scoped_style(backend, &resolved, |b| {
///         b.draw_dyn(Rect::new(0.0, 0.0, 10.0, 1.0), button, &())
///     });
/// }
/// ```
pub fn with_scoped_style<R>(
    backend: &mut dyn Backend,
    style: &StyleOverride,
    paint: impl FnOnce(&mut dyn Backend) -> R,
) -> R {
    let push = push_scoped_style(backend, style);
    let result = paint(backend);
    pop_scoped_style(backend, push);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::RecordingBackend;

    #[test]
    fn style_override_default_is_empty() {
        assert!(StyleOverride::default().is_empty());
    }

    #[test]
    fn style_override_with_any_field_set_is_not_empty() {
        let over = StyleOverride {
            bg: Some(Color::rgb(1, 2, 3)),
            ..StyleOverride::default()
        };
        assert!(!over.is_empty());
    }

    #[test]
    fn style_override_apply_theme_only_touches_named_fields() {
        let base = Theme::default();
        let over = StyleOverride {
            bg: Some(Color::rgb(10, 20, 30)),
            ..StyleOverride::default()
        };
        let derived = over.apply_theme(base);
        assert_eq!(derived.background, Color::rgb(10, 20, 30));
        // Every other field passes through unchanged.
        assert_eq!(derived.foreground, base.foreground);
        assert_eq!(derived.border_fg, base.border_fg);
        assert_eq!(derived.accent_fg, base.accent_fg);
    }

    #[test]
    fn style_override_apply_theme_covers_the_alpha_fields() {
        let base = Theme::default();
        let over = StyleOverride {
            selection_alpha: Some(0.9),
            ..StyleOverride::default()
        };
        let derived = over.apply_theme(base);
        assert_eq!(derived.selection_alpha, 0.9);
        // Every other alpha field, and every colour field, passes through
        // unchanged.
        assert_eq!(derived.cursor_normal_alpha, base.cursor_normal_alpha);
        assert_eq!(derived.yank_highlight_alpha, base.yank_highlight_alpha);
        assert_eq!(derived.background, base.background);
    }

    #[test]
    fn style_override_apply_style_only_touches_named_fields() {
        let base = Style::default();
        let over = StyleOverride {
            corner_radius: Some(99.0),
            ..StyleOverride::default()
        };
        let derived = over.apply_style(base);
        assert_eq!(derived.corner_radius, 99.0);
        assert_eq!(derived.padding, base.padding);
        assert_eq!(derived.border_width, base.border_width);
    }

    /// `text_transform` is generated from [`style_override_tokens!`]'s
    /// `metrics` table exactly like `corner_radius`/`padding` — unlike
    /// `font_family`/`font_size`/`font_weight`, it maps onto a real
    /// [`Style`] field, so [`StyleOverride::apply_style`] folds it in the
    /// same way.
    #[test]
    fn style_override_apply_style_covers_text_transform() {
        let base = Style::default();
        let over = StyleOverride {
            text_transform: Some(crate::TextTransform::Uppercase),
            ..StyleOverride::default()
        };
        let derived = over.apply_style(base);
        assert_eq!(derived.text_transform, crate::TextTransform::Uppercase);
        assert_eq!(derived.padding, base.padding);
    }

    /// `merged_over` narrows `text_transform` the same way it narrows
    /// every other token: `self`'s value wins when set, otherwise `base`'s
    /// falls through.
    #[test]
    fn style_override_merged_over_covers_text_transform() {
        let base = StyleOverride {
            text_transform: Some(crate::TextTransform::Lowercase),
            ..StyleOverride::default()
        };
        let unset = StyleOverride::default();
        assert_eq!(
            unset.merged_over(base.clone()).text_transform,
            Some(crate::TextTransform::Lowercase)
        );

        let over = StyleOverride {
            text_transform: Some(crate::TextTransform::Uppercase),
            ..StyleOverride::default()
        };
        assert_eq!(
            over.merged_over(base).text_transform,
            Some(crate::TextTransform::Uppercase)
        );
    }

    /// Font tokens are a plain part of the override, round-tripping
    /// through construction just like any colour/metric field —
    /// `apply_theme`/`apply_style` never touch them (no matching
    /// `Theme`/`Style` field exists), so they are only observable by
    /// reading them straight off the override.
    #[test]
    fn style_override_carries_font_tokens() {
        let over = StyleOverride {
            font_family: Some("Fira Code".to_string()),
            font_size: Some(14.0),
            font_weight: Some(FontWeight::Bold),
            ..StyleOverride::default()
        };
        assert_eq!(over.font_family, Some("Fira Code".to_string()));
        assert_eq!(over.font_size, Some(14.0));
        assert_eq!(over.font_weight, Some(FontWeight::Bold));
        assert!(!over.is_empty());
    }

    /// [`StyleOverride::resolve`] with every state `false` returns the
    /// base override unchanged.
    #[test]
    fn resolve_with_no_states_returns_base_unchanged() {
        let base = StyleOverride {
            bg: Some(Color::rgb(10, 10, 10)),
            ..StyleOverride::default()
        };
        assert_eq!(base.resolve(false, false, false), base);
    }

    /// A `hover` branch's tokens win over the base's once the subtree is
    /// hovered; a token the branch doesn't name still falls through to
    /// the base.
    #[test]
    fn resolve_hovered_applies_the_hover_branch_over_the_base() {
        let base = StyleOverride {
            bg: Some(Color::rgb(10, 10, 10)),
            fg: Some(Color::rgb(20, 20, 20)),
            hover: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(99, 99, 99)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };
        let resolved = base.resolve(true, false, false);
        assert_eq!(resolved.bg, Some(Color::rgb(99, 99, 99)));
        // `fg` wasn't named by the hover branch, so the base's own value
        // falls through.
        assert_eq!(resolved.fg, Some(Color::rgb(20, 20, 20)));
    }

    /// With no matching branch set, resolving for a state the override
    /// never named returns the base unchanged — an override that only
    /// defines `hover` has nothing special to say about `focus`.
    #[test]
    fn resolve_falls_through_to_base_when_the_matching_branch_is_unset() {
        let base = StyleOverride {
            bg: Some(Color::rgb(10, 10, 10)),
            hover: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(99, 99, 99)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };
        assert_eq!(base.resolve(false, false, true), base);
    }

    /// An override that only defines `hover` keeps its hover tint once
    /// the pointer goes down — `pressed` outranks `hovered` only when
    /// `pressed` itself has a branch set; with none set, resolution falls
    /// through to the next-ranked active state instead of losing the
    /// tint entirely.
    #[test]
    fn resolve_falls_through_to_hover_when_pressed_has_no_branch_of_its_own() {
        let base = StyleOverride {
            bg: Some(Color::rgb(0, 0, 0)),
            hover: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(10, 10, 10)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };
        let resolved = base.resolve(true, true, false);
        assert_eq!(resolved.bg, Some(Color::rgb(10, 10, 10)));
    }

    /// `pressed` outranks `hovered`, which outranks `focused`, when more
    /// than one state is active at once — the ordinary
    /// mouse-down-while-hovering case must read as pressed, not hover.
    #[test]
    fn resolve_prefers_pressed_over_hovered_over_focused() {
        let base = StyleOverride {
            bg: Some(Color::rgb(0, 0, 0)),
            hover: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(10, 10, 10)),
                ..StyleOverride::default()
            })),
            pressed: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(20, 20, 20)),
                ..StyleOverride::default()
            })),
            focus: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(30, 30, 30)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };
        let resolved = base.resolve(true, true, true);
        assert_eq!(resolved.bg, Some(Color::rgb(20, 20, 20)));

        let resolved = base.resolve(true, false, true);
        assert_eq!(resolved.bg, Some(Color::rgb(10, 10, 10)));
    }

    /// `merged_over`'s `hover`/`pressed`/`focus` branches merge
    /// recursively: a named set's `hover` tokens and a subtree's own
    /// inline override's `hover` tokens combine rather than one
    /// replacing the other wholesale.
    #[test]
    fn merged_over_combines_hover_branches_instead_of_replacing() {
        let class_set = StyleOverride {
            hover: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(1, 1, 1)),
                fg: Some(Color::rgb(2, 2, 2)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };
        let inline = StyleOverride {
            hover: Some(Box::new(StyleOverride {
                bg: Some(Color::rgb(9, 9, 9)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };
        let merged = inline.merged_over(class_set);
        let hover = merged.hover.expect("hover branch must survive the merge");
        // Inline's own `bg` wins...
        assert_eq!(hover.bg, Some(Color::rgb(9, 9, 9)));
        // ...but the class's `fg` (which inline's hover branch never
        // named) still comes through.
        assert_eq!(hover.fg, Some(Color::rgb(2, 2, 2)));
    }

    /// A registered style set round-trips its own `hover` branch through
    /// `StyleSets::define`/`get`, and that branch survives
    /// `StyleSets::resolve`'s own merge — a class reference carries state
    /// variants exactly like a subtree's own inline override does.
    #[test]
    fn named_style_set_round_trips_its_hover_branch() {
        let mut sets = StyleSets::new();
        sets.define(
            "card",
            StyleOverride {
                bg: Some(Color::rgb(5, 5, 5)),
                hover: Some(Box::new(StyleOverride {
                    bg: Some(Color::rgb(50, 50, 50)),
                    ..StyleOverride::default()
                })),
                ..StyleOverride::default()
            },
        );
        let theme = Theme::default();

        let got = sets.get("card", &theme).expect("just-defined set exists");
        let hover = got.hover.expect("hover branch must round-trip through get");
        assert_eq!(hover.bg, Some(Color::rgb(50, 50, 50)));

        let resolved = sets.resolve(&["card".to_string()], &theme);
        let hover = resolved
            .hover
            .as_deref()
            .expect("hover branch must survive resolve's merge");
        assert_eq!(hover.bg, Some(Color::rgb(50, 50, 50)));
        // The resolved set's own hover-state tokens apply through
        // `StyleOverride::resolve` the same way any other override's do.
        assert_eq!(
            resolved.resolve(true, false, false).bg,
            Some(Color::rgb(50, 50, 50))
        );
    }

    /// [`with_scoped_style`] pushes the override's derived theme/style for
    /// the duration of the paint closure, then restores the backend's
    /// original values once it returns.
    #[test]
    fn with_scoped_style_pushes_then_restores_theme_and_style() {
        let mut backend = RecordingBackend::new();
        let before_theme = backend.theme();
        let before_style = backend.style();

        let style = StyleOverride {
            bg: Some(Color::rgb(9, 9, 9)),
            padding: Some(99.0),
            ..StyleOverride::default()
        };

        let seen_inside = with_scoped_style(&mut backend, &style, |b| {
            (b.theme().background, b.style().padding)
        });
        assert_eq!(seen_inside, (Color::rgb(9, 9, 9), 99.0));

        assert_eq!(backend.theme(), before_theme);
        assert_eq!(backend.style(), before_style);
    }

    /// An override that changes nothing must never call
    /// `Backend::set_theme`/`set_style` at all — not even a push/pop
    /// no-op round trip — the same "skip when already equal" contract
    /// [`push_scoped_style`]'s own doc describes.
    #[test]
    fn with_scoped_style_skips_the_backend_call_for_an_empty_override() {
        let mut backend = RecordingBackend::new();

        let _ = with_scoped_style(&mut backend, &StyleOverride::default(), |_| {});

        assert_eq!(backend.set_theme_calls, 0);
        assert_eq!(backend.set_style_calls, 0);
    }

    /// An override naming only a colour token touches `set_theme` and
    /// never `set_style`, and vice versa for a metric-only override —
    /// the two domains push independently. Each touched domain is
    /// called twice (push, then pop's restore), never once.
    #[test]
    fn with_scoped_style_only_touches_the_domain_the_override_names() {
        let mut backend = RecordingBackend::new();
        let color_only = StyleOverride {
            bg: Some(Color::rgb(1, 2, 3)),
            ..StyleOverride::default()
        };
        let _ = with_scoped_style(&mut backend, &color_only, |_| {});
        assert_eq!(backend.set_theme_calls, 2);
        assert_eq!(backend.set_style_calls, 0);

        let mut backend = RecordingBackend::new();
        let metric_only = StyleOverride {
            padding: Some(42.0),
            ..StyleOverride::default()
        };
        let _ = with_scoped_style(&mut backend, &metric_only, |_| {});
        assert_eq!(backend.set_theme_calls, 0);
        assert_eq!(backend.set_style_calls, 2);
    }

    /// Restoring is itself a plain `set_theme`/`set_style` call back to
    /// the parent's value — [`pop_scoped_style`] doesn't special-case
    /// "nothing changed inside the closure".
    #[test]
    fn with_scoped_style_restore_round_trips_even_if_paint_mutates_further() {
        let mut backend = RecordingBackend::new();
        let outer = StyleOverride {
            bg: Some(Color::rgb(5, 5, 5)),
            ..StyleOverride::default()
        };

        with_scoped_style(&mut backend, &outer, |b| {
            // A nested push for a *different* colour, popped before the
            // outer one -- the same nesting `quadraui-binding-core`'s own
            // `push_styled_scope` relies on for stacked `Styled` layers.
            let inner = StyleOverride {
                bg: Some(Color::rgb(6, 6, 6)),
                ..StyleOverride::default()
            };
            with_scoped_style(b, &inner, |b2| {
                assert_eq!(b2.theme().background, Color::rgb(6, 6, 6));
            });
            assert_eq!(
                b.theme().background,
                Color::rgb(5, 5, 5),
                "popping the inner override must restore the outer one, not the root"
            );
        });

        assert_eq!(backend.theme(), Theme::default());
    }

    /// [`push_ambient_style_override`]/[`pop_ambient_style_override`] are
    /// what [`push_scoped_style`]/[`pop_scoped_style`] (and so
    /// [`with_scoped_style`]) drive underneath — [`ambient_style_override`]
    /// is `None` with nothing pushed, carries the pushed override for the
    /// scope's duration, and goes back to `None` once popped.
    #[test]
    fn ambient_style_override_is_set_for_the_pushed_scope_and_cleared_after() {
        assert!(ambient_style_override().is_none());

        let over = StyleOverride {
            font_size: Some(20.0),
            ..StyleOverride::default()
        };
        push_ambient_style_override(&over);
        assert_eq!(
            ambient_style_override().and_then(|o| o.font_size),
            Some(20.0)
        );
        pop_ambient_style_override();

        assert!(ambient_style_override().is_none());
    }

    /// A nested push narrows the outer one via [`StyleOverride::merged_over`]:
    /// the inner scope's own token wins, a token only the outer scope
    /// named still falls through, and popping the inner scope restores
    /// the outer scope's value exactly — the same nesting contract
    /// [`with_scoped_style_restore_round_trips_even_if_paint_mutates_further`]
    /// proves for the `Theme`/`Style` side of this same push.
    #[test]
    fn ambient_style_override_nests_narrowest_wins_and_restores_on_pop() {
        let outer = StyleOverride {
            font_size: Some(20.0),
            font_family: Some("Fira Code".to_string()),
            ..StyleOverride::default()
        };
        push_ambient_style_override(&outer);

        let inner = StyleOverride {
            font_size: Some(14.0),
            ..StyleOverride::default()
        };
        push_ambient_style_override(&inner);
        let nested = ambient_style_override().expect("inner scope pushed an override");
        assert_eq!(nested.font_size, Some(14.0), "inner scope's own token wins");
        assert_eq!(
            nested.font_family,
            Some("Fira Code".to_string()),
            "a token only the outer scope named still falls through"
        );
        pop_ambient_style_override();

        let restored = ambient_style_override().expect("outer scope is still active");
        assert_eq!(
            restored.font_size,
            Some(20.0),
            "popping the inner scope restores the outer scope's own value, \
             not the merged one"
        );
        pop_ambient_style_override();

        assert!(ambient_style_override().is_none());
    }

    /// The builder's per-token setters round-trip onto the same fields a
    /// struct literal would set directly — [`StyleOverride::new`] plus a
    /// generated colour setter, a generated metric setter, and a
    /// hand-written font setter all land on the field their doc says they
    /// do.
    #[test]
    fn builder_setters_set_the_matching_fields() {
        let over = StyleOverride::new()
            .bg(Color::rgb(10, 20, 30))
            .padding(8.0)
            .font_family("Fira Code")
            .font_size(14.0)
            .font_weight(FontWeight::Bold);

        assert_eq!(over.bg, Some(Color::rgb(10, 20, 30)));
        assert_eq!(over.padding, Some(8.0));
        assert_eq!(over.font_family, Some("Fira Code".to_string()));
        assert_eq!(over.font_size, Some(14.0));
        assert_eq!(over.font_weight, Some(FontWeight::Bold));
    }

    /// [`StyleOverride::hover`]/[`StyleOverride::pressed`]/
    /// [`StyleOverride::focus`] each box a branch built from a fresh
    /// [`StyleOverride::default`], the same base [`StyleOverride::new`]
    /// starts from — matching a hand-built
    /// `hover: Some(Box::new(StyleOverride { .. }))` field exactly.
    #[test]
    fn builder_state_branch_setters_match_a_hand_built_struct_literal() {
        let built = StyleOverride::new()
            .bg(Color::rgb(1, 1, 1))
            .hover(|h| h.border(Color::rgb(2, 2, 2)))
            .pressed(|p| p.border(Color::rgb(3, 3, 3)))
            .focus(|f| f.border(Color::rgb(4, 4, 4)));

        let literal = StyleOverride {
            bg: Some(Color::rgb(1, 1, 1)),
            hover: Some(Box::new(StyleOverride {
                border: Some(Color::rgb(2, 2, 2)),
                ..StyleOverride::default()
            })),
            pressed: Some(Box::new(StyleOverride {
                border: Some(Color::rgb(3, 3, 3)),
                ..StyleOverride::default()
            })),
            focus: Some(Box::new(StyleOverride {
                border: Some(Color::rgb(4, 4, 4)),
                ..StyleOverride::default()
            })),
            ..StyleOverride::default()
        };

        assert_eq!(built, literal);
    }

    /// The builder compiles and resolves against the same token table
    /// [`style_override_tokens!`] generates [`StyleOverride`] itself from
    /// — no second, hand-maintained token list backs it.
    #[test]
    fn builder_result_resolves_like_any_other_override() {
        let over = StyleOverride::new()
            .bg(Color::rgb(1, 1, 1))
            .hover(|h| h.bg(Color::rgb(9, 9, 9)));

        assert_eq!(
            over.resolve(false, false, false).bg,
            Some(Color::rgb(1, 1, 1))
        );
        assert_eq!(
            over.resolve(true, false, false).bg,
            Some(Color::rgb(9, 9, 9))
        );
    }
}
