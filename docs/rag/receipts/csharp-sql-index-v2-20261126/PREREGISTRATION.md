# Preregistration — C# SQL index v2

Date: 2026-11-26. Owner-authorized isolated reindex; frozen v1 is not modified.

## Hypothesis

The frozen C# index excludes SQL (`included_formats: ["csharp"]`) while gold
contains SQL spans. Rebuilding an isolated index with `csharp,sql`, same corpus,
same model and unchanged C0 ranker/selector will restore those candidates and
improve C# exact/all-gold evidence.

## Frozen inputs

- Source/cases: `fragment-coordinate-repair-20261126/final/frozen/csharp-*`.
- Isolated copy: `work/csharp-corpus`; old copied index removed before build.
- Binary: clean `zg-6b6f294`.
- Model cache: `rust-rag-20261126/model-cache`, `local/potion-code-16m-v2`, CPU.
- Hashes: `INPUTS.sha256`, `csharp-source.sha256`, `model.sha256`,
  `binary.sha256`.

## Index build

```bash
zg --index --embedding local/potion-code-16m-v2 \
  --model-cache /home/masis/.cache/zvec-grep/rust-rag-20261126/model-cache \
  --device cpu --type csharp --type sql --mode direct
```

No source, gold, model, ranker, selector, resolver or delivered cap changes.
Expected size is the prior ~82 MiB index plus two small SQL files; abort if free
disk drops below 5 GiB or the new index exceeds 2 GiB.

## Required build checks

- Manifest scan includes both `csharp` and `sql`.
- Index generation is new and recorded.
- Both SQL gold files are discoverable/indexed.
- Source/model/binary hashes unchanged.
- Coverage is 100% or all skips are explained.

## Evaluation

Run the unchanged G1K4 C0 command on all 12 C# cases against index v2. Rust is
unchanged and is not rerun. Compare with frozen C# C0 v1, noting that coverage
changed.

Gates:

- Zero pack integrity/gap errors; <=64 items and <=24,576 bytes per pack.
- C# all-gold >=3/12 including D04 and D11.
- C# union exact >=4/25.
- C# macro precision >= frozen v1 C0.
- Mean tokens <=1.10x frozen v1 C0.
- No source/model/gold mutation.

Any failed gate => index-only NO-GO. No query-expansion, reranker or second
index variant is authorized by this preregistration.
