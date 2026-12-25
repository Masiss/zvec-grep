# Potion rerun scratch cleanup

Removed the task-created generated source/index and copied Potion model tree at `scratch/` after the run completed and the daemon was stopped.

- Apparent scratch bytes before removal: 54,300,709
- Filesystem available before: 28,906,672,128 bytes
- Filesystem available after: 28,906,672,128 bytes
- The filesystem availability sample did not change; do not infer 54.3 MB of physical space reclaimed from the apparent tree size.
- Preserved: all JSON/JSONL measurements, query output, stage profiles, host/process snapshots, hashes, runner scripts, and reports.
- No installed runtime or canonical index was changed.
