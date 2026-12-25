from pathlib import Path

root = Path(__file__).resolve().parents[5] / "unused"
# The workspace location is passed explicitly by the shell caller.
import sys
root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
(root / "Cargo.toml").write_text('[package]\nname = "app-lifecycle-probe"\nversion = "0.1.0"\nedition = "2024"\n')

domains = ["auth", "storage", "search", "daemon", "cli"]
topics = [
    "account authorization and credential rotation policy validation",
    "persistent storage segment compaction and record lookup",
    "semantic search query routing and result ranking",
    "workspace watcher lifecycle and background refresh scheduling",
    "command-line argument parsing and server configuration",
]
files = []
for i in range(120):
    domain = domains[i % len(domains)]
    topic = topics[i % len(topics)]
    d = root / "src" / domain
    d.mkdir(parents=True, exist_ok=True)
    p = d / f"component_{i:03}.rs"
    lines = [
        f"//! Component {i:03}: {topic}; workspace lifecycle test fixture.",
        "use std::collections::HashMap;",
        "",
        f"#[derive(Clone, Debug)]\npub struct Record{i:03} {{ pub id: u64, pub label: String, pub enabled: bool }}",
        f"#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub enum State{i:03} {{ Ready, Pending, Failed }}",
    ]
    for j in range(8):
        lines.extend([
            f"/// Resolve {topic} for record {i:03}-{j:02}; preserve audit history and freshness.",
            f"pub fn resolve_{domain}_{i:03}_{j:02}(items: &HashMap<u64, Record{i:03}>, id: u64) -> Option<Record{i:03}> {{",
            "    items.get(&id).filter(|record| record.enabled).cloned()",
            "}",
            "",
        ])
    if i < 6:
        lines.extend([
            f"/// APPPERF_MODIFY_OLD_{i:03}: retain the old workspace refresh behavior.",
            f"pub fn refresh_before_change_{i:03}() -> &'static str {{ \"APPPERF_MODIFY_OLD_{i:03}\" }}",
            "",
        ])
    p.write_text("\n".join(lines))
    files.append(p)

# Six files are present in the initial corpus and later deleted incrementally.
delete_dir = root / "src" / "maintenance"
delete_dir.mkdir(parents=True, exist_ok=True)
for i in range(6):
    p = delete_dir / f"retired_{i:03}.rs"
    p.write_text(
        f"//! APPPERF_DELETE_CANARY_{i:03}: retire obsolete workspace maintenance route.\n"
        f"pub fn retired_maintenance_route_{i:03}() -> &'static str {{ \"APPPERF_DELETE_CANARY_{i:03}\" }}\n"
    )
    files.append(p)

(root / ".initial-file-count").write_text(str(len(files)) + "\n")
print(f"initial_files={len(files)} initial_rust_files={len(files)-1}")
print(f"generated_bytes={sum(p.stat().st_size for p in files)}")
