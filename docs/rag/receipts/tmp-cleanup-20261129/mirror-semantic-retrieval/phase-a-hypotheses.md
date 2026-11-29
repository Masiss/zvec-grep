# Phase A — Ground truth and falsifiable hypotheses

Date: 2026-11-23. This memo is read-only research planning; no source, index, API, default, benchmark, or production changes have been made. The semantic FTS query failed on the workspace's persisted index, so source discovery below uses bounded `git show`/`git grep` and sanitized reports; the index was not repaired or rebuilt.

## Repository and runtime reality

- Active worktree: `/home/masis/src/zvec-grep`, branch `work/source-discovery-autonomous-20261122`, HEAD `663566546f03768b9b021c65eb3accc4aa0720a1`. Pre-existing dirty/untracked state was recorded and remains untouched.
- Maintained Rust line: `work/zg-recovered` at `d9a9b1abad0711a3e77d0ec031ff44b771ea3d01`, 136 commits ahead of `upstream/main` (`e1f93d257800f8626eb877eaf45573518076ab65`); it descends directly from that upstream commit. R4 is a descendant 83 commits ahead of maintained (`work/r4-evidence-representation-20261119`, HEAD now `e7d0a89c27e199489ea4ad786c619211bad5ac2d`; latest code-bearing checkpoint before a docs-only handoff commit was `efbbd093337226e9ca5805d1e4deffe3dfd9b335`). No ancestry changes were made.
- Root workspace index is v2, storage generation `6e3c3a4d-4690-4868-8f9e-1023bbb7577c`, manifest SHA-256 `0539af2c0e55b2a1515a466537bdcaecd509466e3ddddf4f0af560aa1ff32e47`, model `local/potion-code-16m-v2`. Current FTS open fails on `fts.3.rocksdb`. Do not use it as quality evidence.
- R4 v3 public corpus index is recorded in the R4 handoff as manifest SHA-256 `f6f9695a9a4cf2f42ffbd36d13eed5110fe1c61a99be18508e8b7ee77ec05917`, generation `cea13512-733a-4c9f-96a7-5e131b57d1dc`, Potion Code 16M v2, 256-D CPU. Its integrity is not qualified; v2 verifier returns incomplete for v3, and 822 source versus 818 indexed files is unresolved. It remains untouched.
- Installed TS CLI `/home/masis/.local/bin/zg` is 0.0.1. Cached Rust CLI is 0.3.0-rc.2, SHA-256 `bd6fd1cf40fe592156461b1ede48174d61e6c880cddfce1809a37d3c979b3e1f`, mtime 2026-11-18; cached `r4-adapter` SHA-256 `bdd6f6207e35757a0f6cec5797ca5d6b72739fea59257cc9c41b8e9535f810fd`. Neither binary has verified source/build commit provenance. Cached native libraries were hashed separately, but are not provenance proof. A later experiment must build from pinned source or treat this identity gap as a hard limitation.
- Public local source snapshots are available as GitHub-style commit-addressed tarballs under `/home/masis/.cache/zvec-grep/e3-01/corpus-src`: ANTLR `2ac185af855ff39b4b8c41854b756767099c356f` (archive SHA `05d8404b6f732b55d4beaf0d95b4eb1761d29be672a1da030c553f105b8d9d66`), Dapper `eb47546a408bbf6c178bda4f04dc205bc51ffbfe` (SHA `2bec491ea26ac33dfa1c8f3f3b928b7f0c50c152066c2947a2432985aa81a7c4`), Newtonsoft.Json `0a2e291c0d9c0c7675d445703e51750363a549ef` (SHA `d88190702cc9b27c51dd1075b2773479f5f91e8256e73579beaa6cedf659a388`). These are candidate public corpora only; no old index or prior task outputs will be reused. The source archives expose exact commit IDs in their root names; Phase C must freeze extracted-tree hashes and repo provenance.

## Existing source path (maintained Rust HEAD `d9a9b1a`)

