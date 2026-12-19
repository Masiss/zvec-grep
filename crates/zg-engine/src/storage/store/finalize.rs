//! IndexStore finalization and forced maintenance.

use super::*;

impl IndexStore {
    /// Build indexes and compact accepted writes when needed.
    ///
    /// Native fragment maintenance runs outside the store state lock. The
    /// persistent marker remains the crash-retry barrier, and the generation
    /// check preserves optimization debt from writes that arrive while native
    /// work is in flight. Directory/entity/file maintenance stays under the
    /// store lock because those tables still require mutable handles. The
    /// stages run sequentially: the M3-B overlap candidate was rejected after
    /// it increased concurrent-reader latency (see docs/release/BENCHMARK-RESULTS.md).
    pub(crate) fn finalize_writes(&self) -> EngineResult<()> {
        self.finalize_writes_detailed().map(|_| ())
    }

    /// Forces the next finalize to finish every dirty collection now.
    ///
    /// A fresh build is the maintenance opportunity: its writing segments are
    /// what queries open, so a bounded policy must not leave them unsealed.
    pub(crate) fn force_maintenance(&self) -> EngineResult<()> {
        self.write(|state| {
            state.write_generation = state.write_generation.wrapping_add(1);
            state.maintenance.forced = true;
            Ok(())
        })
    }

    /// Same as [`Self::finalize_writes`], also returning each maintenance
    /// stage's wall duration.
    pub(crate) fn finalize_writes_detailed(&self) -> EngineResult<OptimizeStageTimings> {
        if self.read_only {
            return Ok(Vec::new());
        }
        let shared = self.shared()?;
        let _maintenance = shared
            .maintenance
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let work = self.write(|state| {
            if state.maintenance.running {
                return Ok(None);
            }
            if state.maintenance.needs_optimize
                || state.maintenance.dirty != 0
                || state.maintenance.forced
            {
                state.maintenance.needs_optimize = true;
                state.maintenance.running = true;
                write_record(&state.maintenance.marker, b"")?;
                let fragments = (state.maintenance.dirty & DIRTY_FRAGMENTS != 0)
                    .then(|| Arc::clone(&state.fragments));
                return Ok(Some((
                    fragments,
                    state.maintenance.dirty,
                    state.write_generation,
                    state.maintenance.forced,
                )));
            }
            Ok(None)
        })?;
        let Some((fragments, dirty, generation, forced)) = work else {
            return Ok(Vec::new());
        };
        shared.hooks.finalize_gate.pause_after_snapshot();
        let run = self.run_maintenance(&fragments, dirty, forced);
        let (timings, acted, deferred) = match run {
            Ok(run) => (run.timings, run.acted, run.deferred),
            Err(error) => {
                let _ = self.write(|state| {
                    state.maintenance.running = false;
                    Ok::<(), EngineError>(())
                });
                return Err(error);
            }
        };
        self.write(|state| {
            state.maintenance.running = false;
            // The rules live in `maintenance::settle`, where the transition table
            // asserts them: a generation change preserves everything, a deferred
            // bit is re-ORed, and only a run with nothing left clears the marker.
            let settled = maintenance::settle(
                state.maintenance.dirty,
                state.maintenance.forced,
                generation,
                state.write_generation,
                maintenance::RunOutcome { acted, deferred },
            );
            if !settled.owes_work {
                if self.bulk_ingestion && forced {
                    let staging_marker = shared.path.join(FRESH_STAGING_MARKER);
                    fs::remove_file(&staging_marker).map_err(|error| {
                        io_error("publish fresh staging marker", &staging_marker, &error)
                    })?;
                    sync_directory(&shared.path)?;
                }
                fs::remove_file(&state.maintenance.marker).map_err(|error| {
                    io_error(
                        "clear pending optimization",
                        &state.maintenance.marker,
                        &error,
                    )
                })?;
                state.maintenance.needs_optimize = false;
            } else {
                state.maintenance.needs_optimize = true;
            }
            state.maintenance.dirty = settled.dirty;
            state.maintenance.forced = settled.forced;
            Ok(())
        })?;
        if deferred.is_some() {
            return Err(EngineError::resource_busy(
                "maintenance action deferred because the machine-wide maintenance lease is busy; retry to settle the durable pending marker",
            ));
        }
        Ok(timings)
    }

