#![cfg(target_os = "linux")]

use std::{env, fs, path::PathBuf};

use zvec_rust::{
    Collection, CollectionOptions, CollectionSchema, DataType, Doc, FieldSchema, IndexParams,
    IndexType, MetricType, SearchQuery, initialize,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn fixture_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let path = env::var_os("ZG_RESEARCH_HNSW_ROOT")
        .map(PathBuf::from)
        .ok_or_else(|| std::io::Error::other("ZG_RESEARCH_HNSW_ROOT must be set"))?;
    let worktree = env::current_dir()?;
    let allowed = [
        worktree.join(".tmp/fixtures/round17-h17-legacy/hnsw-collection"),
        worktree.join(".tmp/fixtures/round18-forced-legacy/hnsw-collection"),
        worktree.join(".tmp/fixtures/round19-empty-quantizer/hnsw-collection"),
        worktree.join(".tmp/fixtures/round20-explicit-hnsw/hnsw-collection"),
        worktree.join(".tmp/fixtures/round21-hnsw-clean-close/hnsw-collection"),
    ];
    if !allowed.contains(&path) {
        return Err(std::io::Error::other(format!(
            "fixture path must equal one of the dedicated worktree-local paths: {}",
            allowed
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ))
        .into());
    }
    Ok(path)
}

#[test]
#[ignore = "synthetic lifecycle probe: explicit legacy-HNSW seed and separate read-only query/close candidate"]
fn seed_legacy_hnsw_fixture() -> TestResult {
    let root = fixture_root()?;
    if root.exists() {
        return Err(std::io::Error::other(format!(
            "refusing to overwrite existing synthetic fixture {}",
            root.display()
        ))
        .into());
    }
    fs::create_dir_all(root.parent().expect("fixture has parent"))?;
    initialize(None)?;
    let schema = CollectionSchema::builder("round20_explicit_hnsw_seed")
        .add_field(FieldSchema::new("id", DataType::String, false, 0)?)
        .add_field(FieldSchema::new(
            "embedding",
            DataType::VectorFp32,
            false,
            4,
        )?)
        .build()?;
    let hnsw_params = IndexParams::hnsw(MetricType::Cosine, 16, 100)?;
    assert_eq!(hnsw_params.index_type(), IndexType::Hnsw);
    let root_text = root.to_string_lossy();
    let writer = Collection::create_and_open(&root_text, &schema, None)?;
    let field = writer
        .schema()?
        .field("embedding")?
        .expect("embedding field");
    assert!(
        field.has_index(),
        "vector fields carry the native default index"
    );
    assert_eq!(
        field.index_type(),
        IndexType::Flat,
        "seed must start with the default Flat index before HNSW replacement"
    );
    eprintln!("LEGACY_HNSW_INITIAL_INDEX_TYPE={:?}", field.index_type());
    drop(field);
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
    let refs: Vec<&Doc> = documents.iter().collect();
    let inserted = writer.insert(&refs)?;
    assert_eq!(inserted.success_count, vectors.len() as u64);
    assert_eq!(inserted.error_count, 0);
    writer.create_index("embedding", &hnsw_params)?;
    let indexed_field = writer
        .schema()?
        .field("embedding")?
        .expect("indexed embedding field");
    assert!(
        indexed_field.has_index(),
        "explicit HNSW create_index must persist an index"
    );
    assert_eq!(indexed_field.index_type(), IndexType::Hnsw);
    eprintln!(
        "LEGACY_HNSW_SCHEMA_INDEX_TYPE={:?}",
        indexed_field.index_type()
    );
    drop(indexed_field);
    writer.try_close()?;
    let proxima_count = fs::read_dir(root.join("0"))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "proxima"))
        .count();
    assert_eq!(proxima_count, 1, "unexpected explicitly-built HNSW layout");
    eprintln!("LEGACY_HNSW_SEED_COMPLETE");
    eprintln!("LEGACY_HNSW_PROXIMA_FILE_COUNT={proxima_count}");
    eprintln!("LEGACY_HNSW_INDEX_DIR={}", root.display());
    Ok(())
}

#[test]
#[ignore = "synthetic compatibility probe: requires a synthetic legacy fixture and the selected native candidate SDK"]
fn read_only_open_query_close_legacy_hnsw() -> TestResult {
    let root = fixture_root()?;
    if !root.join("0").is_dir() {
        return Err(std::io::Error::other(format!(
            "historical synthetic fixture is missing: {}",
            root.display()
        ))
        .into());
    }
    initialize(None)?;
    let root_text = root.to_string_lossy();
    let mut options = CollectionOptions::new()?;
    options.set_read_only(true)?;
    eprintln!("SYNTHETIC_QUERY_BEGIN");
    eprintln!("HNSW_READONLY_OPEN_BEGIN");
    let reader = Collection::open(&root_text, Some(&options))?;
    eprintln!("HNSW_READONLY_OPEN_END");
    let query = SearchQuery::new("embedding", &[1.0, 0.0, 0.0, 0.0], 3)?;
    let results = reader.query(&query)?;
    assert_eq!(results.len(), 3, "historical HNSW query hit count changed");
    eprintln!("HNSW_QUERY_HITS={}", results.len());
    eprintln!("SYNTHETIC_QUERY_END");
    eprintln!("SYNTHETIC_QUERY_CLOSE_BEGIN");
    reader.try_close()?;
    eprintln!("SYNTHETIC_QUERY_CLOSE_END");
    Ok(())
}
