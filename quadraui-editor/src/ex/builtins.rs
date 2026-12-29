//! The built-in verbs beyond `:s` (which lives in [`super::substitute`]):
//! `:g`/`:v`, `:noh`, `:set`, `:d`, `:m`, `:t`/`:co`, `:norm`, and
//! `:earlier`/`:later`.

use quadraui_text::{Edit, Effect, Pos, Range, Selections, TextBuffer};
use quadraui_vim::vim_regex::{self, Compiled};
use quadraui_vim::{default_autoindent, HostContext, VimEngine};

use crate::document::Document;
use crate::keymap::mapping::parse_key_sequence;
use crate::keymap::KeymapCommand;

use super::command;
use super::range::{self, LineRange};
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

/// `:d[elete]` — deletes every whole line in `range`.
pub fn delete(
    range: &LineRange,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let edit_range = whole_lines_range(doc, start, end);
    doc.apply(Edit::delete(edit_range))
        .map_err(|e| e.to_string())?;
    state.current_line = start.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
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
        delete(&range, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nd");
    }

    #[test]
    fn delete_through_the_last_line_leaves_no_phantom_empty_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("2,3");
        delete(&range, &mut st, &mut doc).unwrap();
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
}
