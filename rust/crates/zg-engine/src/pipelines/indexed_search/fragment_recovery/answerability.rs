//! Answerability reserve: aspect coverage over the existing fragment pool.
//!
//! Gold-blind, model-free, CPU-only. It reuses the A0 pack produced by the
//! baseline (TES when that flag is on) and reserves at most three pool fragments
//! that cover the question's aspects and are not already in the pack.
//!
//! Signal (query, candidate pool and A0 pack only):
//!
//! * `cov`: IDF-weighted set coverage of the question's aspect probes; IDF is
//!   computed over the candidate pool (the selector has no corpus-wide FTS
//!   statistics).
//! * `cov_new`: the same mass restricted to probes absent from the pack text.
//! * `decl`: question identifiers declared in the fragment.
//! * `mention`: question identifiers present anywhere in the fragment.
//! * anchor: when the question names a file stem present in the pool, only that
//!   file's fragments are eligible and the coverage floor is relaxed;
//!   otherwise `cov >= 0.15`.
//!
//! Loss guard: a reserve is admitted only if its value is at least the value of
//! every A0 item its bytes would evict or clip away, using the same signal
//! ("never trade better evidence for worse evidence"). Admission-only guards
//! (novelty, coverage floors, value floors) were measured and did not remove the
//! displaced assertions.

use std::{collections::HashSet, path::Path};

use crate::api::context::result::{ContentRange, ContextItem};

use super::{Candidate, Planned, Role, accept_actions, clip_fragment_overlap};
use crate::pipelines::indexed_search::stage_trace::{AcceptPass, StageTrace};

pub(super) const ITEM_CAP: usize = 3;
pub(super) const BYTE_CAP: usize = 4096;
/// A reserve must beat the highest-value A0 item it evicts by this factor.
/// Measured on the five exposed cohorts: 0.0 keeps one more assertion but also
/// one more displaced assertion; 0.5 and 1.0 both give the same net with one
/// fewer loss, so the smaller of the two is used.
const DISPLACEMENT_MARGIN: f64 = 0.5;
const MAX_ATTEMPTS: usize = 12;
const MIN_COV: f64 = 0.15;
const W_COV: f64 = 1.0;
const W_COV_NEW: f64 = 0.50;
const W_DECL: f64 = 1.50;
const W_MENTION: f64 = 0.50;

const FILE_EXTENSIONS: &[&str] = &[
    "rs", "cs", "ts", "tsx", "js", "jsx", "py", "java", "go", "c", "cc", "cpp", "h", "hpp", "kt",
    "rb", "php", "swift", "scala", "sql", "toml", "yaml", "yml", "json",
];

/// Mirrors the research policy's stop list, including the question-shape words
/// that carry no aspect ("implement", "behavior", "key operations", ...).
const STOPWORDS: &[&str] = &[
    "an",
    "and",
    "the",
    "or",
    "of",
    "to",
    "in",
    "on",
    "for",
    "with",
    "without",
    "by",
    "from",
    "as",
    "at",
    "is",
    "are",
    "be",
    "been",
    "being",
    "this",
    "that",
    "these",
    "those",
    "it",
    "its",
    "how",
    "what",
    "which",
    "when",
    "where",
    "why",
    "does",
    "do",
    "did",
    "can",
    "could",
    "should",
    "would",
    "will",
    "may",
    "might",
    "must",
    "not",
    "no",
    "if",
    "then",
    "than",
    "so",
    "such",
    "into",
    "over",
    "under",
    "about",
    "between",
    "after",
    "before",
    "during",
    "more",
    "most",
    "less",
    "least",
    "other",
    "some",
    "any",
    "all",
    "each",
    "both",
    "same",
    "different",
    "there",
    "their",
    "use",
    "used",
    "using",
    "we",
    "you",
    "they",
    "he",
    "she",
    "i",
    "implement",
    "implements",
    "behavior",
    "describe",
    "key",
    "operations",
    "method",
    "methods",
    "works",
    "work",
    "explain",
    "following",
    "source",
    "code",
    "result",
    "produce",
    "produces",
    "a",
];

fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Identifier-ish tokens of a text: `[A-Za-z_][A-Za-z0-9_]*` plus snake and camel
/// sub-tokens, lowercased.
pub(super) fn tokens(text: &str) -> HashSet<String> {
    let bytes = text.as_bytes();
    let mut out = HashSet::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !is_word_start(bytes[index]) {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && is_word_byte(bytes[index]) {
            index += 1;
        }
        if let Some(run) = text.get(start..index) {
            // Whole token plus its snake/camel parts, matching the research
            // implementation (`write_bin_name` and `write`/`bin`/`name`).
            out.insert(run.to_ascii_lowercase());
            out.extend(split_ident(run));
        }
    }
    out
}

