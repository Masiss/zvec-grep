# Answerability reserve — engine port and qualification (2026-11-28)

Opt-in research port of the answerability reserve (round-2 candidate `v3`) into
`zg-engine`, with the displacement loss guard. Default-off; production behaviour,
defaults, caps, schema and index format are unchanged.

Branch/worktree: `work/recover-rag-evidence-20261126` in
`/home/masis/src/zvec-grep-rust-rag-20261126`, base `088fa23` (TES branch tip).
Committed as `research(rag): add opt-in answerability reserve with displacement
guard` (code, tests and this document). Not pushed.

## 1. What was added

| File | Change |
|---|---|
| `fragment_recovery/answerability.rs` | new module: aspect anchors, IDF over the candidate pool, `cov`/`cov_new`/`decl`/`mention` signal, file-anchor eligibility, ≤3 items / 4096 B reserves, displacement loss guard, 5 unit tests |
| `fragment_recovery.rs` | `mod answerability`; `RecoveryOptions::answerability_reserve`; `Role::Answerability { tier, kind }`; TES/A0 stage now materializes the pack before the reserve stage |
| `context.rs` | `answerability_reserve: enabled("ZVEC_RAG_ANSWERABILITY_RESERVE")` |

Flag: `ZVEC_RAG_ANSWERABILITY_RESERVE=1`. It composes with
`ZVEC_RAG_TARGETED_EVIDENCE=1` (TES produces A0, the reserve rides on top); with
TES off it rides on the rank-only baseline. Caps are shared and unchanged
(`ZVEC_RAG_BYTE_BUDGET` default 24 KiB, 64 items).

### Signal (as measured by the research rounds)

```
probes   = file stems + identifier tokens + content words of the question
idf(w)   = ln((N+1)/(df(w)+0.5)), df over the candidate pool (no corpus-wide
           FTS statistics are exposed to the selector)
cov      = Σ idf(probe) present in the fragment / Σ idf(probe)
cov_new  = the same mass restricted to probes absent from the A0 pack text
decl     = question identifiers declared in the fragment
mention  = question identifiers present anywhere
value    = cov + 0.50·cov_new + 1.50·min(decl,1) + 0.50·min(mention,3)
```

Eligibility: skip fragments already fully covered by A0. When the question names
a file stem that exists in the pool, only that file's fragments are eligible and
the coverage floor is relaxed; otherwise `cov >= 0.15`.

### Loss guard

Admission guards that look only at the candidate (novelty `cov_new > 0`,
`cov >= 0.30`, value floors, no-overlap-with-A0) were measured on the five
exposed cohorts and did **not** remove the displaced assertions — some made it
worse (`+59…+66` net with 3–5 lost versus `+67` with 3 lost). The adopted guard
compares against what is being replaced:

> A reserve is admitted only if `value(reserve) >= 1.5 × value(evicted A0 item)`,
> where the evicted value is the maximum over A0 items that the trial pack drops
> or clips. Trial packs are built with the same acceptance path
> (`accept_actions`), so the rule sees exactly what the caps would do.

`DISPLACEMENT_MARGIN = 0.5`. Measured: margin 0.0 → `+67 / 3 lost`; 0.5 and 1.0 →
`+67 / 2 lost`; 0.25 → `+63 / 2 lost`; no-overlap strict → `+54 / 3 lost`.

## 2. Flag-off parity

`ZVEC_RAG_TARGETED_EVIDENCE=1`, answerability off, real binary, frozen corpora:

| cohort | cases | byte-identical packs to the frozen TES receipt |
|---|---:|---|
| v3.1 | 32 | **32/32** |
| holdout-1 | 48 | **48/48** |
| holdout-3 | 48 | **48/48** |
| total | 128 | **128/128**, 0 integrity errors |

## 3. Flag-on qualification (real binary, frozen scorer)

240 cases / 927 assertions across the five cohorts, `v3.1` gold, caps unchanged.
A0 = the same binary with the flag off (parity proven above).

| cohort | assertions | A0 | flag on | net | gained | lost | sufficient | mean precision |
|---|---:|---:|---:|---:|---:|---:|---|---|
| v3.1 | 159 | 127 | 136 | **+9** | 9 | 0 | 23→25 | .02545→.03014 |
| B64 | 192 | 128 | 149 | **+21** | 23 | 2 | 38→42 | .03269→.03840 |
| holdout-1 | 192 | 148 | 156 | **+8** | 8 | 0 | 37→39 | .02002→.02107 |
| holdout-2 | 192 | 145 | 149 | **+4** | 4 | 0 | 36→37 | .02158→.02223 |
| holdout-3 | 192 | 143 | 164 | **+21** | 21 | 0 | 35→40 | .01837→.02118 |
| **total** | **927** | **691** | **754** | **+63** | **65** | **2** | **169→183** | up in all five |

