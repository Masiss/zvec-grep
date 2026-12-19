use std::collections::{BTreeSet, HashSet};

use super::ExtractionProfile;

use crate::domain::{
    CodeMetadata, Content, EntityMetadata, FileFormat, Language as CodeLanguage, Range, SymbolType,
    TextRange,
};

use super::super::{test_content, test_metadata};

use super::super::{
    ChunkOptions, ExtractedEntity, extract, extract_for_indexing, test_source,
    vector_content_for_fragment,
};

fn named<'a>(fragments: &'a [super::ExtractedEntity], name: &str) -> &'a super::ExtractedEntity {
    fragments
        .iter()
        .find(|fragment| matches!(
            &test_metadata(fragment),
            Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(candidate), .. })) if candidate == name
        ))
        .unwrap_or_else(|| panic!("expected fragment for {name}"))
}

fn signature<'a>(fragments: &'a [super::ExtractedEntity], name: &str) -> &'a str {
    let Some(EntityMetadata::Code(metadata)) = test_metadata(named(fragments, name)) else {
        panic!("code metadata expected for {name}");
    };
    metadata.signature.as_deref().expect("signature expected")
}

fn assert_source_backed(source: &super::TextSource<'_>, entity: &super::ExtractedEntity) {
    let Content::Code(content) = &entity.content else {
        panic!("text entity expected");
    };
    let Range::Text(range) = entity.source_range else {
        panic!("text range expected");
    };
    assert_eq!(
        crate::utils::slice_text(
            &source.text,
            range.start_byte_offset(),
            range.end_byte_offset()
        )
        .expect("entity source range"),
        content
    );
    let mut covered = vec![false; content.len()];
    for fragment in &entity.fragments {
        let (start, end) = match fragment.range {
            Range::Full => (0, content.len()),
            Range::Byte(local) => (
                usize::try_from(local.start_offset()).expect("fragment start"),
                usize::try_from(local.end_offset()).expect("fragment end"),
            ),
            Range::Text(_) => panic!("fragments store byte offsets without text coordinates"),
        };
        assert!(start < end && end <= content.len());
        let selected = source
            .text
            .get(range.start_byte_offset() + start..range.start_byte_offset() + end)
            .expect("source slice");
        assert!(
            !selected.trim().is_empty(),
            "fragments contain searchable source"
        );
        covered[start..end].fill(true);
    }
    assert!(
        content.char_indices().all(|(offset, character)| {
            character.is_whitespace()
                || covered[offset..offset + character.len_utf8()]
                    .iter()
                    .all(|value| *value)
        }),
        "fragments cover all non-whitespace source, including delimiters"
    );
}

