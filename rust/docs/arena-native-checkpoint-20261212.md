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
