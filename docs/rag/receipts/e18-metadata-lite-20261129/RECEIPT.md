# E18 — metadata-lite embedding (RECEIPT)

Run 2026-11-29. Prereg frozen before the code: `~/.cache/zvec-grep/e18-metadata-lite-20261129/E18-PREREG.md`,
sha256 `c7d4f96ed37ba184d06ae1a9cc76f0a75e240bbd08a18f24f7bc139621920d68` (58 lines, unedited). The
version in this directory is the same text plus a **pre-result errata addendum** (78 lines, sha256
`920c0fa24a045c5f369affcde0eca2dd119bec0f456677675c94bf10a0b4d4af`) that re-based the mechanism gate on
the T19 subset (baseline **441**, not a population 449). Neither body was edited after any result existed;
the errata explicitly predates the arm.

Flag `ZVEC_RAG_EMBED_METADATA` (index-time, strict parse, values `full` (default) and `off`; any other
value warns and keeps `full`). With `off`, `vector_content_for_fragment` returns the fragment content
only; the stored metadata, the lexical `fts_text`, the chunk ranges, the budget, dedup, selection and the
pack are untouched — `chunk_options_for_metadata` still reserves the metadata prefix, so **both arms chunk
identically** and the only difference is the embedded string. The mode is part of the embedding
fingerprint (`EMBEDDING_FINGERPRINT_VERSION` 2 → 3, mode added to the encoded tuple, and the same-pass
dedup key), so a `full` sidecar can never authorize an `off` request.

## Verdict

**NEGATIVE** — gate 2 fires on the primary clause (hits did not improve, they fell), and gate 1 fails on
four of five conditions.

| gate | requirement | measured | |
|---|---|---|---|
| 1 POSITIVE | `net(T19) ≥ +5` | **0** (0 gained, 0 lost) | ✘ |
| 1 POSITIVE | `loss(221) ≤ 3` | **10** | ✘ |
| 1 POSITIVE | `total ≥ 0` | **−22** | ✘ |
| 1 POSITIVE | full-span `≥ 171` | **170** | ✘ (by 1) |
| 1 POSITIVE | gold-file presence `≥ 226/240` | **226/240** | ✔ (exactly at the floor) |
| 1 POSITIVE | T19 gold-fragment rank median `≤ 349` | **444.5** (baseline 441) | ✘ |
| 2 NEGATIVE | hits do not improve | 748 < 770 | **fires** |
| 2 NEGATIVE | file-presence floor breaks | 226 = floor | does not fire |
| 3 INVALID | on-arm generation equals frozen | differs (uuid + 93.7 % of vector scores) | does not fire |
| 3 INVALID | off-arm fails to reproduce 770/927 | 770/927 exact | does not fire |
| 3 INVALID | any fragment `truncated` | 0 truncated dump lines; `depth_truncated` 240/240 in **both** arms | does not fire (see note) |
| 4 | no default change, no push | default is `full`; code reverted | ✔ |

Verbatim prereg gate 1/2:

> 1. **POSITIVE** iff `net(T19) ≥ +5`, `loss(221) ≤ 3`, `total ≥ 0`, **full-span ≥ 171**, **gold-file
>    presence ≥ 226/240**, and **gold-fragment rank median ≤ 349** (a ≥100-place improvement — the
>    mechanism must move, not just the summary).
> 2. **NEGATIVE** if hits do not improve or the file-presence floor breaks (i.e. metadata was carrying
>    routing signal, the `b` class grows, and the fragment gain is not real).

The mechanism gate is the interesting one: **the rank did not move at all** (441 → 444.5, i.e. slightly
worse), so this is not a "the vectors improved but selection ate the gain" case. Dropping the shared
prefix from a mean-of-token-vectors embedding did not sharpen fragment separation; the assertion loss is
the whole effect.

`truncated` note: the prereg's "fragments with `truncated` > 0 must be 0" is read as the dump/stream
integrity flag that `chunk-ceiling-20261129` and `LOSS-MAP` use (the known `H1/HC10` truncated final line);
0 of 38 dump files here have one. The other candidate reading, `selection.truncated` (`depth_truncated`
at `--limit 50`), is `true` for **240/240 in both arms** — including the frozen baseline and every earlier
arm — so it cannot be an E18 signal under any reading.

## Result

| | full (frozen index) | metaoff (rebuilt) | Δ |
|---|---|---|---|
| hits (240 cases) | **770** | **748** | **−22** |
| assertions | 927 | 927 | 0 |
| T19 (19 cases) | — | — | **0 gained, 0 lost** |
| other 221 | — | — | 5 gained (+10), **10 lost (−32)** |
| packs differing | — | — | 240/240 |
| delivered bytes: median / total | 24,500 / 5,833,342 | 24,501 / 5,835,854 | +2,512 B (+0.04 %) |
| delivered items: median / total | 40 / 9,756 | 38 / 9,204 | −552 (−5.7 %) |
| distinct files: median | 19 | 18 | −1 |
| `items_cap_bound` | 7 | 5 | −2 |
| median wall | 1.236 s | 1.216 s | −1.6 % |
| errors | 0 | 0 | 0 |