#[test]
fn preserves_typescript_metadata_scope_and_source_ranges() {
    let source = test_source(
        FileFormat::TypeScript,
        "contract.ts",
        &[
            "/** Adds one. */",
            "async function add(value: number): Promise<number> {",
            "  return helper(value);",
            "}",
            "export function publish() { return add(1); }",
            "class Box {",
            "  private value = 1;",
            "  static create() { return new Box(); }",
            "}",
        ]
        .join("\n"),
    );
    let fragments = extract(
        &source,
        ChunkOptions {
            max_chunk_chars: Some(500),
            chunk_overlap_chars: Some(50),
        },
    )
    .expect("typescript extraction");
    let add = named(&fragments, "add");
    let publish = named(&fragments, "publish");
    let create = named(&fragments, "create");
    assert_source_backed(&source, add);
    assert_source_backed(&source, publish);
    assert_source_backed(&source, create);
    assert_eq!(
        test_metadata(add).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            symbol_name: Some("add".to_owned()),
            scope: None,
            signature: Some("async function add(value: number): Promise<number>".to_owned()),
            visibility: None,
            language: Some(CodeLanguage::TypeScript),
            documentation: Some("Adds one.".to_owned()),
        }))
    );
    assert!(matches!(
        &test_metadata(publish),
        Some(EntityMetadata::Code(CodeMetadata { signature: Some(signature), .. })) if signature == "export function publish()"
    ));
    assert_eq!(
        test_metadata(create).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            symbol_name: Some("create".to_owned()),
            scope: Some("Box".to_owned()),
            signature: Some("static create()".to_owned()),
            visibility: None,
            language: Some(CodeLanguage::TypeScript),
            documentation: None,
        }))
    );
    assert!(matches!(
        *add.source_range(),
        Range::Text(range) if range.start_line() == 2
    ));
    assert!(matches!(
        *create.source_range(),
        Range::Text(range) if range.start_line() == 8
    ));
    assert_eq!(
        fragments
            .iter()
            .map(ExtractedEntity::index)
            .collect::<HashSet<_>>()
            .len(),
        fragments.len()
    );
    assert!(
        fragments
            .iter()
            .enumerate()
            .all(|(index, fragment)| fragment.index() == index)
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn preserves_csharp_declarations_scope_signatures_and_ranges() {
    let source = test_source(
        FileFormat::CSharp,
        "Order.cs",
        &[
            "namespace Acme.Core;",
            "/// <summary>Order.</summary>",
            "public partial class Order : Entity",
            "{",
            "    /// Cached limit.",
            "    private const int Limit = 3;",
            "    public int Id { get; init; }",
            "    public string Name => _name;",
            "    public event EventHandler? Saved;",
            "    public int Add(int a, int b) => a + b;",
            "    public void Save() { }",
            "    public record Line(int Qty);",
            "    public struct Point { public int X; }",
            "    public interface IThing { void Run(); }",
            "    public enum Kind { A, B }",
            "}",
        ]
        .join("\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("csharp extraction");
    for name in [
        "Acme.Core",
        "Order",
        "Limit",
        "Id",
        "Name",
        "Saved",
        "Add",
        "Save",
        "Line",
        "Point",
        "X",
        "IThing",
        "Run",
        "Kind",
        "A",
        "B",
    ] {
        assert_source_backed(&source, named(&fragments, name));
    }
    let metadata = |name| {
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name)) else {
            panic!("code metadata expected for {name}");
        };
        metadata
    };
    assert_eq!(metadata("Acme.Core").symbol_type, Some(SymbolType::Module));
    assert_eq!(metadata("Acme.Core").scope, None);
    assert_eq!(
        metadata("Acme.Core").signature.as_deref(),
        Some("namespace Acme.Core")
    );
    assert_eq!(metadata("Order").symbol_type, Some(SymbolType::Class));
    assert_eq!(metadata("Order").scope.as_deref(), Some("Acme.Core"));
    assert_eq!(
        metadata("Order").signature.as_deref(),
        Some("public partial class Order : Entity")
    );
    assert_eq!(
        metadata("Order").documentation.as_deref(),
        Some("<summary>Order.</summary>")
    );
    assert_eq!(metadata("Limit").symbol_type, Some(SymbolType::Value));
    assert_eq!(metadata("Limit").scope.as_deref(), Some("Acme.Core::Order"));
    assert_eq!(
        metadata("Limit").signature.as_deref(),
        Some("private const int Limit")
    );
    assert_eq!(
        metadata("Limit").documentation.as_deref(),
        Some("Cached limit.")
    );
    assert_eq!(metadata("Id").symbol_type, Some(SymbolType::Value));
    assert_eq!(metadata("Id").signature.as_deref(), Some("public int Id"));
    assert_eq!(
        metadata("Name").signature.as_deref(),
        Some("public string Name")
    );
    assert_eq!(
        metadata("Saved").signature.as_deref(),
        Some("public event EventHandler? Saved")
    );
    assert_eq!(metadata("Add").symbol_type, Some(SymbolType::Function));
    assert_eq!(
        metadata("Add").signature.as_deref(),
        Some("public int Add(int a, int b)")
    );
    assert_eq!(
        metadata("Save").signature.as_deref(),
        Some("public void Save()")
    );
    assert_eq!(metadata("Line").symbol_type, Some(SymbolType::Class));
    assert_eq!(metadata("Line").scope.as_deref(), Some("Acme.Core::Order"));
    assert_eq!(metadata("Point").symbol_type, Some(SymbolType::Class));
    assert_eq!(
        metadata("X").scope.as_deref(),
        Some("Acme.Core::Order::Point")
    );
    assert_eq!(metadata("IThing").symbol_type, Some(SymbolType::Interface));
    assert_eq!(
        metadata("Run").scope.as_deref(),
        Some("Acme.Core::Order::IThing")
    );
    assert_eq!(metadata("Kind").symbol_type, Some(SymbolType::Enum));
    assert_eq!(
        metadata("A").scope.as_deref(),
        Some("Acme.Core::Order::Kind")
    );
    assert!(matches!(
        *named(&fragments, "Order").source_range(),
        Range::Text(range) if range.start_line() == 3 && range.end_line() == 16
    ));
    assert!(matches!(
        *named(&fragments, "Acme.Core").source_range(),
        Range::Text(range) if range.start_line() == 1 && range.end_line() == 1
    ));
    assert_eq!(metadata("Order").language, Some(CodeLanguage::CSharp));
}

#[test]
#[allow(clippy::too_many_lines)]
fn csharp_adversarial_declarations_and_gaps_are_source_backed() {
    let source = test_source(
        FileFormat::CSharp,
        "Edge.cs",
        &[
            "using System; // edge_using_marker",
            "namespace Edge",
            "{",
            "    // edge_comment_marker",
            "    [Obsolete]",
            "    public record struct Point(int X, int Y)",
            "    {",
            "        public int this[int index] => index;",
            "        public static Point operator +(Point left, Point right) => left;",
            "        void IFoo.Run<T>(T value) where T : class { }",
            "    }",
            "    public interface IFoo { void Run<T>(T value) where T : class; }",
            "    /// <summary>Documented class.</summary>",
            "    public class Documented { }",
            "    public class Café { public string Naïve { get; set; } = \"ok\"; }",
            "}",
        ]
        .join("\r\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("csharp edge extraction");
    for name in [
        "Point",
        "this",
        "operator+",
        "Run",
        "IFoo",
        "Café",
        "Naïve",
        "Documented",
    ] {
        let entity = named(&fragments, name);
        assert_source_backed(&source, entity);
    }
    let metadata = |name| {
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name)) else {
            panic!("code metadata expected for {name}");
        };
        metadata
    };
    assert_eq!(metadata("Point").documentation, None);
    assert_eq!(
        metadata("Documented").documentation.as_deref(),
        Some("<summary>Documented class.</summary>")
    );
    assert_eq!(metadata("Point").symbol_type, Some(SymbolType::Class));
    assert_eq!(metadata("Point").scope.as_deref(), Some("Edge"));
    assert!(
        metadata("Point")
            .signature
            .as_deref()
            .is_some_and(|s| s.contains("record struct Point"))
    );
    assert_eq!(metadata("this").symbol_type, Some(SymbolType::Value));
    assert_eq!(
        metadata("operator+").symbol_type,
        Some(SymbolType::Function)
    );
    assert_eq!(metadata("Café").symbol_type, Some(SymbolType::Class));
    assert_eq!(metadata("Naïve").symbol_type, Some(SymbolType::Value));
    assert_eq!(metadata("Naïve").scope.as_deref(), Some("Edge::Café"));
    let gap = fragments
        .iter()
        .find(|fragment| {
            matches!(&fragment.content, Content::Code(text) if text.contains("edge_using_marker"))
        })
        .expect("using directive gap entity");
    assert!(test_metadata(gap).is_none());
    let comment_gap = fragments
        .iter()
        .find(|fragment| {
            matches!(&fragment.content, Content::Code(text) if text.contains("edge_comment_marker"))
        })
        .expect("comment gap entity");
    let Range::Text(range) = comment_gap.source_range else {
        panic!("gap range");
    };
    assert_eq!(range.start_line(), 3);
}

#[test]
fn csharp_emits_overloads_partial_declarations_and_each_field_declarator() {
    let source = test_source(
        FileFormat::CSharp,
        "Overloads.cs",
        &[
            "namespace Demo",
            "{",
            "    public partial class Widget",
            "    {",
            "        public int A = 1, B = 2;",
            "        public void Run() => Helper();",
            "        public void Run(int value) { void Nested() { } Local(); }",
            "        void Local() { }",
            "    }",
            "}",
        ]
        .join("\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("csharp extraction");
    let names = fragments
        .iter()
        .filter_map(|fragment| match test_metadata(fragment) {
            Some(EntityMetadata::Code(metadata)) => metadata.symbol_name.clone(),
            _ => None,
        })
        .collect::<Vec<_>>();
    let count = |name: &str| names.iter().filter(|candidate| *candidate == name).count();
    assert_eq!(count("Widget"), 1);
    assert_eq!(count("A"), 1);
    assert_eq!(count("B"), 1);
    assert_eq!(count("Run"), 2, "overloads remain separate declarations");
    assert_eq!(count("Local"), 1, "member methods are declarations");
    assert_eq!(
        count("Nested"),
        1,
        "local functions are nested function entities"
    );
    assert_eq!(count("Helper"), 0);
    for name in ["A", "B", "Run"] {
        assert_source_backed(&source, named(&fragments, name));
    }
    let run = fragments
        .iter()
        .filter(|fragment| {
            matches!(test_metadata(fragment), Some(EntityMetadata::Code(metadata))
                if metadata.symbol_name.as_deref() == Some("Run"))
        })
        .collect::<Vec<_>>();
    let signatures = run
        .iter()
        .map(|fragment| match test_metadata(fragment) {
            Some(EntityMetadata::Code(metadata)) => metadata
                .signature
                .as_deref()
                .expect("overload signature")
                .to_owned(),
            _ => panic!("code metadata"),
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        signatures,
        BTreeSet::from([
            "public void Run()".to_owned(),
            "public void Run(int value)".to_owned()
        ])
    );
    let b = named(&fragments, "B");
    assert!(matches!(
        test_metadata(b),
        Some(EntityMetadata::Code(CodeMetadata { scope: Some(scope), signature: Some(signature), .. }))
            if scope == "Demo::Widget" && signature == "public int B"
    ));
}

#[test]
fn preserves_c_go_and_python_language_specific_metadata() {
    let c_source = test_source(
        FileFormat::C,
        "fixture.c",
        "typedef struct Widget { int value; } Widget;\nstatic int add(int a, int b) { return a + b; }",
    );
    let c = extract(&c_source, ChunkOptions::default()).expect("c extraction");
    assert_eq!(
        test_metadata(named(&c, "Widget")).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Class),
            symbol_name: Some("Widget".to_owned()),
            scope: None,
            signature: Some("typedef struct Widget {} Widget".to_owned()),
            visibility: None,
            language: Some(CodeLanguage::C),
            documentation: None,
        }))
    );
    assert!(matches!(
        &test_metadata(named(&c, "add")),
        Some(EntityMetadata::Code(CodeMetadata { signature: Some(signature), .. })) if signature == "static int add(int a, int b)"
    ));

    let go_source = test_source(
        FileFormat::Go,
        "fixture.go",
        &[
            "package demo",
            "type Widget struct { value int }",
            "func (w *Widget) Value() int { return w.value }",
            "type Reader interface { Read() string }",
        ]
        .join("\n"),
    );
    let go = extract(&go_source, ChunkOptions::default()).expect("go extraction");
    assert_eq!(
        test_metadata(named(&go, "Value")).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            symbol_name: Some("Value".to_owned()),
            scope: Some("Widget".to_owned()),
            signature: Some("func (w *Widget) Value() int".to_owned()),
            visibility: None,
            language: Some(CodeLanguage::Go),
            documentation: None,
        }))
    );
    assert!(matches!(
        &test_metadata(named(&go, "Reader")),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Interface),
            ..
        }))
    ));
    assert!(matches!(
        &test_metadata(named(&go, "Read")),
        Some(EntityMetadata::Code(CodeMetadata { scope: Some(scope), .. })) if scope == "Reader"
    ));

    let python_source = test_source(
        FileFormat::Python,
        "fixture.py",
        "class Service:\n    @staticmethod\n    async def fetch(value: str) -> str:\n        return value",
    );
    let python = extract(&python_source, ChunkOptions::default()).expect("python extraction");
    assert_eq!(
        test_metadata(named(&python, "fetch")).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            symbol_name: Some("fetch".to_owned()),
            scope: Some("Service".to_owned()),
            signature: Some("async def fetch(value: str) -> str:".to_owned()),
            visibility: None,
            language: Some(CodeLanguage::Python),
            documentation: None,
        }))
    );
}

