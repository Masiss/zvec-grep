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

#[tokio::test]
async fn focal_discovery_checks_the_bounded_core_hit_set() {
    use crate::api::context::options::ContextRouteMode;

    let workspace = tempfile::tempdir().expect("temporary workspace");
    let root = workspace.path();
    let server = LocalEmbeddingServer::start().expect("local embedding fixture");
    configure_workspace(root, server.address).expect("configure test model endpoint");
    fs::write(
        root.join("alpha.md"),
        "# Asterion alpha\nThe asterion marker identifies the first source.\n",
    )
    .expect("write first source hit");
    fs::write(
        root.join("beta.md"),
        "# Asterion beta\nThe asterion marker identifies the second source.\n",
    )
    .expect("write second source hit");

    let engine = ZvecGrep::new();
    let indexed = engine
        .index(IndexOptions {
            root: Some(root.to_path_buf()),
            allow_remote: true,
            api_key: Some("loopback-only".into()),
            ..IndexOptions::default()
        })
        .await
        .expect("build disposable fixture index");
    assert_eq!(indexed.files_failed, 0);

    let mut request = request(
        root,
        RetrievalAction::Discover {
            need: RetrievalNeed {
                original: "List distinct Asterion source mentions".into(),
                anchors: vec!["Asterion".into()],
                emphasis: Vec::new(),
            },
        },
    );
    request.routes = vec![ContextRouteMode::Fts];
    request.limits.hits_per_action = 8;
    let result = engine
        .retrieve(request)
        .await
        .expect("retrieve the bounded focal hit set");

    assert_eq!(result.usage.queries, 1);
    assert!(
        result.usage.evidence.requests >= 2,
        "the focal witness must not stop verification of other hits already returned by Core"
    );
}

#[test]
fn retrieval_output_budget_is_a_hard_postcondition() {
    let minimal = crate::api::retrieval::RetrievalResult {
        workspace_root: "/workspace".into(),
        scope: RetrievalScope::default(),
        refresh: crate::api::retrieval::RetrievalRefreshDisposition::Off,
        status: crate::api::retrieval::RetrievalStatus::Empty,
        stop: crate::api::retrieval::RetrievalStopReason::NoUsefulAction,
        observations: Vec::new(),
        groups: Vec::new(),
        links: Vec::new(),
        passages: Vec::new(),
        verifications: Vec::new(),
        gaps: Vec::new(),
        usage: crate::api::retrieval::RetrievalUsage::default(),
    };
    let mut over_budget = minimal;
    super::context::enforce_output_budget(&mut over_budget, 1);
    assert!(over_budget.usage.output_bytes > 1);
    let error = super::ensure_output_budget(over_budget.clone(), 1)
        .expect_err("an oversized mandatory result must become a typed limit error");
    assert_eq!(error.code(), crate::EngineError::RESOURCE_BUSY);

    let exact_limit = over_budget.render_text().len();
    assert_eq!(over_budget.usage.output_bytes, exact_limit);
    assert!(
        super::ensure_output_budget(over_budget, exact_limit).is_ok(),
        "a result at the exact byte limit remains valid"
    );
}

