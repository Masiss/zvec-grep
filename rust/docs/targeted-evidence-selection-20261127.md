# Targeted Evidence Selection (2026-11-27)

## Summary

Targeted Evidence Selection (TES) is an opt-in, fragment-level reserve policy
for the indexed RAG evidence pack. It addresses the held-out v2 finding that
A1/C1/facet policies often activate on the wrong entity or source.

The policy is enabled only by `ZVEC_RAG_TARGETED_EVIDENCE=1`. It is exclusive
when enabled and does not compose with A1/C1/facet in this checkpoint.

## Policy

TES uses only the existing candidate pool and C0 baseline:

- explicit filename and strong identifier anchors;
- stored `symbol_name`, `scope`, `signature`, and `documentation`;
- source-local byte, term, facet, and declaration gaps;
- metadata-less multi-facet content routing for SQL.

It reserves at most two fragments, at most 2,048 incremental bytes per fragment
and 4,096 bytes total. Reserve actions precede C0 and consume the existing
24,576-byte/64-item budget. Test/example paths are excluded. No gold, case ID,
table-name whitelist, model call, source parse, or reindex is used.

## Qualification

Held-out v2.1 changes scoring only: all 32 cases, sources, gold spans and
semantic assertions are identical to v2.0. Semantic assertion coverage is the
primary all-gold gate; strict byte-exact remains diagnostic.

| Split | Arm | Strict all-gold | Semantic all-gold | Macro precision | Mean tokens |
|---|---|---:|---:|---:|---:|
| Rust | C0 | 4/16 | 11/16 | .079517 | 7,919.25 |
| Rust | TES | 4/16 | **16/16** | **.087753** | **7,915.13** |
| C#/SQL | C0 | 10/16 | 14/16 | .017814 | 6,519.44 |
| C#/SQL | TES | **12/16** | **16/16** | **.022327** | **6,499.00** |

TES recovers semantic evidence in H2R07, H2R08, H2R12, H2R14, H2R16, H2C06 and
H2C15. H2C06 and H2C15 also become strict all-gold. There is no strict or
semantic regression and no per-case precision regression. C0 remains
byte-identical to frozen v2 in 32/32 cases; CLI/pack surface parity is 32/32 for
both arms; integrity/cap errors are zero.

Latency used one warm-up plus 11 measured samples per case per arm (768
invocations total):

| Split | C0 p95 | TES p95 | Ratio |
|---|---:|---:|---:|
| Rust | 1.5493s | 1.6109s | 1.0398x |
| C#/SQL | 4.3365s | 4.5738s | 1.0547x |

## Verification

- Focused TES tests: 9/9.
- Full `zg-engine --lib`, serial: 837 passed, 0 failed, 28 ignored.
- `cargo fmt --all -- --check`: pass.
- Clippy remains blocked by 88 pre-existing diagnostics in unrelated code and
  tests; no diagnostic targets the TES module.
- No index, model, corpus, storage format, production default, wrapper, daemon,
  or deployment changed.

Full receipts: `~/.cache/zvec-grep/rag-engine-port-20261127/TES-QUALIFICATION-REPORT.md`.

## Status

Research qualification PASS. A clean release from this checkpoint reports `dirty=false`; 39/39 smoke packs match the research receipt, including
32/32 frozen C0 identity and all seven TES target packs. The flag remains
default-off. Any merge, promotion, or deployment still requires separate owner
authorization.