#[test]
fn signatures_preserve_direct_exports_without_implementation_bodies() {
    let source = test_source(
        FileFormat::TypeScript,
        "signatures.ts",
        &[
            "export class Service {",
            "  static create() { return new Service(); }",
            "  private load = async (id: number) => { return id; };",
            "}",
            "export default async function start() { return new Service(); }",
            "export const read = (id: number) => id + 1, write = async () => { return 2; };",
            "const settings = { hidden: 'implementation' };",
            "export const wrapped = memo((id: number) => { return id; });",
            "export declare function declared(value: string): void;",
            "function configure(options = { mode: 'strict  mode' }) { return options; }",
        ]
        .join("\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("typescript extraction");
    for (name, expected) in [
        ("Service", "export class Service"),
        ("create", "static create()"),
        ("load", "private load = async (id: number) =>"),
        ("start", "export default async function start()"),
        ("read", "export const read = (id: number) =>"),
        ("write", "export const write = async () =>"),
        ("settings", "const settings = {}"),
        ("wrapped", "export const wrapped = memo((id: number) => {})"),
        (
            "declared",
            "export declare function declared(value: string): void",
        ),
        (
            "configure",
            "function configure(options = { mode: 'strict  mode' })",
        ),
    ] {
        assert_eq!(signature(&fragments, name), expected, "{name}");
    }
}

#[test]
fn signatures_exclude_python_decorators_and_their_arguments() {
    let source = test_source(
        FileFormat::Python,
        "signatures.py",
        &[
            "@registered(name=\"Service  API\")",
            "class Service:",
            "    @staticmethod",
            "    @route(\"a  b\")",
            "    async def fetch(value: str) -> str:",
            "        return value",
        ]
        .join("\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("python extraction");
    assert_eq!(signature(&fragments, "Service"), "class Service:");
    assert_eq!(
        signature(&fragments, "fetch"),
        "async def fetch(value: str) -> str:"
    );
}

#[test]
fn signatures_exclude_rust_diagnostic_messages() {
    let source = test_source(
        FileFormat::Rust,
        "signatures.rs",
        "#[diagnostic::on_unimplemented(note = \"consider adding Serialize to your type\")]\npub trait Serialize {}",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("rust extraction");
    assert_eq!(signature(&fragments, "Serialize"), "pub trait Serialize");
}

#[test]
fn signatures_exclude_rust_attributes_and_preserve_visibility_and_documentation() {
    let source = test_source(
        FileFormat::Rust,
        "signatures.rs",
        &[
            "#[must_use = \"use  the result\"]",
            "// Load a value.",
            "#[inline]",
            "/// Keep the result.",
            "pub(crate) async unsafe fn load(value: usize) -> usize { value }",
            "pub fn plain() {}",
        ]
        .join("\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("rust extraction");
    assert_eq!(
        signature(&fragments, "load"),
        "pub(crate) async unsafe fn load(value: usize) -> usize"
    );
    assert_eq!(signature(&fragments, "plain"), "pub fn plain()");
    assert!(matches!(
        test_metadata(named(&fragments, "load")),
        Some(EntityMetadata::Code(CodeMetadata { documentation: Some(doc), .. }))
            if doc == "Load a value.\nKeep the result."
    ));
}

#[test]
fn documentation_preserves_rust_doc_attributes_in_source_order() {
    let source = test_source(
        FileFormat::Rust,
        "docs.rs",
        r###"/// First paragraph.
#[doc = "Searchable\n\"quoted\" \x74ext \u{4E2D}\\path"]
#[diagnostic::on_unimplemented(note = "diagnostic_only")]
#[doc = r##"Raw // text with "quotes" and #[markers]."##]
/** Last paragraph. */
pub trait Documented {}
#[doc(hidden)]
#[deprecated(note = "deprecated_only")]
pub fn undocumented() {}"###,
    );
    let entities = extract_for_indexing(
        &source,
        ChunkOptions::default(),
        &mut ExtractionProfile::default(),
    )
    .expect("extraction")
    .fragments;
    let entity = named(&entities, "Documented");
    assert_source_backed(&source, entity);
    let Some(EntityMetadata::Code(metadata)) = test_metadata(entity) else {
        panic!("code metadata expected");
    };
    assert_eq!(
        metadata.documentation.as_deref(),
        Some(
            "First paragraph.\nSearchable\n\"quoted\" text 中\\path\nRaw // text with \"quotes\" and #[markers].\nLast paragraph."
        )
    );
    assert_eq!(metadata.signature.as_deref(), Some("pub trait Documented"));
    assert!(matches!(
        test_metadata(named(&entities, "undocumented")),
        Some(EntityMetadata::Code(CodeMetadata {
            documentation: None,
            ..
        }))
    ));
}

#[test]
fn documentation_follows_declaration_wrappers() {
    let fixtures = [
        (
            FileFormat::JavaScript,
            "docs.js",
            "/** Searchable documentation. */\nexport function read() {}",
            "read",
        ),
        (
            FileFormat::JavaScript,
            "docs.js",
            "/** Searchable documentation. */\nexport const read = () => {};",
            "read",
        ),
        (
            FileFormat::TypeScript,
            "docs.ts",
            "/** Searchable documentation. */\nexport declare function read(): void;",
            "read",
        ),
        (
            FileFormat::TypeScript,
            "docs.ts",
            "/** Searchable documentation. */\nexport default class Service {}",
            "Service",
        ),
        (
            FileFormat::Go,
            "docs.go",
            "package demo\n// Searchable documentation.\ntype Service struct {}",
            "Service",
        ),
        (
            FileFormat::C,
            "docs.c",
            "/** Searchable documentation. */\nstruct Service {};",
            "Service",
        ),
        (
            FileFormat::Cpp,
            "docs.cpp",
            "/** Searchable documentation. */\nclass Service {};",
            "Service",
        ),
        (
            FileFormat::Java,
            "Docs.java",
            "/** Searchable documentation. */\n@Deprecated\nclass Service {}",
            "Service",
        ),
        (
            FileFormat::Python,
            "docs.py",
            "# Searchable documentation.\n@registered\nclass Service:\n    pass",
            "Service",
        ),
    ];
    let mut missing = Vec::new();
    for (format, path, text, name) in fixtures {
        let source = test_source(format, path, text);
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("extraction")
        .fragments;
        let entity = named(&entities, name);
        assert_source_backed(&source, entity);
        let Some(EntityMetadata::Code(metadata)) = test_metadata(entity) else {
            panic!("code metadata expected");
        };
        if metadata.documentation.as_deref() != Some("Searchable documentation.") {
            missing.push((format, text, metadata.documentation.clone()));
        }
        assert!(
            !metadata
                .signature
                .as_deref()
                .expect("signature")
                .contains("Searchable")
        );
    }
    assert!(missing.is_empty(), "missing documentation: {missing:#?}");
}

#[test]
fn documentation_keeps_rust_inner_docs_on_their_owner() {
    let source = test_source(
        FileFormat::Rust,
        "docs.rs",
        "//! Crate documentation.\n#![doc = \"Crate details.\"]\n/// Module summary.\npub mod service {\n    //! Inner module summary.\n    #![doc = \"Additional module details.\"]\n    /*! Final module details. */\n    pub fn undocumented() {}\n}",
    );
    let entities = extract_for_indexing(
        &source,
        ChunkOptions::default(),
        &mut ExtractionProfile::default(),
    )
    .expect("extraction")
    .fragments;
    assert!(matches!(
        test_metadata(named(&entities, "service")),
        Some(EntityMetadata::Code(CodeMetadata { documentation: Some(doc), .. }))
            if doc == "Crate documentation.\nCrate details.\nModule summary.\nInner module summary.\nAdditional module details.\nFinal module details."
    ));
    assert!(matches!(
        test_metadata(named(&entities, "undocumented")),
        Some(EntityMetadata::Code(CodeMetadata {
            documentation: None,
            ..
        }))
    ));
}

#[test]
fn documentation_decodes_rust_strings_without_interpreting_other_attributes() {
    let fixtures = [
        (
            r#"#[ /* comment */ doc = r"literal \n text"]"#,
            Some(r"literal \n text"),
        ),
        (
            r#"#[doc = "first\tsecond\r\nthird\0end\'"]"#,
            Some("first\tsecond\r\nthird\0end'"),
        ),
        ("#[doc = \"first\\\n    second\"]", Some("firstsecond")),
        ("#[doc = \"first\\\r\n    second\"]", Some("firstsecond")),
        (r#"#[doc = "\u{1F600}"]"#, Some("😀")),
        (r#"#[doc = "\xFF"]"#, None),
        (r#"#[doc = "\u{D800}"]"#, None),
        (r#"#[doc = "\q"]"#, None),
        (r#"#[doc = include_str!("external.md")]"#, None),
        (r#"#[tool::doc = "attribute_only"]"#, None),
        (r#"#[other(doc = "attribute_only")]"#, None),
        (r#"#[doc(alias = "attribute_only")]"#, None),
    ];
    for (attribute, expected) in fixtures {
        let source = test_source(
            FileFormat::Rust,
            "docs.rs",
            &format!("{attribute}\npub fn read() {{}}"),
        );
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("extraction")
        .fragments;
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&entities, "read")) else {
            panic!("code metadata expected");
        };
        assert_eq!(metadata.documentation.as_deref(), expected, "{attribute}");
        assert_eq!(metadata.signature.as_deref(), Some("pub fn read()"));
    }
}

#[test]
fn documentation_does_not_cross_symbol_boundaries() {
    let fixtures = [
        (
            FileFormat::TypeScript,
            "docs.ts",
            "/** Parent docs. */\nexport class Service { read() {} }\nexport function other() {}",
            "Service",
            "Parent docs.",
            &["read", "other"][..],
        ),
        (
            FileFormat::JavaScript,
            "docs.js",
            "/** Wrapper docs. */\nexport /* Local docs. */ function read() {}\nexport function other() {}",
            "read",
            "Wrapper docs.\nLocal docs.",
            &["other"],
        ),
        (
            FileFormat::Go,
            "docs.go",
            "package demo\n// Group docs.\ntype (\n// Local docs.\nService struct {}\n)\ntype Other struct {}",
            "Service",
            "Group docs.\nLocal docs.",
            &["Other"],
        ),
    ];
    for (format, path, text, name, expected, undocumented) in fixtures {
        let source = test_source(format, path, text);
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("extraction")
        .fragments;
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&entities, name)) else {
            panic!("code metadata expected");
        };
        assert_eq!(
            metadata.documentation.as_deref(),
            Some(expected),
            "{format:?}"
        );
        for name in undocumented {
            assert!(
                matches!(
                    test_metadata(named(&entities, name)),
                    Some(EntityMetadata::Code(CodeMetadata {
                        documentation: None,
                        ..
                    }))
                ),
                "{format:?}: {name}"
            );
        }
    }
}

#[test]
fn signatures_exclude_prose_across_languages() {
    let fixtures = [
        (
            FileFormat::Rust,
            "fixture.rs",
            r##"#[cfg_attr(feature = "std", deprecated(note = r#"use another type ] )"#))]
#[doc = "A human-readable type description."]
pub trait Serialize<T /* prose */>: Sized
where T: Send {
#[must_use = "remember this type"]
fn serialize(#[allow(unused, reason = "unused type")] value: T) -> Result<(), Error>;
}"##,
            &[
                ("Serialize", "pub trait Serialize<T >: Sized where T: Send"),
                ("serialize", "fn serialize( value: T) -> Result<(), Error>"),
            ][..],
        ),
        (
            FileFormat::TypeScript,
            "fixture.ts",
            r#"export /* exported prose */ default class Service {
@deprecated("use another type")
load: (value: string) => Result;
}
export /* export prose */ const read /* binding prose */ = (value: Input /* parameter prose */): Output => value;
interface Options {
/** Top-level prose. */
config?: {
    /** Nested type prose. */
    mode: "fast" | "safe";
};
}"#,
            &[
                ("Service", "export default class Service"),
                ("load", "load: (value: string) => Result"),
                ("read", "export const read = (value: Input ): Output =>"),
                ("config", "config?: { mode: \"fast\" | \"safe\"; }"),
            ],
        ),
        (
            FileFormat::JavaScript,
            "fixture.js",
            "export /* export prose */ function read(value /* parameter prose */) { return value; }",
            &[("read", "export function read(value )")],
        ),
        (
            FileFormat::Java,
            "Fixture.java",
            r#"@Deprecated(since = "use another type")
public class Service {
@SuppressWarnings("human type description")
public String read(@Named("parameter prose") String value /* comment prose */) { return value; }
}"#,
            &[
                ("Service", "public class Service"),
                ("read", "public String read( String value )"),
            ],
        ),
        (
            FileFormat::Cpp,
            "fixture.cpp",
            r#"[[deprecated("use another type")]] int read(int value /* prose */) { return value; }"#,
            &[("read", "int read(int value )")],
        ),
        (
            FileFormat::C,
            "fixture.c",
            "__attribute__((deprecated(\"use another type\"))) int/**/read(int value) { return value; }",
            &[("read", "int read(int value)")],
        ),
        (
            FileFormat::Go,
            "fixture.go",
            "package demo\nfunc read(value /* prose */ string) string { return value }",
            &[("read", "func read(value string) string")],
        ),
        (
            FileFormat::Python,
            "fixture.py",
            "@deprecated(\"use another type\")\ndef read(\n    value: str, # parameter prose\n) -> str:\n    return value",
            &[("read", "def read( value: str, ) -> str:")],
        ),
    ];
    for (format, path, text, expected) in fixtures {
        let source = test_source(format, path, text);
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("code extraction for indexing")
        .fragments;
        for &(name, expected_signature) in expected {
            let entity = named(&entities, name);
            assert_source_backed(&source, entity);
            assert_eq!(
                signature(&entities, name)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                expected_signature,
                "{format:?}: {name}"
            );
        }
    }
}

#[test]
fn signatures_preserve_literals_that_look_like_comments_or_attributes() {
    let source = test_source(
        FileFormat::TypeScript,
        "literals.ts",
        r##"export function read(value: "/*type*/" | "//type" = "//type", marker = "#[type]  @type") { return value; }"##,
    );
    let entities = extract_for_indexing(
        &source,
        ChunkOptions::default(),
        &mut ExtractionProfile::default(),
    )
    .expect("typescript extraction")
    .fragments;
    assert_eq!(
        signature(&entities, "read"),
        r##"export function read(value: "/*type*/" | "//type" = "//type", marker = "#[type]  @type")"##
    );
}

#[test]
fn classifies_enums_across_languages() {
    let fixtures = [
        (
            FileFormat::C,
            "enum State { READY };",
            "State",
            Some(SymbolType::Enum),
        ),
        (
            FileFormat::C,
            "typedef enum { READY } State;",
            "State",
            Some(SymbolType::Enum),
        ),
        (
            FileFormat::Cpp,
            "enum class State { Ready };",
            "State",
            Some(SymbolType::Enum),
        ),
        (
            FileFormat::Java,
            "enum State { READY }",
            "State",
            Some(SymbolType::Enum),
        ),
        (
            FileFormat::Rust,
            "enum State { Ready }",
            "State",
            Some(SymbolType::Enum),
        ),
        (
            FileFormat::TypeScript,
            "enum State { Ready }",
            "State",
            Some(SymbolType::Enum),
        ),
    ];

    for (format, text, name, expected) in fixtures {
        let source = test_source(format, "fixture", text);
        let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name)) else {
            panic!("expected code metadata for {format:?} {name}");
        };
        assert_eq!(metadata.symbol_type, expected, "{format:?}: {text}");
    }
}

#[test]
fn classifies_classes_interfaces_and_aliases() {
    let fixtures = [
        (
            FileFormat::Cpp,
            "struct User {};",
            "User",
            Some(SymbolType::Class),
        ),
        (
            FileFormat::Java,
            "record User(int id) {}",
            "User",
            Some(SymbolType::Class),
        ),
        (
            FileFormat::Go,
            "package demo\ntype User struct { id int }",
            "User",
            Some(SymbolType::Class),
        ),
        (
            FileFormat::Rust,
            "struct User { id: u64 }",
            "User",
            Some(SymbolType::Class),
        ),
        (
            FileFormat::Rust,
            "impl Read for User { fn read(&self) {} }",
            "User",
            Some(SymbolType::Class),
        ),
        (
            FileFormat::Java,
            "@interface Label {}",
            "Label",
            Some(SymbolType::Interface),
        ),
        (
            FileFormat::Rust,
            "trait Read { fn read(&self); }",
            "Read",
            Some(SymbolType::Interface),
        ),
        (
            FileFormat::TypeScript,
            "interface Read { read(): void; }",
            "Read",
            Some(SymbolType::Interface),
        ),
        (
            FileFormat::C,
            "typedef int UserID;",
            "UserID",
            Some(SymbolType::Alias),
        ),
        (
            FileFormat::Go,
            "package demo\ntype UserID = int",
            "UserID",
            Some(SymbolType::Alias),
        ),
        (
            FileFormat::Rust,
            "type UserID = u64;",
            "UserID",
            Some(SymbolType::Alias),
        ),
        (
            FileFormat::TypeScript,
            "type UserID = number;",
            "UserID",
            Some(SymbolType::Alias),
        ),
    ];

    for (format, text, name, expected) in fixtures {
        let source = test_source(format, "fixture", text);
        let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name)) else {
            panic!("expected code metadata for {format:?} {name}");
        };
        assert_eq!(metadata.symbol_type, expected, "{format:?}: {text}");
    }
}

#[test]
fn keeps_unclassified_type_declarations_without_value_fallback() {
    let fixtures = [
        (
            FileFormat::Go,
            "package demo\ntype UserID int",
            "UserID",
            None,
        ),
        (
            FileFormat::Rust,
            "union Data { integer: u32, float: f32 }",
            "Data",
            None,
        ),
        (
            FileFormat::C,
            "typedef union { int integer; float real; } Data;",
            "Data",
            None,
        ),
    ];

    for (format, text, name, expected) in fixtures {
        let source = test_source(format, "fixture", text);
        let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
        let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, name)) else {
            panic!("expected code metadata for {format:?} {name}");
        };
        assert_eq!(metadata.symbol_type, expected, "{format:?}: {text}");
    }
}

#[test]
fn cpp_namespaces_are_scopes_not_entities() {
    let source = test_source(
        FileFormat::Cpp,
        "fixture.cpp",
        "namespace api { int run() { return 1; } }",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
    let names = fragments
        .iter()
        .filter_map(|fragment| match test_metadata(fragment) {
            Some(EntityMetadata::Code(metadata)) => metadata.symbol_name.as_deref(),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["run"]);
    let Some(EntityMetadata::Code(metadata)) = test_metadata(named(&fragments, "run")) else {
        panic!("expected code metadata for run");
    };
    assert_eq!(metadata.scope.as_deref(), Some("api"));
}

#[test]
fn extracts_named_modules_and_values_without_local_variable_expansion() {
    let fixtures = [
        (
            FileFormat::Rust,
            "mod api { pub fn run() {} }",
            "api",
            SymbolType::Module,
        ),
        (
            FileFormat::TypeScript,
            "namespace api { export function run() {} }",
            "api",
            SymbolType::Module,
        ),
        (
            FileFormat::TypeScript,
            "declare module 'api' { export function run(): void; }",
            "'api'",
            SymbolType::Module,
        ),
        (
            FileFormat::Rust,
            "const LIMIT: usize = 8;",
            "LIMIT",
            SymbolType::Value,
        ),
        (
            FileFormat::Rust,
            "static LIMIT: usize = 8;",
            "LIMIT",
            SymbolType::Value,
        ),
        (
            FileFormat::JavaScript,
            "const limit = 8;",
            "limit",
            SymbolType::Value,
        ),
        (
            FileFormat::TypeScript,
            "class User { name: string; }",
            "name",
            SymbolType::Value,
        ),
        (
            FileFormat::TypeScript,
            "interface User { name: string; }",
            "name",
            SymbolType::Value,
        ),
        (
            FileFormat::Java,
            "class User { int limit = 8; }",
            "limit",
            SymbolType::Value,
        ),
        (
            FileFormat::Java,
            "interface User { int LIMIT = 8; }",
            "LIMIT",
            SymbolType::Value,
        ),
    ];
    for (format, text, name, expected) in fixtures {
        let source = test_source(format, "fixture", text);
        let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
        assert!(
            matches!(
                test_metadata(named(&fragments, name)),
                Some(EntityMetadata::Code(CodeMetadata { symbol_type: Some(actual), .. })) if *actual == expected
            ),
            "{format:?}: {text}"
        );
    }

    let source = test_source(
        FileFormat::TypeScript,
        "locals.ts",
        "const limit = 8; function run() { const local = 1; return local; } const { nested } = input;",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("symbol extraction");
    let names = fragments
        .iter()
        .filter_map(|fragment| match test_metadata(fragment) {
            Some(EntityMetadata::Code(metadata)) => metadata.symbol_name.as_deref(),
            _ => None,
        })
        .collect::<Vec<_>>();
    // Phase 8: top-level destructuring bindings are indexed as values, while
    // variables inside function bodies remain opaque to the outline extractor.
    assert_eq!(names, ["limit", "run", "nested"]);
}

#[test]
fn anonymous_class_methods_remain_searchable_in_host_entity_source() {
    // Accepted Phase 3/4 contract: anonymous class and object-expression
    // bodies are opaque to the outline frontend. The host declaration keeps
    // the complete source range, so the nested method stays indexed as part
    // of the host entity rather than as a separate metadata entity.
    for (format, text, host) in [
        (
            FileFormat::JavaScript,
            "const Worker = class { run() {} };",
            "Worker",
        ),
        (
            FileFormat::TypeScript,
            "const Worker = class { run() {} };",
            "Worker",
        ),
        (
            FileFormat::JavaScript,
            "class Host { Worker = class { run() {} }; }",
            "Worker",
        ),
        (
            FileFormat::Java,
            "class Host { Object worker = new Object() { void run() {} }; }",
            "worker",
        ),
    ] {
        let source = test_source(format, "fixture", text);
        let fragments =
            extract(&source, ChunkOptions::default()).expect("anonymous class extraction");
        let entity = named(&fragments, host);
        assert_source_backed(&source, entity);
        let Content::Code(content) = &entity.content else {
            panic!("code content expected");
        };
        assert!(content.contains("run("), "{format:?}: {text}");
    }
}

#[test]
fn impl_class_keeps_method_metadata_and_complete_source() {
    let source = test_source(
        FileFormat::Rust,
        "fixture.rs",
        &format!(
            "impl User {{\n    fn name(&self) -> &str {{\n        \"{}\"\n    }}\n}}",
            "a".repeat(300)
        ),
    );
    let fragments = extract(
        &source,
        ChunkOptions {
            max_chunk_chars: Some(160),
            chunk_overlap_chars: Some(20),
        },
    )
    .expect("impl extraction");
    let owner = named(&fragments, "User");
    assert!(owner.fragments.len() > 1);
    assert!(matches!(
        test_metadata(owner),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Class),
            ..
        }))
    ));
    assert_source_backed(&source, owner);
    assert_eq!(owner.content, Content::Code(source.text.into_owned()));
    assert!(matches!(
        test_metadata(named(&fragments, "name")),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            ..
        }))
    ));
}

#[test]
fn supports_the_typescript_language_matrix() {
    let fixtures = [
        (
            FileFormat::C,
            "fixture.c",
            "int add(int a, int b) { return a + b; }",
            "add",
        ),
        (
            FileFormat::Cpp,
            "fixture.cpp",
            "class Widget { public: int value() { return 1; } };",
            "Widget",
        ),
        (
            FileFormat::Go,
            "fixture.go",
            "package main\nfunc Add(a int, b int) int { return a + b }",
            "Add",
        ),
        (
            FileFormat::Java,
            "fixture.java",
            "class Widget { public int value() { return 1; } }",
            "Widget",
        ),
        (
            FileFormat::Python,
            "fixture.py",
            "class Widget:\n    def value(self):\n        return 1",
            "Widget",
        ),
        (
            FileFormat::Rust,
            "fixture.rs",
            "pub struct Widget { value: i32 }\nimpl Widget { pub fn value(&self) -> i32 { self.value } }",
            "Widget",
        ),
        (
            FileFormat::JavaScript,
            "fixture.js",
            "/** docs */\nexport class Widget { static value() { return 1; } }",
            "Widget",
        ),
        (
            FileFormat::TypeScript,
            "fixture.tsx",
            "export function Widget() { return <div>Hello</div>; }",
            "Widget",
        ),
    ];
    for (format, path, source_text, expected) in fixtures {
        let source = test_source(format, path, source_text);
        let fragments = extract(
            &source,
            ChunkOptions {
                max_chunk_chars: Some(500),
                chunk_overlap_chars: Some(50),
            },
        )
        .unwrap_or_else(|error| panic!("{format:?}: {error}"));
        assert!(
            fragments.iter().any(|fragment| matches!(
                &test_metadata(fragment),
                Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == expected
            )),
            "{format:?} should expose {expected}"
        );
    }
}

#[test]
fn long_entities_preserve_headers_delimiters_and_large_whitespace_gaps() {
    for (format, path, text) in [
        (
            FileFormat::TypeScript,
            "large.ts",
            format!(
                "export function orchestrate() {{\r\n  load();\r\n{}  finalize();\r\n}}",
                "\r\n".repeat(100)
            ),
        ),
        (
            FileFormat::Python,
            "spaced.py",
            format!(
                "def spaced() -> str:\n    first_value = prepare()\n{}    return first_value",
                "\n".repeat(100)
            ),
        ),
    ] {
        let source = test_source(format, path, &text);
        let entities = extract_for_indexing(
            &source,
            ChunkOptions {
                max_chunk_chars: Some(120),
                chunk_overlap_chars: Some(18),
            },
            &mut ExtractionProfile::default(),
        )
        .expect("structured source")
        .fragments;
        let entity = &entities[0];
        assert_source_backed(&source, entity);
        for fragment in &entity.fragments {
            let Content::Code(text) = &entity.content else {
                panic!("text entity expected");
            };
            let Range::Byte(range) = fragment.range else {
                panic!("chunked entity expected");
            };
            let start = usize::try_from(range.start_offset()).expect("fragment start");
            let end = usize::try_from(range.end_offset()).expect("fragment end");
            let content = Content::Code(text[start..end].to_owned());
            let vector = vector_content_for_fragment(&content, entity.metadata.as_ref(), Some(120));
            let [Content::Code(vector)] = vector.as_slice() else {
                panic!("text embedding");
            };
            assert!(crate::utils::utf16_len(vector) <= 120);
            assert!(vector.starts_with("symbol: function"));
        }
    }
}

#[test]
fn remaps_component_script_blocks_and_preserves_fallbacks() {
    let source = test_source(
        FileFormat::Svelte,
        "fixture.svelte",
        &[
            "<h1>你好 😀</h1>",
            "<script>",
            "export const first = () => 1;",
            "</script>",
            "<p>中间</p>",
            "<script lang=\"ts\">",
            "export function second(value: number) { return value; }",
            "</script>",
        ]
        .join("\r\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("svelte extraction");
    let first = named(&fragments, "first");
    let second = named(&fragments, "second");
    assert_source_backed(&source, first);
    assert_source_backed(&source, second);
    assert!(matches!(
        first.source_range(),
        Range::Text(range) if range.start_line() == 3
    ));
    assert!(matches!(
        second.source_range(),
        Range::Text(range) if range.start_line() == 7
    ));

    let inline_script = test_source(
        FileFormat::Vue,
        "inline.vue",
        "<p>你好 😀</p><script>export function inline() { return 1; }</script>",
    );
    let fragments =
        extract(&inline_script, ChunkOptions::default()).expect("inline script extraction");
    let inline = named(&fragments, "inline");
    assert_source_backed(&inline_script, inline);
    let Range::Text(range) = inline.source_range() else {
        panic!("text range expected");
    };
    assert_eq!(range.start_line(), 1);
    assert_eq!(
        range.start_byte_column(),
        "<p>你好 😀</p><script>export ".len()
    );

    let plain_script = test_source(
        FileFormat::Vue,
        "plain.vue",
        "<template>你好 😀</template>\r\n<script lang=\"ts\">\r\n// 没有声明\r\n</script>",
    );
    let fallback = extract(&plain_script, ChunkOptions::default()).expect("script fallback");
    assert_eq!(fallback.len(), 1);
    assert_source_backed(&plain_script, &fallback[0]);
    assert_eq!(
        test_content(&fallback[0]),
        Content::Code("\r\n// 没有声明\r\n".to_owned())
    );
    assert!(test_metadata(&fallback[0]).is_none());
    assert!(matches!(
        fallback[0].source_range(),
        Range::Text(range) if range.end_line() == 4 && range.end_byte_column() == 0
    ));

    let no_script = test_source(FileFormat::Svelte, "plain.svelte", "<h1>No script</h1>");
    let fallback = extract(&no_script, ChunkOptions::default()).expect("component fallback");
    assert_eq!(fallback.len(), 1);
    assert_eq!(
        test_content(&fallback[0]),
        Content::Code(no_script.text.into_owned())
    );
    assert!(test_metadata(&fallback[0]).is_none());
}

#[test]
fn preserves_local_fragment_ranges_across_component_script_blocks() {
    let body = (0..12)
        .map(|index| format!("  const value{index} = step({index});"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let text = format!(
        "<p>你好 😀</p><script>export function first() {{\r\n{body}\r\n}}\r\n</script>\r\n\
         <script lang=\"ts\">export function second() {{\r\n{body}\r\n}}\r\n</script>"
    );
    for (format, path) in [
        (FileFormat::Vue, "fixture.vue"),
        (FileFormat::Svelte, "fixture.svelte"),
    ] {
        let source = test_source(format, path, &text);
        let fragments = extract(
            &source,
            ChunkOptions {
                max_chunk_chars: Some(100),
                chunk_overlap_chars: Some(10),
            },
        )
        .expect("component extraction");
        let first = named(&fragments, "first");
        let second = named(&fragments, "second");
        assert!(first.fragments.len() > 1);
        assert!(second.fragments.len() > 1);
        assert_ne!(first.index, second.index);
        for (index, entity) in fragments.iter().enumerate() {
            assert_eq!(entity.index, index);
            assert_source_backed(&source, entity);
        }
    }
}

#[test]
fn unicode_windows_are_source_backed_and_character_bounded() {
    let source = test_source(
        FileFormat::TypeScript,
        "unicode.ts",
        &format!(
            "export function emoji() {{ return \"{}\"; }}",
            "😀".repeat(80)
        ),
    );
    for (max_chars, overlap_chars) in [(1, 0), (31, 7)] {
        let fragments = extract(
            &source,
            ChunkOptions {
                max_chunk_chars: Some(max_chars),
                chunk_overlap_chars: Some(overlap_chars),
            },
        )
        .expect("unicode extraction");
        let entity = named(&fragments, "emoji");
        assert!(entity.fragments.len() > 2);
        assert_source_backed(&source, entity);
        for fragment in &entity.fragments {
            let Content::Code(text) = &entity.content else {
                panic!("text entity expected");
            };
            let Range::Byte(range) = fragment.range else {
                panic!("chunked entity expected");
            };
            let start = usize::try_from(range.start_offset()).expect("fragment start");
            let end = usize::try_from(range.end_offset()).expect("fragment end");
            assert!(text[start..end].chars().count() <= max_chars);
        }
    }
}

#[test]
fn reports_utf8_byte_offsets_before_structured_entities() {
    let source = test_source(
        FileFormat::TypeScript,
        "offsets.ts",
        "const prefix = \"你好 😀\";\r\nexport function afterEmoji() { return true; }",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("offset extraction");
    let fragment = named(&fragments, "afterEmoji");
    assert_source_backed(&source, fragment);
    let Range::Text(range) = *fragment.source_range() else {
        panic!("text range expected");
    };
    assert_eq!(
        range,
        TextRange::from_coordinates(
            "const prefix = \"你好 😀\";\r\nexport ".len(),
            source.text.len(),
            2,
            2,
            "export ".len(),
            "export function afterEmoji() { return true; }".len(),
        )
        .expect("function coordinates")
    );
}

#[test]
fn csharp_local_function_is_nested_entity_with_enclosing_breadcrumb() {
    let source = test_source(
        FileFormat::CSharp,
        "Service.cs",
        &[
            "namespace Acme {",
            "    class Service {",
            "        void Run() {",
            "            int Helper(int value) { return value + 1; }",
            "            _ = Helper(1);",
            "        }",
            "    }",
            "}",
        ]
        .join("\n"),
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("csharp extraction");
    let helper = named(&fragments, "Helper");
    assert_eq!(
        fragments
            .iter()
            .filter(|fragment| matches!(
                &test_metadata(fragment),
                Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == "Helper"
            ))
            .count(),
        1,
        "local function emitted exactly once"
    );
    assert!(matches!(
        test_metadata(helper).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            scope: Some(scope),
            ..
        })) if scope == "Acme::Service::Run"
    ));
}

#[test]
fn python_nested_def_is_entity_with_enclosing_breadcrumb() {
    let source = test_source(
        FileFormat::Python,
        "nested.py",
        "def outer():\n    def inner():\n        return 1\n    return inner()",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("python extraction");
    let inner = named(&fragments, "inner");
    assert!(matches!(
        test_metadata(inner).cloned(),
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            scope: Some(scope),
            ..
        })) if scope == "outer"
    ));
}

#[test]
fn python_decorated_function_nested_def_is_not_duplicated() {
    let source = test_source(
        FileFormat::Python,
        "decorated.py",
        "def register(function):\n    return function\n\n@register\ndef outer():\n    def inner():\n        return 1\n    return inner",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("python extraction");
    for name in ["outer", "inner"] {
        assert_eq!(
            fragments
                .iter()
                .filter(|fragment| matches!(
                    &test_metadata(fragment),
                    Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(symbol), .. })) if symbol == name
                ))
                .count(),
            1,
            "{name} emitted exactly once"
        );
    }
    let inner = named(&fragments, "inner");
    assert!(matches!(
        test_metadata(inner).cloned(),
        Some(EntityMetadata::Code(CodeMetadata { scope: Some(scope), .. })) if scope == "outer"
    ));
}