#[test]
fn context_state_refresh_cache_reuses_unchanged_candidate_state() {
    use crate::api::context::result::ContentRange;

    let workspace = tempfile::tempdir().expect("temporary workspace");
    let root = workspace.path();
    let mut request = request(
        root,
        RetrievalAction::Discover {
            need: need("When does this operation stop?"),
        },
    );
    request.routes = vec![crate::api::context::options::ContextRouteMode::Fts];
    let entries = super::interpret_need(&need("When does this operation stop?"));
    let mut state = super::RequestState {
        profile_stage_timing: true,
        ..super::RequestState::default()
    };

    assert!(!super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
    assert!(!super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
    assert_eq!(state.context_refresh_count, 1);
    assert_eq!(state.context_refresh_cache_hits, 1);

    let content = "fn operation() {}";
    super::add_candidate(
        &mut state,
        super::Candidate {
            subject: 0,
            roles: vec![NeedRole::Focal],
            symbol_type: None,
            outline_member_count: 0,
            evidence: crate::api::evidence::EvidenceItem {
                project: root.to_string_lossy().into_owned(),
                relative_path: "src/operation.rs".into(),
                source_sha256: "a".repeat(64),
                range: ContentRange::Text {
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
            form: crate::api::retrieval::RetrievalForm::Expanded,
            order: 0,
            unit_range: None,
            cues: Vec::new(),
            origins: Vec::new(),
            origin_only: false,
            origin_parent: None,
        },
    );

    assert!(!super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
    assert_eq!(state.context_refresh_count, 2);
    assert_eq!(state.context_refresh_cache_hits, 1);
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
    let focal_entries = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::Focal)
        .collect::<Vec<_>>();
    assert!(
        !focal_entries.is_empty(),
        "a discovery need has a focal entry"
    );
    let mut reader = crate::api::evidence::EvidenceReader::with_limits(
        &root,
        request.limits.evidence_requests,
        request.limits.source_files,
        request.limits.source_bytes,
    )
    .expect("create request-local evidence reader");
    let mut state = super::RequestState::default();
    let mut direct_candidates = Vec::new();
    for focal in focal_entries {
        if state.usage.actions >= request.limits.actions {
            state.stop = Some(crate::api::retrieval::RetrievalStopReason::ActionLimit);
            break;
        }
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
        state.usage.actions += 1;
        state.usage.queries += 1;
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
        state.usage.candidates = state.usage.candidates.saturating_add(items.len());
        direct_candidates.push((
            focal.subject,
            query,
            items.into_iter().collect::<std::collections::VecDeque<_>>(),
        ));
    }

    loop {
        let mut progressed = false;
        for (subject, query, items) in &mut direct_candidates {
            let Some(item) = items.pop_front() else {
                continue;
            };
            progressed = true;
            if !super::path_in_scope(&item.relative_path, &request.scope) {
                continue;
            }
            let Some(evidence_request) = super::context_item_request(&root, &item) else {
                continue;
            };
            let evidence = if !state
                .seen_evidence
                .insert(super::evidence_key(&evidence_request))
            {
                let interval = super::offsets(&item.content_range);
                state
                    .candidates
                    .iter()
                    .find(|candidate| {
                        candidate.evidence.relative_path == item.relative_path
                            && item.file_sha256.as_deref()
                                == Some(candidate.evidence.source_sha256.as_str())
                            && super::offsets(&candidate.evidence.range) == interval
                    })
                    .map(|candidate| candidate.evidence.clone())
            } else {
                if reader.usage().requests >= request.limits.evidence_requests {
                    state.gaps.push(crate::api::retrieval::RetrievalGap {
                        subject: Some(query.clone()),
                        reason: crate::api::retrieval::RetrievalGapReason::ResourceLimit,
                        detail: "discovery-only source verification allowance is exhausted".into(),
                    });
                    state.stop = Some(crate::api::retrieval::RetrievalStopReason::EvidenceLimit);
                    break;
                }
                match reader.read(&evidence_request) {
                    Ok(evidence) if evidence.content == item.content => Some(evidence),
                    Ok(_) => {
                        state.gaps.push(super::map_evidence_gap(
                            Some(query.as_str()),
                            crate::api::evidence::EvidenceGapCode::StaleCoordinates,
                        ));
                        None
                    }
                    Err(gap) => {
                        state
                            .gaps
                            .push(super::map_evidence_gap(Some(query.as_str()), gap.code));
                        if super::is_evidence_limit(gap.code) {
                            state.stop =
                                Some(crate::api::retrieval::RetrievalStopReason::EvidenceLimit);
                        }
                        None
                    }
                }
            };
            if let Some(evidence) = evidence {
                if evidence.content != item.content {
                    state.gaps.push(super::map_evidence_gap(
                        Some(query.as_str()),
                        crate::api::evidence::EvidenceGapCode::StaleCoordinates,
                    ));
                    continue;
                }
                let roles = super::roles_for_checked_evidence(
                    &entries,
                    *subject,
                    NeedRole::Focal,
                    &evidence.content,
                    None,
                    &state.candidates,
                );
                let order = state.next_order;
                super::retain_candidate(
                    &request,
                    &mut state,
                    super::Candidate {
                        subject: *subject,
                        roles,
                        symbol_type: None,
                        outline_member_count: 0,
                        cues: super::expansion_cues(&evidence.relative_path, &evidence.content),
                        origins: Vec::new(),
                        origin_only: false,
                        origin_parent: None,
                        evidence,
                        direct: true,
                        form: if super::offsets(&item.range) == super::offsets(&item.content_range)
                        {
                            crate::api::retrieval::RetrievalForm::Expanded
                        } else {
                            crate::api::retrieval::RetrievalForm::Compact
                        },
                        order,
                        unit_range: Some(item.range),
                    },
                );
                state.next_order = state.next_order.saturating_add(1);
            }
        }
        if state.stop.is_some() {
            break;
        }
        if !progressed {
            break;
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

    let mut verify_limit_request = request(
        root,
        RetrievalAction::Verify {
            references: vec![helper.reference.clone(), helper.reference.clone()],
            asserted_material: Vec::new(),
        },
    );
    verify_limit_request.limits.actions = 1;
    let verify_limited = engine
        .retrieve(verify_limit_request)
        .await
        .expect("verify only the first reference within the action limit");
    assert_eq!(verify_limited.usage.actions, 1);
    assert_eq!(verify_limited.usage.reference_checks, 1);
    assert_eq!(verify_limited.usage.evidence.requests, 1);
    assert_eq!(verify_limited.verifications.len(), 2);
    assert_eq!(
        verify_limited.verifications[0].status,
        RetrievalVerificationStatus::Verified
    );
    assert_eq!(
        verify_limited.verifications[1].status,
        RetrievalVerificationStatus::Unavailable
    );
    assert_eq!(
        verify_limited.verifications[1].failure,
        Some(crate::api::retrieval::RetrievalGapReason::ResourceLimit)
    );
    assert_eq!(
        verify_limited.stop,
        crate::api::retrieval::RetrievalStopReason::ActionLimit
    );

    let mut inspect_limit_request = request(
        root,
        RetrievalAction::Inspect {
            reference: helper.reference.clone(),
            extent: crate::api::retrieval::RetrievalExtent::EnclosingUnit,
        },
    );
    inspect_limit_request.limits.actions = 1;
    let inspect_limited = engine
        .retrieve(inspect_limit_request)
        .await
        .expect("keep exact Inspect work within the action limit");
    assert_eq!(inspect_limited.usage.actions, 1);
    assert_eq!(inspect_limited.usage.queries, 0);
    assert_eq!(
        inspect_limited.stop,
        crate::api::retrieval::RetrievalStopReason::ActionLimit
    );
    assert!(
        inspect_limited
            .gaps
            .iter()
            .any(|gap| { gap.reason == crate::api::retrieval::RetrievalGapReason::ResourceLimit })
    );

    let mut stale_reference = helper.reference.clone();
    stale_reference.source_sha256 = "0".repeat(64);
    let failed_inspect = engine
        .retrieve(request(
            root,
            RetrievalAction::Inspect {
                reference: stale_reference,
                extent: crate::api::retrieval::RetrievalExtent::Exact,
            },
        ))
        .await
        .expect("return a bounded result for the failed source read");
    assert_eq!(failed_inspect.usage.actions, 1);
    assert!(
        failed_inspect
            .gaps
            .iter()
            .any(|gap| gap.reason == crate::api::retrieval::RetrievalGapReason::StaleSource)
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
fn source_cue_relevance_matches_compound_names_in_the_need() {
    let need = "Which source checks reauthorize an evidence reference on reuse?";
    assert_eq!(super::source_cue_relevance(need, "reference_request"), 50);
    assert_eq!(super::source_cue_relevance(need, "checked_reference"), 50);
    assert_eq!(
        super::source_cue_relevance(need, "EvidenceGapCode::InvalidRange"),
        20
    );
    assert_eq!(super::source_cue_relevance(need, "is_empty"), 0);
    assert_eq!(
        super::source_cue_relevance(
            "How does MCP retrieval request remote consent?",
            "consent::retrieval_search_options"
        ),
        50
    );
}

#[test]
fn coordinated_predicates_create_distinct_targets_without_splitting_enumerations() {
    let need = RetrievalNeed {
        original: "Which source checks reauthorize and revalidate an addressable evidence reference on reuse?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = super::interpret_need(&need);
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.role == NeedRole::Focal)
            .count(),
        1,
        "one original focal subject can carry several requested contribution targets"
    );
    let support_targets = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::RelatedSupport)
        .map(|entry| entry.target.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(
        support_targets,
        [
            Some("Which source checks reauthorize an addressable evidence reference on reuse?"),
            Some("revalidate an addressable evidence reference on reuse?"),
        ]
    );
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.role == NeedRole::RelatedSupport)
            .count(),
        2,
        "each coordinated predicate has its own requested contribution"
    );

    let enumeration = RetrievalNeed {
        original: "How does resident retrieval handle Off, Background and Wait freshness policies?"
            .into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = super::interpret_need(&enumeration);
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.role == NeedRole::Focal)
            .count(),
        1,
        "policy values remain one subject when the conjunction is an enumeration"
    );
}

#[test]
fn direct_source_targets_require_checked_term_overlap_and_source_metadata() {
    let need = RetrievalNeed {
        original: "Which source checks reauthorize and revalidate an addressable evidence reference on reuse?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = super::interpret_need(&need);
    let targets = entries
        .iter()
        .filter(|entry| entry.role == NeedRole::RelatedSupport)
        .map(|entry| entry.target.as_deref().expect("coordinated target"))
        .collect::<Vec<_>>();

    assert!(super::direct_target_relevant(
        targets[0],
        "async fn checked_reference(service: &EngineService) { service.paths(PathsOptions::default()); }",
        Some(crate::domain::SymbolType::Function),
        true,
    ));
    assert!(!super::direct_target_relevant(
        targets[0],
        "A selection decision with a real trade-off for request-local reuse.",
        None,
        true,
    ));
    assert!(super::direct_target_relevant(
        targets[1],
        "pub fn revalidate(root: &Path, pack: &EvidencePack) -> Result<(), Error> {}",
        Some(crate::domain::SymbolType::Function),
        true,
    ));
}

#[test]
fn lexical_condition_cues_do_not_promote_support_to_qualification() {
    let need = RetrievalNeed {
        original: "Which source checks reauthorize and revalidate an addressable evidence reference on reuse?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::Qualification, NeedRole::RelatedSupport],
    };
    let entries = super::interpret_need(&need);
    let content = "async fn checked_reference(reference: &RetrievalReference) { if !path_in_scope(&reference.relative_path) { return Err(scope_denied()); } }";
    let origin = super::CandidateOrigin {
        entry: None,
        key: super::CandidateKey {
            subject: 0,
            relative_path: "src/retrieval.rs".into(),
            source_sha256: "a".repeat(64),
            start_byte: 10,
            end_byte: 50,
        },
        parent_key: None,
        cue: Some("checked_reference".into()),
        role: NeedRole::RelatedSupport,
        authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
    };

    let roles = super::roles_for_checked_evidence(
        &entries,
        0,
        NeedRole::RelatedSupport,
        content,
        Some(&origin),
        &[],
    );
    assert!(roles.contains(&NeedRole::RelatedSupport));
    assert!(!roles.contains(&NeedRole::Qualification));

    let unrelated = super::CandidateOrigin {
        cue: Some("OpaqueToken".into()),
        ..origin.clone()
    };
    let roles = super::roles_for_checked_evidence(
        &entries,
        0,
        NeedRole::RelatedSupport,
        content,
        Some(&unrelated),
        &[],
    );
    assert!(!roles.contains(&NeedRole::Qualification));

    let unrelated_condition = "async fn checked_reference(reference: &RetrievalReference) {\n    if debug_logging_enabled() { debug(); }\n}\n";
    let roles = super::roles_for_checked_evidence(
        &entries,
        0,
        NeedRole::Qualification,
        unrelated_condition,
        Some(&origin),
        &[],
    );
    assert!(
        !roles.contains(&NeedRole::Qualification),
        "a nearby generic condition without the target object is only a cue"
    );

    let prose_roles = super::roles_for_checked_evidence(
        &entries,
        0,
        NeedRole::Qualification,
        "if this condition applies to the addressable evidence reference, revalidate it",
        Some(&origin),
        &[],
    );
    assert_eq!(prose_roles, [NeedRole::RelatedSupport]);
}

#[test]
fn code_expansion_keeps_observed_pascal_case_type_cues() {
    assert!(super::source_cue_call_shaped(
        "let reader = EvidenceReader::new(root);",
        "EvidenceReader"
    ));
    assert!(!super::source_cue_call_shaped(
        "fn validate(reference: &RetrievalReference) {}",
        "RetrievalReference"
    ));
    let reference_types = super::expansion_cues(
        Path::new("src/retrieval.rs"),
        "fn validate_reference_extent(reference: &RetrievalReference) { EvidenceReader::new(root); }",
    );
    assert!(
        reference_types
            .iter()
            .any(|cue| cue == "RetrievalReference")
    );
    assert!(
        reference_types.iter().any(|cue| cue == "EvidenceReader"),
        "expanded code cues: {reference_types:?}"
    );
    let framework = super::expansion_cues(
        Path::new("src/consumer.cs"),
        "var result = System.Math.Min(value, Limits.RetryCapSeconds);",
    );
    assert!(!framework.iter().any(|cue| cue == "System"));
}

#[test]
fn focal_anchor_fallback_runs_only_when_full_query_has_no_direct_evidence() {
    let query = "What is the definition of AlertThreshold in Depot? AlertThreshold";
    assert_eq!(
        super::focal_anchor_fallback_query(query, Some("AlertThreshold"), false),
        Some("AlertThreshold")
    );
    assert_eq!(
        super::focal_anchor_fallback_query(query, Some("AlertThreshold"), true),
        None
    );
    assert_eq!(
        super::focal_anchor_fallback_query("AlertThreshold", Some("AlertThreshold"), false),
        None
    );
    assert_eq!(super::focal_anchor_fallback_query(query, None, false), None);
}

#[test]
fn source_cues_take_turns_across_need_entries_and_keep_entry_roles() {
    use crate::api::context::result::ContentRange;

    let need = need("Tell me about the implementation");
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("quota".into()),
            priority: 60,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("audit".into()),
            priority: 60,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Qualification,
            anchor: Some("condition".into()),
            priority: 60,
            target: None,
            target_origin: None,
        },
    ];
    let root_content = "fn root() { QuotaCheck(); AuditWrite(); }";
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/subject.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: root_content.len(),
                start_byte_column: 0,
                end_byte_column: root_content.len(),
            },
            content: root_content.into(),
        },
        direct: true,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order: 0,
        unit_range: None,
        cues: vec!["QuotaCheck".into(), "AuditWrite".into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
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
    assert_eq!(proposals[0].role, NeedRole::RelatedSupport);
    assert_eq!(proposals[1].role, NeedRole::RelatedSupport);
    assert_eq!(proposals[0].served_entries, vec![1]);
    assert_eq!(proposals[1].served_entries, vec![2]);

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
    let next = super::proposals_for(
        &need,
        &entries,
        std::slice::from_ref(&candidate),
        &state.entry_turns,
        &state,
    );
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].entry, Some(2));
    assert!(matches!(
        &next[0].work,
        super::AcquisitionWork::Search { query }
            if query == "AuditWrite"
    ));
    assert_eq!(next[0].role, NeedRole::RelatedSupport);
    assert_eq!(next[0].served_entries, vec![2]);
    assert_eq!(state.entry_turns.get(&1), Some(&1));
    assert_eq!(state.entry_turns.get(&2), None);

    let root_key = candidate
        .key()
        .expect("focal candidate has an addressable key");
    let cue_key = super::cue_line_key(&candidate, "QuotaCheck")
        .expect("the quota cue belongs to the checked focal source");
    let child_content = "fn inspect() { NextStep(); }";
    let child = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::RelatedSupport],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/quota_policy.rs".into(),
            source_sha256: "b".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: child_content.len(),
                start_byte_column: 0,
                end_byte_column: child_content.len(),
            },
            content: child_content.into(),
        },
        direct: false,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order: 1,
        unit_range: None,
        cues: vec!["NextStep".into()],
        origins: vec![super::CandidateOrigin {
            entry: Some(1),
            key: cue_key,
            parent_key: Some(root_key.clone()),
            cue: Some("QuotaCheck".into()),
            role: NeedRole::RelatedSupport,
            authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
        }],
        origin_only: false,
        origin_parent: None,
    };
    let child_key = child.key().expect("checked quota result is addressable");
    state.candidates = vec![candidate, child];
    state.seen_queries.insert("QuotaCheck".into());
    state.seen_queries.insert("AuditWrite".into());
    state.selected_frontier = Some(std::collections::HashSet::from([root_key, child_key]));

    let descendant = super::proposals_for(
        &need,
        &entries,
        &state.candidates,
        &state.entry_turns,
        &state,
    );
    assert!(matches!(
        descendant.as_slice(),
        [super::AcquisitionProposal {
            entry: Some(1),
            work: super::AcquisitionWork::Search { query },
            ..
        }] if query == "NextStep"
    ));
}

