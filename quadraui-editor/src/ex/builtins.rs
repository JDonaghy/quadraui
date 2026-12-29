//! The built-in verbs beyond `:s` (which lives in [`super::substitute`]):
//! `:g`/`:v`, `:noh`, `:set`, `:d`, `:m`, `:t`/`:co`, `:norm`,
//! `:earlier`/`:later`, `:y`, `:pu`, `:j`, `:>`/`:<`, `:sort`, `:undo`/
//! `:redo`, and `:k`/`:ma`.

use quadraui_text::{Edit, Effect, Pos, Range, RegisterStore, Selections, TextBuffer};
use quadraui_vim::vim_regex::{self, Compiled};
use quadraui_vim::{default_autoindent, HostContext, VimEngine};

use crate::document::Document;
use crate::keymap::mapping::parse_key_sequence;
use crate::keymap::KeymapCommand;

use super::command;
use super::range::{self, LineRange, LineRef};
use super::substitute::split_delimited;
use super::ExState;

/// `:g[lobal][!]/pattern/[cmd]` and `:v[global]/pattern/[cmd]` — `invert`
/// is `true` for `:v` (and for `:g!`, vim's own spelling of the same
/// thing).
///
/// Candidate lines are snapshotted as zero-width marks before `cmd` runs
/// against any of them, so a `cmd` that changes the line count (`:d`,
/// `:m`, `:t`) doesn't throw off which *original* line a later iteration
/// targets — [`crate::document::MarkSet::notify_edit`] keeps each
/// remaining mark pointing at its own line as earlier ones are edited.
pub fn global(
    range: &LineRange,
    args: &str,
    invert: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (compiled, subcmd) = parse_global(args, state)?;
    let subcmd = subcmd.as_str();

    let whole_file = (0, doc.line_count().saturating_sub(1));
    let (start, end) = range::resolve_range(range, whole_file, state, doc)?;

    let mut marks = Vec::new();
    for line in start..=end {
        let Some(text) = doc.line(line) else {
            continue;
        };
        if compiled.is_match(&text) != invert {
            marks.push(doc.insert_mark(Range::at(Pos::new(line, 0)), None));
        }
    }

    let mut effects = Vec::new();
    for id in marks {
        let Some(line) = doc.mark(id).map(|m| m.range.start.line) else {
            continue;
        };
        doc.remove_mark(id);
        if subcmd.is_empty() {
            if let Some(text) = doc.line(line) {
                effects.push(Effect::Message(text.into_owned()));
            }
            continue;
        }
        let mut line_state = ExState {
            current_line: line,
            ..state.clone()
        };
        let sub_effects = command::execute_inner(subcmd, doc, &mut line_state)?;
        state.last_pattern = line_state.last_pattern;
        state.last_substitution = line_state.last_substitution;
        state.ctx = line_state.ctx;
        // vim leaves the cursor wherever the *last* matched line's own
        // sub-command left it — each line's sub-command runs against its
        // own throwaway `ExState`, so that has to come back out here too.
        state.current_line = line_state.current_line;
        effects.extend(sub_effects);
    }
    Ok(effects)
}

/// Parses `:g`/`:v`'s `/pattern/[cmd]` argument into the compiled pattern
/// and the (trimmed) sub-command, recording the pattern as
/// [`ExState::last_pattern`] — shared by the line ([`global`]) and host
/// domain ([`super::domain`]) versions.
pub(super) fn parse_global(args: &str, state: &mut ExState) -> Result<(Compiled, String), String> {
    let trimmed = args.trim_start();
    let delim = trimmed
        .chars()
        .next()
        .filter(|c| !c.is_alphanumeric())
        .ok_or_else(|| "E148: Regular expression missing from global".to_string())?;
    let body = &trimmed[delim.len_utf8()..];
    let parts = split_delimited(body, delim, 2);
    let pattern = parts.first().cloned().unwrap_or_default();
    let subcmd = parts.get(1).cloned().unwrap_or_default();

    let pattern = if pattern.is_empty() {
        state
            .last_pattern
            .clone()
            .ok_or_else(|| "E35: No previous regular expression".to_string())?
    } else {
        pattern
    };
    state.last_pattern = Some(pattern.clone());

    let compiled = vim_regex::compile_with_keyword_class(
        &pattern,
        false,
        false,
        false,
        "",
        None,
        ("0-9A-Za-z_", "A-Za-z_"),
        true,
    )?;
    Ok((compiled, subcmd.trim().to_string()))
}

/// `:noh[lsearch]` — clears the temporary "last search" highlight. This
/// crate doesn't paint one ([`crate::document::MarkSet`] marks are a
/// general-purpose span, not a search-highlight concept of their own), so
/// there's nothing to clear yet; the command is still recognised here
/// rather than falling through to [`crate::EditorHost::unknown_command`].
pub fn noh() -> Vec<Effect> {
    Vec::new()
}

/// `:earlier {count}` / `:later {count}` — the step-count form only (no
/// `[smhd]` wall-clock suffix, no undofile persistence; see
/// [`crate::document`]'s own undo module doc for why both stay out of
/// scope).
///
/// On [`crate::document::UndoKind::Tree`], each step walks to the node
/// committed immediately before/after the current one *by creation
/// order*, not by tree position — vim's own chronological `g-`/`g+`,
/// which crosses into a branch a plain `u` plus a new edit abandoned.
/// [`Document::undo_tree_jump_to`] does the jump; since every node's
/// [`Document::undo_tree_current_id`] is handed out in commit order
/// across every branch, "one step earlier/later" is just that id minus
/// or plus one. On [`crate::document::UndoKind::Linear`], which has no
/// tree to cross branches in, each step instead is a plain
/// [`Document::undo`]/[`Document::redo`] — the closest equivalent, and
/// the same one `u`/`<C-r>` already give.
///
/// [`super::command::execute_line`] wraps every dispatch in its own undo
/// group — harmless for a command that edits nothing, since
/// [`Document::end_undo_group`]'s own commit only records a step when the
/// snapshot it's closing actually changed, but `undo`/`redo`/
/// `undo_tree_jump_to` themselves refuse to run while *any* group is
/// still open. Closing it before navigating and reopening it right after
/// (with no edit landing in between to spuriously commit) keeps that one
/// call balanced against `execute_line`'s own matching `end_undo_group`.
pub fn earlier_later(doc: &mut Document, args: &str, earlier: bool) -> Result<Vec<Effect>, String> {
    let args = args.trim();
    let count: usize = if args.is_empty() {
        1
    } else {
        args.parse()
            .map_err(|_| format!("E475: Invalid argument: {args}"))?
    };

    doc.end_undo_group();
    let mut moved_any = false;
    for _ in 0..count {
        let moved = match doc.undo_tree_current_id() {
            Some(id) => {
                let target = if earlier {
                    id.checked_sub(1)
                } else {
                    id.checked_add(1)
                };
                target.is_some_and(|target| doc.undo_tree_jump_to(target))
            }
            None if earlier => doc.undo(),
            None => doc.redo(),
        };
        if !moved {
            break;
        }
        moved_any = true;
    }
    doc.begin_undo_group();

    Ok(if moved_any {
        Vec::new()
    } else {
        let message = if earlier {
            "Already at oldest change"
        } else {
            "Already at newest change"
        };
        vec![Effect::Message(message.to_string())]
    })
}

