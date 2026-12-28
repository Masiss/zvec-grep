use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    ZvecGrep,
    api::{
        context::options::RefreshPolicy,
        index::IndexOptions,
        retrieval::{
            NeedRole, RetrievalAction, RetrievalLimits, RetrievalNeed, RetrievalRequest,
            RetrievalScope, RetrievalVerificationStatus,
        },
    },
};

struct LocalEmbeddingServer {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LocalEmbeddingServer {
    fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = thread::spawn({
            let stopping = Arc::clone(&stopping);
            move || {
                while !stopping.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => serve_embedding(stream).expect("mock response"),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("mock listener: {error}"),
                    }
                }
            }
        });
        Ok(Self {
            address,
            stopping,
            worker: Some(worker),
        })
    }
}

impl Drop for LocalEmbeddingServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
        if let Some(worker) = self.worker.take() {
            let joined = worker.join();
            if !thread::panicking() {
                assert!(joined.is_ok(), "mock embedding worker must exit cleanly");
            }
        }
    }
}

fn serve_embedding(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    let (body_start, body_len) = loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(&buffer[..count]);
        if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            let header = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            let length = header
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .ok_or(std::io::ErrorKind::InvalidData)?
                .trim()
                .parse::<usize>()
                .map_err(|_| std::io::ErrorKind::InvalidData)?;
            break (end + 4, length);
        }
    };
    while request.len() < body_start + body_len {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(&buffer[..count]);
    }
    let body: Value = serde_json::from_slice(&request[body_start..body_start + body_len])?;
    let dimension = usize::try_from(body["dimensions"].as_u64().unwrap_or(1024))
        .map_err(|_| std::io::ErrorKind::InvalidData)?;
    let inputs = body["input"]
        .as_array()
        .ok_or(std::io::ErrorKind::InvalidData)?;
    let data = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let text = input.as_str().unwrap_or_default();
            let mut vector = vec![0.0_f32; dimension];
            for token in text.split(|character: char| !character.is_alphanumeric()) {
                if token.is_empty() {
                    continue;
                }
                let hash = token
                    .to_ascii_lowercase()
                    .bytes()
                    .fold(0usize, |state, byte| {
                        state.wrapping_mul(31).wrapping_add(usize::from(byte))
                    });
                vector[hash % dimension] += 1.0;
            }
            json!({ "index": index, "embedding": vector })
        })
        .collect::<Vec<_>>();
    let response = serde_json::to_vec(&json!({ "data": data }))?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.len()
    )?;
    stream.write_all(&response)
}

fn configure_workspace(root: &Path, address: SocketAddr) -> std::io::Result<()> {
    let home = root.join(".zvec-grep");
    fs::create_dir_all(&home)?;
    let manifest = json!({
        "sourceRoot": { "recordedPath": fs::canonicalize(root)?.to_string_lossy() },
        "scan": {},
        "indexVersion": crate::INDEX_FORMAT_VERSION,
        "storageGeneration": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        "createdTime": 1,
        "updatedTime": 1,
        "index": {
            "state": "enabled",
            "descriptor": {
                "defaultEmbeddingModel": {
                    "model": {
                        "provider": "qwen",
                        "name": "text-embedding-v4",
                        "contentKinds": ["text", "code"],
                        "maxBatchSize": 10
                    },
                    "dimension": 1024,
                    "metric": "cosine",
                    "maxInputTokens": 8192,
                    "maxImageBytes": null
                },
                "embeddingRoutes": {},
                "embeddingConfigs": {
                    "qwen/text-embedding-v4": {
                        "endpoint": format!("http://{address}/embeddings")
                    }
                }
            }
        }
    });
    fs::write(home.join("manifest.json"), serde_json::to_vec(&manifest)?)
}

fn request(root: &Path, action: RetrievalAction) -> RetrievalRequest {
    RetrievalRequest {
        root: root.to_path_buf(),
        scope: RetrievalScope::default(),
        action,
        limits: RetrievalLimits::default(),
        routes: vec![
            crate::api::context::options::ContextRouteMode::Fts,
            crate::api::context::options::ContextRouteMode::Vector,
        ],
        refresh: Some(RefreshPolicy::Off),
        // This suite's embedding server binds only to 127.0.0.1.
        allow_remote: true,
    }
}

fn need(text: &str) -> RetrievalNeed {
    RetrievalNeed {
        original: text.to_owned(),
        anchors: Vec::new(),
        emphasis: Vec::new(),
    }
}

