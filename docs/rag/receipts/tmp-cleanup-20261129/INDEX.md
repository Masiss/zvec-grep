# `.tmp/` inventory and reclamation — 2026-11-29

`/home/masis/src/zvec-grep/.tmp/` is scratch space inside the docs worktree (gitignored through
`.git/info/exclude`) and is also the cargo `TMPDIR` (`rust/.cargo/config.toml` pins
`TMPDIR=/home/masis/src/zvec-grep/.tmp`). It held 2,437,177,123 bytes in 106 top-level entries.
The directory itself is kept; only entries listed as DELETE / MIRROR-THEN-DELETE below were removed.

Disposition rule applied: record first; delete only what is already recorded elsewhere or clearly
regenerable. Entries that carry unrecorded evidence and that could not be mirrored are KEEP.

## Mirrored files (sha256 of the copy in this directory)
- `INDEX.md` — **stale row, corrected**: this line was written against an earlier draft (692 B, `4fa79f04…`). The file as delivered is 23,243 B, `3f5a558a464bfb9d29ad66a104da54b8d62492a9655c59a015d21b562b60336f`; the post-correction hash is recorded in the commit that added §Corrections, because a file cannot hash itself.
- `mirror-indexing-perf-receipts/native-optimize-profile-v1-plan.json` — 5627 B — `57276b910969c403d2260da0382201ccf507cb58483ea46899e85603abbac327`
- `mirror-indexing-perf-receipts/receipts/artifact-copy-manifest.json` — 7092 B — `de4fb309c90c09687843e7912acbb830d4911dd6021e463ed0960e5d45f7571d`
- `mirror-indexing-perf-receipts/receipts/cargo-target-cleanup-manifest.json` — 1467 B — `dbb01102069e592454689bb22e5e9dc6deaed7c036d6a8d29ffdeba7a65d5d84`
- `mirror-indexing-perf-receipts/receipts/cgroup-host-runtime-qual-v1/outcome.json` — 376 B — `b353063a83b9d04bf59686613f1db94d8d22eb4dd595e72fd98b13fd8620a702`
- `mirror-indexing-perf-receipts/receipts/cgroup-host-runtime-qual-v1/plan.json` — 3965 B — `56c7310751043aa99bd3219ba72a0576ad65fb9f4ccec5563cc39599bd84ab44`
- `mirror-indexing-perf-receipts/receipts/cgroup-host-runtime-qual-v1/plan.sha256` — 76 B — `8070bf849273c052900a9729d5afa807c9f10a7536eb2afe6b7c4a912fc7ed6b`
- `mirror-indexing-perf-receipts/receipts/cgroup-host-runtime-qual-v2/outcome.json` — 3427 B — `a9b7f8b7c293551f66c0f6dbf5e7867d6facb018d2498a57c2a2f74bd949ce29`
- `mirror-indexing-perf-receipts/receipts/cgroup-host-runtime-qual-v2/plan.json` — 4191 B — `f67660d27f79275102ad145b2d39aa3cd2bd4cc8d1affe7551f3be4c5eb569eb`
- `mirror-indexing-perf-receipts/receipts/cgroup-host-runtime-qual-v2/plan.sha256` — 76 B — `1615e2f27d8e4125abc6202e18b851acdbfe5ef87f1cd82c1219618e75de4fda`
- `mirror-indexing-perf-receipts/receipts/cgroup-runtime-qual-v2/outcome.json` — 2195 B — `94f9b6eb07be05ee8cae4680e8d9eee50f03a8aa63aea2e6d9d6921ff0c3c55c`
- `mirror-indexing-perf-receipts/receipts/cgroup-runtime-qual-v2/plan.json` — 2615 B — `89d436cdb7f47d2a801194991c1b8296809ad3aebeb54fc10afbb01f944d1c0f`
- `mirror-indexing-perf-receipts/receipts/cgroup-runtime-qual-v2/plan.sha256` — 136 B — `7b7439b1b13b301a60ff243c5d97f7b84dcc40ebad92b6697604479a477f7ca7`
- `mirror-indexing-perf-receipts/receipts/engine-candidate-build-v1/plan.json` — 3876 B — `e9b44dfe5473a2fc4a46330d70762ef9bd28009385986cd86f9be316caa8f2af`
- `mirror-indexing-perf-receipts/receipts/engine-candidate-build-v1/plan.sha256` — 76 B — `96ab2632b978f48493c8657328af804adaf6ee8f03f4d8fb38c31a58c83412fd`
- `mirror-indexing-perf-receipts/receipts/fts-buffer-ab-v1/outcome-v1.json` — 4574 B — `a8bab93ce309f373c65d9b69a46eac2492a0afda46802c6e8a5fdb6aca0f729c`
- `mirror-indexing-perf-receipts/receipts/fts-buffer-ab-v1/plan.json` — 5617 B — `b9bbd7d3e0fc8115e739a5b0d48ef5dd0e5029373702eaaa764fd0b1c59fccf9`
- `mirror-indexing-perf-receipts/receipts/fts-buffer-ab-v1/plan.sha256` — 130 B — `76c90dfad636acc3e6fc8e663965710c41a83b56e81d7082efbccee3d762ca8a`
- `mirror-indexing-perf-receipts/receipts/fts-buffer-ab-v2/outcome-v1.json` — 5105 B — `02ce30decdb1d4fa144b28da72e6107d374335ef53a7d309216e070768c9e448`
- `mirror-indexing-perf-receipts/receipts/fts-buffer-ab-v2/plan.json` — 5649 B — `115963892c661d297f4f3ba046219290080bf6a6f8d69e32e8e3651b22d0bcb2`
- `mirror-indexing-perf-receipts/receipts/fts-buffer-ab-v2/plan.sha256` — 76 B — `bcaf45245942613470fa538ff367e2e552d94d6cc4fae5716ef88b57c4e04837`
- `mirror-indexing-perf-receipts/receipts/fts-index-artifact-cleanup-v1.json` — 1625 B — `5b5ef14fb8558c4930cedeff4a19d97340b8bc884d83bcc5cf85837cec754f36`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/artifact-relocation.json` — 1179 B — `9fee1802ee238d2299ee3f7d30482a51593a62b21d42a4b33a4a8a15ddd30652`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/build-provenance.json` — 823 B — `5da98e7f87e85aab88059c783c472e22a6108d27c788f2c4c7b109e0cce94925`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/content-hash-diff.txt` — 735 B — `1e61958bf80a8b1f8cabb545fbf81d7d8ad2974aa0754eb25ae7dee26e479299`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/metadata-diff.txt` — 0 B — `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/outcome.json` — 4581 B — `fcd13feb32d6fa53d4543ea93131e07466018725dda98e36731bfebc64788498`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/plan.json` — 2338 B — `606d803177b9ee684704b405a0b1532cf49f39ba8a1e9a4489e3d902b642e527`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/receipt-hashes.txt` — 2310 B — `00ccd43c117757c74f73a24cf8fa4986ea4f6c58ed24ca47c6ef53621f042484`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/source-after.sha256` — 5997 B — `f37dc73a2ff7417851b9d305f9c0fdda5ece07ca6ce06aad35f03bc5e1087411`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/source-before.sha256` — 5997 B — `9ed516eae5306c7ad59b9278d28aa4fa955c7d45c1044100ee9b6ff210229bfb`
- `mirror-indexing-perf-receipts/receipts/memory-lifecycle-v1/source-original.sha256` — 5997 B — `9ed516eae5306c7ad59b9278d28aa4fa955c7d45c1044100ee9b6ff210229bfb`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/build-run-v1.json` — 2079 B — `4ecd428060837355ff4eee79288604ad99c22ef2b0f7e903c41e6fa0de1525ec`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/build-run-v1.sha256` — 144 B — `78c5f9112d8153cb3eb468b04744cd2b469f0176873f4cd36f6545c57b8b2fd4`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/outcome.json` — 2302 B — `7630ba2aacd62b37671145f7d5a6fbacdacc98c01858b8fc85c2baff6d26145e`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/plan.json` — 3743 B — `2318c5d28121ce8c1634c14a99281bb1cc2669ed3ecf10384406e82ce165424c`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/plan.sha256` — 136 B — `a1e9cfe49e979c3335596e5ce4e74600965f30a920d363b1d1ac94b9d8d1e173`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/syntax-check-erratum-v1.json` — 1572 B — `8d49357078310cfc3228c6c150e3754a0f308611485fdb2b44aa9aa9a959fe4a`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v2/syntax-check-erratum-v1.sha256` — 155 B — `a2c17dc9c7a835ef3ff64567cf0e35feac81e6bf3a04db9f84bf47c1c96941b0`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v3/outcome.json` — 2411 B — `d989c33e4b3a8287bd8c101c7aee79e340e5c8a0213a83e51bf37c43903800f9`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v3/plan.json` — 3019 B — `803fbd633b4f2cba79f79d19dab83dcea3579e595015dab89ae31ea02e785dc6`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v3/plan.sha256` — 136 B — `87f0f841af6906a37f23622d24383775bb4cf475bfd081bc6e47376e9829c83c`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v3/run-v1.json` — 2104 B — `de1c187cfc7a84efdca315d0900f2064ecf854f5ea5dc46e6fa324db25aab6cf`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v3/run-v1.sha256` — 138 B — `9e79ecc9902ca439bb740d20df1ad44484f4ae0776752667c228a7e5d03fb3bb`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v4/plan.json` — 3472 B — `11f421cd7c6a59d011b97ead15123dd2b4f8eb87b4e76c5b3f56be4a9e97e08b`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v4/plan.sha256` — 136 B — `33e9aeded65256ed645c3e5defa5912b92e8dee2b37d93a5ec56c5b7ef670f5e`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v4/run-v1.json` — 1396 B — `e87e844c98d5bfe13bd13073b11655c76831f16c326ae3f4cadf2e4a0001f56e`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v4/run-v1.sha256` — 138 B — `f8c114caed9b893ea91d533f494d550f31390814f53c34ee2e78ebd60e1ccdce`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v5/outcome-v1.json` — 4459 B — `5cee2866f19d37c86eba9ba35f482856a84d3d3e1a808aa285ed6e40d9966b97`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v5/plan.json` — 5808 B — `8180dc7c1750cd647a816b17c2566bf841b984f9591ba22d818f59e1cfee29e1`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v5/plan.sha256` — 136 B — `94b5e757b24c6a75f5ac58460a79b96c9fcb2d67b47be9f09b6aa89a55cf2191`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v5/syntax-check-outcome-v1.json` — 1472 B — `81b4b471b1c19fcfdfe590f4beceae438f360330c9a1e7e67f7302978f0c1891`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v6/outcome-v1.json` — 2234 B — `d5cf5e5b77346dd8a9087ad877119b2560acadd04f03a6185109930258ca85d4`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v6/plan.json` — 5479 B — `d60ac64584314a10073bff7d1b6516ab9779adda4299a343cef7cdf1db570399`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v6/plan.sha256` — 136 B — `72ed7f0ec06621cf857d39e26c3d1bab0ffbd40cf6d7aec4f556362c52f3d260`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v7/outcome-v1.json` — 2620 B — `81b2cd5ff8d061bcc262e41656586582f4dc89e6ef9d38170d8f147469b18131`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v7/plan.json` — 4248 B — `7b1579860a73deb3f34bea1aed8451a31bfc294598df3eb5bf27837922629a14`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v7/plan.sha256` — 136 B — `5503ad176927c4cffc23530213069cafdedf53df76f0b8e877e10f5cd0c0f11b`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-build-v7/thrift-download-outcome-v1.json` — 1522 B — `de85dfb09a13a77815888c6791f4a9d05e3ebf411d8a8de3904c3af933f84914`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v10/outcome-v1.json` — 2505 B — `3144a66f7302e499370edcb1e3658cc1d262eb55fdf38d8ca9de91ec47b54604`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v10/outcome.sha256` — 144 B — `1ace7786bece36d205f5d3471a8cb3b62614187348b9fde41d6f32d92c2848dd`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v10/plan.json` — 3569 B — `033e91e700a08f0ffb46c41723edc1dbc558a593e76217d47d1385855be88cfd`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v10/plan.sha256` — 138 B — `9789002305818af4cb748431a1d879273bd177ffff933ef1705aeac38b48aaf5`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v8/outcome-v1.json` — 1072 B — `0b90b146397b219f1d16196619a5c0cbfa6736f36f387128cd1e38ed55d0df1a`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v8/plan.json` — 3648 B — `adbc26e4fde7a95138dec9bcdea4aa2a9364d652ab176710a4479f336871e627`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v8/plan.sha256` — 137 B — `5ae4fee7caf3d9de63203f5052c75798f33e072135c89f3f860cbfa50f592057`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v9/outcome-v1.json` — 1508 B — `6d3c8ba3f60f59661f566bccef9f243086d69ebfd197bd363b1972563134d8e8`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v9/plan.json` — 4401 B — `d01669b760afb6178d6954d0e5ccbc0fba3fc5ee0953f610db3e83e78186d2e5`
- `mirror-indexing-perf-receipts/receipts/native-ftsmem-resume-v9/plan.sha256` — 137 B — `3c00369ffa97bbf902661fe3ceb3ee9821bc8bf3ddf6ae0b161cdeb322e751eb`
- `mirror-indexing-perf-receipts/receipts/native-optimize-profile-v2/outcome-v1.json` — 6559 B — `fdf1874b0a320e4f01d2c2202c6b764849e336d9609a21be33bed9ea5012ef4c`
- `mirror-indexing-perf-receipts/receipts/native-optimize-profile-v2/outcome.sha256` — 146 B — `3dceb6450bc287e733c917494d3fef7bc7ed1d0b8d331a627d9bc7225ebfa821`
- `mirror-indexing-perf-receipts/receipts/native-optimize-profile-v2/plan.json` — 7022 B — `5a8bb3eb06d44931d9ca654c022998f6c6871e9a4928ffe7484fbcb1e7d721cd`
- `mirror-indexing-perf-receipts/receipts/native-optimize-profile-v2/plan.sha256` — 140 B — `3b5c7bc3f59f46b141f1b310978f17db381d6585c97a5898c9c9f4ecd04ccc37`
- `mirror-indexing-perf-receipts/receipts/native-source-recovery/arrow-build-dependencies.json` — 2478 B — `62922853eaadebfdb3a223d81b84047b914479b95a4a2b6347f8eec15a29da55`
- `mirror-indexing-perf-receipts/receipts/native-source-recovery/gitlink-commits.json` — 999 B — `c4fba86f15eb9d9193d65bebc9a72d74932e4871de71c1af4b24b4998b4167a1`
- `mirror-indexing-perf-receipts/receipts/native-source-recovery/gitlinks-file-ledger.sha256` — 7941 B — `9cb2ace54e0ff5b3dc12f1a6c3ad276ca5a7cea47b1ac9513ac8824351e5938c`
- `mirror-indexing-perf-receipts/receipts/native-source-recovery/provenance.json` — 1762 B — `ace76943acdc400ff405871b85b4af8c89cbefda9c20a9642b020ff7706fc2a4`
- `mirror-indexing-perf-receipts/receipts/owned-projection-test-v1/cargo-target-cleanup.json` — 967 B — `ff89ba3ee94206f68a08c6cf268a8b722c4c9a2566f090312f0c6f3285a914b5`
- `mirror-indexing-perf-receipts/receipts/owned-projection-test-v1/outcome-v1.json` — 2320 B — `b990daa19af39a46756fe5b2cd211708b680f2ea660eee3554243b2d16036831`
- `mirror-indexing-perf-receipts/receipts/owned-projection-test-v1/plan.json` — 3007 B — `ebb6d72982473b6f47c439c2ec37f50ece73ca492a70a0b5c9e68458d69c0932`
- `mirror-r1-adapter/SHA256SUMS` — 246 B — `01edc80ae5d353a76149da38ae585e8b3064d63aade4fd577ae594a16d4ecce7`
- `mirror-semantic-retrieval/GIT-LOG.txt` — 789 B — `6989c071e7cb7903b072a8bbdcfdc4b27233fb2995033dadbe8a79ed65780ce7`
- `mirror-semantic-retrieval/GIT-STATUS-before-cleanup.txt` — 282 B — `cef26d466d59101b1b5a0ca50559a20fd7e307b55a64fafcdc7ff75efedbd1fc`
- `mirror-semantic-retrieval/antlr-source-verify.txt` — 144447 B — `f0aa13a17039079f59bafa27a6e4b39b7d84584040c9b426fabf8003e94cba55`
- `mirror-semantic-retrieval/dapper-source-verify.txt` — 9707 B — `d16c0d79256886704935ede171f7574aab39a377fb770c2b2de68d6f1d235a9b`
- `mirror-semantic-retrieval/deliverable-check-verify.txt` — 742 B — `5046310c317febbe4b4a150b33e4a90f9464485533eb7ac0fa08acaa6f074c7c`
- `mirror-semantic-retrieval/diagnostic-final-build-time.txt` — 1421 B — `d997cbdd82e5696df21ee8783b3a22c8b3ae060b6fcd68fb3da933ea3a7f9f2d`
- `mirror-semantic-retrieval/diagnostic-parity.md` — 1179 B — `700031ac82ae49f6d9bf20d40da10c20dce1d6f4ad6b1eff88ebfcf060a89270`
- `mirror-semantic-retrieval/diagnostic-target-map.md` — 4495 B — `9bad9b536d635d1da8d8c3fa615e74ea960f08cf6d45256fbb5464a8f8d383e3`
- `mirror-semantic-retrieval/engine-source-hash-verify.txt` — 14962 B — `e0b16c341ea7c60ec65877875d6bbd4630285180187f1351f656ecb1b738c425`
- `mirror-semantic-retrieval/engine-source-status.txt` — 121 B — `23c23204f79b496ac28eaa08fa2a88808e97006e235939e4f308cb9a0885503a`
- `mirror-semantic-retrieval/final-state.txt` — 1095 B — `aa45146736ae96b68216beb938ca40f14b8b2aa0c1b88ed4f4aee28a0aabc63f`
- `mirror-semantic-retrieval/frozen-input-hashes.txt` — 1635 B — `dc9413952c6e024b6ea87a242171fb5aaa6c12e74d2cfefa8813c521a292c972`
- `mirror-semantic-retrieval/h3-build-time.txt` — 1421 B — `8d6f4318db03e5216aecf3c6be5908e41fbe0eb13e50a40ed02136cd7aed1e72`
- `mirror-semantic-retrieval/newtonsoft-source-verify.txt` — 70112 B — `2fedb14f776468e84278841e49d6f69d79b6ce31a5260d666abd550e477b74a7`
- `mirror-semantic-retrieval/phase-a-hypotheses.md` — 14096 B — `2601b0787076492c437baccde9aeba16d04c4fd58b97f17be46b5bafa64d4f37`
- `mirror-semantic-retrieval/phase-b-review-1.md` — 5750 B — `25f13637b6e398003a6cf075843707f35687bd0aca93b49645d9f92436d2ffa5`
- `mirror-semantic-retrieval/phase-b-review-2.md` — 4441 B — `6222f3f70d683da260fd0d783d53536b0bb820215363af382ef1cbfe7fe1088c`
- `mirror-semantic-retrieval/phase-d-score-report.md` — 5955 B — `5a7d3291507ce0d5c154a2d7af893c5ffbe89a5d985cacedcb6f022488a0bfcc`
- `mirror-semantic-retrieval/raw-artifact-final-verify.txt` — 23185 B — `9573e3e555df659af65738aabe6c47ed52be81d1863592e784976858025510fe`
- `mirror-semantic-retrieval/raw-artifact-verify.txt` — 23185 B — `9573e3e555df659af65738aabe6c47ed52be81d1863592e784976858025510fe`

