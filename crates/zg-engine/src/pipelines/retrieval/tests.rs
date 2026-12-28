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
    assert!(super::identifier_cues(&format!("{}()", "A".repeat(257))).is_empty());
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
