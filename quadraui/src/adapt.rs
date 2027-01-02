//! The general "not enough room" policy a container runs over its own
//! children, instead of overflowing silently or panicking.
//!
//! [`crate::primitives::container::Container`] is the first caller: its
//! `Primitive::layout` runs [`adapt`] over each
//! [`Flow::Row`][crate::primitives::container::Flow::Row]/
//! [`Flow::Column`][crate::primitives::container::Flow::Column] child's
//! natural main-axis size before handing the result to
//! [`crate::layout::stack::stack_rects`], and reports what it did as the
//! [`AdaptReport`] stored on
//! [`crate::primitives::container::ContainerLayout::adapt`].
//!
//! [`adapt`] generalises the two-pass shape
//! [`crate::primitives::toolbar::cell_layout`]'s own group-degrade ladder
//! already uses for a narrow [`crate::primitives::toolbar::Toolbar`] (step
//! every candidate's cheaper option first, lowest priority and most
//! trailing first, re-checking fit after every step, and only reaching for
//! the next step once the cheaper one is exhausted): here the two steps are
//! [`AdaptState::Collapsed`] (shrink to [`AdaptCandidate::floor`]) and, only
//! under [`Overflow::Menu`], [`AdaptState::Overflowed`] (shed out of the
//! main flow entirely) — rather than a widget-specific ladder of label-drop
//! tiers, so any container of arbitrary children can reuse the same pass
//! instead of inventing its own.

/// How eagerly a child sheds relative to its siblings when its container
/// can't fit every child at its natural size. Lower sheds first; siblings
/// at equal priority shed in reverse declaration order (the trailing one
/// first) — the same tie-break
/// [`crate::primitives::toolbar::cell_layout::choose_group_tiers`] already
/// uses for its own right-to-left degrade order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Priority(pub i32);

impl Priority {
    /// Sheds before every sibling left at [`Self::NORMAL`]/[`Self::HIGH`].
    pub const LOW: Self = Self(-1);
    /// The default every child not otherwise configured carries.
    pub const NORMAL: Self = Self(0);
    /// Sheds only once every [`Self::NORMAL`]/[`Self::LOW`] sibling already
    /// has.
    pub const HIGH: Self = Self(1);
}

/// What a container does with a child it still can't fit once every
/// lower-priority sibling has collapsed to its own floor size.
///
/// `#[non_exhaustive]`: a later slice may add a variant (e.g. a `Wrap`
/// that starts a new line instead of shedding) without breaking a
/// downstream match.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    /// Leave it collapsed at its floor size — today's behaviour for a
    /// container with no `Overflow` field of its own: nothing ever sheds
    /// out of the main flow, and [`adapt`] reports
    /// [`AdaptReport::floor_reached`] instead once even every child's
    /// floor doesn't fit.
    #[default]
    Clip,
    /// Shed it out of the main flow instead — see
    /// [`crate::primitives::container::Container::menu_projection`] for
    /// the read-only view of what landed here.
    Menu,
}

/// Where one child landed after an [`adapt`] pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdaptState {
    /// Painted at its natural size — [`adapt`]'s starting state for every
    /// candidate.
    Shown,
    /// Painted at [`AdaptCandidate::floor`] instead of its natural size.
    Collapsed,
    /// Shed out of the main flow entirely. Only reachable under
    /// [`Overflow::Menu`] — see [`adapt`]'s own doc.
    Overflowed,
}

/// One child's inputs to an [`adapt`] pass: its natural main-axis extent,
/// the smaller extent it can collapse to (`None` when it has no smaller
/// shape to offer, so it skips [`AdaptState::Collapsed`] entirely), and its
/// [`Priority`] among its siblings.
#[derive(Debug, Clone, Copy)]
pub struct AdaptCandidate {
    pub natural: f32,
    pub floor: Option<f32>,
    pub priority: Priority,
}

impl AdaptCandidate {
    /// A candidate with no floor of its own: [`adapt`] can only ever move
    /// it straight from [`AdaptState::Shown`] to [`AdaptState::Overflowed`]
    /// (or leave it alone under [`Overflow::Clip`]).
    pub fn new(natural: f32, priority: Priority) -> Self {
        Self {
            natural,
            floor: None,
            priority,
        }
    }