/// `:se[t] {option}[={value}] ...` — one or more space-separated option
/// assignments/queries/toggles against [`HostContext`], the same struct a
/// [`crate::keymap::VimKeymap`] drives its engine with.
///
/// `keymap` (alias `km`) is the one option that is not a [`HostContext`]
/// field: which keymap drives a view belongs to the host, so each `keymap`
/// token surfaces in order as an [`Effect::HostCommand`] carrying a
/// [`KeymapCommand`]'s id — see [`keymap_token`].
pub fn set_option(ctx: &mut HostContext, args: &str) -> Vec<Effect> {
    let mut effects = Vec::new();
    for token in args.split_whitespace() {
        if let Some(result) = keymap_token(token) {
            effects.push(match result {
                Ok(cmd) => {
                    let (name, args) = cmd.to_command();
                    Effect::HostCommand(name.to_string(), args)
                }
                Err(message) => Effect::Message(message),
            });
            continue;
        }
        match apply_set_token(ctx, token) {
            Ok(Some(message)) => effects.push(Effect::Message(message)),
            Ok(None) => {}
            Err(message) => effects.push(Effect::Message(message)),
        }
    }
    effects
}

enum SetAction<'a> {
    Assign(&'a str),
    Toggle,
    SetBool(bool),
    Query,
    Default,
}

fn classify_token(token: &str) -> (&str, SetAction<'_>) {
    if let Some(name) = token.strip_prefix("no") {
        if !name.is_empty() {
            return (name, SetAction::SetBool(false));
        }
    }
    if let Some(name) = token.strip_prefix("inv") {
        if !name.is_empty() {
            return (name, SetAction::Toggle);
        }
    }
    if let Some(name) = token.strip_suffix('!') {
        return (name, SetAction::Toggle);
    }
    if let Some(name) = token.strip_suffix('?') {
        return (name, SetAction::Query);
    }
    if let Some(eq) = token.find('=') {
        return (&token[..eq], SetAction::Assign(&token[eq + 1..]));
    }
    (token, SetAction::Default)
}

/// Maps one `:set` token naming the `keymap` option onto the
/// [`KeymapCommand`] it requests; `None` when the token names some other
/// option.
///
/// - `keymap=<name>` → [`KeymapCommand::Set`] (`vim`, or the app's default
///   keymap name such as `vscode`/`excel`).
/// - `keymap!` / `invkeymap` → [`KeymapCommand::Toggle`].
/// - `keymap?` / bare `keymap` → [`KeymapCommand::Query`].
/// - `keymap=` (empty value) and `nokeymap` are `E474`.
fn keymap_token(token: &str) -> Option<Result<KeymapCommand, String>> {
    let (name, action) = classify_token(token);
    if !matches!(name, "keymap" | "km") {
        return None;
    }
    Some(match action {
        SetAction::Assign("") => Err("E474: Invalid argument: keymap=".to_string()),
        SetAction::Assign(value) => Ok(KeymapCommand::Set(value.to_string())),
        SetAction::Toggle => Ok(KeymapCommand::Toggle),
        SetAction::Query | SetAction::Default => Ok(KeymapCommand::Query),
        SetAction::SetBool(_) => Err("E474: Invalid argument: nokeymap".to_string()),
    })
}

fn canonical_option_name(name: &str) -> Option<&'static str> {
    match name {
        "shiftwidth" | "sw" => Some("shiftwidth"),
        "shiftround" | "sr" => Some("shiftround"),
        "tabstop" | "ts" => Some("tabstop"),
        "softtabstop" | "sts" => Some("softtabstop"),
        "expandtab" | "et" => Some("expandtab"),
        "iskeyword" | "isk" => Some("iskeyword"),
        "whichwrap" | "ww" => Some("whichwrap"),
        "startofline" | "sol" => Some("startofline"),
        "joinspaces" | "js" => Some("joinspaces"),
        "ignorecase" | "ic" => Some("ignorecase"),
        "smartcase" | "scs" => Some("smartcase"),
        "wrapscan" | "ws" => Some("wrapscan"),
        "nrformats" | "nf" => Some("nrformats"),
        "autoindent" | "ai" => Some("autoindent"),
        _ => None,
    }
}

fn apply_set_token(ctx: &mut HostContext, token: &str) -> Result<Option<String>, String> {
    let (name, action) = classify_token(token);
    let canonical =
        canonical_option_name(name).ok_or_else(|| format!("E518: Unknown option: {name}"))?;
    match canonical {
        "shiftwidth" => apply_uint(&mut ctx.shiftwidth, canonical, action),
        "shiftround" => apply_bool(&mut ctx.shiftround, canonical, action),
        "tabstop" => apply_uint(&mut ctx.tabstop, canonical, action),
        "softtabstop" => apply_uint(&mut ctx.softtabstop, canonical, action),
        "expandtab" => apply_bool(&mut ctx.expandtab, canonical, action),
        "iskeyword" => apply_str(&mut ctx.iskeyword, canonical, action),
        "whichwrap" => apply_str(&mut ctx.whichwrap, canonical, action),
        "startofline" => apply_bool(&mut ctx.startofline, canonical, action),
        "joinspaces" => apply_bool(&mut ctx.joinspaces, canonical, action),
        "ignorecase" => apply_bool(&mut ctx.ignorecase, canonical, action),
        "smartcase" => apply_bool(&mut ctx.smartcase, canonical, action),
        "wrapscan" => apply_bool(&mut ctx.wrapscan, canonical, action),
        "nrformats" => apply_list(&mut ctx.nrformats, canonical, action),
        "autoindent" => apply_autoindent(ctx, action),
        _ => unreachable!("canonical_option_name only returns names handled above"),
    }
}

fn apply_uint(
    field: &mut usize,
    name: &str,
    action: SetAction<'_>,
) -> Result<Option<String>, String> {
    match action {
        SetAction::Assign(v) => {
            *field = v
                .parse()
                .map_err(|_| format!("E521: Number required after =: {name}={v}"))?;
            Ok(None)
        }
        SetAction::Query | SetAction::Default => Ok(Some(format!("{name}={field}"))),
        SetAction::Toggle | SetAction::SetBool(_) => Err(format!("E474: Invalid argument: {name}")),
    }
}

fn apply_bool(
    field: &mut bool,
    name: &str,
    action: SetAction<'_>,
) -> Result<Option<String>, String> {
    match action {
        SetAction::Assign(v) => {
            *field = match v {
                "on" | "true" | "1" => true,
                "off" | "false" | "0" => false,
                _ => return Err(format!("E474: Invalid argument: {name}={v}")),
            };
            Ok(None)
        }
        SetAction::Toggle => {
            *field = !*field;
            Ok(None)
        }
        SetAction::SetBool(value) => {
            *field = value;
            Ok(None)
        }
        SetAction::Default => {
            *field = true;
            Ok(None)
        }
        SetAction::Query => Ok(Some(if *field {
            name.to_string()
        } else {
            format!("no{name}")
        })),
    }
}

fn apply_str(
    field: &mut String,
    name: &str,
    action: SetAction<'_>,
) -> Result<Option<String>, String> {
    match action {
        SetAction::Assign(v) => {
            *field = v.to_string();
            Ok(None)
        }
        SetAction::Query | SetAction::Default => Ok(Some(format!("{name}={field}"))),
        SetAction::Toggle | SetAction::SetBool(_) => Err(format!("E474: Invalid argument: {name}")),
    }
}

