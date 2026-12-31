//! [`ViewOptionCommand`]: the `number`/`wrap` [`crate::ex::execute_line`]
//! surfaces as an [`Effect::HostCommand`] rather than a
//! [`quadraui_vim::HostContext`] field — the same shape
//! [`crate::keymap::KeymapCommand`] gives `keymap`, for the same reason:
//! whether a view shows its line-number gutter or soft-wraps its text is
//! the host's own view state (`crate::view::View::wrap`,
//! an app's own gutter flag), not anything `VimEngine`/`EditEngine` reads
//! through `HostContext`, so there is no struct field for `:set` to drive
//! directly. A host without `EditorWidget` parses the id/args itself with
//! [`ViewOptionCommand::from_command`] and decides; `EditorWidget` applies
//! it to its own gutter and [`crate::view::View::set_wrap`] through
//! `apply_view_option_command`.

use quadraui_text::Effect;

/// Command id for the `number`/`nu` option (the line-number gutter) — the
/// id [`ViewOptionCommand::to_command`] pairs with `number`'s own
/// variants, and [`ViewOptionCommand::from_command`] parses back.
pub const VIEW_NUMBER_COMMAND: &str = "view.number";

/// Command id for the `wrap` option (soft line wrap).
pub const VIEW_WRAP_COMMAND: &str = "view.wrap";

/// Which boolean view option a [`ViewOptionCommand`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewOption {
    /// `number`/`nu`: the line-number gutter.
    Number,
    /// `wrap`: soft line wrap.
    Wrap,
}

impl ViewOption {
    fn command_id(self) -> &'static str {
        match self {
            Self::Number => VIEW_NUMBER_COMMAND,
            Self::Wrap => VIEW_WRAP_COMMAND,
        }
    }

    /// This option's own vim name, as `:set {name}?` reports it (and
    /// `no{name}` when it's off) — the same `name`/`no{name}` shape
    /// `apply_bool` already gives every [`quadraui_vim::HostContext`]
    /// boolean.
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Wrap => "wrap",
        }
    }
}

/// A `:set number`/`:set wrap`-style boolean view-option request, as
/// reached through any boolean `:set` form (`number`, `nonumber`,
/// `invnumber`, `number!`, `number?`, and the same for `wrap`), which
/// [`crate::ex::execute_line`] surfaces as the matching command id in an
/// [`Effect::HostCommand`] — see this module's own doc for why these two
/// options (like `keymap`) are not [`quadraui_vim::HostContext`] fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewOptionCommand {
    /// Turn the option on (`true`) or off (`false`).
    Set(ViewOption, bool),
    /// Flip the option's current value.
    Toggle(ViewOption),
    /// Report the option's current value without changing it.
    Query(ViewOption),
}

impl ViewOptionCommand {
    /// Which option this command names.
    pub fn option(self) -> ViewOption {
        match self {
            Self::Set(option, _) | Self::Toggle(option) | Self::Query(option) => option,
        }
    }

    /// Parses a command id and its arguments — an [`Effect::HostCommand`]'s
    /// payload. `None` when `name` names neither [`VIEW_NUMBER_COMMAND`]
    /// nor [`VIEW_WRAP_COMMAND`], or when `args` doesn't fit one of
    /// [`Self::to_command`]'s own shapes.
    pub fn from_command(name: &str, args: &[String]) -> Option<Self> {
        let option = match name {
            VIEW_NUMBER_COMMAND => ViewOption::Number,
            VIEW_WRAP_COMMAND => ViewOption::Wrap,
            _ => return None,
        };
        match args {
            [] => Some(Self::Query(option)),
            [a] if a == "toggle" => Some(Self::Toggle(option)),
            [a] if a == "true" => Some(Self::Set(option, true)),
            [a] if a == "false" => Some(Self::Set(option, false)),
            _ => None,
        }
    }

    /// The `(command id, args)` pair [`Self::from_command`] parses back to
    /// this value.
    pub fn to_command(&self) -> (&'static str, Vec<String>) {
        let args = match self {
            Self::Set(_, true) => vec!["true".to_string()],
            Self::Set(_, false) => vec!["false".to_string()],
            Self::Toggle(_) => vec!["toggle".to_string()],
            Self::Query(_) => Vec::new(),
        };
        (self.option().command_id(), args)
    }

    /// This command as the [`Effect::HostCommand`] a host receives —
    /// [`Self::from_command`] parses its payload back to this value.
    pub fn to_effect(&self) -> Effect {
        let (id, args) = self.to_command();
        Effect::host_command(id, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_command_and_from_command_round_trip_every_form() {
        for cmd in [
            ViewOptionCommand::Set(ViewOption::Number, true),
            ViewOptionCommand::Set(ViewOption::Number, false),
            ViewOptionCommand::Toggle(ViewOption::Number),
            ViewOptionCommand::Query(ViewOption::Number),
            ViewOptionCommand::Set(ViewOption::Wrap, true),
            ViewOptionCommand::Set(ViewOption::Wrap, false),
            ViewOptionCommand::Toggle(ViewOption::Wrap),
            ViewOptionCommand::Query(ViewOption::Wrap),
        ] {
            let (name, args) = cmd.to_command();
            assert_eq!(ViewOptionCommand::from_command(name, &args), Some(cmd));
        }
    }

    #[test]
    fn from_command_rejects_an_unknown_id_or_shape() {
        assert_eq!(ViewOptionCommand::from_command("w", &[]), None);
        assert_eq!(
            ViewOptionCommand::from_command(VIEW_NUMBER_COMMAND, &["sideways".to_string()]),
            None
        );
    }

    #[test]
    fn option_names_report_their_own_vim_spelling() {
        assert_eq!(ViewOption::Number.name(), "number");
        assert_eq!(ViewOption::Wrap.name(), "wrap");
    }
}