#[test]
fn an_unmatched_direct_cue_does_not_search_for_an_unrelated_open_target() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "What changes the credential state?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: Some("credential authorization check".into()),
            target_origin: None,
        },
    ];
    let content = "fn focal() {}";
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: Some(crate::domain::SymbolType::Function),
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/focal.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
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
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 0,
        unit_range: None,
        cues: vec!["OpaquePolicyStep".into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let state = super::RequestState::default();

    let proposals = super::proposals_for(&need, &entries, &[candidate], &state.entry_turns, &state);

    assert!(
        proposals.is_empty(),
        "unmatched cue proposals: {proposals:?}"
    );
}

#[test]
fn opaque_cue_is_attributed_to_the_matching_anchor_entry() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "Why did this transaction get rejected?".into(),
        anchors: vec!["process_transaction".into()],
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: Some("process_transaction".into()),
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("process_transaction".into()),
            priority: 60,
            target: None,
            target_origin: None,
        },
    ];
    let content = "fn process_transaction() { if Policy42() { reject(); } }";
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: Some(crate::domain::SymbolType::Function),
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/transaction.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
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
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 0,
        unit_range: None,
        cues: vec!["Policy42".into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let state = super::RequestState::default();
    let proposals = super::proposals_for(&need, &entries, &[candidate], &state.entry_turns, &state);

    assert!(matches!(
        proposals.as_slice(),
        [super::AcquisitionProposal {
            entry: Some(1),
            served_entries,
            work: super::AcquisitionWork::Search { query },
            cue_relevance: 0,
            ..
        }] if served_entries == &[1]
            && query == "Policy42"
    ));
}

#[test]
fn checked_opaque_descendant_can_continue_a_live_entry() {
    use crate::api::context::result::ContentRange;
    use crate::api::retrieval::RetrievalLinkAuthority;

    let need = RetrievalNeed {
        original: "Why did this transaction get rejected?".into(),
        anchors: vec!["process_transaction".into()],
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: Some("process_transaction".into()),
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: Some("process_transaction".into()),
            priority: 60,
            target: None,
            target_origin: None,
        },
    ];
    let direct_candidate = |path: &str, cue: &str, order| {
        let content = format!("fn process_transaction() {{ {cue}(); }}");
        super::Candidate {
            subject: 0,
            roles: vec![NeedRole::Focal],
            symbol_type: Some(crate::domain::SymbolType::Function),
            outline_member_count: 0,
            evidence: crate::api::evidence::EvidenceItem {
                project: "/workspace".into(),
                relative_path: path.into(),
                source_sha256: "a".repeat(64),
                range: ContentRange::Text {
                    start_line: 1,
                    end_line: 1,
                    start_byte_offset: 0,
                    end_byte_offset: content.len(),
                    start_byte_column: 0,
                    end_byte_column: content.len(),
                },
                content,
            },
            direct: true,
            form: crate::api::retrieval::RetrievalForm::Expanded,
            order,
            unit_range: None,
            cues: vec![cue.into()],
            origins: Vec::new(),
            origin_only: false,
            origin_parent: None,
        }
    };
    let parent = direct_candidate("src/transaction.rs", "Policy42", 0);
    let parent_key = parent.key().expect("direct candidate is addressable");
    let mut multi_hop = super::RequestState::default();
    multi_hop.candidates.push(parent);
    multi_hop.seen_queries.insert("Policy42".into());
    let descendant_content = "fn policy_step() { DecisiveGate(); }";
    let descendant = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::RelatedSupport],
        symbol_type: Some(crate::domain::SymbolType::Function),
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/policy.rs".into(),
            source_sha256: "b".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: descendant_content.len(),
                start_byte_column: 0,
                end_byte_column: descendant_content.len(),
            },
            content: descendant_content.into(),
        },
        direct: false,
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 1,
        unit_range: None,
        cues: vec!["DecisiveGate".into()],
        origins: vec![super::CandidateOrigin {
            entry: Some(1),
            key: parent_key.clone(),
            parent_key: Some(parent_key.clone()),
            cue: Some("Policy42".into()),
            role: NeedRole::RelatedSupport,
            authority: RetrievalLinkAuthority::CheckedSourceCue,
        }],
        origin_only: false,
        origin_parent: None,
    };
    let descendant_key = descendant.key().expect("checked child is addressable");
    multi_hop.candidates.push(descendant);
    multi_hop.selected_frontier = Some(std::collections::HashSet::from([
        parent_key.clone(),
        descendant_key,
    ]));
    assert!(super::candidate_has_entry_lineage(
        &multi_hop.candidates[1],
        1,
        &entries[1],
        &multi_hop.candidates,
    ));
    let proposals = super::proposals_for(
        &need,
        &entries,
        &multi_hop.candidates,
        &multi_hop.entry_turns,
        &multi_hop,
    );
    assert!(matches!(
        proposals.as_slice(),
        [super::AcquisitionProposal {
            entry: Some(1),
            work: super::AcquisitionWork::Search { query },
            ..
        }] if query == "DecisiveGate"
    ));
}

#[test]
fn non_direct_cues_expand_only_for_a_matching_live_target() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "What happens to credential state?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: Some("authorization check".into()),
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: Some("digest cleanup".into()),
            target_origin: None,
        },
    ];
    let candidate = |content: &str| super::Candidate {
        subject: 0,
        roles: vec![NeedRole::RelatedSupport],
        symbol_type: Some(crate::domain::SymbolType::Function),
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/check.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            content: content.into(),
        },
        direct: false,
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 0,
        unit_range: None,
        cues: vec!["OpaqueNextStep".into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let relevant = candidate("fn authorization_check(reference) {}");
    let mut state = super::RequestState::default();
    state.entry_turns.insert(1, 4);
    state.entry_turns.insert(2, 0);
    let proposals = super::proposals_for(
        &need,
        &entries,
        std::slice::from_ref(&relevant),
        &state.entry_turns,
        &state,
    );
    assert!(matches!(
        proposals.as_slice(),
        [super::AcquisitionProposal {
            entry: Some(1),
            work: super::AcquisitionWork::Search { query },
            ..
        }] if query == "OpaqueNextStep"
    ));

    let unrelated = candidate("fn cached_source() {}");
    assert!(
        super::proposals_for(
            &need,
            &entries,
            &[unrelated],
            &std::collections::HashMap::new(),
            &super::RequestState::default(),
        )
        .is_empty()
    );
}

#[test]
fn a_broad_direct_parent_does_not_repeat_cues_when_a_nested_direct_hit_exists() {
    use crate::api::context::result::ContentRange;

    let need = need("Which helper is used by this operation?");
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: None,
            target_origin: None,
        },
    ];
    let candidate = |content: &str, start: usize, end: usize, cues: Vec<&str>| {
        let range = ContentRange::Text {
            start_line: 1,
            end_line: 1,
            start_byte_offset: start,
            end_byte_offset: end,
            start_byte_column: start,
            end_byte_column: end,
        };
        super::Candidate {
            subject: 0,
            roles: vec![NeedRole::Focal],
            symbol_type: Some(crate::domain::SymbolType::Class),
            outline_member_count: 1,
            evidence: crate::api::evidence::EvidenceItem {
                project: "/workspace".into(),
                relative_path: "src/owner.rs".into(),
                source_sha256: "a".repeat(64),
                range: range.clone(),
                content: content.into(),
            },
            direct: true,
            form: crate::api::retrieval::RetrievalForm::Expanded,
            order: start,
            unit_range: None,
            cues: cues.into_iter().map(str::to_owned).collect(),
            origins: Vec::new(),
            origin_only: false,
            origin_parent: None,
        }
    };
    let parent = candidate("owner and child method", 0, 100, vec!["OpaqueParentCall"]);
    let child = candidate("child method", 20, 40, Vec::new());
    let state = super::RequestState::default();
    assert!(super::has_more_specific_direct_candidate(
        &parent,
        &[parent.clone(), child.clone()]
    ));

    let proposals = super::proposals_for(
        &need,
        &entries,
        &[parent, child],
        &state.entry_turns,
        &state,
    );

    assert!(
        proposals.is_empty(),
        "the broader owner must not re-query its unrelated cues: {proposals:?}"
    );
}

#[test]
fn later_direct_focal_candidates_still_offer_source_cues() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "Which source checks reauthorize an evidence reference on reuse?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 90,
            target: None,
            target_origin: None,
        },
    ];
    let candidate = |path: &str, content: &str, cue: &str, order| super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: path.into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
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
        cues: vec![cue.into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let candidates = vec![
        candidate("src/evidence.rs", "items.is_empty()", "is_empty", 0),
        candidate(
            "src/retrieval.rs",
            "reference_request(reference)",
            "reference_request",
            1,
        ),
    ];
    let state = super::RequestState::default();
    let proposals = super::proposals_for(&need, &entries, &candidates, &state.entry_turns, &state);
    let queries = proposals
        .iter()
        .filter_map(|proposal| match &proposal.work {
            super::AcquisitionWork::Search { query } => Some(query.as_str()),
            super::AcquisitionWork::Read(_) => None,
        })
        .collect::<Vec<_>>();

    assert_eq!(queries, ["reference_request"]);
}

#[test]
fn local_condition_cue_stops_redundant_acquisition_but_keeps_applicability_gap() {
    use crate::api::context::result::ContentRange;

    let root = Path::new("/workspace");
    let need = RetrievalNeed {
        original: "When does this condition apply?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::Qualification],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Qualification,
            anchor: None,
            priority: 90,
            target: Some("this condition applies".into()),
            target_origin: None,
        },
    ];
    let content = "if this condition applies";
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: root.to_string_lossy().into_owned(),
            relative_path: "src/focal.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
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
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 0,
        unit_range: None,
        cues: Vec::new(),
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let request = request(root, RetrievalAction::Discover { need });
    let mut state = super::RequestState::default();
    state.candidates.push(candidate);

    assert!(super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
    let result = super::context::build_result(&request, root, &entries, state);

    assert!(
        result
            .passages
            .iter()
            .all(|passage| passage.role != NeedRole::Qualification)
    );
    assert!(result.gaps.iter().any(|gap| {
        gap.reason == crate::api::retrieval::RetrievalGapReason::AmbiguousTarget
            && gap.detail.contains("does not establish its applicability")
    }));
}