#[test]
fn javascript_nested_function_stays_inside_opaque_function_entity() {
    // Accepted Phase 3/4 contract: JS/TS function bodies are opaque. The
    // nested declaration is not a separate entity, but its complete source
    // remains searchable inside the outer function entity.
    let source = test_source(
        FileFormat::JavaScript,
        "nested.js",
        "function outer() {\n  function inner() { return 1; }\n  return inner();\n}",
    );
    let fragments = extract(&source, ChunkOptions::default()).expect("javascript extraction");
    let outer = named(&fragments, "outer");
    assert_source_backed(&source, outer);
    let Content::Code(content) = &outer.content else {
        panic!("code content expected");
    };
    assert!(content.contains("function inner()"));
    assert!(
        !fragments.iter().any(|fragment| matches!(
            test_metadata(fragment),
            Some(EntityMetadata::Code(CodeMetadata { symbol_name: Some(name), .. })) if name == "inner"
        )),
        "nested JS function is intentionally part of the opaque outer body"
    );
}

#[test]
fn syntax_error_has_bounded_recovery_and_keeps_source_searchable() {
    // Phase 4 contract: malformed input has bounded recovery instead of
    // discarding all structure via a whole-file fallback. The recovered
    // declaration stays source-backed and keeps the malformed body searchable.
    let source = test_source(
        FileFormat::Python,
        "broken.py",
        "def broken():\n    return ) BROKEN_TOKEN_XYZZY",
    );
    let mut profile = ExtractionProfile::default();
    let output = extract_for_indexing(&source, ChunkOptions::default(), &mut profile)
        .expect("bounded recovery extraction");
    assert_eq!(profile.code_parse_error_fallbacks, 0);
    assert!(!output.fragments.is_empty());
    for fragment in &output.fragments {
        assert_source_backed(&source, fragment);
    }
    let broken = named(&output.fragments, "broken");
    let Content::Code(text) = &broken.content else {
        panic!("recovered code entity expected");
    };
    assert!(text.contains("def broken"));
    assert!(text.contains("BROKEN_TOKEN_XYZZY"));
}

