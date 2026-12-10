use serde_json::{Value, json};
use tokenizers::{PaddingParams, Tokenizer};

use super::{FastWordPiece, TOKEN_LIMIT};
use crate::models::backends::model2vec::model::{HuggingFaceTokenizer, TokenizerRuntime};

fn fixture() -> Value {
    json!({
        "version":"1.0",
        "truncation":{"direction":"Right","max_length":512,"strategy":"LongestFirst","stride":0},
        "padding":null,
        "added_tokens":[
            {"id":0,"content":"[PAD]","single_word":true,"lstrip":true,"rstrip":true,"normalized":true,"special":true},
            {"id":1,"content":"[UNK]","single_word":false,"lstrip":false,"rstrip":false,"normalized":false,"special":true}
        ],
        "normalizer":{"type":"BertNormalizer","clean_text":true,"handle_chinese_chars":true,
            "strip_accents":null,"lowercase":true},
        "pre_tokenizer":{"type":"BertPreTokenizer"},
        "post_processor":null,
        "decoder":null,
        "model":{
            "type":"WordPiece", "unk_token":"[UNK]", "continuing_subword_prefix":"##",
            "max_input_chars_per_word":100,
            "vocab":{"[PAD]":0,"[UNK]":1,"a":2,"b":3,"ab":4,"##bc":5,"##a":6,"_":7,":":8,
            "benh":9,"nhan":10,"##nhan":11,"đen":12,"kham":13,"##ham":14,"ος":15}
        }
    })
}

fn load(json: &Value) -> Tokenizer {
    let bytes = serde_json::to_vec(json).expect("serialize tokenizer fixture");
    Tokenizer::from_bytes(bytes).expect("load tokenizer fixture")
}

#[test]
fn compatible_ascii_batch_matches_stock_ids_and_falls_back_for_special_text() {
    let config = fixture();
    let tokenizer = load(&config);
    let ascii = FastWordPiece::for_tokenizer(&tokenizer, &config).expect("supported tokenizer");
    let mut texts = Vec::new();
    for byte in 0..=127_u8 {
        let ch = char::from(byte);
        texts.push(ch.to_string());
        texts.push(format!("a{ch}B"));
    }
    for word_bytes in [99, 100, 101] {
        texts.push("A".repeat(word_bytes));
    }
    // The final multi-ID WordPiece must be resolved before truncating its IDs.
    for leading_ids in [509, 510, 511, 512, 513] {
        let text = format!("{}AAAAAAAA a b", "a ".repeat(leading_ids));
        assert_eq!(
            ascii.encode(&tokenizer, &text).expect("ASCII").len(),
            TOKEN_LIMIT
        );
        texts.push(text);
    }
    for special in ["[PAD]", "[pAd]", "[pad]", "[UNK]"] {
        for text in [
            special.to_owned(),
            format!("a{special}b"),
            format!("a \r\n\t{special}\n\r \tb"),
        ] {
            assert!(ascii.encode(&tokenizer, &text).is_none());
            texts.push(text);
        }
    }
    // Unicode alphabetic text takes the fast path and must match stock;
    // CJK (normalizer space-padding), controls and format chars fall back.
    for text in [
        "é ø",
        "Bệnh nhân đến khám",
        "Bệnhnhân",
        "ΟΣ",
        "be\u{301}nh",
        "a\u{2014}b",
        "a\u{00b7}b",
        "a\u{20ab}b",
        "a\u{1F600}b",
    ] {
        assert!(ascii.encode(&tokenizer, text).is_some(), "{text}");
        texts.push(text.to_owned());
    }
    for text in [
        "é ø 中",
        "a\0b",
        "a\u{7f}b",
        "a\u{200d}b",
        "a\u{4e2d}b",
        "a\u{85}b",
        "a\u{E000}b",
    ] {
        assert!(ascii.encode(&tokenizer, text).is_none(), "{text}");
        texts.push(text.to_owned());
    }
    texts.push("a[Unk]b".to_owned());
    assert!(ascii.encode(&tokenizer, "a[Unk]b").is_some());

    // Greedy "ab" wins over "a" + "##bc", then unmatched "c" replaces the whole word.
    assert_eq!(ascii.encode(&tokenizer, "Abc"), Some(vec![1]));
    texts.push("Abc".to_owned());

    let stock = HuggingFaceTokenizer {
        tokenizer: tokenizer.clone(),
        unknown_token_id: Some(1),
        ascii: None,
    };
    let fast = HuggingFaceTokenizer {
        tokenizer,
        unknown_token_id: Some(1),
        ascii: Some(ascii),
    };
    assert_eq!(
        fast.encode_batch(&texts).expect("fast tokenizer batch"),
        stock.encode_batch(&texts).expect("stock tokenizer batch")
    );
}

#[test]
fn tokenizer_config_gate_rejects_incompatible_semantics() {
    let config = fixture();
    for (path, value) in [
        ("/normalizer/lowercase", json!(false)),
        ("/normalizer/clean_text", json!(false)),
        ("/pre_tokenizer", json!({"type":"WhitespaceSplit"})),
        ("/added_tokens/0/lstrip", json!(false)),
        ("/truncation/max_length", json!(1024)),
        ("/truncation/direction", json!("Left")),
        ("/truncation/stride", json!(16)),
        ("/model/max_input_chars_per_word", json!(101)),
        ("/model/continuing_subword_prefix", json!("@@")),
    ] {
        let mut changed = config.clone();
        *changed.pointer_mut(path).expect("fixture field") = value;
        assert!(
            FastWordPiece::for_tokenizer(&load(&changed), &changed).is_none(),
            "{path}"
        );
    }
    let mut padded = load(&config);
    padded.with_padding(Some(PaddingParams::default()));
    assert!(FastWordPiece::for_tokenizer(&padded, &config).is_none());
}
