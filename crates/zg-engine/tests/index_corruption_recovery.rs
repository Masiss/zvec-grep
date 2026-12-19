//! An unreadable stored index must not brick the workspace.
//!
//! A crash during native maintenance (or a damaged disk) leaves a collection that
//! never opens again. Before this recovery, every later `index` failed forever, or
//! — when the clean-scan cache claimed nothing had changed — reported success while
//! the index stayed unreadable. Both cases now rebuild once.
#![cfg(unix)]

mod support;

use support::index_with_retry;

use std::{fs, path::Path, sync::atomic::Ordering};

use support::{
    EmbeddingServer, configure_remote_model, index_options, info_options, native_file_records,
};
use zg_engine::{ZvecGrep, api::info::result::IndexStatus};

/// Truncates the planner's scalar index inside the fragment collection, which is
/// one of the shapes a killed native writer leaves behind.
fn corrupt_collection(index_path: &Path, prefix: &str) -> Result<(), Box<dyn std::error::Error>> {
    let fragments = fs::read_dir(index_path)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix))
        })
        .unwrap_or_else(|| panic!("{prefix} collection"));
    let mut truncated = 0;
    for entry in walk(&fragments) {
        if entry
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("scalar."))
        {
            fs::write(&entry, b"")?;
            truncated += 1;
        }
    }
    assert!(truncated > 0, "expected a scalar index to truncate");
    Ok(())
}

fn walk(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[tokio::test]
async fn unreadable_storage_rebuilds_instead_of_failing_or_claiming_success()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    for (name, body) in [
        ("one.txt", "Orchard apples in the garden."),
        ("two.txt", "Orchard pears in the shed."),
    ] {
        fs::write(root.join(name), body)?;
    }
    let server = EmbeddingServer::start()?;
    configure_remote_model(root, server.address)?;
    let engine = ZvecGrep::new();
    let first = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(first.files_added, 2);
    let index_path = root.join(".zvec-grep").join("index");
    let embeddings_before = server.inputs.load(Ordering::Acquire);
    let requests_before = server.requests.load(Ordering::Acquire);

    corrupt_collection(&index_path, "fragments_")?;

    let recovered = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(recovered.files_failed, 0, "recovery must not fail the pass");
    assert_eq!(
        recovered.files_added, 2,
        "an unreadable index is rebuilt, not claimed unchanged"
    );
    assert!(recovered.entities_created > 0);
    assert!(
        server.inputs.load(Ordering::Acquire) > embeddings_before,
        "a rebuild computes vectors again"
    );
    assert!(server.requests.load(Ordering::Acquire) >= requests_before);
    assert_eq!(native_file_records(&index_path)?.len(), 2);

    let info = engine.info(info_options(root)).await?;
    assert_eq!(info.index_status(), IndexStatus::Ready);

    // A healthy index is not rebuilt again.
    let second = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(second.files_added, 0);
    assert_eq!(second.files_unchanged, 2);

    engine.close();
    Ok(())
}

#[tokio::test]
async fn damaged_files_table_is_detected_before_it_is_used()
-> Result<(), Box<dyn std::error::Error>> {
    // The probe must not verify fragments only: a damaged `files` table used to
    // surface on first use (or not at all when the clean-scan cache answered).
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    fs::write(root.join("one.txt"), "Orchard apples in the garden.")?;
    let server = EmbeddingServer::start()?;
    configure_remote_model(root, server.address)?;
    let engine = ZvecGrep::new();
    assert_eq!(
        index_with_retry(&engine, index_options(root))
            .await?
            .files_added,
        1
    );

    let index_path = root.join(".zvec-grep").join("index");
    corrupt_collection(&index_path, "files")?;

    let recovered = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(recovered.files_failed, 0);
    assert_eq!(recovered.files_added, 1, "damaged files table is rebuilt");
    assert_eq!(
        engine.info(info_options(root)).await?.index_status(),
        IndexStatus::Ready
    );

    engine.close();
    Ok(())
}