#[test]
fn javascript_and_typescript_multi_binding_declarations_have_unique_stable_ids() {
    use std::collections::HashSet;

    use crate::domain::{EntityId, FileId};

    let fixtures = [
        (
            FileFormat::JavaScript,
            "destructure.mjs",
            "const { cdp, close } = await openChrome();\nconst [tab, extra] = process.argv.slice(2);",
            &["cdp", "close", "tab", "extra"][..],
        ),
        (
            FileFormat::JavaScript,
            "declarators.js",
            "const fs = require('fs'), os = require('os'), path = require('path');",
            &["fs", "os", "path"][..],
        ),
        (
            FileFormat::TypeScript,
            "exported.ts",
            "export const { dialogRef, headerRef: header, reset: resetPosition = noop, ...rest } = useDialog();",
            &["dialogRef", "header", "resetPosition", "rest"][..],
        ),
        (
            FileFormat::TypeScript,
            "typed.ts",
            "const { a, b: c }: Props = source, [d, e] = pair;",
            &["a", "c", "d", "e"][..],
        ),
    ];
    for (format, path, text, expected_names) in fixtures {
        let source = test_source(format, path, text);
        let extract_ids = || {
            let fragments = extract_for_indexing(
                &source,
                ChunkOptions::default(),
                &mut ExtractionProfile::default(),
            )
            .expect("code extraction")
            .fragments;
            let mut ids = Vec::new();
            let mut names = HashSet::new();
            for entity in &fragments {
                let Some(EntityMetadata::Code(metadata)) = test_metadata(entity) else {
                    panic!("{format:?}: code metadata expected");
                };
                let name = metadata.symbol_name.clone().expect("symbol name");
                assert_source_backed(&source, entity);
                let id = EntityId::new(FileId::new(7), &entity.content, entity.source_range)
                    .expect("entity ID");
                assert!(
                    ids.iter().all(|existing: &String| existing != id.as_str()),
                    "{format:?}: duplicate entity ID for {name}"
                );
                ids.push(id.as_str().to_owned());
                names.insert(name);
            }
            (ids, names)
        };
        let (ids, names) = extract_ids();
        let (repeated_ids, repeated_names) = extract_ids();
        assert_eq!(ids, repeated_ids, "{format:?}: unstable entity IDs");
        assert_eq!(names, repeated_names, "{format:?}: unstable entity names");
        for expected in expected_names {
            assert!(
                names.contains(*expected),
                "{format:?}: missing binding {expected}"
            );
        }
    }
}

