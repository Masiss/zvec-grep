# Focused native regression — 0123 fresh-stage IDMap fast path

- Source test: `tests/c/c_api_test.c::test_fresh_staging_publish_gate` from the pinned native source tree used for SDK round70.
- The runner builds a temporary copy of that C file with only this test called from `main`; it links against the round70 0123 SDK and executes with the candidate SDK first in `LD_LIBRARY_PATH`.
- Coverage in this one test: fresh miss, pending duplicate replacement, staging reopen, illegal delete/duplicate input, repeated finish, rejection of late writes, publication gate, and read-back after publication.
- Result: **1 test, 1 passed, 0 failed**.
- `loader.log` shows glibc resolving and initializing `libzvec_c_api.so` from `.tmp/build/round70-native-0123-sdk/libzvec_c_api.so` (not Cargo's stale debug copy).
- This is a focused C API regression, not the complete native C API suite. The serial `zg-engine` suite was separately run with the same exact mapped SDK (914 passed, 0 failed, 33 ignored).
- `run-focused-c-test.sh` regenerates the temporary test source and is reproducible while the pinned source tree and SDK remain available.
