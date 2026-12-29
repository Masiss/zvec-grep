# Preregistration erratum — exact visible payload parity

**Date:** 2026-12-30 · written before final same-binary paired verification.

The first corrected comparison matched dispatch identities, candidate deltas, selected passage identities/ranges, visible marker outcomes and rendered byte counts. It did not retain a digest of the full rendered payload. To meet the frozen parity gate, the test-only release harness now records SHA-256 of canonical rendered text and can bypass the private cache for a matched control. The bypass is compiled only under cfg(test); it is not a runtime option. Final acceptance requires equal hashes and stable work/output fields between cache-off and cache-on arms on the same pinned snapshot.
