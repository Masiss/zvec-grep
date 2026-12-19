//! Binary content carries no indexable text, so it is skipped rather than failed.
//!
//! A skip is persisted with the snapshot its bytes produced: the next pass sees
//! the path unchanged instead of reporting it as new work, status stays ready,
//! and rewriting the path as text indexes it again.
#![cfg(unix)]

mod support;

use support::index_with_retry;

use std::{fs, sync::atomic::Ordering};

use support::{
    EmbeddingServer, configure_remote_model, index_options, info_options, native_file_records,
};
use zg_engine::{
    ZvecGrep,
    api::{index::result::SkippedFileReason, info::result::IndexStatus},
};

/// A PNG signature: invalid UTF-8 and C0 bytes that mark binary content.
const PNG_HEADER: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
];

#[tokio::test]
async fn binary_content_is_skipped_then_settles_and_reindexes_as_text()
-> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    fs::write(root.join("notes.txt"), "Orchard apples in the garden.")?;
    fs::write(root.join("logo.txt"), PNG_HEADER)?;
    let server = EmbeddingServer::start()?;
    configure_remote_model(root, server.address)?;
    let engine = ZvecGrep::new();

    let first = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(first.files_failed, 0, "binary content is not a failure");
    assert_eq!(first.skipped_counts.get("binary").copied(), Some(1));
    assert!(
        first
            .skipped
            .iter()
            .any(|file| file.path.ends_with("logo.txt")
                && file.reason == SkippedFileReason::Binary)
    );

    let info = engine.info(info_options(root)).await?;
    assert_eq!(info.index_status(), IndexStatus::Ready);
    assert_eq!(
        info.status.as_ref().map(|stats| stats.files_pending),
        Some(0)
    );
    let records = native_file_records(&info.index_path)?;
    let logo = records
        .iter()
        // `relative_path` is an encoded path, so match on the encoded payload.
        .find(|record| record.to_string().contains("logo.txt"))
        .expect("skipped file row is persisted");
    assert_eq!(logo["index_status"]["kind"], "skipped");
    assert_eq!(logo["index_status"]["reason"], "binary");

    // The settled skip is not new work, not a retry, and needs no new vectors.
    let embeddings = server.inputs.load(Ordering::Acquire);
    let requests = server.requests.load(Ordering::Acquire);
    let second = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(second.files_added, 0);
    assert_eq!(second.files_modified, 0);
    assert_eq!(second.files_failed, 0);
    assert_eq!(second.files_unchanged, 2);
    assert_eq!(second.entities_created, 0);
    assert_eq!(server.inputs.load(Ordering::Acquire), embeddings);
    assert_eq!(server.requests.load(Ordering::Acquire), requests);

    // Rewriting the path as text must index it again.
    fs::write(root.join("logo.txt"), "now it is readable text\n")?;
    let third = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(third.files_failed, 0);
    assert_eq!(third.skipped_counts.get("binary").copied().unwrap_or(0), 0);
    assert_eq!(third.entities_created, 1);
    let info = engine.info(info_options(root)).await?;
    assert_eq!(info.index_status(), IndexStatus::Ready);
    let records = native_file_records(&info.index_path)?;
    let logo = records
        .iter()
        // `relative_path` is an encoded path, so match on the encoded payload.
        .find(|record| record.to_string().contains("logo.txt"))
        .expect("rewritten file row");
    assert_eq!(logo["index_status"]["kind"], "indexed");

    engine.close();
    Ok(())
}

#[tokio::test]
async fn malformed_bom_stays_a_retried_failure() -> Result<(), Box<dyn std::error::Error>> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    fs::write(root.join("notes.txt"), "Orchard apples in the garden.")?;
    // UTF-16LE BOM followed by bytes that do not decode.
    fs::write(
        root.join("broken.md"),
        [0xff, 0xfe, 0x00, 0xd8, 0x62, 0x61, 0x64],
    )?;
    let server = EmbeddingServer::start()?;
    configure_remote_model(root, server.address)?;
    let engine = ZvecGrep::new();

    let indexed = index_with_retry(&engine, index_options(root)).await?;
    assert_eq!(indexed.files_failed, 1);
    assert!(
        indexed
            .failed_files
            .iter()
            .any(|file| file.path.ends_with("broken.md"))
    );
    assert_eq!(indexed.skipped_counts.get("binary").copied(), Some(0));
    let info = engine.info(info_options(root)).await?;
    assert_eq!(info.index_status(), IndexStatus::Failed);

    engine.close();
    Ok(())
}