- `rust/crates/zg-engine/src/extraction/code.rs`: Tree-sitter walks code nodes and emits semantic entities; default code fragment limit is 3,600 UTF-16 units with 540-unit overlap. Unsupported/failed parse routes fall back to plain-text chunks. C# has a gap-entity path.
- `rust/crates/zg-engine/src/extraction/service.rs`: vector text already prefixes a fragment with metadata: symbol type/name, scope for non-C#, signature, documentation, then fragment content. Metadata is budgeted inside the fragment limit. Therefore “embeddings lack all code context” is false; any context hypothesis must name the missing context specifically.
- `rust/crates/zg-engine/src/pipelines/indexing/pipeline.rs`: prepares separate FTS text and vector content from each entity fragment. `rust/crates/zg-engine/src/pipelines/indexed_search/pipeline.rs`: embeds each vector route query, performs adaptive FTS/vector recall (initial depth 200, max depth 2,000, target at least 50 or 5× requested limit), merges candidates with RRF, loads candidate entities/fragments, then applies ranking.
- `rust/crates/zg-engine/src/pipelines/indexed_search/ranking/README.md` and `ranking/mod.rs`: ranking uses normalized RRF plus symbol/definition/path bonuses, path-role factors, file support, and greedy same-file decay; this is already substantial heuristic ranking. `indexed_search/context.rs` then performs query-group coverage plus global context selection. Any ranking change must prove it is the bottleneck, not add another heuristic by default.
- Relative to `upstream/main`, the maintained fork changes indexing/entity/fragments materially, while the main indexed-search pipeline and ranking are mostly inherited. Do not claim the current retrieval design is wholly fork-specific or reimplement upstream behavior.
- R1 verified source evidence remains an existing separate capability. R2 C# facts and R3 SQL facts are opt-in; not part of semantic retrieval changes. Existing NO-GOs: C# Tree-Sitter caller resolution (the one public frozen repo showed it far behind Roslyn), capped-rg evidence packing, and attempts to infer query failure from a corrupt index. Do not revive these designs or import their metrics as evidence for this goal.

## Historical measurements: diagnostic only

Prior R4 indexed-search reports are inconclusive because the v3 index lacks compatible integrity qualification, source/index counts differ, and binary provenance is open. Their metrics will not be used as validation or tuning evidence here. No D01/D06/D12 source, gold, question, or result artifacts are opened or reused. Existing canonical docs also record NO-GO dispositions for the capped-rg pack and the C# resolver; neither is revived.

The existing public partial-identifier probe found its selected declarations 5/5 with both native `rg` and managed `zg --rg`, with a negative control at 0 source matches. That is a small literal-search task set, not a semantic-behavior baseline. The reset decision does not reject semantic retrieval in general.

## Three distinct hypotheses

### H1 — Candidate acquisition lacks complementary query views (alternative)

- Evidence for: one user vector query creates one embedding per route; caller may supply multiple query groups and the system fuses candidates by RRF. Natural-language behavior wording may not surface the concept tokens/code idioms represented in the implementation.
- Evidence against: adaptive recall already grows deeply (200–2,000), and no qualified experiment shows that a target fragment is absent from raw pools. A multi-query request is not an isolated acquisition intervention: joined query features, RRF normalization, adaptive stopping, and query-group coverage can all change at once. Existing R4 evidence is not qualified.
- Minimal falsification: on a freshly built public scratch index and frozen held-out tasks, log per-route fragment IDs/ranks before fusion for a single query and a preregistered same-model multi-view plan; compare route-union reachability separately from fused top-10/24-KiB delivery. If the target is already acquired on the single route, H1 is not the cause; if diversified views do not expand the raw union, reject H1.
- Expected measurable gain (proposal for Sol to challenge): at least 2 more of 10 validation tasks gain a target-useful span in top-10/24 KiB than the strongest single-query indexed route, while not falling below the strong native-rg baseline and with median warm latency no more than 2×. No pass threshold is frozen yet.
- Cost/risk: additional query embedding/search work and larger noisy union; can also change rank and context behavior. Reuse the existing query-plan capability; do not change API/defaults.
- Simpler comparator: strong native `rg`; if it reaches targets at lower latency/context cost, stop semantic changes.

### H2 — A language-specific source-context omission reduces code retrieval (deferred)

- Evidence for: C# `CodeMetadata.scope` is intentionally excluded from both `vector_metadata_text` and `lexical_text`, while it is included for other languages. A maintained commit and promotion-qualification docs describe scope-prefix crowding as the reason. This is a deliberate tradeoff, not an accidental missing field.
- Evidence against: restoring scope has a known crowding risk; symbol name/signature/documentation remain in vector payload; no public task proves scope omission caused an actual missed target. Generic parent-context addition for non-C# can be a no-op because scope is already represented.
- Minimal falsification: only if untouched public C# validation misses cluster around qualified/namespace-sensitive behavior, compare one scratch-only C# scope-on/off ablation with identical chunks, model, source, and query; report scope tokens, truncation, target reachability and noise. Do not restore scope globally without a measured net gain.
- Expected gain: not set until a public failure implicates C# scope; must improve untouched target-span usefulness without reviving the documented crowding regression.
- Cost/risk: increased FTS/vector prefix crowding and index bytes. Simpler comparator: leave this deliberate exclusion and use `rg`/current symbol metadata.

