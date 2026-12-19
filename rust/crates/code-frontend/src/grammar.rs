//! Shared JS/TS grammar recognition helpers.
//!
//! Lexical keyword sets and declaration modifiers common to the streaming
//! outline path and the deep-fact parser live here. Statement/expression
//! production grammars remain specialized to each execution path.

/// Member modifiers accepted by both outline member parsing and deep-fact
/// member analysis.
#[must_use]
#[inline]
pub fn is_member_modifier(word: &str) -> bool {
    matches!(
        word,
        "public"
            | "private"
            | "protected"
            | "static"
            | "readonly"
            | "abstract"
            | "override"
            | "async"
            | "accessor"
            | "declare"
            | "get"
            | "set"
    )
}

/// TypeScript parameter-property modifiers shared by parameter parsing paths.
#[must_use]
#[inline]
pub fn is_parameter_property_modifier(word: &str) -> bool {
    matches!(
        word,
        "public" | "private" | "protected" | "readonly" | "override"
    )
}

/// Keywords that begin a declaration item in the streaming outline path.
#[must_use]
#[inline]
pub fn is_outline_statement_starter(word: &str) -> bool {
    matches!(
        word,
        "function"
            | "class"
            | "const"
            | "let"
            | "var"
            | "interface"
            | "type"
            | "enum"
            | "namespace"
            | "module"
            | "export"
            | "import"
            | "declare"
            | "abstract"
            | "async"
            | "public"
            | "private"
            | "protected"
            | "static"
    )
}

/// Identifiers that continue an expression across a line break in the deep
/// fact parser's ASI handling.
#[must_use]
#[inline]
pub fn is_deep_asi_continuation(word: &str) -> bool {
    !matches!(
        word,
        "from"
            | "as"
            | "of"
            | "in"
            | "instanceof"
            | "extends"
            | "implements"
            | "is"
            | "satisfies"
            | "else"
            | "catch"
            | "finally"
            | "while"
            | "with"
            | "return"
            | "throw"
            | "new"
            | "typeof"
            | "keyof"
            | "infer"
            | "readonly"
            | "await"
            | "yield"
            | "delete"
            | "void"
            | "case"
            | "default"
            | "export"
            | "import"
            | "const"
            | "let"
            | "var"
            | "function"
            | "class"
            | "interface"
            | "type"
            | "enum"
            | "namespace"
            | "declare"
            | "abstract"
            | "async"
            | "if"
            | "for"
            | "switch"
            | "try"
            | "do"
    )
}

/// Identifiers that can start a new ASI-separated statement in the deep parser.
#[must_use]
#[inline]
pub fn is_deep_statement_starter(word: &str) -> bool {
    !matches!(
        word,
        "from"
            | "as"
            | "of"
            | "in"
            | "instanceof"
            | "extends"
            | "implements"
            | "is"
            | "satisfies"
            | "else"
            | "catch"
            | "finally"
            | "while"
            | "with"
            | "asserts"
    )
}

/// Keywords that end a statement when followed by a line break in the deep
/// parser's line-continuation check.
#[must_use]
#[inline]
pub fn is_line_starter_keyword(word: &str) -> bool {
    matches!(
        word,
        "export"
            | "import"
            | "const"
            | "let"
            | "var"
            | "function"
            | "class"
            | "interface"
            | "type"
            | "enum"
            | "namespace"
            | "module"
            | "declare"
            | "abstract"
            | "if"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "try"
            | "return"
            | "throw"
            | "break"
            | "continue"
            | "debugger"
            | "with"
    )
}