#[tokio::test]
async fn csharp_and_markdown_share_verified_adaptive_retrieval_and_continuation() {
    let workspace = tempfile::tempdir().expect("temporary workspace");
    let root = workspace.path();
    let server = LocalEmbeddingServer::start().expect("local embedding fixture");
    configure_workspace(root, server.address).expect("configure test model endpoint");
    fs::create_dir_all(root.join("src")).expect("C# source directory");
    fs::create_dir_all(root.join("docs")).expect("Markdown source directory");
    fs::write(
        root.join("src/Basket.cs"),
        concat!(
            "namespace Shop;\n",
            "public class BasketService\n",
            "{\n",
            "    public int Recount(bool closed)\n",
            "    {\n",
            "        if (closed) return 0;\n",
            "        return TenantQuota.CountActive(OrganizationId);\n",
            "    }\n",
            "}\n",
        ),
    )
    .expect("write C# fixture");
    fs::write(
        root.join("src/TenantQuota.cs"),
        concat!(
            "namespace Shop;\n",
            "public static class TenantQuota\n",
            "{\n",
            "    public static int CountActive(int organizationId)\n",
            "    {\n",
            "        if (OrganizationPaused(organizationId)) return 0;\n",
            "        return LedgerCount(organizationId);\n",
            "    }\n",
            "}\n",
        ),
    )
    .expect("write independent quota fixture");
    fs::write(
        root.join("src/Reservation.cs"),
        concat!(
            "namespace Shop;\n",
            "public class ReservationService\n",
            "{\n",
            "    public void Apply(int reservationId)\n",
            "    {\n",
            "        if (reservationId < 0) return;\n",
            "        AuditLog.WriteChange(reservationId);\n",
            "    }\n",
            "}\n",
        ),
    )
    .expect("write reservation effect source");
    fs::write(
        root.join("src/AuditLog.cs"),
        concat!(
            "namespace Shop;\n",
            "public static class AuditLog\n",
            "{\n",
            "    public static void WriteChange(int reservationId)\n",
            "    {\n",
            "        EventStore.Append(\"reservation_changed\", reservationId);\n",
            "    }\n",
            "}\n",
        ),
    )
    .expect("write audit effect target");
    fs::write(
        root.join("docs/release.md"),
        concat!(
            "# Current release procedure\n",
            "## Validation\n",
            "Publish after every required validation passes.\n",
            "## Stop conditions\n",
            "If an audit record is missing or a package signature fails, stop publication and keep the current version.\n",
        ),
    )
    .expect("write Markdown fixture");
    fs::write(
        root.join("docs/legacy-release.md"),
        concat!(
            "# Legacy release procedure\n",
            "A manual package signature check is required before publication.\n",
        ),
    )
    .expect("write independent legacy release fixture");

    let engine = ZvecGrep::new();
    let indexed = engine
        .index(IndexOptions {
            root: Some(root.to_path_buf()),
            allow_remote: true,
            api_key: Some("local-test-key".into()),
            ..IndexOptions::default()
        })
        .await
        .expect("index independent C# and Markdown fixtures");
    assert_eq!(indexed.files_failed, 0);

    let csharp_need = need("How does Recount obtain its count when the organization is closed?");
    let mut discovery_control = request(
        root,
        RetrievalAction::Discover {
            need: csharp_need.clone(),
        },
    );
    discovery_control.limits.actions = 1;
    discovery_control.limits.hits_per_action = 1;
    let direct_only = engine
        .retrieve(discovery_control)
        .await
        .expect("run equal-budget direct discovery control");
    assert!(
        direct_only
            .passages
            .iter()
            .all(|passage| passage.evidence.relative_path != Path::new("src/TenantQuota.cs"))
    );

    let mut csharp_request = request(root, RetrievalAction::Discover { need: csharp_need });
    csharp_request.limits.hits_per_action = 1;
    let csharp = engine
        .retrieve(csharp_request)
        .await
        .expect("discover and acquire C# evidence");
    assert!(
        csharp
            .passages
            .iter()
            .any(|passage| passage.evidence.relative_path == Path::new("src/Basket.cs")),
        "the C# source must produce a verified focal witness: {csharp:?}"
    );
    let helper = csharp
        .passages
        .iter()
        .find(|passage| passage.evidence.relative_path == Path::new("src/TenantQuota.cs"))
        .expect("checked complementary source passage");
    assert!(
        helper
            .evidence
            .content
            .contains("if (OrganizationPaused(organizationId))")
    );
    assert!(
        csharp.usage.queries >= 2,
        "acquisition must issue a follow-up query"
    );
    assert!(
        csharp
            .groups
            .iter()
            .any(|group| { !group.focal.is_empty() && group.required.contains(&helper.id) }),
        "required witness missing: {csharp:?}"
    );
    assert!(csharp.usage.retained_bytes <= 12 * 1024);
    assert!(csharp.usage.output_bytes <= 32 * 1024);
    assert_eq!(
        csharp.usage.output_bytes,
        crate::presentation::retrieval::render(&csharp).len(),
        "reported rendered bytes must match the canonical result"
    );
    let verified = engine
        .retrieve(request(
            root,
            RetrievalAction::Verify {
                references: vec![helper.reference.clone()],
                asserted_material: vec![helper.evidence.content.clone()],
            },
        ))
        .await
        .expect("verify prior source evidence");
    assert_eq!(
        verified.verifications[0].status,
        RetrievalVerificationStatus::Verified
    );
    assert!(
        verified.passages.is_empty(),
        "verification does not redeliver source text"
    );

    let continued = engine
        .retrieve(request(
            root,
            RetrievalAction::Follow {
                reference: helper.reference.clone(),
                need: need("What does CountActive return?"),
            },
        ))
        .await
        .expect("continue from a checked reference");
    assert!(!continued.passages.is_empty());
    assert_eq!(
        continued.passages[0].reference.relative_path,
        Path::new("src/TenantQuota.cs")
    );

    let markdown = engine
        .retrieve(request(
            root,
            RetrievalAction::Discover {
                need: need("When must publication stop?"),
            },
        ))
        .await
        .expect("probe generic Markdown contracts");
    assert!(
        markdown
            .passages
            .iter()
            .any(|passage| passage.evidence.relative_path == Path::new("docs/release.md")),
        "Markdown must use the same checked source contract: {markdown:?}"
    );
    assert!(markdown.usage.evidence.source_bytes_read > 0);

    let comparison = engine
        .retrieve(request(
            root,
            RetrievalAction::Discover {
                need: RetrievalNeed {
                    original: "Compare current release with the legacy release".into(),
                    anchors: vec!["current release".into(), "legacy release".into()],
                    emphasis: Vec::new(),
                },
            },
        ))
        .await
        .expect("compare two caller-selected Markdown sources");
    assert_eq!(
        comparison.status,
        crate::api::retrieval::RetrievalStatus::Complete,
        "both independent alternative witnesses should be selected: {comparison:?}"
    );
    assert_eq!(comparison.groups.len(), 2);
    assert_eq!(
        comparison.usage.queries, 2,
        "stop after both sides are checked"
    );
    assert!(
        comparison
            .groups
            .iter()
            .all(|group| group.alternatives.len() == 1)
    );
    assert!(
        comparison
            .passages
            .iter()
            .any(|passage| passage.evidence.relative_path == Path::new("docs/legacy-release.md"))
    );
    assert!(
        comparison
            .passages
            .iter()
            .any(|passage| passage.evidence.relative_path == Path::new("docs/release.md"))
    );

    let effect_need = need("What does Apply write when a reservation changes?");
    let mut direct_effect_request = request(
        root,
        RetrievalAction::Discover {
            need: effect_need.clone(),
        },
    );
    direct_effect_request.limits.actions = 1;
    direct_effect_request.limits.hits_per_action = 1;
    let direct_effect = engine
        .retrieve(direct_effect_request)
        .await
        .expect("run direct-only effect control");
    assert!(
        direct_effect
            .passages
            .iter()
            .all(|passage| passage.evidence.relative_path != Path::new("src/AuditLog.cs"))
    );

    let mut adaptive_effect_request =
        request(root, RetrievalAction::Discover { need: effect_need });
    adaptive_effect_request.limits.hits_per_action = 1;
    let adaptive_effect = engine
        .retrieve(adaptive_effect_request)
        .await
        .expect("acquire a source-backed effect candidate");
    let audit = adaptive_effect
        .passages
        .iter()
        .find(|passage| passage.evidence.relative_path == Path::new("src/AuditLog.cs"))
        .expect("adaptive acquisition should reach the audit handler");
    assert!(audit.evidence.content.contains("reservation_changed"));
    assert!(adaptive_effect.usage.queries > direct_effect.usage.queries);
    assert!(
        adaptive_effect
            .groups
            .iter()
            .any(|group| { !group.focal.is_empty() && group.required.contains(&audit.id) })
    );

    fs::write(
        root.join("src/TenantQuota.cs"),
        "namespace Shop; public static class TenantQuota { public static int CountActive(int id) => 0; }\n",
    )
    .expect("change previously referenced source");
    let stale = engine
        .retrieve(request(
            root,
            RetrievalAction::Verify {
                references: vec![helper.reference.clone()],
                asserted_material: Vec::new(),
            },
        ))
        .await
        .expect("stale reference is a typed verification result");
    assert_eq!(
        stale.verifications[0].status,
        RetrievalVerificationStatus::Stale
    );
}