    fn finish_staging_collections(&self) -> EngineResult<()> {
        self.write(|state| {
            state.directories.finish_staging()?;
            state.entities.finish_staging()?;
            state.files.finish_staging()?;
            state.fragments.finish_staging()?;
            Ok(())
        })
    }

    /// Finishes every dirty collection after a fresh build. Unlike the normal
    /// one-action rotation this seals each writing segment and builds every
    /// missing index, so the first query sees a complete index.
    fn finish_forced_maintenance(
        &self,
        fragments: &Option<Arc<Fragments>>,
        dirty: u8,
    ) -> EngineResult<OptimizeStageTimings> {
        let mut timings: OptimizeStageTimings = Vec::new();
        if let Some(fragments) = fragments {
            resource_profile::snapshot("fragment_seal_start", json!({}));
            let started = Instant::now();
            optimize_with_backoff(|| fragments.seal_all())?;
            timings.push(("index_forced_seal_fragments".to_owned(), started.elapsed()));
            resource_profile::snapshot(
                "fragment_seal_end",
                json!({"elapsed_us": started.elapsed().as_micros()}),
            );
            resource_profile::snapshot("fragment_index_build_start", json!({}));
            let started = Instant::now();
            optimize_with_backoff(|| fragments.build_indexes())?;
            let elapsed = started.elapsed();
            timings.push(("index_forced_build_fragment_indexes".to_owned(), elapsed));
            resource_profile::snapshot(
                "fragment_index_build_end",
                json!({"elapsed_us": elapsed.as_micros()}),
            );
        }
        resource_profile::snapshot("scalar_seal_start", json!({}));
        let started = Instant::now();
        self.write(|state| {
            if dirty & DIRTY_DIRECTORIES != 0 {
                state.directories.seal()?;
            }
            if dirty & DIRTY_ENTITIES != 0 {
                state.entities.seal()?;
            }
            if dirty & DIRTY_FILES != 0 {
                state.files.seal()?;
            }
            Ok(())
        })?;
        timings.push(("index_forced_seal_scalars".to_owned(), started.elapsed()));
        resource_profile::snapshot(
            "scalar_seal_end",
            json!({"elapsed_us": started.elapsed().as_micros()}),
        );
        resource_profile::snapshot("scalar_index_build_start", json!({}));
        let started = Instant::now();
        self.write(|state| {
            if dirty & DIRTY_DIRECTORIES != 0 {
                state.directories.build_indexes()?;
            }
            if dirty & DIRTY_ENTITIES != 0 {
                state.entities.build_indexes()?;
            }
            if dirty & DIRTY_FILES != 0 {
                state.files.build_indexes()?;
            }
            Ok(())
        })?;
        timings.push((
            "index_forced_build_scalar_indexes".to_owned(),
            started.elapsed(),
        ));
        resource_profile::snapshot(
            "scalar_index_build_end",
            json!({"elapsed_us": started.elapsed().as_micros()}),
        );
        Ok(timings)
    }

