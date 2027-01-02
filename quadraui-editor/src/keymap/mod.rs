//! [`Keymap`]: the trait object a [`crate::View`] swaps at runtime between
//! vim-style and VS Code-style editing — [`VimKeymap`] and [`VsCodeKeymap`]
//! each adapt one L1 engine (`quadraui-vim`'s `VimEngine`,
//! `quadraui-edit`'s `EditEngine`) to the same object-safe shape, so a view
//! holds a `Box<dyn Keymap>` without knowing which engine is behind it.
//!
//! Neither L1 engine depends on this crate or on the other: this module is
//! where the two get adapted onto one seam. `EditEngine` already takes its
//! host's [`Selections`] by reference on every call, so its adapter is a
//! thin pass-through; `VimEngine` keeps its own `Selections` internally
//! (it needs them to survive across calls that don't touch a shared
//! view), so [`VimKeymap`] copies the view's `Selections` in before each
//! call and copies the engine's back out after — the mechanism that keeps
//! the cursor in the same place across a vim <-> VS Code switch, since the
//! view's own `Selections` (not either engine's) is what survives the
//! swap.
//!
//! Registers are the opposite shape: [`crate::Editor`] owns the one
//! [`quadraui_text::RegisterStore`] every view and document shares
//! ([`crate::registers::Registers`]), and [`Keymap::handle_key`]/
//! [`Keymap::paste`] take it by reference on every call rather than
//! copying through a per-keymap field, so a register `yy` fills in one
//! view is already there for `p` in another, and survives a runtime
//! keymap swap that drops the [`VimKeymap`] holding it.

pub mod mapping;

use mapping::shift_bit_matters;
use quadraui_edit::EditEngine;
use quadraui_text::{CommandId, Effect, Key, Modifiers, Pos, RegisterStore, Selections};
use quadraui_vim::VimEngine;

use crate::document::Document;

pub use quadraui_edit::HostContext as VsCodeHostContext;
pub use quadraui_vim::HostContext as VimHostContext;

/// One keymap instance per [`crate::View`], holding whatever per-view
/// state its own grammar needs (vim's mode, a pending chord/count, …).
///
/// Object-safe by construction: every method is concrete over
/// [`Document`], not generic over `TextBuffer` the way the L1 engines'
/// own methods are — each adapter below picks `Document` as that generic
/// parameter once, inside its own impl.
pub trait Keymap {
    /// This keymap's own name, reported to a host unchanged — `"vim"` or
    /// `"vscode"` for this module's two adapters.
    fn name(&self) -> &'static str;

