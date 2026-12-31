//! Undo storage behind one API with two backends.
//!
//! [`UndoHistory`] is what [`crate::Document`] drives; it wraps either:
//!
//! - [`UndoStack`] — linear history, `u`/`<C-r>` only. A fresh edit after
//!   an undo discards whatever was undone.
//! - [`UndoTree`] — a tree of every state ever committed, so an edit made
//!   after undoing doesn't discard the abandoned branch; it survives and
//!   stays reachable by [`UndoHistory::tree_jump_to`], the layer
//!   `:earlier`/`:later` parity is built on (vimcode's own
//!   `core/buffer_manager.rs::UndoTree`, which this is a generic port of —
//!   minus wall-clock navigation and undofile persistence, both out of
//!   scope here).
//!
//! Both store whatever snapshot type `T` [`crate::Document`] hands them
//! (its buffer text plus its marks) — full snapshots, not op deltas, same
//! choice vimcode's own `UndoNode` makes: a node already holds the exact
//! state to restore, so jumping to it (including across branches) never
//! needs to replay a chain of edits to get there.

use std::collections::VecDeque;

/// Generic bounded undo/redo stack over snapshots of type `T`, unbounded
/// via [`UndoStack::new`]. A self-contained copy of the same linear
/// two-stack algorithm this crate's own [`UndoTree`] backend sits next to
/// — kept local rather than shared so this crate carries no dependency
/// back on a widget library for a data-structure this small.
///
/// `record` pushes the pre-mutation state onto the undo side and clears
/// any redo history (a fresh edit invalidates a previously-undone
/// future). `undo`/`redo` take the caller's *current* live state so they
/// can push it onto the opposite side.
#[derive(Debug, Clone)]
pub(crate) struct UndoStack<T> {
    past: VecDeque<T>,
    future: Vec<T>,
    /// [`Self::set_limit`]'s current value — `None` (the default) keeps
    /// every committed step for the stack's whole lifetime.
    limit: Option<usize>,
}

impl<T> UndoStack<T> {
    fn new() -> Self {
        Self {
            past: VecDeque::new(),
            future: Vec::new(),
            limit: None,
        }
    }

    /// Record `before` — the state immediately prior to a mutation the
    /// caller is about to apply. Clears the redo side.
    fn record(&mut self, before: T) {
        self.past.push_back(before);
        self.future.clear();
        self.trim();
    }

    /// Caps [`Self::past`] at `limit` entries, oldest dropped first —
    /// `None` removes the cap. Applied immediately, so lowering the limit
    /// trims existing history right away rather than waiting for the next
    /// commit.
    fn set_limit(&mut self, limit: Option<usize>) {
        self.limit = limit;
        self.trim();
    }

    fn limit(&self) -> Option<usize> {
        self.limit
    }

    fn trim(&mut self) {
        if let Some(limit) = self.limit {
            while self.past.len() > limit {
                self.past.pop_front();
            }
        }
    }

    /// Undo one step. `current` is the caller's live state — pushed onto
    /// the redo side so a following [`Self::redo`] can restore it.
    fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.past.pop_back()?;
        self.future.push(current);
        Some(prev)
    }

    /// Redo one step, mirroring [`Self::undo`]: `current` is pushed back
    /// onto the undo side.
    fn redo(&mut self, current: T) -> Option<T> {
        let next = self.future.pop()?;
        self.past.push_back(current);
        Some(next)
    }

    fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Drop all history.
    fn clear(&mut self) {
        self.past.clear();
        self.future.clear();
    }
}

/// Which backend a [`crate::Document`]'s undo history uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoKind {
    /// [`UndoStack`] — linear, `u`/`<C-r>` only.
    Linear,
    /// [`UndoTree`] — every branch stays reachable.
    Tree,
}

