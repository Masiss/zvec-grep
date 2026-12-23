# Preparation attempt 2 — resource gate blocked

Preflight was captured at 2026-12-23 18:55:28 +07. No preparation process was launched. `MemAvailable` was 3.3 GiB, below the frozen 4 GiB minimum. The other recorded gates passed at that instant: `/home` had 51 GiB free, memory PSI `full avg10` was 0.00%, and I/O PSI `full avg10` was 0.29% (<0.5%).

Required recovery condition: a fresh preflight with `MemAvailable >= 4 GiB`, `/home` free `>= 20 GiB`, and memory/I/O PSI `full avg10 < 0.5%`. Do not retry automatically or lower the frozen threshold. The task-local fixture path was absent; no dataset or retrieval result was created.
