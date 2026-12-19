# D2 — Capability survival matrix

Every row was checked against the source tree and, where possible, against a
measured pass. "Function exists" is not treated as "capability works": the
evidence column states the observed behavior.

Classifications: `PRESERVED_AND_ACTIVE`, `PRESERVED_BUT_CHANGED`,
`PRESENT_BUT_BYPASSED`, `PARTIALLY_LOST`, `REMOVED`,
`REPLACED_WITH_EQUIVALENT`, `REPLACED_WITH_REGRESSION`, `NEVER_MERGED`,
`INTENTIONALLY_REVERTED`, `SUPERSEDED_BY_BETTER_IMPLEMENTATION`, `UNRESOLVED`.

## A. Scanner, diff and freshness

| Capability | Original implementation | Pre-merge state | Post-merge / current state | Status | Evidence |
|---|---|---|---|---|---|
| Snapshot-based incremental diff | recovery line; `pipeline::plan_pass` | works | works | PRESERVED_AND_ACTIVE | no-op over 16,848 files: `index_scan` 5.4 s, `index_diff` 0.036 s; one-file edit reports `1 modified, 16,847 unchanged` |
| Read-only no-op preflight + publication skip | `6536b00f`/`6aa73858`/`ca04bb0e` (re-landed from `42407a0e`… on `work/noop-fastpath-20261110`) | present | present | PRESERVED_AND_ACTIVE | no-op pass: `index_optimize = 9 µs`, debt-free, no write; first-parent commits are in `main` |
| Conservative clean-scan cache (content + metadata seals, Unix, bounded) | `f022b87d` ≡ `11ce93bf` (patch-id identical) | present | present | PRESERVED_AND_ACTIVE | module `pipelines/indexing/clean_scan.rs`; not exercised by the Ricons runs because the index is newer than the cache |
| Persisted skipped content (`Skipped{reason}`) | merge port `f4fded2e` | **absent** (only `Failed`) | present | PRESERVED_AND_ACTIVE (new value) | repeated no-op reports `10 empty, 20 unsupported` and stays at `16,848 unchanged`; without it the same files re-read and re-fail every pass |
| Binary content becomes a skip, not a failure | `99be2e18` | absent | present | PRESERVED_AND_ACTIVE (new value) | `DecodeFailure::{Binary,MalformedBom}`; `skipped binary` counter |
| Unusable stored index rebuild probe | `ed973f6f` | absent | present | PRESERVED_AND_ACTIVE (new value) | `stored_index_unusable` + `is_unusable_index`; integration test `index_corruption_recovery.rs` |
| Table verification before trusting an index | `ed973f6f` + `481721d2` | absent | present | PRESERVED_BUT_COSTLY | `stored_index_unusable` → `verify_storage` opens every native fragment collection on every pass; no-op RSS 148 MB → 374 MB and wall +0.6 s on 16,848 files; the native open is ~209 MB of that (ablation, D3 §5b) |
| Rename/delete handling | recovery line | present | present | PRESERVED_AND_ACTIVE | `index_delete_stale`; status counters |
| Watcher access-event filtering | `#396` `cd956ce3` | absent | present | PRESERVED_AND_ACTIVE (new value) | `zg-host-native/src/watcher.rs` |
| Watcher drain before index returns | `#456` `5d8ae93d` | absent | present | PRESERVED_AND_ACTIVE (new value) | `workspace_runtime` + `#456` liveness matrix in `ENGINE-PERF-20261202.md` |
| Status inspection serialization | `#451` `dc7ca336` | absent | present | **PRESERVED_BUT_COSTLY** | fixes a race but costs ~8× on a 32-request burst (0.70 s → 5.5 s, `ENGINE-PERF-20261202.md` §4); coalescing not implemented |

## B. Extraction and fragmentation

| Capability | Original implementation | Pre-merge state | Post-merge / current state | Status | Evidence |
|---|---|---|---|---|---|
| Structural C# extraction (declarations, facts) | `986ab51e`, `e9a98243`, `894b71ee` | present | present | PRESERVED_AND_ACTIVE | 641,709 entities from 16,848 Ricons files (38/file); one 27 KB C# file yields 561 entities in a pass |
| SQL facts (definitions + `ExecuteSqlCommand`/`SqlQuery`) | `sql_facts.rs` | present | present | PRESERVED_AND_ACTIVE | module present; no behavior change in merge diff |
| Multi-term FTS correction, C# scope crowding | `894b71ee` | present | present | PRESERVED_AND_ACTIVE | commit in `main`; `fts_query` test |
| Exact-symbol lookup | `path_lookup` + exact-symbol fields | present | present | PRESERVED_AND_ACTIVE | `--symbol` path; `csharp_symbols` integration test |
| Entity reconciliation / graph | `IndexStore` graph tables | present | present | PRESENT_BUT_BYPASSED | graph storage is disabled in index passes (`graph_enabled`), extractors produce no graph; structural graph POC not promoted |
| Fragment cardinality | `prepare_fragments` | 732,907 / 16,848 files (43/file) | same | PRESERVED_AND_CHANGED (no merge effect) | cold profile |
| Uppercase language suffixes (`.CS`) | catalog case rules | `.CS` unsupported | `.CS` unsupported | UNRESOLVED (long-standing) | measured: `Upper.CS` reported `Unsupported` while `lower.cs` indexes; the Ricons copy contains 73 `.CS` files and at least three selected Esign files (`WardMany.CS`, `WardOne.CS`, `CATEGORY.CS`) are reported `Unsupported`. Deliberate per `canonical_names_and_extension_aliases_have_separate_case_rules`, but it is a coverage gap |

