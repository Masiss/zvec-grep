# Primitive probe execution receipt

The isolated audit probes were rerun on 2026-12-27 with rustc 1.98.0
(88d9e12ae 2026-08-18). These are primitive probes, not product-level tests.

| Probe artifact retained in /tmp | SHA-256 | Result |
|---|---|---|
| limit_overflow_debug | d46e3c8dd529fe9045e1d2503882338d448ba8e8baccdb01241c01efcd71f29f | exit 101; multiplication overflow panic |
| limit_overflow_release | b0eaf5db2ecfb0ca93b578695323e60830e04313f587c8785bc9ffb0a8d38df5 | limit=3689348814741910324 target=50 |
| mtime_digest | 327ec53a3a43ef8ffc5896e6c080a0b014edf68f82b6e437f55c9acf5f382404 | None="0" Some(0)="0" equal=true |
| path_digest | e74d3bf654ad51072d457ebc528098bd3d5310d28ee83fc0502298dfe265a7a2 | two distinct Unix paths display identically; canonical_equal=true |

Original probe executables remain at
/tmp/source-audit-zvec-f20d7b5-report/probes/. Their sources and the
expected/extracted snapshot path lists are copied alongside this receipt.
