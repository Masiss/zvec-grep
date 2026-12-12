//! Resident-payload budget for one indexing run.
//!
//! The pipeline holds several independent payloads at once. Before this module
//! each had its own constant, its own predicate and its own reset point, so a
//! bound added to one place was not added to the others, and the largest term —
//! the queued bulk commits — had no byte bound at all.
//!
//! The invariant this type states and enforces:
//!
//! ```text
//! accounted_resident <= prepared_window
//!                     + one_prepared_file
//!                     + queued_commit_bytes
//! ```text
//!
//! Embedding transients and model activations are outside it: they belong to the
//! backend, not to this pipeline, and are not measured here.

use crate::storage::types::BULK_INGEST_NATIVE_ROW_LIMIT;

/// One source file may not exceed this many bytes.
pub(super) const SOURCE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// One prepared file may not exceed this many bytes.
pub(super) const PREPARED_FILE_BYTES: usize = 256 * 1024 * 1024;
/// Prepared payload retained by one window, across all files it still holds.
pub(super) const PREPARED_WINDOW_BYTES: usize = 512 * 1024 * 1024;
/// Files that may wait in the bulk-commit queue.
pub(super) const QUEUED_COMMIT_FILES: usize = 32;
/// Native rows that may wait in the bulk-commit queue.
pub(super) const QUEUED_COMMIT_ROWS: usize = BULK_INGEST_NATIVE_ROW_LIMIT;
/// Bytes that may wait in the bulk-commit queue.
///
/// The queue is drained *before* a commit that would cross this, so the queued
/// payload of one file is always admitted. Sized to one prepared file: the queue
/// is not meant to be a second window.
pub(super) const QUEUED_COMMIT_BYTES: usize = PREPARED_FILE_BYTES;

#[derive(Debug, Default)]
pub(super) struct Budget {
    window_source_bytes: u64,
    window_prepared_bytes: usize,
    window_has_candidates: bool,
    queued_files: usize,
    queued_rows: usize,
    queued_bytes: usize,
}

impl Budget {
    pub(super) fn source_file_exceeds(&self, source_bytes: u64) -> bool {
        source_bytes > SOURCE_FILE_BYTES
    }

    pub(super) fn prepared_file_exceeds(&self, prepared_bytes: usize) -> bool {
        prepared_bytes > PREPARED_FILE_BYTES
    }

    /// True when accepting one more candidate would push the retained window
    /// past either of its bounds. The prepared side reserves room for one more
    /// file because the next file's prepared size is not known when the decision
    /// is taken.
    pub(super) fn window_needs_drain(&self, next_source_bytes: u64) -> bool {
        let source_over = self.window_has_candidates
            && self.window_source_bytes.saturating_add(next_source_bytes) > SOURCE_FILE_BYTES;
        let prepared_over = self
            .window_prepared_bytes
            .saturating_add(PREPARED_FILE_BYTES)
            > PREPARED_WINDOW_BYTES;
        source_over || prepared_over
    }

    /// Releases one prepared file's window charge when its ownership moves
    /// to embedding outcome/commit handling. Without this the same logical
    /// file is charged to both the window and the commit queue until the
    /// next window drain, causing earlier drains/flushes than the actual
    /// resident payload requires.
    pub(super) fn release_prepared(&mut self, prepared_bytes: usize) {
        self.window_prepared_bytes = self.window_prepared_bytes.saturating_sub(prepared_bytes);
    }

    /// Records a candidate as belonging to the retained window.
    pub(super) fn admit_candidate(&mut self, source_bytes: u64) {
        self.window_source_bytes = self.window_source_bytes.saturating_add(source_bytes);
        self.window_has_candidates = true;
    }

    pub(super) fn admit_prepared(&mut self, prepared_bytes: usize) {
        self.window_prepared_bytes = self.window_prepared_bytes.saturating_add(prepared_bytes);
    }

