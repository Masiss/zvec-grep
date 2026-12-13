    use std::fmt::Write as _;

    use super::*;
    use crate::domain::CodeMetadata;

    fn metadata(kind: SymbolType, name: &str) -> EntityMetadata {
        EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(kind),
            symbol_name: Some(name.into()),
            scope: None,
            signature: None,
            documentation: None,
            visibility: None,
            language: None,
        })
    }

    #[test]
    fn legacy_metadata_without_language_keeps_filename_fallback() {
        for language in [None, Some(serde_json::Value::Null)] {
            let mut value = serde_json::json!({
                "kind": "code", "symbol_type": "function", "symbol_name": "load"
            });
            if let Some(language) = language {
                value["language"] = language;
            }
            let legacy: EntityMetadata = serde_json::from_value(value).expect("legacy metadata");
            let source = Content::Code("def load():\n    return refresh()".into());
            assert!(
                code_outline(Path::new("tool.py"), &source, Some(&legacy))
                    .expect("filename fallback")
                    .ends_with("calls: refresh")
            );
            assert!(code_outline(Path::new("bin/tool"), &source, Some(&legacy)).is_none());
        }
    }

    #[test]
    fn stored_language_takes_precedence_over_filename() {
        let mut metadata = metadata(SymbolType::Function, "load");
        let EntityMetadata::Code(code) = &mut metadata else {
            unreachable!()
        };
        code.language = Some(Language::Python);
        assert!(
            code_outline(
                Path::new("tool.js"),
                &Content::Code("def load():\n    return refresh()".into()),
                Some(&metadata),
            )
            .expect("stored language")
            .ends_with("calls: refresh")
        );
    }

    #[test]
    fn stored_functions_keep_syntactic_calls_in_source_order() {
        let source = "TEST_F(QueryInfoTest, Aggregation) {\n  auto engine = SQLEngine::create();\n  engine->parse_request();\n  ASSERT_EQ(meta_.get(), meta_.get());\n}";
        let extracted = crate::extraction::extract_for_indexing(
            &crate::extraction::TextSource {
                relative_path: crate::domain::SourcePath::new("missing.cpp").expect("source path"),
                formats: vec![FileFormat::Cpp],
                text: source.into(),
            },
            crate::extraction::ChunkOptions::default(),
            &mut crate::extraction::ExtractionProfile::default(),
        )
        .expect("C++ extraction");
        let entity = extracted.fragments.iter().find(|entity| {
            matches!(&entity.metadata, Some(EntityMetadata::Code(code)) if code.symbol_name.as_deref() == Some("TEST_F"))
        }).expect("test function entity");
        let outline = code_outline(
            Path::new("missing.cpp"),
            &entity.content,
            entity.metadata.as_ref(),
        )
        .expect("outline from stored source");
        assert_eq!(
            outline,
            "TEST_F(QueryInfoTest, Aggregation) {\n\ncalls: SQLEngine::create, engine->parse_request, ASSERT_EQ, meta_.get"
        );
    }

    #[test]
    fn component_script_entities_have_outlines_without_rereading_the_file() {
        for path in ["component.vue", "component.svelte"] {
            let outline = code_outline(
                Path::new(path),
                &Content::Code("function load() { refresh(); }".into()),
                Some(&metadata(SymbolType::Function, "load")),
            )
            .expect("component outline");
            assert!(outline.contains("calls: refresh"), "{outline}");
        }
    }

    fn indexed_entity(
        path: &str,
        source: &str,
        kind: SymbolType,
        name: &str,
    ) -> crate::extraction::ExtractedEntity {
        crate::extraction::extract_for_indexing(
            &crate::extraction::TextSource {
                relative_path: crate::domain::SourcePath::new(path).expect("source path"),
                formats: FileFormat::from_file_name(Path::new(path).file_name().expect("filename")),
                text: source.into(),
            },
            crate::extraction::ChunkOptions::default(),
            &mut crate::extraction::ExtractionProfile::default(),
        )
        .expect("code extraction")
        .fragments
        .into_iter()
        .find(|entity| {
            matches!(&entity.metadata, Some(EntityMetadata::Code(code))
                if code.symbol_type == Some(kind) && code.symbol_name.as_deref() == Some(name))
        })
        .expect("indexed entity")
    }

    #[test]
    fn tsx_components_restore_calls_in_functions_and_methods() {
        for path in ["component.vue", "component.svelte"] {
            for declaration in [
                "function render() { return <Widget title={formatTitle()}>{renderBody()}</Widget>; }",
                "class View { render() { return <Widget title={formatTitle()}>{renderBody()}</Widget>; } }",
            ] {
                let source = format!("<script lang=\"tsx\">\n{declaration}\n</script>");
                let mut entity = indexed_entity(path, &source, SymbolType::Function, "render");
                for legacy in [false, true] {
                    if legacy && let Some(EntityMetadata::Code(code)) = &mut entity.metadata {
                        code.language = None;
                    }
                    let outline =
                        code_outline(Path::new(path), &entity.content, entity.metadata.as_ref())
                            .expect("component outline");
                    assert!(
                        outline.ends_with("calls: formatTitle, renderBody"),
                        "{path}, legacy={legacy}: {outline}"
                    );
                }
            }
        }
    }

    #[test]
    fn typescript_components_preserve_non_jsx_syntax() {
        for (declaration, expected) in [
            (
                "function render() { return <Widget>makeWidget(); }",
                "calls: makeWidget",
            ),
            (
                "const render = <T>(value: T) => convert(value);",
                "calls: convert",
            ),
        ] {
            let source = format!("<script lang=\"ts\">\n{declaration}\n</script>");
            let entity = indexed_entity("component.vue", &source, SymbolType::Function, "render");
            let outline = code_outline(
                Path::new("component.vue"),
                &entity.content,
                entity.metadata.as_ref(),
            )
            .expect("TypeScript outline");
            assert!(outline.ends_with(expected), "{outline}");
        }
    }

    #[test]
    fn java_constructor_declarations_are_not_calls() {
        for (declaration, expected) in [
            ("Builder() { init(); }", Some("calls: init")),
            (
                "Builder() { this(makeValue()); init(); }",
                Some("calls: makeValue, init"),
            ),
            ("public Builder() { init(); }", Some("calls: init")),
            ("Builder() {}", None),
        ] {
            let source = format!("class Builder {{ {declaration} }}");
            let entity = indexed_entity("Builder.java", &source, SymbolType::Function, "Builder");
            let outline = code_outline(
                Path::new("Builder.java"),
                &entity.content,
                entity.metadata.as_ref(),
            );
            if let Some(expected) = expected {
                assert!(
                    outline
                        .as_deref()
                        .is_some_and(|outline| outline.ends_with(expected)),
                    "{declaration}: {outline:?}"
                );
            } else {
                assert!(outline.is_none(), "{declaration}: {outline:?}");
            }
        }
    }

    #[test]
    fn go_interface_methods_have_no_call_outline() {
        for (name, declaration) in [
            ("Read", "Read()"),
            ("Close", "Close() error"),
            ("Apply", "Apply(fn func()) interface{}"),
        ] {
            let source = format!("package p\ntype Reader interface {{\n{declaration}\n}}");
            let mut entity = indexed_entity("reader.go", &source, SymbolType::Function, name);
            assert_eq!(entity.content, Content::Code(declaration.into()));
            for legacy in [false, true] {
                if legacy && let Some(EntityMetadata::Code(code)) = &mut entity.metadata {
                    code.language = None;
                }
                let outline = code_outline(
                    Path::new("reader.go"),
                    &entity.content,
                    entity.metadata.as_ref(),
                );
                assert!(
                    outline.is_none(),
                    "{declaration}, legacy={legacy}: {outline:?}"
                );
            }
        }
    }

    #[test]
    fn go_function_and_method_bodies_keep_real_calls() {
        for (name, declaration, expected) in [
            (
                "Read",
                "func Read() { Read(); consume() }",
                "calls: Read, consume",
            ),
            (
                "Close",
                "func (r *Reader) Close() error { flush(); return r.Close() }",
                "calls: flush, r.Close",
            ),
        ] {
            let source = format!("package p\n{declaration}");
            let entity = indexed_entity("reader.go", &source, SymbolType::Function, name);
            let outline = code_outline(
                Path::new("reader.go"),
                &entity.content,
                entity.metadata.as_ref(),
            )
            .expect("Go function outline");
            assert!(outline.ends_with(expected), "{outline}");
        }
    }

    #[test]
    fn nested_names_do_not_hide_method_context_or_real_calls() {
        for path in ["store.js", "store.ts"] {
            for (source, expected) in [
                (
                    "class Store { get(key) { function get() { nested(); } return load(key); } }",
                    "calls: nested, load",
                ),
                (
                    "class Store { get(key) { return get(key - 1); } }",
                    "calls: get",
                ),
                (
                    "function get(key) { function get() { nested(); } return load(key); }",
                    "calls: nested, load",
                ),
            ] {
                let entity = indexed_entity(path, source, SymbolType::Function, "get");
                let outline =
                    code_outline(Path::new(path), &entity.content, entity.metadata.as_ref())
                        .expect("function outline");
                assert!(outline.ends_with(expected), "{path}: {outline}");
            }
        }
    }

    #[test]
    fn stored_method_signatures_are_not_reported_as_calls() {
        for (path, source) in [
            ("store.ts", "get(key: string) { return load(key); }"),
            ("store.js", "get(key) { return load(key); }"),
            ("Store.java", "String get(String key) { return load(key); }"),
            (
                "store.ts",
                "export function get(key: string) { return load(key); }",
            ),
            (
                "store.js",
                "export async function get(key) { return load(key); }",
            ),
        ] {
            let outline = code_outline(
                Path::new(path),
                &Content::Code(source.into()),
                Some(&metadata(SymbolType::Function, "get")),
            )
            .expect("method outline");
            assert!(outline.ends_with("calls: load"), "{path}: {outline}");
        }
    }

    #[test]
    fn classes_include_direct_members_and_functions_without_calls_have_no_outline() {
        let source = "class Store {\n  get(key: string) { return load(key); }\n  close() {}\n}";
        let outline = code_outline(
            Path::new("store.ts"),
            &Content::Code(source.into()),
            Some(&metadata(SymbolType::Class, "Store")),
        )
        .expect("class outline");
        assert!(
            outline.contains("members:\n- function get(key: string)"),
            "{outline}"
        );
        assert!(outline.contains("- function close()"), "{outline}");
        assert!(!outline.contains("load("));
        assert!(
            code_outline(
                Path::new("empty.rs"),
                &Content::Code("fn empty() {}".into()),
                Some(&metadata(SymbolType::Function, "empty"))
            )
            .is_none()
        );
    }

    #[test]
    fn call_summaries_are_bounded_and_keep_unicode_valid() {
        let mut source = String::from("fn run() { ");
        for index in 0..40 {
            write!(&mut source, "call_{index}();").expect("source fixture");
        }
        source.push_str(" }");
        let outline = code_outline(
            Path::new("run.rs"),
            &Content::Code(source),
            Some(&metadata(SymbolType::Function, "run")),
        )
        .expect("calls");
        let calls = outline.split("calls: ").nth(1).expect("call list");
        assert_eq!(calls.split(", ").count(), MAX_CALLS);
        assert!(calls.ends_with("call_23"));
        assert_eq!(clip("中文测试", 3), "...");
    }
