# Arena-native experiment checkpoint (2026-12-12)

- Worktree: /home/masis/src/zvec-grep-arena-native-20261212 (3rd worktree, owner-approved exception to the 2-worktree rule)
- Branch: experiment/arena-native-20261212 from main @ 467a0396
- External target: ~/.cache/zvec-grep/arena-native-20261212/target
- Build env: CARGO_TARGET_DIR=... ZVEC_LIB_DIR=/home/masis/src/zvec-grep/dist/native/linux-x86_64 (stage G+H SDK); run test binaries with LD_LIBRARY_PATH set.

## Equivalence gate (snapshot test in extraction/code.rs tests)
- dump_entity_metadata_snapshot (env ZG_SNAPSHOT_ROOT/ZG_SNAPSHOT_OUT), full name extraction::code::tests::dump_entity_metadata_snapshot
- Baseline (main @ 467a0396 code): snap-baseline-subset.jsonl 61,462 lines; snap-baseline-ricons.jsonl 1,280,036 lines (in ~/.cache/zvec-grep/arena-native-20261212/)
- Arena must produce byte-identical files on both corpora.

## Decision rule
Keep branch only if: extraction 75 + indexing 112 green, snapshots byte-identical, interleaved release A/B shows ast_walk win >=20% parse-normalized on subset, e2e Ricons not worse. Otherwise abandon branch with evidence recorded here.

## Results (2026-12-12)

- Gates: extraction 76 passed (75 + snapshot), indexing 112 passed.
- Snapshots: subset + Ricons BYTE-IDENTICAL to baseline dumps.
- Subset interleaved A/B (3 rounds, base = recursive+WalkContext):
  ast_walk raw base 1.60/2.01/1.96s vs arena 1.48/1.57/1.25s;
  parse-normalized (ast/parse): base 0.86-0.87 vs arena 0.65-0.68 => -22..-25%. Extractors 0.37-0.47s -> 0.06-0.07s (-84%); kind -33..-44%; suffix already ~0 after WalkContext (both ~1ms). Commit stage equal; RSS 620MB -> 628MB (+1.3%). Entities identical 57,921.
- Verdict: KEEP candidate. E2E Ricons pending before merge decision (extraction-only change; commit stage unaffected in subset A/B).

## E2E (2026-12-12, release harness, index-only, load ~12)

pass 356.4s (main best 360.4s @ load ~11, walk-context run; baseline 483.6s) — within noise of walk-context main, clearly below pre-context. ast_walk 30.4s (main 38.0s), kind 2.4s, scan 2.5s, parse 53.0s, commit 155.7s, optimize 66.0s. Entities identical 1,166,508. Arena win at Ricons scale is small because WalkContext already removed the dominant climbs; arena mainly removes extractor Node-API overhead (subset extractors -84%) which is a minor share on C#-dominant Ricons. Log: ~/.cache/zvec-grep/arena-native-20261212/e2e-arena.log.

## Merge + post-merge resource measurement (2026-12-12)

Merged to main as 52afe371 and pushed. Worktree removed per repo rules; external target dir (5.6G) deleted after receipts kept (snapshots + logs remain in ~/.cache/zvec-grep/arena-native-20261212/, ~740MB).

Post-merge subset resource check (release binary rebuilt from merged main): wall 17.95s, user CPU 102.5s, sys 1.7s, peak RSS 630MB, entities 57,921. Against hybrid-lite baseline measured in the same session (RSS 619MB): +11MB (+1.8%) peak from transient per-file arenas (freed per file; worst case is the largest single file, pdf.worker.js ~1.4M nodes). CPU% (580% vs ~314% earlier baseline run) reflects host load variance, not arena cost — parse/commit/embedding stages unchanged; ast_walk CPU itself decreased (extraction CPU per file down). No steady-state memory growth: arena is dropped after each file's extraction.