### H3 — Entity-level recall delivers only the first matched fragment (primary candidate)

- Evidence for: `candidate_to_hit` can retain multiple route/fragment hits for one entity. It orders them by per-route rank, then FTS before vector, route ID, and fragment ID; `context_item_target` then chooses `hit.evidence.first()` and returns only that fragment's content/range. This creates a precise gap between entity/file reachability and the source span delivered to the agent. With multi-route queries, the first FTS fragment may win a tie over a semantically more useful vector fragment. This is a code-path fact, not yet proof that it caused a real task miss.
- Evidence against: first evidence may already be the best available fragment; no qualified public task shows that the gold-useful fragment is present in the candidate's evidence list but discarded. If route retrieval never acquires the target fragment, this selector cannot help.
- Minimal falsification: on a fresh public scratch index and blind tasks, record for each entity all acquired fragment IDs, route IDs/ranks and source ranges immediately before `context_item_target`, then compare those with delivered `excerpt_range` and the hidden useful-span gold. H3 is supported only when a useful target fragment is in the acquired list but not delivered; if not, reject H3 and pivot to H1.
- Proposed smallest correction if reproduced: choose/retain a query-relevant fragment by explicit per-fragment fused support, or return multiple bounded fragments only within the existing context budget; do not change entity ranking, embedding, API, or default. Sol must challenge whether either correction is simpler and whether the current rank order already provides this.
- Expected gain (proposal): at least 2/10 validation tasks recover a useful span already present in the raw evidence list; no added model/index bytes, context remains within 24 KiB, and no more than one task regresses.
- Cost/risk: changing evidence selection can expose irrelevant adjacent code, duplicate source, or lose route provenance. A raw-fragment diagnostic is required before any fix.
- Simpler comparator: native `rg` full-source output and existing search with `limit` raised only for the diagnostic, not a production ranking change.

## Proposed sequence, subject to mandatory Sol challenge

1. Primary diagnostic: H3's acquired-fragment versus delivered-fragment seam; no code change until a public task reproduces a useful fragment being dropped.
2. H1 is the pivot if useful targets are absent from the raw fragment union; isolate route unions before testing end-to-end multi-view ranking/context effects.
3. H2 stays deferred because C# scope omission is deliberate and has documented crowding trade-offs; test only if public errors specifically implicate it.
4. After Sol approval, Phase C will freeze 10 semantic behavior tasks on at least two of ANTLR/Dapper/Newtonsoft, plus separate diagnostics; assign gold custody to a fresh context and return only question text to implementation. If the host cannot maintain that context boundary or exact receipts, label the run exploratory and withhold `SEMANTIC_VALUE_DEMONSTRATED`.
5. Build new scratch indexes only under `.tmp`; record each source archive/commit, extracted tree manifest, engine source commit, binary/native/model hashes, generation, and commands. Freeze strong native-rg term strategy, vector/FTS/hybrid plans, top-10/24-KiB budget, latency/RSS/index-overhead thresholds before implementation. Keep an untouched final subset if any validation tasks are used during iteration.

R0/R1 documents keep the original retrieval benchmark frozen and R1 evidence separate from search quality. R2 C# facts and R3 SQL facts are opt-in, unrelated implementation tracks. The bounded doc search found no R5/R6 semantic-retrieval handoff in the maintained/R4 line; no R5/R6 work is inferred or started.

## Phase B disposition

Sol GPT-6.1 High first returned `REVISE_HYPOTHESIS`, identifying confounds in H1, a concrete H3 delivery seam, and the deliberate C# scope-crowding trade-off. After the substantive revision recorded in `phase-b-review-1.md`, the final challenge verdict is **`APPROVE_EXPERIMENT`** for the bounded H3 public scratch experiment described in `phase-b-review-2.md` only. This does not authorize a maintained behavior change or a claim of improvement.

Before any source edit—including the observation seam—Phase C must freeze the 10 public tasks, custody, source revisions, strong native-rg strategy, scoring/adjudication, budgets, resource ceilings and replay protocol. If the two public acquired-but-dropped development cases do not reproduce, stop H3 and pivot once to H1. No implementation/build/index work has started.