/// Equivalence gate for the arena-native experiment: dumps, for every
/// extracted entity, one canonical JSONL line (relative path, byte
/// range, serialized metadata). Run twice (baseline branch and arena
/// branch) over the same root and diff the outputs; they must be
/// byte-identical. Env-gated, no-op without the variables.
///
/// ZG_SNAPSHOT_ROOT=/path/to/root ZG_SNAPSHOT_OUT=/tmp/snap.jsonl \
///   cargo test -p zg-engine --lib dump_entity_metadata_snapshot
#[test]
fn dump_entity_metadata_snapshot() {
    let (Ok(root), Ok(out)) = (
        std::env::var("ZG_SNAPSHOT_ROOT"),
        std::env::var("ZG_SNAPSHOT_OUT"),
    ) else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if entry.file_name() != ".zvec-grep" && entry.file_name() != ".git" {
                    stack.push(path);
                }
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut lines: Vec<String> = Vec::new();
    for path in &files {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some(format) = FileFormat::ALL.iter().copied().find(|f| {
            f != &FileFormat::Unknown
                && f.extensions()
                    .iter()
                    .any(|e| file_name.ends_with(&format!(".{e}")))
        }) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let source = super::super::TextSource {
            relative_path: crate::domain::SourcePath::new(&relative).expect("relative path"),
            formats: vec![format],
            text: std::borrow::Cow::Owned(text),
        };
        let mut profile = ExtractionProfile::default();
        let Ok(extracted) = extract_for_indexing(&source, ChunkOptions::default(), &mut profile)
        else {
            lines.push(format!(
                "{{\"path\":{},\"error\":true}}",
                serde_json::to_string(&relative).expect("serialize relative path")
            ));
            continue;
        };
        for entity in &extracted.fragments {
            let metadata = entity
                .metadata
                .as_ref()
                .map(|m| serde_json::to_value(m).expect("metadata json"));
            lines.push(format!(
                "{{\"metadata\":{},\"path\":{},\"range\":{}}}",
                serde_json::to_string(&metadata).expect("serialize metadata"),
                serde_json::to_string(&relative).expect("serialize relative path"),
                serde_json::to_string(&entity.source_range).expect("serialize source range"),
            ));
        }
    }
    lines.sort();
    std::fs::write(&out, lines.join("\n") + "\n").expect("write snapshot");
}