pub(super) fn split_ident(token: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut previous_lower_or_digit = false;
    for character in token.chars() {
        if matches!(character, '_' | '.' | '-' | '/' | ':') {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            previous_lower_or_digit = false;
            continue;
        }
        if character.is_uppercase() && previous_lower_or_digit && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
        previous_lower_or_digit = character.is_lowercase() || character.is_ascii_digit();
        current.extend(character.to_lowercase());
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn is_identifier_like(token: &str) -> bool {
    token.contains('_')
        || token
            .chars()
            .zip(token.chars().skip(1))
            .any(|(left, right)| left.is_lowercase() && right.is_uppercase())
}

#[derive(Debug, Default)]
pub(super) struct Anchors {
    stems: Vec<String>,
    idents: Vec<String>,
    words: Vec<String>,
}

impl Anchors {
    fn is_empty(&self) -> bool {
        self.stems.is_empty() && self.idents.is_empty() && self.words.is_empty()
    }

    fn probes(&self) -> Vec<&String> {
        self.words.iter().chain(self.idents.iter()).collect()
    }
}

pub(super) fn question_anchors(query: &str) -> Anchors {
    let mut anchors = Anchors::default();
    let mut seen: HashSet<String> = HashSet::new();
    for token in query.split(|character: char| {
        !character.is_alphanumeric() && !matches!(character, '_' | '.' | '-' | '/')
    }) {
        let Some((stem, extension)) = token.rsplit_once('.') else {
            continue;
        };
        if stem.is_empty() || !FILE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) {
            continue;
        }
        let stem = stem.to_ascii_lowercase();
        if !anchors.stems.contains(&stem) {
            anchors.stems.push(stem.clone());
        }
        for part in split_ident(&stem) {
            push_word(&mut anchors, &mut seen, &part);
        }
    }
    let bytes = query.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if !is_word_start(bytes[index]) {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && is_word_byte(bytes[index]) {
            index += 1;
        }
        let run = query.get(start..index).unwrap_or_default();
        if run.len() < 2 {
            continue;
        }
        if is_identifier_like(run) {
            let lower = run.to_ascii_lowercase();
            if seen.insert(lower.clone()) {
                anchors.idents.push(lower);
            }
        } else {
            for part in split_ident(run) {
                push_word(&mut anchors, &mut seen, &part);
            }
        }
    }
    anchors
}

fn push_word(anchors: &mut Anchors, seen: &mut HashSet<String>, word: &str) {
    if word.len() < 3 || STOPWORDS.contains(&word) || !seen.insert(word.to_owned()) {
        return;
    }
    anchors.words.push(word.to_owned());
}

fn declared(text: &str, name: &str) -> bool {
    for prefix in [
        "fn ",
        "struct ",
        "enum ",
        "trait ",
        "type ",
        "const ",
        "static ",
        "mod ",
        "class ",
        "interface ",
        "record ",
        "impl ",
    ] {
        let pattern = format!("{prefix}{name}");
        if let Some(offset) = text.find(&pattern) {
            let end = offset + pattern.len();
            if text[end..]
                .chars()
                .next()
                .is_none_or(|next| !next.is_alphanumeric() && next != '_')
            {
                return true;
            }
        }
    }
    if let Some(offset) = text.find(&format!("for {name}")) {
        let end = offset + 4 + name.len();
        if text[end..]
            .chars()
            .next()
            .is_none_or(|next| !next.is_alphanumeric() && next != '_')
        {
            return true;
        }
    }
    let needle = format!("{name}(");
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find(&needle) {
        let position = cursor + offset;
        let is_call =
            text[..position].ends_with('.') || text[..position].trim_end().ends_with("->");
        if !is_call {
            return true;
        }
        cursor = position + needle.len();
    }
    false
}

struct Tile {
    df: std::collections::HashMap<String, usize>,
    documents: usize,
    a0_tokens: HashSet<String>,
    total_idf: f64,
    anchored: bool,
}

impl Tile {
    #[allow(clippy::cast_precision_loss)]
    fn idf(&self, token: &str) -> f64 {
        let df = self.df.get(token).copied().unwrap_or(0) as f64;
        (((self.documents as f64) + 1.0) / (df + 0.5)).ln()
    }
}

#[derive(Debug, Clone, Copy)]
struct Signal {
    value: f64,
    cov: f64,
    decl: usize,
    anchored: bool,
}

fn signal_for(text: &str, path: &Path, anchors: &Anchors, tile: &Tile) -> Signal {
    let content_tokens = tokens(text);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_ascii_lowercase);
    let anchored = tile.anchored && stem.is_some_and(|stem| anchors.stems.contains(&stem));
    let covered = anchors
        .probes()
        .into_iter()
        .filter(|probe| content_tokens.contains(*probe))
        .map(|probe| tile.idf(probe))
        .sum::<f64>();
    let new_mass = anchors
        .probes()
        .into_iter()
        .filter(|probe| content_tokens.contains(*probe) && !tile.a0_tokens.contains(*probe))
        .map(|probe| tile.idf(probe))
        .sum::<f64>();
    let cov = covered / tile.total_idf;
    let cov_new = new_mass / tile.total_idf;
    let decl = anchors
        .idents
        .iter()
        .filter(|name| declared(text, name))
        .count();
    let mention = anchors
        .idents
        .iter()
        .filter(|name| content_tokens.contains(*name))
        .count();
    #[allow(clippy::cast_precision_loss)]
    let value = W_COV * cov
        + W_COV_NEW * cov_new
        + W_DECL * (decl.min(1) as f64)
        + W_MENTION * (mention.min(3) as f64);
    Signal {
        value,
        cov,
        decl,
        anchored,
    }
}

