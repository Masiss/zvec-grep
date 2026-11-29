# P2-2/P2-3 verification receipt — 2026-11-29

Task: close the one verification gap left by P2-2/P2-3 (`85295706`):
(a) an index written **before** the change still opens and queries correctly with the new
codec, and (b) a **new** index writes `FileRecord.format`/`language` and the admission
ledger. Read-only on existing indexes; all writes confined to `/tmp/p2verify/` and this
receipt directory.

## Artifact and provenance

| Item | Value |
|---|---|
| Worktree | `/home/masis/src/zvec-grep-rust-rag-20261126` |
| Branch | `work/recover-rag-evidence-20261126` |
| Worktree HEAD | `a11a28d6` (`style(index): cargo fmt after P2-2/P2-3`) |
| P2-2/P2-3 commit | `85295706` (parent of `d763b2dd`) |
| Binary tested | `/home/masis/.cache/zvec-grep/rag-arch-20261128/target/release/zg` |
| Binary sha256 | `191bfee8e3a491280a26bcca9c374a4504f189348e1c088f87086200d2ba5108` |
| Binary mtime | `2026-11-29 08:55:27 +0700` |
| `zg --build-info` git | `d763b2dd574ad15751d6ca1b0d7fbe9bf74b34ab`, `dirty: true` |
| `zg --build-info` buildTimestamp | `2026-11-29T01:53:06Z` |
| Index format version | 3 (`compatibility: compatible, version 3`) |

Provenance caveat: the binary embeds `d763b2dd dirty=true`, not the current HEAD
`a11a28d6`. `git diff d763b2dd a11a28d6` is **rustfmt-only** across the four P2-2/P2-3
files (24 insertions / 24 deletions, no logic change), so the tested admission/codec
logic is the committed P2-2/P2-3 logic. A concurrent agent was editing
`crates/zg-engine/src/pipelines/indexed_search/**` (uncommitted) during this verification,
and a concurrent `cargo build --release -p zg` was started against the same target near the
end; the binary sha above is the one actually executed for every result below.

## Isolation

```
unset ZVEC_GREP_OBSERVABILITY ZVEC_GREP_OBSERVABILITY_CAPTURE \
      ZVEC_GREP_OBSERVABILITY_HOME ZVEC_GREP_OBSERVABILITY_MODE ZVEC_PI_OBSERVABILITY
HOME=/tmp/p2verify/home
TMPDIR=/tmp/p2verify/tmp
ZVEC_GREP_HOME=/tmp/p2verify/zg-home
ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1
LD_LIBRARY_PATH=/home/masis/.local/lib
# /tmp/p2verify/home/.zvec-grep/config.json = {"version":1,"server":{"port":7987}}
```

The parent shell had a partial observability environment
(`ZVEC_GREP_OBSERVABILITY_MODE=research`, `..._CAPTURE=metadata`,
`ZVEC_GREP_OBSERVABILITY_HOME=/home/masis/.zvec-grep/observability`, `ZVEC_PI_OBSERVABILITY=1`)
without `ZVEC_GREP_OBSERVABILITY=1`; those variables were unset for every command so no
event was written to the real observability home.

---

## Check 1 — a pre-change index still opens and queries correctly

Index: `/home/masis/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2/.zvec-grep`
(index built `2026-11-27 20:09`, manifest has **no** `admission` key, file records have
**no** `format`/`language` keys). 337 Rust files, clap corpus.

### 1a. Status / open

```
$ zg --status --mode direct --color never
  Coverage    ████████████████████ 100%  337 / 337 files
  Embedding   local/potion-code-16m-v2
              256 dimensions · cosine
  FTS         tokenizer=jieba filters=lowercase
  Storage     .zvec-grep/index
exit=0
```

Engine `zvec_grep_index_status` over MCP (isolated daemon on 127.0.0.1:7987, raw call
`mcp_status.py`; full JSON in `old-mcp-status-summary.json`):

