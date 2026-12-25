# Build/scratch cleanup result — 2026-12-25

Pre-removal inventory: `cleanup-inventory-20261225.txt`. Checks found no live process mappings and no active config references for the old round SDKs. The candidate binary uses `$ORIGIN` RUNPATH and was built against the preserved round62 SDK. The source checkout under `round11-native-source` was retained; only its stale `build-native` output was removed.

Removed:
- Task-created 0128 scratch tree (generated workspaces + copied model cache): 553,472,663 bytes.
- Obsolete `.tmp/build/round*-sdk*` directories except `round62-zero-copy-ipc-testfix-sdk`: 1,595,687,079 apparent bytes.
- `.tmp/build/round11-native-source/build-native`: 1,651,386,864 apparent bytes.

Preserved:
- `.tmp/build/cargo-target` (active candidate/verification target; 34,861,861,070 bytes at pre-cleanup audit).
- `.tmp/build/round62-zero-copy-ipc-testfix-sdk` (current native SDK; 38,955,374 bytes).
- `.tmp/build/round11-native-source` patched source checkout and Git history, excluding only `build-native`.
- All raw profile, stage JSON, hashes, scripts, reports and state notes under `.research/`.
- Canonical Ricons index and installed runtime (untouched).

The filesystem reported 25,601,585,152 bytes available before and 28,921,974,784 bytes after cleanup: **3,320,389,632 additional available bytes**. Actual free-space change differs from apparent directory sizes because of filesystem block accounting/deduplication. Verification after cleanup confirmed the round62 SDK, candidate binary and patched source checkout remain, only round62 is left among round SDK directories, and the 0128 scratch tree is absent.