/// One state in a [`UndoTree`]: a snapshot plus its place in the tree.
#[derive(Debug, Clone)]
struct UndoNode<T> {
    parent: Option<usize>,
    children: Vec<usize>,
    /// The child most recently arrived at going *forward* (redo/jump),
    /// preferred by [`UndoTree::redo`] over an older sibling — mirrors
    /// vimcode's `UndoNode::last_child`.
    last_child: Option<usize>,
    state: T,
}

/// A tree of every state ever committed, arena-indexed; see the module
/// doc. A node's arena index (`usize`) is a stable id a caller can hold
/// onto and jump back to with [`UndoHistory::tree_jump_to`] even after
/// the active branch has moved elsewhere — *unless* [`Self::set_limit`]
/// has since trimmed it, in which case that id simply no longer names
/// anything (see [`Self::trim`]): a slot [`Self::trim`] drops is left as
/// `None` (a tombstone) rather than removed, so every other id keeps its
/// original meaning.
#[derive(Debug, Clone)]
pub(crate) struct UndoTree<T> {
    nodes: Vec<Option<UndoNode<T>>>,
    current: usize,
    /// The tree's current root — not always index `0` once [`Self::trim`]
    /// has advanced it past one or more tombstoned ancestors.
    root: usize,
    /// [`Self::set_limit`]'s current value.
    limit: Option<usize>,
    /// Count of live (non-tombstoned) nodes — tracked separately from
    /// `nodes.len()`, which never shrinks, so [`Self::trim`] has a cheap
    /// way to tell when it's done.
    live: usize,
}

impl<T: Clone> UndoTree<T> {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            current: 0,
            root: 0,
            limit: None,
            live: 0,
        }
    }

    fn node(&self, id: usize) -> Option<&UndoNode<T>> {
        self.nodes.get(id)?.as_ref()
    }

    fn node_mut(&mut self, id: usize) -> Option<&mut UndoNode<T>> {
        self.nodes.get_mut(id)?.as_mut()
    }

    /// Seeds the root (the state before any edit) the first time this tree
    /// is used. A no-op once the root already exists.
    fn ensure_root(&mut self, state: T) {
        if !self.nodes.is_empty() {
            return;
        }
        self.nodes.push(Some(UndoNode {
            parent: None,
            children: Vec::new(),
            last_child: None,
            state,
        }));
        self.current = 0;
        self.root = 0;
        self.live = 1;
    }

    /// Commits `state` as a new child of the current node, and moves onto
    /// it.
    fn commit(&mut self, state: T) {
        let parent = self.current;
        let idx = self.nodes.len();
        self.nodes.push(Some(UndoNode {
            parent: Some(parent),
            children: Vec::new(),
            last_child: None,
            state,
        }));
        self.live += 1;
        if let Some(p) = self.node_mut(parent) {
            p.children.push(idx);
            p.last_child = Some(idx);
        }
        self.current = idx;
        self.trim();
    }

    /// Caps the tree at `limit` undoable steps (`limit + 1` live nodes,
    /// counting the root) — `None` removes the cap. Applied immediately,
    /// same as [`UndoStack::set_limit`].
    fn set_limit(&mut self, limit: Option<usize>) {
        self.limit = limit;
        self.trim();
    }

    fn limit(&self) -> Option<usize> {
        self.limit
    }

    /// Drops the tree's oldest history until it fits [`Self::limit`] —
    /// only ever by tombstoning a purely linear prefix from the root:
    /// once a root has more than one child, which branch to keep isn't
    /// this cap's call, so trimming stops there even past the limit. The
    /// root itself is never a "step" — it's the state before any edit —
    /// so the cap keeps `limit + 1` live nodes, matching
    /// [`UndoStack::set_limit`]'s `limit` *undoable steps*. If
    /// [`Self::current`] is sitting at the root that would be dropped
    /// next, trimming stops: that node is the document's live state, and
    /// can't be dropped just because the limit says so — a later edit
    /// from there must still be committed as its child, not as a child
    /// of a node the document was never actually sitting on.
    fn trim(&mut self) {
        let Some(limit) = self.limit else { return };
        let cap = limit.saturating_add(1);
        while self.live > cap {
            let Some(root) = self.node(self.root) else {
                break;
            };
            if root.children.len() != 1 {
                break;
            }
            if self.current == self.root {
                break;
            }
            let only_child = root.children[0];
            self.nodes[self.root] = None;
            self.live -= 1;
            if let Some(child) = self.node_mut(only_child) {
                child.parent = None;
            }
            self.root = only_child;
        }
    }

    fn undo(&mut self) -> Option<T> {
        let parent = self.node(self.current)?.parent?;
        self.current = parent;
        Some(self.node(parent)?.state.clone())
    }

    fn redo(&mut self) -> Option<T> {
        let node = self.node(self.current)?;
        let target = node.last_child.or_else(|| node.children.last().copied())?;
        self.current = target;
        Some(self.node(target)?.state.clone())
    }

    fn can_undo(&self) -> bool {
        self.node(self.current).is_some_and(|n| n.parent.is_some())
    }

    fn can_redo(&self) -> bool {
        self.node(self.current)
            .is_some_and(|n| !n.children.is_empty())
    }

    fn current_id(&self) -> Option<usize> {
        (self.live > 0).then_some(self.current)
    }

    fn children_of_current(&self) -> Vec<usize> {
        self.node(self.current)
            .map(|n| n.children.clone())
            .unwrap_or_default()
    }

    /// Jumps straight to node `id`, however far from the current node it
    /// is — including a sibling branch a later edit abandoned. `None` if
    /// `id` doesn't name a node, including one [`Self::trim`] has since
    /// tombstoned.
    fn jump_to(&mut self, id: usize) -> Option<T> {
        let state = self.node(id)?.state.clone();
        if let Some(parent) = self.node(id)?.parent {
            if let Some(p) = self.node_mut(parent) {
                p.last_child = Some(id);
            }
        }
        self.current = id;
        Some(state)
    }
}

