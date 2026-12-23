#![cfg(target_os = "linux")]

#[allow(dead_code)]
mod support;

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Instant, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use support::{EmbeddingServer, configure_remote_model, index_options};
use zg_engine::{ZvecGrep, api::context::ContextOptions};
use zvec_rust::{
    Collection, CollectionOptions, CollectionSchema, DataType, Doc, FieldSchema, IndexParams,
    MetricType, QuantizeType, SearchQuery, initialize,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type FileState = (u64, u128, i128, u64, u64);

fn fnv1a(path: &Path) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let mut buffer = [0_u8; 64 * 1024];
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        for byte in &buffer[..read] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    Ok(hash)
}

fn inventory(root: &Path) -> std::io::Result<BTreeMap<String, FileState>> {
    fn visit(
        root: &Path,
        path: &Path,
        out: &mut BTreeMap<String, FileState>,
    ) -> std::io::Result<()> {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let current = entry.path();
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                visit(root, &current, out)?;
            } else if metadata.is_file() {
                let modified_ns = metadata
                    .modified()?
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let ctime_ns = i128::from(metadata.ctime()) * 1_000_000_000
                    + i128::from(metadata.ctime_nsec());
                out.insert(
                    current
                        .strip_prefix(root)
                        .expect("walk path is under index root")
                        .to_string_lossy()
                        .into_owned(),
                    (
                        metadata.len(),
                        modified_ns,
                        ctime_ns,
                        metadata.ino(),
                        fnv1a(&current)?,
                    ),
                );
            }
        }
        Ok(())
    }

    let mut out = BTreeMap::new();
    if root.exists() {
        visit(root, root, &mut out)?;
    }
    Ok(out)
}

#[tokio::test]
#[ignore = "research-only; requires the pinned Round 11 read-only SDK and worktree-local fixture runner"]
async fn readonly_mmap_query_does_not_change_native_index() -> TestResult {
    let fixture_parent = std::env::var_os("ZG_RESEARCH_TMP_ROOT")
        .map(PathBuf::from)
        .ok_or_else(|| {
            std::io::Error::other("ZG_RESEARCH_TMP_ROOT must point inside the research worktree")
        })?;
    let temporary = tempfile::tempdir_in(fixture_parent)?;
    let root = temporary.path().join("workspace");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("source.rs"),
        "/// synthetic read-only mmap marker\npub fn mmap_probe() -> &'static str { \"read-only mmap vector sample\" }\n",
    )?;

    let server = EmbeddingServer::start()?;
    configure_remote_model(&root, server.address)?;
    let engine = ZvecGrep::new();
    let mut build = index_options(&root);
    build.rebuild = true;
    let indexed = engine.index(build).await?;
    assert_eq!(indexed.files_failed, 0);
    assert_eq!(
        indexed.files_added, 1,
        "write-path index creation must work"
    );

    let index_dir = root.join(".zvec-grep");
    let before = inventory(&index_dir)?;
    let started = Instant::now();
    eprintln!("SYNTHETIC_INDEX_DIR={}", index_dir.display());
    eprintln!("SYNTHETIC_QUERY_BEGIN");
    let result = engine
        .context(ContextOptions {
            root: Some(root.clone()),
            query: Some("read-only mmap vector sample".to_owned()),
            auto_update: true,
            allow_remote: true,
            limit: Some(5),
            ..ContextOptions::default()
        })
        .await?;
    eprintln!("SYNTHETIC_QUERY_END");
    eprintln!("SYNTHETIC_QUERY_US={}", started.elapsed().as_micros());
    eprintln!("SYNTHETIC_QUERY_HITS={}", result.items.len());
    assert!(!result.items.is_empty());

    let after_query = inventory(&index_dir)?;
    let changed: Vec<_> = before
        .iter()
        .filter(|(path, state)| after_query.get(*path) != Some(*state))
        .map(|(path, _)| path.clone())
        .collect();
    let created: Vec<_> = after_query
        .keys()
        .filter(|path| !before.contains_key(*path))
        .cloned()
        .collect();
    let removed: Vec<_> = before
        .keys()
        .filter(|path| !after_query.contains_key(*path))
        .cloned()
        .collect();
    eprintln!("SYNTHETIC_INDEX_BEFORE_FILES={}", before.len());
    eprintln!("SYNTHETIC_INDEX_AFTER_FILES={}", after_query.len());
    eprintln!(
        "SYNTHETIC_INDEX_CHANGED={}",
        serde_json::to_string(&changed)?
    );
    eprintln!(
        "SYNTHETIC_INDEX_CREATED={}",
        serde_json::to_string(&created)?
    );
    eprintln!(
        "SYNTHETIC_INDEX_REMOVED={}",
        serde_json::to_string(&removed)?
    );
    assert_eq!(
        before, after_query,
        "read-only query modified native index state"
    );

    eprintln!("SYNTHETIC_QUERY_CLOSE_BEGIN");
    engine.close();
    eprintln!("SYNTHETIC_QUERY_CLOSE_END");
    let after_close = inventory(&index_dir)?;
    assert_eq!(
        before, after_close,
        "closing read-only query session modified index state"
    );

    fs::write(
        root.join("source.rs"),
        "/// updated synthetic mmap marker\npub fn mmap_probe() -> &'static str { \"updated read-only mmap vector sample\" }\n",
    )?;
    eprintln!("SYNTHETIC_UPDATE_BEGIN");
    let writer = ZvecGrep::new();
    let updated = writer.index(index_options(&root)).await?;
    eprintln!("SYNTHETIC_UPDATE_END");
    assert_eq!(updated.files_failed, 0);
    assert_eq!(
        updated.files_modified, 1,
        "writable update must still use the native mmap writer"
    );
    writer.close();
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct HnswFileStat {
    size: u64,
    atime_ns: i128,
    mtime_ns: i128,
    ctime_ns: i128,
    inode: u64,
}