/// Like [`apply_str`], but `field` is a comma-separated keyword list
/// ([`HostContext::nrformats`]'s own shape) rather than one opaque
/// string — assigning splits on `,` and drops any empty entry (so a
/// trailing comma, or `nrformats=`, clears the list), and a query joins
/// it back the same way.
fn apply_list(
    field: &mut Vec<String>,
    name: &str,
    action: SetAction<'_>,
) -> Result<Option<String>, String> {
    match action {
        SetAction::Assign(v) => {
            *field = v
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            Ok(None)
        }
        SetAction::Query | SetAction::Default => Ok(Some(format!("{name}={}", field.join(",")))),
        SetAction::Toggle | SetAction::SetBool(_) => Err(format!("E474: Invalid argument: {name}")),
    }
}

/// `'autoindent'`/`'ai'`: unlike every other option here, this one is a
/// host hook ([`HostContext::autoindent`]) rather than a plain field, so
/// it needs its own action handling instead of [`apply_bool`]'s. Setting
/// it installs/clears [`default_autoindent`]; a host whose own
/// [`HostContext::hooks`] already answers
/// [`crate::keymap::mapping`]-independent autoindent (`HostHooks::autoindent`)
/// sees no effect from this at all — [`HostContext::resolve_autoindent`]
/// reads `hooks` first when one is set, same as
/// [`HostContext::autoindent`]'s own doc already notes.
#[allow(deprecated)] // `HostContext::autoindent` itself is `#[deprecated]`.
fn apply_autoindent(
    ctx: &mut HostContext,
    action: SetAction<'_>,
) -> Result<Option<String>, String> {
    match action {
        SetAction::Assign(v) => match v {
            "on" | "true" | "1" => {
                ctx.autoindent = Some(default_autoindent);
                Ok(None)
            }
            "off" | "false" | "0" => {
                ctx.autoindent = None;
                Ok(None)
            }
            _ => Err(format!("E474: Invalid argument: autoindent={v}")),
        },
        SetAction::Toggle => {
            ctx.autoindent = if ctx.autoindent.is_some() {
                None
            } else {
                Some(default_autoindent)
            };
            Ok(None)
        }
        SetAction::SetBool(value) => {
            ctx.autoindent = value.then_some(default_autoindent as fn(&str) -> String);
            Ok(None)
        }
        SetAction::Default => {
            ctx.autoindent = Some(default_autoindent);
            Ok(None)
        }
        SetAction::Query => Ok(Some(if ctx.autoindent.is_some() {
            "autoindent".to_string()
        } else {
            "noautoindent".to_string()
        })),
    }
}

/// `:d[elete] [x] [count]` — deletes every whole line in `range` (extended
/// by a trailing `[count]` the same way [`super::substitute::substitute`]'s
/// own `[count]` restarts at the range's last line and runs that many
/// lines from there), writing the deleted text to register `x` (the
/// unnamed register `"` when no register is named) unless `x` is `_`
/// (vim's black-hole register — written nowhere, not even the unnamed
/// register).
pub fn delete(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (register, count) = parse_register_and_count(args)?;
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let (start, end) = extend_by_count(doc, start, end, count);
    if register != Some('_') {
        let text = line_span_text(doc, start, end);
        store_register(state, register, format!("{text}\n"), true);
    }
    let edit_range = whole_lines_range(doc, start, end);
    doc.apply(Edit::delete(edit_range))
        .map_err(|e| e.to_string())?;
    state.current_line = start.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
}

/// `:y[ank] [x] [count]` — copies every whole line in `range` (extended
/// by `[count]` the same way [`delete`]'s own does) into register `x`
/// without touching the buffer or moving the cursor — vim's own `:y`
/// (like normal-mode `yy`) leaves both exactly where they were.
pub fn yank(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (register, count) = parse_register_and_count(args)?;
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let (start, end) = extend_by_count(doc, start, end, count);
    let text = line_span_text(doc, start, end);
    store_register(state, register, format!("{text}\n"), true);
    Ok(Vec::new())
}

/// `:[line]pu[t][!] [x]` — inserts register `x`'s content (the unnamed
/// register `"` when none is named) as whole line(s) just after `line`
/// (the destination address grammar is the same as [`parse_destination`]'s
/// — `0` means "before the first line"), or just *before* it under `!`.
/// Always linewise, even from a charwise register — vim's own `:put`
/// never splits a line in two, unlike a normal-mode `p`/`P`.
pub fn put(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let dest = match range {
        LineRange::Default => state.current_line as i64,
        LineRange::Single(addr) if addr.offset == 0 && matches!(addr.base, LineRef::Number(0)) => {
            -1
        }
        _ => {
            let (_, end) =
                range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
            end as i64
        }
    };
    let name = args.trim().chars().next().unwrap_or('"');
    let (text, _linewise) = state
        .registers
        .get_register(name)
        .ok_or_else(|| format!("E353: Nothing in register {name}"))?;
    let text = text.strip_suffix('\n').unwrap_or(&text).to_string();
    let span = text.matches('\n').count() as i64 + 1;
    let insert_dest = if bang { dest - 1 } else { dest };
    insert_lines_after(doc, insert_dest, &text)?;
    state.current_line = last_line_of_block(insert_dest, span)
        .min(doc.line_count().saturating_sub(1) as i64) as usize;
    Ok(Vec::new())
}

/// `:[range]j[oin][!] [count]` — joins every line in `range` into one.
/// With no range and no count, `range` defaults to the current line and
/// the next one (vim's own `:j` with nothing else joins exactly 2 lines);
/// `[count]`, when given, restarts the range at its own last line and
/// joins that many lines from there, the same pattern [`delete`]'s own
/// `[count]` and [`super::substitute::substitute`]'s follow. `!` is vim's
/// `gJ`-style no-space join: the bare newline is removed and nothing
/// else — no trimming of the next line's leading whitespace, no space
/// inserted in its place.
pub fn join(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let count = parse_optional_count(args)?;
    let was_default = matches!(range, LineRange::Default);
    let (mut start, mut end) = if was_default {
        (state.current_line, state.current_line)
    } else {
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?
    };
    let last = doc.line_count().saturating_sub(1);
    if let Some(count) = count {
        start = end;
        end = (end + count.saturating_sub(1)).min(last);
    } else if was_default {
        end = (end + 1).min(last);
    }
    if end <= start || end > last {
        return Ok(Vec::new());
    }
    let joined = join_text(doc, start, end, bang, &state.ctx);
    let edit_range = Range::new(Pos::new(start, 0), Pos::new(end, doc.line_len(end)));
    doc.apply(Edit::delete(edit_range))
        .map_err(|e| e.to_string())?;
    doc.apply(Edit::insert(Pos::new(start, 0), joined))
        .map_err(|e| e.to_string())?;
    state.current_line = start.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
}