#[test]
fn local_condition_does_not_stop_before_a_pending_enclosing_unit_read() {
    use crate::api::context::result::ContentRange;

    let root = Path::new("/workspace");
    let need = RetrievalNeed {
        original: "When does this condition apply?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::Qualification],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Qualification,
            anchor: None,
            priority: 90,
            target: Some("this condition applies".into()),
            target_origin: None,
        },
    ];
    let excerpt = "if this condition applies {\n";
    let whole_unit = format!("{excerpt}    return;\n}}");
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: root.to_string_lossy().into_owned(),
            relative_path: "src/focal.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: excerpt.len(),
                start_byte_column: 0,
                end_byte_column: excerpt.len(),
            },
            content: excerpt.into(),
        },
        direct: true,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order: 0,
        unit_range: Some(ContentRange::Text {
            start_line: 1,
            end_line: 3,
            start_byte_offset: 0,
            end_byte_offset: whole_unit.len(),
            start_byte_column: 0,
            end_byte_column: 1,
        }),
        cues: Vec::new(),
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let request = request(root, RetrievalAction::Discover { need: need.clone() });
    let mut state = super::RequestState::default();
    state.candidates.push(candidate);

    assert!(!super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
    let proposals = super::proposals_for(
        &need,
        &entries,
        &state.candidates,
        &state.entry_turns,
        &state,
    );
    let enclosing_read = proposals
        .iter()
        .find_map(|proposal| match &proposal.work {
            super::AcquisitionWork::Read(read) => Some(read),
            super::AcquisitionWork::Search { .. } => None,
        })
        .expect("a clipped focal unit keeps its enclosing read live");
    assert_eq!(enclosing_read.start_byte, 0);
    assert_eq!(enclosing_read.end_byte, whole_unit.len());

    state
        .seen_evidence
        .insert(super::evidence_key(enclosing_read));
    super::invalidate_context_state(&mut state);
    assert!(super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
}

#[test]
fn an_acquired_but_undelivered_condition_does_not_close_the_qualification_branch() {
    use crate::api::context::result::ContentRange;

    let root = Path::new("/workspace");
    let need = RetrievalNeed {
        original: "When does this condition apply?".into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::Qualification],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Qualification,
            anchor: None,
            priority: 90,
            target: Some("this condition applies".into()),
            target_origin: None,
        },
    ];
    let content = format!("if this condition applies {}", "x".repeat(13 * 1024));
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: root.to_string_lossy().into_owned(),
            relative_path: "src/focal.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: 0,
                end_byte_offset: content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            content,
        },
        direct: true,
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 0,
        unit_range: None,
        cues: Vec::new(),
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let request = request(root, RetrievalAction::Discover { need });
    let mut state = super::RequestState::default();
    state.candidates.push(candidate);

    assert!(!super::refresh_context_state(
        &request, root, &entries, &mut state
    ));
    let result = super::context::build_result(&request, root, &entries, state);
    assert!(result.passages.is_empty());
    assert!(result.gaps.iter().any(|gap| {
        gap.reason == crate::api::retrieval::RetrievalGapReason::OmittedSupport
            && gap
                .detail
                .contains("acquired but omitted from caller-visible context")
    }));
}

#[test]
fn complete_focal_only_need_stops_before_source_cue_expansion() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "What should be measured to assess investigation value, host-visible context and cumulative work?".into(),
        anchors: Vec::new(),
        emphasis: Vec::new(),
    };
    let entries = super::interpret_need(&need);
    assert_eq!(
        entries.iter().map(|entry| entry.role).collect::<Vec<_>>(),
        [NeedRole::Focal]
    );
    let content = "## Investigation measurement\nMeasure delivered context and cumulative work.\n";
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "docs/evaluation.md".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 2,
                start_byte_offset: 0,
                end_byte_offset: content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            content: content.into(),
        },
        direct: true,
        form: crate::api::retrieval::RetrievalForm::Expanded,
        order: 0,
        unit_range: None,
        cues: vec!["RequestContext".into(), "SameRevisionContext".into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let request = request(
        Path::new("/workspace"),
        RetrievalAction::Discover { need: need.clone() },
    );
    let mut state = super::RequestState::default();
    state.candidates.push(candidate.clone());
    assert!(
        !super::refresh_context_state(&request, Path::new("/workspace"), &entries, &mut state),
        "a focal-only result does not vacuously close the acquisition loop"
    );

    let proposals = super::proposals_for(&need, &entries, &[candidate], &state.entry_turns, &state);

    assert!(
        proposals.is_empty(),
        "a complete focal result has no live complementary purpose"
    );
}

#[test]
fn closed_target_keeps_relevant_checked_cue_live_but_stops_unrelated_cues() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "Which source checks reauthorize an addressable evidence reference on reuse?"
            .into(),
        anchors: Vec::new(),
        emphasis: vec![NeedRole::RelatedSupport],
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: Some(need.original.clone()),
            target_origin: None,
        },
    ];
    let candidate = |cue: &str| super::Candidate {
        subject: 0,
        roles: vec![NeedRole::RelatedSupport],
        symbol_type: Some(crate::domain::SymbolType::Function),
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/retrieval.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 3,
                start_byte_offset: 0,
                end_byte_offset: 60,
                start_byte_column: 0,
                end_byte_column: 0,
            },
            content: "fn verify_references() { checked_reference(); }".into(),
        },
        direct: false,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order: 0,
        unit_range: None,
        cues: vec![cue.into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };

    let relevant = candidate("checked_reference");
    let mut state = super::RequestState::default();
    state.closed_entries.insert(1);
    state.selected_frontier = Some(std::collections::HashSet::from([relevant
        .key()
        .expect("candidate has a stable source range")]));
    let proposals = super::proposals_for(
        &need,
        &entries,
        std::slice::from_ref(&relevant),
        &state.entry_turns,
        &state,
    );
    assert!(matches!(
        proposals.as_slice(),
        [super::AcquisitionProposal {
            work: super::AcquisitionWork::Search { query },
            ..
        }] if query == "checked_reference"
    ));

    let unrelated = candidate("OpaqueToken");
    state.selected_frontier = Some(std::collections::HashSet::from([unrelated
        .key()
        .expect("candidate has a stable source range")]));
    let proposals = super::proposals_for(&need, &entries, &[unrelated], &state.entry_turns, &state);
    assert!(
        proposals.is_empty(),
        "closed targets stop when remaining cues do not connect to the inquiry"
    );
}

#[test]
fn delivered_minimum_support_closes_its_entry_before_neighbor_expansion() {
    use crate::api::context::result::ContentRange;

    let root = Path::new("/workspace");
    let need = RetrievalNeed {
        original: "How is the checked target connected to this focal source?".into(),
        anchors: Vec::new(),
        emphasis: Vec::new(),
    };
    let entries = vec![
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Focal,
            anchor: None,
            priority: 100,
            target: None,
            target_origin: None,
        },
        super::NeedEntry {
            subject: 0,
            role: NeedRole::RelatedSupport,
            anchor: None,
            priority: 60,
            target: None,
            target_origin: None,
        },
    ];
    let make_candidate =
        |path: &str, content: &str, role: NeedRole, direct, order| super::Candidate {
            subject: 0,
            roles: vec![role],
            symbol_type: None,
            outline_member_count: 0,
            evidence: crate::api::evidence::EvidenceItem {
                project: root.to_string_lossy().into_owned(),
                relative_path: path.into(),
                source_sha256: (if direct { "a" } else { "b" }).repeat(64),
                range: ContentRange::Text {
                    start_line: 1,
                    end_line: 1,
                    start_byte_offset: 0,
                    end_byte_offset: content.len(),
                    start_byte_column: 0,
                    end_byte_column: content.len(),
                },
                content: content.into(),
            },
            direct,
            form: crate::api::retrieval::RetrievalForm::Expanded,
            order,
            unit_range: None,
            cues: vec!["UnrelatedNeighbor".into()],
            origins: Vec::new(),
            origin_only: false,
            origin_parent: None,
        };
    let focal = make_candidate("src/focal.rs", "focal target", NeedRole::Focal, true, 0);
    let focal_key = focal.key().expect("addressable focal candidate");
    let qualification_entries = [
        entries[0].clone(),
        super::NeedEntry {
            subject: 0,
            role: NeedRole::Qualification,
            anchor: None,
            priority: 90,
            target: Some("this condition applies".into()),
            target_origin: None,
        },
    ];
    assert!(super::qualification_cue_is_local_to_entry(
        "if this condition applies",
        &qualification_entries[1]
    ));
    assert_eq!(
        super::roles_for_checked_evidence(
            &qualification_entries,
            0,
            NeedRole::Focal,
            "if this condition applies",
            None,
            std::slice::from_ref(&focal),
        ),
        [NeedRole::Focal],
        "a lexical condition cue stays an observation, not credited applicability"
    );
    for non_condition in [
        "let note = \"if this condition applies to the addressable evidence reference\";",
        "// if this condition applies to the addressable evidence reference",
        "# if this condition applies to the addressable evidence reference",
        "if path is valid { return true; }\n// revalidate the addressable evidence reference",
        "if path is valid { return true; }\nlet note = \"revalidate the addressable evidence reference\";",
        "let note = r#\"\nif this condition applies to the addressable evidence reference\n\"#;",
    ] {
        assert!(
            !super::qualification_cue_is_local_to_entry(non_condition, &qualification_entries[1]),
            "comment or string data must not supply a condition or target terms: {non_condition}"
        );
    }
    let cue_origin = super::CandidateOrigin {
        entry: None,
        key: focal_key.clone(),
        parent_key: None,
        cue: None,
        role: NeedRole::Qualification,
        authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
    };
    assert_eq!(
        super::roles_for_checked_evidence(
            &qualification_entries,
            0,
            NeedRole::Qualification,
            "when network is offline",
            Some(&cue_origin),
            std::slice::from_ref(&focal),
        ),
        [NeedRole::RelatedSupport],
        "a condition unrelated to the requested target remains ordinary support"
    );
    let local_origin = super::CandidateOrigin {
        authority: crate::api::retrieval::RetrievalLinkAuthority::SameRevisionContext,
        ..cue_origin
    };
    assert_eq!(
        super::roles_for_checked_evidence(
            &qualification_entries,
            0,
            NeedRole::Qualification,
            "when network is offline",
            Some(&local_origin),
            std::slice::from_ref(&focal),
        ),
        [NeedRole::RelatedSupport],
        "same-revision provenance cannot make an unrelated condition applicable"
    );
    let mut support = make_candidate(
        "src/support.rs",
        "checked target evidence",
        NeedRole::RelatedSupport,
        false,
        1,
    );
    support.origins.push(super::CandidateOrigin {
        entry: None,
        key: focal_key,
        parent_key: None,
        cue: None,
        role: NeedRole::RelatedSupport,
        authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
    });
    let mut state = super::RequestState::default();
    state.candidates = vec![focal, support];
    let request = request(root, RetrievalAction::Discover { need: need.clone() });

    state.closed_entries = super::context::closed_need_entries(&request, root, &entries, &state);
    assert_eq!(state.closed_entries, [1].into_iter().collect());
    let proposals = super::proposals_for(
        &need,
        &entries,
        &state.candidates,
        &state.entry_turns,
        &state,
    );
    assert!(proposals.is_empty(), "no live target remains to expand");
}

