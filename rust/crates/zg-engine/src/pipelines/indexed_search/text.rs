//! One place for the query and text tokenisation the selectors share.
//!
//! Phase 2c merged the implementations that were byte-identical copies. Two tokenisers stay separate
//! on purpose because their contracts differ and merging them would change behaviour:
//!
//! - [`super::facet_recovery`] keeps `-` inside words (SQL facet names such as `asp-net-roles`);
//! - [`super::fragment_recovery::answerability`] expands each ASCII run into a set of whole token plus
//!   snake/camel parts, which is a different shape from the ordered token stream here.

/// Longest query term list any selector uses (`sort → dedup → truncate`), shared so the copies cannot
/// drift apart.
pub(super) const MAX_QUERY_TERMS: usize = 24;
/// Shortest query word kept by the term-coverage selectors.
pub(super) const MIN_QUERY_TERM_LEN: usize = 3;

/// Coverage/recovery query terms: lowercase, sorted, deduplicated, capped.
pub(super) fn query_terms(query: &str) -> Vec<String> {
    let mut terms = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| word.len() >= MIN_QUERY_TERM_LEN)
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    terms.sort_unstable();
    terms.dedup();
    terms.truncate(MAX_QUERY_TERMS);
    terms
}

/// Explicit identifiers of a query: split on anything that is not alphanumeric, `_`, `$`, `:`, `.`,
/// then trimmed of `:`/`.` edges, sorted and deduplicated.
pub(super) fn identifiers(query: &str) -> Vec<String> {
    let mut result = identifiers_in(query).collect::<Vec<_>>();
    result.sort();
    result.dedup();
    result
}

/// Unordered, non-deduplicated identifier stream used when callers need document order.
pub(super) fn identifiers_in(query: &str) -> impl Iterator<Item = String> + '_ {
    query
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$' | ':' | '.'))
        .map(|s| s.trim_matches([':', '.']))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// If the token survives the term filter (length and a small stop-word list).
pub(super) fn informative(s: &str) -> bool {
    s.chars().count() >= MIN_QUERY_TERM_LEN
        && !matches!(
            s.to_lowercase().as_str(),
            "get"
                | "set"
                | "new"
                | "the"
                | "and"
                | "for"
                | "how"
                | "does"
                | "are"
                | "with"
                | "from"
                | "this"
                | "that"
                | "class"
                | "function"
                | "interface"
        )
}

/// Splits an identifier into lowercase snake/camel words (`write_bin_name` → `write`, `bin`, `name`).
pub(super) fn split_words(s: &str) -> Vec<String> {
    let chars = s.chars().collect::<Vec<_>>();
    let mut result = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                result.push(std::mem::take(&mut word).to_lowercase());
            }
            continue;
        }
        let boundary = c.is_uppercase()
            && i > 0
            && (chars[i - 1].is_lowercase()
                || (chars[i - 1].is_uppercase()
                    && chars.get(i + 1).is_some_and(|next| next.is_lowercase())));
        if boundary && !word.is_empty() {
            result.push(std::mem::take(&mut word).to_lowercase());
        }
        word.push(c);
    }
    if !word.is_empty() {
        result.push(word.to_lowercase());
    }
    result
}

/// ASCII identifier runs with their byte offsets, for scanning source text.
pub(super) fn ascii_identifiers(text: &str) -> Vec<(usize, &str)> {
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !is_identifier_start(bytes[index]) {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < bytes.len() && is_identifier_continue(bytes[index]) {
            index += 1;
        }
        result.push((start, &text[start..index]));
    }
    result
}

pub(super) fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

pub(super) fn is_identifier_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_terms_lowercase_sort_dedup_and_cap() {
        assert_eq!(
            query_terms("How does OrganizationManyTree load?"),
            vec!["does", "how", "load", "organizationmanytree"]
        );
        assert_eq!(query_terms("a b ab abc"), vec!["abc"]);
        assert!(query_terms("").is_empty());
        let many = (0..40)
            .map(|index| format!("term{index:02}"))
            .collect::<Vec<_>>()
            .join(" ");
        let terms = query_terms(&many);
        assert_eq!(terms.len(), MAX_QUERY_TERMS);
        assert!(terms.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn identifiers_keep_dots_and_underscores_and_trim_edges() {
        assert_eq!(
            identifiers("In OrganizationManyTree.cs, what does Get_Organization do?"),
            vec![
                "Get_Organization",
                "In",
                "OrganizationManyTree.cs",
                "do",
                "does",
                "what"
            ]
        );
        assert_eq!(identifiers("`Path::new`"), vec!["Path::new"]);
        assert!(identifiers("   ").is_empty());
    }

    #[test]
    fn split_words_handles_snake_and_camel() {
        assert_eq!(split_words("write_bin_name"), vec!["write", "bin", "name"]);
        assert_eq!(
            split_words("OrganizationManyTree"),
            vec!["organization", "many", "tree"]
        );
        assert_eq!(split_words("HTTPServer"), vec!["http", "server"]);
        assert!(split_words("").is_empty());
    }

    #[test]
    fn ascii_identifiers_reports_byte_offsets() {
        let text = "let x = write_bin_name(1);";
        let found = ascii_identifiers(text);
        assert_eq!(found[0], (0, "let"));
        assert_eq!(found[1], (4, "x"));
        assert_eq!(found[2], (8, "write_bin_name"));
        for (offset, token) in &found {
            assert_eq!(&text[*offset..*offset + token.len()], *token);
        }
    }

    #[test]
    fn informative_rejects_short_words_and_stop_words() {
        assert!(!informative("get"));
        assert!(!informative("ab"));
        assert!(informative("load"));
        assert!(informative("OrganizationManyTree"));
    }
}