    /// This candidate with a floor it can collapse to before its
    /// container sheds it.
    pub fn with_floor(mut self, floor: f32) -> Self {
        self.floor = Some(floor);
        self
    }

    /// This candidate's extent at `state` — [`Self::natural`] at
    /// [`AdaptState::Shown`], [`Self::floor`] (falling back to
    /// [`Self::natural`] when it has none) at [`AdaptState::Collapsed`],
    /// and `0.0` at [`AdaptState::Overflowed`] (it contributes nothing to
    /// the main flow once shed).
    fn extent_at(&self, state: AdaptState) -> f32 {
        match state {
            AdaptState::Shown => self.natural,
            AdaptState::Collapsed => self.floor.unwrap_or(self.natural),
            AdaptState::Overflowed => 0.0,
        }
    }
}

/// What an [`adapt`] pass did to fit its candidates into the space it
/// had — one [`AdaptState`] per candidate, index-aligned with the slice
/// [`adapt`] was given.
#[derive(Debug, Clone, Default)]
pub struct AdaptReport {
    pub states: Vec<AdaptState>,
    /// Every candidate collapsed to its floor (and, under
    /// [`Overflow::Menu`], shed into the overflow menu) and the pass still
    /// didn't fit — even the floor doesn't fit the space available. A host
    /// reacts to this the way it would to any other "out of room" signal
    /// (e.g. shows a scrollbar) instead of the container silently
    /// clipping with no report at all.
    pub floor_reached: bool,
}

impl AdaptReport {
    /// Indices of every candidate [`adapt`] left at `state`, in their
    /// original order.
    pub fn indices_at(&self, state: AdaptState) -> impl Iterator<Item = usize> + '_ {
        self.states
            .iter()
            .enumerate()
            .filter(move |(_, s)| **s == state)
            .map(|(i, _)| i)
    }

    /// Indices of every candidate [`adapt`] shed into the overflow menu —
    /// [`Self::indices_at`] at [`AdaptState::Overflowed`], always empty
    /// under [`Overflow::Clip`].
    pub fn shed(&self) -> impl Iterator<Item = usize> + '_ {
        self.indices_at(AdaptState::Overflowed)
    }
}

/// Order `candidates`' indices lowest [`Priority`] first, ties broken
/// trailing-first (highest index first) — the degrade order every step of
/// [`adapt`] walks.
fn shed_order(candidates: &[AdaptCandidate]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| {
        candidates[a]
            .priority
            .cmp(&candidates[b].priority)
            .then(b.cmp(&a))
    });
    order
}

/// The total main-axis extent `candidates` occupy at `states`, `gap`
/// between every pair of candidates that isn't [`AdaptState::Overflowed`]
/// (a shed candidate leaves no gap behind either — it simply isn't in the
/// main flow).
fn total_extent(candidates: &[AdaptCandidate], states: &[AdaptState], gap: f32) -> f32 {
    let mut total = 0.0;
    let mut seen_one = false;
    for (candidate, state) in candidates.iter().zip(states) {
        if *state == AdaptState::Overflowed {
            continue;
        }
        if seen_one {
            total += gap;
        }
        seen_one = true;
        total += candidate.extent_at(*state);
    }
    total
}

