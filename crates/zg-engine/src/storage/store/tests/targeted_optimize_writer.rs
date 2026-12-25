use super::*;

#[test]
fn targeted_optimize_preserves_unselected_writer_and_filters_tombstones() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open_with_hooks(directory.path(), false, capped_hooks());

    // Seal two rows together so deleting alpha leaves one live persisted row
    // for targeted evacuation while beta can remain in a separate writer.
    let (alpha, alpha_entry) = fixture(
        Some(&storage),
        "target-alpha",
        "alphablobcedar",
        vec![1.0, 0.0, 0.0],
    );
    let (delta, delta_entry) = fixture(
        Some(&storage),
        "target-delta",
        "deltablobcopper",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&alpha, std::slice::from_ref(&alpha_entry))
        .expect("write alpha");
    storage
        .replace_fixture_file(&delta, std::slice::from_ref(&delta_entry))
        .expect("write delta");
    storage.finalize_writes().expect("seal initial rows");

    let (beta, beta_entry) = fixture(
        Some(&storage),
        "target-beta",
        "betablobquartz",
        vec![0.0, 0.0, 1.0],
    );
    storage
        .replace_fixture_file(&beta, std::slice::from_ref(&beta_entry))
        .expect("write beta into active writer");
    storage
        .delete_file(alpha.id())
        .expect("delete persisted alpha");
    storage
        .write(|state| state.fragments.flush())
        .expect("flush targeted delete and active writer");

    let fragments = storage
        .read(|state| Ok(Arc::clone(&state.fragments)))
        .expect("fragment handle");
    let (name, before, _) = fragments
        .plans()
        .expect("plans before targeted optimize")
        .into_iter()
        .next()
        .expect("fragment collection");
    let dead_ids = before
        .segments
        .iter()
        .filter(|segment| segment.live_docs < segment.physical_docs)
        .map(|segment| segment.id as u64)
        .collect::<Vec<_>>();
    assert_eq!(dead_ids.len(), 1, "alpha's sealed segment has tombstones");
    assert_eq!(before.writing_docs, 1, "beta is in the active writer");

    fragments
        .optimize_segments(&name, &dead_ids, 10)
        .expect("evacuate alpha without sealing clean beta writer");
    let (_, after_clean, _) = fragments
        .plans()
        .expect("plans after clean-writer optimize")
        .into_iter()
        .next()
        .expect("fragment collection");
    assert_eq!(
        after_clean.writing_docs, 1,
        "targeted optimize preserves the unselected active writer"
    );
    assert!(
        after_clean
            .segments
            .iter()
            .any(|segment| segment.live_docs > 0),
        "delta remains persisted"
    );
    assert!(
        !after_clean
            .segments
            .iter()
            .any(|segment| dead_ids.contains(&(segment.id as u64))),
        "the selected tombstoned alpha segment is removed"
    );
    assert!(
        after_clean
            .segments
            .iter()
            .all(|segment| segment.live_docs == segment.physical_docs),
        "alpha's dead row must be removed from persisted segments"
    );
    assert_eq!(
        storage
            .search_fts("betablobquartz", 10, None)
            .expect("query beta")
            .len(),
        1
    );
    assert_eq!(
        storage
            .search_fts("alphablobcedar", 10, None)
            .expect("query alpha")
            .len(),
        0
    );
    let live_writer_vectors = storage
        .search_vector(&beta_entry.model, &beta_entry.vector, 10, None)
        .expect("vector query active beta writer");
    assert!(
        live_writer_vectors
            .iter()
            .any(|hit| hit.entity_id == beta_entry.entity.id().clone()),
        "active beta writer must remain vector-searchable"
    );
    assert!(
        !live_writer_vectors
            .iter()
            .any(|hit| hit.entity_id == alpha_entry.entity.id().clone()),
        "deleted alpha must not reappear in vector results"
    );
    drop(fragments);
    storage.close().expect("close with live writer");

    // Closing and reopening must persist the writer that targeted optimize
    // deliberately left open.
    let reopened = open(directory.path(), true);
    assert_eq!(
        reopened
            .search_fts("betablobquartz", 10, None)
            .expect("reopened beta")
            .len(),
        1
    );
    assert_eq!(
        reopened
            .search_fts("deltablobcopper", 10, None)
            .expect("reopened delta")
            .len(),
        1
    );
    let reopened_vectors = reopened
        .search_vector(&beta_entry.model, &beta_entry.vector, 10, None)
        .expect("reopened vector query");
    assert!(
        reopened_vectors
            .iter()
            .any(|hit| hit.entity_id == beta_entry.entity.id().clone()),
        "active beta writer must survive close/reopen and remain searchable"
    );
    reopened.close().expect("close read-only store");

    // A tombstoned unselected writer remains queryable while the target
    // compaction only rewrites the explicitly selected persisted segments.
    let storage = open_with_hooks(directory.path(), false, capped_hooks());
    let (gamma, gamma_entry) = fixture(
        Some(&storage),
        "target-gamma",
        "gammablobwillow",
        vec![1.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&gamma, std::slice::from_ref(&gamma_entry))
        .expect("write gamma");
    storage
        .delete_file(gamma.id())
        .expect("delete active gamma");
    storage
        .write(|state| state.fragments.flush())
        .expect("flush active tombstone");

    let fragments = storage
        .read(|state| Ok(Arc::clone(&state.fragments)))
        .expect("reopened fragment handle");
    let (name, before_tombstone_optimize, _) = fragments
        .plans()
        .expect("plans before tombstone optimize")
        .into_iter()
        .next()
        .expect("fragment collection");
    let persisted_ids = before_tombstone_optimize
        .segments
        .iter()
        .filter(|segment| segment.live_docs > 0)
        .map(|segment| segment.id as u64)
        .collect::<Vec<_>>();
    assert!(
        !persisted_ids.is_empty(),
        "delta remains a persisted target"
    );
    assert!(
        before_tombstone_optimize.writing_docs >= 1,
        "the writer contains the active tombstone alongside any reopened rows"
    );
    fragments
        .optimize_segments(&name, &persisted_ids, 10)
        .expect("targeted optimize only rewrites selected persisted segments");
    let (_, after_tombstone, _) = fragments
        .plans()
        .expect("plans after tombstone optimize")
        .into_iter()
        .next()
        .expect("fragment collection");
    assert_eq!(
        after_tombstone.writing_docs, before_tombstone_optimize.writing_docs,
        "targeted optimize preserves the unselected writer, including tombstones"
    );
    assert_eq!(
        storage
            .search_fts("gammablobwillow", 10, None)
            .expect("query gamma")
            .len(),
        0
    );
    assert_eq!(
        storage
            .search_fts("deltablobcopper", 10, None)
            .expect("query delta")
            .len(),
        1
    );
    let tombstoned_writer_vectors = storage
        .search_vector(&gamma_entry.model, &gamma_entry.vector, 10, None)
        .expect("vector query tombstoned gamma writer");
    assert!(
        !tombstoned_writer_vectors
            .iter()
            .any(|hit| hit.entity_id == gamma_entry.entity.id().clone()),
        "active tombstone must not reappear in vector results"
    );
    drop(fragments);
    storage.close().expect("close after tombstone case");

    let reopened = open(directory.path(), true);
    assert_eq!(
        reopened
            .search_fts("gammablobwillow", 10, None)
            .expect("reopened deleted gamma")
            .len(),
        0,
        "writer tombstone remains effective after close/reopen"
    );
    assert_eq!(
        reopened
            .search_fts("deltablobcopper", 10, None)
            .expect("reopened delta after tombstone case")
            .len(),
        1
    );
    assert_eq!(
        reopened
            .search_fts("betablobquartz", 10, None)
            .expect("reopened beta after tombstone case")
            .len(),
        1
    );
    reopened
        .close()
        .expect("close after tombstone recovery check");

    // Reopening writable after preserving a writer must still allow a new
    // durable update while keeping prior tombstones filtered.
    let resumed = open_with_hooks(directory.path(), false, capped_hooks());
    let (epsilon, epsilon_entry) = fixture(
        Some(&resumed),
        "target-epsilon",
        "epsilonblobmaple",
        vec![0.0, 1.0, 1.0],
    );
    resumed
        .replace_fixture_file(&epsilon, std::slice::from_ref(&epsilon_entry))
        .expect("append after reopen");
    resumed
        .write(|state| state.fragments.flush())
        .expect("flush appended row after reopen");
    assert_eq!(
        resumed
            .search_fts("epsilonblobmaple", 10, None)
            .expect("query appended epsilon")
            .len(),
        1
    );
    resumed.close().expect("close after append");

    let verified = open(directory.path(), true);
    assert_eq!(
        verified
            .search_fts("epsilonblobmaple", 10, None)
            .expect("reopened appended epsilon")
            .len(),
        1,
        "append after reopen is durable"
    );
    assert_eq!(
        verified
            .search_fts("gammablobwillow", 10, None)
            .expect("reopened tombstoned gamma")
            .len(),
        0,
        "prior tombstone remains effective after subsequent append"
    );
    verified.close().expect("close final verification store");
}