/// Builds the single line `start..=end` joins into: each boundary's
/// newline collapses to one space (two under `'joinspaces'` when the line
/// so far ends in `.`/`!`/`?`), consuming the next line's own leading
/// whitespace — none at all when the next line is empty or starts with
/// `)`, or the line so far is empty or already ends in whitespace — or,
/// under `no_space` (`:j!`'s `gJ`-style form), just the bare newline with
/// nothing else touched.
fn join_text(
    doc: &Document,
    start: usize,
    end: usize,
    no_space: bool,
    ctx: &HostContext,
) -> String {
    let mut out = doc.line(start).map(|t| t.into_owned()).unwrap_or_default();
    for line in (start + 1)..=end {
        let next = doc.line(line).map(|t| t.into_owned()).unwrap_or_default();
        if no_space {
            out.push_str(&next);
            continue;
        }
        let leading_ws = next.chars().take_while(|c| c.is_whitespace()).count();
        let trimmed = &next[leading_ws..];
        let next_first = trimmed.chars().next();
        let ends_with_ws = out.chars().last().is_some_and(char::is_whitespace);
        let should_space = !out.is_empty() && !matches!(next_first, None | Some(')'));
        if should_space && !ends_with_ws {
            let sentence_end = matches!(out.chars().last(), Some('.') | Some('!') | Some('?'));
            if ctx.joinspaces && sentence_end {
                out.push_str("  ");
            } else {
                out.push(' ');
            }
        }
        out.push_str(trimmed);
    }
    out
}

/// `:>`/`:>>`/… (`right: true`) or `:<`/`:<<`/… (`right: false`) —
/// shifts every line in `range` (extended by a trailing `[count]` the
/// same way [`delete`]'s own is) by one `'shiftwidth'` per `levels`
/// (`levels` is how many `>`/`<` characters named the command — `:>>>`
/// shifts 3 levels in one call). The cursor lands on `range`'s *last*
/// line (`:h <`), unlike every other builtin in this module, which lands
/// on the first.
pub fn shift(
    range: &LineRange,
    args: &str,
    right: bool,
    levels: usize,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let count = parse_optional_count(args)?;
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let (start, end) = extend_by_count(doc, start, end, count);
    let sw = state.ctx.shiftwidth.max(1);
    let ts = state.ctx.tabstop.max(1);
    let shiftround = state.ctx.shiftround;
    let expandtab = state.ctx.expandtab;
    for _ in 0..levels.max(1) {
        for line in start..=end {
            shift_line(doc, line, sw, ts, right, shiftround, expandtab)?;
        }
    }
    state.current_line = end.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
}

/// One `:>`/`:<` level on a single line: `>` never indents a wholly empty
/// line; `<` leaves a line with less indent than `sw` at column 0 rather
/// than going negative. `'shiftround'` rounds to the nearest further/
/// nearer multiple of `sw` instead of adding/subtracting it outright.
fn shift_line(
    doc: &mut Document,
    line: usize,
    sw: usize,
    ts: usize,
    right: bool,
    shiftround: bool,
    expandtab: bool,
) -> Result<(), String> {
    let text = doc.line(line).map(|t| t.into_owned()).unwrap_or_default();
    if right && text.is_empty() {
        return Ok(());
    }
    let (cols, chars) = leading_indent_cols(&text, ts);
    let new_cols = if right {
        if shiftround {
            (cols / sw + 1) * sw
        } else {
            cols + sw
        }
    } else if shiftround {
        if cols == 0 {
            0
        } else {
            ((cols - 1) / sw) * sw
        }
    } else {
        cols.saturating_sub(sw)
    };
    if new_cols == cols {
        return Ok(());
    }
    if chars > 0 {
        doc.apply(Edit::delete(Range::new(
            Pos::new(line, 0),
            Pos::new(line, chars),
        )))
        .map_err(|e| e.to_string())?;
    }
    let new_indent = build_indent(new_cols, ts, expandtab);
    if !new_indent.is_empty() {
        doc.apply(Edit::insert(Pos::new(line, 0), new_indent))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Display columns a leading run of spaces/tabs covers, and how many
/// characters that run is.
fn leading_indent_cols(text: &str, ts: usize) -> (usize, usize) {
    let mut cols = 0usize;
    let mut chars = 0usize;
    for c in text.chars() {
        match c {
            ' ' => {
                cols += 1;
                chars += 1;
            }
            '\t' => {
                cols += ts - cols % ts;
                chars += 1;
            }
            _ => break,
        }
    }
    (cols, chars)
}

/// `cols` worth of leading indent, as tabs-then-spaces (`'noexpandtab'`)
/// or all spaces (`'expandtab'`).
fn build_indent(cols: usize, ts: usize, expand: bool) -> String {
    if expand {
        " ".repeat(cols)
    } else {
        format!("{}{}", "\t".repeat(cols / ts), " ".repeat(cols % ts))
    }
}

/// One `:sort` call's comparison key for one line — always the same
/// variant across one call (picked once from the command's own flags), so
/// the two variants are never compared against each other.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    /// The `n` flag: the first signed integer substring the key text
    /// contains, or [`i64::MIN`] when it has none — vim sorts a line with
    /// no number before every line that has one, regardless of sign.
    Num(i64),
    /// Every other mode: compared as text (already lowercased when the
    /// `i` flag applies).
    Text(String),
}

/// `:sor[t][!] [i][n][r][u] [/pattern/]` — stable-sorts every line in
/// `range` (the whole file when no range is given, like `:g`/`:v`) by
/// [`SortKey`], reversing under `!`. `u` then collapses any now-adjacent
/// exact duplicate down to its first occurrence. A `/pattern/` restricts
/// the key to part of the line: the text *after* the match, or (`r`) the
/// matched text itself — a line the pattern never matches keys as an
/// empty string.
pub fn sort(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let whole_file = (0, doc.line_count().saturating_sub(1));
    let (start, end) = range::resolve_range(range, whole_file, state, doc)?;

    let mut unique = false;
    let mut ignorecase = false;
    let mut numeric = false;
    let mut use_match = false;
    let mut pattern: Option<Compiled> = None;

    let mut rest = args.trim_start().to_string();
    while !rest.is_empty() {
        if let Some(after_slash) = rest.strip_prefix('/') {
            let parts = split_delimited(after_slash, '/', 2);
            let pat = parts.first().cloned().unwrap_or_default();
            pattern = Some(vim_regex::compile_with_keyword_class(
                &pat,
                false,
                false,
                false,
                "",
                None,
                ("0-9A-Za-z_", "A-Za-z_"),
                true,
            )?);
            rest = parts
                .get(1)
                .cloned()
                .unwrap_or_default()
                .trim_start()
                .to_string();
            continue;
        }
        let mut chars = rest.chars();
        match chars.next() {
            Some('u') => unique = true,
            Some('i') => ignorecase = true,
            Some('n') => numeric = true,
            Some('r') => use_match = true,
            Some(c) if c.is_whitespace() => {}
            Some(other) => return Err(format!("E475: Invalid argument: {other}")),
            None => break,
        }
        rest = chars.as_str().to_string();
    }

    let mut keyed: Vec<(SortKey, String)> = (start..=end)
        .filter_map(|l| doc.line(l).map(|t| t.into_owned()))
        .map(|line| {
            let key = sort_key(&line, pattern.as_ref(), use_match, numeric, ignorecase);
            (key, line)
        })
        .collect();
    keyed.sort_by(|a, b| if bang { b.0.cmp(&a.0) } else { a.0.cmp(&b.0) });
    if unique {
        keyed.dedup_by(|a, b| a.1 == b.1);
    }
    let sorted_text = keyed
        .into_iter()
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n");

    let edit_range = Range::new(Pos::new(start, 0), Pos::new(end, doc.line_len(end)));
    doc.apply(Edit::delete(edit_range))
        .map_err(|e| e.to_string())?;
    doc.apply(Edit::insert(Pos::new(start, 0), sorted_text))
        .map_err(|e| e.to_string())?;
    state.current_line = start.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
}

fn sort_key(
    line: &str,
    pattern: Option<&Compiled>,
    use_match: bool,
    numeric: bool,
    ignorecase: bool,
) -> SortKey {
    let text = match pattern {
        Some(compiled) => match compiled.captures_at(line, 0) {
            Some(caps) => {
                let (mstart, mend) = compiled.span(&caps);
                if use_match {
                    line[mstart..mend].to_string()
                } else {
                    line[mend..].to_string()
                }
            }
            None => String::new(),
        },
        None => line.to_string(),
    };
    if numeric {
        SortKey::Num(first_signed_integer(&text))
    } else if ignorecase {
        SortKey::Text(text.to_lowercase())
    } else {
        SortKey::Text(text)
    }
}

/// The first signed-integer substring `text` contains (`-` only counts as
/// a sign directly before a digit), or [`i64::MIN`] when it has none.
fn first_signed_integer(text: &str) -> i64 {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let is_sign = c == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit();
        if c.is_ascii_digit() || is_sign {
            let start = i;
            if is_sign {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            return text[start..i].parse().unwrap_or(i64::MIN);
        }
        i += 1;
    }
    i64::MIN
}

/// `:undo` (`undo: true`) / `:redo` (`undo: false`) — a single plain
/// undo/redo step, independent of [`earlier_later`]'s own tree-aware
/// chronological walk. Closes and reopens [`super::command::execute_line`]'s
/// own undo group the same way [`earlier_later`] does, since
/// [`Document::undo`]/[`Document::redo`] refuse to run while one is open.
pub fn undo_redo(
    doc: &mut Document,
    state: &mut ExState,
    undo: bool,
) -> Result<Vec<Effect>, String> {
    doc.end_undo_group();
    let moved = if undo { doc.undo() } else { doc.redo() };
    doc.begin_undo_group();
    if !moved {
        let message = if undo {
            "Already at oldest change"
        } else {
            "Already at newest change"
        };
        return Ok(vec![Effect::Message(message.to_string())]);
    }
    state.current_line = state.current_line.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
}

/// `:k{x}` and `:ma[rk] {x}` — records `range`'s last line as mark `x`
/// ([`ExState::marks`]), read back by a later `'x` address
/// ([`super::range::LineRef::Mark`]).
pub fn set_mark(
    name: char,
    range: &LineRange,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (_, line) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    state.marks.insert(name, line);
    Ok(Vec::new())
}

/// [`set_mark`], for `:ma[rk] {x}`'s space-separated spelling — `:k{x}`
/// glues `x` straight onto the command name instead, so it calls
/// [`set_mark`] directly from [`super::command::execute_inner`].
pub fn set_mark_command(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let name = args
        .trim()
        .chars()
        .next()
        .ok_or_else(|| "E488: Trailing characters: mark name required".to_string())?;
    set_mark(name, range, state, doc)
}

/// Parses `:d`/`:y`'s trailing `[x] [count]`: an optional single-character
/// register name (any non-digit — `_` for the black hole, `A`-`Z` to
/// append) followed by an optional `[count]`.
fn parse_register_and_count(args: &str) -> Result<(Option<char>, Option<usize>), String> {
    let mut tokens = args.split_whitespace();
    let mut register = None;
    let mut next = tokens.next();
    if let Some(tok) = next {
        let mut chars = tok.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            if !c.is_ascii_digit() {
                register = Some(c);
                next = tokens.next();
            }
        }
    }
    let count = match next {
        Some(tok) => Some(
            tok.parse::<usize>()
                .map_err(|_| format!("E488: Trailing characters: {tok}"))?,
        ),
        None => None,
    };
    if tokens.next().is_some() {
        return Err(format!("E488: Trailing characters: {args}"));
    }
    Ok((register, count))
}

