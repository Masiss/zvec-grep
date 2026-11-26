//! Real indexed-context qualification for the opt-in direct-file/header policy.

#[allow(dead_code)]
mod support;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use sha2::{Digest, Sha256};
use support::{EmbeddingServer, configure_remote_model, index_options};
use tempfile::tempdir;
use zg_engine::{
    ZvecGrep,
    api::context::{
        ContextOptions,
        result::{ContextItemStatus, MatchedBy},
    },
    api::evidence::{EvidencePack, revalidate},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CHILD: &str = "ZG_DIRECT_FILE_CONTEXT_TEST_CHILD";
const WITH_PACK: &str = "ZG_DIRECT_FILE_CONTEXT_TEST_WITH_PACK";
const PACK_PATH: &str = "ZG_DIRECT_FILE_CONTEXT_TEST_PACK_PATH";
const TEST_NAME: &str = "direct_file_context_updates_returned_items_with_and_without_pack_output";
const FLAG: &str = "ZVEC_RAG_DIRECT_FILE_HEADERS";

fn write_fixtures(root: &Path) -> TestResult {
    fs::write(
        root.join("CoreService.cs"),
        concat!(
            "namespace Service.Core\n{\n",
            "    public class CoreService : BaseService\n",
            "    {\n",
            "        public CoreDBContext Context { get; set; }\n",
            "        public void Save() { Context.SaveChanges(); }\n",
            "    }\n",
            "}\n",
        ),
    )?;
    fs::write(
        root.join("CoreDBContext.cs"),
        concat!(
            "namespace Service.Data\n{\n",
            "    public class CoreDBContext\n",
            "    {\n",
            "        public int SaveChanges() => 1;\n",
            "    }\n",
            "}\n",
        ),
    )?;
    fs::write(
        root.join("BaseService.cs"),
        "namespace Service.Core\n{ public class BaseService {} }\n",
    )?;
    Ok(())
}

async fn run_child() -> TestResult {
    assert_eq!(env::var(FLAG).as_deref(), Ok("1"));
    let with_pack = env::var(WITH_PACK).as_deref() == Ok("1");
    assert_eq!(
        env::var_os("ZVEC_RAG_EVIDENCE_PACK_FILE").is_some(),
        with_pack
    );

    let temporary = tempdir()?;
    let root = temporary.path();
    let server = EmbeddingServer::start()?;
    configure_remote_model(root, server.address)?;
    write_fixtures(root)?;

    let engine = ZvecGrep::new();
    let indexed = engine.index(index_options(root)).await?;
    assert_eq!(indexed.files_failed, 0);
    let result = engine
        .context(ContextOptions {
            query: Some("CoreService".to_owned()),
            root: Some(root.to_path_buf()),
            limit: Some(50),
            auto_update: false,
            allow_remote: true,
            ..ContextOptions::default()
        })
        .await?;

    for (name, declaration) in [
        ("CoreService.cs", "class CoreService"),
        ("CoreDBContext.cs", "class CoreDBContext"),
    ] {
        let item = result
            .items
            .iter()
            .find(|item| {
                item.relative_path == PathBuf::from(name)
                    && item.entity_id.is_none()
                    && item.fragment_id.is_none()
            })
            .unwrap_or_else(|| panic!("missing returned direct window for {name}"));
        assert!(
            item.content.contains(declaration),
            "{name}: {}",
            item.content
        );
        assert!(item.content.len() <= 1024);
        assert_eq!(item.status, ContextItemStatus::Fresh);
        assert_eq!(item.matched_by, MatchedBy::Lexical);
        let expected_hash = hex::encode(Sha256::digest(fs::read(root.join(name))?));
        assert_eq!(item.file_sha256.as_deref(), Some(expected_hash.as_str()));
        assert_eq!(item.absolute_path, root.join(name));
        assert_eq!(item.content_range, item.range);
        assert_eq!(item.excerpt_range, Some(item.range.clone()));
        assert_eq!(item.query_groups.len(), 1);
        assert_eq!(item.query_groups[0].matched_by, MatchedBy::Lexical);
        assert_eq!(
            item.selection_reason,
            Some(zg_engine::api::context::result::ContextSelectionReason::Coverage)
        );
    }
    assert!(
        result
            .items
            .iter()
            .any(|item| item.entity_id.is_some() && item.fragment_id.is_some()),
        "clipped C0 remainders must preserve entity/fragment lineage"
    );

    if with_pack {
        let pack_path = PathBuf::from(env::var_os(PACK_PATH).expect("pack path"));
        let pack: EvidencePack = serde_json::from_slice(&fs::read(&pack_path)?)?;
        assert!(pack.gaps.is_empty());
        assert_eq!(pack.items.len(), result.items.len());
        for (evidence, item) in pack.items.iter().zip(&result.items) {
            assert_eq!(evidence.relative_path, item.relative_path);
            assert_eq!(
                evidence.source_sha256,
                item.file_sha256.as_deref().expect("context source hash")
            );
            assert_eq!(evidence.range, item.content_range);
            assert_eq!(evidence.content, item.content);
        }
        assert_eq!(pack.items[0].relative_path, PathBuf::from("CoreService.cs"));
        assert_eq!(
            pack.items[1].relative_path,
            PathBuf::from("CoreDBContext.cs")
        );
        assert!(revalidate(root, &pack)?.is_empty());
    }
    engine.close();
    Ok(())
}

#[tokio::test]
async fn direct_file_context_updates_returned_items_with_and_without_pack_output() -> TestResult {
    if env::var_os(CHILD).is_some() {
        return run_child().await;
    }
    for with_pack in [false, true] {
        let temporary = tempdir()?;
        let pack_path = temporary.path().join("evidence.json");
        let mut command = Command::new(env::current_exe()?);
        command
            .args(["--exact", TEST_NAME, "--nocapture"])
            .env(CHILD, "1")
            .env(WITH_PACK, if with_pack { "1" } else { "0" })
            .env(PACK_PATH, &pack_path)
            .env("ZVEC_RAG_DIRECT_FILE_HEADERS", "1")
            .env("ZVEC_RAG_FRAGMENT_FLOW", "1")
            .env("ZVEC_RAG_FRAGMENT_RELEVANCE", "1")
            .env("ZVEC_RAG_RANK_RRF_ONLY", "1")
            .env("ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY", "1")
            .env("ZVEC_RAG_BYTE_BUDGET", "24576")
            .env("ZVEC_RAG_ITEM_BUDGET", "64")
            .env("ZVEC_RAG_BUDGET_SELECT", "1")
            .env("TMPDIR", "/tmp")
            .env_remove("ZVEC_GREP_OBSERVABILITY_HOME")
            .env_remove("ZVEC_GREP_OBSERVABILITY_MODE")
            .env_remove("ZVEC_GREP_OBSERVABILITY_CAPTURE")
            .env_remove("ZVEC_PI_OBSERVABILITY");
        if with_pack {
            command.env("ZVEC_RAG_EVIDENCE_PACK_FILE", &pack_path);
        } else {
            command.env_remove("ZVEC_RAG_EVIDENCE_PACK_FILE");
        }
        let output = command.output()?;
        assert!(
            output.status.success(),
            "with_pack={with_pack}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}