* Assertion coverage 74.5 % → 81.3 %.
* Complete-case count (all assertions covered) 169 → 183 (+14).
* Both losses are on B64 and are the same displacement class reported in the
  research round (reserves in a different file than the answer, `cov_new = 0`).
* Zero pack integrity errors in all 240 runs; the only changed protected file is
  the known Proxima read cache `embedding.index.5.proxima`.

Offline prediction for this port (pool IDF, margin 0.5, 240 cases):
`+67 net, 2 lost, sufficient 184`. The engine reproduces it within 4 assertions
and the same loss count; the residual difference is engine-side clipping detail.

## 4. Cost

Paired measurement, alternating arms per sample. Two runs on holdout-3:

| run | samples | off median | on median | median ratio | p95 ratio |
|---|---|---:|---:|---:|---:|
| 12 cases × 5 | 60/arm | 1.381 s | 1.416 s | **1.025** | 1.147 |
| 6 slowest × 10 | 60/arm | 1.619 s | 1.719 s | **1.062** | 1.089 |

Per-case median deltas are +0.03…+0.08 s. The p95 ratios straddle the 1.10
target and stay inside the 1.25 hard stop; the tails are host-load dominated
(the second run's absolute p95 rose to 5.8–6.3 s while the paired ratio stayed
near one), so this is a two-run estimate, not an SLA measurement.

The signal itself is bounded: one tokenization pass over the candidate pool
(≤365 fragments, ~2 KB each), one over the A0 pack text, and ≤12 trial
acceptance passes. No model inference, no file I/O, no corpus scan — the port
computes IDF over the pool because the selector has no corpus-wide statistics.

## 5. Tests and static checks

* `cargo test -p zg-engine --lib` (isolated `TMPDIR`): **843 passed, 0 failed,
  28 ignored**. The two `config::tests` failures seen with the ambient `TMPDIR`
  are the known environmental issue from the TES qualification and pass with an
  isolated temp dir.
* `fragment_recovery` subset: 40 passed, including the new
  `answerability::{tokens_split_snake_and_camel, anchors_detect_file_and_identifier,
  declaration_is_not_a_call_site, anchors_ignore_question_words_and_keep_probes,
  uncovered_ranges_are_not_fully_covered}`.
* `cargo fmt -p zg-engine --check`: clean.
* `cargo clippy -p zg-engine --lib -- -D warnings`: the module contributes
  **0** diagnostics; 40 pre-existing diagnostics remain in unrelated files
  (`fragment_recovery.rs`, `context.rs`, `facet_recovery.rs`, `ranking/`, …), the
  same pre-existing class recorded in the TES receipt.
* Rebuild note: after the qualified build, one comment-only edit was made in
  `fragment_recovery.rs`. A cold rebuild of the committed tree could not be
  re-run in this session: the host was memory-constrained (`cc` for
  `aws-lc-sys`/`libsqlite3-sys` died with an empty stderr, the OOM signature)
  after the external target dir was freed. The qualified release binary and the
  843-test run therefore correspond to the same code, not to a later revision.
* Build note: the research binary is built with `ORT_DYLIB_PATH` pointing at the
  host ONNX Runtime 1.21.0 (`~/.local/lib/libonnxruntime.so.1`) because the
  build-time download of the pinned prebuilt archive fails in this environment.
  The bundle ships `bin/zg`, `lib/libonnxruntime.so.1`, `lib/libzvec_c_api.so`.
  `--build-info` reports base `088fa23`, `dirty=true`.

## 6. Verdict and next step

* **Port: GO (opt-in, default off).** Flag-off is byte-identical; flag-on gains
  +63 assertions / +14 complete cases with 2 displaced assertions and 2.5 %
  median latency.
* **Promotion: not authorized.** Default-on would need the 2 B64 losses resolved,
  a Rust-side signal-cost measurement with the engine's own instrumentation, and
  the release/packaging gates from the qualification plan.
* Known limits: benefit is Rust-concentrated (v3.1/B64/H1/H2/H3 all positive, but
  C# cohorts move less); corpus-wide IDF is approximated by pool IDF (−4
  assertions versus the offline corpus-IDF study); the remaining C# gap needs a
  different signal class, not more weights.

## 7. Reproduce

```bash
cd /home/masis/src/zvec-grep-rust-rag-20261126/rust
export CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-answerability-20261128/target-port
export ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1
cargo build --release -p zg
# bundle: bin/zg + lib/libonnxruntime.so.1 + lib/libzvec_c_api.so
python3 ~/.cache/zvec-grep/rag-answerability-20261128/port/run_port.py \
  ~/.cache/zvec-grep/rag-answerability-20261128/benchmark-holdout3.json \
  ~/.cache/zvec-grep/rag-answerability-20261128/port/runs-on-H3 on
```