    /// Handles one key, applying any edit it makes to `doc` (so
    /// [`Document::apply`]'s own undo/mark bookkeeping sees it) and moving
    /// `selections` to match, returning the [`Effect`]s the host should
    /// carry out. `registers` is [`crate::Editor`]'s own register store,
    /// shared by every view and document it holds — vim's `"`/numbered/
    /// named registers (and `+`/`*`, which a host serves live through
    /// [`crate::registers::Registers::set_clipboard_source`]) read and
    /// write through it, so a register a key in one view fills is visible
    /// to a later key in another. `VsCodeKeymap`'s grammar keeps no
    /// register store of its own and ignores it.
    fn handle_key(
        &mut self,
        key: Key,
        mods: Modifiers,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect>;

    /// Like [`Self::handle_key`], but when the key starts a replay of
    /// keys this keymap's own grammar queues (vim's `@{reg}` and `.`), only
    /// the typed key runs here: the replayed keys wait for
    /// [`Self::step_replay`], one per call, so the host carries out each
    /// one's effects (an undo, an ex command, a host command) before the
    /// next runs. The default is [`Self::handle_key`] itself: a keymap
    /// with no replay of its own has nothing to queue.
    fn handle_key_stepped(
        &mut self,
        key: Key,
        mods: Modifiers,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        self.handle_key(key, mods, doc, selections, registers)
    }

    /// Whether [`Self::step_replay`] still has queued keys to run — see
    /// [`Self::handle_key_stepped`]. `false` by default.
    fn has_pending_replay(&self) -> bool {
        false
    }

    /// Runs the next key a replay queued (see
    /// [`Self::handle_key_stepped`]) against `doc`/`selections`/
    /// `registers`, the same way [`Self::handle_key`] runs a typed one,
    /// and returns its effects. The default does nothing, since
    /// [`Self::has_pending_replay`] is never true for it.
    fn step_replay(
        &mut self,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let _ = (doc, selections, registers);
        Vec::new()
    }

    /// Appends `keys` to a macro recording this keymap has in progress, as
    /// though they had been typed into it — for keys a host consumed
    /// itself instead of handing to [`Self::handle_key`] (a `:`/`/`/`?`
    /// line its own prompt widget collected), which a recorded macro must
    /// still replay. The default does nothing: a keymap with no macro
    /// recording has nothing to append to.
    fn record_keys(&mut self, keys: &[(Key, Modifiers)]) {
        let _ = keys;
    }

    /// Whether the host may take `trigger` (`:`, `/` or `?`) over the
    /// instant it's pressed — opening its own prompt widget instead of
    /// handing the key to [`Self::handle_key`], which would otherwise
    /// start this keymap's own key-by-key collection for it — and, once
    /// the host's widget hands the finished line back, calling
    /// [`Self::submit_prompt`] instead of replaying it key by key.
    /// Letting the host own the prompt keeps any `d`/`y`/`c` operator
    /// already pending (`d` before `/`/`?`) alive for [`Self::submit_prompt`]
    /// to apply once the host submits. `false` by default: `VsCodeKeymap`'s
    /// grammar has no `:`/`/`/`?` prompt of its own to hand off.
    fn host_may_open_prompt(&self, trigger: char) -> bool {
        let _ = trigger;
        false
    }

    /// Submits a `:`/`/`/`?` prompt's finished text after the host took
    /// `trigger` over via [`Self::host_may_open_prompt`] instead of
    /// forwarding it to [`Self::handle_key`] — applying any `d`/`y`/`c`
    /// operator that was still pending when the host did, the same way
    /// typing the line straight through this keymap's own collection
    /// would have. The default does nothing and returns no effects: a
    /// keymap whose [`Self::host_may_open_prompt`] never returns `true`
    /// is never asked for this.
    fn submit_prompt(
        &mut self,
        trigger: char,
        text: &str,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let _ = (trigger, text, doc, selections, registers);
        Vec::new()
    }

    /// Drops whatever operator/count [`Self::host_may_open_prompt`] kept
    /// alive for a prompt the host abandoned without submitting (`<Esc>`
    /// on the host's own widget), instead of calling [`Self::submit_prompt`]
    /// — the same clean cancel typing `<Esc>` into this keymap's own
    /// prompt collection would give. The default does nothing: a keymap
    /// whose [`Self::host_may_open_prompt`] never returns `true` has
    /// nothing to drop.
    fn cancel_prompt(&mut self) {}

    /// Delivers clipboard text back to this keymap out-of-band, in
    /// response to the [`Effect::ClipboardGet`] a prior [`Self::handle_key`]
    /// call returned. `registers` is the same shared store
    /// [`Self::handle_key`] reads/writes through. The default does
    /// nothing: a keymap whose grammar has no paste of its own never
    /// emits `ClipboardGet` in the first place, so this is never called
    /// for it.
    fn paste(
        &mut self,
        text: &str,
        linewise: bool,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let _ = (text, linewise, doc, selections, registers);
        Vec::new()
    }

    /// Called right before this keymap stops driving its view — a runtime
    /// vim <-> VS Code switch (`crate::view::Editor::set_keymap`). Closes
    /// anything this keymap's own grammar left open across calls that the
    /// swap would otherwise abandon: vim's Insert/Replace session keeps its
    /// undo group open from one [`Self::handle_key`] call to the next, and
    /// dropping the keymap mid-session without closing it would leave
    /// [`Document`]'s undo depth stuck above zero for good. Returns the
    /// effects that closing needs, applied through the same default
    /// handling as [`Self::handle_key`]'s; `VsCodeKeymap` closes a typing
    /// burst's group the same way. The default does nothing: a keymap
    /// with no cross-call state to close never needs it.
    fn detach(&mut self) -> Vec<Effect> {
        Vec::new()
    }

    /// The undo-group effects (`Effect::UndoGroupBegin`/
    /// `Effect::UndoGroupEnd`) `key` needs applied *before* the
    /// [`Self::handle_key`] call that runs it, which [`crate::Editor`]
    /// calls right after this with the same `key`, `mods` and
    /// `selections` — so a keymap that keeps a group open across calls
    /// (`VsCodeKeymap`'s typing bursts) can end it before this key's edit
    /// lands, rather than after. The default returns nothing: a keymap
    /// that returns its group effects from [`Self::handle_key`] itself
    /// needs no earlier hook.
    fn undo_effects_before_key(
        &mut self,
        key: &Key,
        mods: Modifiers,
        selections: &Selections,
    ) -> Vec<Effect> {
        let _ = (key, mods, selections);
        Vec::new()
    }

    /// Closes an undo group this keymap holds open across
    /// [`Self::handle_key`] calls (`VsCodeKeymap`'s typing burst), for a
    /// host about to undo, redo or otherwise end the current step without
    /// a key — returning the `Effect::UndoGroupEnd` that does it, applied
    /// through the same default handling as [`Self::handle_key`]'s. The
    /// default returns nothing: a keymap whose groups only stay open
    /// inside a mode the user leaves with a key (vim's Insert) has no
    /// burst to close this way.
    fn close_undo_burst(&mut self) -> Vec<Effect> {
        Vec::new()
    }

    /// Whether undo/redo puts this keymap's view's selections back where
    /// they were before the undone step (or after the redone one), as VS
    /// Code does — [`crate::Editor`] records them with every undo step.
    /// `false` by default, which only clamps them into the restored text:
    /// vim's own grammar places its cursor after `u`/`Ctrl-R` itself.
    fn undo_restores_selections(&self) -> bool {
        false
    }

    /// Whether the next key would continue an in-progress multi-key
    /// command or count prefix rather than start a fresh one — a host
    /// that intercepts specific keys itself before offering them to
    /// [`Self::handle_key`] (an app layer binding `u`/`Ctrl-R` to undo/redo
    /// ahead of the keymap) checks this first, since intercepting a key
    /// the keymap was still waiting on would both discard its pending
    /// state and eat the key it needed next. `false` by default:
    /// `VsCodeKeymap`'s grammar has no multi-key waiting state of its own.
    fn has_pending_normal_input(&self) -> bool {
        false
    }

    /// Pushes the host's real viewport state in before the next
    /// [`Self::handle_key`] call — [`crate::View::scroll_top`] (moved
    /// independently of this keymap by a mouse wheel or scrollbar drag)
    /// and [`crate::View::viewport_size`]'s row count. Called by
    /// [`crate::Editor::handle_key`] on every key, so a keymap whose
    /// grammar has scroll/screen-position commands of its own (vim's
    /// `Ctrl-D`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`zt`/`zz`/`zb`, and
    /// `H`/`M`/`L`, which read the viewport without a dedicated motion of
    /// their own having touched it first) work out their target from
    /// where the view actually is rather than from a value this keymap
    /// last set itself. The default does nothing: `VsCodeKeymap`'s
    /// grammar has no such commands to feed.
    fn sync_viewport(&mut self, scroll_top: usize, viewport_rows: usize) {
        let _ = (scroll_top, viewport_rows);
    }

    /// Pushes the view's soft-wrap state in before the next
    /// [`Self::handle_key`] call — [`crate::View::wrap`],
    /// [`crate::View::linebreak`] and [`crate::View::viewport_size`]'s
    /// column count, the width [`crate::view::wrap::visible_rows`] wraps a long
    /// line at. Called by [`crate::Editor::handle_key`] on every key, so a
    /// keymap with screen-line motions of its own (vim's `gj`/`gk`/`g0`/
    /// `g^`/`g$`/`gm`) moves by exactly the rows the view paints. The
    /// default does nothing: `VsCodeKeymap`'s grammar has no screen-line
    /// motions to feed.
    fn sync_wrap(&mut self, wrap: bool, linebreak: bool, viewport_cols: usize) {
        let _ = (wrap, linebreak, viewport_cols);
    }

    /// Pushes the view's own fold state in before the next
    /// [`Self::handle_key`] call: its closed and defined folds, plus the
    /// block the document detects around the cursor (see
    /// [`crate::view::folds::FoldSnapshot`]), read-only from here. Called by
    /// [`crate::Editor::handle_key`] on every key, so a keymap with
    /// fold-aware motions or fold commands of its own (vim's `j`/`k`/
    /// `za`/`zo`/`zc`/…, VS Code's `Ctrl+Shift+[`/`]`) sees the fold
    /// state the view is actually showing, not a stale copy from an
    /// earlier key. The default does nothing: a keymap with no fold
    /// grammar of its own has nothing to feed.
    fn sync_folds(&mut self, folds: &crate::view::folds::FoldSnapshot) {
        let _ = folds;
    }

    /// This keymap's own idea of [`crate::View::scroll_top`] after the
    /// last [`Self::handle_key`]/[`Self::sync_viewport`] call, for
    /// [`crate::Editor::handle_key`] to copy back into the view — `None`
    /// when this keymap's grammar never moves the viewport on its own
    /// (`VsCodeKeymap`'s default), so the view's own scroll position (set
    /// by the host's wheel/scrollbar handling) is left untouched.
    fn scroll_top(&self) -> Option<usize> {
        None
    }

    /// Whether the key (or key sequence) the most recent
    /// [`Self::handle_key`] call dispatched was consumed by a complete
    /// command, is still pending on more keys, or matched no binding in
    /// this keymap's own grammar at all — the one bridge both adapters
    /// answer through, delegating to their own L1 engine
    /// (`quadraui_vim::VimEngine::last_key_outcome`/
    /// `quadraui_edit::EditEngine::last_key_outcome`), so a host runs its
    /// own binding for exactly the keys the active keymap declined (a
    /// leader key, a Lua mapping, a command this crate doesn't implement)
    /// without caring which engine is behind the trait object.
    /// [`quadraui_text::KeyOutcome::Consumed`] before the first call —
    /// matches both adapters' own L1 engine default.
    fn last_key_outcome(&self) -> quadraui_text::KeyOutcome {
        quadraui_text::KeyOutcome::Consumed
    }

    /// Tells this keymap which document its buffer now is — called by
    /// [`crate::Editor`] whenever the [`crate::View`] it drives opens a
    /// fresh document (a new view, a runtime keymap swap) or switches to a
    /// different one under the same view (an [`quadraui_text::Effect::Jump`]
    /// naming another file: the view keeps its keymap, only the document
    /// under it changes). `VimKeymap` forwards this to
    /// [`quadraui_vim::VimEngine::set_document_id`], so a global mark
    /// (`m{A-Z}`) or jump-list entry recorded under one id reads back,
    /// later, as naming a different document than one recorded under a
    /// different id — see that method's own doc comment. The default does
    /// nothing: `VsCodeKeymap`'s grammar has no document-crossing marks or
    /// jump list of its own to tag.
    fn set_document_id(&mut self, id: Option<String>) {
        let _ = id;
    }

    /// Records a jump the host made itself from `from` to `to` (a search
    /// its own prompt ran, a `:<n>` line jump from its own command line),
    /// so the keymap's jump history sees it the same as one of its own
    /// jump motions. `VimKeymap` forwards this to
    /// [`quadraui_vim::VimEngine::push_jump`]. The default does nothing:
    /// `VsCodeKeymap`'s grammar keeps no jump history.
    fn record_jump(&mut self, from: Pos, to: Pos) {
        let _ = (from, to);
    }

    /// The pattern this keymap's own grammar last searched for — vim's
    /// `/`/`?`/`*`/`#`/`gn`, updated by [`Self::handle_key`] and
    /// [`Self::submit_prompt`] alike — or `None` if it has never
    /// searched (or has no search grammar of its own at all). [`crate::Editor`]
    /// reads this after every key and prompt submission to keep its own
    /// session-wide last-search pattern (and, through it,
    /// [`crate::ex::ExState::last_pattern`], what an empty `:s//`/`:g//`
    /// reuses) in step with whatever `*`/`#`/`gn` just updated inside
    /// this keymap, instead of a host keeping a second copy that drifts
    /// from it the moment either one changes alone. `VsCodeKeymap`'s
    /// default is `None`: its grammar has no search of its own.
    fn last_search_pattern(&self) -> Option<&str> {
        None
    }

    /// The direction [`Self::last_search_pattern`] was last searched in
    /// — `true` for forward (`/`, `*`, `gn`), `false` for backward (`?`,
    /// `#`). Meaningless (and always `true`) while
    /// [`Self::last_search_pattern`] is `None`.
    fn last_search_forward(&self) -> bool {
        true
    }

    /// Applies the subset of `ctx` a `:set` line can change
    /// (`:h` `'shiftwidth'`/`'tabstop'`/`'expandtab'`/…, see
    /// [`crate::ex::builtins::set_option`]'s own option table) onto this
    /// keymap's own options, so `:set sw=2`/`:set et` changes what
    /// `>>`/`<<` (vim) or the VS Code grammar's own indent commands do on
    /// the very next key — not just the copy [`crate::ex::ExState::ctx`]
    /// itself keeps, which this keymap never reads on its own.
    /// [`crate::Editor::run_command_line`] calls this once after every
    /// `:` line, for whichever keymap is driving the view it ran against.
    /// `ctx` is always [`quadraui_vim::HostContext`]'s own field names —
    /// the vim-flavoured option names [`crate::ex`]'s `:set` grammar
    /// uses regardless of which keymap is active — so `VsCodeKeymap`'s
    /// own override maps the handful its grammar reads
    /// (`shiftwidth`/`tabstop`/`expandtab`) onto its differently-named
    /// fields (`indent_size`/`tab_size`/`insert_spaces`) rather than
    /// taking this type directly. The default does nothing: a keymap
    /// with no options of its own (none exist yet besides the two
    /// adapters below) has nothing to apply.
    fn apply_set_options(&mut self, ctx: &VimHostContext) {
        let _ = ctx;
    }

    /// This keymap's own current `shiftwidth`/`tabstop`/`expandtab` —
    /// [`Self::apply_set_options`]'s own fields read back out, in the
    /// same [`VimHostContext`] shape regardless of which keymap is
    /// asked (`VsCodeKeymap`'s override maps its differently-named
    /// `indent_size`/`tab_size`/`insert_spaces` back onto it). A host
    /// building the [`crate::indent::IndentSettings`] a re-indent needs
    /// reads this rather than keeping its own copy, so `:set sw=2`
    /// changes what the next `=` does exactly as it already changes the
    /// next `<<`/`>>`. The default is [`VimHostContext::default`]: a
    /// keymap with no options of its own (none exist yet besides the two
    /// adapters below) has nothing else to report.
    fn indent_settings(&self) -> VimHostContext {
        VimHostContext::default()
    }

    /// Pushes `line` in as the `:` command line a host most recently ran
    /// through [`crate::ex::execute_line_with_registers`] (its own
    /// [`crate::ex::ExState::last_command_line`]) — vim's own `:`
    /// register (`:h quote_:`), what a later `@:` replays. `None` once
    /// there's nothing recorded yet, or for a host with no `:` layer of
    /// its own at all. [`crate::Editor::run_command_line`] calls this
    /// once after every `:` line, the same hook
    /// [`Self::apply_set_options`] already gets. The default does
    /// nothing: `VsCodeKeymap`'s grammar has no `@:` of its own.
    fn sync_last_ex_command(&mut self, line: Option<&str>) {
        let _ = line;
    }

    /// Reports an undo step [`crate::Editor::run_command_line`] committed
    /// for a `:` line that changed the document, with `target` being
    /// where vim's `u` lands for it: the cursor from before the edit when
    /// that sat on the top changed line, else that line's first non-blank.
    /// `VimKeymap` forwards this to
    /// [`quadraui_vim::VimEngine::note_host_undo_step`]. The default does
    /// nothing: a keymap whose undo restores the recorded selections
    /// ([`Self::undo_restores_selections`]) needs no landing spot.
    fn note_host_undo_step(&mut self, target: Pos) {
        let _ = target;
    }
}

/// The [`Keymap::name`] of [`VimKeymap`], and the value `keymap.set` /
/// `:set keymap=` take to select it.
pub const VIM_KEYMAP_NAME: &str = "vim";

/// Command id that flips between the vim keymap and the app's default one.
/// Takes no argument.
pub const KEYMAP_TOGGLE_COMMAND: &str = "keymap.toggle";

/// Command id that selects a keymap by name: `vim`, or the app's own
/// default (`vscode`, `excel`, …). With no argument it asks the host to
/// report the current keymap instead.
pub const KEYMAP_SET_COMMAND: &str = "keymap.set";

/// The settings key under which an app persists its startup keymap (value:
/// a keymap name as accepted by [`KEYMAP_SET_COMMAND`]). A runtime switch
/// through [`KeymapCommand`] changes the session only and never writes it.
pub const KEYMAP_SETTING_KEY: &str = "editor.keymap";

/// A keymap switch request, as reached through [`KEYMAP_TOGGLE_COMMAND`] /
/// [`KEYMAP_SET_COMMAND`] from a palette or menu, or through the ex form
/// `:set keymap=<name>` / `:set keymap!` / `:set keymap?`, which
/// [`crate::execute_line`] surfaces as the same command ids in an
/// [`Effect::HostCommand`].
///
/// This crate does not build the target keymap itself: the non-vim value is
/// app-defined, so the host maps the name [`Self::target`] resolves to onto
/// a `Box<dyn Keymap>` and hands it to [`crate::Editor::set_keymap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeymapCommand {
    /// Flip between [`VIM_KEYMAP_NAME`] and the app's default keymap.
    Toggle,
    /// Switch to the keymap with this name.
    Set(String),
    /// Report the current keymap's name (`keymap=<name>`) without switching.
    Query,
}