const TARGETED_WRITER_CRASH_CHILD: &str =
    "storage::store::tests::targeted_optimize_writer::targeted_writer_crash_child";
const TARGETED_WRITER_CRASH_ROOT_ENV: &str = "ZG_TEST_TARGETED_WRITER_CRASH_ROOT";

#[test]
fn targeted_writer_crash_child() {
    let Some(root) = std::env::var_os(TARGETED_WRITER_CRASH_ROOT_ENV) else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let storage = open_with_hooks(&root.join("storage"), false, capped_hooks());

    let (alpha, alpha_entry) = fixture(
        Some(&storage),
        "crash-target-alpha",
        "crashtargetalphacedar",
        vec![1.0, 0.0, 0.0],
    );
    let (delta, delta_entry) = fixture(
        Some(&storage),
        "crash-target-delta",
        "crashtargetdeltacopper",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&alpha, std::slice::from_ref(&alpha_entry))
        .expect("write alpha before crash");
    storage
        .replace_fixture_file(&delta, std::slice::from_ref(&delta_entry))
        .expect("write delta before crash");
    storage.finalize_writes().expect("seal initial rows");

    let (beta, beta_entry) = fixture(
        Some(&storage),
        "crash-target-beta",
        "crashtargetbetaquartz",
        vec![0.0, 0.0, 1.0],
    );
    storage
        .replace_fixture_file(&beta, std::slice::from_ref(&beta_entry))
        .expect("write beta into active writer");
    storage
        .delete_file(alpha.id())
        .expect("delete persisted alpha");
    storage
        .write(|state| state.fragments.flush())
        .expect("flush delete and active writer");

    let fragments = storage
        .read(|state| Ok(Arc::clone(&state.fragments)))
        .expect("fragment handle");
    let (name, before, _) = fragments
        .plans()
        .expect("plans before crash-targeted optimize")
        .into_iter()
        .next()
        .expect("fragment collection");
    let dead_ids = before
        .segments
        .iter()
        .filter(|segment| segment.live_docs < segment.physical_docs)
        .map(|segment| segment.id as u64)
        .collect::<Vec<_>>();
    assert_eq!(dead_ids.len(), 1, "alpha's sealed segment is tombstoned");
    assert_eq!(before.writing_docs, 1, "beta is in the active writer");
    fragments
        .optimize_segments(&name, &dead_ids, 10)
        .expect("targeted optimize before process crash");
    let (_, after, _) = fragments
        .plans()
        .expect("plans after crash-targeted optimize")
        .into_iter()
        .next()
        .expect("fragment collection");
    assert_eq!(after.writing_docs, 1, "targeted optimize kept beta active");

    std::fs::write(root.join("writer-ready"), "optimized\n")
        .expect("publish post-optimize crash marker");
    loop {
        std::thread::park();
    }
}