## C. Embedding engine

| Capability | Original implementation | Pre-merge state | Post-merge / current state | Status | Evidence |
|---|---|---|---|---|---|
| Same-pass dedup of identical inputs | `0b1c6674` line | present | present | PRESERVED_AND_ACTIVE | Ricons cold: 732,907 requests → 547,508 unique (25.3 %), 40,807 cross-file duplicates; ws2 cold: 81,120 → 63,304 |
| Cross-pass content-addressed reuse | `0b1c6674`, `e93b5dba`, `d1e98b75`, `57447047` | present | present | PRESERVED_AND_ACTIVE | line-shift edit on a clean index: **566 of 567 fragments reused**, 1 embedding computed, `manifest_hit=1`, vector fetch 135 ms |
| Reuse identity guards (model/backend/device/artifact) | `57447047`, `d1e98b75` | present | present | PRESERVED_AND_ACTIVE | reusing the profiling index with a differently-built binary yields `manifest_miss` and zero reuse — fail-closed by design, not a loss |
| FP16 persisted vectors | `11ea06e2` + `zg-zvec-fp16` | present | present | PRESERVED_AND_ACTIVE | vector column written as `VectorFp16`; round-trip test |
| Reconciliation sidecars + compaction | M2 sidecars, `4ec2b73e` | present | present | PRESERVED_AND_ACTIVE | `ZGM2` compact encoding in `storage/manifest.rs` |
| Readback binding of manifests to stored vectors | `d1e98b75` | present | present | PRESERVED_AND_ACTIVE | `bind_manifest_to_stored_vectors`; measured readback 45 ms for 566 vectors |
| E8 Vulkan/Metal/CUDA embedding acceleration | `b565472e`, E8-P2 `58582d2` | present | present | PRESERVED_BUT_GATED | query-only; accelerator indexes are rebuild-only for writes (documented contract) |
| ASCII WordPiece / `encode_batch` tokenizer optimization | uncommitted in `zvec-grep-pipeline-profile-20261204` | not present | not present | **RESTORED** | branch `feat/ascii-wordpiece-20261205` (`24234c9c`); 151,982 real lines, 99.7 % fast path, 0 mismatches (D6 App. A) |
| Model2Vec "no truncation" tokenizer behavior | `work/upstream-audit-qualified-20261202` | not present | not present | INTENTIONALLY_DEFERRED | `abdbb1d4` reverts it pending index qualification; `main` never had it |
| Embedding concurrency / worker limits | `05faa164`, `#329`, config | present | present | PRESERVED_AND_ACTIVE | `--embedding-concurrency`, per-backend limits |
| cgroup-aware native pool sizing (memory limit + thread count) | `2e7d0f90` (off `main`) | absent | **absent from `main`** | NEVER_MERGED | commit exists only on `work/hold-unrequested-rag-20261203`; `zvec_resources.rs` |

## D. Storage and commit