fn hnsw_paths_in(directory: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let metadata = fs::metadata(&path)?;
        if metadata.is_dir() {
            hnsw_paths_in(&path, paths)?;
        } else if metadata.is_file() {
            paths.push(path);
        }
    }
    Ok(())
}

fn hnsw_file_paths(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    hnsw_paths_in(root, &mut paths)?;
    paths.sort();
    Ok(paths)
}

fn stat_time_ns(seconds: i64, nanoseconds: i64) -> i128 {
    i128::from(seconds) * 1_000_000_000 + i128::from(nanoseconds)
}

fn hnsw_file_stats(root: &Path) -> std::io::Result<BTreeMap<String, HnswFileStat>> {
    let mut result = BTreeMap::new();
    for path in hnsw_file_paths(root)? {
        let metadata = fs::metadata(&path)?;
        result.insert(
            path.strip_prefix(root)
                .expect("collected path stays under synthetic index root")
                .to_string_lossy()
                .into_owned(),
            HnswFileStat {
                size: metadata.len(),
                atime_ns: stat_time_ns(metadata.atime(), metadata.atime_nsec()),
                mtime_ns: stat_time_ns(metadata.mtime(), metadata.mtime_nsec()),
                ctime_ns: stat_time_ns(metadata.ctime(), metadata.ctime_nsec()),
                inode: metadata.ino(),
            },
        );
    }
    Ok(result)
}

fn hnsw_content_hashes(root: &Path) -> std::io::Result<BTreeMap<String, [u8; 32]>> {
    let mut result = BTreeMap::new();
    for path in hnsw_file_paths(root)? {
        let mut file = File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
        }
        result.insert(
            path.strip_prefix(root)
                .expect("collected path stays under synthetic index root")
                .to_string_lossy()
                .into_owned(),
            hasher.finalize().into(),
        );
    }
    Ok(result)
}

fn assert_hnsw_metadata_unchanged(
    before: &BTreeMap<String, HnswFileStat>,
    after: &BTreeMap<String, HnswFileStat>,
    phase: &str,
) {
    assert_eq!(
        before.len(),
        after.len(),
        "file inventory changed after {phase}"
    );
    for (path, prior) in before {
        let current = after
            .get(path)
            .unwrap_or_else(|| panic!("index file disappeared during {phase}: {path}"));
        assert_eq!(
            prior.size, current.size,
            "size changed during {phase}: {path}"
        );
        assert_eq!(
            prior.inode, current.inode,
            "inode changed during {phase}: {path}"
        );
        assert_eq!(
            prior.mtime_ns, current.mtime_ns,
            "mtime changed during {phase}: {path}"
        );
        assert_eq!(
            prior.ctime_ns, current.ctime_ns,
            "ctime changed during {phase}: {path}"
        );
    }
}

fn hnsw_atime_changes(
    before: &BTreeMap<String, HnswFileStat>,
    after: &BTreeMap<String, HnswFileStat>,
) -> Vec<String> {
    before
        .iter()
        .filter_map(|(path, prior)| {
            after
                .get(path)
                .filter(|current| current.atime_ns != prior.atime_ns)
                .map(|current| format!("{path}: {} -> {}", prior.atime_ns, current.atime_ns))
        })
        .collect()
}

