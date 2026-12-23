//! Conservative ignore-rule prefilters and compiled ignore matchers.

use std::path::Path;

use ignore::{Match, gitignore::Gitignore};

/// A compiled ignore rule set plus a conservative literal prefilter. The
/// prefilter only rejects paths that cannot contain every literal required by
/// any one glob, so it never changes a match decision; it avoids running the
/// glob set on the vast majority of source files.
#[derive(Debug)]
pub(super) struct IgnoreMatcher {
    rules: Gitignore,
    prefilter: IgnorePrefilter,
}

impl IgnoreMatcher {
    pub(super) fn new(rules: Gitignore, prefilter: IgnorePrefilter) -> Self {
        Self { rules, prefilter }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub(super) fn matched(&self, path: &Path, is_dir: bool) -> Match<()> {
        if !self
            .prefilter
            .may_match(path.as_os_str().as_encoded_bytes(), is_dir)
        {
            return Match::None;
        }
        match self.rules.matched(path, is_dir) {
            Match::None => Match::None,
            Match::Ignore(_) => Match::Ignore(()),
            Match::Whitelist(_) => Match::Whitelist(()),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct IgnorePrefilter {
    all: PatternSet,
    files: PatternSet,
}

impl IgnorePrefilter {
    pub(super) fn add_line(&mut self, line: &str) {
        let Some((rule, only_dir)) = classify_pattern(line) else {
            return;
        };
        self.all.add_rule(&rule);
        if !only_dir {
            self.files.add_rule(&rule);
        }
    }

    fn may_match(&self, path: &[u8], is_dir: bool) -> bool {
        if is_dir {
            self.all.may_match(path)
        } else {
            self.files.may_match(path)
        }
    }
}

#[derive(Debug, Default)]
struct PatternSet {
    suffixes: SuffixTrie,
    contains: Vec<Vec<u8>>,
    unconditional: bool,
}

impl PatternSet {
    fn add_rule(&mut self, rule: &PrefilterRule) {
        if self.unconditional {
            return;
        }
        match rule {
            PrefilterRule::Unconditional => {
                self.unconditional = true;
                self.contains.clear();
                self.suffixes = SuffixTrie::default();
            }
            PrefilterRule::Suffix(suffix) => self.suffixes.insert(suffix),
            PrefilterRule::Contains(literal) => self.contains.push(literal.clone()),
        }
    }

    fn may_match(&self, path: &[u8]) -> bool {
        if self.unconditional {
            return true;
        }
        self.suffixes.matches(path)
            || self
                .contains
                .iter()
                .any(|literal| contains_bytes(path, literal))
    }
}

/// Reversed-byte trie for suffix checks: one reverse walk of the path decides
/// all suffixes at once.
#[derive(Debug, Default)]
struct SuffixTrie {
    nodes: Vec<TrieNode>,
}

#[derive(Debug)]
struct TrieNode {
    terminal: bool,
    edges: Vec<(u8, usize)>,
}

impl SuffixTrie {
    fn insert(&mut self, suffix: &[u8]) {
        if suffix.is_empty() {
            return;
        }
        if self.nodes.is_empty() {
            self.nodes.push(TrieNode {
                terminal: false,
                edges: Vec::new(),
            });
        }
        let mut node = 0;
        for byte in suffix.iter().rev().copied() {
            let next = self.nodes[node]
                .edges
                .iter()
                .find(|(edge, _)| *edge == byte)
                .map(|(_, next)| *next);
            node = if let Some(next) = next {
                next
            } else {
                let next = self.nodes.len();
                self.nodes.push(TrieNode {
                    terminal: false,
                    edges: Vec::new(),
                });
                self.nodes[node].edges.push((byte, next));
                next
            };
        }
        self.nodes[node].terminal = true;
    }

    fn matches(&self, path: &[u8]) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let mut node = 0;
        for byte in path.iter().rev().copied() {
            let Some((_, next)) = self.nodes[node]
                .edges
                .iter()
                .find(|(edge, _)| *edge == byte)
            else {
                return false;
            };
            node = *next;
            if self.nodes[node].terminal {
                return true;
            }
        }
        false
    }
}

#[derive(Debug)]
enum PrefilterRule {
    Unconditional,
    Suffix(Vec<u8>),
    Contains(Vec<u8>),
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    let first = needle[0];
    let mut position = 0;
    while position + needle.len() <= haystack.len() {
        let Some(offset) = haystack[position..].iter().position(|byte| *byte == first) else {
            return false;
        };
        position += offset;
        if position + needle.len() > haystack.len() {
            return false;
        }
        if &haystack[position..position + needle.len()] == needle {
            return true;
        }
        position += 1;
    }
    false
}

fn trim_trailing_unescaped_spaces(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut last_space = None;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => {
                if index + 1 >= bytes.len() {
                    return line;
                }
                index += 2;
                last_space = None;
            }
            b' ' => {
                if last_space.is_none() {
                    last_space = Some(index);
                }
                index += 1;
            }
            _ => {
                last_space = None;
                index += 1;
            }
        }
    }
    &line[..last_space.unwrap_or(line.len())]
}

/// A cheap condition every path matched by one gitignore line must satisfy.
/// `None` means a comment/no-op line; `Unconditional` disables filtering
/// because the pattern shape cannot be reduced to a suffix or one substring.
fn classify_pattern(raw: &str) -> Option<(PrefilterRule, bool)> {
    if raw.starts_with('#') {
        return None;
    }
    let line = trim_trailing_unescaped_spaces(raw);
    if line.is_empty() {
        return None;
    }
    let bytes = line.as_bytes();
    let mut start = 0;
    if bytes.starts_with(b"\\!") || bytes.starts_with(b"\\#") {
        start = 1;
    } else {
        if bytes[start] == b'!' {
            start += 1;
        }
        if bytes.get(start) == Some(&b'/') {
            start += 1;
        }
    }
    if start >= bytes.len() {
        return None;
    }
    let mut pattern = &bytes[start..];
    let mut only_dir = false;
    if pattern.last() == Some(&b'/') {
        only_dir = true;
        pattern = &pattern[..pattern.len() - 1];
        if pattern.last() == Some(&b'\\') {
            pattern = &pattern[..pattern.len() - 1];
        }
    }
    if pattern.is_empty() {
        return Some((PrefilterRule::Unconditional, only_dir));
    }
    let mut tokens: Vec<Option<Vec<u8>>> = Vec::new();
    let mut current = Vec::new();
    let mut index = 0;
    while index < pattern.len() {
        match pattern[index] {
            b'\\' => {
                if index + 1 < pattern.len() && pattern[index + 1] != b'/' {
                    current.push(pattern[index + 1]);
                    index += 2;
                } else {
                    return Some((PrefilterRule::Unconditional, only_dir));
                }
            }
            b'[' | b']' | b'{' | b'}' | b'?' => {
                return Some((PrefilterRule::Unconditional, only_dir));
            }
            b'*' => {
                if !current.is_empty() {
                    tokens.push(Some(std::mem::take(&mut current)));
                }
                if !matches!(tokens.last(), Some(None)) {
                    tokens.push(None);
                }
                index += 1;
            }
            byte => {
                current.push(byte);
                index += 1;
            }
        }
    }
    if !current.is_empty() {
        tokens.push(Some(current));
    }
    let rule = match tokens.as_slice() {
        [Some(literal)] => {
            let mut suffix = Vec::with_capacity(literal.len() + 1);
            suffix.push(b'/');
            suffix.extend_from_slice(literal);
            PrefilterRule::Suffix(suffix)
        }
        [None, Some(literal)] => PrefilterRule::Suffix(literal.clone()),
        [Some(literal), None] => {
            let mut needle = Vec::with_capacity(literal.len() + 1);
            needle.push(b'/');
            needle.extend_from_slice(literal);
            PrefilterRule::Contains(needle)
        }
        [None, Some(literal), None] => PrefilterRule::Contains(literal.clone()),
        _ => PrefilterRule::Unconditional,
    };
    Some((rule, only_dir))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_selection::policy::{
        DEFAULT_IGNORED_DIRECTORY_NAMES, DEFAULT_IGNORED_FILE_PATTERNS,
    };
    use ignore::gitignore::GitignoreBuilder;
    use std::path::PathBuf;

    fn assert_safe(patterns: &[&str], paths: &[&str]) {
        let root = PathBuf::from("/workspace/project");
        let mut builder = GitignoreBuilder::new(&root);
        let mut prefilter = IgnorePrefilter::default();
        for pattern in patterns {
            builder
                .add_line(None, pattern)
                .expect("valid ignore pattern");
            prefilter.add_line(pattern);
        }
        let rules = builder.build().expect("gitignore");
        for path in paths {
            let absolute = root.join(path);
            let bytes = absolute.as_os_str().as_encoded_bytes();
            if !prefilter.may_match(bytes, false) {
                assert!(
                    matches!(rules.matched(&absolute, false), Match::None),
                    "prefilter falsely rejected file {path} for {patterns:?}"
                );
            }
            if !prefilter.may_match(bytes, true) {
                assert!(
                    matches!(rules.matched(&absolute, true), Match::None),
                    "prefilter falsely rejected directory {path} for {patterns:?}"
                );
            }
        }
    }

    #[test]
    fn literal_prefilter_never_rejects_a_real_match() {
        assert_safe(
            &[
                "bin/",
                "obj/",
                "*.log",
                "*.tmp",
                "packages/",
                "*.user",
                "/HRM2.0/Webs/media/cache.xml",
                "*.min.*",
                "*_pb2.*",
                "*.g.*",
                "!keep.log",
            ],
            &[
                "src/Main.cs",
                "src/app.log",
                "src/keep.log",
                "bin/tool",
                "obj/debug/a.o",
                "packages/pkg/index.js",
                "HRM2.0/Webs/media/cache.xml",
                "src/app.min.js",
                "src/app_pb2.py",
                "src/app.g.cs",
                "src/nested/deep/file.txt",
            ],
        );
        assert_safe(
            &[
                "[ab].txt",
                "{foo,bar}.txt",
                "**/generated/**",
                "\\#literal",
                "\\!bang",
                "trailing\\ ",
                "*.\\*",
                "?",
            ],
            &[
                "a.txt",
                "foo.txt",
                "x/generated/y.js",
                "#literal",
                "!bang",
                "trailing ",
                "x.*",
            ],
        );
        assert_safe(
            &["foo", "bar/baz", "!foo/keep", "a?b", "c*d"],
            &[
                "x/foo",
                "foo",
                "bar/baz",
                "x/bar/baz",
                "foo/keep",
                "aXb",
                "cXYZd",
            ],
        );
    }

    #[test]
    fn default_ignore_prefilter_never_rejects_a_real_match() {
        let root = PathBuf::from("/workspace/project");
        let mut builder = GitignoreBuilder::new(&root);
        let mut prefilter = IgnorePrefilter::default();
        for name in DEFAULT_IGNORED_DIRECTORY_NAMES {
            let line = format!("{name}/");
            builder.add_line(None, &line).expect("default directory");
            prefilter.add_line(&line);
        }
        for pattern in DEFAULT_IGNORED_FILE_PATTERNS {
            builder.add_line(None, pattern).expect("default file");
            prefilter.add_line(pattern);
        }
        let rules = builder.build().expect("defaults");
        for path in [
            "src/Main.cs",
            "src/package.lock",
            "src/package-lock.json",
            "src/npm-shrinkwrap.json",
            "src/go.sum",
            "src/app.min.js",
            "src/app_pb2.py",
            "src/app.g.cs",
            "src/app.pb.go",
            "src/app.jpg",
            "src/app.webp",
            "bin/tool",
            "node_modules/pkg/index.js",
        ] {
            let absolute = root.join(path);
            let bytes = absolute.as_os_str().as_encoded_bytes();
            if !prefilter.may_match(bytes, false) {
                assert!(
                    matches!(rules.matched(&absolute, false), Match::None),
                    "default prefilter falsely rejected file {path}"
                );
            }
            if !prefilter.may_match(bytes, true) {
                assert!(
                    matches!(rules.matched(&absolute, true), Match::None),
                    "default prefilter falsely rejected directory {path}"
                );
            }
        }
    }
}
