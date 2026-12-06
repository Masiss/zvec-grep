# Jieba dictionary for native FTS tests

`jieba.dict.utf8` and `hmm_model.utf8` from the cppjieba distribution used by
zvec 0.8.1. CI sets `ZVEC_JIEBA_DICT_DIR` to this directory; without it the
native FTS tokenizer cannot be constructed and storage tests fail.