#[test]
fn targeted_optimize_recovers_preserved_writer_after_process_kill() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("crash fixture directory");
    let root = directory.path().to_path_buf();
    let marker = root.join("writer-ready");
    let log = root.join("targeted-writer-crash-child.log");
    let log_file = std::fs::File::create(&log).expect("child log");
    let mut child = ChildProcessGuard(
        std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                TARGETED_WRITER_CRASH_CHILD,
                "--nocapture",
                "--test-threads=1",
            ])
            .env(TARGETED_WRITER_CRASH_ROOT_ENV, &root)
            .stdin(std::process::Stdio::null())
            .stdout(log_file.try_clone().expect("child stdout log"))
            .stderr(log_file)
            .spawn()
            .expect("spawn targeted-writer crash child"),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !marker.exists() {
        assert!(
            child.0.try_wait().expect("child status").is_none() && Instant::now() < deadline,
            "targeted-writer child did not reach post-optimize state: {}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    child
        .0
        .kill()
        .expect("kill process after targeted optimize");
    assert!(
        !child
            .0
            .wait()
            .expect("reap targeted-writer child")
            .success(),
        "the writer process must terminate abruptly"
    );

    let storage = open(&root.join("storage"), false);
    assert_eq!(
        storage
            .search_fts("crashtargetbetaquartz", 10, None)
            .expect("recover active writer after process kill")
            .len(),
        1,
        "the preserved writer survives process-crash recovery"
    );
    assert_eq!(
        storage
            .search_fts("crashtargetalphacedar", 10, None)
            .expect("recover tombstone after process kill")
            .len(),
        0,
        "the selected tombstone remains effective after recovery"
    );
    storage.close().expect("close recovered store");
}
