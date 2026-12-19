//! Experimental shared JS/TS frontend for outline and deep analysis.
//!
//! Phase 10 research prototype: one lexical/grammar core with specialized
//! streaming outline and deep-fact execution paths.

pub mod grammar;
mod js;
pub mod lex_core;
pub mod lexer;

use std::fmt;

/// Languages targeted by the frontend.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Language {
    JavaScript,
    TypeScript,
}

/// Broad declaration categories shared by indexing consumers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SymbolKind {
    Module,
    Class,
    Interface,
    Enum,
    Function,
    Value,
    Alias,
}

/// Half-open UTF-8 byte range into the original source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextRange {
    start: u32,
    end: u32,
}

impl TextRange {
    #[must_use]
    pub const fn start(self) -> u32 {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> u32 {
        self.end
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }

    #[must_use]
    pub fn text(self, source: &str) -> Option<&str> {
        source.get(self.start as usize..self.end as usize)
    }

    pub(crate) fn from_usize(start: usize, end: usize) -> Self {
        Self {
            start: start as u32,
            end: end as u32,
        }
    }
}

/// Index of the declaration that introduces an enclosing scope.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ScopeId(u32);

impl ScopeId {
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A declaration discovered without constructing a syntax tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Declaration {
    pub kind: SymbolKind,
    pub name: TextRange,
    pub range: TextRange,
    pub signature: TextRange,
    pub parent_scope: Option<ScopeId>,
    pub own_scope: Option<ScopeId>,
    pub documentation: Option<TextRange>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentationFragmentKind {
    OuterComment,
    DocAttribute,
    InnerDoc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentationFragment {
    pub declaration_index: Option<usize>,
    pub range: TextRange,
    pub kind: DocumentationFragmentKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub range: TextRange,
    pub kind: DiagnosticKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticKind {
    UnclosedDelimiter,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ParseResult {
    pub declarations: Vec<Declaration>,
    pub documentation_fragments: Vec<DocumentationFragment>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseError {
    SourceTooLarge,
    UnsupportedLanguage(Language),
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceTooLarge => formatter.write_str("source exceeds the 4 GiB range limit"),
            Self::UnsupportedLanguage(language) => {
                write!(formatter, "{language:?} frontend is not implemented")
            }
        }
    }
}

impl std::error::Error for ParseError {}

/// Parse outline declarations with the shared frontend's streaming path.
///
/// The outline path uses a streaming token cursor and skips declaration bodies;
/// it does not allocate a full token vector or build deep facts.
pub fn parse_outline(source: &str, _language: Language) -> Result<ParseResult, ParseError> {
    if source.len() > u32::MAX as usize {
        return Err(ParseError::SourceTooLarge);
    }
    Ok(js::parse(source))
}

/// Parse outline declarations with the streaming JS/TS outline path.
#[must_use]
pub fn parse_js_outline(source: &str) -> ParseResult {
    js::parse(source)
}
