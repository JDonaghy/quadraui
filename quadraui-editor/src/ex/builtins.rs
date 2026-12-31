//! The built-in verbs beyond `:s` (which lives in [`super::substitute`]):
//! `:g`/`:v`, `:noh`, `:set`, `:d`, `:m`, `:t`/`:co`, `:norm`, `:j`/`:join`,
//! `:>`/`:<`, `:sort`, `:y`/`:pu`, `:earlier`/`:later`, and `:ma[rk]`
//! (`:k`'s own dispatch pre-check in [`super::command`] shares [`set_mark`]).

use std::cmp::Ordering;

use quadraui_text::{Edit, Effect, Pos, Range, RegisterStore, Selections, TextBuffer};
use quadraui_vim::vim_regex::{self, Compiled};
use quadraui_vim::{HostContext, VimEngine};

use crate::document::Document;
use crate::keymap::mapping::parse_key_sequence;
use crate::keymap::KeymapCommand;
use crate::view_option::{ViewOption, ViewOptionCommand};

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
    registers: &mut dyn RegisterStore,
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
        let sub_effects = command::execute_inner(subcmd, doc, &mut line_state, registers)?;
        state.last_pattern = line_state.last_pattern;
        state.last_substitution = line_state.last_substitution;
        state.ctx = line_state.ctx;
        // vim leaves the cursor wherever the *last* matched line's own
        // sub-command left it — each line's sub-command runs against its
        // own throwaway `ExState`, so that has to come back out here too.
        state.current_line = line_state.current_line;
        // Only the last line's own cursor jump survives (the cursor ends
        // where that one left it), so a `:g/pat/s//x/` adds a single
        // jumplist entry rather than one per matched line.
        if sub_effects
            .iter()
            .any(|e| matches!(e, Effect::Jump { file: None, .. }))
        {
            effects.retain(|e| !matches!(e, Effect::Jump { file: None, .. }));
        }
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
/// `keymap` (alias `km`) and the boolean `number`/`nu`/`wrap` are the
/// options that are not [`HostContext`] fields: which keymap drives a
/// view, its line-number gutter and its soft wrap all belong to the host,
/// so each of their tokens surfaces in order as an [`Effect::HostCommand`]
/// carrying a [`KeymapCommand`]'s or [`ViewOptionCommand`]'s id — see
/// [`keymap_token`]/[`view_option_token`].
pub fn set_option(ctx: &mut HostContext, args: &str) -> Vec<Effect> {
    let mut effects = Vec::new();
    for token in args.split_whitespace() {
        if let Some(result) = keymap_token(token) {
            effects.push(match result {
                Ok(cmd) => cmd.to_effect(),
                Err(message) => Effect::Message(message),
            });
            continue;
        }
        if let Some(result) = view_option_token(token) {
            effects.push(match result {
                Ok(cmd) => cmd.to_effect(),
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

/// Maps one `:set` token naming `number`/`nu` or `wrap` onto the
/// [`ViewOptionCommand`] it requests; `None` when the token names some
/// other option.
///
/// Both behave like any other boolean option
/// ([`SetAction`]'s own four forms, same as [`apply_bool`]): a bare
/// `number`/`wrap` turns it on, `nonumber`/`nowrap` turns it off,
/// `number!`/`invnumber`/`wrap!`/`invwrap` toggles it, and
/// `number?`/`wrap?` queries it. `number=`/`wrap=` (an assignment, which
/// neither option takes) is `E474`.
fn view_option_token(token: &str) -> Option<Result<ViewOptionCommand, String>> {
    let (name, action) = classify_token(token);
    let option = match name {
        "number" | "nu" => ViewOption::Number,
        "wrap" => ViewOption::Wrap,
        _ => return None,
    };
    Some(match action {
        SetAction::SetBool(value) => Ok(ViewOptionCommand::Set(option, value)),
        SetAction::Default => Ok(ViewOptionCommand::Set(option, true)),
        SetAction::Toggle => Ok(ViewOptionCommand::Toggle(option)),
        SetAction::Query => Ok(ViewOptionCommand::Query(option)),
        SetAction::Assign(v) => Err(format!("E474: Invalid argument: {name}={v}")),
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
        "autoindent" => apply_bool(&mut ctx.autoindent, "autoindent", action),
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

/// `:d[elete] [x] [count]` — deletes every whole line in `range` into
/// register `x` (the unnamed register when omitted), replayed as
/// `"x{n}dd` through a throwaway [`VimEngine`] so the delete lands in
/// `registers` under exactly the rules Normal mode `dd` uses (`""`
/// mirrors it, `"1`-`"9` shift, an uppercase name appends, `"_`
/// discards). A trailing `count` re-anchors the span the way
/// [`apply_count`] describes.
pub fn delete(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
    registers: &mut dyn RegisterStore,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let (register, count) = parse_register_and_count(args)?;
    let (start, end) = apply_count(start, end, count, doc);
    let keys = format!("{}{}dd", register_prefix(register), end - start + 1);
    let (effects, _) = replay_keys(start, &keys, state, doc, registers);
    state.current_line = start.min(doc.line_count().saturating_sub(1));
    Ok(effects)
}

/// `:y[ank] [x] [count]` — yanks every whole line in `range` into
/// register `x` (the unnamed register and `"0` when omitted), replayed as
/// `"x{n}yy` through a throwaway [`VimEngine`] for the same reason
/// [`delete`] replays `dd`. Leaves the cursor where it was, as vim does.
pub fn yank(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
    registers: &mut dyn RegisterStore,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let (register, count) = parse_register_and_count(args)?;
    let (start, end) = apply_count(start, end, count, doc);
    let keys = format!("{}{}yy", register_prefix(register), end - start + 1);
    let (effects, _) = replay_keys(start, &keys, state, doc, registers);
    Ok(effects)
}

/// `:[line]pu[t][!] [x]` — puts register `x` (the unnamed register when
/// omitted) as whole lines after `line` (the current line by default;
/// `0` means before the first line), or before it with `!`. The register's
/// own shape is ignored: a charwise or blockwise register still goes in
/// as lines, one per `\n`-separated row (`:h :put`). `"_` puts one empty
/// line. The cursor lands on the last inserted line.
pub fn put(
    range: &LineRange,
    args: &str,
    before: bool,
    state: &mut ExState,
    doc: &mut Document,
    registers: &mut dyn RegisterStore,
) -> Result<Vec<Effect>, String> {
    let args = args.trim();
    let mut chars = args.chars();
    let name = chars.next().unwrap_or('"');
    if !chars.as_str().trim().is_empty() {
        return Err(format!("E488: Trailing characters: {}", chars.as_str()));
    }
    let text = if name == '_' {
        String::new()
    } else {
        match registers.get_register(name) {
            Some((text, linewise)) if linewise || !text.is_empty() => text,
            _ => return Err(format!("E353: Nothing in register {name}")),
        }
    };
    let text = text.strip_suffix('\n').unwrap_or(&text);

    let target = if final_address(range).is_some_and(is_line_zero) {
        -1
    } else {
        let (_, end) =
            range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
        end as i64
    };
    let dest = if before { (target - 1).max(-1) } else { target };
    let span = text.split('\n').count() as i64;
    insert_lines_after(doc, dest, text)?;
    state.current_line =
        last_line_of_block(dest, span).min(doc.line_count().saturating_sub(1) as i64) as usize;
    Ok(Vec::new())
}

/// `:[range]ma[rk] {a-zA-Z}` — sets mark `{a-zA-Z}` on `range`'s last line
/// (default: the current line), through [`set_mark`]. `args` is the single
/// mark name, with optional leading/trailing whitespace and nothing else
/// (`:h :mark`'s own grammar has no other argument).
pub fn mark(
    range: &LineRange,
    args: &str,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let args = args.trim();
    let mut chars = args.chars();
    let name = chars
        .next()
        .ok_or_else(|| "E471: Argument required".to_string())?;
    if !name.is_ascii_alphabetic() {
        return Err("E191: Argument must be a letter or forward/backward quote".to_string());
    }
    let trailing = chars.as_str().trim();
    if !trailing.is_empty() {
        return Err(format!("E488: Trailing characters: {trailing}"));
    }
    set_mark(range, name, state, doc)
}

/// Sets mark `name` on `range`'s last line (default: the current line),
/// column 0 — shared by [`mark`] (`:ma[rk] {x}`) and
/// [`super::command::dispatch`]'s own pre-check for `:k{x}`, which packs
/// the mark name directly against the command letter instead of taking it
/// as a separate argument.
///
/// Replaces any mark this document already holds under `name`, the same
/// way Normal mode's own `m{a-zA-Z}` replaces its own — the old
/// [`crate::document::MarkSet`] entry is removed outright rather than left
/// to dangle under a [`crate::document::MarkId`] [`ExState::named_marks`]
/// no longer points at.
pub(super) fn set_mark(
    range: &LineRange,
    name: char,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (_, line) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    if let Some(old) = state.named_marks.remove(&name) {
        doc.remove_mark(old);
    }
    let id = doc.insert_mark(Range::at(Pos::new(line, 0)), None);
    state.named_marks.insert(name, id);
    Ok(Vec::new())
}

/// The address a range ends on — what `:put` puts after — or `None` for
/// [`LineRange::Default`].
fn final_address(range: &LineRange) -> Option<&range::Address> {
    match range {
        LineRange::Default => None,
        LineRange::Single(addr) | LineRange::Pair(_, addr, _) => Some(addr),
    }
}

/// Is `addr` a bare `0` — the line before the first, which
/// [`range::resolve_address`] itself folds into line 1?
fn is_line_zero(addr: &range::Address) -> bool {
    addr.offset == 0 && matches!(addr.base, range::LineRef::Number(0))
}

/// Splits `:y`/`:d`'s `[x] [count]` argument: a leading register name
/// (any name Normal mode `"x` could write — a letter, `"`, `-`, `_`, `+`,
/// `*`; never a digit, which starts the count instead, as in vim's own
/// `EX_COUNT` commands) and then an optional positive count.
fn parse_register_and_count(args: &str) -> Result<(Option<char>, Option<usize>), String> {
    let mut rest = args.trim_start();
    let mut register = None;
    if let Some(c) = rest.chars().next() {
        if c.is_ascii_alphabetic() || matches!(c, '"' | '-' | '_' | '+' | '*') {
            register = Some(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    let rest = rest.trim();
    if rest.is_empty() {
        return Ok((register, None));
    }
    let count: usize = rest
        .parse()
        .map_err(|_| format!("E488: Trailing characters: {rest}"))?;
    if count == 0 {
        return Err("E939: Positive count required".to_string());
    }
    Ok((register, Some(count)))
}

/// Vim's `EX_COUNT` rule for a trailing count (`:h :d`): the span starts
/// at `range`'s last line and covers `count` lines, clamped to the
/// buffer's end. Without a count the span is `start..=end` unchanged.
fn apply_count(start: usize, end: usize, count: Option<usize>, doc: &Document) -> (usize, usize) {
    match count {
        None => (start, end),
        Some(count) => {
            let last = doc.line_count().saturating_sub(1);
            (end, (end + count - 1).min(last))
        }
    }
}

/// `"x` for a named register, nothing for the unnamed default.
fn register_prefix(register: Option<char>) -> String {
    register.map(|c| format!("\"{c}")).unwrap_or_default()
}

/// Replays `keys` (vim key notation — see
/// [`crate::keymap::mapping::parse_key_sequence`]) as Normal-mode input
/// through a fresh [`VimEngine`] whose cursor starts at `line`'s column
/// 0, reading and writing `registers`, all inside one nested undo group.
/// Returns the engine's effects (minus its own undo-group markers, which
/// the group already covers) and the engine itself, for a caller that
/// wants the cursor it ended on.
fn replay_keys(
    line: usize,
    keys: &str,
    state: &ExState,
    doc: &mut Document,
    mut registers: &mut dyn RegisterStore,
) -> (Vec<Effect>, VimEngine) {
    let keys = parse_key_sequence(keys);
    let mut engine = VimEngine::new();
    engine.set_selections(Selections::cursor(Pos::new(line, 0)));
    let mut effects = Vec::new();
    doc.begin_undo_group();
    for (key, mods) in &keys {
        for effect in engine.handle_key_mod_with_registers(
            doc,
            &state.ctx,
            &mut registers,
            key.clone(),
            *mods,
        ) {
            match effect {
                Effect::UndoGroupBegin | Effect::UndoGroupEnd => {}
                other => effects.push(other),
            }
        }
    }
    doc.end_undo_group();
    (effects, engine)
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
    mut registers: &mut dyn RegisterStore,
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
            for effect in engine.handle_key_mod_with_registers(
                doc,
                &state.ctx,
                &mut registers,
                key.clone(),
                *mods,
            ) {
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

/// `:[range]j[oin][!] [count]` — joins every line in `range` into one,
/// replayed through a throwaway [`VimEngine`]'s own `J`/`gJ` (`!` picks
/// `gJ`, vim's own no-space join) rather than a copy of their join-spacing
/// rules (`:h J`'s blank-line/`)`/sentence-end cases, `'joinspaces'`).
///
/// With no trailing `count` in `args`, the join starts at `range`'s first
/// line and covers every line in it (a minimum of two — the default
/// `range` with no range at all, `(current_line, current_line)`, is
/// exactly one line, so this is also where `:join`'s own "join the
/// current and next line" default comes from). A trailing `count`
/// overrides that span: it starts at `range`'s *last* line instead and
/// covers `count` lines total (`:h :join`) — the same "trailing count
/// anchors the other end" convention Normal mode `J`'s own count uses,
/// just anchored at the range's last line rather than the cursor.
pub fn join(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (start, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let trimmed = args.trim();
    let (join_line, total) = if trimmed.is_empty() {
        (start, (end - start + 1).max(2))
    } else {
        let count: usize = trimmed
            .parse()
            .map_err(|_| format!("E474: Invalid argument: {trimmed}"))?;
        (end, count.max(2))
    };
    if join_line + 1 >= doc.line_count() {
        return Ok(Vec::new());
    }

    let keys_text = format!("{total}{}", if bang { "gJ" } else { "J" });
    let keys = parse_key_sequence(&keys_text);
    let mut engine = VimEngine::new();
    engine.set_selections(Selections::cursor(Pos::new(join_line, 0)));

    let mut effects = Vec::new();
    doc.begin_undo_group();
    for (key, mods) in &keys {
        for effect in engine.handle_key_mod(doc, &state.ctx, key.clone(), *mods) {
            match effect {
                Effect::UndoGroupBegin | Effect::UndoGroupEnd => {}
                other => effects.push(other),
            }
        }
    }
    doc.end_undo_group();
    state.current_line = engine
        .selections()
        .primary()
        .head
        .line
        .min(doc.line_count().saturating_sub(1));
    Ok(effects)
}

/// `:>`/`:<[levels]][range] [count]` — shifts every line in `range` by one
/// `'shiftwidth'` per repeated `>`/`<` character the command was written
/// with (`levels` — `:>>>` is three), right when `right`, left otherwise.
///
/// With no trailing `count` in `args`, the shifted span is exactly
/// `range`. A trailing `count` overrides it: the span starts at `range`'s
/// *last* line and covers `count` lines total (`:h :>`), independent of
/// `range`'s own start — the same `EX_COUNT` rule vim's `do_one_cmd`
/// applies to every count-taking ex command (`ea.line1 = ea.line2;
/// ea.line2 += n - 1;`). Unlike Normal mode `>>`'s own cursor rule (always
/// the shifted span's *first* line — [`quadraui_vim::shift_lines_buffer`]
/// has no cursor opinion of its own to inherit that from), the ex command
/// leaves the cursor on the shifted span's *last* line.
pub fn shift(
    range: &LineRange,
    args: &str,
    right: bool,
    levels: usize,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let (mut start, mut end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    let trimmed = args.trim();
    if !trimmed.is_empty() {
        let count: usize = trimmed
            .parse()
            .map_err(|_| format!("E474: Invalid argument: {trimmed}"))?;
        if count == 0 {
            return Err("E939: Positive count required".to_string());
        }
        start = end;
        end = start + count - 1;
    }
    end = end.min(doc.line_count().saturating_sub(1));

    quadraui_vim::shift_lines_buffer(doc, &state.ctx, start, end, right, levels);
    state.current_line = end.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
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
/// behind — the one that follows the block, normally — or, when `end` is
/// the buffer's last line (so there's no following newline to remove) and
/// `start > 0`, the one that precedes it instead — plus the prefix/suffix
/// a replacement insert at that same range's start needs to put back
/// whichever one of those this took (`""`/`"\n"` either way around, never
/// both): [`whole_lines_range`]'s delete-only callers (`delete`, and the
/// delete half of `move_lines`/`copy`'s own relocation) just discard
/// them, [`replace_whole_lines`] does not. Deleting the whole buffer
/// (`start == 0` and `end` the last line) has no newline to take either
/// way; `Document` always keeps at least one empty line.
fn whole_lines_edit(
    doc: &Document,
    start: usize,
    end: usize,
) -> (Range, &'static str, &'static str) {
    if end + 1 < doc.line_count() {
        (
            Range::new(Pos::new(start, 0), Pos::new(end + 1, 0)),
            "",
            "\n",
        )
    } else if start > 0 {
        (
            Range::new(
                Pos::new(start - 1, doc.line_len(start - 1)),
                Pos::new(end, doc.line_len(end)),
            ),
            "\n",
            "",
        )
    } else {
        (
            Range::new(Pos::new(start, 0), Pos::new(end, doc.line_len(end))),
            "",
            "",
        )
    }
}

/// The range spanning whole lines `start..=end` — see [`whole_lines_edit`]
/// for which adjacent newline it swallows and why.
fn whole_lines_range(doc: &Document, start: usize, end: usize) -> Range {
    whole_lines_edit(doc, start, end).0
}

/// Replaces whole lines `start..=end` with `text` (`\n`-joined lines, no
/// trailing `\n`) in place — [`sort`]'s own edit.
fn replace_whole_lines(
    doc: &mut Document,
    start: usize,
    end: usize,
    text: &str,
) -> Result<(), String> {
    let (range, prefix, suffix) = whole_lines_edit(doc, start, end);
    let pos = range.start;
    doc.apply(Edit::delete(range)).map_err(|e| e.to_string())?;
    doc.apply(Edit::insert(pos, format!("{prefix}{text}{suffix}")))
        .map_err(|e| e.to_string())?;
    Ok(())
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

/// `:[range]sort[!] [i][u][r][n] [/{pattern}/]` — sorts `range` (the whole
/// file when no range is given, `:h :sort`) by comparing each line's *sort
/// key*: the matched text itself when a `/pattern/` is given with the `r`
/// flag, the text following the match when a `/pattern/` is given without
/// it, or the whole line when no `/pattern/` is given at all. `i` compares
/// that key case-insensitively; `n` compares the first decimal number
/// found in it instead of the key's text, with every key that has none
/// sorting before every key that does (and keeping its own original
/// relative order there, same as any other tie — [`Vec::sort_by`] is
/// stable). `u` then collapses each run of keys that compare equal down to
/// its first line. `!` reverses the comparison itself rather than the
/// final order, so a tie's relative order survives `!` exactly as it
/// survives the unreversed sort.
pub fn sort(
    range: &LineRange,
    args: &str,
    bang: bool,
    state: &mut ExState,
    doc: &mut Document,
) -> Result<Vec<Effect>, String> {
    let opts = parse_sort_args(args)?;
    let pattern = match &opts.pattern {
        Some(pat) => Some(vim_regex::compile_with_keyword_class(
            pat,
            false,
            false,
            false,
            "",
            None,
            ("0-9A-Za-z_", "A-Za-z_"),
            true,
        )?),
        None => None,
    };

    let whole_file = (0, doc.line_count().saturating_sub(1));
    let (start, end) = range::resolve_range(range, whole_file, state, doc)?;

    let mut lines: Vec<String> = (start..=end)
        .map(|line| doc.line(line).map(|c| c.into_owned()).unwrap_or_default())
        .collect();

    lines.sort_by(|a, b| {
        let ord = compare_sort_keys(a, b, &opts, pattern.as_ref());
        if bang {
            ord.reverse()
        } else {
            ord
        }
    });
    if opts.unique {
        lines.dedup_by(|a, b| compare_sort_keys(a, b, &opts, pattern.as_ref()) == Ordering::Equal);
    }

    let new_text = lines.join("\n");
    replace_whole_lines(doc, start, end, &new_text)?;
    state.current_line = start.min(doc.line_count().saturating_sub(1));
    Ok(Vec::new())
}

#[derive(Default)]
struct SortOptions {
    ignore_case: bool,
    unique: bool,
    use_match: bool,
    numeric: bool,
    pattern: Option<String>,
}

/// Parses `:sort`'s own argument grammar: any mix of single-letter flags
/// (`i`/`u`/`r`/`n`, combined in one token or spread across several) and
/// one `/{pattern}/`-shaped delimited pattern, in either order and
/// separated by whitespace outside the pattern's own delimiters — the same
/// delimiter scheme [`split_delimited`] already gives `:s`/`:g`.
fn parse_sort_args(args: &str) -> Result<SortOptions, String> {
    let mut opts = SortOptions::default();
    let mut rest = args.to_string();
    loop {
        let trimmed = rest.trim_start().to_string();
        let Some(c) = trimmed.chars().next() else {
            break;
        };
        if c.is_alphanumeric() {
            let end = trimmed
                .find(|ch: char| !ch.is_alphanumeric())
                .unwrap_or(trimmed.len());
            let token = &trimmed[..end];
            for flag in token.chars() {
                match flag {
                    'i' => opts.ignore_case = true,
                    'u' => opts.unique = true,
                    'r' => opts.use_match = true,
                    'n' => opts.numeric = true,
                    other => return Err(format!("E474: Invalid argument: {other}")),
                }
            }
            rest = trimmed[end..].to_string();
        } else {
            let delim = c;
            let body = &trimmed[delim.len_utf8()..];
            let parts = split_delimited(body, delim, 2);
            opts.pattern = Some(parts.first().cloned().unwrap_or_default());
            rest = parts.get(1).cloned().unwrap_or_default();
        }
    }
    Ok(opts)
}

/// The sort key `:sort` compares `line` by — see [`sort`]'s own doc for
/// how `opts.pattern`/`opts.use_match` pick it.
fn sort_key(line: &str, opts: &SortOptions, pattern: Option<&Compiled>) -> String {
    match pattern {
        None => line.to_string(),
        Some(compiled) => match compiled.captures(line) {
            Some(caps) => {
                let (s, e) = compiled.span(&caps);
                if opts.use_match {
                    line[s..e].to_string()
                } else {
                    line[e..].to_string()
                }
            }
            None => String::new(),
        },
    }
}

/// The first decimal number (with an immediately preceding `-` counted as
/// part of it) found anywhere in `s`, or `None` when it has none —
/// `opts.numeric`'s own comparison key.
fn first_number(s: &str) -> Option<i64> {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = if i > 0 && chars[i - 1] == '-' {
                i - 1
            } else {
                i
            };
            let mut end = i;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            let text: String = chars[start..end].iter().collect();
            return text.parse().ok();
        }
        i += 1;
    }
    None
}

fn compare_sort_keys(a: &str, b: &str, opts: &SortOptions, pattern: Option<&Compiled>) -> Ordering {
    let ka = sort_key(a, opts, pattern);
    let kb = sort_key(b, opts, pattern);
    if opts.numeric {
        return match (first_number(&ka), first_number(&kb)) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => x.cmp(&y),
        };
    }
    if opts.ignore_case {
        ka.to_lowercase().cmp(&kb.to_lowercase())
    } else {
        ka.cmp(&kb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;
    use crate::registers::Registers;

    fn state() -> ExState {
        ExState::new()
    }

    #[test]
    fn global_deletes_every_matching_line_regardless_of_shifting() {
        let mut doc = Document::from_text("keep\ndrop\nkeep\ndrop\nkeep", UndoKind::Linear);
        let mut st = state();
        global(
            &LineRange::Default,
            "/drop/d",
            false,
            &mut st,
            &mut doc,
            &mut Registers::new(),
        )
        .unwrap();
        assert_eq!(doc.text(), "keep\nkeep\nkeep");
    }

    #[test]
    fn global_substitute_reports_only_the_last_lines_cursor_jump() {
        let mut doc = Document::from_text("a\nx\na\na", UndoKind::Linear);
        let mut st = state();
        let effects = global(
            &LineRange::Default,
            "/a/s/a/b/",
            false,
            &mut st,
            &mut doc,
            &mut Registers::new(),
        )
        .unwrap();
        assert_eq!(doc.text(), "b\nx\nb\nb");
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: Pos::new(3, 0)
            }]
        );
    }

    #[test]
    fn vglobal_runs_on_non_matching_lines() {
        let mut doc = Document::from_text("a\nbb\nc\ndd", UndoKind::Linear);
        let mut st = state();
        // `:v` on single-character lines (invert of `/../`, which matches
        // any line with at least one char — so it never matches a line
        // with none, making `:v/../d` a no-op here; instead delete lines
        // that do *not* contain two chars).
        global(
            &LineRange::Default,
            "/^..$/d",
            true,
            &mut st,
            &mut doc,
            &mut Registers::new(),
        )
        .unwrap();
        assert_eq!(doc.text(), "bb\ndd");
    }

    #[test]
    fn global_with_no_subcommand_messages_each_matching_line() {
        let mut doc = Document::from_text("x\nyes\nz\nyes", UndoKind::Linear);
        let mut st = state();
        let effects = global(
            &LineRange::Default,
            "/yes/",
            false,
            &mut st,
            &mut doc,
            &mut Registers::new(),
        )
        .unwrap();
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

    /// `:set ai`/`:set noai`/`:set ai!`/`:set ai?` drive
    /// [`HostContext::autoindent`] through its short name.
    #[test]
    fn set_ai_toggles_autoindent() {
        let mut ctx = HostContext::default();
        assert!(ctx.autoindent, "Neovim's own default is on");

        assert!(set_option(&mut ctx, "noai").is_empty());
        assert!(!ctx.autoindent);
        assert_eq!(
            set_option(&mut ctx, "ai?"),
            vec![Effect::Message("noautoindent".to_string())]
        );

        assert!(set_option(&mut ctx, "ai!").is_empty());
        assert!(ctx.autoindent);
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

    /// `:set number`/`:set nu`/`:set wrap` and every other boolean form
    /// each surface as a [`ViewOptionCommand`] through [`Effect::HostCommand`]
    /// — they were `E518: Unknown option` before `number`/`wrap` had their
    /// own `:set` token.
    #[test]
    fn set_number_and_wrap_surface_every_boolean_form() {
        let mut ctx = HostContext::default();
        assert_eq!(
            set_option(&mut ctx, "number"),
            vec![host("view.number", &["true"])]
        );
        assert_eq!(
            set_option(&mut ctx, "nu"),
            vec![host("view.number", &["true"])]
        );
        assert_eq!(
            set_option(&mut ctx, "nonumber"),
            vec![host("view.number", &["false"])]
        );
        assert_eq!(
            set_option(&mut ctx, "number!"),
            vec![host("view.number", &["toggle"])]
        );
        assert_eq!(
            set_option(&mut ctx, "invnumber"),
            vec![host("view.number", &["toggle"])]
        );
        assert_eq!(
            set_option(&mut ctx, "number?"),
            vec![host("view.number", &[])]
        );

        assert_eq!(
            set_option(&mut ctx, "wrap"),
            vec![host("view.wrap", &["true"])]
        );
        assert_eq!(
            set_option(&mut ctx, "nowrap"),
            vec![host("view.wrap", &["false"])]
        );
        assert_eq!(
            set_option(&mut ctx, "wrap!"),
            vec![host("view.wrap", &["toggle"])]
        );
        assert_eq!(
            set_option(&mut ctx, "invwrap"),
            vec![host("view.wrap", &["toggle"])]
        );
        assert_eq!(set_option(&mut ctx, "wrap?"), vec![host("view.wrap", &[])]);
    }

    #[test]
    fn set_number_rejects_an_assignment() {
        let mut ctx = HostContext::default();
        let effects = set_option(&mut ctx, "number=on");
        assert!(
            matches!(effects.as_slice(), [Effect::Message(m)] if m.starts_with("E474")),
            "{effects:?}"
        );
    }

    /// `:set nu wrap sw=2`, in order: the two view options surface as
    /// host commands in the order they were typed, and the ordinary
    /// [`HostContext`] option in between them is applied straight to
    /// `ctx` with no effect of its own.
    #[test]
    fn set_nu_wrap_sw_mixes_view_options_with_an_ordinary_one_in_order() {
        let mut ctx = HostContext::default();
        let effects = set_option(&mut ctx, "nu wrap sw=2");
        assert_eq!(
            effects,
            vec![host("view.number", &["true"]), host("view.wrap", &["true"]),]
        );
        assert_eq!(ctx.shiftwidth, 2);
    }

    /// A made-up option still answers `E518`: `number`/`wrap` don't widen
    /// what `:set` accepts beyond those two names.
    #[test]
    fn set_unknown_option_still_answers_e518() {
        let mut ctx = HostContext::default();
        let effects = set_option(&mut ctx, "bogusoption");
        assert_eq!(
            effects,
            vec![Effect::Message(
                "E518: Unknown option: bogusoption".to_string()
            )]
        );
    }

    #[test]
    fn delete_removes_whole_lines_in_range() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("2,3");
        delete(&range, "", &mut st, &mut doc, &mut Registers::new()).unwrap();
        assert_eq!(doc.text(), "a\nd");
    }

    #[test]
    fn delete_through_the_last_line_leaves_no_phantom_empty_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        let (range, _) = range::parse_range("2,3");
        delete(&range, "", &mut st, &mut doc, &mut Registers::new()).unwrap();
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
        normal(
            &range,
            &rest[4..],
            false,
            &mut st,
            &mut doc,
            &mut Registers::new(),
        )
        .unwrap();
        assert_eq!(doc.text(), "bc\nef\nhi");
    }

    #[test]
    fn normal_understands_escape_notation() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        let mut st = state();
        normal(
            &LineRange::Default,
            " ihi<Esc>",
            false,
            &mut st,
            &mut doc,
            &mut Registers::new(),
        )
        .unwrap();
        assert_eq!(doc.text(), "hi");
    }

    #[test]
    fn join_with_no_range_joins_the_current_and_next_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut st = state();
        join(&LineRange::Default, "", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a b\nc");
        assert_eq!(st.current_line, 0);
    }

    #[test]
    fn join_with_a_count_anchors_at_the_ranges_last_line() {
        // `:2j 3` — matches the corpus's own "ex:j with range and count".
        let mut doc = Document::from_text("a\nb\nc\nd\ne", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("2j 3");
        join(&range, &rest[1..], false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb c d\ne");
        assert_eq!(st.current_line, 1);
    }

    #[test]
    fn join_bang_inserts_no_space() {
        let mut doc = Document::from_text("a\n  b", UndoKind::Linear);
        let mut st = state();
        join(&LineRange::Default, "", true, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a  b");
    }

    #[test]
    fn shift_right_indents_every_line_in_the_range() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut ctx = HostContext::default();
        ctx.shiftwidth = 4;
        ctx.expandtab = true;
        let mut st = ExState { ctx, ..state() };
        let (range, rest) = range::parse_range("2,3>");
        shift(&range, &rest[1..], true, 1, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\n    b\n    c");
        // Unlike Normal mode's own `>>` (first line), the ex command lands
        // on the shifted range's *last* line.
        assert_eq!(st.current_line, 2);
    }

    #[test]
    fn shift_doubled_characters_multiply_the_shiftwidth() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut ctx = HostContext::default();
        ctx.shiftwidth = 4;
        ctx.expandtab = true;
        let mut st = ExState { ctx, ..state() };
        shift(&LineRange::Default, "", true, 3, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "            a");
    }

    #[test]
    fn shift_with_a_count_extends_from_the_ranges_last_line() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut ctx = HostContext::default();
        ctx.shiftwidth = 4;
        ctx.expandtab = true;
        let mut st = ExState { ctx, ..state() };
        let (range, rest) = range::parse_range("2> 2");
        shift(&range, &rest[1..], true, 1, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\n    b\n    c\nd");
        assert_eq!(st.current_line, 2);
    }

    #[test]
    fn shift_with_a_count_and_a_multi_line_range_anchors_at_the_ranges_last_line() {
        // `:2,3> 2` — vim's `EX_COUNT` rule replaces the whole range with
        // the range's last line plus `count - 1` more, so this shifts
        // lines 3-4, not 2-3.
        let mut doc = Document::from_text("a\nb\nc\nd\ne", UndoKind::Linear);
        let mut ctx = HostContext::default();
        ctx.shiftwidth = 4;
        ctx.expandtab = true;
        let mut st = ExState { ctx, ..state() };
        let (range, rest) = range::parse_range("2,3> 2");
        shift(&range, &rest[1..], true, 1, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb\n    c\n    d\ne");
        assert_eq!(st.current_line, 3);
    }

    #[test]
    fn shift_with_a_zero_count_reports_e939() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        let err = shift(&LineRange::Default, "0", true, 1, &mut st, &mut doc).unwrap_err();
        assert!(err.contains("E939"));
    }

    #[test]
    fn sort_orders_the_whole_file_by_default() {
        let mut doc = Document::from_text("c\na\nb", UndoKind::Linear);
        let mut st = state();
        sort(&LineRange::Default, "", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb\nc");
        assert_eq!(st.current_line, 0);
    }

    #[test]
    fn sort_bang_reverses_the_comparison() {
        let mut doc = Document::from_text("c\na\nb", UndoKind::Linear);
        let mut st = state();
        sort(&LineRange::Default, "", true, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "c\nb\na");
    }

    #[test]
    fn sort_u_drops_duplicate_lines() {
        let mut doc = Document::from_text("b\na\nb", UndoKind::Linear);
        let mut st = state();
        sort(&LineRange::Default, "u", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a\nb");
    }

    #[test]
    fn sort_n_compares_the_first_number_non_numbers_first() {
        let mut doc = Document::from_text("b\n2\na\n1", UndoKind::Linear);
        let mut st = state();
        sort(&LineRange::Default, "n", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "b\na\n1\n2");
    }

    #[test]
    fn sort_pattern_with_r_sorts_on_the_match_itself() {
        let mut doc = Document::from_text("b 2\na 1", UndoKind::Linear);
        let mut st = state();
        sort(&LineRange::Default, "/\\d/ r", false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "a 1\nb 2");
    }

    #[test]
    fn sort_on_a_range_leaves_the_rest_of_the_file_untouched() {
        let mut doc = Document::from_text("c\nb\na", UndoKind::Linear);
        let mut st = state();
        let (range, rest) = range::parse_range("2,3sort");
        sort(&range, &rest[4..], false, &mut st, &mut doc).unwrap();
        assert_eq!(doc.text(), "c\na\nb");
        assert_eq!(st.current_line, 1);
    }

    #[test]
    fn sort_rejects_an_unknown_flag() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut st = state();
        let err = sort(&LineRange::Default, "z", false, &mut st, &mut doc).unwrap_err();
        assert!(err.contains("E474"));
    }
}