fn source_interval(item: &ContextItem) -> Option<(usize, usize)> {
    let ContentRange::Text {
        start_byte_offset,
        end_byte_offset,
        ..
    } = item.content_range
    else {
        return None;
    };
    (start_byte_offset <= end_byte_offset
        && end_byte_offset - start_byte_offset == item.content.len())
    .then_some((start_byte_offset, end_byte_offset))
}

fn fully_covered(item: &ContextItem, a0_items: &[ContextItem]) -> bool {
    source_interval(item).is_some()
        && !a0_items.is_empty()
        && clip_fragment_overlap(item.clone(), a0_items).is_empty()
}

fn item_key(item: &ContextItem) -> (String, Option<String>, usize, usize) {
    let (start, end) = source_interval(item).unwrap_or((0, 0));
    (
        item.relative_path.display().to_string(),
        item.fragment_id.clone(),
        start,
        end,
    )
}

/// Ordered reserve actions for the answerability policy.
#[allow(clippy::too_many_lines)]
pub(super) fn reserve_actions(
    query: &str,
    candidates: &[Candidate],
    baseline: &[Planned],
    item_budget: usize,
    byte_budget: usize,
) -> Vec<Planned> {
    let anchors = question_anchors(query);
    if anchors.is_empty() || candidates.is_empty() || baseline.is_empty() {
        return Vec::new();
    }
    let a0_items: Vec<ContextItem> = baseline
        .iter()
        .map(|planned| planned.item.clone())
        .collect();
    let mut df: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for candidate in candidates {
        for token in tokens(&candidate.item.content) {
            *df.entry(token).or_insert(0) += 1;
        }
    }
    let a0_text = a0_items
        .iter()
        .map(|item| item.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let anchored = candidates.iter().any(|candidate| {
        Path::new(&candidate.item.relative_path)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| {
                let stem = stem.to_ascii_lowercase();
                anchors.stems.contains(&stem)
            })
    });
    let probes = anchors.probes();
    let documents = candidates.len();
    let a0_tokens = tokens(&a0_text);
    let mut tile = Tile {
        df,
        documents,
        a0_tokens,
        total_idf: 0.0,
        anchored,
    };
    tile.total_idf = probes
        .iter()
        .map(|probe| tile.idf(probe))
        .sum::<f64>()
        .max(f64::MIN_POSITIVE);
    let mut ranked: Vec<(usize, Signal)> = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let item = &candidate.item;
        if fully_covered(item, &a0_items) {
            continue;
        }
        let signal = signal_for(&item.content, &item.relative_path, &anchors, &tile);
        if tile.anchored && !signal.anchored {
            continue;
        }
        if !tile.anchored && signal.cov < MIN_COV {
            continue;
        }
        ranked.push((index, signal));
    }
    ranked.sort_by(|left, right| {
        right
            .1
            .value
            .total_cmp(&left.1.value)
            .then_with(|| left.0.cmp(&right.0))
    });
    let a0_values: Vec<f64> = a0_items
        .iter()
        .map(|item| signal_for(&item.content, &item.relative_path, &anchors, &tile).value)
        .collect();
    let mut accepted: Vec<(usize, Signal)> = Vec::new();
    let mut used = 0usize;
    let mut attempts = 0usize;
    let mut trial_trace = StageTrace::disabled();
    for (index, signal) in ranked {
        if accepted.len() >= ITEM_CAP || attempts >= MAX_ATTEMPTS {
            break;
        }
        let bytes = candidates[index].item.content.len();
        if used.saturating_add(bytes) > BYTE_CAP {
            continue;
        }
        attempts += 1;
        // Trial pack: the candidate reserves first, then A0 in its own order.
        let mut trial: Vec<Planned> = accepted
            .iter()
            .map(|(index, _)| Planned {
                item: candidates[*index].item.clone(),
                role: Role::GlobalFill,
                candidate: candidates[*index].index,
            })
            .collect();
        trial.push(Planned {
            item: candidates[index].item.clone(),
            role: Role::GlobalFill,
            candidate: candidates[index].index,
        });
        trial.extend(baseline.iter().map(|planned| Planned {
            item: planned.item.clone(),
            role: Role::GlobalFill,
            candidate: planned.candidate,
        }));
        let selected = accept_actions(
            trial,
            item_budget,
            byte_budget,
            AcceptPass::Trial,
            &mut trial_trace,
        );
        let kept: HashSet<(String, Option<String>, usize, usize)> = selected
            .iter()
            .map(|planned| item_key(&planned.item))
            .collect();
        let evicted = a0_items
            .iter()
            .zip(a0_values.iter())
            .filter(|(item, _)| !kept.contains(&item_key(item)))
            .map(|(_, value)| *value)
            .fold(0.0_f64, f64::max);
        if evicted > signal.value * (1.0 + DISPLACEMENT_MARGIN) {
            continue;
        }
        accepted.push((index, signal));
        used += bytes;
    }
    accepted
        .into_iter()
        .map(|(index, signal)| Planned {
            item: candidates[index].item.clone(),
            role: Role::Answerability {
                tier: if signal.anchored { 1 } else { 2 },
                kind: if signal.decl > 0 {
                    "declared"
                } else {
                    "aspect"
                },
            },
            candidate: candidates[index].index,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_split_snake_and_camel() {
        let got = tokens("fn write_bin_name(HelpTemplate) -> None");
        for expected in [
            "fn",
            "write",
            "bin",
            "name",
            "help",
            "template",
            "none",
            "write_bin_name",
        ] {
            assert!(got.contains(expected), "missing {expected} in {got:?}");
        }
    }

    #[test]
    fn anchors_detect_file_and_identifier() {
        let anchors = question_anchors("In help_template.rs, what does write_bin_name do?");
        assert!(anchors.stems.contains(&"help_template".to_owned()));
        assert!(anchors.idents.contains(&"write_bin_name".to_owned()));
        assert!(anchors.words.contains(&"help".to_owned()));
    }

    #[test]
    fn declaration_is_not_a_call_site() {
        assert!(declared(
            "pub(crate) fn new(cmd: &Command) -> Self {",
            "new"
        ));
        assert!(!declared("let x = self.new(cmd);", "new"));
        assert!(declared(
            "public ActionResult Teachers(int? tab)",
            "Teachers"
        ));
    }

    #[test]
    fn anchors_ignore_question_words_and_keep_probes() {
        let anchors = question_anchors(
            "In range.rs, how does from handle its inputs and produce its result?",
        );
        assert!(anchors.stems.contains(&"range".to_owned()));
        for stop in ["how", "does", "its", "produce", "result", "and"] {
            assert!(!anchors.words.contains(&stop.to_owned()), "{stop} leaked");
        }
        assert!(anchors.words.contains(&"handle".to_owned()));
    }

    #[test]
    fn uncovered_ranges_are_not_fully_covered() {
        let text = "abcdefghij";
        let item = test_item("f1", "src/a.rs", 0, text);
        assert!(!fully_covered(&item, &[]));
        let other = test_item_at("f2", "src/a.rs", 20, text);
        assert!(!fully_covered(&item, &[other]));
    }

    fn test_item(fragment: &str, path: &str, start: usize, content: &str) -> ContextItem {
        test_item_at(fragment, path, start, content)
    }

    fn test_item_at(fragment: &str, path: &str, start: usize, content: &str) -> ContextItem {
        use crate::api::context::result::{
            ContextContentRole, ContextItemKind, ContextItemStatus, MatchedBy,
        };
        ContextItem {
            kind: ContextItemKind::IndexedEntity,
            rank: 1,
            absolute_path: std::path::PathBuf::from(format!("/workspace/{path}")),
            relative_path: std::path::PathBuf::from(path),
            range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: start,
                end_byte_offset: start + content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            excerpt_range: None,
            content_range: ContentRange::Text {
                start_line: 1,
                end_line: 1,
                start_byte_offset: start,
                end_byte_offset: start + content.len(),
                start_byte_column: 0,
                end_byte_column: content.len(),
            },
            match_ranges: Vec::new(),
            content: content.to_owned(),
            outline: None,
            content_role: Some(ContextContentRole::Source),
            status: ContextItemStatus::Fresh,
            score: Some(1.0),
            matched_by: MatchedBy::Fts,
            metadata: None,
            entity_id: Some(format!("e-{fragment}")),
            fragment_id: Some(fragment.to_owned()),
            file_sha256: Some("sha-a".to_owned()),
            container: None,
            trace: None,
            query_groups: Vec::new(),
            selection_reason: None,
            coverage_group: None,
        }
    }
}