#[test]
#[ignore = "experimental HNSW read-only lifecycle qualification; requires the Round 11 candidate SDK"]
fn hnsw_readonly_open_query_close_preserves_index_contents() -> TestResult {
    let fixture_parent = std::env::var_os("ZG_RESEARCH_TMP_ROOT")
        .map(PathBuf::from)
        .ok_or_else(|| {
            std::io::Error::other("ZG_RESEARCH_TMP_ROOT must point inside the research worktree")
        })?;
    let temporary = tempfile::tempdir_in(fixture_parent)?;
    let root = temporary.path().join("hnsw-collection");
    initialize(None)?;

    let layout =
        std::env::var("ZG_RESEARCH_HNSW_LAYOUT").unwrap_or_else(|_| "turbo-fp32".to_owned());
    let index_params = match layout.as_str() {
        "turbo-fp32" => IndexParams::hnsw(MetricType::Cosine, 16, 100)?,
        "legacy-rotated-int8" => {
            let mut params =
                IndexParams::hnsw_with_quantize(MetricType::Cosine, 16, 100, QuantizeType::Int8)?;
            params.set_quantizer_enable_rotate(true)?;
            params
        }
        other => {
            return Err(std::io::Error::other(format!(
                "unsupported research HNSW layout {other:?}"
            ))
            .into());
        }
    };
    eprintln!("HNSW_LAYOUT={layout}");
    let schema = CollectionSchema::builder("round14_hnsw_readonly")
        .add_field(FieldSchema::new("id", DataType::String, false, 0)?)
        .add_vector_field("embedding", DataType::VectorFp32, 4, index_params)
        .build()?;
    let root_text = root.to_string_lossy();
    let writer = Collection::create_and_open(&root_text, &schema, None)?;
    let vectors = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
        [0.5, 0.5, 0.5, 0.5],
        [0.8, 0.2, 0.3, 0.1],
    ];
    let mut documents = Vec::with_capacity(vectors.len());
    for (index, vector) in vectors.iter().enumerate() {
        let id = format!("doc-{index}");
        let mut document = Doc::new()?;
        document.set_pk(&id);
        document.add_string("id", &id)?;
        document.add_vector_f32("embedding", vector)?;
        documents.push(document);
    }
    let document_refs: Vec<&Doc> = documents.iter().collect();
    let inserted = writer.insert(&document_refs)?;
    assert_eq!(inserted.success_count, vectors.len() as u64);
    assert_eq!(inserted.error_count, 0);
    writer.try_close()?;

    let proxima_files: Vec<_> = hnsw_file_paths(&root)?
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "proxima")
        })
        .collect();
    assert!(
        !proxima_files.is_empty(),
        "fixture did not persist a Proxima HNSW index"
    );
    eprintln!("HNSW_PROXIMA_FILE_COUNT={}", proxima_files.len());

    // Hash first, then capture stat metadata, so the baseline atime includes
    // this verifier read. Later stat-only snapshots distinguish query/close
    // effects from content-hash reads.
    let before_hashes = hnsw_content_hashes(&root)?;
    let before = hnsw_file_stats(&root)?;
    eprintln!("HNSW_INDEX_FILE_COUNT={}", before.len());
    eprintln!("SYNTHETIC_INDEX_DIR={}", root.display());
    eprintln!("SYNTHETIC_QUERY_BEGIN");

    let mut options = CollectionOptions::new()?;
    options.set_read_only(true)?;
    eprintln!("HNSW_READONLY_OPEN_BEGIN");
    let reader = Collection::open(&root_text, Some(&options))?;
    eprintln!("HNSW_READONLY_OPEN_END");
    let query = SearchQuery::new("embedding", &[1.0, 0.0, 0.0, 0.0], 3)?;
    let results = reader.query(&query)?;
    assert!(!results.is_empty(), "HNSW query returned no results");
    eprintln!("HNSW_QUERY_HITS={}", results.len());
    let after_query = hnsw_file_stats(&root)?;
    assert_hnsw_metadata_unchanged(&before, &after_query, "read-only HNSW open/query");
    eprintln!(
        "HNSW_ATIME_CHANGED_AFTER_QUERY={}",
        serde_json::to_string(&hnsw_atime_changes(&before, &after_query))?
    );
    eprintln!("SYNTHETIC_QUERY_END");

    eprintln!("SYNTHETIC_QUERY_CLOSE_BEGIN");
    reader.try_close()?;
    eprintln!("SYNTHETIC_QUERY_CLOSE_END");
    let after_close = hnsw_file_stats(&root)?;
    assert_hnsw_metadata_unchanged(&before, &after_close, "read-only HNSW close");
    eprintln!(
        "HNSW_ATIME_CHANGED_AFTER_CLOSE={}",
        serde_json::to_string(&hnsw_atime_changes(&before, &after_close))?
    );
    let after_hashes = hnsw_content_hashes(&root)?;
    assert_eq!(
        before_hashes, after_hashes,
        "read-only HNSW open/query/close changed file contents"
    );

    // `try_close` consumes the native collection handle. Reopen it writable
    // after the protected window to confirm the read-only owner released it.
    let reopened = Collection::open(&root_text, None)?;
    reopened.try_close()?;
    eprintln!("HNSW_WRITABLE_REOPEN_AFTER_READONLY=PASS");
    Ok(())
}
