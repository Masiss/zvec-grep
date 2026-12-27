# Executable probes

These probes are intentionally standalone and use only the pinned-source expressions under investigation. They do not build or link the product.

- `limit_overflow.rs`: exact recall-target multiplication from `recall.rs`; debug and overflow-checks-off outcomes are recorded in F01.
- `mtime_digest.rs`: exact `Option<u64>::unwrap_or_default()` timestamp normalization from `freshness_probe.rs`; collision output is recorded in F02.
- `path_digest.rs`: demonstrates that two distinct Unix path byte sequences can share the same lossy `Path::display()` string; output is recorded in F02.

Commands are included verbatim in each finding. Product-level Cargo integration probes were blocked because the snapshot has no native zvec SDK or verified ORT runtime in the isolated environment; the default build hooks acquire these artifacts and no network/download was used.