#[test]
fn identifier_cues_prioritize_call_shaped_names_as_retrieval_hints() {
    assert_eq!(
        super::identifier_cues("public class Basket { return CountActive(); }")
            .first()
            .map(String::as_str),
        Some("CountActive")
    );
    assert!(super::identifier_cues(&format!("{}()", "A".repeat(257))).is_empty());
}

#[test]
fn path_scope_uses_component_boundaries() {
    let scope = RetrievalScope {
        paths: vec![std::path::PathBuf::from("src/Feature")],
    };
    assert!(super::path_in_scope(
        Path::new("src/Feature/Worker.cs"),
        &scope
    ));
    assert!(!super::path_in_scope(
        Path::new("src/FeatureExtra/Worker.cs"),
        &scope
    ));
}

#[test]
fn source_path_scope_globs_keep_wildcards_literal() {
    let scope = RetrievalScope {
        paths: vec![std::path::PathBuf::from("src/Feature*")],
    };
    let matcher = crate::file_selection::GlobMatcher::new(
        Path::new("/workspace"),
        &super::scope_globs(&scope.paths),
    )
    .expect("compile literal scope");
    assert!(matcher.matches_path(Path::new("src/Feature*/Worker.cs")));
    assert!(!matcher.matches_path(Path::new("src/FeatureX/Worker.cs")));
}

