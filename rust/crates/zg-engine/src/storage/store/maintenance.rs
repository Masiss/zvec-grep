//! What a maintenance run leaves owed, as a pure decision.
//!
//! `finalize_writes_detailed` coordinates five facts: the `dirty` bitmask (per
//! collection), `needs_optimize` (mirrored by the durable `optimize.pending`
//! marker), `forced_maintenance` (a fresh build seals everything), `optimizing`
//! (a run is in flight) and `write_generation` (writes that arrived during the
//! run). Several of them are legitimately true at once, so they are not
//! alternatives of one enum.
//!
//! The rules that *are* decision-shaped — what the run leaves behind — are
//! extracted here so they can be table-tested without native storage. The
//! transition table is in `rust/docs/store-maintenance-state-20261210.md`.

/// Collections whose writes are not yet folded into their indexes.
pub(super) type Dirty = u8;

/// What one maintenance run actually did, and what it could not.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct RunOutcome {
    /// Bits this run settled. Only these may be cleared.
    pub acted: Dirty,
    /// Bits the run had to leave for the next attempt, or `None`.
    pub deferred: Option<Dirty>,
}

/// What the state should hold after the run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Settled {
    pub dirty: Dirty,
    pub forced: bool,
    /// Whether the next pass must run maintenance again, which is also whether
    /// the durable marker stays.
    pub owes_work: bool,
}

/// The rules, in the order they matter.
///
/// A generation change means a concurrent writer reused one of the bits this run
/// settled, so nothing is cleared: the run's view of the dirty set no longer
/// describes the store. A deferred bit is re-ORed because the run consumed it
/// from the snapshot without settling it. Only when the generation is unchanged,
/// nothing is left dirty, nothing is deferred and no forced flag remains is the
/// work considered settled and the marker removed.
pub(super) const fn settle(
    dirty: Dirty,
    forced: bool,
    run_generation: u64,
    current_generation: u64,
    outcome: RunOutcome,
) -> Settled {
    if current_generation != run_generation {
        // Writes arrived in flight: keep every bit and the forced flag.
        return Settled {
            dirty,
            forced,
            owes_work: true,
        };
    }
    let mut next = dirty & !outcome.acted;
    if let Some(retained) = outcome.deferred {
        next |= retained;
    }
    let forced_next = forced && outcome.deferred.is_some();
    Settled {
        dirty: next,
        forced: forced_next,
        owes_work: next != 0 || forced_next || outcome.deferred.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: Dirty = 1 << 2;

    fn run(acted: Dirty, deferred: Option<Dirty>) -> RunOutcome {
        RunOutcome { acted, deferred }
    }

    /// One row per reachable combination of the five facts.
    #[test]
    fn the_settle_table() {
        struct Row {
            name: &'static str,
            dirty: Dirty,
            forced: bool,
            generation_changed: bool,
            outcome: RunOutcome,
            expect: Settled,
        }
        let rows = [
            Row {
                name: "settles everything it acted on",
                dirty: FILES,
                forced: false,
                generation_changed: false,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: 0,
                    forced: false,
                    owes_work: false,
                },
            },
            Row {
                name: "keeps a bit this run did not act on",
                dirty: FILES | (1 << 0),
                forced: false,
                generation_changed: false,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: 1 << 0,
                    forced: false,
                    owes_work: true,
                },
            },
            Row {
                name: "a forced run clears the forced flag once it acted",
                dirty: FILES,
                forced: true,
                generation_changed: false,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: 0,
                    forced: false,
                    owes_work: false,
                },
            },
            Row {
                name: "a forced run that deferred keeps the flag",
                dirty: FILES,
                forced: true,
                generation_changed: false,
                outcome: run(0, Some(FILES)),
                expect: Settled {
                    dirty: FILES,
                    forced: true,
                    owes_work: true,
                },
            },
            Row {
                name: "a deferred bit is re-ORed even if acted on",
                dirty: FILES,
                forced: false,
                generation_changed: false,
                outcome: run(FILES, Some(1 << 0)),
                expect: Settled {
                    dirty: 1 << 0,
                    forced: false,
                    owes_work: true,
                },
            },
            Row {
                name: "a generation change preserves every bit and the flag",
                dirty: FILES,
                forced: true,
                generation_changed: true,
                outcome: run(FILES, None),
                expect: Settled {
                    dirty: FILES,
                    forced: true,
                    owes_work: true,
                },
            },
            Row {
                name: "a run with nothing dirty is settled",
                dirty: 0,
                forced: false,
                generation_changed: false,
                outcome: run(0, None),
                expect: Settled {
                    dirty: 0,
                    forced: false,
                    owes_work: false,
                },
            },
        ];
        for row in rows {
            let settled = settle(
                row.dirty,
                row.forced,
                7,
                if row.generation_changed { 8 } else { 7 },
                row.outcome,
            );
            assert_eq!(settled, row.expect, "{}", row.name);
            assert_eq!(
                settled.owes_work,
                settled.dirty != 0 || settled.forced || row.outcome.deferred.is_some(),
                "{}: the marker must mirror the debt",
                row.name
            );
        }
    }

    #[test]
    fn a_deferred_run_always_owes_work() {
        for dirty in [0, FILES] {
            let settled = settle(dirty, false, 1, 1, run(0, Some(FILES)));
            assert!(settled.owes_work, "deferral is debt even with no bits left");
        }
    }

    #[test]
    fn a_settled_run_never_owes_work() {
        let settled = settle(FILES, false, 3, 3, run(FILES, None));
        assert!(!settled.owes_work);
        assert!(settled.dirty == 0 && !settled.forced);
    }
}