impl KeymapCommand {
    /// Parses a command id and its arguments — an
    /// [`Effect::HostCommand`]'s payload, or a palette/menu binding's id.
    /// `None` when `name` is not one of the keymap command ids, or when the
    /// arguments don't fit it (`keymap.toggle` with an argument, or
    /// `keymap.set` with more than one).
    pub fn from_command(name: &str, args: &[String]) -> Option<Self> {
        match (name, args) {
            (KEYMAP_TOGGLE_COMMAND, []) => Some(Self::Toggle),
            (KEYMAP_SET_COMMAND, []) => Some(Self::Query),
            (KEYMAP_SET_COMMAND, [value]) if !value.is_empty() => Some(Self::Set(value.clone())),
            _ => None,
        }
    }

    /// The `(command id, args)` pair [`Self::from_command`] parses back to
    /// this value.
    pub fn to_command(&self) -> (&'static str, Vec<String>) {
        match self {
            Self::Toggle => (KEYMAP_TOGGLE_COMMAND, Vec::new()),
            Self::Set(name) => (KEYMAP_SET_COMMAND, vec![name.clone()]),
            Self::Query => (KEYMAP_SET_COMMAND, Vec::new()),
        }
    }

    /// The typed [`CommandId`] of [`Self::to_command`]'s command id.
    pub fn command_id(&self) -> CommandId {
        CommandId::from_static(self.to_command().0)
    }