```json
{
  "status": "ready",
  "compatibility": { "status": "compatible", "version": 3 },
  "indexed": true,
  "source": "index",
  "persistent": {
    "workspace_index": { "index_version": 3,
      "created_time": 1795784956704, "updated_time": 1795784964429 },
    "files": {
      "stored": 337, "scanned": 337, "indexed": 337,
      "pending": 0, "failed": 0, "failed_files": [],
      "added": 0, "modified": 0, "deleted": 0, "unchanged": 337,
      "entities": 4881, "indexed_size_bytes": 2595285
    }
  }
}
```

File count **337**, entity count **4881** — both match the original build receipt
(`index-build.log: files 337 … entities 4881`).

### 1b. Fixed query, byte identity against the stored pack

The original benchmark command was taken from `run_quality.py:136` and replayed
verbatim (`--hybrid … --fuse --limit 50 --preview short --trace --mode direct
--refresh off --color never`, question H3R01, same arm env, same model cache).

```
$ sha256sum /tmp/p2verify/old-query/H3R01-C0.json \
            /home/masis/.cache/zvec-grep/h3r10-index-fix-20261127/v31-quality/H3R01/C0.json
e8eb9cbd4e0df66437e494db7e4cf605d14ad44e770f03fc8df22176372a2500  /tmp/p2verify/old-query/H3R01-C0.json
e8eb9cbd4e0df66437e494db7e4cf605d14ad44e770f03fc8df22176372a2500  …/v31-quality/H3R01/C0.json
```

**Byte-identical** pack (64 items, `deduplicated: 0`, `gaps: []`). The item list
(paths + ranges) is therefore unchanged; first five items:

```
clap_builder/src/builder/os_str.rs 45-47   1044-1136
clap_builder/src/builder/os_str.rs 18-45    351-1044
clap_builder/src/builder/os_str.rs 47-48   1136-1138
clap_builder/src/builder/os_str.rs 283-285 6656-6764
clap_builder/src/builder/os_str.rs 303-305 7136-7244
```

No error, exit 0, empty stderr.

### 1c. Read-only confirmation

Before/after sha256 of every file under `.zvec-grep` was taken. Result: **all 509
files byte-identical except one** (`fragments_bf8b/0/embedding.index.5.proxima`, see
below); `index/files`, `index/entities`, `index/directories`, `manifest.json`,
`file-ids.json` and `schema.json` are all unchanged. `admission-ledger.jsonl` was
**not created**:

```
$ ls .zvec-grep/admission-ledger.jsonl
ls: cannot access '.zvec-grep/admission-ledger.jsonl': No such file or directory
```

One file changes on every open, including a bare `--status`:

```
.zvec-grep/index/fragments_bf8b/0/embedding.index.5.proxima   (size 9,203,712, size unchanged)
sha before query : 1345c65460f556dc2c6edf0434fb4f042a488ca304ca24c347f5658c64688f36
sha after query  : 7b449a68d8504b558968d90e9737d7c5922db2c56bc73aa5c25f9d1f1c2c40f7
sha after status : ac6c59e2e114831d4031236eba69a32fc7b9755b916b0a56e7b14d06a8348f7a
sha after 2nd    : ce51f42a9ca0472c4ff5d78b591956f5828c135b1d38931567bf520391f3fb9d
```

This is a pre-existing proxima/mmap write-on-open, not a P2-2/P2-3 effect (it happens on
`--status`, and the rendered result is byte-identical). It is reported as a residual risk
under "Findings", not as a format break.

**Verdict: old index opens — YES. Format break — NO.**

---

## Check 2 — a new index writes `format`/`language` and the admission ledger

Fixture `/tmp/p2verify/corpus-ni-2` (identical source tree; indexed from a full
`--rebuild`):

```
src/alpha.rs       264 B   (struct AlphaHandler, fn alpha_handler, fn alpha_unique_symbol)
src/beta.rs        155 B   (struct BetaConfig, fn beta_unique_method)
src/app.cs         139 B   (class AppController)
src/script.py      129 B   (fn compute_total, class ScriptHelper)
src/empty.rs         0 B   (empty)
docs/notes.xyz      ~70 B  (text with unknown extension → unsupported)
data/blob.bin       23 B   (NUL bytes → binary)
.git/hidden.rs      40 B   (always-hard-ignored path)
target/generated.rs 39 B   (default-ignored directory)
src/huge.rs      1,200,031 B (> 1 MiB code limit → too_large)
```