Per cohort (hits / assertions):

| cohort | full | metaoff | Δ |
|---|---|---|---|
| `v31` | 136/159 | 131/159 | **−5** |
| `B64` | 149/192 | 145/192 | **−4** |
| `H1` | 160/192 | 152/192 | **−8** |
| `H2` | 161/192 | 160/192 | −1 |
| `H3` | 164/192 | 160/192 | **−4** |

The loss is spread over four cohorts with no compensating cohort, and every losing case loses **all** of
its hits (`H1/HC15` 4→0, `H1/HC21` 4→0, `H2/SR15` 4→0, `H3/TR04` 4→0, `B64/rust16` 2→0, `B64/rust26`
2→0, `B64/rust9` 2→0, plus `v31/H3R10` 5→1, `v31/H3C13` 5→2, `v31/H3R13` 6→3). Five cases gain
(`H3C11` 4→7, `SR14` 1→4, `H3R03` 3→5, `csharp15` 3→4, `rust2` 2→3). A pack that goes 4→0 is not a
ranking reshuffle: the metadata prefix was carrying *routing* signal for those files (`b`-class behaviour,
exactly the failure mode gate 2 names), which is why file-present-all falls 228 → 226 and full-span 171 → 170.

## Scorer-free coverage (`profile-coverage.py`, no answer scorer)

| | full | metaoff |
|---|---|---|
| file present on every gold ref | **228** | **226** |
| ≥1 byte of a gold span | 211 | 204 |
| **full span covered** | **171** | **170** |
| median coverage % | 100.0 | 100.0 |
| gaps by code | `{}` | `{}` |

## Mechanism metric (depth-200 stage dumps, T19)

Definition used for all three rows: per T19 case, the minimum fused `ranked` stage rank among rows whose
path is a gold file **and** whose delivered range intersects a gold span; median over the cases that have
one (16/19). `pool` = median ranked fragments per case.

| source | median | min | max | pool | |
|---|---|---|---|---|---|
| archived E13 dumps (`dumps-20261129.tar.gz`, 19 files extracted, deleted after) | **441.0** | 38 | 1266 | 1,381 | reproduces the quoted 38–1266 |
| full arm, **new binary**, frozen index (binary control) | **441.0** | 38 | 1266 | 1,381 | identical to the archive |
| metaoff arm, new binary, rebuilt index | **444.5** | **61** | 1307 | 1,405 | **no rank gain; the floor got worse** |

**Reproduction note (required):** the prereg quotes **449**; the same definition over the archived dumps
gives **441.0** with the identical min/max (38/1266). I did not adjust any number. The 8-place gap is
either a different tie/route handling in the 2026-11-28 `e1-anchored` computation or two extra cases with
a covering window; the prereg's own errata already states the T19 median as **441**, which is what all
three rows here reproduce exactly. Global (all-240) pool median is 1,468 from `census.json`; the T19 pool
median of 1,381 is the like-for-like comparison for these 19 cases.

## Proof the two generations hold different vectors

- `storageGeneration`: frozen `2b987f56-6977-42ca-b9d5-376b5b6d9301` / `19dfffa4-7ef7-4bd2-890d-417d7200c865`
  → rebuilt `6f7d5aa8-ff7f-4cdd-ae6f-5a2ab96bcd5f` / `0812172c-179e-4c95-9bd3-0ad1e74b1c33`.
- Same 19 queries, same pool: joining `raw` route=`vector` rows by `fragment_id` (content-addressed, so
  comparable across indexes) gives **14,458 fragment ids compared, 13,549 with a changed score (93.7 %)**,
  median |Δscore| 0.0132, max 0.2151. The remaining 6.3 % are fragments with no metadata prefix to drop.
- `indexVersion` is 3 in all four indexes (not bumped): the change is inside the vectors, not the format.

| index | indexVersion | index bytes | files | coverage |
|---|---|---|---|---|
| frozen rust (`corpus-v2`) | 3 | 32,569,603 | 337 | 337/337 (100 %) |
| rebuilt rust (`rust-corpus`) | 3 | 32,618,166 | 337 | 337/337 (100 %) |
| frozen C# | 3 | 84,059,463 | 822 | 822/822 (100 %) |
| rebuilt C# | 3 | 84,091,732 | 822 | 822/822 (100 %) |

Rebuild used the recorded scan shape (`--index . --mode direct --embedding local/potion-code-16m-v2
--model-cache <recorded cache> --device cpu --no-ignore=true [-t rust]`, `ZVEC_RAG_EMBED_METADATA=off`):
rust 337 files / 4,881 entities in 5 s, C# 822 files / 15,045 entities in 13 s — both identical to the
frozen builds' counts. The frozen corpora were **not** touched: their manifest sha256 still equals the
PREFLIGHT values (`2e288c8c…`, `a58497c5…`) after both arms.

## What this does *not* show

