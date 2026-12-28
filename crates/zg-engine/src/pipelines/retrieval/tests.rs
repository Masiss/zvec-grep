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
        caller_held: Vec::new(),
        // This suite's embedding server binds only to 127.0.0.1.
        allow_remote: true,
        authorized_remote: Vec::new(),
        authorization_model: None,
        signal: None,
    }
}

fn need(text: &str) -> RetrievalNeed {
    RetrievalNeed {
        original: text.to_owned(),
        anchors: Vec::new(),
        emphasis: Vec::new(),
    }
}

#[test]
fn source_derived_queries_do_not_inherit_remote_authorization() {
    let request = request(
        Path::new("/workspace"),
        RetrievalAction::Discover {
            need: need("find the original caller-provided query"),
        },
    );
    assert!(super::source_query_remote_allowed(&request, false));
    assert!(!super::source_query_remote_allowed(&request, true));

    let mut local_only = request;
    local_only.allow_remote = false;
    assert!(!super::source_query_remote_allowed(&local_only, false));
}

async fn discovery_only_control(
    engine: &ZvecGrep,
    request: RetrievalRequest,
) -> crate::api::retrieval::RetrievalResult {
    request.validate().expect("valid discovery control request");
    let RetrievalAction::Discover { need } = &request.action else {
        panic!("discovery-only control needs a Discover action");
    };
    let root = request.root.canonicalize().expect("resolve fixture root");
    let entries = super::interpret_need(need);
    let focal = entries
        .iter()
        .find(|entry| entry.role == NeedRole::Focal)
        .expect("a discovery need has a focal entry");
    let query = super::query_for(need, focal.anchor.as_deref());
    let options = super::context_options(
        &root,
        &query,
        &request.scope,
        request.limits.hits_per_action,
        &request.routes,
        request.refresh,
        request.allow_remote,
        &request.authorized_remote,
        request.authorization_model.as_deref(),
    );
    let context = engine
        .context(options)
        .await
        .expect("run Core discovery control");
    let mut reader = crate::api::evidence::EvidenceReader::with_limits(
        &root,
        request.limits.evidence_requests,
        request.limits.source_files,
        request.limits.source_bytes,
    )
    .expect("create request-local evidence reader");
    let mut state = super::RequestState::default();
    state.usage.actions = 1;
    state.usage.queries = 1;
    state.observations.push(super::observation_summary(
        &context,
        &query,
        &request.routes,
    ));
    let items = if context.group_results.is_empty() {
        context.items
    } else {
        context
            .group_results
            .into_iter()
            .flat_map(|group| group.items)
            .collect()
    };
    state.usage.candidates = items.len();
    for item in items {
        if !super::path_in_scope(&item.relative_path, &request.scope) {
            continue;
        }
        let Some(evidence_request) = super::context_item_request(&root, &item) else {
            continue;
        };
        match reader.read(&evidence_request) {
            Ok(evidence) if evidence.content == item.content => {
                let roles = super::roles_for_checked_evidence(
                    &entries,
                    focal.subject,
                    NeedRole::Focal,
                    &evidence.content,
                );
                super::retain_candidate(
                    &request,
                    &mut state,
                    super::Candidate {
                        subject: focal.subject,
                        roles,
                        cues: super::expansion_cues(&evidence.relative_path, &evidence.content),
                        origins: Vec::new(),
                        evidence,
                        direct: true,
                        form: if super::offsets(&item.range) == super::offsets(&item.content_range)
                        {
                            crate::api::retrieval::RetrievalForm::Expanded
                        } else {
                            crate::api::retrieval::RetrievalForm::Compact
                        },
                        order: 0,
                        unit_range: Some(item.range),
                    },
                );
            }
            Ok(_) => state.gaps.push(super::map_evidence_gap(
                Some(&query),
                crate::api::evidence::EvidenceGapCode::StaleCoordinates,
            )),
            Err(gap) => state
                .gaps
                .push(super::map_evidence_gap(Some(&query), gap.code)),
        }
    }
    state.usage.evidence = reader.usage();
    super::context::build_result(&request, &root, &entries, state)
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
        root.join("src/ArchiveGate.cs"),
        concat!(
            "namespace Vault;\n",
            "public class ArchiveGate\n",
            "{\n",
            "    public bool CanArchive(bool legalHold)\n",
            "    {\n",
            "        if (legalHold) return false;\n",
            "        return true;\n",
            "    }\n",
            "}\n",
        ),
    )
    .expect("write no-helper code fixture");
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

    let signal = tokio_util::sync::CancellationToken::new();
    signal.cancel();
    let mut cancelled_request = request(
        root,
        RetrievalAction::Discover {
            need: need("find a source-backed behavior"),
        },
    );
    cancelled_request.signal = Some(signal);
    let cancellation = engine
        .retrieve(cancelled_request)
        .await
        .expect_err("a cancelled retrieval must fail before discovery");
    assert_eq!(cancellation.code(), crate::EngineError::CANCELLED);

    let csharp_need = need("How does Recount obtain its count when the organization is closed?");
    let mut discovery_control = request(
        root,
        RetrievalAction::Discover {
            need: csharp_need.clone(),
        },
    );
    discovery_control.limits.hits_per_action = 1;
    let direct_only = discovery_only_control(&engine, discovery_control).await;
    assert!(
        direct_only
            .passages
            .iter()
            .all(|passage| passage.evidence.relative_path != Path::new("src/TenantQuota.cs"))
    );

    let current_csharp = engine
        .context(crate::api::context::ContextOptions {
            query: Some(csharp_need.original.clone()),
            root: Some(root.to_path_buf()),
            limit: Some(1),
            auto_update: false,
            refresh: Some(RefreshPolicy::Off),
            allow_remote: true,
            ..crate::api::context::ContextOptions::default()
        })
        .await
        .expect("run current discovery for the C# condition task");
    assert!(
        current_csharp
            .items
            .iter()
            .all(|item| item.relative_path != Path::new("src/TenantQuota.cs"))
    );

    let mut lexical_csharp_request = request(
        root,
        RetrievalAction::Discover {
            need: csharp_need.clone(),
        },
    );
    lexical_csharp_request.limits.hits_per_action = 1;
    lexical_csharp_request.routes = vec![crate::api::context::options::ContextRouteMode::Fts];
    let lexical_csharp = discovery_only_control(&engine, lexical_csharp_request).await;
    assert!(
        lexical_csharp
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
    assert!(csharp.links.iter().any(|link| {
        link.to.as_deref() == Some(helper.id.as_str())
            && link.kind == crate::api::retrieval::RetrievalLinkKind::RelatedSupportCandidate
            && link.authority == crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue
            && link.disposition == crate::api::retrieval::RetrievalLinkDisposition::Included
    }));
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
    assert!(csharp.usage.elapsed_micros > 0);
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
    assert!(verified.usage.elapsed_micros > 0);
    assert!(
        verified.passages.is_empty(),
        "verification does not redeliver source text"
    );

    let continuation_without_refinement = engine
        .retrieve(request(
            root,
            RetrievalAction::Follow {
                reference: helper.reference.clone(),
                need: None,
            },
        ))
        .await
        .expect("revalidate and retain a referenced witness without a new need");
    assert_eq!(continuation_without_refinement.usage.actions, 1);
    assert_eq!(continuation_without_refinement.usage.queries, 0);
    assert!(
        continuation_without_refinement
            .passages
            .iter()
            .any(|passage| {
                passage.reference == helper.reference
                    && passage.evidence.content == helper.evidence.content
            })
    );

    let follow_action = RetrievalAction::Follow {
        reference: helper.reference.clone(),
        need: Some(need("What does CountActive return?")),
    };
    let continued = engine
        .retrieve(request(root, follow_action.clone()))
        .await
        .expect("continue from a checked reference");
    let continued_reference = continued
        .passages
        .iter()
        .find(|passage| passage.reference.relative_path == Path::new("src/TenantQuota.cs"))
        .expect("ordinary continuation returns the checked source text");
    assert!(!continued_reference.held);
    assert!(!continued_reference.evidence.content.is_empty());

    let continued_reference = continued_reference.reference.clone();
    let mut held_follow_request = request(
        root,
        RetrievalAction::Follow {
            reference: continued_reference.clone(),
            need: Some(need("What does CountActive return?")),
        },
    );
    held_follow_request.limits.retained_bytes = 1;
    held_follow_request
        .caller_held
        .push(continued_reference.clone());
    let continued_held = engine
        .retrieve(held_follow_request)
        .await
        .expect("reuse exact caller-held evidence after revalidation");
    let held_reference = continued_held
        .passages
        .iter()
        .find(|passage| passage.reference == continued_reference)
        .expect("held source remains addressable in the continued context");
    assert!(held_reference.held);
    assert!(held_reference.evidence.content.is_empty());
    assert!(continued_held.usage.retained_bytes <= 1);
    assert!(
        crate::presentation::retrieval::render(&continued_held)
            .contains("Caller-held source revalidated; content omitted")
    );
    assert_eq!(
        continued_held.usage.output_bytes,
        crate::presentation::retrieval::render(&continued_held).len(),
        "held labels must be included in canonical output accounting"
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
    let current_discovery = engine
        .context(crate::api::context::ContextOptions {
            query: Some(effect_need.original.clone()),
            root: Some(root.to_path_buf()),
            limit: Some(1),
            auto_update: false,
            refresh: Some(RefreshPolicy::Off),
            allow_remote: true,
            ..crate::api::context::ContextOptions::default()
        })
        .await
        .expect("run the current discovery control");
    assert!(
        current_discovery
            .items
            .iter()
            .all(|item| item.relative_path != Path::new("src/AuditLog.cs"))
    );
    let current_discovery_bytes = serde_json::to_vec(&current_discovery)
        .expect("serialize current discovery control")
        .len();
    assert!(current_discovery_bytes <= 32 * 1024);

    let mut direct_effect_request = request(
        root,
        RetrievalAction::Discover {
            need: effect_need.clone(),
        },
    );
    direct_effect_request.limits.hits_per_action = 1;
    let direct_effect = discovery_only_control(&engine, direct_effect_request).await;
    assert!(
        direct_effect
            .passages
            .iter()
            .all(|passage| passage.evidence.relative_path != Path::new("src/AuditLog.cs"))
    );

    let mut lexical_effect_request = request(
        root,
        RetrievalAction::Discover {
            need: effect_need.clone(),
        },
    );
    lexical_effect_request.limits.hits_per_action = 1;
    lexical_effect_request.routes = vec![crate::api::context::options::ContextRouteMode::Fts];
    let lexical_effect = discovery_only_control(&engine, lexical_effect_request).await;
    assert!(
        lexical_effect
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
    assert!(adaptive_effect.links.iter().any(|link| {
        link.to.as_deref() == Some(audit.id.as_str())
            && link.kind == crate::api::retrieval::RetrievalLinkKind::PotentialEffect
            && link.authority == crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue
            && link.disposition == crate::api::retrieval::RetrievalLinkDisposition::Included
    }));

    let no_helper = engine
        .retrieve(request(
            root,
            RetrievalAction::Discover {
                need: need("When does CanArchive return false?"),
            },
        ))
        .await
        .expect("retrieve a local condition without helper expansion");
    assert!(no_helper.passages.iter().any(|passage| {
        passage.evidence.relative_path == Path::new("src/ArchiveGate.cs")
            && passage
                .evidence
                .content
                .contains("if (legalHold) return false;")
    }));
    assert_eq!(no_helper.usage.queries, 1, "stop without a needless probe");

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
    let mut stale_follow_request = request(
        root,
        RetrievalAction::Follow {
            reference: helper.reference.clone(),
            need: Some(need("What does CountActive return?")),
        },
    );
    stale_follow_request
        .caller_held
        .push(helper.reference.clone());
    let stale_follow = engine
        .retrieve(stale_follow_request)
        .await
        .expect("stale caller-held continuation is a typed result");
    assert!(stale_follow.passages.iter().all(|passage| !passage.held));
    assert!(
        stale_follow
            .gaps
            .iter()
            .any(|gap| gap.reason == crate::api::retrieval::RetrievalGapReason::StaleSource)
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
    assert_eq!(
        super::identifier_cues("consent::search(&mut options)"),
        vec!["consent::search"],
        "qualified module calls remain discriminating retrieval cues"
    );
    assert!(super::identifier_cues(&format!("{}()", "A".repeat(257))).is_empty());
}

#[test]
fn source_cues_take_turns_across_distinct_same_role_need_entries() {
    use crate::api::context::result::ContentRange;

    let need = need("Tell me about the implementation");
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("quota".into()),
            priority: 60,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("audit".into()),
            priority: 60,
        },
    ];
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/subject.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: 4,
                start_byte_column: 0,
                end_byte_column: 4,
            },
            content: "main".into(),
        },
        direct: false,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order: 0,
        unit_range: None,
        cues: vec!["QuotaCheck".into(), "AuditWrite".into()],
        origins: Vec::new(),
    };
    let mut state = super::RequestState::default();
    let proposals = super::proposals_for(
        &need,
        &entries,
        std::slice::from_ref(&candidate),
        &state.entry_turns,
        &state,
    );
    assert_eq!(proposals.len(), 2);
    assert_eq!(proposals[0].entry, Some(1));
    assert_eq!(proposals[1].entry, Some(2));
    assert_eq!(proposals[0].served_entries, vec![1, 2]);
    assert_eq!(proposals[1].served_entries, vec![1, 2]);

    let mut pending = proposals;
    let choice = super::choose_next(
        &mut pending,
        &state.subject_turns,
        &state.entry_turns,
        super::ScheduleCapacity {
            actions: 4,
            evidence_requests: 4,
            intermediate_bytes: 64,
        },
    )
    .expect("a source cue is affordable");
    let query = match &choice.proposal.work {
        super::AcquisitionWork::Search { query } => query.clone(),
        super::AcquisitionWork::Read(_) => panic!("source cue must schedule a search"),
    };
    assert_eq!(query, "QuotaCheck");
    state.seen_queries.insert(query);
    for entry in &choice.proposal.served_entries {
        *state.entry_turns.entry(*entry).or_default() += 1;
    }
    let next = super::proposals_for(&need, &entries, &[candidate], &state.entry_turns, &state);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].entry, Some(1));
    assert_eq!(state.entry_turns.get(&1), Some(&1));
    assert_eq!(state.entry_turns.get(&2), Some(&1));
    assert!(matches!(
        &next[0].work,
        super::AcquisitionWork::Search { query } if query == "AuditWrite"
    ));
}