    /// True when the queue must be flushed before accepting this commit.
    pub(super) fn commit_needs_flush_before(&self, rows: usize, bytes: usize) -> bool {
        self.queued_files > 0
            && (self.queued_files >= QUEUED_COMMIT_FILES
                || self.queued_rows.saturating_add(rows) > QUEUED_COMMIT_ROWS
                || self.queued_bytes.saturating_add(bytes) > QUEUED_COMMIT_BYTES)
    }

    /// True when the queue must be flushed immediately after accepting a commit.
    pub(super) fn commit_fills_queue(&self, rows: usize, bytes: usize) -> bool {
        self.queued_files.saturating_add(1) >= QUEUED_COMMIT_FILES
            || self.queued_rows.saturating_add(rows) >= QUEUED_COMMIT_ROWS
            || self.queued_bytes.saturating_add(bytes) >= QUEUED_COMMIT_BYTES
    }

    pub(super) fn admit_commit(&mut self, rows: usize, bytes: usize) {
        self.queued_files = self.queued_files.saturating_add(1);
        self.queued_rows = self.queued_rows.saturating_add(rows);
        self.queued_bytes = self.queued_bytes.saturating_add(bytes);
    }

    /// Called when the window is drained into embedding work.
    pub(super) fn drain_window(&mut self) {
        self.window_source_bytes = 0;
        self.window_prepared_bytes = 0;
        self.window_has_candidates = false;
    }

    /// Resets only the source-side window terms at a window boundary. The
    /// prepared term deliberately survives: with per-file release on
    /// outcome, it now represents payloads still owned by the filling batch
    /// and running embedding tasks, and resetting it while they live would
    /// under-account the resident bound. Source text itself is freed per
    /// file after preparation, so its window term is a pacing counter, not
    /// retained bytes.
    pub(super) fn reset_source_window(&mut self) {
        self.window_source_bytes = 0;
        self.window_has_candidates = false;
    }

    /// Called when the queued commits are written.
    pub(super) fn drain_commits(&mut self) {
        self.queued_files = 0;
        self.queued_rows = 0;
        self.queued_bytes = 0;
    }

    /// Bytes currently accounted to queued plus in-flight commits. The sink
    /// uses this as backpressure so the two together stay within one batch
    /// budget even though a flush can still be running.
    pub(super) fn queued_commit_bytes(&self) -> usize {
        self.queued_bytes
    }

    /// Returns one in-flight flush batch's accounting once its outcomes are
    /// applied, leaving commits admitted after the flush spawned counted.
    pub(super) fn drain_commits_partial(&mut self, files: usize, rows: usize, bytes: usize) {
        self.queued_files = self.queued_files.saturating_sub(files);
        self.queued_rows = self.queued_rows.saturating_sub(rows);
        self.queued_bytes = self.queued_bytes.saturating_sub(bytes);
    }

    /// Upper bound on the payload this pipeline keeps resident, ignoring the
    /// backend's own transients.
    pub(super) fn resident_upper_bound_bytes() -> usize {
        PREPARED_WINDOW_BYTES + PREPARED_FILE_BYTES + QUEUED_COMMIT_BYTES
    }

