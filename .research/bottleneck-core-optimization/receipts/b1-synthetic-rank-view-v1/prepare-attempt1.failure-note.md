# Preparation attempt 1 — fixture invariant failure

The first preparation process exited 101 before writing any entity rows. `FileRecord::new` rejected the synthetic indexed file because `FileSnapshot.content_hash` was `None` (`ZG.ENGINE.INVALID_ARGUMENT: indexed files must have a content hash`). Raw stdout/stderr/time and exit status are preserved beside this note. The generated partial directory was created only after a preflight confirmed the path did not exist; it is task-local and will be removed before retry.

Correction before measurement: populate the required hash field with a deterministic synthetic marker, and record that it is not a hash of real source bytes. Entity payloads, IDs, route overlap, and rank limit are unchanged. No retrieval condition was run and no result was observed.