Command (model potion-code-16m-v2, cpu):

```
zg --index /tmp/p2verify/corpus-ni-2 --rebuild --mode direct \
   --embedding local/potion-code-16m-v2 --model-cache <cache> --device cpu \
   --no-ignore=true --color never
```

Reported: `files 5 scanned, 5 added … skipped binary 1, default_ignored 2, empty 1, too_large 1, unsupported 1`.

### 2a. Ledger — actual JSONL produced

`.zvec-grep/admission-ledger.jsonl`:

```jsonl
{"version":1,"generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba","cap":5000,"entries":6,"truncated":false,"counts":{"default_ignored":2,"empty":1,"too_large":1,"unsupported":1,"binary":1}}
{"path":".git","reason":"default_ignored","generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba"}
{"path":".zvec-grep","reason":"default_ignored","generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba"}
{"path":"data/blob.bin","reason":"binary","generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba"}
{"path":"docs/notes.xyz","reason":"unsupported","generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba"}
{"path":"src/empty.rs","reason":"empty","generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba"}
{"path":"src/huge.rs","reason":"too_large","generation":"33d4e57d-54be-4c1a-bbe6-4b3e8269dcba"}
```

Manifest `admission` block (same summary):

```json
{
  "version": 1,
  "generation": "33d4e57d-54be-4c1a-bbe6-4b3e8269dcba",
  "cap": 5000,
  "entries": 6,
  "truncated": false,
  "counts": { "default_ignored": 2, "empty": 1, "too_large": 1, "unsupported": 1, "binary": 1 }
}
```

Reason coverage: `default_ignored`, `binary`, `too_large`, `empty`, `unsupported` (all
five producible kinds; `read_error` was not induced). `.git` is recorded as a directory
refusal (the file inside it is never reached); `target` is recorded the same way when the
default-ignore pass runs.

`--no-ignore=true` semantics observed: `target/generated.rs` was **indexed** (5 files
include it), while `.git`/`.zvec-grep` remained hard-excluded. A second pass **without**
`--no-ignore` (`/tmp/p2verify/corpus-default`) indexed 4 files and added `target`:
`entries 5, default_ignored 3, empty 0, too_large 1, binary 1`.

### 2b. `FileRecord.format` / `language`

The records are stored as plain JSON strings in
`.zvec-grep/index/files/<shard>/scalar.0.ipc` (Arrow IPC string column). Decoded with
`extract_records.py` (brace-aware JSON reader). Summary:
`record_count 5, sum_entity_count 13, with_format 5, with_language 5`,
histogram `{"rust":3,"csharp":1,"python":1}`.

Two records verbatim:

```json
{
  "id": 0,
  "relative_path": { "components": ["src", "alpha.rs"] },
  "snapshot": { "size_bytes": 264, "modified_epoch_ms": 1795920599000,
    "content_hash": "a898f03edd303ca4dca3681ecb62ff05fd7e491909ad24de045440bcd16af90b" },
  "index_status": { "kind": "indexed", "indexed_epoch_ms": 1795920741940, "entity_count": 3 },
  "format": "rust",
  "language": "rust"
}
```
```json
{
  "id": 1,
  "relative_path": { "components": ["src", "app.cs"] },
  "snapshot": { "size_bytes": 139, "modified_epoch_ms": 1795920599000,
    "content_hash": "29e9e59a780f5d7654af2157ea57ed692339f29a9ee64b03e6bca39c45a69136" },
  "index_status": { "kind": "indexed", "indexed_epoch_ms": 1795920741944, "entity_count": 3 },
  "format": "csharp",
  "language": "csharp"
}
```

Full dump: `corpus-ni-2-records.json` in this directory.

**Verdict: new fields written — YES; ledger reasons correct — YES.**

---

## Check 3 — determinism

### 3a. Same workspace, no-op reindex

```
$ cmp ledger-before-noop.jsonl .zvec-grep/admission-ledger.jsonl
NO-OP REINDEX LEDGER BYTE-IDENTICAL
```