#[test]
fn inspect_extent_requires_containment_or_a_nearby_source_unit() {
    use crate::api::context::result::ContentRange;

    let exact = ContentRange::Text {
        start_line: 10,
        end_line: 11,
        start_byte_offset: 100,
        end_byte_offset: 110,
        start_byte_column: 0,
        end_byte_column: 0,
    };
    let enclosing = ContentRange::Text {
        start_line: 5,
        end_line: 20,
        start_byte_offset: 50,
        end_byte_offset: 200,
        start_byte_column: 0,
        end_byte_column: 0,
    };
    assert!(super::extent_matches(
        &enclosing,
        &exact,
        crate::api::retrieval::RetrievalExtent::EnclosingUnit
    ));
    assert!(super::extent_matches(
        &exact,
        &enclosing,
        crate::api::retrieval::RetrievalExtent::NeighboringSource
    ));
    let far = ContentRange::Text {
        start_line: 40,
        end_line: 42,
        start_byte_offset: 400,
        end_byte_offset: 420,
        start_byte_column: 0,
        end_byte_column: 0,
    };
    assert!(!super::extent_matches(
        &far,
        &exact,
        crate::api::retrieval::RetrievalExtent::NeighboringSource
    ));
}

#[test]
fn intermediate_evidence_budget_is_cumulative_across_candidates() {
    let mut request = request(
        Path::new("/workspace"),
        RetrievalAction::Discover {
            need: need("find the source"),
        },
    );
    request.limits.intermediate_bytes = 512;
    let mut state = super::RequestState::default();
    let make_candidate = |path: &str, content: &str, order| super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        cues: super::expansion_cues(Path::new(path), content),
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: path.into(),
            source_sha256: format!("{order:064x}"),
            range: crate::api::context::result::ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            content: content.into(),
        },
        direct: true,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order,
        unit_range: None,
    };

    assert!(super::retain_candidate(
        &request,
        &mut state,
        make_candidate("first.cs", &"a".repeat(300), 0)
    ));
    assert!(!super::retain_candidate(
        &request,
        &mut state,
        make_candidate("second.cs", &"b".repeat(300), 1)
    ));
    assert_eq!(state.usage.intermediate_bytes, 300);
    assert_eq!(state.gaps.len(), 1);
}