/// `:j`/`:>`/`:<`'s own trailing `[count]` — just a bare number, no
/// register.
fn parse_optional_count(args: &str) -> Result<Option<usize>, String> {
    let args = args.trim();
    if args.is_empty() {
        return Ok(None);
    }
    args.parse::<usize>()
        .map(Some)
        .map_err(|_| format!("E488: Trailing characters: {args}"))
}

/// [`super::substitute::substitute`]'s own `[count]` restart-the-range
/// rule, shared by every other builtin whose own `[count]` means the
/// same thing: forget `start`, and run `count` lines from `end` instead.
fn extend_by_count(
    doc: &Document,
    start: usize,
    end: usize,
    count: Option<usize>,
) -> (usize, usize) {
    match count {
        Some(count) if count > 0 => {
            let last = doc.line_count().saturating_sub(1);
            (end, (end + count - 1).min(last))
        }
        _ => (start, end),
    }
}

/// Writes `text` to register `name` (the unnamed register `"` when
/// `None`), appending to the lowercase register of the same letter
/// instead of overwriting it when `name` is uppercase (vim's own
/// "append" spelling), and mirrors the result into the unnamed register
/// too — `:d`/`:y` into a named register still updates `"` exactly like
/// one with no register named at all, so a plain `p` right after either
/// still pastes it back.
fn store_register(state: &mut ExState, name: Option<char>, text: String, linewise: bool) {
    let Some(name) = name else {
        state.registers.set_register('"', text, linewise);
        return;
    };
    let lower = name.to_ascii_lowercase();
    let stored = if name.is_ascii_uppercase() {
        let mut combined = state
            .registers
            .get_register(lower)
            .map(|(t, _)| t)
            .unwrap_or_default();
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&text);
        combined
    } else {
        text
    };
    state
        .registers
        .set_register(lower, stored.clone(), linewise);
    state.registers.set_register('"', stored, linewise);
}

/// `:t`/`:co[py] {dest}` — copies `range`'s lines to just after `dest`
/// (`dest` of `0` means "before the first line"), leaving the original in
/// place.
pub fn copy(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let dest = parse_destination(args, state, doc)?;
    let text = line_span_text(doc, start, end);
    let span = end as i64 - start as i64 + 1;
    insert_lines_after(doc, dest, &text)?;
    state.current_line =
        last_line_of_block(dest, span).min(doc.line_count().saturating_sub(1) as i64) as usize;
    Ok(Vec::new())
}

/// `:m[ove] {dest}` — moves `range`'s lines to just after `dest`, the same
/// destination syntax as [`copy`]. Errs if `dest` falls inside `range`
/// itself (vim's `E134`).
pub fn move_lines(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let dest = parse_destination(args, state, doc)?;
    if dest >= start as i64 && dest <= end as i64 {
        return Err("E134: Move lines into themselves".to_string());
    }
    let text = line_span_text(doc, start, end);
    let deleted = whole_lines_range(doc, start, end);
    doc.apply(Edit::delete(deleted))
        .map_err(|e| e.to_string())?;
    let span = end as i64 - start as i64 + 1;
    let adjusted_dest = if dest > end as i64 { dest - span } else { dest };
    insert_lines_after(doc, adjusted_dest, &text)?;
    state.current_line = last_line_of_block(adjusted_dest, span)
        .min(doc.line_count().saturating_sub(1) as i64) as usize;
    Ok(Vec::new())
}

