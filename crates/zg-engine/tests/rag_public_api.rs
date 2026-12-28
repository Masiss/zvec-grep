use std::fs;

use sha2::{Digest, Sha256};
use tempfile::tempdir;
use zg_engine::{
    ZvecGrep,
    api::retrieval::{
        RetrievalAction, RetrievalReference, RetrievalRequest, RetrievalScope,
        RetrievalVerificationStatus,
    },
};

fn isolate_workspace(root: &std::path::Path) {
    let storage = root.join(".zvec-grep");
    fs::create_dir_all(&storage).expect("workspace metadata directory");
    let manifest = serde_json::json!({
        "sourceRoot": {
            "recordedPath": root.to_string_lossy(),
            "recordedUsername": null
        },
        "scan": {},
        "indexVersion": null,
        "storageGeneration": null,
        "createdTime": 0,
        "updatedTime": 0,
        "index": { "state": "uninitialized" }
    });
    fs::write(
        storage.join("manifest.json"),
        serde_json::to_vec(&manifest).expect("serialize isolated manifest"),
    )
    .expect("isolated workspace manifest");
}

fn reference(root: &std::path::Path, path: &str, content: &str) -> RetrievalReference {
    RetrievalReference {
        version: 1,
        workspace: root.to_path_buf(),
        scope: RetrievalScope::default(),
        relative_path: path.into(),
        source_sha256: hex::encode(Sha256::digest(content.as_bytes())),
        start_byte: 0,
        end_byte: content.len(),
    }
}

#[tokio::test]
async fn public_retrieval_reauthorizes_untrusted_references_against_current_scan_rules() {
    let workspace = tempdir().expect("temporary workspace");
    let root = workspace
        .path()
        .canonicalize()
        .expect("canonical workspace");
    isolate_workspace(&root);
    fs::create_dir_all(root.join("src")).expect("source directory");
    fs::write(root.join(".gitignore"), "src/hidden.rs\n").expect("scan exclusion");
    let visible = "pub fn visible() {}\n";
    let hidden = "pub fn hidden() {}\n";
    fs::write(root.join("src/visible.rs"), visible).expect("visible source");
    fs::write(root.join("src/hidden.rs"), hidden).expect("excluded source");

    let request = RetrievalRequest::new(
        &root,
        RetrievalAction::Verify {
            references: vec![
                reference(&root, "src/visible.rs", visible),
                reference(&root, "src/hidden.rs", hidden),
            ],
            asserted_material: Vec::new(),
        },
    );
    let result = ZvecGrep::new()
        .retrieve(request)
        .await
        .expect("verify each untrusted reference");

    assert_eq!(result.verifications.len(), 2);
    assert_eq!(
        result.verifications[0].status,
        RetrievalVerificationStatus::Verified
    );
    assert_eq!(
        result.verifications[1].status,
        RetrievalVerificationStatus::OutOfScope
    );
    assert!(
        result.passages.is_empty(),
        "Verify never redelivers source text"
    );
}