| Capability | Original implementation | Pre-merge state | Post-merge / current state | Status | Evidence |
|---|---|---|---|---|---|
| Lazy collection opening for reads | `63e6b2d2` | present | present | PRESERVED_AND_ACTIVE | `ensure_collection`; test `read_write_session_opens_entity_and_fragment_collections_lazily` |
| Skip native flush for a session that wrote nothing | `63e6b2d2` | present | present | PRESERVED_AND_ACTIVE | `close()` gate on `writes == 0 && dirty == 0 && !needs_optimize`; no-op pass leaves collections byte-identical |
| Typed scalar projections instead of JSON tree (G2) | `26df0035` | **not merged** | absent | NEVER_MERGED | `storage/path.rs` still builds projections from `serde_json::Value` |
| Ownership/vector fetch projects only needed columns (G3) | `c7e21c1d` | **not merged** | absent | NEVER_MERGED | no `fetch_file_ids`; `fetch_with_options(..., None, ...)` fetches full docs |
| Manifest hash index + vector move (G4) | `e97f4e12` | **not merged** | absent | NEVER_MERGED | `reuse_existing_vectors` still scans the manifest per fragment |
| Copy-free embedding input (G1) | `05cf15a7` | **not merged** | absent | NEVER_MERGED | `vector_content_for_fragment` clones `Content` and `format!`s the prefix |
| Streaming fingerprints (G5) | `10968cac` | rejected | absent | INTENTIONALLY_REVERTED | slower (1.38→2.10 µs JSON, 1.30→2.32 µs FP16) |
| Per-file commit with readback + manifest readback + publish | recovery line | present | present | PRESERVED_AND_ACTIVE | Ricons cold: native write 284 s, readback 97 s, manifest readback 97 s, publish 101 s |
| Selective dirty tracking (`DIRTY_*` mask) | `ff4f4ac9` | present | present | **PRESENT_BUT_BYPASSED** | `replace_file` sets `DIRTY_ALL` (all four tables really change); the mask only helps deletion/fragment-only paths |
| Native WAL recovery on read-only open | `#409` `0cede526`, `ce7f3abc` | absent (0.8.0) | present (0.8.1) | PRESERVED_AND_ACTIVE (new value) | `recover_wal` + `WAL_RECOVERY_REQUIRED`; 3 WAL tests in `read_session/tests/wal_recovery.rs` |
| Staged build / atomic publication / crash recovery | recovery line | present | present | PRESERVED_AND_ACTIVE | `prepare_build`/`publish_build_with`; no-op↔recovery test in E8-P2 matrix |
| Workspace + storage locking | recovery line | present | present | PRESERVED_AND_ACTIVE | `prepare_storage`, write-intent lock, lease |

## E. Native maintenance (the symptom area)

| Capability | Original implementation | Pre-merge state | Post-merge / current state | Status | Evidence |
|---|---|---|---|---|---|
| Full-collection `Collection::optimize()` at the end of every writing pass | `ff4f4ac9` (2026-10-31) | present | present | PRESERVED_AND_ACTIVE (root cause) | Ricons one-file edit: optimize 33.5–50.9 s, fragments 30.4–47.9 s; FS output 5.9 M blocks ≈ 3.0 GB for a 2.72 GB index |
| `needs_optimize = true`, `dirty = DIRTY_ALL` on every file write | `ff4f4ac9` | present | present | PRESERVED_AND_ACTIVE | `storage/store/mod.rs` `replace_file`; identical at `b463708e` and `e783d594` |
| Parallel scalar-collection optimize | `00b19fa1` | present | present | PRESERVED_AND_ACTIVE | `optimize_dirty` scoped threads |
| Fragment optimize outside the state lock | recovery line | present | present | PRESERVED_AND_ACTIVE | `finalize_writes_detailed` |
| M3-B fragment/scalar overlap | `5ac1b016` | reverted | absent | INTENTIONALLY_REVERTED | `0981a782` – raised concurrent-reader latency |
| **Bounded/deferred maintenance with durable debt** | E1 `cc567c47`…`47cb38b4` | **experimental, not merged** | absent on `main`; ported on `recovery/e1-bounded-20261204` | **NEVER_MERGED** | explicitly excluded at E8-P2; ported, re-assessed and hardened in D3 §3b/§4 |
| Selective per-collection optimize policy | E1 `scalar-deferred:K` | experimental | absent | NEVER_MERGED | same branch; no wall gain in E1's own measurement |
| Maintenance trigger without a write | E1 `ZVEC_GREP_MAINTENANCE_FORCE` (harness) | experimental | absent | NEVER_MERGED | no CLI entry point exists on `main` |
| HNSW construction parameters | `M=50`, `efConstruction=500` | present | present | PRESERVED_AND_ACTIVE | `fragments/mod.rs`; HNSW FP32 trial closed by owner |

## F. Retrieval, correctness and public behavior

| Capability | Original implementation | Pre-merge state | Post-merge / current state | Status | Evidence |
|---|---|---|---|---|---|
| FTS / vector / hybrid route contracts | `7013a471`, E6 | present | present | PRESERVED_AND_ACTIVE | 4-query parity check: FTS and vector top-10 file sets identical between deferred and optimized states (D3 §6) |
| Reads while maintenance is deferred | E1 test claim | n/a | proven on the port | PRESERVED_AND_ACTIVE (candidate only) | query on a deferred Ricons index returned the edited file's symbols; unit test asserts FTS results |
| Query behavior after merge | recovery line | present | present | PRESERVED_AND_ACTIVE | `main`-vs-upstream AACR run: hybrid/FTS/vector all answered; local hybrid below upstream (0.461 vs 0.628 File Recall@10) — mixed, AI-labeled |
| Ranking quality | local weights | unchanged by merge | unchanged | PRESERVED_BUT_NOT_BETTER | AACR diagnostic says current upstream is stronger on 5 of 6 semantic comparisons |
| Index format compatibility (v3) | recovery line | v3 | v3 | PRESERVED_AND_ACTIVE | 0.8.0-built index opens under 0.8.1 binary in this audit (arms ran against the same tree) |
| Cancellation / concurrent search+index | recovery line | present | present | PRESERVED_AND_ACTIVE | cancellation tokens, locks; not re-measured here |
| Correctness test suite | — | passing | passing at merge | PRESERVED_AND_ACTIVE | merge verification: workspace suite pass (789 engine tests); this audit re-ran 54 storage-store tests on the candidate |

