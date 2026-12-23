# Campaign stop — runtime/resource limitation

- Stop timestamp: 2026-12-23T19:46:10+07:00
- Campaign start: 2026-12-23 16:06:54 +07
- Actual campaign budget consumed: 3h 39m 16s
- Original absolute hard stop: 2026-12-23 20:06:54 +07
- Budget remaining but unused at stop: 0h 20m 44s; the campaign did not exhaust its wall-clock budget. No reset was made.
- Stop condition: runtime/resource constraints prevented another safe measurement. The latest captured preflight (19:44:19 +07) had `MemAvailable=5.3 GiB` but I/O PSI `full avg10=0.61`, above the campaign `<0.5` gate. Earlier at 19:32, `MemAvailable=2.3 GiB` was below the 4-GiB floor. No further preflight polling or canonical query was attempted.
- Canonical E2E: not launched; the existing release `runtime_starvation` binary hash was the pre-candidate `96bc0461…`, so it could not verify B1. Canonical dataset/index was not copied; only the frozen manifest identity was checked.
- B1: synthetic-only qualification, atomic research commit `3fd595140d7277491affa441534845d61196b9ca`; max RSS −55.49%, interval +0.279%, exact output hash, stable synthetic index hashes/metadata. No production claim.
- B2: source reprofile and resource-gated native file-seal plan committed as `e34ea60fc912cf0edaa4fd0acfb149ad2bed54ff`; no B2 source change or fixture/run. Prior Rust-window-flush experiment remains NO-GO.
- Final verification: `cargo fmt --all -- --check` passed; focused correctness results and raw outputs are in the B1 receipt. Main stayed at `da31f43652ae9fa556d5cb739342d1e9939a1c85`; no merge/push/production changes.