/// Undo storage behind one API, over either backend named by [`UndoKind`].
#[derive(Debug, Clone)]
pub(crate) enum UndoHistory<T> {
    Linear(UndoStack<T>),
    Tree(UndoTree<T>),
}

impl<T: Clone> UndoHistory<T> {
    pub(crate) fn new(kind: UndoKind) -> Self {
        match kind {
            UndoKind::Linear => Self::Linear(UndoStack::new()),
            UndoKind::Tree => Self::Tree(UndoTree::new()),
        }
    }

    pub(crate) fn kind(&self) -> UndoKind {
        match self {
            Self::Linear(_) => UndoKind::Linear,
            Self::Tree(_) => UndoKind::Tree,
        }
    }

    /// Records a commit: `before` is the state just prior to the edit(s)
    /// that produced the document's current live state, `after` is that
    /// current state. Both backends treat this as one undo step —
    /// grouping several edits into a single commit (`UndoGroupBegin`/
    /// `UndoGroupEnd`) is [`crate::Document`]'s job, done by only calling
    /// this once per group.
    pub(crate) fn commit(&mut self, before: T, after: T) {
        match self {
            Self::Linear(stack) => stack.record(before),
            Self::Tree(tree) => {
                tree.ensure_root(before);
                tree.commit(after);
            }
        }
    }

    /// Undo one step. `current` is the document's live state, needed by
    /// the linear backend to push onto its redo side.
    pub(crate) fn undo(&mut self, current: T) -> Option<T> {
        match self {
            Self::Linear(stack) => stack.undo(current),
            Self::Tree(tree) => tree.undo(),
        }
    }

