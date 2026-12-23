# B1 rank-view code verification logs

These raw logs are from serial runs in this worktree, using `.tmp/build/round21-sdk` (`libzvec_c_api.so` SHA-256 `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`).

- `job-315.log`: initial compile caught a missing `SearchStorage` import and one unused import; fixed.
- `job-321.log`: next compile caught test visibility and a procfs helper lifetime issue; fixed.
- `job-324.log`, `job-331.log`, `job-351.log`: focused rank-view parity test passed; `job-351` is the latest binary with the deterministic synthetic snapshot marker.
- `job-334.log`: storage fixture test used an unreserved `FileId(1)`; fixed to the first reserved ID.
- `job-337.log`: storage compact-loader parity, missing-data, and interruption tests passed (1 + 1 + 10).
- `job-338.log`: indexed-search subset exposed the old one-load assertion, which no longer described projection plus selected-only hydration; assertion updated.
- `job-342.log`: updated two-stage integration test passed.
- `job-343.log`: complete indexed-search subset passed (61 passed, 2 ignored).

The predeclared synthetic probe subsequently passed on a fresh preflight (attempt 3): full-hit max RSS 1,015,544 KiB versus compact 452,048 KiB (−55.49%); measured interval +0.279%; exact result hash. The 128-file index hash and stable metadata snapshots matched before/after both runs. See `../summary.md` and the root raw receipts. Attempt 1's required synthetic snapshot-hash failure and attempt 2's below-threshold preflight are retained as historical attempts. This remains one fixed-order synthetic pair, not a production qualification.