/// The 0-based index of the last line of a `span`-line block just inserted
/// right after 0-based line `dest` (`dest < 0` meaning "before the first
/// line") — where the cursor lands after `:m`/`:t`, per vim.
fn last_line_of_block(dest: i64, span: i64) -> i64 {
    if dest < 0 {
        span - 1
    } else {
        dest + span
    }
}

/// `:norm[al][!] {keys}` — replays `keys` as Normal-mode input, once per
/// line in `range` (the current line alone when no range is given), each
/// time starting a fresh [`VimEngine`] with the cursor at that line's
/// column 0. Uses the same vim key notation as [`crate::keymap::mapping`]'s
/// mapping lhs/rhs (`<Esc>`, `<C-r>`, …) — see
/// [`crate::keymap::mapping::parse_key_sequence`].
pub fn normal(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    // Real vim's `!` suppresses mapping/abbreviation expansion while
    // replaying `keys`; this crate's `VimEngine` has neither yet, so
    // there's nothing for it to change.
    let _ = bang;
    let keys_text = args.strip_prefix(' ').unwrap_or(args);
    let keys = parse_key_sequence(keys_text);
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;

    let mut effects = Vec::new();
    doc.begin_undo_group();
    for line in start..=end {
        if line >= doc.line_count() {
            break;
        }
        let mut engine = VimEngine::new();
        engine.set_selections(Selections::cursor(Pos::new(line, 0)));
        for (key, mods) in &keys {
            for effect in engine.handle_key_mod(doc, &state.ctx, key.clone(), *mods) {
                match effect {
                    Effect::UndoGroupBegin | Effect::UndoGroupEnd => {}
                    other => effects.push(other),
                }
            }
        }
        // vim leaves the cursor wherever the *last* line's own replay left
        // it; each line gets a fresh `VimEngine`, so that has to be copied
        // back out explicitly rather than falling out of a shared one.
        state.current_line = engine
            .selections()
            .primary()
            .head
            .line
            .min(doc.line_count().saturating_sub(1));
    }
    doc.end_undo_group();
    Ok(effects)
}

/// Parses a `:m`/`:t` destination address — the same address grammar as a
/// range endpoint, except `0` names the line *before* the first (there's
/// no such line to resolve through [`range::resolve_address`], which
/// treats `0` and `1` identically).
fn parse_destination(args: &str, state: &ExState, doc: &Document) -> Result<i64, String> {
    let args = args.trim();
    if args.is_empty() {
        return Ok(state.current_line as i64);
    }
    let (addr, _) = range::parse_address(args);
    let Some(addr) = addr else {
        return Err(format!("E14: Invalid address: {args}"));
    };
    if addr.offset == 0 && matches!(addr.base, range::LineRef::Number(0)) {
        return Ok(-1);
    }
    range::resolve_address(&addr, state, doc).map(|line| line as i64)
}

/// The range spanning whole lines `start..=end`, extended to swallow
/// whichever adjacent newline keeps it from leaving a phantom empty line
/// behind: the one that follows the block, normally — or, when `end` is
/// the buffer's last line (so there's no following newline to remove) and
/// `start > 0`, the one that precedes it instead. Deleting the whole
/// buffer (`start == 0` and `end` the last line) has no newline to take
/// either way; `Document` always keeps at least one empty line.
fn whole_lines_range(doc: &Document, start: usize, end: usize) -> Range {
    if end + 1 < doc.line_count() {
        Range::new(Pos::new(start, 0), Pos::new(end + 1, 0))
    } else if start > 0 {
        Range::new(
            Pos::new(start - 1, doc.line_len(start - 1)),
            Pos::new(end, doc.line_len(end)),
        )
    } else {
        Range::new(Pos::new(start, 0), Pos::new(end, doc.line_len(end)))
    }
}

