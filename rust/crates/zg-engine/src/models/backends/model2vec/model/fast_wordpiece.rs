//! ID-only encoding for the BERT/WordPiece tokenizer used by Potion.
//!
//! The stock `tokenizers` encode path is the single largest cost in the
//! embedding stage. This fast path reimplements exactly the configured
//! pipeline (`BertNormalizer` lowercase + `BertPreTokenizer` splitting +
//! `WordPiece` longest-match) for texts whose characters the reimplementation
//! covers exactly; anything else returns `None` and the caller falls back
//! to the stock tokenizer, so results are identical either way (parity
//! tests pin this). Covered: ASCII in full, plus Unicode alphabetic text
//! (e.g. Vietnamese, accented Latin, Greek, Cyrillic). Excluded (fallback):
//! control characters, CJK/Hangul blocks (the normalizer would insert
//! spaces around them), symbols/emoji/format characters, and the literal
//! added-token spellings [UNK]/[PAD].

use std::collections::HashMap;

use serde_json::{Value, json};
use tokenizers::{Model, ModelWrapper, Tokenizer};

const TOKEN_LIMIT: usize = 512;
const MAX_WORD_BYTES: usize = 100;

pub(super) struct FastWordPiece {
    continuation: HashMap<String, u32>,
    literal: [u32; 128],
    unicode_punct: HashMap<char, u32>,
    unknown: u32,
}