#[test]
fn unsupported_and_declaration_free_code_fall_back_to_plain_text() {
    for source in [
        test_source(FileFormat::Ruby, "fixture.rb", "puts 'hello'"),
        test_source(FileFormat::TypeScript, "plain.ts", "// no declarations"),
    ] {
        let fragments = extract(&source, ChunkOptions::default()).expect("fallback");
        assert_eq!(fragments.len(), 1);
        assert_eq!(
            test_content(&fragments[0]),
            Content::Code(source.text.into_owned())
        );
        assert!(test_metadata(&fragments[0]).is_none());
    }
}
#[test]
fn multi_declarator_fields_and_c_typedef_unions_have_unique_entity_ranges() {
    let fixtures = [
        (
            FileFormat::C,
            "types.h",
            "typedef union _Mode { int value; } Mode; typedef struct _Info { int x; } Info;",
            &["Mode", "Info"][..],
            &["_Mode", "_Info"][..],
        ),
        (
            FileFormat::C,
            "multi.c",
            "struct Pair { int a; } first, second;",
            &["first", "second"][..],
            &[][..],
        ),
        (
            FileFormat::Go,
            "vars.go",
            "package p\nvar A, B []string\n",
            &["A", "B"][..],
            &[][..],
        ),
        (
            FileFormat::Java,
            "Fields.java",
            "class Fields { protected String[] getters, setters; }",
            &["getters", "setters"][..],
            &[][..],
        ),
        (
            FileFormat::CSharp,
            "Fields.cs",
            "class Fields { private const short A = 1, B = 2, C = 3; }",
            &["A", "B", "C"][..],
            &[][..],
        ),
    ];
    for (format, path, text, present, absent) in fixtures {
        let source = test_source(format, path, text);
        let entities = extract_for_indexing(
            &source,
            ChunkOptions::default(),
            &mut ExtractionProfile::default(),
        )
        .expect("extraction")
        .fragments;
        let mut ranges = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for entity in &entities {
            let Some(EntityMetadata::Code(metadata)) = test_metadata(entity) else {
                continue;
            };
            let name = metadata.symbol_name.clone().unwrap_or_default();
            assert!(
                ranges.insert(format!("{:?}", entity.source_range)),
                "{format:?}: duplicate range for {name}"
            );
            names.insert(name);
        }
        for name in present {
            assert!(names.contains(*name), "{format:?}: missing {name}");
        }
        for name in absent {
            assert!(!names.contains(*name), "{format:?}: unexpected {name}");
        }
    }
}
