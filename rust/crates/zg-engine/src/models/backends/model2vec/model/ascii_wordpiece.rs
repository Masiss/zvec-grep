//! ID-only encoding for the BERT/WordPiece tokenizer used by Potion.

use std::collections::HashMap;

use serde_json::{Value, json};
use tokenizers::{Model, ModelWrapper, Tokenizer};

const TOKEN_LIMIT: usize = 512;
const MAX_WORD_BYTES: usize = 100;

pub(super) struct AsciiWordPiece {
    continuation: HashMap<String, u32>,
    literal: [u32; 128],
    unknown: u32,
}

impl AsciiWordPiece {
    pub(super) fn for_tokenizer(tokenizer: &Tokenizer, config: &Value) -> Option<Self> {
        let ModelWrapper::WordPiece(model) = tokenizer.get_model() else {
            return None;
        };
        if tokenizer.get_padding().is_some() || !compatible_config(config) {
            return None;
        }
        let unknown = model.token_to_id("[UNK]")?;
        let continuation = config["model"]["vocab"]
            .as_object()?
            .keys()
            .filter_map(|piece| {
                let suffix = piece.strip_prefix("##")?;
                if !suffix.is_ascii() {
                    return None;
                }
                Some((suffix.to_owned(), model.token_to_id(piece)?))
            })
            .collect();
        let literal = std::array::from_fn(|index| {
            let byte = u8::try_from(index).expect("ASCII table index");
            let ch = char::from(byte.to_ascii_lowercase());
            model
                .token_to_id(ch.encode_utf8(&mut [0; 1]))
                .unwrap_or(unknown)
        });
        Some(Self {
            continuation,
            literal,
            unknown,
        })
    }

    pub(super) fn encode(&self, tokenizer: &Tokenizer, text: &str) -> Option<Vec<u32>> {
        if !eligible(text.as_bytes()) {
            return None;
        }
        let mut rest = text.as_bytes();
        let mut ids = Vec::new();
        while let Some((&first, tail)) = rest.split_first() {
            if ids.len() >= TOKEN_LIMIT {
                break;
            }
            if first.is_ascii_whitespace() {
                rest = tail;
            } else if first.is_ascii_punctuation() {
                ids.push(self.literal[usize::from(first)]);
                rest = tail;
            } else {
                let end = tail
                    .iter()
                    .position(|byte| !byte.is_ascii_alphanumeric())
                    .map_or(rest.len(), |position| position + 1);
                self.append_word(tokenizer.get_model(), &rest[..end], &mut ids);
                rest = &rest[end..];
            }
        }
        ids.truncate(TOKEN_LIMIT);
        Some(ids)
    }

    fn append_word(&self, model: &impl Model, bytes: &[u8], ids: &mut Vec<u32>) {
        if let [byte] = bytes {
            ids.push(self.literal[usize::from(*byte)]);
            return;
        }
        if bytes.len() > MAX_WORD_BYTES {
            ids.push(self.unknown);
            return;
        }

        let mut buffer = [0; MAX_WORD_BYTES];
        let lower = &mut buffer[..bytes.len()];
        lower.copy_from_slice(bytes);
        lower.make_ascii_lowercase();
        let word = std::str::from_utf8(lower).expect("eligible ASCII");
        let original_len = ids.len();
        let mut start = 0;
        while start < word.len() {
            let matched = (start + 1..=word.len()).rev().find_map(|end| {
                let piece = &word[start..end];
                let id = if start == 0 {
                    model.token_to_id(piece)
                } else {
                    self.continuation.get(piece).copied()
                }?;
                Some((end, id))
            });
            let Some((end, id)) = matched else {
                // WordPiece replaces the entire word when any piece is unknown.
                ids.truncate(original_len);
                ids.push(self.unknown);
                return;
            };
            ids.push(id);
            start = end;
        }
    }
}

fn compatible_config(config: &Value) -> bool {
    // Keep this bound to the tested configuration. Extra stages can change token IDs
    // even when the WordPiece vocabulary and the input's ASCII bytes are identical.
    config["normalizer"]
        == json!({"type":"BertNormalizer","clean_text":true,"handle_chinese_chars":true,
            "strip_accents":null,"lowercase":true})
        && config["pre_tokenizer"] == json!({"type":"BertPreTokenizer"})
        && config["added_tokens"]
            == json!([
                {"id":0,"content":"[PAD]","single_word":true,"lstrip":true,"rstrip":true,"normalized":true,"special":true},
                {"id":1,"content":"[UNK]","single_word":false,"lstrip":false,"rstrip":false,"normalized":false,"special":true}
            ])
        && config["truncation"]
            == json!({"direction":"Right","max_length":TOKEN_LIMIT,"strategy":"LongestFirst","stride":0})
        && config["post_processor"].is_null()
        && config["model"]["type"] == "WordPiece"
        && config["model"]["unk_token"] == "[UNK]"
        && config["model"]["continuing_subword_prefix"] == "##"
        && config["model"]["max_input_chars_per_word"] == MAX_WORD_BYTES
}

fn eligible(text: &[u8]) -> bool {
    if !text.is_ascii() {
        return false;
    }
    for (index, &byte) in text.iter().enumerate() {
        // These bytes require only ASCII lowercasing and whitespace splitting.
        // BERT removes other controls, which can join parts of a word.
        if !matches!(byte, b'\r' | b'\n' | b'\t' | b' '..=b'~') {
            return false;
        }
        if byte == b'['
            && text
                .get(index..index + 5)
                .is_some_and(|token| token == b"[UNK]" || token.eq_ignore_ascii_case(b"[PAD]"))
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;