/// Choose an [`AdaptState`] for each of `candidates` so their total extent
/// (`gap` between every pair still in the main flow) fits in `available` —
/// see the module doc for the two-pass shape this generalises from
/// [`crate::primitives::toolbar::cell_layout::choose_group_tiers`].
///
/// Every candidate starts at [`AdaptState::Shown`]; if that already fits,
/// it's returned unchanged and [`AdaptReport::floor_reached`] is `false`.
/// Otherwise:
///
/// 1. Walk [`shed_order`]: collapse each candidate whose
///    [`AdaptCandidate::floor`] is actually smaller than its natural size
///    (a candidate with no floor, or whose floor doesn't shrink anything,
///    is left alone — collapsing it would buy nothing), stopping as soon as
///    the total fits.
/// 2. Only under [`Overflow::Menu`], and only once step 1 has walked every
///    candidate without fitting: walk [`shed_order`] again, shedding each
///    remaining (not yet [`AdaptState::Overflowed`]) candidate in turn,
///    stopping as soon as the total fits.
///
/// If neither step ever fits, every candidate ends at whatever step 1/2
/// left it at (every one [`AdaptState::Collapsed`] or
/// [`AdaptState::Overflowed`] it can be) and [`AdaptReport::floor_reached`]
/// is `true`.
pub fn adapt(
    candidates: &[AdaptCandidate],
    available: f32,
    gap: f32,
    overflow: Overflow,
) -> AdaptReport {
    let mut states = vec![AdaptState::Shown; candidates.len()];
    if total_extent(candidates, &states, gap) <= available {
        return AdaptReport {
            states,
            floor_reached: false,
        };
    }

    let order = shed_order(candidates);
    for &i in &order {
        let Some(floor) = candidates[i].floor else {
            continue;
        };
        if floor >= candidates[i].natural {
            continue;
        }
        states[i] = AdaptState::Collapsed;
        if total_extent(candidates, &states, gap) <= available {
            return AdaptReport {
                states,
                floor_reached: false,
            };
        }
    }

    if overflow == Overflow::Menu {
        for &i in &order {
            if states[i] == AdaptState::Overflowed {
                continue;
            }
            states[i] = AdaptState::Overflowed;
            if total_extent(candidates, &states, gap) <= available {
                return AdaptReport {
                    states,
                    floor_reached: false,
                };
            }
        }
    }

    AdaptReport {
        states,
        floor_reached: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(natural: f32, floor: Option<f32>, priority: Priority) -> AdaptCandidate {
        let mut c = AdaptCandidate::new(natural, priority);
        c.floor = floor;
        c
    }

    #[test]
    fn everything_fitting_stays_shown() {
        let candidates = [
            candidate(10.0, Some(5.0), Priority::NORMAL),
            candidate(10.0, Some(5.0), Priority::NORMAL),
        ];
        let report = adapt(&candidates, 100.0, 1.0, Overflow::Clip);
        assert_eq!(report.states, vec![AdaptState::Shown, AdaptState::Shown]);
        assert!(!report.floor_reached);
    }

    /// Three candidates, one at [`Priority::LOW`]: when nothing fits at
    /// natural size, the low-priority one collapses first, regardless of
    /// its position in the list.
    #[test]
    fn lowest_priority_collapses_first() {
        let candidates = [
            candidate(10.0, Some(8.0), Priority::NORMAL),
            candidate(10.0, Some(2.0), Priority::LOW),
            candidate(10.0, Some(8.0), Priority::NORMAL),
        ];
        // Natural total = 30 + 2 gaps = 32. Collapsing only the LOW one
        // (10 -> 2) gives 10 + 2 + 10 + 2 gaps = 24, which fits.
        let report = adapt(&candidates, 24.0, 1.0, Overflow::Clip);
        assert_eq!(
            report.states,
            vec![AdaptState::Shown, AdaptState::Collapsed, AdaptState::Shown],
            "only the LOW-priority middle candidate should collapse: {:?}",
            report.states
        );
        assert!(!report.floor_reached);
    }

    /// Equal priority: the trailing (highest-index) candidate collapses
    /// first, the same right-to-left order
    /// [`crate::primitives::toolbar::cell_layout::choose_group_tiers`]
    /// already uses.
    #[test]
    fn equal_priority_collapses_trailing_first() {
        let candidates = [
            candidate(10.0, Some(4.0), Priority::NORMAL),
            candidate(10.0, Some(4.0), Priority::NORMAL),
        ];
        // Natural = 21 (10+10+1 gap). Collapsing just one candidate to 4
        // gives 15, which fits under 16.
        let report = adapt(&candidates, 16.0, 1.0, Overflow::Clip);
        assert_eq!(
            report.states,
            vec![AdaptState::Shown, AdaptState::Collapsed],
            "the trailing candidate collapses first: {:?}",
            report.states
        );
    }

    /// A candidate reaches [`AdaptState::Collapsed`] before any candidate
    /// reaches [`AdaptState::Overflowed`]: every collapsible candidate is
    /// tried at step 1 before step 2 sheds anything, even when a later
    /// candidate (by shed order) would have to shed to make room.
    #[test]
    fn every_candidate_collapses_before_any_overflows() {
        let candidates = [
            candidate(10.0, Some(8.0), Priority::NORMAL),
            candidate(10.0, Some(8.0), Priority::LOW),
        ];
        // Natural = 21. Both collapsed = 17. Neither alone is enough to
        // hit 17, so both must collapse before either can be asked to
        // shed; once both collapse they already fit at 17.
        let report = adapt(&candidates, 17.0, 1.0, Overflow::Menu);
        assert_eq!(
            report.states,
            vec![AdaptState::Collapsed, AdaptState::Collapsed],
            "both collapse; neither needs to overflow: {:?}",
            report.states
        );
        assert!(!report.floor_reached);
    }

    /// Once every candidate has collapsed and the pass still doesn't fit,
    /// [`Overflow::Menu`] sheds the lowest-priority one next — reaching
    /// [`AdaptState::Overflowed`] only after [`AdaptState::Collapsed`] was
    /// tried for it.
    #[test]
    fn overflow_menu_sheds_lowest_priority_after_collapse_is_exhausted() {
        let candidates = [
            candidate(10.0, Some(8.0), Priority::NORMAL),
            candidate(10.0, Some(8.0), Priority::LOW),
        ];
        // Collapsed total = 17, still doesn't fit 10. LOW must shed.
        let report = adapt(&candidates, 10.0, 1.0, Overflow::Menu);
        assert_eq!(
            report.states,
            vec![AdaptState::Collapsed, AdaptState::Overflowed],
            "the LOW candidate sheds once collapsing everything isn't enough: {:?}",
            report.states
        );
        assert!(!report.floor_reached);
    }

    /// [`Overflow::Clip`] never sheds — once every candidate has
    /// collapsed and it still doesn't fit, the pass reports
    /// [`AdaptReport::floor_reached`] instead of moving anything to
    /// [`AdaptState::Overflowed`].
    #[test]
    fn clip_reports_the_floor_instead_of_shedding() {
        let candidates = [
            candidate(10.0, Some(8.0), Priority::NORMAL),
            candidate(10.0, Some(8.0), Priority::LOW),
        ];
        let report = adapt(&candidates, 10.0, 1.0, Overflow::Clip);
        assert_eq!(
            report.states,
            vec![AdaptState::Collapsed, AdaptState::Collapsed],
            "nothing ever overflows under Clip: {:?}",
            report.states
        );
        assert!(report.floor_reached);
    }

    /// Even [`Overflow::Menu`] reports the floor once every candidate has
    /// shed and the space is still too small (e.g. `available` is
    /// negative).
    #[test]
    fn overflow_menu_reports_the_floor_once_everything_has_shed() {
        let candidates = [candidate(10.0, Some(8.0), Priority::NORMAL)];
        let report = adapt(&candidates, -1.0, 1.0, Overflow::Menu);
        assert_eq!(report.states, vec![AdaptState::Overflowed]);
        assert!(report.floor_reached);
    }

    /// A candidate with no floor skips [`AdaptState::Collapsed`] entirely —
    /// it moves straight from [`AdaptState::Shown`] to
    /// [`AdaptState::Overflowed`] under [`Overflow::Menu`]. Step 1 visits
    /// it first (lowest priority) and skips it, having no floor to
    /// collapse to, then collapses its floored sibling; step 2 sheds it.
    #[test]
    fn no_floor_skips_straight_to_overflow() {
        let candidates = [
            candidate(10.0, None, Priority::LOW),
            candidate(10.0, Some(8.0), Priority::NORMAL),
        ];
        let report = adapt(&candidates, 15.0, 1.0, Overflow::Menu);
        assert_eq!(
            report.states,
            vec![AdaptState::Overflowed, AdaptState::Collapsed],
            "the floor-less LOW candidate sheds, never passing through Collapsed: {:?}",
            report.states
        );
    }

    #[test]
    fn report_shed_lists_only_overflowed_indices() {
        let candidates = [
            candidate(10.0, Some(8.0), Priority::NORMAL),
            candidate(10.0, Some(8.0), Priority::LOW),
        ];
        let report = adapt(&candidates, 10.0, 1.0, Overflow::Menu);
        assert_eq!(report.shed().collect::<Vec<_>>(), vec![1]);
    }
}
