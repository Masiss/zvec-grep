# Initial measurement freeze — 2026-12-23

This freeze precedes any substantive implementation in this campaign. It is a short diagnostic sequence to identify the dominant pipeline from current evidence; it does not authorize Round24 or a contract change.

## Workload and baseline identity

- Source: `5f45a5364b935eaeefbe29175888e0b44f530fb6`, clean at freeze.
- Query index: existing `/home/masis/itc/Ricons/.zvec-grep`, no clone/copy/rebuild. Manifest SHA-256 `ff4b572cd5e1af1469ce07810642cf4e2f6f66c5a5c2ff3f3ac07ef171ef2387`. Historical manifest/data identity is the Round4 workload; current manifest is byte-identical. Source corpus reported historically as 13,911 files / 287,823 entities.
- Query: `pdf export controller`; refresh OFF, indexing skipped, same model cache and read-session-cache mode recorded in receipt. Expected positive 10-hit first response based on prior receipt (compare hash; investigate any mismatch).
- Native library: exact Round21 experiment SDK SHA `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`, not the stale `dist/native` and not assumed production-qualified. Its synthetic HNSW read-only test passed on the exact binary/SDK. For this diagnostic, record a read-only inventory of the existing canonical index before/after (relevant file stable metadata and hashes, with atime recorded separately; no content copy/archive); abort on any stable metadata/content change or open lock handle.
- First run is trace-only diagnostic, 4 seconds maximum, no performance claim. Preserve raw query trace only if bounded; it must not contain source text. Do not compare trace-on latency to an uninstrumented run. Host/process/PSI/affinity snapshot immediately before and after.

## What to attribute

Capture the ordinary stage timings plus counts at raw recall, unique/fused candidates, loaded rows, ranked outputs; deduplicated entity/file/fragment counts if exposed; number of storage components opened; and first vs subsequent query behavior. Query result parity is required. Do not set refresh ON. Do not clear page cache. Do not treat a trace-on run as a cold-cache or production-scale performance result.

If the diagnostic trace or runner adds a material hot-path overhead, document that separately and quantify before considering a fix; do not shift to it merely because it is easy to change.

## Secondary synthetic maintenance workload

Only if query characterization is blocked or its large load stage is not current dominant: create at most one disposable baseline index under `.tmp/` with four source files and 512 entities; measure a new-file add and a matched one-file modification changing exactly one same-length token in a 401-entity file. Record exact source/entity/fragment/vector counts, stage wall/CPU, maintenance-plan rows and segment live/dead counts, read/write bytes, native SDK SHA and result/search parity. Use no canonical index. Re-run enough counterbalanced pairs to estimate p50/p95 and preserve before/after host state; use the prior Round9 one-run only as a mechanism hint, not as baseline. Keep no more than one baseline and one candidate fixture alive.

## Acceptance / stop criteria frozen before implementation

- A dominant bottleneck must be supported by current end-to-end stage attribution and an operation-level explanation of required vs avoidable work. A large stage is not a root cause by itself.
- For a candidate, require unchanged query/index semantics and read-only integrity as applicable, plus a repeatable end-to-end improvement beyond observed run-to-run spread, with no material cost shifted to startup, warm queries, indexing, retained memory, I/O or segment count. Exact metrics and meaningful threshold are to be stated from baseline variance before candidate results are unblinded.
- If source-level analysis finds that a solution requires a public/persisted identity, format, migration, ranking, extraction granularity or freshness-contract change, stop that implementation path and record an owner proposal; do not make the change.
- If current query profiling does not show a dominant avoidable access/materialization cost, do not promote the old selective IPC hypothesis; move to the frozen synthetic maintenance workload. If neither reveals actionable avoidable work within budget, record UNRESOLVED/CONSTRAINED rather than inventing micro-optimizations.

## Final integrated verification scope (initial)

- Query path: targeted engine test(s) for request/read-only/query result parity and affected storage reads; verify Flat and HNSW separately if any native path is changed; exact SDK loader; canonical index stable content/metadata pre/post; final matched query if safe.
- Modify path if changed: focused add/modify/delete tests, content/search parity, maintenance and reopen/recovery, no native stale-library loading; synthetic persistence only.
- Both: `cargo fmt --all --check`, targeted tests followed by relevant `zg-engine` suites, targeted architecture checks, `git diff --check`, and artifact inventory/cleanup. Run broader suite only if resource and time allow. No core qualification or production-readiness claim.