    /// This command as the [`Effect::HostCommand`] a host receives —
    /// [`Self::from_command`] parses its payload back to this value.
    pub fn to_effect(&self) -> Effect {
        let (_, args) = self.to_command();
        Effect::host_command(self.command_id(), args)
    }

    /// The keymap name this command switches to, given the [`Keymap::name`]
    /// currently driving the view and the app's default (non-vim) keymap
    /// name. `None` for [`Self::Query`], which switches nothing.
    /// [`Self::Toggle`] goes to `default` from vim and to vim from anything
    /// else.
    pub fn target<'a>(&'a self, current: &str, default: &'a str) -> Option<&'a str> {
        match self {
            Self::Toggle if current == VIM_KEYMAP_NAME => Some(default),
            Self::Toggle => Some(VIM_KEYMAP_NAME),
            Self::Set(name) => Some(name.as_str()),
            Self::Query => None,
        }
    }
}

/// Adapts `quadraui-edit`'s [`EditEngine`] to [`Keymap`]. Every call is a
/// direct pass-through: `EditEngine` already takes the host's `Selections`
/// by reference and owns no selection state of its own.
pub struct VsCodeKeymap {
    engine: EditEngine,
    pub ctx: VsCodeHostContext,
}

impl VsCodeKeymap {
    pub fn new(ctx: VsCodeHostContext) -> Self {
        Self {
            engine: EditEngine::new(),
            ctx,
        }
    }
}

impl Keymap for VsCodeKeymap {
    fn name(&self) -> &'static str {
        "vscode"
    }

    fn handle_key(
        &mut self,
        key: Key,
        mods: Modifiers,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let _ = registers;
        self.engine
            .handle_key(key, mods, doc, selections, &self.ctx)
    }

    fn paste(
        &mut self,
        text: &str,
        linewise: bool,
        doc: &mut Document,
        selections: &mut Selections,
        registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let _ = registers;
        self.engine.paste(text, linewise, doc, selections)
    }

    fn undo_effects_before_key(
        &mut self,
        key: &Key,
        mods: Modifiers,
        selections: &Selections,
    ) -> Vec<Effect> {
        self.engine
            .undo_effects_before_key(key, mods, selections, &self.ctx)
    }

    fn undo_restores_selections(&self) -> bool {
        true
    }

    /// Closes a typing burst's undo group the engine still has open.
    fn detach(&mut self) -> Vec<Effect> {
        self.engine.close_undo_group()
    }

    fn close_undo_burst(&mut self) -> Vec<Effect> {
        self.engine.close_undo_group()
    }

    fn last_key_outcome(&self) -> quadraui_text::KeyOutcome {
        self.engine.last_key_outcome()
    }

    /// Maps the three `:set` options this engine's own grammar reads
    /// onto their differently-named fields — see [`Keymap::apply_set_options`]'s
    /// own doc for why this doesn't take [`Self::ctx`]'s own type
    /// directly.
    fn apply_set_options(&mut self, ctx: &VimHostContext) {
        self.ctx.indent_size = ctx.shiftwidth;
        self.ctx.tab_size = ctx.tabstop;
        self.ctx.insert_spaces = ctx.expandtab;
    }

    /// [`Self::apply_set_options`]'s own mapping, read back the other way.
    fn indent_settings(&self) -> VimHostContext {
        let mut ctx = VimHostContext::default();
        ctx.shiftwidth = self.ctx.indent_size;
        ctx.tabstop = self.ctx.tab_size;
        ctx.expandtab = self.ctx.insert_spaces;
        ctx
    }

    fn sync_folds(&mut self, folds: &crate::view::folds::FoldSnapshot) {
        self.ctx.fold_hooks = Some(std::rc::Rc::new(folds.clone()));
    }
}

/// Adapts `quadraui-vim`'s [`VimEngine`] to [`Keymap`]. `VimEngine` keeps
/// its own `Selections` so it survives across calls that pass no view
/// through — this adapter copies the view's `Selections` in with
/// [`VimEngine::set_selections`] before every call and copies the
/// engine's back out after, rather than rebuilding the engine via
/// [`VimEngine::from_state`] (which would also reset mode, any pending
/// count/chord, and an in-progress Insert session).
///
/// Vim mode's own policy for extra selections (`VsCodeKeymap`'s multi-
/// cursor commands have no vim equivalent): once a key leaves the engine
/// in Normal mode, every selection beyond the primary is dropped — see
/// [`Keymap::handle_key`]'s impl below.
pub struct VimKeymap {
    engine: VimEngine,
    /// The host context every key is dispatched with. Once a key has
    /// gone through [`Keymap::sync_folds`], `ctx.hooks` holds the
    /// keymap's own fold layer wrapped around the host's hooks rather
    /// than the host's `Rc` itself: a host that reads it back gets that
    /// layer, which forwards every non-fold hook to the host's. Writing
    /// a new value is picked up on the next key.
    pub ctx: VimHostContext,
    /// Set right after a bare, chord-starting `@` reaches
    /// [`Keymap::handle_key`]/[`Keymap::handle_key_stepped`] — the one
    /// key that, with no other chord already in progress, always leaves
    /// `quadraui-vim`'s own engine waiting on a register name next
    /// (`Pending::MacroPlay`). `:` isn't one of that engine's own
    /// registers (its `a`-`z`/`0`-`9` macro registers are a different
    /// store from this crate's own `:` command line), so the very next
    /// key is checked against it here instead of being left to the
    /// engine's own `_ => {}` no-op. Cleared by that very next key
    /// regardless of what it was, the same as the engine's own
    /// `Pending::MacroPlay` always resets on its next key even when that
    /// key names no real register.
    awaiting_at_colon: bool,
    /// The last `:` command line a host ran through
    /// [`Self::sync_last_ex_command`] — what `@:` replays.
    last_ex_command: Option<String>,
    /// The host's own `ctx.hooks`, kept aside while
    /// [`Keymap::sync_folds`] installs [`Self::fold_layer`] in their place.
    host_hooks: Option<std::rc::Rc<dyn quadraui_vim::HostHooks>>,
    /// The fold layer [`Keymap::sync_folds`] last put in `ctx.hooks`.
    fold_layer: Option<std::rc::Rc<crate::view::folds::FoldHooksLayer>>,
}

