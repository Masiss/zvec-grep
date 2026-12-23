use std::{fs::File, fs::FileTimes, time::Duration};

use super::roots::{read_source_snapshot, validate_source_snapshot};
use super::*;

#[test]
fn discovery_without_fingerprints_preserves_compared_metadata() {
    let directory = tempfile::tempdir().expect("temporary directory");
    fs::write(directory.path().join("one.rs"), b"source").expect("write source");
    let request = ScanRequest {
        roots: vec![RootSpec::new(
            directory.path().to_path_buf(),
            Arc::new(crate::api::AllowAllPaths),
        )],
        scope_paths: Vec::new(),
    };
    let control = TaskControl::new(tokio_util::sync::CancellationToken::new());
    let full = discover_sync(&request, &control, true).expect("full discovery");
    let metadata_only = discover_sync(&request, &control, false).expect("metadata discovery");

    assert_eq!(full.files.len(), metadata_only.files.len());
    for (full_file, metadata_file) in full.files.iter().zip(&metadata_only.files) {
        assert_eq!(&full_file.root, &metadata_file.root);
        assert_eq!(&full_file.relative_path, &metadata_file.relative_path);
        assert_eq!(full_file.size_bytes, metadata_file.size_bytes);
        assert_eq!(full_file.modified_epoch_ms, metadata_file.modified_epoch_ms);
    }
    assert_eq!(full.diagnostics, metadata_only.diagnostics);
    assert!(
        full.files
            .iter()
            .all(|file| !file.source_fingerprint.is_empty())
    );
    assert!(
        metadata_only
            .files
            .iter()
            .all(|file| file.source_fingerprint.is_empty())
    );
}

#[test]
fn source_snapshot_rejects_a_replaced_path_even_with_matching_size_and_time() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("source.txt");
    let replacement = directory.path().join("replacement.txt");
    fs::write(&path, b"source").expect("write source");
    fs::write(&replacement, b"change").expect("write replacement");
    let file = File::open(&path).expect("open source");
    let modified = file
        .metadata()
        .expect("source metadata")
        .modified()
        .expect("mtime");
    File::options()
        .write(true)
        .open(&replacement)
        .expect("open replacement")
        .set_times(FileTimes::new().set_modified(modified))
        .expect("set replacement mtime");
    fs::rename(&path, directory.path().join("previous.txt")).expect("move source");
    fs::rename(&replacement, &path).expect("replace source");

    let error = read_source_snapshot(&path, file).expect_err("replacement must fail");
    assert!(error.to_string().contains("source was replaced"));
}

#[test]
fn source_snapshot_rejects_changed_metadata_and_incorrect_byte_lengths() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("source.txt");
    fs::write(&path, b"source").expect("write source");
    let file = File::options()
        .write(true)
        .open(&path)
        .expect("open source");
    let before = file.metadata().expect("source metadata");

    for actual_size in [5, 7] {
        assert!(validate_source_snapshot(&path, &before, &before, actual_size).is_err());
    }
    file.set_len(7).expect("grow source");
    let longer = file.metadata().expect("larger source metadata");
    assert!(validate_source_snapshot(&path, &before, &longer, 7).is_err());

    let modified = longer.modified().expect("mtime") + Duration::from_secs(2);
    file.set_times(FileTimes::new().set_modified(modified))
        .expect("change source mtime");
    let later = file.metadata().expect("modified source metadata");
    assert!(validate_source_snapshot(&path, &longer, &later, 7).is_err());
}