    /// Redo one step. See [`Self::undo`] for `current`.
    pub(crate) fn redo(&mut self, current: T) -> Option<T> {
        match self {
            Self::Linear(stack) => stack.redo(current),
            Self::Tree(tree) => tree.redo(),
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        match self {
            Self::Linear(stack) => stack.can_undo(),
            Self::Tree(tree) => tree.can_undo(),
        }
    }

    pub(crate) fn can_redo(&self) -> bool {
        match self {
            Self::Linear(stack) => stack.can_redo(),
            Self::Tree(tree) => tree.can_redo(),
        }
    }

    /// Drops all history. [`Self::set_limit`]'s own value survives this —
    /// it configures the backend, not a piece of the history itself.
    pub(crate) fn clear(&mut self) {
        match self {
            Self::Linear(stack) => stack.clear(),
            Self::Tree(tree) => {
                let limit = tree.limit;
                *tree = UndoTree::new();
                tree.limit = limit;
            }
        }
    }

    /// Caps committed history at `limit` steps — `None` removes the cap.
    /// See [`UndoStack::set_limit`]/[`UndoTree::set_limit`].
    pub(crate) fn set_limit(&mut self, limit: Option<usize>) {
        match self {
            Self::Linear(stack) => stack.set_limit(limit),
            Self::Tree(tree) => tree.set_limit(limit),
        }
    }

    pub(crate) fn limit(&self) -> Option<usize> {
        match self {
            Self::Linear(stack) => stack.limit(),
            Self::Tree(tree) => tree.limit(),
        }
    }

    /// How many [`Self::redo`] steps the linear backend has queued up, or
    /// `None` for the tree backend, whose position [`Self::tree_current_id`]
    /// names exactly instead.
    pub(crate) fn linear_redo_depth(&self) -> Option<usize> {
        match self {
            Self::Linear(stack) => Some(stack.future.len()),
            Self::Tree(_) => None,
        }
    }

    /// The current node's id, or `None` for the linear backend (which has
    /// no tree to name a node in) or an empty tree.
    pub(crate) fn tree_current_id(&self) -> Option<usize> {
        match self {
            Self::Linear(_) => None,
            Self::Tree(tree) => tree.current_id(),
        }
    }

    /// Every child of the current node — including ones a later edit from
    /// the same node abandoned. `None` for the linear backend.
    pub(crate) fn tree_children_of_current(&self) -> Option<Vec<usize>> {
        match self {
            Self::Linear(_) => None,
            Self::Tree(tree) => Some(tree.children_of_current()),
        }
    }

    /// Jumps straight to node `id` — the `:earlier`/`:later`-style
    /// cross-branch move a linear backend cannot do. `None` for the
    /// linear backend or an unknown `id`.
    pub(crate) fn tree_jump_to(&mut self, id: usize) -> Option<T> {
        match self {
            Self::Linear(_) => None,
            Self::Tree(tree) => tree.jump_to(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_undo_redo_round_trips() {
        let mut history = UndoHistory::new(UndoKind::Linear);
        history.commit(0, 1);
        history.commit(1, 2);
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.undo(1), Some(0));
        assert_eq!(history.undo(0), None);
        assert_eq!(history.redo(0), Some(1));
        assert_eq!(history.redo(1), Some(2));
    }

    #[test]
    fn tree_undo_redo_round_trips() {
        let mut history = UndoHistory::new(UndoKind::Tree);
        history.commit(0, 1);
        history.commit(1, 2);
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.undo(1), Some(0));
        assert_eq!(history.undo(0), None);
        assert_eq!(history.redo(0), Some(1));
        assert_eq!(history.redo(1), Some(2));
    }

    #[test]
    fn tree_branch_survives_being_abandoned() {
        let mut history = UndoHistory::new(UndoKind::Tree);
        history.commit(0, 1); // root(0) -> A(1)
        let branch_a = history.tree_current_id().unwrap();
        history.undo(1); // back to root
        history.commit(0, 2); // root(0) -> B(2), abandoning A
        assert_eq!(history.tree_current_id().map(|_| ()), Some(()));

        // A is still reachable, and still holds its own state.
        let restored = history.tree_jump_to(branch_a);
        assert_eq!(restored, Some(1));

        // The root still lists both children.
        history.undo(1);
        let mut children = history.tree_children_of_current().unwrap();
        children.sort_unstable();
        assert_eq!(children.len(), 2);
    }

    #[test]
    fn linear_backend_has_no_tree_navigation() {
        let history: UndoHistory<i32> = UndoHistory::new(UndoKind::Linear);
        assert_eq!(history.tree_current_id(), None);
        assert_eq!(history.tree_children_of_current(), None);
    }

    #[test]
    fn linear_backend_discards_an_abandoned_branch() {
        let mut history = UndoHistory::new(UndoKind::Linear);
        history.commit(0, 1);
        assert_eq!(history.undo(1), Some(0));
        history.commit(0, 2); // fresh edit after an undo
        assert!(!history.can_redo(), "a new edit must drop the redo branch");
    }

    #[test]
    fn linear_backend_caps_history_at_the_configured_limit() {
        let mut history = UndoHistory::new(UndoKind::Linear);
        assert_eq!(history.limit(), None, "unbounded by default");
        history.set_limit(Some(2));
        history.commit(0, 1);
        history.commit(1, 2);
        history.commit(2, 3);
        // Only the last two steps survive; the oldest (0 -> 1) was
        // dropped straight off the tail.
        assert_eq!(history.undo(3), Some(2));
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(
            history.undo(1),
            None,
            "the oldest step must have been dropped"
        );
    }

    #[test]
    fn lowering_the_limit_trims_existing_history_immediately() {
        let mut history = UndoHistory::new(UndoKind::Linear);
        history.commit(0, 1);
        history.commit(1, 2);
        history.set_limit(Some(1));
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(
            history.undo(1),
            None,
            "set_limit must trim right away, not wait for the next commit"
        );
    }

    #[test]
    fn tree_backend_trims_a_linear_prefix_at_the_configured_limit() {
        let mut history = UndoHistory::new(UndoKind::Tree);
        history.set_limit(Some(2));
        history.commit(0, 1);
        history.commit(1, 2);
        history.commit(2, 3);
        // `limit` undoable steps survive — the root is a node, not a
        // step, so the cap keeps `limit + 1` live nodes, matching the
        // linear backend's `limit` undoable steps.
        assert_eq!(history.undo(3), Some(2));
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(
            history.undo(1),
            None,
            "only `limit` undoable steps must survive"
        );
    }

    /// Lowering the limit while the user has undone all the way back to
    /// the root must not move `current` onto the still-live child: the
    /// document's live state really is the root's, so a later edit from
    /// there has to be committed as the root's own child, and undoing it
    /// must land back on the root — not skip past a child the user had
    /// already undone.
    #[test]
    fn trim_does_not_advance_current_past_the_users_live_state() {
        let mut history = UndoHistory::new(UndoKind::Tree);
        history.commit(0, 1);
        history.commit(1, 2);
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.undo(1), Some(0));
        history.set_limit(Some(1));

        // Redo from the root must still land on the direct child's state
        // (1), not skip ahead to the grandchild (2) the way it would if
        // trimming had wrongly advanced `current` onto that child.
        assert_eq!(history.redo(0), Some(1));
        assert_eq!(history.undo(1), Some(0), "undo the redo back to the root");

        // A fresh edit made from the root is committed as the root's own
        // child, so undoing it lands back on the root rather than on the
        // edit the user had already undone.
        history.commit(0, 3);
        assert_eq!(history.undo(3), Some(0));
    }

    /// Once a root has more than one child, trimming can't drop it
    /// without choosing which branch to keep — not this cap's call — so
    /// it stops there even past the configured limit.
    #[test]
    fn tree_backend_stops_trimming_at_a_branch_point() {
        let mut history = UndoHistory::new(UndoKind::Tree);
        history.commit(0, 1); // root(0) -> A(1)
        history.undo(1); // back to root
        history.commit(0, 2); // root(0) -> B(2), abandoning A: root now branches
        history.set_limit(Some(1)); // 3 live nodes, over the cap
        assert_eq!(
            history.undo(2),
            Some(0),
            "the root must survive since trimming it would have to pick a branch"
        );
    }
}