impl VimKeymap {
    pub fn new(ctx: VimHostContext) -> Self {
        Self {
            engine: VimEngine::new(),
            ctx,
            awaiting_at_colon: false,
            last_ex_command: None,
            host_hooks: None,
            fold_layer: None,
        }
    }

    /// The engine's current mode (`Normal`, `Insert`, …) — also reflected
    /// to a host-generic caller via [`Effect::ModeChanged`], but exposed
    /// directly here for a caller that already knows it's holding a
    /// [`VimKeymap`].
    pub fn mode(&self) -> quadraui_vim::Mode {
        self.engine.mode()
    }

    /// Runs `f` against the engine with the view's `selections` copied in
    /// first and the engine's copied back out after — every
    /// [`Keymap`] entry point that dispatches a key goes through this.
    fn drive(
        &mut self,
        selections: &mut Selections,
        f: impl FnOnce(&mut VimEngine, &VimHostContext) -> Vec<Effect>,
    ) -> Vec<Effect> {
        self.engine.set_selections(selections.clone());
        let effects = f(&mut self.engine, &self.ctx);
        *selections = self.engine.selections().clone();
        // `quadraui-vim`'s own grammar has no multi-cursor commands of its
        // own (`VimEngine` doesn't add extra selections); the only way
        // more than one can reach here is inherited from `VsCodeKeymap`
        // across a runtime keymap swap (e.g. a `Ctrl+D` multi-cursor edit,
        // then switching to vim mid-session). Vim mode's own documented
        // policy for that case is to collapse back to the primary as soon
        // as it returns to Normal — the one mode every vim command leaves
        // the engine in between keystrokes, so this is never visible
        // mid-chord, only once a command has actually finished.
        if self.engine.mode() == quadraui_vim::Mode::Normal && selections.len() > 1 {
            selections.retain_primary_only();
        }
        effects
    }

    /// Whether `key`/`mods` complete an `@:` already pending
    /// (`awaiting_at_colon`'s own flag — see [`Self::awaiting_at_colon`])
    /// and whether this key instead *starts* one, computed up front so
    /// [`Self::dispatch_tracking_at_colon`]'s own closure is free to move
    /// `key` into the engine call right after without a borrow conflict.
    /// Consumes [`Self::awaiting_at_colon`] unconditionally, the same way
    /// the engine's own `Pending::MacroPlay` always resets on its next
    /// key regardless of what that key was. Only a *fresh* `@` — no
    /// chord or count already in progress — ever leaves the engine
    /// waiting on a register name; one reached mid chord (`g@{motion}`'s
    /// own `@`, say) means something else entirely to it, and must never
    /// be mistaken for one `@:` itself started. `@` sits on Shift on a US
    /// layout, and real backends report that Shift bit even though it
    /// carries no information beyond the glyph itself (same redundant bit
    /// [`shift_bit_matters`] exists to ignore for mapping lookups), so
    /// this checks mods the same way: Ctrl/Alt/Cmd still rule a fresh `@`
    /// out, but a bare Shift does not.
    fn at_colon_flags(&mut self, key: &Key, mods: Modifiers) -> (bool, bool) {
        let replay_last_command =
            std::mem::take(&mut self.awaiting_at_colon) && *key == Key::Char(':');
        let fresh_at = !replay_last_command
            && *key == Key::Char('@')
            && !shift_bit_matters(key, &mods)
            && self.engine.mode() == quadraui_vim::Mode::Normal
            && !self.engine.has_pending_normal_input();
        (replay_last_command, fresh_at)
    }

    /// [`Self::drive`] plus `@:` tracking, shared by [`Keymap::handle_key`]
    /// and [`Keymap::handle_key_stepped`] — the two differ only in which
    /// `VimEngine` method `run` itself calls. `key`/`mods` (baked into
    /// `run`'s own closure by its caller) are forwarded to the engine
    /// exactly as typed either way; `replay_last_command`/`fresh_at`
    /// (from [`Self::at_colon_flags`]) only ever change what comes
    /// *back*, by substituting [`Self::last_ex_command`] for the
    /// engine's own (empty) response to the `:` that completes `@:`.
    fn dispatch_tracking_at_colon(
        &mut self,
        replay_last_command: bool,
        fresh_at: bool,
        selections: &mut Selections,
        run: impl FnOnce(&mut VimEngine, &VimHostContext) -> Vec<Effect>,
    ) -> Vec<Effect> {
        let effects = self.drive(selections, run);
        self.awaiting_at_colon = fresh_at;
        if replay_last_command {
            return match self.last_ex_command.clone() {
                Some(line) => vec![Effect::ExCommand(line)],
                None => Vec::new(),
            };
        }
        effects
    }
}