## G. Gap register — origin, feasibility, action

Rows that are not `PRESERVED_AND_ACTIVE`, with the fields the compact tables
compress. Qualification is the evidence that existed when the work was made.

| Capability | Original implementation + qualification | Regression origin | Recovery feasibility | Recommended action |
|---|---|---|---|---|
| E1 bounded/deferred maintenance | `cc567c47`…`47cb38b4`; E1 results doc `6012ef4` (300-file dense corpus, NO-GO against a 50 % wall gate; write amplification −62 % at K=4; crash/reopen/concurrency tests) | never merged; explicitly excluded at E8-P2 | **high** — one engine commit on `main`, 54 tests green, measured on a 2.72 GB index | **RESTORE** (`recovery/e1-bounded-20261204`) |
| G1 copy-free embedding input | `05cf15a7`; microbench −31 % (0.80→0.55 µs/call), byte-equality oracle | never merged (foundation branch) | high mechanically, low yield | archive; revisit only if profiled |
| G2 typed scalar projections | `26df0035`; microbench −27 % (0.26→0.21 µs), persisted-bytes regression test | never merged | high, low yield | archive |
| G3 narrow ownership/vector fetch | `c7e21c1d`; microbench −30…−32 % (≈103→70 µs per call), native projection tests | never merged | medium: storage API changed since (WAL, lazy open) | archive; revisit with a commit-path profile |
| G4 manifest hash index + vector move | `e97f4e12`; 200-entry lookup 47.4→9.7 µs; equivalence over unsorted manifests | never merged | medium: `reuse_existing_vectors` changed with E2 hardening | archive; the current 135 ms fetch for 566 vectors is not a bottleneck |
| G5 streaming fingerprints | `10968cac` | rejected by its own benchmark (slower) | n/a | keep archived |
| cgroup-aware native pool config | `2e7d0f90` (cgroup v2 walk, memory/thread budget, 348 lines + tests) | committed on `main`, removed by the 2026-12-03 reset | **high** — independent commit | **RESTORE** after E1 |
| ASCII WordPiece / `encode_batch` | uncommitted in the profiling worktree | never committed | medium: needs clean-index qualification | preserve patch, then qualify |
| Model2Vec tokenizer truncation change | `work/upstream-audit-qualified-20261202` | intentionally deferred (`abdbb1d4`) | blocked on embedding identity | keep deferred |
| Per-pass native fragment verification | `ed973f6f` (call) + pre-existing `verify_storage` (open) | introduced by the merge | **high** — keep the function, gate it by a trust record + cadence | **RESCUED** on `fix/verify-trust-20261205` (D6 App. B) |
| `#451` status serialization burst cost | `dc7ca336` | upstream fix, 8× burst latency | high — single-flight coalescing is designed | **FIX** |
| Selective dirty mask | `ff4f4ac9` | bypassed: every replace touches all tables | not a lever | leave as is |
| Graph extraction | graph tables present, extractors silent | bypassed by design | needs product + schema work | product decision |
| Uppercase `.CS` coverage | catalog case rules | long-standing (not a merge effect) | trivial | optional alias if owner accepts semantics |
| Deferred-state read parity | E1 tests; this audit 4-query parity | n/a (candidate) | needs labelled set | qualify with gold before defaulting |

## H. Summary counts

57 capability rows:

| Status | Count |
|---|---:|
| PRESERVED_AND_ACTIVE | 36 |
| PRESERVED_BUT_CHANGED / GATED / COSTLY / NOT_BETTER | 5 |
| PRESERVED_AND_ACTIVE (candidate only) | 1 |
| PRESENT_BUT_BYPASSED | 2 |
| NEVER_MERGED | 9 |
| INTENTIONALLY_REVERTED or DEFERRED | 3 |
| UNRESOLVED (defect) | 1 |

No row is classified `REMOVED`, `PARTIALLY_LOST` or `REPLACED_WITH_REGRESSION`
for the 2026-12-03 merge: source comparison and measurements agree that the merge
did not delete a working capability. The gaps are work that was never on `main`
(E1 deferral, G1–G4, cgroup config, tokenizer) plus one long-standing coverage
defect (`.CS`) and one merge-introduced cost (per-pass native fragment
verification, D3 §5b).