/// The text of lines `start..=end`, joined with `\n`, no trailing `\n`.
fn line_span_text(doc: &Document, start: usize, end: usize) -> String {
    (start..=end)
        .map(|line| doc.line(line).map(|c| c.into_owned()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Inserts `text` as whole line(s) right after 0-based line `dest`
/// (`dest < 0` means before the very first line).
fn insert_lines_after(doc: &mut Document, dest: i64, text: &str) -> Result<(), String> {
    if dest < 0 {
        doc.apply(Edit::insert(Pos::new(0, 0), format!("{text}\n")))
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    let dest = dest as usize;
    if dest + 1 < doc.line_count() {
        doc.apply(Edit::insert(Pos::new(dest + 1, 0), format!("{text}\n")))
            .map_err(|e| e.to_string())?;
    } else {
        let last = doc.line_count().saturating_sub(1);
        doc.apply(Edit::insert(
            Pos::new(last, doc.line_len(last)),
            format!("\n{text}"),
        ))
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;

    fn state() -> ExState {
        ExState::new()
    }

    #[test]
    fn global_deletes_every_matching_line_regardless_of_shifting() {
        let mut doc = Document::from_text("keep\ndrop\nkeep\ndrop\nkeep", UndoKind::Linear);
        let mut st = state();
        global(&LineRange::Default, "/drop/d", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "keep\nkeep\nkeep");
    }

    #[test]
    fn vglobal_runs_on_non_matching_lines() {
        let mut doc = Document::from_text("a\nbb\nc\ndd", UndoKind::Linear);
        let mut st = state();
        // `:v` on single-character lines (invert of `/../`, which matches
        // any line with at least one char — so it never matches a line
        // with none, making `:v/../d` a no-op here; instead delete lines
        // that do *not* contain two chars).
        global(&LineRange::Default, "/^..$/d", true, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "bb\ndd");
    }

    #[test]
    fn global_with_no_subcommand_messages_each_matching_line() {
        let mut doc = Document::from_text("x\nyes\nz\nyes", UndoKind::Linear);
        let mut st = state();
        let effects = global(&LineRange::Default, "/yes/", false, &mut st, &mut doc).unwrap();
        assert_eq!(
            effects,
            vec![
                Effect::Message("yes".to_string()),
                Effect::Message("yes".to_string())
            ]
        );
    }

    #[test]
    fn set_assigns_queries_and_toggles_host_context_options() {
        let mut ctx = HostContext::default();
        let effects = set_option(&mut ctx, "sw=2 et");
        assert!(effects.is_empty());
        assert_eq!(ctx.shiftwidth, 2);
        assert!(ctx.expandtab);

        let effects = set_option(&mut ctx, "noet");
        assert!(effects.is_empty());
        assert!(!ctx.expandtab);

        let effects = set_option(&mut ctx, "sw?");
        assert_eq!(effects, vec![Effect::Message("shiftwidth=2".to_string())]);
    }

    /// `:set ic` (`'ignorecase'`) was `E518: Unknown option` before every
    /// option the vim/VS Code engines already read through
    /// [`HostContext`] got its own `:set` token — every abbreviation in
    /// this test now assigns, toggles and queries cleanly.
    #[test]
    fn set_covers_every_option_the_engines_already_read() {
        let mut ctx = HostContext::default();
        assert!(set_option(&mut ctx, "sts=4").is_empty());
        assert_eq!(ctx.softtabstop, 4);
        assert!(set_option(&mut ctx, "sr").is_empty());
        assert!(ctx.shiftround);
        assert!(set_option(&mut ctx, "ic").is_empty());
        assert!(ctx.ignorecase);
        assert!(set_option(&mut ctx, "scs").is_empty());
        assert!(ctx.smartcase);
        assert!(set_option(&mut ctx, "nows").is_empty());
        assert!(!ctx.wrapscan);
        assert!(set_option(&mut ctx, "nf=octal,hex").is_empty());
        assert_eq!(ctx.nrformats, vec!["octal".to_string(), "hex".to_string()]);

        assert_eq!(
            set_option(&mut ctx, "ic?"),
            vec![Effect::Message("ignorecase".to_string())]
        );
        assert_eq!(
            set_option(&mut ctx, "nf?"),
            vec![Effect::Message("nrformats=octal,hex".to_string())]
        );
    }

    /// `'autoindent'` is a host hook rather than a plain field, so it
    /// needs its own `:set`/`:set no`/`:set !`/`:set ?` coverage distinct
    /// from [`apply_bool`]'s.
    #[test]
    #[allow(deprecated)] // reads the deprecated `HostContext::autoindent` field directly.
    fn set_ai_toggles_the_autoindent_hook() {
        let mut ctx = HostContext::default();
        assert!(ctx.autoindent.is_some(), "Neovim's own default is on");

        assert!(set_option(&mut ctx, "noai").is_empty());
        assert!(ctx.autoindent.is_none());
        assert_eq!(
            set_option(&mut ctx, "ai?"),
            vec![Effect::Message("noautoindent".to_string())]
        );

        assert!(set_option(&mut ctx, "ai!").is_empty());
        assert!(ctx.autoindent.is_some());
        assert_eq!(
            set_option(&mut ctx, "ai?"),
            vec![Effect::Message("autoindent".to_string())]
        );
    }

    fn host(name: &str, args: &[&str]) -> Effect {
        Effect::HostCommand(
            name.to_string(),
            args.iter().map(|a| a.to_string()).collect(),
        )
    }

    #[test]
    fn set_keymap_surfaces_the_keymap_command_ids() {
        let mut ctx = HostContext::default();
        assert_eq!(
            set_option(&mut ctx, "keymap=vim"),
            vec![host("keymap.set", &["vim"])]
        );
        assert_eq!(
            set_option(&mut ctx, "km=excel"),
            vec![host("keymap.set", &["excel"])]
        );
        assert_eq!(
            set_option(&mut ctx, "keymap!"),
            vec![host("keymap.toggle", &[])]
        );
        assert_eq!(
            set_option(&mut ctx, "invkeymap"),
            vec![host("keymap.toggle", &[])]
        );
        assert_eq!(
            set_option(&mut ctx, "keymap?"),
            vec![host("keymap.set", &[])]
        );
        assert_eq!(
            set_option(&mut ctx, "keymap"),
            vec![host("keymap.set", &[])]
        );
    }

    #[test]
    fn set_keymap_rejects_an_empty_value_and_the_no_form() {
        let mut ctx = HostContext::default();
        for token in ["keymap=", "nokeymap"] {
            let effects = set_option(&mut ctx, token);
            assert!(
                matches!(effects.as_slice(), [Effect::Message(m)] if m.starts_with("E474")),
                "{token}: {effects:?}"
            );
        }
    }

    #[test]
    fn set_keymap_mixes_with_ordinary_options_in_one_line() {
        let mut ctx = HostContext::default();
        let effects = set_option(&mut ctx, "sw=3 keymap=vim et");
        assert_eq!(effects, vec![host("keymap.set", &["vim"])]);
        assert_eq!(ctx.shiftwidth, 3);
        assert!(ctx.expandtab);
    }

    #[test]
    fn delete_removes_whole_lines_in_range() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("2,3");
        delete(&range, "", &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nd");
    }

    #[test]
    fn delete_through_the_last_line_leaves_no_phantom_empty_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("2,3");
        delete(&range, "", &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a");
        assert_eq!(doc.line_count(), 1);
    }

    #[test]
    fn copy_duplicates_lines_without_removing_the_original() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("1t3");
        copy(&range, &rest[1..], &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb\nc\na");
    }

    #[test]
    fn move_relocates_lines_after_the_destination() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("1m3");
        move_lines(&range, &rest[1..], &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "b\nc\na\nd");
    }

    #[test]
    fn move_into_its_own_range_is_rejected() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("1,2m1");
        let err = move_lines(&range, &rest[1..], &mut st, &mut doc).unwrap_err();
        assert!(err.contains("E134"));
    }

    #[test]
    fn move_to_zero_relocates_before_the_first_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("3m0");
        move_lines(&range, &rest[1..], &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "c\na\nb");
    }

    #[test]
    fn normal_runs_the_same_keys_on_every_line_in_range() {
        let mut doc = Document::from_text("abc\ndef\nghi", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("1,3norm x");
        normal(&range, &rest[4..], false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "bc\nef\nhi");
    }

    #[test]
    fn normal_understands_escape_notation() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        let mut st = state();
        normal(&LineRange::Default, " ihi<Esc>", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "hi");
    }

    use super::super::execute_line;

    #[test]
    fn yank_copies_into_the_unnamed_register_without_touching_the_buffer_or_cursor() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        st.current_line = 1;
        execute_line("y", &mut doc, &mut st);
        assert_eq!(doc.text(), "a\nb\nc");
        assert_eq!(st.current_line, 1);
        assert_eq!(
            st.registers.get_register('"'),
            Some(("b\n".to_string(), true))
        );
    }

    #[test]
    fn yank_into_a_named_register_also_mirrors_the_unnamed_one() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        execute_line("y a", &mut doc, &mut st);
        assert_eq!(
            st.registers.get_register('a'),
            Some(("a\n".to_string(), true))
        );
        assert_eq!(
            st.registers.get_register('"'),
            Some(("a\n".to_string(), true))
        );
    }

    #[test]
    fn an_uppercase_register_appends_rather_than_overwrites() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        execute_line("y a", &mut doc, &mut st);
        st.current_line = 1;
        execute_line("y A", &mut doc, &mut st);
        assert_eq!(
            st.registers.get_register('a'),
            Some(("a\nb\n".to_string(), true))
        );
    }

    #[test]
    fn delete_writes_the_removed_text_to_the_named_register() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        execute_line("d x", &mut doc, &mut st);
        assert_eq!(doc.text(), "b\nc");
        assert_eq!(
            st.registers.get_register('x'),
            Some(("a\n".to_string(), true))
        );
    }

    #[test]
    fn delete_into_the_black_hole_register_writes_nothing_anywhere() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        st.registers.set_register('"', "kept".to_string(), false);
        execute_line("d _", &mut doc, &mut st);
        assert_eq!(doc.text(), "b");
        assert_eq!(
            st.registers.get_register('"'),
            Some(("kept".to_string(), false)),
            "a black-hole delete must not touch the unnamed register"
        );
    }

    #[test]
    fn delete_with_a_count_removes_that_many_lines_from_the_ranges_end() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut st = state();
        execute_line("d 2", &mut doc, &mut st);
        assert_eq!(doc.text(), "c\nd");
    }

    #[test]
    fn put_inserts_the_named_registers_content_after_the_destination_line() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        st.registers.set_register('a', "x\ny".to_string(), true);
        execute_line("put a", &mut doc, &mut st);
        assert_eq!(doc.text(), "a\nx\ny\nb");
        assert_eq!(st.current_line, 2, "cursor lands on the last inserted line");
    }

    #[test]
    fn put_bang_inserts_before_the_destination_instead_of_after() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        st.registers.set_register('"', "x".to_string(), true);
        execute_line("put!", &mut doc, &mut st);
        assert_eq!(doc.text(), "x\na\nb");
    }

    #[test]
    fn zero_put_inserts_before_the_first_line() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        st.registers.set_register('"', "x".to_string(), true);
        execute_line("0put", &mut doc, &mut st);
        assert_eq!(doc.text(), "x\na\nb");
    }

    #[test]
    fn put_with_nothing_in_the_register_is_an_error() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        let effects = execute_line("put", &mut doc, &mut st);
        assert!(matches!(effects.as_slice(), [Effect::Message(m)] if m.contains("E353")));
    }

    #[test]
    fn join_with_no_range_or_count_joins_the_current_and_next_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        execute_line("j", &mut doc, &mut st);
        assert_eq!(doc.text(), "a b\nc");
        assert_eq!(st.current_line, 0);
    }

    #[test]
    fn join_bang_removes_the_newline_without_inserting_a_space() {
        let mut doc = Document::from_text("a\n  b", UndoKind::Linear);
        let mut st = state();
        execute_line("j!", &mut doc, &mut st);
        assert_eq!(doc.text(), "a  b");
    }

    #[test]
    fn join_with_an_explicit_range_joins_every_line_in_it() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        execute_line("1,3j", &mut doc, &mut st);
        assert_eq!(doc.text(), "a b c");
    }

    #[test]
    fn join_with_a_count_restarts_at_the_ranges_last_line() {
        let mut doc = Document::from_text("a\nb\nc\nd\ne", UndoKind::Linear);
        let mut st = state();
        execute_line("2j 3", &mut doc, &mut st);
        assert_eq!(doc.text(), "a\nb c d\ne");
        assert_eq!(st.current_line, 1);
    }

    #[test]
    fn shift_right_indents_by_one_shiftwidth_and_lands_on_the_last_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        st.ctx.shiftwidth = 4;
        st.ctx.tabstop = 4;
        st.ctx.expandtab = true;
        execute_line("2,3>", &mut doc, &mut st);
        assert_eq!(doc.text(), "a\n    b\n    c");
        assert_eq!(st.current_line, 2);
    }

    #[test]
    fn repeated_shift_characters_shift_that_many_levels() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        st.ctx.shiftwidth = 4;
        st.ctx.tabstop = 4;
        st.ctx.expandtab = true;
        execute_line(">>>", &mut doc, &mut st);
        assert_eq!(doc.text(), "            a");
    }

    #[test]
    fn shift_left_never_goes_past_column_zero() {
        let mut doc = Document::from_text("  a", UndoKind::Linear);
        let mut st = state();
        st.ctx.shiftwidth = 4;
        st.ctx.tabstop = 4;
        st.ctx.expandtab = true;
        execute_line("<", &mut doc, &mut st);
        assert_eq!(doc.text(), "a");
    }

    #[test]
    fn sort_defaults_to_the_whole_file_in_ascending_order() {
        let mut doc = Document::from_text("c\na\nb", UndoKind::Linear);
        let mut st = state();
        execute_line("sort", &mut doc, &mut st);
        assert_eq!(doc.text(), "a\nb\nc");
        assert_eq!(st.current_line, 0);
    }

    #[test]
    fn sort_bang_reverses_the_order() {
        let mut doc = Document::from_text("c\na\nb", UndoKind::Linear);
        let mut st = state();
        execute_line("sort!", &mut doc, &mut st);
        assert_eq!(doc.text(), "c\nb\na");
    }

    #[test]
    fn sort_u_removes_duplicates() {
        let mut doc = Document::from_text("b\na\nb", UndoKind::Linear);
        let mut st = state();
        execute_line("sort u", &mut doc, &mut st);
        assert_eq!(doc.text(), "a\nb");
    }

    #[test]
    fn sort_n_treats_lines_without_a_number_as_the_smallest() {
        let mut doc = Document::from_text("b\n2\na\n1", UndoKind::Linear);
        let mut st = state();
        execute_line("sort n", &mut doc, &mut st);
        assert_eq!(doc.text(), "b\na\n1\n2");
    }

    #[test]
    fn sort_with_a_range_only_touches_that_range() {
        let mut doc = Document::from_text("c\nb\na", UndoKind::Linear);
        let mut st = state();
        execute_line("2,3sort", &mut doc, &mut st);
        assert_eq!(doc.text(), "c\na\nb");
    }

    #[test]
    fn sort_by_pattern_keys_on_the_text_after_the_match_without_r() {
        let mut doc = Document::from_text("x2 b\nx1 a", UndoKind::Linear);
        let mut st = state();
        execute_line(r"sort /x\d /", &mut doc, &mut st);
        assert_eq!(doc.text(), "x1 a\nx2 b");
    }

    #[test]
    fn sort_by_pattern_with_r_keys_on_the_matched_text_itself() {
        let mut doc = Document::from_text("b 2\na 1", UndoKind::Linear);
        let mut st = state();
        execute_line(r"sort /\d/ r", &mut doc, &mut st);
        assert_eq!(doc.text(), "a 1\nb 2");
    }

    #[test]
    fn undo_and_redo_step_the_buffer_one_change_at_a_time() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        execute_line("s/a/b/", &mut doc, &mut st);
        assert_eq!(doc.text(), "b");
        execute_line("undo", &mut doc, &mut st);
        assert_eq!(doc.text(), "a");
        execute_line("redo", &mut doc, &mut st);
        assert_eq!(doc.text(), "b");
    }

    #[test]
    fn undo_past_the_oldest_change_reports_a_message() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut st = state();
        let effects = execute_line("undo", &mut doc, &mut st);
        assert_eq!(
            effects,
            vec![Effect::Message("Already at oldest change".to_string())]
        );
    }

    #[test]
    fn k_and_mark_set_a_named_mark_the_range_grammar_can_later_address() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut st = state();
        st.current_line = 1;
        execute_line("ka", &mut doc, &mut st);
        st.current_line = 3;
        execute_line("mark b", &mut doc, &mut st);
        execute_line("'a,'bd", &mut doc, &mut st);
        assert_eq!(doc.text(), "a");
    }

    #[test]
    fn a_bar_chains_a_second_substitute_onto_the_first() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut st = state();
        execute_line("s/a/x/|s/b/y/", &mut doc, &mut st);
        assert_eq!(doc.text(), "x y");
    }

    #[test]
    fn ampersand_repeats_the_last_substitute_without_its_flags() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut st = state();
        execute_line("s/a/b/g", &mut doc, &mut st);
        st.current_line = 1;
        // `&` alone drops the previous call's `g`, so only the first `a`
        // on this line changes.
        execute_line("&", &mut doc, &mut st);
        assert_eq!(doc.text(), "b b\nb a");
    }

    #[test]
    fn double_ampersand_keeps_the_previous_flags() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut st = state();
        execute_line("s/a/b/g", &mut doc, &mut st);
        st.current_line = 1;
        execute_line("&&", &mut doc, &mut st);
        assert_eq!(doc.text(), "b b\nb b");
    }
}