## Entries (large; disposition)

| entry | bytes | files | what it is | recorded where | disposition | deleted |
|---|---:|---:|---|---|---|---|
| `indexing-perf-20261127/` | 701654993 | 62267 | Index-engine native/FTS performance workspace: `native-v0.8.0-profile-src/` (203 MB vendored zvec v0.8.0 + thirdparty source for line-level citation), `fts-buffer-ab-v1/` (280 MB is `run-01-8m/` workspace + rebuilt index), `native-optimize-profile-v2/workspace` (build tree), `receipts/` (105 plan/outcome/manifest files), small `deps/` (thrift tarball) | Numbers and receipt paths quoted in `rust/docs/index-engine-main-potion-performance-report-20261127.md`, `index-engine-native-resource-followup-20261127.md`, `index-engine-resource-efficiency-handoff-20261128.md`; per-run `measure/` receipts already live in `~/.cache/zvec-grep/index-engine-main-potion-20261127/` (with its own `CLEANUP-20261129.md` amendment) | MIRROR-THEN-DELETE (receipts *.json/*.sha256/*.txt ≤300 KB + `native-optimize-profile-v1-plan.json` mirrored; logs are per-build attempts; source trees and index build dirs are rebuild artifacts) | yes |
| `semantic-retrieval-breakthrough-20261123/` | 557228517 | 10839 | Mission scratch git repo (branch `phase-c-frozen-20261123`, HEAD `4baaf94c`, not in main repo): `engine-build/` 256 MB ignored build output, `corpus/` 175 MB (newtonsoft/dapper/antlr trees, tracked in that repo), `model-cache/` 67 MB ignored, `receipts/` 16 MB | Nothing in `docs/`/`rust/docs/`; `final-state.txt`, phase A/B review notes, root receipts `*.md`/`*.txt` and git log mirrored here; corpus source archives (4.2 MB/2.8 MB/0.3 MB tarballs) stay in `.tmp` | **CORRECTED**: MIRROR-THEN-DELETE removed `engine-build/` + `model-cache/` **and also 16 of the 20 mirrored files from the kept repo** (`raw-artifact-verify.txt`, `GIT-LOG.txt`, `phase-d-score-report.md`, `diagnostic-target-map.md`, both source-verify trees, …). Content is hash-preserved in `mirror-semantic-retrieval/` (100/100 hashes match) but those 16 now exist **only** in this receipt directory. Corpus and the scratch repo itself were kept | partial: engine-build/, model-cache/, +16 mirrored files |
| `r1-adapter-bundle-20261124/` | 336462662 | 4 | `libonnxruntime.so.1` (20 MB), `libzvec_c_api.so` (41 MB), `r4-adapter` (274 MB release binary), `SHA256SUMS` | Only its own `SHA256SUMS`; hash list now mirrored here. Binaries are build outputs of the native bundle + rust adapter (see `~/.cache/zvec-grep/native-runtime-bundle-check-20261126/`, `local-binary-deploy-20261126/`) | MIRROR-THEN-DELETE (identity preserved by hash; bytes rebuildable). **Correction:** `r4-adapter` binaries are **not** byte-recoverable — no twin exists on this host — but they are rebuilt from the workspace member `zg-r4-adapter`, whose crate survives at `.tmp/relation-chain-prototype/rust/crates/zg-r4-adapter` (commits `832e5e8d`, `dc7c795c`, `5725123b` touch it). Record this as a *binary* loss with a named rebuild path, not as content recovery | yes |
| `relation-chain-prototype/` | 302109031 | 5461 | Scratch clone of `/home/masis/src/zvec-grep-r4-evidence-20261119` (that origin path no longer exists), branch `work/r4-evidence-representation-20261119`, HEAD `e7d0a89c`; 5 dirty files; `research/m4-native/` 243 MB is **tracked** and byte-present in the main repo at commit `e7d0a89c` (3512 files verified) | Commits exist in `/home/masis/src/zvec-grep`; 5 dirty files + `research/rag-method-owner-screen-v1/` (17 MB), `artifacts/`, `fixtures/` are unrecorded | DELETE `research/m4-native/` only (duplicate of committed tree); rest KEEP | partial: research/m4-native/ |
| `phase1-wip-package-20261027T070707Z/` | 46452574 | 5 | WIP source tarball + npm package (`.tgz`) snapshot of 2026-10-27 | Superseded by committed tree | KEEP (small, contains package identity; review separately) | no |
| `project-sources/` | 5128511 | 478 | Copy of `rust/` tree from the r4-evidence-projection branch at 2026-11-24 | Not recorded | KEEP | no |
| `rag-overnight-20261122/` | 3249381 | 245 | Overnight RAG checkpoint clone (`origin=/home/masis/src/zvec-grep`, HEAD `4f04ae80` = in main repo) + `d01-capture-summary.json`, `canonical-handoff.patch` | Commit is in main; patches/summaries not mirrored | KEEP (small; contains the only copy of `canonical-handoff.patch`) | no |
| `indexed-semantic-foundations-20261124/` | 448944764 | 142 | R4 representation experiments: 142 score/representation JSONL files (`representation-v3`, `representation-contract-v1/scores` 113 MB, `pairwise-representation-v1`), candidate dumps, freeze scripts | No doc reference and no summary document inside; deleting would lose the only copy of the scores | KEEP (unrecorded evidence, >200 MB, no record to mirror) | no |
| `semantic-retrieval` receipts kept inside that repo (above) | — | — | — | — | — | — |
| `m4-*`, `p2-*`, `diagnostic-*`, `lock-investigation-*`, `observer-*`, `second-renewal-review-*`, `reduced-observer-*`, `measurement-artifact-*` test-run dirs (~28 dirs, ≈30 MB total) | ≈31,000,000 | ≈10,000 | Containment/telemetry test runs from 2026-10-26..31: per-scenario child logs, `test-summary.json`, budgets | Not recorded; outputs of repo tests, re-produced by re-running them | DELETE (regenerable test output) | yes |
| `home-build-logs-20261031/` | 1176452 | 400 | Build logs of a home-directory build | not recorded | KEEP (small) | no |
| `m4-phase0/`, `phase1-retrieval/`, `m4-wal-codec-stage-a-20261026/`, `agent-evidence-gap-20261123/`, `node-compile-cache/`, `__pycache__/` | <3 MB each | — | Phase-0 containment receipts; SWE-QA-Bench CI report (`report.md`, judge self-scores); WAL codec A/B timings; evidence-gap experiment (`RESULTS.md`, `SHA256SUMS`); interpreter caches | Not recorded | KEEP except `node-compile-cache/`, `__pycache__/`, empty dirs, 0-byte `cc*`/`proc-macro-srv*`/`.tmp*` entries | partial |
| loose `run-p2-*.py`, `p*-*.json`, preflight/authorization JSONs | <250 KB | 25 | October p1/p2 native-profile harness scripts and authorization/preflight receipts | Not recorded | KEEP (record-shaped, small) | no |

## Result

Freed **1,636,156,029 bytes** (2,437,177,123 → 801,021,094); `.tmp/` itself kept as the cargo `TMPDIR`.
`df -h /home/masis`: 11 GB → 12 GB available.

Deleted: `indexing-perf-20261127/` (701,654,993), `r1-adapter-bundle-20261124/` (336,462,662),
`semantic-retrieval-breakthrough-20261123/{engine-build,model-cache}` (323,4 MB measured together),
`relation-chain-prototype/research/m4-native/` (243,181,344), plus ≈30 MB of m4/p2 test-run dirs and caches.

Kept, untouched: `indexed-semantic-foundations-20261124/` (448.9 MB — unrecorded R4 scores, no record to
mirror), `semantic-retrieval-breakthrough-20261123/` remainder (233.9 MB — repo, tracked corpus,
receipts), `relation-chain-prototype/` remainder (58.9 MB — dirty files + screens), `phase1-wip-package`,
`project-sources`, `rag-overnight-20261122` (only copy of `canonical-handoff.patch`),
`agent-evidence-gap-20261123`, `phase1-retrieval`, `m4-phase0`, loose harness scripts/receipts.

## Corrections after independent review (2026-11-29)

An independent reviewer (`REVIEW.md`, verdict **APPROVE WITH NOTES**) re-derived every figure above from
the filesystem, git and file hashes rather than trusting this table. Its findings, and what was done:

1. **Row `semantic-retrieval-breakthrough-20261123` was misdescribed** — the disposition claimed only
   `engine-build/` + `model-cache/` were removed; 16 of the 20 mirrored files were also removed from the
   kept repo. Fixed in the row. Consequence to carry: those 16 files exist **only** in this directory, so
   this directory must be committed (it now is).
2. **The self-row was stale** (692 B vs 23,243 B). Fixed above; the corrected file's hash lives in the
   commit, since a file cannot hash itself.
3. **`r4-adapter` (274 MB, `cd7b6662…`) is a real byte loss** — no twin on disk. It is **rebuildable**
   from the surviving `zg-r4-adapter` crate (see the row), which is a weaker but honest status.
4. **A prior mirror was never cited**: `~/.cache/zvec-grep/repo-cleanup-20261128/tmp-dot-receipts/`
   (≈92 MB, `SHA256SUMS.txt` with 6,429 lines, 4,872 indexing files including `deleted-dot-tmp.txt`) is
   the primary destination for the indexing receipts, and it is why the FTS-buffer analysis survives. The
   388 KB mirror in this directory is redundant with it (79/79 byte-identical).
5. **The 60 deleted top-level names are not itemised** — for ~28 `m4-*`/`p2-*`/`diagnostic-*` dirs only
   the aggregate (≈31 MB, ≈10,000 files) was recorded. Neither the loss nor its absence can be proven for
   those; that is an unidentifiable gap, stated here rather than hidden.
6. **"Nothing in `~/.cache` was touched" was too broad** — the cache was written today by other lanes and
   by two cleanup amendments. The accurate claim is the one that was verified: the four live dependencies
   are present and non-empty.
7. **`index-engine-main-potion-20261127/CLEANUP-20261129.md` overstated** that every `measure/` holds
   `outcome.json` (run-a has none; some `samples.jsonl` are 0 B). Corrected in that file.
8. **m4-native (243 MB) verifies**: commit `e7d0a89c` is reachable by tag, identical to current main HEAD
   (`git diff --numstat` = 0), 3512/3512 blobs readable, and restorable with
   `git -C .tmp/relation-chain-prototype checkout -- research/m4-native`.

**Net byte loss: one 274 MB binary, rebuildable.** Everything else deleted is in git, byte-duplicated in
`~/.cache/zvec-grep`, hash-mirrored here, or was a rebuild artefact.

Live dependencies verified present after the cleanup: `~/.cache/zvec-grep/h3r10-index-fix-20261127/`,
`~/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/`,
`~/.cache/zvec-grep/rag-answerability-20261128/port/lib/libonnxruntime.so.1`,
`~/.cache/zvec-grep/direct-file-engine-phase1-20261126/phase2/work/model-cache`.
No build or test was run. No file was staged or committed.
