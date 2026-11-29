# Fixed workload generation

Source corpus: `/home/masis/.cache/zvec-grep/e3-01/corpus` (392 `*.cs`).
- Split each file into ~800-char windows on line boundaries (4,747 chunks).
- Deterministically sample 256 chunks with `random.Random(20261113)`.
- Prepend the 32 frozen query texts (`purpose=query`); documents use `purpose=document`.
- Output: `fixed-workload.jsonl`, SHA-256 `70dea2014773c96360ce19ce64c25de9a770554085f75aad6ee19626f54f9c40`.
- Token counts per model tokenizer: `workload-tokens.json` (Gemma SentencePiece;
  Jina/CodeRank/BGE/Potion HF tokenizers, BERT CLS+SEP or BOS added).