impl Keymap for VimKeymap {
    fn name(&self) -> &'static str {
        VIM_KEYMAP_NAME
    }

    fn handle_key(
        &mut self,
        key: Key,
        mods: Modifiers,
        doc: &mut Document,
        selections: &mut Selections,
        mut registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let (replay_last_command, fresh_at) = self.at_colon_flags(&key, mods);
        self.dispatch_tracking_at_colon(replay_last_command, fresh_at, selections, |engine, ctx| {
            engine.handle_key_mod_with_registers(doc, ctx, &mut registers, key, mods)
        })
    }

    fn handle_key_stepped(
        &mut self,
        key: Key,
        mods: Modifiers,
        doc: &mut Document,
        selections: &mut Selections,
        mut registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        let (replay_last_command, fresh_at) = self.at_colon_flags(&key, mods);
        self.dispatch_tracking_at_colon(replay_last_command, fresh_at, selections, |engine, ctx| {
            engine.handle_key_stepped(doc, ctx, &mut registers, key, mods)
        })
    }

    fn has_pending_replay(&self) -> bool {
        self.engine.has_pending_replay()
    }

    fn step_replay(
        &mut self,
        doc: &mut Document,
        selections: &mut Selections,
        mut registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        self.drive(selections, |engine, ctx| {
            engine.step_replay(doc, ctx, &mut registers)
        })
    }

    fn record_keys(&mut self, keys: &[(Key, Modifiers)]) {
        self.engine.record_keys(keys);
    }

    fn host_may_open_prompt(&self, trigger: char) -> bool {
        self.engine.host_may_open_prompt(trigger)
    }

    fn submit_prompt(
        &mut self,
        trigger: char,
        text: &str,
        doc: &mut Document,
        selections: &mut Selections,
        mut registers: &mut dyn RegisterStore,
    ) -> Vec<Effect> {
        self.drive(selections, |engine, ctx| match trigger {
            '/' => engine.submit_search_with_registers(doc, ctx, &mut registers, text, true, 1),
            '?' => engine.submit_search_with_registers(doc, ctx, &mut registers, text, false, 1),
            ':' => engine.submit_command_line(text),
            _ => Vec::new(),
        })
    }

    fn cancel_prompt(&mut self) {
        self.engine.cancel_prompt();
    }

    fn detach(&mut self) -> Vec<Effect> {
        self.engine.abandon_insert_session()
    }

    fn has_pending_normal_input(&self) -> bool {
        self.engine.has_pending_normal_input()
    }

    fn sync_viewport(&mut self, scroll_top: usize, viewport_rows: usize) {
        self.engine.set_scroll_top(scroll_top);
        self.ctx.viewport_rows = viewport_rows;
    }

    fn sync_wrap(&mut self, wrap: bool, linebreak: bool, viewport_cols: usize) {
        self.ctx.wrap = wrap;
        self.ctx.linebreak = linebreak;
        self.ctx.window_width = viewport_cols;
    }

    fn sync_folds(&mut self, folds: &crate::view::folds::FoldSnapshot) {
        // `ctx.hooks` holds the layer installed by the previous key unless
        // the host has since replaced it; only a replacement is the host's
        // own hooks, which the new layer forwards every non-fold hook to.
        let current = self.ctx.hooks.take();
        let ours = match (&current, &self.fold_layer) {
            (Some(cur), Some(layer)) => {
                std::ptr::addr_eq(std::rc::Rc::as_ptr(cur), std::rc::Rc::as_ptr(layer))
            }
            _ => false,
        };
        if !ours {
            self.host_hooks = current;
        }
        let layer = std::rc::Rc::new(crate::view::folds::FoldHooksLayer {
            folds: folds.clone(),
            host: self.host_hooks.clone(),
        });
        self.ctx.hooks = Some(layer.clone());
        self.fold_layer = Some(layer);
    }

    fn scroll_top(&self) -> Option<usize> {
        Some(self.engine.scroll_top())
    }

    fn last_key_outcome(&self) -> quadraui_text::KeyOutcome {
        self.engine.last_key_outcome()
    }

    fn set_document_id(&mut self, id: Option<String>) {
        self.engine.set_document_id(id);
    }

    fn record_jump(&mut self, from: Pos, to: Pos) {
        self.engine.push_jump(from, to);
    }

    fn last_search_pattern(&self) -> Option<&str> {
        let pattern = self.engine.last_search_pattern();
        (!pattern.is_empty()).then_some(pattern)
    }

    fn last_search_forward(&self) -> bool {
        self.engine.last_search_forward()
    }

    /// Copies every option a `:set` line can change onto [`Self::ctx`]
    /// directly — the two types are the same, [`quadraui_vim::HostContext`],
    /// so no field mapping is needed, unlike [`VsCodeKeymap`]'s own
    /// override. Every other field (the viewport/wrap geometry
    /// [`Keymap::sync_viewport`]/[`Keymap::sync_wrap`] push in on every
    /// key, and the host hooks) is left untouched: a `:set` line never
    /// sets those, and a wholesale `self.ctx = ctx.clone()` would blow
    /// them away with whatever stale default `ctx` itself carries.
    fn apply_set_options(&mut self, ctx: &VimHostContext) {
        self.ctx.shiftwidth = ctx.shiftwidth;
        self.ctx.shiftround = ctx.shiftround;
        self.ctx.tabstop = ctx.tabstop;
        self.ctx.softtabstop = ctx.softtabstop;
        self.ctx.expandtab = ctx.expandtab;
        self.ctx.iskeyword.clone_from(&ctx.iskeyword);
        self.ctx.whichwrap.clone_from(&ctx.whichwrap);
        self.ctx.startofline = ctx.startofline;
        self.ctx.joinspaces = ctx.joinspaces;
        self.ctx.ignorecase = ctx.ignorecase;
        self.ctx.smartcase = ctx.smartcase;
        self.ctx.wrapscan = ctx.wrapscan;
        self.ctx.nrformats.clone_from(&ctx.nrformats);
        self.ctx.autoindent = ctx.autoindent;
    }

    /// [`Self::ctx`] is already a [`VimHostContext`], so unlike
    /// [`VsCodeKeymap`]'s own override this needs no field mapping.
    fn indent_settings(&self) -> VimHostContext {
        self.ctx.clone()
    }

    fn sync_last_ex_command(&mut self, line: Option<&str>) {
        self.last_ex_command = line.map(str::to_string);
    }

    fn note_host_undo_step(&mut self, target: Pos) {
        self.engine.note_host_undo_step(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;
    use crate::registers::Registers;
    use quadraui_text::{NamedKey, Pos, Selection};

    #[test]
    fn vscode_keymap_moves_the_shared_selections() {
        let mut doc = Document::from_text("hello world", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut keymap = VsCodeKeymap::new(VsCodeHostContext::default());
        keymap.handle_key(
            Key::Named(NamedKey::Right),
            Modifiers::CTRL,
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 5));
    }

    #[test]
    fn vim_keymap_reports_its_engines_scroll_top_after_a_scroll_command() {
        let mut doc = Document::from_text(
            &(0..50)
                .map(|n| format!("line {n}"))
                .collect::<Vec<_>>()
                .join("\n"),
            UndoKind::Linear,
        );
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());
        // A host that never calls `sync_viewport` sees the engine's own
        // default scroll position.
        assert_eq!(vim.scroll_top(), Some(0));
        vim.sync_viewport(0, 10);
        // `zz` centers the cursor's line in a 10-row window.
        vim.handle_key(
            Key::Char('z'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        vim.handle_key(
            Key::Char('z'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(vim.scroll_top(), Some(0), "cursor at line 0 can't center");

        vim.handle_key(
            Key::Char('G'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        vim.handle_key(
            Key::Char('z'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        vim.handle_key(
            Key::Char('z'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(
            vim.scroll_top(),
            Some(45),
            "cursor on line 49 centers at 45"
        );
    }

    #[test]
    fn vim_mode_collapses_inherited_extra_selections_once_it_sees_normal_mode() {
        // Selections carrying more than one entry only ever reach a fresh
        // `VimKeymap` by inheritance across a runtime keymap swap (a
        // `VsCodeKeymap` multi-cursor edit, then switching to vim) — vim's
        // own grammar never adds one. `VimEngine::new` starts in Normal
        // mode, so even a key it treats as a complete no-op there (an
        // unmodified `Escape`) still collapses the inherited extras.
        let mut doc = Document::from_text("hello world", UndoKind::Linear);
        let mut sel = Selections::cursor(Pos::new(0, 0));
        sel.push(Selection::cursor(Pos::new(0, 6)));
        assert_eq!(sel.len(), 2);

        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());
        vim.handle_key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(sel.len(), 1);
    }

    #[test]
    fn vim_keymap_fills_the_shared_register_store_a_yank_just_wrote() {
        let mut doc = Document::from_text("hello world", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());
        assert_eq!(regs.get_register('"'), None);
        vim.handle_key(
            Key::Char('y'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        vim.handle_key(
            Key::Char('y'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        // The content lands in the store `handle_key` was given, not in
        // any per-keymap field — so it's still there once `vim` itself is
        // gone, e.g. across a different view's `VimKeymap` reading the
        // same `Editor`-owned store.
        assert_eq!(
            regs.get_register('"'),
            Some(("hello world\n".to_string(), true))
        );
    }

    #[test]
    fn vscode_keymap_ignores_the_register_store_its_given() {
        let mut doc = Document::from_text("hello world", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut keymap = VsCodeKeymap::new(VsCodeHostContext::default());
        keymap.handle_key(
            Key::Char('y'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(regs.get_register('"'), None);
    }

    /// [`Keymap::indent_settings`] reads back exactly what
    /// [`Keymap::apply_set_options`] just wrote in, through each
    /// adapter's own field mapping.
    #[test]
    fn indent_settings_round_trips_through_apply_set_options_on_both_keymaps() {
        let mut ctx = VimHostContext::default();
        ctx.shiftwidth = 3;
        ctx.tabstop = 5;
        ctx.expandtab = true;

        let mut vim = VimKeymap::new(VimHostContext::default());
        vim.apply_set_options(&ctx);
        let vim_settings = vim.indent_settings();
        assert_eq!(vim_settings.shiftwidth, 3);
        assert_eq!(vim_settings.tabstop, 5);
        assert!(vim_settings.expandtab);

        let mut vscode = VsCodeKeymap::new(VsCodeHostContext::default());
        vscode.apply_set_options(&ctx);
        let vscode_settings = vscode.indent_settings();
        assert_eq!(vscode_settings.shiftwidth, 3);
        assert_eq!(vscode_settings.tabstop, 5);
        assert!(vscode_settings.expandtab);
    }

    /// Both adapters answer [`Keymap::last_key_outcome`] through their own
    /// L1 engine — the one bridge this trait method's doc comment
    /// promises, regardless of which engine is behind the trait object.
    #[test]
    fn both_keymaps_report_the_same_key_outcome_shape_through_their_own_engine() {
        use quadraui_text::KeyOutcome;

        let mut doc = Document::from_text("foo bar", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());
        assert_eq!(vim.last_key_outcome(), KeyOutcome::Consumed);
        vim.handle_key(
            Key::Char('d'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(vim.last_key_outcome(), KeyOutcome::Pending);
        vim.handle_key(
            Key::Char('w'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(vim.last_key_outcome(), KeyOutcome::Consumed);
        vim.handle_key(
            Key::Char('K'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(
            vim.last_key_outcome(),
            KeyOutcome::Unhandled(vec![(Key::Char('K'), Modifiers::default())])
        );

        // `VsCodeKeymap`'s default never diverges from its own engine
        // before any key has been handled.
        let vscode = VsCodeKeymap::new(VsCodeHostContext::default());
        assert_eq!(vscode.last_key_outcome(), KeyOutcome::Consumed);
    }

    #[test]
    fn vim_keymap_drives_the_document_through_its_undo_history() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut keymap = VimKeymap::new(VimHostContext::default());
        keymap.handle_key(
            Key::Char('x'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(doc.text(), "i");
        assert!(doc.can_undo());
        assert!(doc.undo());
        assert_eq!(doc.text(), "hi");
    }

    /// `d/baz<CR>`, but with the host taking `/` over the instant it's
    /// pressed instead of letting `VimKeymap`'s own grammar collect the
    /// pattern a key at a time — a minimal stand-in for a host with its
    /// own `/`/`?`/`:` prompt widget: `d` still reaches `handle_key`
    /// normally, `host_may_open_prompt('/')` tells the host it may take
    /// the next key over, and the finished pattern reaches the keymap
    /// through `submit_prompt` once the host's own widget collects it.
    #[test]
    fn vim_keymap_lets_a_host_owned_prompt_keep_a_pending_operator_alive() {
        let mut doc = Document::from_text("foo bar baz", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut keymap = VimKeymap::new(VimHostContext::default());

        keymap.handle_key(
            Key::Char('d'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert!(
            keymap.host_may_open_prompt('/'),
            "a host may take `/` over with `d` still pending"
        );

        let effects = keymap.submit_prompt('/', "baz", &mut doc, &mut sel, &mut regs);

        assert_eq!(doc.text(), "baz");
        assert_eq!(sel.primary().head, Pos::new(0, 0));
        assert!(
            effects.iter().any(|e| matches!(e, Effect::UndoGroupBegin)),
            "expected the delete's own undo group: {effects:?}"
        );
        // The deleted text landed in the register store every other
        // `Keymap` call shares, not some store private to the prompt.
        assert_eq!(
            regs.get_register('"'),
            Some(("foo bar ".to_string(), false))
        );
    }

    #[test]
    fn vim_keymap_host_owned_prompt_keeps_the_operator_dot_repeatable() {
        // Continues `vim_keymap_lets_a_host_owned_prompt_keep_a_pending_
        // operator_alive` with a `.`: the host-owned path must leave the
        // engine's dot-repeat state set the same way typing `d/baz<CR>`
        // straight through would, not an abandoned `d` glued onto
        // whatever key runs next.
        let mut doc = Document::from_text("foo X bar X baz", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut keymap = VimKeymap::new(VimHostContext::default());

        keymap.handle_key(
            Key::Char('d'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert!(keymap.host_may_open_prompt('/'));
        keymap.submit_prompt('/', "X", &mut doc, &mut sel, &mut regs);
        assert_eq!(doc.text(), "X bar X baz");

        keymap.handle_key(
            Key::Char('.'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(doc.text(), "X baz");
    }

    #[test]
    fn vim_keymap_cancel_prompt_drops_a_hosts_abandoned_operator() {
        let mut doc = Document::from_text("foo bar baz", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut keymap = VimKeymap::new(VimHostContext::default());

        keymap.handle_key(
            Key::Char('d'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert!(keymap.host_may_open_prompt('/'));
        keymap.cancel_prompt();

        // `d`'s operator is gone, so a plain `x` right after deletes just
        // the character under the cursor instead of running as `d`'s
        // motion.
        keymap.handle_key(
            Key::Char('x'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(doc.text(), "oo bar baz");

        // `.` must repeat only that `x` — not the abandoned `d` followed
        // by `x` misread as its motion, which would leave `last_change`
        // as an unrecognized `[d, x]` that deletes nothing.
        keymap.handle_key(
            Key::Char('.'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(doc.text(), "o bar baz");
    }

    #[test]
    fn vscode_keymap_never_lets_a_host_own_its_prompt() {
        let keymap = VsCodeKeymap::new(VsCodeHostContext::default());
        for trigger in [':', '/', '?'] {
            assert!(!keymap.host_may_open_prompt(trigger));
        }
    }

    #[test]
    fn switching_keymap_preserves_the_views_cursor() {
        // The adapter, not the view, is what's swapped in this test —
        // `view::tests` covers the full `View::set_keymap` round trip.
        let mut doc = Document::from_text("hello world", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();

        let mut vscode = VsCodeKeymap::new(VsCodeHostContext::default());
        vscode.handle_key(
            Key::Named(NamedKey::Right),
            Modifiers::CTRL,
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 5));

        // Switching to vim: a fresh `VimKeymap` reads `sel` (unchanged by
        // the switch itself) on its first call.
        let mut vim = VimKeymap::new(VimHostContext::default());
        vim.handle_key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 5));
        assert_eq!(vim.mode(), quadraui_vim::Mode::Normal);
    }

    #[test]
    fn keymap_commands_round_trip_through_their_command_ids() {
        for cmd in [
            KeymapCommand::Toggle,
            KeymapCommand::Set("excel".to_string()),
            KeymapCommand::Query,
        ] {
            let (name, args) = cmd.to_command();
            assert_eq!(KeymapCommand::from_command(name, &args), Some(cmd));
        }
        assert_eq!(
            KeymapCommand::from_command(KEYMAP_TOGGLE_COMMAND, &["vim".to_string()]),
            None
        );
        assert_eq!(KeymapCommand::from_command("w", &[]), None);
    }

    #[test]
    fn toggle_flips_between_vim_and_the_apps_default() {
        let toggle = KeymapCommand::Toggle;
        assert_eq!(toggle.target("vim", "excel"), Some("excel"));
        assert_eq!(toggle.target("excel", "excel"), Some("vim"));
        assert_eq!(
            KeymapCommand::Set("vscode".into()).target("vim", "vscode"),
            Some("vscode")
        );
        assert_eq!(KeymapCommand::Query.target("vim", "vscode"), None);
    }

    #[test]
    fn at_colon_replays_the_last_ex_command_line() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());
        vim.sync_last_ex_command(Some("d"));

        let effects = vim.handle_key(
            Key::Char('@'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(
            effects,
            Vec::new(),
            "a bare `@` alone just waits for its register/`:`"
        );
        let effects = vim.handle_key(
            Key::Char(':'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(effects, vec![Effect::ExCommand("d".to_string())]);
    }

    #[test]
    fn at_colon_fires_when_the_host_reports_shift_on_at_sign() {
        // `@` sits on Shift on a US layout; GTK's `gdk_modifiers_to_quadraui`
        // and TUI's crossterm mapping both pass that physical Shift key
        // straight through as `mods.shift: true` even though the glyph
        // already says "shifted". `@:` must still fire.
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());
        vim.sync_last_ex_command(Some("d"));

        let shift = Modifiers::SHIFT;
        let effects = vim.handle_key(Key::Char('@'), shift, &mut doc, &mut sel, &mut regs);
        assert_eq!(
            effects,
            Vec::new(),
            "a bare `@` alone just waits for its register/`:`"
        );
        let effects = vim.handle_key(Key::Char(':'), shift, &mut doc, &mut sel, &mut regs);
        assert_eq!(effects, vec![Effect::ExCommand("d".to_string())]);
    }

    #[test]
    fn at_colon_with_nothing_recorded_yet_is_a_no_op() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        let mut vim = VimKeymap::new(VimHostContext::default());

        vim.handle_key(
            Key::Char('@'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        let effects = vim.handle_key(
            Key::Char(':'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(effects, Vec::new());
    }

    #[test]
    fn a_key_other_than_colon_after_at_sign_still_plays_its_own_register() {
        // `@:` must not swallow an ordinary `@{reg}` — only the second
        // key of `@:` itself is special-cased.
        use quadraui_text::RegisterStore;

        let mut doc = Document::from_text("ab", UndoKind::Linear);
        let mut sel = Selections::default();
        let mut regs = Registers::new();
        regs.set_register('a', "x".to_string(), false);
        let mut vim = VimKeymap::new(VimHostContext::default());
        vim.sync_last_ex_command(Some("d"));

        vim.handle_key(
            Key::Char('@'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        vim.handle_key(
            Key::Char('a'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert_eq!(
            doc.text(),
            "b",
            "register a's own macro (`x`) must have played"
        );

        // The flag `@a` left behind must also be gone — a later bare `:`
        // on its own must not be mistaken for `@:`'s own completion.
        let effects = vim.handle_key(
            Key::Char(':'),
            Modifiers::default(),
            &mut doc,
            &mut sel,
            &mut regs,
        );
        assert!(
            effects.iter().all(|e| !matches!(e, Effect::ExCommand(_))),
            "a bare `:` right after `@a` must not replay the last command line: {effects:?}"
        );
    }
}

/// `&`/`g&` driven end to end through an [`crate::Editor`] — the vim
/// engine hands the ex line over, the editor's ex layer runs it — each
/// checked against the text and cursor Neovim ends with (`&` unmapped,
/// so it is Vim's own `:s`).
#[cfg(test)]
mod repeat_substitute_tests {
    use super::*;
    use crate::document::UndoKind;
    use crate::host::EditorHost;
    use crate::{Editor, ViewId};
    use quadraui_text::{NamedKey, Pos};

    #[derive(Default)]
    struct MessageHost {
        messages: Vec<String>,
    }
    impl EditorHost for MessageHost {
        fn message(&mut self, text: String) {
            self.messages.push(text);
        }
    }

    fn session(text: &str) -> (Editor, ViewId, crate::DocumentId) {
        let mut editor = Editor::new();
        let doc = editor.open_document(text, UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        (editor, view, doc)
    }

    /// Types `keys` into `view`, `<CR>`/`<Esc>` spelled the way the
    /// corpus spells them.
    fn type_keys(editor: &mut Editor, host: &mut MessageHost, view: ViewId, keys: &str) {
        let mut rest = keys;
        while !rest.is_empty() {
            let (key, len) = if rest.starts_with("<CR>") {
                (Key::Named(NamedKey::Enter), 4)
            } else if rest.starts_with("<Esc>") {
                (Key::Named(NamedKey::Escape), 5)
            } else {
                let c = rest.chars().next().unwrap();
                (Key::Char(c), c.len_utf8())
            };
            editor.handle_key(host, view, key, Modifiers::default());
            rest = &rest[len..];
        }
    }

    fn run(text: &str, keys: &str) -> (String, Pos, Vec<String>) {
        let (mut editor, view, doc) = session(text);
        let mut host = MessageHost::default();
        type_keys(&mut editor, &mut host, view, keys);
        (
            editor.document(doc).unwrap().text(),
            editor.view(view).unwrap().selections().primary().head,
            host.messages,
        )
    }

    #[test]
    fn ampersand_repeats_the_last_substitute_on_the_next_line_without_its_flags() {
        // corpus `dot:& repeat sub`
        let (text, cursor, _) = run("a a a\na a", ":s/a/b/<CR>j&");
        assert_eq!(text, "b a a\nb a");
        assert_eq!(cursor, Pos::new(1, 0));
        // corpus `misc:& after &&`: the `g` flag is not kept.
        let (text, cursor, _) = run("a a a\na a a", ":s/a/b/g<CR>j&");
        assert_eq!(text, "b b b\nb a a");
        assert_eq!(cursor, Pos::new(1, 0));
    }

    #[test]
    fn a_counted_ampersand_covers_that_many_lines() {
        let (text, cursor, _) = run("a a\na a\na a", ":s/a/b/<CR>j2&");
        assert_eq!(text, "b a\nb a\nb a");
        assert_eq!(cursor, Pos::new(2, 0));
    }

    #[test]
    fn g_ampersand_repeats_the_last_substitute_on_every_line_with_its_flags() {
        // corpus `dot:g&`
        let (text, cursor, _) = run("a a\na a", ":s/a/b/g<CR>g&");
        assert_eq!(text, "b b\nb b");
        assert_eq!(cursor, Pos::new(1, 0));
        // corpus `misc:g& after range`
        let (text, cursor, _) = run("a\na\na", ":1s/a/b/<CR>g&");
        assert_eq!(text, "b\nb\nb");
        assert_eq!(cursor, Pos::new(2, 0));
    }

    #[test]
    fn g_ampersand_uses_the_last_search_pattern_with_the_last_replacement() {
        let (text, cursor, _) = run("a a\na a\nfoo a", ":s/a/b/g<CR>/foo<CR>g&");
        assert_eq!(text, "b b\na a\nb a");
        assert_eq!(cursor, Pos::new(2, 0));
    }

    #[test]
    fn undo_after_g_ampersand_reverts_the_whole_repeat_in_one_step() {
        let (text, cursor, _) = run("a a\na a\nfoo a", ":s/a/b/g<CR>g&u");
        assert_eq!(text, "b b\na a\nfoo a");
        assert_eq!(cursor, Pos::new(1, 0));
        let (text, cursor, _) = run("a a\na a\nfoo a", ":s/a/b/g<CR>/foo<CR>g&u");
        assert_eq!(text, "b b\na a\nfoo a");
        assert_eq!(cursor, Pos::new(2, 0));
    }

    #[test]
    fn with_no_previous_substitute_both_report_vims_error_and_leave_the_text() {
        let (text, _, messages) = run("a a\na a", "&");
        assert_eq!(text, "a a\na a");
        assert!(messages.iter().any(|m| m.contains("E33")), "{messages:?}");
        let (text, _, messages) = run("a a\na a", "g&");
        assert_eq!(text, "a a\na a");
        assert!(messages.iter().any(|m| m.contains("E35")), "{messages:?}");
    }
}
