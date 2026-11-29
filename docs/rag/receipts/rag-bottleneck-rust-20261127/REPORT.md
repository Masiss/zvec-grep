# Rust bottleneck lane report — A1 same-entity source continuation

Verdict: **KEEP offline; not production approval.**

## Root cause

Held-out v1.3 corrects benchmark boundary/doc-comment defects before arm design.
The only remaining Rust miss is HR04. Its gold is fully present in the pool as two
same-entity fragments. The second fragment adds 598 bytes after overlap clipping,
but rank 261 is reached after 24,571/24,576 bytes are used. This is a selection/
budget continuation loss, not representation or ranking-score loss.

## Preregistered arm

A1 attaches at most one same-entity/path/SHA companion to each selected parent
when it overlaps or is adjacent and adds 1..1024 uncovered bytes. The companion is
processed immediately; no recursive companion, query/gold feature, cap change or
score change is used. See `PREREGISTRATION-ARM-1.md`.

## Results

| Dataset | All-gold C0 → A1 | Exact spans C0 → A1 | Macro precision C0 → A1 | Mean tokens C0 → A1 |
|---|---:|---:|---:|---:|
| Held-out v1.3 Rust | 7/8 → **8/8** | 9/10 → **10/10** | .088458 → **.091497** | 7872.125 → 7872.125 |
| Development Rust | 2/12 → 2/12 | 7/30 → 7/30 | .035356 → .035358 | 7873.167 → **7852.917** |

- HR04 becomes all-gold; no held-out or development C0 all-gold case is lost.
- R10 remains 3/3 and R09 is unchanged.
- Seven held-out packs and nine development packs change; HR07/R02/R09/R10 are
  unchanged. Changes are continuation insertions/reordering, not index or source
  mutation.
- Control selector parity: **20/20** ordered selected-interval cases.
- Independent parent audit: 40 baseline/arm packs, zero content/hash/bounds/cap/
  overlap errors; exact, precision and token counts match the saved scorer.
- Protected-input mutations: **0**.

## Limitations

- Offline replay only; no engine port, runtime flag, p95, production deployment or
  held-out Rust population beyond these eight cases.
- Development exact/all-gold does not improve; the gain is held-out HR04.
- A1 changes several packs even where quality is neutral. A production port must
  preserve default-off parity and test selector ordering, caps and companion
  eligibility in Rust.
- No second arm or constant tuning was run.

Artifacts: `GATES.json`, `ROOT-CAUSE.md`, `PREREGISTRATION-ARM-1.md`,
`audit/PARENT-AUDIT.json`, `audit/control-parity.json`,
`audit/protected-input-hashes.json`, `ledgers/A/`, `packs/A/`, `scores/`.