impl FastWordPiece {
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
        let unicode_punct = config["model"]["vocab"]
            .as_object()?
            .iter()
            .filter_map(|(piece, id)| {
                let mut chars = piece.chars();
                let ch = chars.next()?;
                if chars.next().is_some() || ch.is_ascii() || !is_bert_punc(ch) {
                    return None;
                }
                id.as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .map(|id| (ch, id))
            })
            .collect();
        Some(Self {
            continuation,
            literal,
            unicode_punct,
            unknown,
        })
    }

    pub(super) fn encode(&self, tokenizer: &Tokenizer, text: &str) -> Option<Vec<u32>> {
        if text.is_ascii() {
            self.encode_ascii(tokenizer.get_model(), text.as_bytes())
        } else {
            self.encode_unicode(tokenizer, text)
        }
    }

    fn encode_ascii(&self, model: &impl Model, text: &[u8]) -> Option<Vec<u32>> {
        if !eligible_ascii(text) {
            return None;
        }
        let mut rest = text;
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
                self.append_word_bytes(model, &rest[..end], &mut ids);
                rest = &rest[end..];
            }
        }
        ids.truncate(TOKEN_LIMIT);
        Some(ids)
    }

    fn encode_unicode(&self, tokenizer: &Tokenizer, text: &str) -> Option<Vec<u32>> {
        if !eligible(text) {
            return None;
        }
        let model = tokenizer.get_model();
        let mut ids = Vec::new();
        let mut word_start: Option<usize> = None;
        let mut word_ascii = true;
        for (byte_idx, ch) in text.char_indices() {
            if ch.is_whitespace() {
                if let Some(start) = word_start.take() {
                    self.flush_word(model, &text[start..byte_idx], word_ascii, &mut ids);
                }
            } else if is_bert_punc(ch) {
                if let Some(start) = word_start.take() {
                    self.flush_word(model, &text[start..byte_idx], word_ascii, &mut ids);
                }
                if ids.len() >= TOKEN_LIMIT {
                    break;
                }
                if ch.is_ascii() {
                    ids.push(self.literal[ch as usize]);
                } else {
                    ids.push(self.unicode_punct.get(&ch).copied().unwrap_or(self.unknown));
                }
            } else if word_start.is_none() {
                word_start = Some(byte_idx);
                word_ascii = ch.is_ascii();
            } else if !ch.is_ascii() {
                word_ascii = false;
            }
            if ids.len() >= TOKEN_LIMIT {
                break;
            }
        }
        if let Some(start) = word_start {
            self.flush_word(model, &text[start..], word_ascii, &mut ids);
        }
        ids.truncate(TOKEN_LIMIT);
        Some(ids)
    }

    fn flush_word(&self, model: &impl Model, word: &str, ascii: bool, ids: &mut Vec<u32>) {
        if ascii {
            self.append_word_bytes(model, word.as_bytes(), ids);
        } else {
            self.append_word_unicode(model, word, ids);
        }
    }

    fn append_word_unicode(&self, model: &impl Model, word: &str, ids: &mut Vec<u32>) {
        use unicode_categories::UnicodeCategories;
        use unicode_normalization::UnicodeNormalization;
        // Mirror BertNormalizer exactly: strip accents first (NFD minus
        // non-spacing marks; strip_accents defaults to the lowercase flag
        // when null), then per-char lowercase as tokenizers does — notably
        // NOT str::to_lowercase, whose Greek final-sigma rule the stock
        // pipeline does not apply (parity tests pin this). One pass builds
        // the transformed char sequence.
        let mut chars: Vec<char> = Vec::with_capacity(word.len());
        let mut all_ascii = true;
        for c in word.nfd() {
            if c.is_mark_nonspacing() {
                continue;
            }
            for lc in c.to_lowercase() {
                all_ascii &= lc.is_ascii();
                chars.push(lc);
            }
        }
        if chars.is_empty() {
            return;
        }
        if all_ascii {
            let lowered: String = chars.iter().collect();
            self.append_word_bytes(model, lowered.as_bytes(), ids);
            return;
        }
        if chars.len() > MAX_WORD_BYTES {
            ids.push(self.unknown);
            return;
        }
        let original_len = ids.len();
        let mut start = 0;
        while start < chars.len() {
            let mut matched = None;
            for end in (start + 1..=chars.len()).rev() {
                let piece: String = chars[start..end].iter().collect();
                let id = if start == 0 {
                    model.token_to_id(&piece)
                } else if piece.is_ascii() {
                    // The continuation map is complete for ASCII pieces.
                    self.continuation.get(&piece).copied()
                } else {
                    model.token_to_id(&format!("##{piece}"))
                };
                if let Some(id) = id {
                    matched = Some((end, id));
                    break;
                }
            }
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

    fn append_word_bytes(&self, model: &impl Model, bytes: &[u8], ids: &mut Vec<u32>) {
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

fn eligible_ascii(text: &[u8]) -> bool {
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

fn eligible(text: &str) -> bool {
    // Added-token spellings tokenize specially in the stock pipeline
    // (case handling differs per token); keep the previous exclusion.
    if text.contains('[') && (text.contains("[UNK]") || text.to_ascii_lowercase().contains("[pad]"))
    {
        return false;
    }
    text.chars().all(|c| {
        // BertNormalizer clean_text removes these (Cc/Cf/Cn/Co plus the
        // replacement char); whitespace controls \t\n\r are exempt there
        // and handled as separators here. The spacing behavior of
        // handle_chinese_chars is not reproduced, so HF's exact CJK ranges
        // fall back. Everything else — Unicode letters and marks, symbols,
        // emoji, kana, Hangul — flows through the same split/probe logic
        // as the stock pipeline.
        if !matches!(c, '\t' | '\n' | '\r') && is_other(c) {
            return false;
        }
        if c == '\u{FFFD}' || is_chinese_char(c) {
            return false;
        }
        // A punctuation character whose canonical decomposition changes it
        // would be accent-stripped into a different pre-token by the stock
        // normalizer (which runs before splitting); keep those on stock.
        if !c.is_ascii() && is_bert_punc(c) {
            let mut nfd = unicode_normalization::UnicodeNormalization::nfd(c);
            if nfd.next() != Some(c) || nfd.next().is_some() {
                return false;
            }
        }
        true
    })
}

fn is_bert_punc(c: char) -> bool {
    use unicode_categories::UnicodeCategories;
    c.is_ascii_punctuation() || c.is_punctuation()
}

fn is_other(c: char) -> bool {
    use unicode_categories::UnicodeCategories;
    c.is_other()
}

/// Mirrors tokenizers' `BertNormalizer::is_chinese_char` ranges exactly.
fn is_chinese_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3400..=0x4DBF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B73F
            | 0x2B740..=0x2B81F
            | 0x2B920..=0x2CEAF
            | 0xF900..=0xFAFF
            | 0x2F800..=0x2FA1F
    )
}

#[cfg(test)]
mod tests;