    /// Flushes every dirty collection, then runs at most one planned action.
    fn run_maintenance(
        &self,
        fragments: &Option<Arc<Fragments>>,
        dirty: u8,
        forced: bool,
    ) -> EngineResult<MaintenanceRun> {
        let hooks = self.shared()?.hooks.clone();
        let mut timings: OptimizeStageTimings = Vec::new();

        if let Some(fragments) = fragments {
            if dirty & DIRTY_FRAGMENTS != 0 {
                let started = Instant::now();
                fragments.flush()?;
                timings.push(("index_flush_fragments".to_owned(), started.elapsed()));
            }
        }
        let flush_started = Instant::now();
        self.write(|state| {
            if dirty & DIRTY_DIRECTORIES != 0 {
                state.directories.flush()?;
            }
            if dirty & DIRTY_ENTITIES != 0 {
                state.entities.flush()?;
            }
            if dirty & DIRTY_FILES != 0 {
                state.files.flush()?;
            }
            Ok(())
        })?;
        timings.push(("index_flush_scalars".to_owned(), flush_started.elapsed()));

        if forced {
            timings.extend(self.finish_forced_maintenance(fragments, dirty)?);
            if self.bulk_ingestion {
                self.finish_staging_collections()?;
            }
            return Ok(MaintenanceRun {
                timings,
                acted: dirty,
                deferred: None,
            });
        }

        let config = self.read(|state| Ok(state.maintenance_config.clone()))?;
        let mut candidates: Vec<PlanCandidate> = Vec::new();
        if let Some(fragments) = fragments {
            for (name, plan, actual_cap) in fragments.plans()? {
                candidates.push(PlanCandidate {
                    collection: CollectionRef::Fragments(name.clone()),
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        config.as_ref(),
                        &name,
                        hooks.segment_cap_override,
                    )?,
                });
            }
        }
        let scalars = self.write(|state| {
            let mut out = Vec::new();
            if dirty & DIRTY_ENTITIES != 0 {
                let (plan, actual_cap) = state.entities.maintenance_plan()?;
                out.push(PlanCandidate {
                    collection: CollectionRef::Entities,
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        state.maintenance_config.as_ref(),
                        "entities",
                        hooks.segment_cap_override,
                    )?,
                });
            }
            if dirty & DIRTY_FILES != 0 {
                let (plan, actual_cap) = state.files.maintenance_plan()?;
                out.push(PlanCandidate {
                    collection: CollectionRef::Files,
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        state.maintenance_config.as_ref(),
                        "files",
                        hooks.segment_cap_override,
                    )?,
                });
            }
            if dirty & DIRTY_DIRECTORIES != 0 {
                let (plan, actual_cap) = state.directories.maintenance_plan()?;
                out.push(PlanCandidate {
                    collection: CollectionRef::Directories,
                    plan,
                    segment_cap_docs: effective_segment_cap(
                        actual_cap,
                        state.maintenance_config.as_ref(),
                        "directories",
                        hooks.segment_cap_override,
                    )?,
                });
            }
            Ok(out)
        })?;
        candidates.extend(scalars);

        let cursor_path =
            self.write(|state| Ok(state.maintenance.marker.with_file_name("gc.cursor")))?;
        let cursor = std::fs::read(&cursor_path)
            .ok()
            .and_then(|bytes| bytes.first().copied())
            .map(usize::from)
            .unwrap_or(0);
        let actions: Vec<Option<MaintenanceAction>> = candidates
            .iter()
            .map(|candidate| {
                decide_maintenance_with_policy(
                    &candidate.plan,
                    candidate.segment_cap_docs,
                    gc_policy(
                        config.as_ref(),
                        candidate.segment_cap_docs,
                        hooks.segment_cap_override,
                    ),
                )
            })
            .collect();
        // SEAL outranks everything and stays in fixed order; otherwise rotate
        // so a busy collection cannot starve the others.
        let chosen_index = actions
            .iter()
            .position(|action| matches!(action, Some(MaintenanceAction::Seal)))
            .or_else(|| {
                if candidates.is_empty() {
                    return None;
                }
                let start = cursor % candidates.len();
                (0..candidates.len())
                    .map(|offset| (start + offset) % candidates.len())
                    .find(|index| actions[*index].is_some())
            });
        let chosen = chosen_index.map(|index| {
            (
                actions[index]
                    .as_ref()
                    .map_or(0, MaintenanceAction::priority),
                PlanAction {
                    collection: candidates[index].collection.clone(),
                    action: actions[index].as_ref().expect("action").clone(),
                    segment_cap_docs: candidates[index].segment_cap_docs,
                },
            )
        });
        if let Some(index) = chosen_index {
            let next = u8::try_from((index + 1) % candidates.len()).unwrap_or(0);
            let _ = std::fs::write(&cursor_path, [next]);
        }

        let Some((_, action)) = chosen else {
            // Everything was flushed and no collection needs an action.
            return Ok(MaintenanceRun {
                timings,
                acted: dirty,
                deferred: None,
            });
        };

        // The process-wide lease limits native maintenance actions only. Flush,
        // forced fresh-build sealing, and settling a no-action pass are local
        // correctness work and must not be skipped when another workspace acts.
        let Some(_lease) = MaintenanceLease::try_acquire(hooks.lease_mode) else {
            let retained = action.collection.bit();
            return Ok(MaintenanceRun {
                timings,
                acted: dirty & !retained,
                deferred: Some(retained),
            });
        };

        hooks.optimize.run("injected dirty optimize failure")?;
        let started = Instant::now();
        let result = match (&action.collection, &action.action) {
            (CollectionRef::Fragments(_name), MaintenanceAction::Seal) => fragments
                .as_ref()
                .ok_or_else(|| EngineError::internal("fragment collections are not open"))
                .and_then(|fragments| optimize_with_backoff(|| fragments.seal_all())),
            (CollectionRef::Fragments(_name), MaintenanceAction::BuildIndexes) => fragments
                .as_ref()
                .ok_or_else(|| EngineError::internal("fragment collections are not open"))
                .and_then(|fragments| optimize_with_backoff(|| fragments.build_indexes())),
            (
                CollectionRef::Fragments(name),
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids),
            ) => fragments
                .as_ref()
                .ok_or_else(|| EngineError::internal("fragment collections are not open"))
                .and_then(|fragments| {
                    optimize_with_backoff(|| {
                        fragments.optimize_segments(name, ids, action.segment_cap_docs)
                    })
                }),
            (CollectionRef::Entities, operation) => optimize_with_backoff(|| match operation {
                MaintenanceAction::Seal => self.write(|state| state.entities.seal()),
                MaintenanceAction::BuildIndexes => {
                    self.write(|state| state.entities.build_indexes())
                }
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids) => self
                    .write(|state| {
                        state
                            .entities
                            .optimize_segments(ids, action.segment_cap_docs)
                    }),
            }),
            (CollectionRef::Files, operation) => optimize_with_backoff(|| match operation {
                MaintenanceAction::Seal => self.write(|state| state.files.seal()),
                MaintenanceAction::BuildIndexes => self.write(|state| state.files.build_indexes()),
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids) => {
                    self.write(|state| state.files.optimize_segments(ids, action.segment_cap_docs))
                }
            }),
            (CollectionRef::Directories, operation) => optimize_with_backoff(|| match operation {
                MaintenanceAction::Seal => self.write(|state| state.directories.seal()),
                MaintenanceAction::BuildIndexes => {
                    self.write(|state| state.directories.build_indexes())
                }
                MaintenanceAction::Evacuate(ids) | MaintenanceAction::Consolidate(ids) => self
                    .write(|state| {
                        state
                            .directories
                            .optimize_segments(ids, action.segment_cap_docs)
                    }),
            }),
        };
        timings.push((
            format!("index_optimize_{}", action.collection.label()),
            started.elapsed(),
        ));
        match result {
            Ok(()) => Ok(MaintenanceRun {
                timings,
                acted: dirty,
                deferred: None,
            }),
            Err(error) if is_iterator_exclusion(&error) => {
                timings.push(("index_optimize_deferred".to_owned(), Duration::ZERO));
                let bit = action.collection.bit();
                Ok(MaintenanceRun {
                    timings,
                    acted: dirty & !bit,
                    deferred: Some(bit),
                })
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(test)]
    pub(super) fn finalize_writes_with(
        &self,
        optimize: impl FnOnce(&mut StoreState) -> EngineResult<()>,
    ) -> EngineResult<()> {
        if self.read_only {
            return Ok(());
        }
        self.write(|state| {
            // Also finish indexes created by versions that only flushed writes.
            if state.maintenance.needs_optimize || state.fragments.needs_optimize()? {
                state.maintenance.needs_optimize = true;
                // Fragments can finish before another collection fails. Persist retry
                // intent before starting any worker so reopening retains that work.
                write_record(&state.maintenance.marker, b"")?;
                optimize(state)?;
                fs::remove_file(&state.maintenance.marker).map_err(|error| {
                    io_error(
                        "clear pending optimization",
                        &state.maintenance.marker,
                        &error,
                    )
                })?;
                // A crash before this removal persists can only cause a safe extra retry.
                state.maintenance.needs_optimize = false;
                state.maintenance.dirty = 0;
            }
            Ok(())
        })
    }
}