With the generation unchanged, the ledger is byte-identical (sorted, deduplicated).

### 3b. Two independent directories, identical sources

`/tmp/p2verify/corpus` and `/tmp/p2verify/corpus-ni-2` (same sources, both full rebuilds):

* Raw bytes differ: **only** the `generation` UUID (v4, random per build:
  `9ca4cb7c-…` vs `33d4e57d-…`, header and every entry line).
* After masking the UUID:
  `NORMALIZED LEDGERS IDENTICAL` — same 6 entries, same order, same counts.
* Entries are sorted lexicographically: `.git`, `.zvec-grep`, `data/blob.bin`,
  `docs/notes.xyz`, `src/empty.rs`, `src/huge.rs`.

So sorted-write determinism holds; literal cross-directory byte identity cannot hold by
design because `storage_generation` is `Uuid::new_v4()`
(`domain/workspace.rs:572`, `pipelines/indexing/service.rs:885`).

### 3c. Entity ids and order

Entity payloads decoded from both workspaces' `entities/0/scalar.0.ipc`:

```
entity_records 13   (both)
sorted-ids sha256 5d7dc9a58d6db14e6cffe031fb997b9d70ccaa4c9ffc82e6bd29810b74ede808  (both)
first ids         ["00000000783d0ceb…", "0000000051d76db5…", "000000009a605795…", …]  (both)
```

File ids/order also identical (`id 0..4`, same path order, same `entity_count` per file,
same content hashes). Only `modified_epoch_ms` differs (copy timestamps).

**Verdict: deterministic — YES (with generation fixed or masked).**

---

## Check 4 — admission-ledger cap

Code constant:

```
crates/zg-engine/src/domain/admission.rs:27
pub(crate) const MAX_ADMISSION_ENTRIES: usize = 5_000;
```

Header always carries `"cap":5000`.

### 4a. Classification-level entries can exceed the cap

`/tmp/p2verify/cap-corpus2`: 5,001 `*.xyz` text files (unknown extension → `unsupported`,
enumerated by classification, not by the 20-sample native scanner).

```jsonl
{"version":1,"generation":"2919839f-9837-4ee8-881b-498f956041da","cap":5000,"entries":5002,"truncated":true,"counts":{"default_ignored":1,"empty":0,"too_large":0,"unsupported":5001,"binary":0}}
```

* `entries: 5002` = 5,001 unsupported + 1 `.zvec-grep` distinct enumerated before truncation.
* `truncated: true`.
* Exactly **5,000** entry lines written (header + 5,000).
* Kept: `.zvec-grep`, `many/unknown/u00000.xyz` … `u04998.xyz`.
* Dropped: `u04999.xyz`, `u05000.xyz` — i.e. **lexicographically first paths are kept,
  not newest**. (The task brief said "newest kept"; the code and observed behavior are the
  opposite: `entries.truncate(MAX_ADMISSION_ENTRIES)` after sorting ascending.)

### 4b. Native-skips are enumerated only up to the scanner's 20-sample window

`/tmp/p2verify/cap-corpus` with 5,001 **empty** `.rs` files:

```jsonl
{"version":1,"generation":"f43209d1-3b2a-4f22-89fe-d4ef27c1c921","cap":5000,"entries":21,"truncated":false,"counts":{"default_ignored":1,"empty":5001,"too_large":0,"unsupported":0,"binary":0}}
```

Only 21 entry lines (`.zvec-grep` + `e00000.rs` … `e00019.rs`) while `counts.empty` is the
exact 5,001. Cause: empty/too-large are dropped by the native scanner, whose
`MAX_SKIPPED_FILE_SAMPLES = 20` bounds enumerated samples; `collect_skips` turns those
samples into ledger entries and adds the exact counts separately. So the ledger is
**not exhaustive** for natively-skipped files beyond 20; consumers must use `counts` (not
line count) for totals. The cap itself is only reachable through classification-level
reasons (`binary`, `unsupported`).

**Verdict: cap observed and exercised — YES (5,000 kept, `truncated:true`; first-sorted
prefix kept).**

---

## Findings / residual risks