- Not that metadata in the embedded text is *net positive*: it shows that removing it costs 22 hits and
  gains 5 cases, so the prefix carries routing signal **in this profile** (`FRAGMENT_FLOW`,
  `FRAGMENT_RELEVANCE`, `RANK_RRF_ONLY`, `BUDGET_SELECT` + TES/answerability/direct-file headers).
- Not a token-cost or answer-level claim: no downstream model was invoked, so "embedding is cheaper"
  is unmeasured (the prefix is 19–56 % of embedded chars per `metadata-share-20261129`, which is the
  only cost statement available and it is not this arm's measurement).
- Not transferable to the product default path (no flag set) — the flag is index-time, and the default
  is untouched.
- One run per arm; the two decisive facts (770 → 748, and T19 median 441 → 444.5) are deterministic pack
  and dump differences, not sampling noise; no confidence interval is meaningful here.
- The mechanism pass ran the 19 T19 cases only (the population the gate is defined on), not all 240, to
  stay inside the run budget; the all-240 pool median (1,468) comes from `census.json`, a different binary
  generation, and is quoted for information only.

## Provenance

- Prereg: frozen `c7d4f96e…` (cache copy, 58 lines, unchanged); directory copy `920c0fa2…` = frozen text +
  the pre-result errata block (78 lines).
- Base HEAD `f256e7f1` on `work/recover-rag-evidence-20261126`.
- Binary used by **both** arms: `f47678989f41dc6acdb6d0d38e1ac24e39da7b8d2f8912a1261ec3285c63f2ac`
  (`rust/target/release/zg`), built once with `cargo build --release --bin zg` (1m34s),
  `ORT_DYLIB_PATH` = `LD_LIBRARY_PATH` = `~/.cache/zvec-grep/rag-answerability-20261128/port/lib`,
  `strings | grep -c ZVEC_RAG_EMBED_METADATA` = 1. (`cargo build -p zg-cli` is **not** enough — the `zg`
  binary package is the one that must be rebuilt; the first build of this session produced a stale binary
  and was detected by that `strings` check before any arm ran.)
- Patch: `e18-metadata-lite.patch`, sha256 `a4c56fe8a9886f0184207140ea126d6aff03d377fec1b41ff5e1761544965dc3`
  (1,135 lines, 7 files). It also carries two **pre-existing** uncommitted tree artifacts that were not
  E18's: the `metadata_share` measurement instrument (untracked file, `#[cfg(test)]`, `#[ignore]`d) and the
  harness `--strip-env` option; the tree as measured contains them and the patch would not compile without
  the instrument, so they are included rather than silently dropped.
- Commits: the E18 code was **reverted** in the working tree after the verdict (NEGATIVE); it was never
  committed. Base/restored HEAD `f256e7f1b78adb3c75acbee060c87dd0a712ce6e`; the experiment content is
  identified by the patch sha256 above, not by a commit. The only commit is the receipts directory.
- Arm outputs: `~/.cache/zvec-grep/e18-metadata-lite-20261129/{arm-full,arm-metaoff,arm-metaoff-rescore}`
  (240 packs + `RESULTS.json` each), `PREFLIGHT-e18.json` (sha256 `095ded04…`, copy of `PREFLIGHT-v3.1`
  with `corpora` roots/manifest hashes/generations pointing at the copies), `index-stats.json`,
  `dumps-full-arm.json`, `dumps-on-arm.json`, `arm-*-coverage.json`, `profile-coverage.py` (adapted copy,
  no answer scorer), `e18-rank.py` (mechanism metric; scratch copy at `/tmp/e18-rank.py`).
- `/tmp/e18-dumps/{off,on}` (38 dump files, 114 MB) and the extracted archive dumps were **deleted** after
  the numbers above were recorded.

## Tests

`cargo test -p zg-engine --lib`: see `TEST-LOG.txt` (summary line included there). Four new tests, all
passing before the arms ran:

- `extraction::service::tests::embed_metadata_off_embeds_fragment_content_only` — `full` is the exact
  today bytes (`symbol:`/`scope:`/`signature:`/`doc:` + `\n` + content), `off` is exactly the content with
  none of those prefixes.
- `pipelines::indexing::pipeline::tests::embed_metadata_switch_is_strict_and_defaults_to_full` — the
  default is `Full`; `full`/` FULL ` parse, `off` parses, `on`/`0`/`` are rejected (`None` → warn + `full`).
- `…::embed_metadata_mode_is_part_of_the_embedding_fingerprint` — identical input under `full` vs `off`
  yields different fingerprints, and a version-2 sidecar hash never matches the new encoding.
- `…::index_built_with_full_metadata_cannot_authorize_off_reuse` — fragments prepared and sealed under
  `full` are written to a `FileManifest`; the same source prepared under `off` reconciles against it with
  `manifest_hits == 0`, `vectors_reused == 0`, every `reusable_vector` empty — i.e. **re-embed, not a
  silent hit**.

`rustfmt --all` applied; no other files touched.
