//! The query path's metadata freshness proof: a sidecar written at publish
//! lets `Wait` queries skip reopening storage, and any tree edit still routes
//! through the full refresh check.

#[allow(dead_code)]
mod support;

use std::{fs, path::Path};

use support::{EmbeddingServer, configure_remote_model, index_options};
use tempfile::tempdir;
use zg_engine::{ZvecGrep, api::context::ContextOptions};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SOURCE: &str =
    "namespace Demo;\n\npublic sealed class Widget\n{\n    public int Alpha() => 1;\n}\n";

async fn context(
    engine: &ZvecGrep,
    root: &Path,
    query: &str,
) -> Result<zg_engine::api::context::ContextResult, zg_engine::EngineError> {
    engine
        .context(ContextOptions {
            query: Some(query.to_owned()),
            root: Some(root.to_path_buf()),
            auto_update: true,
            allow_remote: true,
            api_key: Some("local-test-key".to_owned()),
            ..Default::default()
        })
        .await
}

fn contains(result: &zg_engine::api::context::ContextResult, needle: &str) -> bool {
    result
        .items
        .iter()
        .any(|item| item.content.contains(needle))
}

#[tokio::test]
async fn a_settled_publish_writes_a_sidecar_and_edits_still_refresh() -> TestResult {
    let server = EmbeddingServer::start()?;
    let workspace = tempdir()?;
    let root = workspace.path().to_path_buf();
    fs::write(root.join("Widget.cs"), SOURCE)?;
    configure_remote_model(&root, server.address)?;

    let engine = ZvecGrep::new();
    let indexed = engine.index(index_options(&root)).await?;
    assert_eq!(indexed.files_failed, 0);

    let sidecar = root.join(".zvec-grep/freshness.json");
    assert!(
        sidecar.is_file(),
        "settled publish writes the probe sidecar"
    );
    let recorded: serde_json::Value = serde_json::from_slice(&fs::read(&sidecar)?)?;
    assert_eq!(recorded["version"], 1);
    assert_eq!(recorded["file_count"], 1);

    // Unchanged tree: the probe answers and the query serves the indexed pass.
    let before = context(&engine, &root, "Alpha").await?;
    assert!(
        contains(&before, "Alpha"),
        "unchanged query serves indexed content"
    );

    // Edit the file: size and mtime both move, so the probe must miss and the
    // Wait policy must refresh before answering.
    fs::write(
        root.join("Widget.cs"),
        format!("{SOURCE}\n// zxqwvunique_marker\n"),
    )?;
    let after = context(&engine, &root, "zxqwvunique_marker").await?;
    assert!(
        contains(&after, "zxqwvunique_marker"),
        "edited tree refreshed instead of serving the sidecar verdict"
    );
    Ok(())
}

#[tokio::test]
async fn deleting_the_sidecar_falls_back_to_the_full_check() -> TestResult {
    let server = EmbeddingServer::start()?;
    let workspace = tempdir()?;
    let root = workspace.path().to_path_buf();
    fs::write(root.join("Widget.cs"), SOURCE)?;
    configure_remote_model(&root, server.address)?;

    let engine = ZvecGrep::new();
    engine.index(index_options(&root)).await?;
    fs::remove_file(root.join(".zvec-grep/freshness.json"))?;

    // No sidecar: the original full check decides, and it agrees nothing changed.
    let result = context(&engine, &root, "Alpha").await?;
    assert!(contains(&result, "Alpha"));
    Ok(())
}