1. **No-op incremental pass does not refresh the ledger.** After adding only skipped
   files and running `zg --index` (0 added / 0 modified), the CLI reported
   `empty 3, binary 2` but `admission-ledger.jsonl` was byte-identical to the previous
   pass (missing the new refused paths). An incremental pass that actually indexes a
   modified file **does** rewrite the ledger correctly (observed 9 entries, including the
   new skips). Impact: diagnostics can be stale after a no-op pass whose only changes are
   refused files; the module's "each indexing pass rewrites the file" holds only for
   passes that do indexing work. Not a format break.
2. **Native skip enumeration is capped at 20 samples**, so a large empty/too-large
   population is counted exactly but not listed. Documented in code, but a consumer
   counting ledger lines would under-count.
3. **Truncation keeps the lexicographically first paths**, not the newest. The task
   brief's "(newest kept)" does not match the implementation.
4. **Read-only query mutates `fragments_bf8b/0/embedding.index.5.proxima`** on every open
   (same size and byte-identical rendered output). Pre-existing engine behavior, unrelated
   to P2-2/P2-3, but "read-only" is not literally byte-read-only on the vector index.
5. **Binary provenance is `d763b2dd dirty=true`, not HEAD `a11a28d6`**; the only committed
   diff is rustfmt, and the concurrent `indexed_search/**` edits were not part of the
   P2-2/P2-3 surfaces verified here. A concurrent release build was running at the end;
   results are bound to binary sha `191bfee8…`.

## Summary

| Check | Verdict |
|---|---|
| 1. Old index opens & queries | **YES** — status ready/compatible v3, 337 files, 4881 entities, pack byte-identical (`e8eb9cbd…`), no ledger created |
| 2. New index writes `format`/`language` + ledger | **YES** — 5/5 records have `format`+`language`; ledger has `default_ignored`, `binary`, `too_large`, `empty`, `unsupported` |
| 3. Ledger reasons / determinism | **YES** — sorted; byte-identical with fixed generation; independent builds identical after masking the random generation UUID; entity ids stable |
| 4. Cap | **5,000** — exercised with 5,002 enumerated → `truncated:true`, 5,000 lines, lexicographically first kept |
| Format break | **NO** |

### Ledger JSON shape actually produced

```json
{"version":1,"generation":"<uuid-v4>","cap":5000,"entries":<distinct enumerated>,"truncated":<bool>,"counts":{"default_ignored":<n>,"empty":<n>,"too_large":<n>,"unsupported":<n>,"binary":<n>}}
{"path":"<workspace-relative path>","reason":"default_ignored|empty|too_large|unsupported|binary|read_error","generation":"<same uuid>"}
```

## Evidence files in this directory

| File | Contents |
|---|---|
| `old-mcp-status-summary.json` | Engine status JSON for the old index (337 files / 4881 entities) |
| `old-index-records-summary.json` | Old file records summary: 337 records, 4881 entities, `with_format:0`, `with_language:0` |
| `old-status.txt` | `zg --status` output for the old index |
| `old-index-before.sha256`, `old-index-after.sha256`, `old-index-post-mcp.sha256` | Pre/post checksums of `.zvec-grep` |
| `H3R01-C0.json`, `H3R01-C0.stdout` | Replayed pack and CLI output (pack sha `e8eb9cbd…`) |
| `old-query-pack.sha256` | Pack sha comparison lines |
| `corpus-ni-2-ledger.jsonl` | New-index ledger (check 2) |
| `corpus-ni-2-records.json` | Decoded `FileRecord` rows incl. `format`/`language` |
| `cap-corpus2-ledger-header.jsonl` | Cap/truncation header and boundary entries |
| `cap-corpus-ledger-header.jsonl` | 20-sample native-skip header |
| `index-*.out`, `rebuild-*.out`, `incr-*.out` | Indexing console outputs quoted above |

*Receipt written 2026-11-29; this verification modified no repository files and performed
no `git` write operation. (A concurrent agent has uncommitted edits under
`crates/zg-engine/src/pipelines/indexed_search/**`; they are not part of the verified
P2-2/P2-3 surfaces.)*