    /// Bytes currently accounted to the retained window and the commit queue.
    pub(super) fn accounted_resident_bytes(&self) -> usize {
        self.window_prepared_bytes.saturating_add(self.queued_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_source_window_keeps_the_prepared_charge() {
        let mut budget = Budget::default();
        budget.admit_candidate(10);
        budget.admit_prepared(100);
        budget.reset_source_window();
        assert_eq!(budget.window_source_bytes, 0);
        assert!(!budget.window_has_candidates);
        assert_eq!(budget.window_prepared_bytes, 100);
        budget.release_prepared(100);
        assert_eq!(budget.window_prepared_bytes, 0);
    }

    #[test]
    fn release_prepared_transfers_the_window_charge() {
        let mut budget = Budget::default();
        budget.admit_prepared(100);
        budget.admit_prepared(50);
        budget.release_prepared(100);
        assert_eq!(budget.window_prepared_bytes, 50);
        budget.release_prepared(1_000);
        assert_eq!(budget.window_prepared_bytes, 0);
    }

    #[test]
    fn prepared_window_reserves_room_for_one_more_file() {
        let mut budget = Budget::default();
        budget.admit_prepared(PREPARED_WINDOW_BYTES - PREPARED_FILE_BYTES);
        assert!(!budget.window_needs_drain(1));
        budget.admit_prepared(1);
        assert!(budget.window_needs_drain(1));
    }

    #[test]
    fn source_window_does_not_drain_on_the_first_candidate() {
        let budget = Budget::default();
        assert!(!budget.window_needs_drain(SOURCE_FILE_BYTES));
    }

    #[test]
    fn queued_commit_bytes_are_bounded_not_only_rows() {
        let mut budget = Budget::default();
        budget.admit_commit(1, QUEUED_COMMIT_BYTES / 2);
        assert!(!budget.commit_needs_flush_before(1, QUEUED_COMMIT_BYTES / 2));
        assert!(budget.commit_needs_flush_before(1, QUEUED_COMMIT_BYTES / 2 + 1));
    }

    #[test]
    fn draining_releases_every_term() {
        let mut budget = Budget::default();
        budget.admit_candidate(1024);
        budget.admit_prepared(2048);
        budget.admit_commit(3, 4096);
        assert!(budget.accounted_resident_bytes() > 0);
        budget.drain_window();
        budget.drain_commits();
        assert_eq!(budget.accounted_resident_bytes(), 0);
        assert!(!budget.window_needs_drain(SOURCE_FILE_BYTES));
    }

    #[test]
    fn stated_upper_bound_covers_every_accounted_term() {
        let mut budget = Budget::default();
        budget.admit_prepared(PREPARED_WINDOW_BYTES);
        budget.admit_commit(QUEUED_COMMIT_ROWS, QUEUED_COMMIT_BYTES);
        assert!(budget.accounted_resident_bytes() <= Budget::resident_upper_bound_bytes());
    }

    /// The audit's F16 target: one stated invariant whose terms are named
    /// constants, and a test that asserts the arithmetic rather than trusting it.
    ///
    /// `resident <= window + one prepared file + queued commit cap`, where each
    /// term is a policy this module owns. The window reserve exists because the
    /// next file's prepared size is unknown when the admit decision is taken, so
    /// the bound is only sound if room for one more file is held back.
    #[test]
    fn the_resident_invariant_holds_by_construction() {
        assert_eq!(
            Budget::resident_upper_bound_bytes(),
            PREPARED_WINDOW_BYTES + PREPARED_FILE_BYTES + QUEUED_COMMIT_BYTES,
            "the bound must be exactly the sum of its named terms"
        );
        assert!(
            Budget::resident_upper_bound_bytes() <= 1024 * 1024 * 1024,
            "the pipeline's resident payload stays within 1 GiB"
        );

        // Fill the window to the last admissible prepared file, then prove the
        // drain decision fires instead of admitting past the bound.
        let mut budget = Budget::default();
        let one_file = u64::try_from(PREPARED_FILE_BYTES).unwrap_or(u64::MAX);
        while !budget.window_needs_drain(one_file) {
            budget.admit_prepared(PREPARED_FILE_BYTES);
            assert!(budget.accounted_resident_bytes() <= PREPARED_WINDOW_BYTES);
        }
        let before = budget.accounted_resident_bytes();
        budget.drain_window();
        assert_eq!(budget.accounted_resident_bytes(), 0);
        assert!(before <= PREPARED_WINDOW_BYTES);

        // The queue is bounded on three axes, and the byte axis is the one that
        // makes the bound above arithmetic rather than nominal.
        let mut budget = Budget::default();
        budget.admit_commit(0, QUEUED_COMMIT_BYTES);
        assert!(budget.commit_needs_flush_before(0, 1));
        assert!(budget.accounted_resident_bytes() <= Budget::resident_upper_bound_bytes());
    }
}