#[test]
fn path_scope_uses_component_boundaries() {
    let scope = RetrievalScope {
        paths: vec![std::path::PathBuf::from("src/Feature")],
        ..RetrievalScope::default()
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
        ..RetrievalScope::default()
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
        origins: Vec::new(),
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

#[test]
fn reference_reauthorization_propagates_cancellation_and_preserves_scope_denials() {
    let reference = crate::api::retrieval::RetrievalReference {
        version: 1,
        workspace: "/workspace".into(),
        scope: RetrievalScope::default(),
        relative_path: "src/item.rs".into(),
        source_sha256: "a".repeat(64),
        start_byte: 0,
        end_byte: 1,
    };
    let cancelled = super::map_reference_check_error(
        &reference,
        crate::EngineError::cancelled("request cancelled"),
    )
    .expect_err("cancellation is a request failure, not a per-reference status");
    assert_eq!(cancelled.code(), crate::EngineError::CANCELLED);

    let denied = super::map_reference_check_error(
        &reference,
        crate::EngineError::permission_denied("current scope excludes the source"),
    )
    .expect("scope denial is a typed verification result");
    assert_eq!(denied.status, RetrievalVerificationStatus::OutOfScope);
}

#[tokio::test]
#[ignore = "local Rust and Markdown dogfood diagnostic; run explicitly with the isolated native SDK"]
#[allow(clippy::too_many_lines)] // Keep one diagnostic receipt tied to its immutable workload and controls.
async fn rust_markdown_dogfood_records_utility_and_resource_receipts() {
    use std::time::Instant;

    use sha2::{Digest, Sha256};

    use crate::api::context::ContextOptions;
    use crate::api::context::options::{ContextRoute, ContextRouteMode};

    const SOURCES: &[&str] = &[
        "crates/zg-transport-mcp/src/server.rs",
        "crates/zg-transport-mcp/src/toolset.rs",
        "crates/zg-transport-mcp/src/consent.rs",
        "crates/zg-transport-mcp/src/consent/continuation.rs",
        "crates/zg-transport-mcp/src/request.rs",
        "crates/zg-engine/src/api/retrieval.rs",
        "crates/zg-engine/src/api/evidence.rs",
        "crates/zg-engine/src/pipelines/retrieval.rs",
        "crates/zg-daemon/src/workspace_runtime/operations.rs",
        "docs/rag/RAG-TECHNICAL-SPEC.md",
    ];
    const MCP_REQUIRED: &[(&str, &[&str])] = &[
        (
            "crates/zg-transport-mcp/src/request.rs",
            &["child_token", "signal"],
        ),
        (
            "crates/zg-transport-mcp/src/server.rs",
            &["RetrievalAction::Discover", "consent::search"],
        ),
    ];
    const FRESHNESS_REQUIRED: &[(&str, &[&str])] = &[
        (
            "crates/zg-engine/src/api/retrieval.rs",
            &["RefreshPolicy::Off", "RefreshPolicy::Background", "Wait"],
        ),
        (
            "crates/zg-daemon/src/workspace_runtime/operations.rs",
            &[
                "RefreshPolicy::Off",
                "RefreshPolicy::Background",
                "wait_for_search_refresh",
            ],
        ),
    ];
    const REFERENCE_TRUST_REQUIRED: &[(&str, &[&str])] = &[
        (
            "crates/zg-engine/src/pipelines/retrieval.rs",
            &["checked_reference", "path_in_scope", "service.paths"],
        ),
        (
            "crates/zg-engine/src/api/evidence.rs",
            &["acquire_source", "request.expected_sha256", "source.sha256"],
        ),
    ];
    const MARKDOWN_REQUIRED: &[(&str, &[&str])] = &[(
        "docs/rag/RAG-TECHNICAL-SPEC.md",
        &["Enforceable work", "cumulative", "host-visible"],
    )];
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root");
    let temporary = tempfile::tempdir().expect("disposable Rust and Markdown snapshot");
    let root = temporary.path();
    let mut snapshot = Vec::new();
    for relative in SOURCES {
        let source = repository.join(relative);
        let bytes = fs::read(&source).expect("read pinned source file");
        let destination = root.join(relative);
        fs::create_dir_all(destination.parent().expect("source parent"))
            .expect("create snapshot parent");
        fs::write(&destination, &bytes).expect("write disposable source snapshot");
        snapshot.push(json!({
            "path": relative,
            "bytes": bytes.len(),
            "sha256": hex::encode(Sha256::digest(&bytes)),
        }));
    }

    let embedding = LocalEmbeddingServer::start().expect("local embedding fixture");
    configure_workspace(root, embedding.address).expect("configure disposable index");
    let engine = ZvecGrep::new();
    let started = Instant::now();
    let index = engine
        .index(IndexOptions {
            root: Some(root.to_path_buf()),
            allow_remote: true,
            api_key: Some("local-diagnostic-only".into()),
            ..IndexOptions::default()
        })
        .await
        .expect("index the local source snapshot");
    let index_elapsed_micros = started.elapsed().as_micros();
    assert_eq!(index.files_failed, 0, "all dogfood sources are indexed");

    let cases = [
        (
            "rust_mcp_cancellation_and_consent",
            "How does the MCP retrieval handler propagate cancellation and when does it request remote query consent?",
            vec!["zvec_grep_retrieve", "request::run", "CancellationToken"],
            vec![NeedRole::Qualification, NeedRole::RelatedSupport],
            MCP_REQUIRED,
        ),
        (
            "rust_resident_freshness",
            "How does resident retrieval handle Off, Background and Wait freshness policies?",
            vec!["RefreshPolicy", "Wait", "engine.retrieve"],
            vec![NeedRole::Qualification, NeedRole::RelatedSupport],
            FRESHNESS_REQUIRED,
        ),
        (
            "rust_reference_trust",
            "Which source checks reauthorize and revalidate an addressable evidence reference on reuse?",
            vec!["source_sha256", "revalidate", "scope"],
            vec![NeedRole::Qualification, NeedRole::RelatedSupport],
            REFERENCE_TRUST_REQUIRED,
        ),
        (
            "markdown_evidence_instrument",
            "What should be measured to assess investigation value, host-visible context and cumulative work?",
            Vec::new(),
            Vec::new(),
            MARKDOWN_REQUIRED,
        ),
    ];
    let snapshot_sha256 = hex::encode(Sha256::digest(
        serde_json::to_vec(&snapshot).expect("encode immutable source snapshot manifest"),
    ));
    let mut records = Vec::new();
    for (id, original, anchors, emphasis, required_witnesses) in cases {
        let task_need = RetrievalNeed {
            original: original.to_owned(),
            anchors: anchors.iter().map(|anchor| (*anchor).to_owned()).collect(),
            emphasis,
        };
        let entries = super::interpret_need(&task_need);
        let focal = entries
            .iter()
            .find(|entry| entry.role == NeedRole::Focal)
            .expect("focal need entry");
        let query = super::query_for(&task_need, focal.anchor.as_deref());
        let witness_receipt = |passages: &[crate::api::retrieval::RetrievalPassage],
                               rendered: &str| {
            required_witnesses
                .iter()
                .map(|(path, markers)| {
                    let delivered = passages.iter().any(|passage| {
                        passage.evidence.relative_path == Path::new(path)
                            && markers
                                .iter()
                                .all(|marker| passage.evidence.content.contains(marker))
                            && rendered.contains(&passage.evidence.content)
                    });
                    json!({"path": path, "markers": markers, "delivered": delivered})
                })
                .collect::<Vec<_>>()
        };
        let all_witnesses_delivered = |receipt: &[Value]| {
            receipt
                .iter()
                .all(|witness| witness["delivered"].as_bool() == Some(true))
        };
        let mut core_options = ContextOptions {
            root: Some(root.to_path_buf()),
            routes: vec![ContextRoute {
                mode: ContextRouteMode::Fts,
                query: query.clone(),
            }],
            limit: Some(8),
            refresh: Some(RefreshPolicy::Off),
            allow_remote: false,
            auto_update: false,
            ..ContextOptions::default()
        };
        core_options.query = None;
        core_options.queries.clear();

        let mut core_times = Vec::new();
        let mut control_times = Vec::new();
        let mut rag_times = Vec::new();
        let mut core_samples = Vec::new();
        let mut control_samples = Vec::new();
        let mut rag_samples = Vec::new();
        let mut core_paths = None;
        let mut core_candidate_cues = None;
        let mut first_control = None;
        let mut first_rag = None;
        for _ in 0..3 {
            let before = linux_process_measurement();
            let started = Instant::now();
            let core = Box::pin(engine.context(core_options.clone()))
                .await
                .expect("matched current-Core FTS discovery");
            let wall_micros = started.elapsed().as_micros();
            let after = linux_process_measurement();
            core_times.push(wall_micros);
            core_paths.get_or_insert_with(|| {
                core.items
                    .iter()
                    .map(|item| item.relative_path.clone())
                    .collect::<Vec<_>>()
            });
            core_candidate_cues.get_or_insert_with(|| {
                core.items
                    .iter()
                    .map(|item| {
                        json!({
                            "path": item.relative_path,
                            "cues": super::expansion_cues(&item.relative_path, &item.content),
                        })
                    })
                    .collect::<Vec<_>>()
            });
            core_samples.push(json!({
                "wall_micros": wall_micros,
                "item_count": core.items.len(),
                "serialized_api_bytes": serde_json::to_vec(&core).expect("serialize Core result").len(),
                "process_delta": linux_process_delta(&before, &after),
            }));

            let mut request = request(
                root,
                RetrievalAction::Discover {
                    need: task_need.clone(),
                },
            );
            request.routes = vec![ContextRouteMode::Fts];
            request.allow_remote = false;
            let before = linux_process_measurement();
            let started = Instant::now();
            let control = Box::pin(discovery_only_control(&engine, request.clone())).await;
            let wall_micros = started.elapsed().as_micros();
            let after = linux_process_measurement();
            control_times.push(wall_micros);
            let control_text = control.render_text();
            let control_witnesses = witness_receipt(&control.passages, &control_text);
            let all_control_witnesses = all_witnesses_delivered(&control_witnesses);
            control_samples.push(json!({
                "wall_micros": wall_micros,
                "status": control.status,
                "stop": control.stop,
                "required_witnesses": control_witnesses,
                "all_required_witnesses_delivered": all_control_witnesses,
                "usage": {
                    "actions": control.usage.actions,
                    "queries": control.usage.queries,
                    "candidates": control.usage.candidates,
                    "evidence_requests": control.usage.evidence.requests,
                    "unique_sources": control.usage.evidence.unique_sources,
                    "source_bytes_read": control.usage.evidence.source_bytes_read,
                    "cached_source_reuses": control.usage.evidence.cached_source_reuses,
                    "intermediate_bytes": control.usage.intermediate_bytes,
                    "retained_bytes": control.usage.retained_bytes,
                    "output_bytes": control.usage.output_bytes,
                },
                "passages": control.passages.iter().map(|passage| json!({
                    "path": passage.evidence.relative_path,
                    "role": passage.role,
                    "source_bytes": passage.evidence.content.len(),
                })).collect::<Vec<_>>(),
                "gap_reasons": control.gaps.iter().map(|gap| format!("{:?}", gap.reason)).collect::<Vec<_>>(),
                "process_delta": linux_process_delta(&before, &after),
            }));
            first_control.get_or_insert(control);

            let before = linux_process_measurement();
            let started = Instant::now();
            let result = Box::pin(engine.retrieve(request))
                .await
                .expect("adaptive source-grounded retrieval");
            let wall_micros = started.elapsed().as_micros();
            let after = linux_process_measurement();
            rag_times.push(wall_micros);
            let rendered_text = result.render_text();
            let rag_witnesses = witness_receipt(&result.passages, &rendered_text);
            let all_rag_witnesses = all_witnesses_delivered(&rag_witnesses);
            rag_samples.push(json!({
                "wall_micros": wall_micros,
                "usage": {
                    "actions": result.usage.actions,
                    "queries": result.usage.queries,
                    "candidates": result.usage.candidates,
                    "evidence_requests": result.usage.evidence.requests,
                    "unique_sources": result.usage.evidence.unique_sources,
                    "source_bytes_read": result.usage.evidence.source_bytes_read,
                    "cached_source_reuses": result.usage.evidence.cached_source_reuses,
                    "intermediate_bytes": result.usage.intermediate_bytes,
                    "retained_bytes": result.usage.retained_bytes,
                    "output_bytes": result.usage.output_bytes,
                    "elapsed_micros": result.usage.elapsed_micros,
                },
                "status": result.status,
                "stop": result.stop,
                "required_witnesses": rag_witnesses,
                "all_required_witnesses_delivered": all_rag_witnesses,
                "query_sequence": result
                    .observations
                    .iter()
                    .map(|observation| observation.query.clone())
                    .collect::<Vec<_>>(),
                "passage_count": result.passages.len(),
                "gap_reasons": result.gaps.iter().map(|gap| format!("{:?}", gap.reason)).collect::<Vec<_>>(),
                "canonical_render_bytes": rendered_text.len(),
                "process_delta": linux_process_delta(&before, &after),
            }));
            first_rag.get_or_insert(result);
        }

        let first_control = first_control.expect("first verified discovery-only result");
        let first_rag = first_rag.expect("first adaptive result");
        let (continuation, continuation_usage) = if let Some(passage) = first_rag.passages.first() {
            let mut request = request(
                root,
                RetrievalAction::Follow {
                    reference: passage.reference.clone(),
                    need: None,
                },
            );
            request.routes = vec![ContextRouteMode::Fts];
            request.caller_held = vec![passage.reference.clone()];
            let before = linux_process_measurement();
            let started = Instant::now();
            let result = engine
                .retrieve(request)
                .await
                .expect("revalidated continuation");
            let wall_micros = started.elapsed().as_micros();
            let after = linux_process_measurement();
            let usage = result.usage;
            (
                json!({
                    "wall_micros": wall_micros,
                    "usage": usage,
                    "passages": result.passages.iter().map(|passage| json!({
                    "path": passage.evidence.relative_path,
                    "held": passage.held,
                    "source_bytes": passage.evidence.content.len(),
                })).collect::<Vec<_>>(),
                    "canonical_render_bytes": result.render_text().len(),
                    "process_delta": linux_process_delta(&before, &after),
                }),
                usage,
            )
        } else {
            (
                json!({ "status": "no_reference_for_continuation" }),
                crate::api::retrieval::RetrievalUsage::default(),
            )
        };
        let cumulative = json!({
            "actions": first_rag.usage.actions + continuation_usage.actions,
            "queries": first_rag.usage.queries + continuation_usage.queries,
            "reference_checks": first_rag.usage.reference_checks + continuation_usage.reference_checks,
            "evidence_requests_across_calls": first_rag.usage.evidence.requests + continuation_usage.evidence.requests,
            "per_call_unique_sources_sum": first_rag.usage.evidence.unique_sources + continuation_usage.evidence.unique_sources,
            "source_bytes_read_across_calls": first_rag.usage.evidence.source_bytes_read + continuation_usage.evidence.source_bytes_read,
            "cached_source_reuses": first_rag.usage.evidence.cached_source_reuses + continuation_usage.evidence.cached_source_reuses,
            "intermediate_bytes": first_rag.usage.intermediate_bytes + continuation_usage.intermediate_bytes,
            "retained_bytes": first_rag.usage.retained_bytes + continuation_usage.retained_bytes,
            "rendered_output_bytes": first_rag.usage.output_bytes + continuation_usage.output_bytes,
        });
        let first_control_rendered = first_control.render_text();
        let first_control_witnesses =
            witness_receipt(&first_control.passages, &first_control_rendered);
        let first_control_all = all_witnesses_delivered(&first_control_witnesses);
        let first_rag_rendered = first_rag.render_text();
        let first_rag_witnesses = witness_receipt(&first_rag.passages, &first_rag_rendered);
        let first_rag_all = all_witnesses_delivered(&first_rag_witnesses);
        records.push(json!({
            "id": id,
            "query": query,
            "core_wall_micros": core_times,
            "discovery_only_wall_micros": control_times,
            "rag_wall_micros": rag_times,
            "core_paths": core_paths,
            "core_candidate_cues": core_candidate_cues,
            "core_samples": core_samples,
            "discovery_only_samples": control_samples,
            "rag_samples": rag_samples,
            "discovery_only_result": {
                "required_witnesses": first_control_witnesses,
                "all_required_witnesses_delivered": first_control_all,
                "rendered_text": first_control_rendered,
                "groups": first_control.groups,
                "passages": first_control.passages.iter().map(|passage| json!({
                    "path": passage.evidence.relative_path,
                    "role": passage.role,
                    "source_bytes": passage.evidence.content.len(),
                })).collect::<Vec<_>>(),
                "gap_reasons": first_control.gaps.iter().map(|gap| json!({
                    "reason": gap.reason,
                    "subject": gap.subject,
                })).collect::<Vec<_>>(),
            },
            "first_result": {
                "required_witnesses": first_rag_witnesses,
                "all_required_witnesses_delivered": first_rag_all,
                "groups": first_rag.groups.iter().map(|group| json!({
                    "focal": group.focal,
                    "supporting": group.supporting,
                    "required": group.required,
                    "alternatives": group.alternatives,
                })).collect::<Vec<_>>(),
                "links": first_rag.links.iter().map(|link| json!({
                    "from": link.from,
                    "to": link.to,
                    "target_path": link.target.relative_path,
                    "kind": link.kind,
                    "authority": link.authority,
                    "disposition": link.disposition,
                })).collect::<Vec<_>>(),
                "passages": first_rag.passages.iter().take(4).map(|passage| json!({
                    "path": passage.evidence.relative_path,
                    "role": passage.role,
                    "form": passage.form,
                    "held": passage.held,
                    "source_bytes": passage.evidence.content.len(),
                    "excerpt": passage.evidence.content.chars().take(320).collect::<String>(),
                })).collect::<Vec<_>>(),
                "gap_reasons": first_rag.gaps.iter().map(|gap| json!({
                    "reason": gap.reason,
                    "subject": gap.subject,
                })).collect::<Vec<_>>(),
                "canonical_render_bytes": first_rag_rendered.len(),
                "rendered_text": first_rag_rendered,
            },
            "continuation": continuation,
            "cumulative_investigation": cumulative,
        }));
    }

    let process_high_water_after_measured_investigations = linux_process_measurement();
    let mut reference_anchor_diagnostics = Vec::new();
    for query in ["checked_reference", "source_sha256", "acquire_source"] {
        let result = engine
            .context(ContextOptions {
                root: Some(root.to_path_buf()),
                routes: vec![ContextRoute {
                    mode: ContextRouteMode::Fts,
                    query: query.to_owned(),
                }],
                limit: Some(8),
                refresh: Some(RefreshPolicy::Off),
                allow_remote: false,
                auto_update: false,
                ..ContextOptions::default()
            })
            .await
            .expect("run a local exact-anchor discovery probe");
        reference_anchor_diagnostics.push(json!({
            "query": query,
            "hits": result.items.iter().map(|item| json!({
                "path": item.relative_path,
                "has_checked_reference": item.content.contains("checked_reference"),
                "has_source_sha256": item.content.contains("source_sha256"),
                "has_path_in_scope": item.content.contains("path_in_scope"),
                "has_acquire_source": item.content.contains("acquire_source"),
                "has_expected_digest_check": item.content.contains("request.expected_sha256")
                    && item.content.contains("source.sha256"),
                "cues": super::expansion_cues(&item.relative_path, &item.content),
            })).collect::<Vec<_>>(),
        }));
    }

    println!(
        "ZG_RAG_DOGFOOD={}",
        serde_json::to_string(&json!({
            "source_snapshot_sha256": snapshot_sha256,
            "snapshot": snapshot,
            "index_elapsed_micros": index_elapsed_micros,
            "indexed_files": index.files_added,
            "failed_files": index.files_failed,
            "route": "FTS only; local mock embeddings used only to build the disposable index",
            "repetitions": 3,
            "cases": records,
            "reference_anchor_diagnostics": reference_anchor_diagnostics,
            "process_high_water_after_index_and_queries": process_high_water_after_measured_investigations,
        }))
        .expect("encode dogfood receipt")
    );
    engine.close();
}

fn linux_process_measurement() -> serde_json::Value {
    #[cfg(target_os = "linux")]
    {
        let proc_root = format!("/proc/{}", std::process::id());
        let stat = fs::read_to_string(format!("{proc_root}/stat")).ok();
        let cpu_ticks = stat
            .as_deref()
            .and_then(|value| value.rsplit_once(')'))
            .and_then(|(_, fields)| {
                let fields = fields.split_whitespace().collect::<Vec<_>>();
                Some((
                    fields.get(11)?.parse::<u64>().ok()?,
                    fields.get(12)?.parse::<u64>().ok()?,
                ))
            });
        let status = fs::read_to_string(format!("{proc_root}/status")).unwrap_or_default();
        let read_status = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .and_then(|value| value.split_whitespace().next())
                .and_then(|value| value.parse::<u64>().ok())
        };
        let io = fs::read_to_string(format!("{proc_root}/io")).unwrap_or_default();
        let read_io = |name: &str| {
            io.lines()
                .find_map(|line| line.strip_prefix(name))
                .and_then(|value| value.trim().parse::<u64>().ok())
        };
        json!({
            "cpu_user_ticks": cpu_ticks.map(|value| value.0),
            "cpu_system_ticks": cpu_ticks.map(|value| value.1),
            "rss_kib": read_status("VmRSS:"),
            "hwm_kib": read_status("VmHWM:"),
            "logical_read_bytes": read_io("rchar:"),
            "logical_write_bytes": read_io("wchar:"),
            "physical_read_bytes": read_io("read_bytes:"),
            "physical_write_bytes": read_io("write_bytes:"),
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        json!({ "available": false })
    }
}

fn linux_process_delta(before: &serde_json::Value, after: &serde_json::Value) -> serde_json::Value {
    let delta = |name: &str| {
        after
            .get(name)
            .and_then(serde_json::Value::as_u64)
            .zip(before.get(name).and_then(serde_json::Value::as_u64))
            .map(|(after, before)| after.saturating_sub(before))
    };
    json!({
        "cpu_user_ticks": delta("cpu_user_ticks"),
        "cpu_system_ticks": delta("cpu_system_ticks"),
        "logical_read_bytes": delta("logical_read_bytes"),
        "logical_write_bytes": delta("logical_write_bytes"),
        "physical_read_bytes": delta("physical_read_bytes"),
        "physical_write_bytes": delta("physical_write_bytes"),
        "rss_kib_before": before.get("rss_kib"),
        "rss_kib_after": after.get("rss_kib"),
        "hwm_kib_after": after.get("hwm_kib"),
    })
}
