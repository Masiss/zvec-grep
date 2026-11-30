# L3/h1 runner provenance note

`run-l3-d50-rerun.py` is the byte-for-byte copy of the script that was executed (`.tmp/l3-d50-rerun.py`, SHA-256 recorded in `run-manifest.json`). Its docstring contains one stale historical scratch-path sentence mentioning `.tmp/ft-dumps` and `.tmp/ft-packs`; the actual `DUMPS` and `PACKS` constants used for this run point to `/home/masis/src/zvec-grep/.tmp/l3-d50/dumps` and `/home/masis/src/zvec-grep/.tmp/l3-d50/packs`. The runner file is retained unmodified so its hash remains faithful to the run.

Raw dumps and packs were copied to `/home/masis/.cache/zvec-grep/l3-h1-delivery-20261130/raw` (481 files, 366,684,972 bytes). `raw-artifact-manifest.json` records each file's SHA-256; its own SHA-256 is in `run-manifest.json`.

The executed binary hash is recorded. High-reasoning review narrowed the likely build-time HEAD to `00ee48cd` using binary/rlib mtimes and verified an empty `rust/` diff to reviewed `c5051e38`, but exact build commit/compiler remain unattested. The runner inherited `os.environ`; the effective child environment and benchmark hashes were not captured. `input_provenance.current_hashes_at_receipt_reconstruction_only` records hashes computed after the run, not historical execution proofs. Wall time was not captured.