#[test]
fn focal_only_need_still_reads_a_clipped_enclosing_unit() {
    use crate::api::context::result::ContentRange;

    let need = RetrievalNeed {
        original: "What does this source unit establish?".into(),
        anchors: Vec::new(),
        emphasis: Vec::new(),
    };
    let entries = super::interpret_need(&need);
    let content = "matched source";
    let candidate = super::Candidate {
        subject: 0,
        roles: vec![NeedRole::Focal],
        symbol_type: None,
        outline_member_count: 0,
        evidence: crate::api::evidence::EvidenceItem {
            project: "/workspace".into(),
            relative_path: "src/unit.rs".into(),
            source_sha256: "a".repeat(64),
            range: ContentRange::Text {
                start_line: 2,
                end_line: 2,
                start_byte_offset: 10,
                end_byte_offset: 10 + content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            content: content.into(),
        },
        direct: true,
        form: crate::api::retrieval::RetrievalForm::Compact,
        order: 0,
        unit_range: Some(ContentRange::Text {
            start_line: 1,
            end_line: 3,
            start_byte_offset: 0,
            end_byte_offset: 80,
            start_byte_column: 0,
            end_byte_column: 0,
        }),
        cues: vec!["source_helper".into()],
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
    };
    let request = request(
        Path::new("/workspace"),
        RetrievalAction::Discover { need: need.clone() },
    );
    let mut state = super::RequestState::default();
    state.candidates.push(candidate.clone());
    assert!(!super::refresh_context_state(
        &request,
        Path::new("/workspace"),
        &entries,
        &mut state,
    ));

    let proposals = super::proposals_for(&need, &entries, &[candidate], &state.entry_turns, &state);

    assert_eq!(proposals.len(), 1);
    assert!(matches!(proposals[0].work, super::AcquisitionWork::Read(_)));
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
        symbol_type: None,
        outline_member_count: 0,
        cues: super::expansion_cues(Path::new(path), content),
        origins: Vec::new(),
        origin_only: false,
        origin_parent: None,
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
    use std::process::Command;
    use std::time::Instant;

    use sha2::{Digest, Sha256};

    use crate::api::context::ContextOptions;
    use crate::api::context::options::{ContextRoute, ContextRouteMode};

    const SNAPSHOT_REVISION: &str = "bf482045";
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
            &["checked_reference", "path_in_scope", "PathsOptions"],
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
        let revision_path = format!("{SNAPSHOT_REVISION}:{relative}");
        let output = Command::new("git")
            .arg("-C")
            .arg(&repository)
            .arg("show")
            .arg(&revision_path)
            .output()
            .expect("read pinned source from local git object");
        assert!(
            output.status.success(),
            "source snapshot {SNAPSHOT_REVISION} lacks {relative}"
        );
        let bytes = output.stdout;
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
            Vec::new(),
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
    assert_eq!(
        snapshot_sha256, "fcd0c3e951e3b9327ff55d6dda90cdc0e2aad8e694e50f460fa7da866b68773f",
        "pinned dogfood corpus changed; update its source revision deliberately"
    );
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
        let all_candidate_witnesses_available = |receipt: &[Value]| {
            receipt
                .iter()
                .all(|witness| witness["available"].as_bool() == Some(true))
        };
        let candidate_witness_receipt =
            |candidates: &[super::Candidate], selected: Option<&[usize]>| {
                required_witnesses
                    .iter()
                    .map(|(path, markers)| {
                        let available = candidates.iter().enumerate().any(|(index, candidate)| {
                            selected.map_or(true, |indices| indices.contains(&index))
                                && candidate.evidence.relative_path == Path::new(path)
                                && markers
                                    .iter()
                                    .all(|marker| candidate.evidence.content.contains(marker))
                        });
                        json!({"path": path, "markers": markers, "available": available})
                    })
                    .collect::<Vec<_>>()
            };
        let candidate_witness_group_receipt = |candidate: &super::Candidate| {
            required_witnesses
                .iter()
                .filter_map(|(path, markers)| {
                    (candidate.evidence.relative_path == Path::new(path)
                        && markers
                            .iter()
                            .all(|marker| candidate.evidence.content.contains(marker)))
                    .then(|| json!({"path": path, "markers": markers}))
                })
                .collect::<Vec<_>>()
        };
        let core_candidate_witness_receipt =
            |items: &[crate::api::context::result::ContextItem]| {
                required_witnesses
                    .iter()
                    .map(|(path, markers)| {
                        let available = items.iter().any(|item| {
                            item.relative_path == Path::new(path)
                                && markers.iter().all(|marker| item.content.contains(marker))
                        });
                        json!({"path": path, "markers": markers, "available": available})
                    })
                    .collect::<Vec<_>>()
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
        let target_probes = if std::env::var_os("ZG_RAG_CAPTURE_TARGET_PROBES").is_some() {
            let mut probes = Vec::new();
            for entry in entries.iter().filter(|entry| {
                entry.role != NeedRole::Focal && entry.anchor.is_none() && entry.target.is_some()
            }) {
                let target = entry.target.as_deref().expect("filtered target");
                let target_query = super::query_for(&task_need, Some(target));
                let mut options = core_options.clone();
                options.routes = vec![ContextRoute {
                    mode: ContextRouteMode::Fts,
                    query: target_query.clone(),
                }];
                let result = engine
                    .context(options)
                    .await
                    .expect("independent target Core probe");
                probes.push(json!({
                    "target": target,
                    "query": target_query,
                    "hits": result.items.iter().map(|item| json!({
                        "path": item.relative_path,
                        "symbol_type": super::context_item_symbol_type(item),
                        "source_target_match": super::direct_target_relevant(
                            target,
                            &item.content,
                            super::context_item_symbol_type(item),
                            entries.iter().any(|entry| {
                                entry.role == NeedRole::Focal
                                    && entry.target.as_deref().is_some_and(|target| {
                                        super::retrieval_terms(target).contains("source")
                                            || super::retrieval_terms(target).contains("check")
                                    })
                            }),
                        ),
                        "has_checked_reference": item.content.contains("checked_reference"),
                        "has_source_digest": item.content.contains("source.sha256"),
                    })).collect::<Vec<_>>(),
                }));
            }
            probes
        } else {
            Vec::new()
        };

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
                "initial_pool_witnesses": core_candidate_witness_receipt(&core.items),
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
            let context_limits = request.limits;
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
            let request_for_closure = request.clone();
            let result = Box::pin(engine.retrieve(request))
                .await
                .expect("adaptive source-grounded retrieval");
            let candidate_pool = super::context::take_candidate_pool_snapshot();
            let acquisition_context = super::context::take_acquisition_context_snapshot();
            let (
                acquired_candidate_witnesses,
                selector_input_candidate_witnesses,
                adaptive_selected_candidate_witnesses,
                role_only_selected_candidate_witnesses,
            ) = if let Some(pool) = candidate_pool.as_ref() {
                let selected =
                    super::context::select_candidates(&pool.deliverable, &entries, context_limits);
                let role_only = super::context::select_candidates_role_only_for_test(
                    &pool.deliverable,
                    &entries,
                    context_limits,
                );
                (
                    candidate_witness_receipt(&pool.acquired, None),
                    candidate_witness_receipt(&pool.deliverable, None),
                    candidate_witness_receipt(&pool.deliverable, Some(&selected)),
                    candidate_witness_receipt(&pool.deliverable, Some(&role_only)),
                )
            } else {
                (Vec::new(), Vec::new(), Vec::new(), Vec::new())
            };
            let wall_micros = started.elapsed().as_micros();
            let after = linux_process_measurement();
            rag_times.push(wall_micros);
            let rendered_text = result.render_text();
            let rag_witnesses = witness_receipt(&result.passages, &rendered_text);
            let all_rag_witnesses = all_witnesses_delivered(&rag_witnesses);
            if id == "rust_reference_trust" && candidate_pool.is_some() {
                assert!(
                    all_candidate_witnesses_available(&acquired_candidate_witnesses),
                    "reference-trust witnesses should be present in the checked acquired pool"
                );
                assert!(
                    all_candidate_witnesses_available(&selector_input_candidate_witnesses),
                    "reference-trust witnesses should reach context selector input"
                );
                assert!(
                    all_candidate_witnesses_available(&adaptive_selected_candidate_witnesses),
                    "adaptive selector should retain both reference-trust witnesses"
                );
                assert!(
                    all_rag_witnesses,
                    "canonical caller-visible render should contain both reference-trust witnesses"
                );
            }
            if id == "rust_resident_freshness"
                && let Some(pool) = candidate_pool.as_ref()
            {
                let (distractor_index, distractor) = pool
                    .deliverable
                    .iter()
                    .enumerate()
                    .find(|(_, candidate)| {
                        candidate.evidence.relative_path
                            == Path::new("docs/rag/RAG-TECHNICAL-SPEC.md")
                            && candidate
                                .evidence
                                .content
                                .contains("A selection decision with a real trade-off")
                    })
                    .expect("the known irrelevant context example remains in the candidate pool");
                assert!(
                    !distractor.roles.contains(&NeedRole::Qualification),
                    "a context-budget example must not be promoted to a freshness qualification"
                );
                let selected =
                    super::context::select_candidates(&pool.deliverable, &entries, context_limits);
                assert!(
                    !selected.contains(&distractor_index),
                    "an unrelated context-budget example must not enter resident freshness output"
                );
            }
            let candidate_trace = candidate_pool
                .as_ref()
                .map(|pool| {
                    pool.deliverable
                        .iter()
                        .map(|candidate| {
                            json!({
                                "path": candidate.evidence.relative_path,
                                "range": super::offsets(&candidate.evidence.range),
                                "roles": candidate.roles,
                                "direct": candidate.direct,
                                "symbol_type": candidate.symbol_type.map(|kind| format!("{kind:?}")),
                                "bytes": candidate.evidence.content.len(),
                                "cues": candidate.cues,
                                "literal_witness_groups": candidate_witness_group_receipt(candidate),
                                "origins": candidate.origins.iter().map(|origin| json!({
                                    "path": origin.key.relative_path,
                                    "start": origin.key.start_byte,
                                    "cue": origin.cue,
                                    "authority": origin.authority,
                                })).collect::<Vec<_>>(),
                                "target_overlap": entries.iter().filter_map(|entry| {
                                    entry.target.as_deref().map(|target| json!({
                                        "role": entry.role,
                                        "target": target,
                                        "overlap": super::direct_target_overlap(target, &candidate.evidence.content),
                                        "matches": super::direct_target_relevant(target, &candidate.evidence.content, candidate.symbol_type, true),
                                    }))
                                }).collect::<Vec<_>>(),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let query_dispatch_trace = candidate_pool.as_ref().map(|pool| {
                pool.query_dispatches
                    .iter()
                    .map(|dispatch| {
                        let mut touched_keys = Vec::new();
                        for key in dispatch
                            .verification_eligible_hit_keys
                            .iter()
                            .chain(&dispatch.candidate_keys_added)
                            .chain(&dispatch.candidate_keys_changed)
                            .chain(
                                dispatch
                                    .origins_added
                                    .iter()
                                    .map(|(key, _)| key),
                            )
                        {
                            if !touched_keys.contains(key) {
                                touched_keys.push(key.clone());
                            }
                        }
                        let key_receipt = |key: &super::CandidateKey| json!({
                            "subject": key.subject,
                            "path": key.relative_path,
                            "source_sha256": key.source_sha256,
                            "start": key.start_byte,
                            "end": key.end_byte,
                        });
                        let candidate_receipts = touched_keys
                            .iter()
                            .map(|key| {
                                let acquired = pool.acquired.iter().find(|candidate| {
                                    candidate.key().as_ref() == Some(key)
                                });
                                let deliverable = pool.deliverable.iter().find(|candidate| {
                                    candidate.key().as_ref() == Some(key)
                                });
                                let delivered = result.passages.iter().find(|passage| {
                                    passage.reference.relative_path == key.relative_path
                                        && passage.reference.source_sha256 == key.source_sha256
                                        && passage.reference.start_byte == key.start_byte
                                        && passage.reference.end_byte == key.end_byte
                                });
                                json!({
                                    "key": key_receipt(key),
                                    "verification_eligible_hit": dispatch.verification_eligible_hit_keys.contains(key),
                                    "added_to_checked_pool": dispatch.candidate_keys_added.contains(key),
                                    "roles_direct_or_origin_changed": dispatch.candidate_keys_changed.contains(key),
                                    "checked_pool_witness_groups": acquired.map(candidate_witness_group_receipt).unwrap_or_default(),
                                    "newly_added_witness_groups": if dispatch.candidate_keys_added.contains(key) {
                                        acquired.map(candidate_witness_group_receipt).unwrap_or_default()
                                    } else {
                                        Vec::new()
                                    },
                                    "deliverable_witness_groups": deliverable.map(candidate_witness_group_receipt).unwrap_or_default(),
                                    "delivered_witness_groups": delivered.map(|passage| required_witnesses.iter().filter_map(|(path, markers)| {
                                        (passage.evidence.relative_path == Path::new(path)
                                            && markers.iter().all(|marker| passage.evidence.content.contains(marker)))
                                            .then(|| json!({"path": path, "markers": markers}))
                                    }).collect::<Vec<_>>()).unwrap_or_default(),
                                })
                            })
                            .collect::<Vec<_>>();
                        json!({
                            "id": dispatch.id,
                            "query": dispatch.query,
                            "direct": dispatch.direct,
                            "subject": dispatch.subject,
                            "entry": dispatch.entry,
                            "role": dispatch.role,
                            "hits_returned": dispatch.hits_returned,
                            "verification_eligible_hit_keys": dispatch.verification_eligible_hit_keys.iter().map(key_receipt).collect::<Vec<_>>(),
                            "candidate_keys_added": dispatch.candidate_keys_added.iter().map(key_receipt).collect::<Vec<_>>(),
                            "candidate_keys_changed": dispatch.candidate_keys_changed.iter().map(key_receipt).collect::<Vec<_>>(),
                            "origins_added": dispatch.origins_added.iter().map(|(key, origin)| json!({
                                "candidate": key_receipt(key),
                                "entry": origin.entry,
                                "source_origin": key_receipt(&origin.key),
                                "parent_origin": origin.parent_key.as_ref().map(key_receipt),
                                "cue": origin.cue,
                                "role": origin.role,
                                "authority": origin.authority,
                            })).collect::<Vec<_>>(),
                            "candidate_attribution": candidate_receipts,
                            "evidence_requests": dispatch.evidence_requests,
                            "source_bytes_read": dispatch.source_bytes_read,
                            "cached_source_reuses": dispatch.cached_source_reuses,
                            "elapsed_micros": dispatch.elapsed_micros,
                            "core_route_request_micros": dispatch.core_route_request_micros,
                            "evidence_read_verify_micros": dispatch.evidence_read_verify_micros,
                        })
                    })
                    .collect::<Vec<_>>()
            });
            let query_dispatch_accounting = candidate_pool.as_ref().map(|pool| {
                let query_evidence_requests = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| dispatch.evidence_requests)
                    .sum::<usize>();
                let query_source_bytes_read = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| dispatch.source_bytes_read)
                    .sum::<usize>();
                let query_cached_source_reuses = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| dispatch.cached_source_reuses)
                    .sum::<usize>();
                let query_dispatch_elapsed_micros = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| dispatch.elapsed_micros)
                    .sum::<u128>();
                let core_route_request_micros = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| dispatch.core_route_request_micros)
                    .sum::<u128>();
                let evidence_read_verify_micros = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| dispatch.evidence_read_verify_micros)
                    .sum::<u128>();
                let query_candidate_processing_micros = pool
                    .query_dispatches
                    .iter()
                    .map(|dispatch| {
                        dispatch
                            .elapsed_micros
                            .saturating_sub(dispatch.core_route_request_micros)
                            .saturating_sub(dispatch.evidence_read_verify_micros)
                    })
                    .sum::<u128>();
                json!({
                    "query_count": pool.query_dispatches.len(),
                    "query_evidence_requests": query_evidence_requests,
                    "evidence_requests_outside_queries": result.usage.evidence.requests.saturating_sub(query_evidence_requests),
                    "query_source_bytes_read": query_source_bytes_read,
                    "source_bytes_read_outside_queries": result.usage.evidence.source_bytes_read.saturating_sub(query_source_bytes_read),
                    "query_cached_source_reuses": query_cached_source_reuses,
                    "cached_source_reuses_outside_queries": result.usage.evidence.cached_source_reuses.saturating_sub(query_cached_source_reuses),
                    "query_dispatch_elapsed_micros": query_dispatch_elapsed_micros,
                    "core_route_request_micros": core_route_request_micros,
                    "evidence_read_verify_micros": evidence_read_verify_micros,
                    "query_candidate_processing_micros": query_candidate_processing_micros,
                    "engine_elapsed_micros": result.usage.elapsed_micros,
                    "engine_run_loop_context_residual_micros": u128::from(result.usage.elapsed_micros).saturating_sub(query_dispatch_elapsed_micros),
                })
            });
            let closed_entry_indices = candidate_pool
                .as_ref()
                .map(|pool| {
                    let mut captured_state = super::RequestState::default();
                    captured_state.candidates = pool.deliverable.clone();
                    captured_state.usage.intermediate_bytes = result.usage.intermediate_bytes;
                    let mut indices = super::context::closed_need_entries(
                        &request_for_closure,
                        root,
                        &entries,
                        &captured_state,
                    )
                    .into_iter()
                    .collect::<Vec<_>>();
                    indices.sort_unstable();
                    indices
                })
                .unwrap_or_default();
            let context_only_replay = candidate_pool.as_ref().map(|pool| {
                let replay_state = || {
                    let mut state = super::RequestState::default();
                    state.candidates = pool.acquired.clone();
                    state.observations = result.observations.clone();
                    state.gaps = result.gaps.clone();
                    state.usage = result.usage;
                    state.usage.intermediate_bytes = context_limits
                        .intermediate_bytes
                        .saturating_sub(pool.available_intermediate_bytes);
                    state.stop = Some(result.stop);
                    state.verifications = result.verifications.clone();
                    state
                };
                let selected = super::context::build_result(
                    &request_for_closure,
                    root,
                    &entries,
                    replay_state(),
                );
                let role_only = super::context::build_result_role_only_for_test(
                    &request_for_closure,
                    root,
                    &entries,
                    replay_state(),
                );
                let selected_text = selected.render_text();
                let role_only_text = role_only.render_text();
                let selected_witnesses = witness_receipt(&selected.passages, &selected_text);
                let role_only_witnesses = witness_receipt(&role_only.passages, &role_only_text);
                json!({
                    "input_candidates": pool.acquired.len(),
                    "same_acquired_pool": true,
                    "adaptive_selector": {
                        "all_required_witnesses_delivered": all_witnesses_delivered(&selected_witnesses),
                        "witnesses": selected_witnesses,
                        "status": selected.status,
                        "stop": selected.stop,
                        "passage_count": selected.passages.len(),
                        "passages": selected.passages.iter().map(|passage| json!({
                            "path": passage.evidence.relative_path,
                            "range": [passage.reference.start_byte, passage.reference.end_byte],
                            "role": passage.role,
                            "form": passage.form,
                            "bytes": passage.evidence.content.len(),
                        })).collect::<Vec<_>>(),
                        "retained_bytes": selected.usage.retained_bytes,
                        "rendered_bytes": selected_text.len(),
                        "omitted_support_gaps": selected.gaps.iter().filter(|gap| {
                            gap.reason == crate::api::retrieval::RetrievalGapReason::OmittedSupport
                        }).count(),
                    },
                    "role_only_selector": {
                        "all_required_witnesses_delivered": all_witnesses_delivered(&role_only_witnesses),
                        "witnesses": role_only_witnesses,
                        "status": role_only.status,
                        "stop": role_only.stop,
                        "passage_count": role_only.passages.len(),
                        "passages": role_only.passages.iter().map(|passage| json!({
                            "path": passage.evidence.relative_path,
                            "range": [passage.reference.start_byte, passage.reference.end_byte],
                            "role": passage.role,
                            "form": passage.form,
                            "bytes": passage.evidence.content.len(),
                        })).collect::<Vec<_>>(),
                        "retained_bytes": role_only.usage.retained_bytes,
                        "rendered_bytes": role_only_text.len(),
                        "omitted_support_gaps": role_only.gaps.iter().filter(|gap| {
                            gap.reason == crate::api::retrieval::RetrievalGapReason::OmittedSupport
                        }).count(),
                    },
                })
            });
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
                "required_witnesses": rag_witnesses.clone(),
                "all_required_witnesses_delivered": all_rag_witnesses,
                "candidate_pool_capture_enabled": candidate_pool.is_some(),
                "query_dispatches": query_dispatch_trace,
                "query_dispatch_accounting": query_dispatch_accounting,
                "acquisition_context_snapshot": acquisition_context.as_ref().map(|snapshot| json!({
                    "closed_entries": snapshot.closed_entries,
                    "seen_queries": snapshot.seen_queries,
                    "frontier": snapshot.frontier.iter().map(|(key, cues)| json!({
                        "path": key.relative_path,
                        "start": key.start_byte,
                        "end": key.end_byte,
                        "cues": cues,
                    })).collect::<Vec<_>>(),
                    "acquisition_leads": snapshot.acquisition_leads.iter().map(|(key, cues)| json!({
                        "path": key.relative_path,
                        "start": key.start_byte,
                        "end": key.end_byte,
                        "cues": cues,
                    })).collect::<Vec<_>>(),
                })),
                "need_entries": entries.iter().enumerate().map(|(index, entry)| json!({
                    "index": index,
                    "subject": entry.subject,
                    "role": entry.role,
                    "anchor": entry.anchor,
                    "target": entry.target,
                    "target_origin": entry.target_origin.as_ref().map(|origin| json!({
                        "path": origin.relative_path,
                        "start": origin.start_byte,
                        "end": origin.end_byte,
                    })),
                    "priority": entry.priority,
                })).collect::<Vec<_>>(),
                "closed_entry_indices": closed_entry_indices,
                "candidate_trace": candidate_trace,
                "context_only_replay": context_only_replay,
                "candidate_witness_stages": {
                    "checked_acquired_pool": acquired_candidate_witnesses,
                    "context_selector_input": selector_input_candidate_witnesses,
                    "adaptive_selected": adaptive_selected_candidate_witnesses,
                    "role_only_selected": role_only_selected_candidate_witnesses,
                    "canonical_delivered": rag_witnesses,
                },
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
            "direct_target_probes": target_probes,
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
    for query in [
        "checked_reference",
        "source_sha256",
        "acquire_source",
        "reference_request",
        "inspect_reference",
        "reference_bytes",
        "read_inner",
        "EvidenceReader",
        "RetrievalReference",
    ] {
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
                "range": item.range,
                "content_range": item.content_range,
                "excerpt_range": item.excerpt_range,
                "match_ranges": item.match_ranges,
                "symbol_type": item.metadata.as_ref().and_then(|metadata| match metadata {
                    crate::domain::EntityMetadata::Code(code) => code.symbol_type.map(|kind| format!("{kind:?}")),
                    crate::domain::EntityMetadata::Markdown(_) => None,
                }),
                "outline": item.outline.as_ref().map(|outline| outline.chars().take(600).collect::<String>()),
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
    let vector_probe = engine
        .context(ContextOptions {
            root: Some(root.to_path_buf()),
            routes: vec![ContextRoute {
                mode: ContextRouteMode::Vector,
                query: "Which source checks reauthorize and revalidate an addressable evidence reference on reuse?".into(),
            }],
            limit: Some(8),
            refresh: Some(RefreshPolicy::Off),
            allow_remote: true,
            auto_update: false,
            ..ContextOptions::default()
        })
        .await
        .expect("run a loopback-only deterministic vector diagnostic");
    reference_anchor_diagnostics.push(json!({
        "query": "reference trust need",
        "mode": "vector using only the local deterministic token-hash fixture",
        "hits": vector_probe.items.iter().map(|item| json!({
            "path": item.relative_path,
            "range": item.range,
            "content_range": item.content_range,
            "excerpt_range": item.excerpt_range,
            "match_ranges": item.match_ranges,
            "symbol_type": item.metadata.as_ref().and_then(|metadata| match metadata {
                crate::domain::EntityMetadata::Code(code) => code.symbol_type.map(|kind| format!("{kind:?}")),
                crate::domain::EntityMetadata::Markdown(_) => None,
            }),
            "outline": item.outline.as_ref().map(|outline| outline.chars().take(600).collect::<String>()),
            "has_checked_reference": item.content.contains("checked_reference"),
            "has_path_in_scope": item.content.contains("path_in_scope"),
            "has_source_sha256": item.content.contains("source_sha256"),
            "has_acquire_source": item.content.contains("acquire_source"),
            "has_expected_digest_check": item.content.contains("request.expected_sha256")
                && item.content.contains("source.sha256"),
            "cues": super::expansion_cues(&item.relative_path, &item.content),
        })).collect::<Vec<_>>(),
    }));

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

#[tokio::test]
#[ignore = "release runtime profile on an independent Rust/Markdown workload; run with the isolated native SDK"]
#[allow(clippy::too_many_lines)] // Keep workload identity, stage timing and resource counters in one receipt.
async fn independent_rust_markdown_release_cost_profile() {
    use std::process::Command;
    use std::time::Instant;

    use sha2::{Digest, Sha256};

    use crate::api::context::ContextOptions;
    use crate::api::context::options::{ContextRoute, ContextRouteMode};

    const SNAPSHOT_REVISION: &str = "1cf061cf";
    const SOURCES: &[&str] = &[
        "crates/zg-daemon/src/workspace_runtime/lifecycle.rs",
        "crates/zg-daemon/src/workspace_runtime/tests/lifecycle.rs",
        "CONTRIBUTING.md",
    ];
    const LIFECYCLE_REQUIRED: &[(&str, &[&str])] = &[
        (
            "crates/zg-daemon/src/workspace_runtime/lifecycle.rs",
            &["debt_marker_is_quiet", "MAINTENANCE_QUIET"],
        ),
        (
            "crates/zg-daemon/src/workspace_runtime/lifecycle.rs",
            &["state.active != 0", "idle_ttl", "has_active_root"],
        ),
        (
            "crates/zg-daemon/src/workspace_runtime/tests/lifecycle.rs",
            &["running_and_queued_jobs_survive_idle_expiry_then_retire_without_another_ttl"],
        ),
    ];
    const RELEASE_REQUIRED: &[(&str, &[&str])] = &[
        (
            "CONTRIBUTING.md",
            &["workflow_dispatch", "cuda=true,publish=false"],
        ),
        (
            "CONTRIBUTING.md",
            &[
                "download the exact native npm artifacts",
                "without recompiling native code or repacking",
            ],
        ),
        (
            "CONTRIBUTING.md",
            &["verify tarball SHA256", "fresh prefix"],
        ),
        (
            "CONTRIBUTING.md",
            &["CUDAExecutionProvider", "positive layer offload"],
        ),
    ];
    const CASES: &[(
        &str,
        &str,
        &[NeedRole],
        &[(&str, &[&str])],
        Option<(&str, &str)>,
    )] = &[
        (
            "rust_resident_lifecycle",
            "When can a resident workspace settle deferred maintenance or retire, and what active work blocks each action?",
            &[NeedRole::Qualification, NeedRole::RelatedSupport],
            LIFECYCLE_REQUIRED,
            None,
        ),
        (
            "markdown_release_artifacts",
            "How does the manual release gate reuse exact native artifacts while verifying CPU and GPU behavior before publication?",
            &[NeedRole::RelatedSupport, NeedRole::Qualification],
            RELEASE_REQUIRED,
            Some((
                "CONTRIBUTING.md",
                "Public registry smoke remains a separate post-publication check.",
            )),
        ),
    ];

    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root");
    let temporary = tempfile::tempdir().expect("independent profile source snapshot");
    let root = temporary.path();
    let mut snapshot = Vec::new();
    for relative in SOURCES {
        let output = Command::new("git")
            .arg("-C")
            .arg(&repository)
            .arg("show")
            .arg(format!("{SNAPSHOT_REVISION}:{relative}"))
            .output()
            .expect("read independent source from pinned local commit");
        assert!(
            output.status.success(),
            "source snapshot {SNAPSHOT_REVISION} lacks {relative}"
        );
        let bytes = output.stdout;
        let destination = root.join(relative);
        fs::create_dir_all(destination.parent().expect("source parent"))
            .expect("create independent source directories");
        fs::write(&destination, &bytes).expect("write independent source snapshot");
        snapshot.push(json!({
            "path": relative,
            "bytes": bytes.len(),
            "sha256": hex::encode(Sha256::digest(&bytes)),
        }));
    }
    let snapshot_sha256 = hex::encode(Sha256::digest(
        serde_json::to_vec(&snapshot).expect("encode source snapshot manifest"),
    ));

    let embedding = LocalEmbeddingServer::start().expect("local embedding fixture");
    configure_workspace(root, embedding.address).expect("configure disposable index");
    let engine = ZvecGrep::new();
    let index_started = Instant::now();
    let index = engine
        .index(IndexOptions {
            root: Some(root.to_path_buf()),
            allow_remote: true,
            api_key: Some("local-release-diagnostic-only".into()),
            ..IndexOptions::default()
        })
        .await
        .expect("index the independent local source snapshot");
    let index_elapsed_micros = index_started.elapsed().as_micros();
    assert_eq!(index.files_failed, 0, "all independent sources are indexed");

    let profile_stages = std::env::var_os("ZG_RAG_PROFILE_STAGES").is_some();
    let mut records = Vec::new();
    for (id, original, emphasis, required_witnesses, distractor) in CASES {
        let mut core_samples = Vec::new();
        let mut direct_samples = Vec::new();
        let mut adaptive_samples = Vec::new();
        for _ in 0..3 {
            let need = RetrievalNeed {
                original: (*original).to_owned(),
                anchors: Vec::new(),
                emphasis: emphasis.to_vec(),
            };
            let mut request = request(root, RetrievalAction::Discover { need: need.clone() });
            request.routes = vec![ContextRouteMode::Fts];
            request.allow_remote = false;

            let mut core_options = ContextOptions {
                root: Some(root.to_path_buf()),
                routes: vec![ContextRoute {
                    mode: ContextRouteMode::Fts,
                    query: (*original).to_owned(),
                }],
                limit: Some(8),
                refresh: Some(RefreshPolicy::Off),
                allow_remote: false,
                auto_update: false,
                ..ContextOptions::default()
            };
            core_options.query = None;
            core_options.queries.clear();
            let before = linux_process_measurement();
            let core_started = Instant::now();
            let core = engine
                .context(core_options)
                .await
                .expect("Core FTS baseline on independent workload");
            let core_wall_micros = core_started.elapsed().as_micros();
            let after = linux_process_measurement();
            core_samples.push(json!({
                "wall_micros": core_wall_micros,
                "item_count": core.items.len(),
                "serialized_api_bytes": serde_json::to_vec(&core).expect("serialize Core result").len(),
                "process_delta": linux_process_delta(&before, &after),
            }));

            let before = linux_process_measurement();
            let direct_started = Instant::now();
            let direct = Box::pin(discovery_only_control(&engine, request.clone())).await;
            let direct_wall_micros = direct_started.elapsed().as_micros();
            let after = linux_process_measurement();
            let direct_text = direct.render_text();
            let direct_witnesses = required_witnesses
                .iter()
                .map(|(path, markers)| {
                    let delivered = direct.passages.iter().any(|passage| {
                        passage.evidence.relative_path == Path::new(path)
                            && markers
                                .iter()
                                .all(|marker| passage.evidence.content.contains(marker))
                            && direct_text.contains(&passage.evidence.content)
                    });
                    json!({"path": path, "markers": markers, "delivered": delivered})
                })
                .collect::<Vec<_>>();
            direct_samples.push(json!({
                "wall_micros": direct_wall_micros,
                "status": direct.status,
                "stop": direct.stop,
                "witnesses": direct_witnesses,
                "passages": direct.passages.iter().map(|passage| json!({
                    "path": passage.evidence.relative_path,
                    "role": passage.role,
                    "bytes": passage.evidence.content.len(),
                })).collect::<Vec<_>>(),
                "usage": {
                    "actions": direct.usage.actions,
                    "queries": direct.usage.queries,
                    "evidence_requests": direct.usage.evidence.requests,
                    "source_bytes_read": direct.usage.evidence.source_bytes_read,
                    "cached_source_reuses": direct.usage.evidence.cached_source_reuses,
                    "retained_bytes": direct.usage.retained_bytes,
                    "output_bytes": direct.usage.output_bytes,
                },
                "process_delta": linux_process_delta(&before, &after),
            }));

            let before = linux_process_measurement();
            let adaptive_started = Instant::now();
            let adaptive = Box::pin(engine.retrieve(request.clone()))
                .await
                .expect("adaptive release-runtime workload");
            let adaptive_wall_micros = adaptive_started.elapsed().as_micros();
            let after = linux_process_measurement();
            let render_started = Instant::now();
            let rendered = adaptive.render_text();
            let render_micros = render_started.elapsed().as_micros();
            let adaptive_witnesses = required_witnesses
                .iter()
                .map(|(path, markers)| {
                    let delivered = adaptive.passages.iter().any(|passage| {
                        passage.evidence.relative_path == Path::new(path)
                            && markers
                                .iter()
                                .all(|marker| passage.evidence.content.contains(marker))
                            && rendered.contains(&passage.evidence.content)
                    });
                    json!({"path": path, "markers": markers, "delivered": delivered})
                })
                .collect::<Vec<_>>();
            let distractor_delivered = distractor.map_or(false, |(path, marker)| {
                adaptive.passages.iter().any(|passage| {
                    passage.evidence.relative_path == Path::new(path)
                        && passage.evidence.content.contains(marker)
                        && rendered.contains(&passage.evidence.content)
                })
            });
            let profile = super::context::take_context_stage_timing().map(|timing| {
                let dispatches = timing
                    .dispatches
                    .iter()
                    .enumerate()
                    .map(|(index, dispatch)| {
                        json!({
                            "id": index + 1,
                            "query": dispatch.query,
                            "direct": dispatch.direct,
                            "subject": dispatch.subject,
                            "entry": dispatch.entry,
                            "role": dispatch.role,
                            "hits_returned": dispatch.hits_returned,
                            "verification_eligible_hits": dispatch.verification_eligible_hits,
                            "candidate_keys_added": dispatch.candidate_keys_added,
                            "candidate_keys_changed": dispatch.candidate_keys_changed,
                            "origin_edges": dispatch.origin_edges.iter().map(|origin| json!({
                                "candidate": origin.candidate,
                                "cue_source": origin.cue_source,
                                "parent": origin.parent,
                                "cue": origin.cue,
                                "entry": origin.entry,
                            })).collect::<Vec<_>>(),
                            "evidence_requests": dispatch.evidence_requests,
                            "source_bytes_read": dispatch.source_bytes_read,
                            "cached_source_reuses": dispatch.cached_source_reuses,
                            "elapsed_micros": dispatch.elapsed_micros,
                            "core_route_request_micros": dispatch.core_route_request_micros,
                            "evidence_read_verify_micros": dispatch.evidence_read_verify_micros,
                        })
                    })
                    .collect::<Vec<_>>();
                let dispatch_elapsed = timing
                    .dispatches
                    .iter()
                    .map(|dispatch| dispatch.elapsed_micros)
                    .sum::<u128>();
                let core_route_elapsed = timing
                    .dispatches
                    .iter()
                    .map(|dispatch| dispatch.core_route_request_micros)
                    .sum::<u128>();
                let evidence_elapsed = timing
                    .dispatches
                    .iter()
                    .map(|dispatch| dispatch.evidence_read_verify_micros)
                    .sum::<u128>();
                let evidence_requests = timing
                    .dispatches
                    .iter()
                    .map(|dispatch| dispatch.evidence_requests)
                    .sum::<usize>();
                let candidate_processing_elapsed = timing
                    .dispatches
                    .iter()
                    .map(|dispatch| {
                        dispatch
                            .elapsed_micros
                            .saturating_sub(dispatch.core_route_request_micros)
                            .saturating_sub(dispatch.evidence_read_verify_micros)
                    })
                    .sum::<u128>();
                let engine_elapsed_micros = u128::from(adaptive.usage.elapsed_micros);
                json!({
                    "query_count": timing.dispatches.len(),
                    "query_elapsed_micros": dispatch_elapsed,
                    "core_route_request_micros": core_route_elapsed,
                    "evidence_read_verify_micros": evidence_elapsed,
                    "query_candidate_processing_micros": candidate_processing_elapsed,
                    "engine_elapsed_micros": engine_elapsed_micros,
                    "engine_other_micros": engine_elapsed_micros
                        .saturating_sub(dispatch_elapsed)
                        .saturating_sub(timing.context_build_micros)
                        .saturating_sub(timing.context_refresh_micros),
                    "context_build_micros": timing.context_build_micros,
                    "context_selector_micros": timing.selector_micros,
                    "context_refresh_count": timing.context_refresh_count,
                    "context_refresh_cache_hits": timing.context_refresh_cache_hits,
                    "context_refresh_micros": timing.context_refresh_micros,
                    "context_state_cache_disabled": timing.context_state_cache_disabled,
                    "evidence_requests_outside_queries": adaptive.usage.evidence.requests.saturating_sub(evidence_requests),
                    "dispatches": dispatches,
                })
            });
            adaptive_samples.push(json!({
                "wall_micros": adaptive_wall_micros,
                "render_micros": render_micros,
                "status": adaptive.status,
                "stop": adaptive.stop,
                "witnesses": adaptive_witnesses,
                "delivered_passages": adaptive.passages.iter().map(|passage| json!({
                    "id": passage.id,
                    "path": passage.evidence.relative_path,
                    "start_byte": passage.reference.start_byte,
                    "end_byte": passage.reference.end_byte,
                    "role": format!("{:?}", passage.role),
                    "bytes": passage.evidence.content.len(),
                })).collect::<Vec<_>>(),
                "distractor_delivered": distractor_delivered,
                "passage_count": adaptive.passages.len(),
                "rendered_bytes": rendered.len(),
                "rendered_sha256": hex::encode(Sha256::digest(rendered.as_bytes())),
                "usage": {
                    "actions": adaptive.usage.actions,
                    "queries": adaptive.usage.queries,
                    "evidence_requests": adaptive.usage.evidence.requests,
                    "unique_sources": adaptive.usage.evidence.unique_sources,
                    "source_bytes_read": adaptive.usage.evidence.source_bytes_read,
                    "cached_source_reuses": adaptive.usage.evidence.cached_source_reuses,
                    "intermediate_bytes": adaptive.usage.intermediate_bytes,
                    "retained_bytes": adaptive.usage.retained_bytes,
                    "output_bytes": adaptive.usage.output_bytes,
                    "elapsed_micros": adaptive.usage.elapsed_micros,
                },
                "stage_profile": profile,
                "process_delta": linux_process_delta(&before, &after),
            }));
        }
        records.push(json!({
            "id": id,
            "need": original,
            "repetitions": 3,
            "core_samples": core_samples,
            "direct_samples": direct_samples,
            "adaptive_samples": adaptive_samples,
        }));
    }
    println!(
        "ZG_RAG_RELEASE_COST_PROFILE={}",
        json!({
            "snapshot_revision": SNAPSHOT_REVISION,
            "source_snapshot_sha256": snapshot_sha256,
            "snapshot": snapshot,
            "stage_timing_enabled": profile_stages,
            "index_elapsed_micros": index_elapsed_micros,
            "files_scanned": index.files_scanned,
            "files_added": index.files_added,
            "process_high_water_after_index_and_queries": linux_process_measurement(),
            "cases": records,
        })
    );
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
