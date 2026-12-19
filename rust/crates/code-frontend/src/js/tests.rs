use super::parse;
use crate::{Language, ParseResult, ScopeId, SymbolKind, parse_outline};

fn invariants(source: &str, parsed: &ParseResult) {
    for (index, item) in parsed.declarations.iter().enumerate() {
        for range in [item.name, item.range, item.signature] {
            assert!(range.start() <= range.end());
            assert!(range.end() as usize <= source.len());
            assert!(source.is_char_boundary(range.start() as usize));
            assert!(source.is_char_boundary(range.end() as usize));
        }
        assert!(item.range.start() <= item.name.start());
        assert!(item.name.end() <= item.range.end());
        assert!(item.range.start() <= item.signature.start());
        assert!(item.signature.end() <= item.range.end());
        assert_eq!(
            item.own_scope.map(ScopeId::index),
            item.own_scope.map(|_| index as u32)
        );
        assert!(item.parent_scope.is_none_or(|scope| {
            parsed
                .declarations
                .get(scope.index() as usize)
                .is_some_and(|p| p.own_scope == Some(scope))
        }));
    }
}

#[test]
fn js_exports_classes_methods_arrows_and_jsdoc() {
    let source = r#"
/** API module */
export class Client extends Base {
    /** field docs */
    private readonly name: string = "fake function Hidden() {}";
    #count = 0;
    static create(): Client { return new Client(); }
    async fetch<T>(input: T): Promise<{ value: T }> {
        const hidden = () => { function local() {} };
        return { value: input };
    }
    get ready(): boolean { return true; }
    handler = async (event: Event) => { return event; };
}
export interface Service<T extends object> {
    /** method docs */
    call(input: T): Promise<void>;
    readonly name?: string;
    [key: string]: unknown;
}
export function render(input: string): { value: string } {
    return { value: input };
}
export const createClient = (url: string): Client => new Client();
export const arrow = x => x + 1;
export const table = foo(), value = 1;
export default class DefaultClient {}
"#;
    let parsed = parse_outline(source, Language::TypeScript).unwrap();
    invariants(source, &parsed);
    let names: Vec<_> = parsed
        .declarations
        .iter()
        .map(|d| (d.kind, d.name.text(source).unwrap()))
        .collect();
    for expected in [
        (SymbolKind::Class, "Client"),
        (SymbolKind::Value, "name"),
        (SymbolKind::Value, "#count"),
        (SymbolKind::Function, "create"),
        (SymbolKind::Function, "fetch"),
        (SymbolKind::Function, "ready"),
        (SymbolKind::Function, "handler"),
        (SymbolKind::Interface, "Service"),
        (SymbolKind::Function, "call"),
        (SymbolKind::Value, "name"),
        (SymbolKind::Function, "render"),
        (SymbolKind::Function, "createClient"),
        (SymbolKind::Function, "arrow"),
        (SymbolKind::Value, "value"),
        (SymbolKind::Class, "DefaultClient"),
    ] {
        assert!(
            names.contains(&expected),
            "missing {expected:?} in {names:?}"
        );
    }
    assert!(
        !names
            .iter()
            .any(|(_, n)| matches!(*n, "Hidden" | "hidden" | "local"))
    );
    let client = parsed
        .declarations
        .iter()
        .find(|d| d.name.text(source) == Some("Client") && d.kind == SymbolKind::Class)
        .unwrap();
    assert!(
        client
            .documentation
            .unwrap()
            .text(source)
            .unwrap()
            .contains("API module")
    );
    let field = parsed
        .declarations
        .iter()
        .find(|d| d.name.text(source) == Some("name") && d.documentation.is_some())
        .unwrap();
    assert!(
        field
            .documentation
            .unwrap()
            .text(source)
            .unwrap()
            .contains("field docs")
    );
    let method = parsed
        .declarations
        .iter()
        .find(|d| d.name.text(source) == Some("fetch"))
        .unwrap();
    assert_eq!(
        method.parent_scope.map(ScopeId::index),
        client.own_scope.map(ScopeId::index)
    );
}

#[test]
fn js_templates_regex_jsx_and_module_forms() {
    let source = r#"
const re = /function fake\s*\(\)/g;
const text = `template ${ `nested ${function inside() {}}` } end`;
const Comp = () => <div title="x">Don't function fakeJsx() {}</div>;
namespace Outer.Inner {
    export type Alias<T> = { value: T } | null;
    export enum State { Ready, Done = 2 }
    export const value = { fake: "function hidden() {}" };
}
"#;
    let parsed = parse_outline(source, Language::JavaScript).unwrap();
    invariants(source, &parsed);
    let names: Vec<_> = parsed
        .declarations
        .iter()
        .map(|d| (d.kind, d.name.text(source).unwrap()))
        .collect();
    for expected in [
        (SymbolKind::Value, "re"),
        (SymbolKind::Value, "text"),
        (SymbolKind::Function, "Comp"),
        (SymbolKind::Module, "Outer.Inner"),
        (SymbolKind::Alias, "Alias"),
        (SymbolKind::Enum, "State"),
        (SymbolKind::Value, "Ready"),
        (SymbolKind::Value, "Done"),
        (SymbolKind::Value, "value"),
    ] {
        assert!(
            names.contains(&expected),
            "missing {expected:?} in {names:?}"
        );
    }
    assert!(
        !names
            .iter()
            .any(|(_, n)| n.starts_with("fake") || *n == "inside" || *n == "hidden")
    );
}

#[test]
fn js_malformed_input_returns_partial_and_diagnostic() {
    let source = "export function broken() { const x = 1;";
    let parsed = parse(source);
    invariants(source, &parsed);
    assert!(
        parsed
            .declarations
            .iter()
            .any(|d| d.name.text(source) == Some("broken"))
    );
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|d| d.kind == crate::DiagnosticKind::UnclosedDelimiter)
    );
}

#[test]
fn js_tsx_jsx_text_with_backticks_and_nested_jsx_in_expressions_is_opaque() {
    let source = r#"
export class Prompt extends BasePrompt {
    private hash = (value: string) => {
        let hash = 0;
        for (let i = 0; i < value.length; i++) {
            hash = (hash << 5) - hash + value.charCodeAt(i);
        }
        return hash;
    };

    render() {
        return (
            <>
                <Message>
                    Don't use ``` here or "quoted text".
                    {this.props.ready && <><Tag name='x'>
                        {this.props.items.map(item => <Item>{item}</Item>)}
                    </Tag></>}
                </Message>
            </>
        );
    }

    tokenize(text: string): string {
        return text;
    }
}
"#;
    let parsed = parse_outline(source, Language::TypeScript).unwrap();
    invariants(source, &parsed);
    let names: Vec<_> = parsed
        .declarations
        .iter()
        .map(|d| (d.kind, d.name.text(source).unwrap()))
        .collect();
    for expected in [
        (SymbolKind::Class, "Prompt"),
        (SymbolKind::Function, "hash"),
        (SymbolKind::Function, "render"),
        (SymbolKind::Function, "tokenize"),
    ] {
        assert!(
            names.contains(&expected),
            "missing {expected:?} in {names:?}"
        );
    }
    assert!(
        !names
            .iter()
            .any(|(_, n)| matches!(*n, "Message" | "Tag" | "Item" | "item"))
    );
    assert!(parsed.diagnostics.is_empty());
}

#[test]
fn typescript_declare_global_blocks_are_transparent_scopes() {
    let source = r#"
declare global {
    interface Window { extra: string }
    function ambient(): void;
    type Alias = string;
}
"#;
    let parsed = parse_outline(source, Language::TypeScript).unwrap();
    invariants(source, &parsed);
    let names = parsed
        .declarations
        .iter()
        .map(|item| {
            (
                item.kind,
                item.name.text(source).unwrap_or(""),
                item.parent_scope,
            )
        })
        .collect::<Vec<_>>();
    assert!(names.contains(&(SymbolKind::Interface, "Window", None)));
    assert!(names.contains(&(SymbolKind::Function, "ambient", None)));
    assert!(names.contains(&(SymbolKind::Alias, "Alias", None)));
    assert!(
        !parsed
            .declarations
            .iter()
            .any(|item| item.name.text(source) == Some("global"))
    );
    assert!(parsed.diagnostics.is_empty());
}

#[test]
fn typescript_object_return_types_and_generic_field_initializers_stay_classified() {
    let source = r#"
class Service {
    private readonly pending = new Map<string, (args: any) => Promise<void>>();
    private _read(): readonly { readonly session: string }[] {
        const shown = new Map<string, string>();
        for (const pane of items) {
            shown.set(pane, pane);
        }
        return [];
    }
    async render(): Promise<{ value: string }> {
        return { value: "x" };
    }
}
"#;
    let parsed = parse_outline(source, Language::TypeScript).unwrap();
    invariants(source, &parsed);
    let entries = parsed
        .declarations
        .iter()
        .map(|item| (item.kind, item.name.text(source).unwrap_or("")))
        .collect::<Vec<_>>();
    assert!(entries.contains(&(SymbolKind::Value, "pending")));
    assert!(entries.contains(&(SymbolKind::Function, "_read")));
    assert!(entries.contains(&(SymbolKind::Function, "render")));
    assert!(!entries.contains(&(SymbolKind::Function, "for")));
    assert!(!entries.contains(&(SymbolKind::Function, "pending")));
}

#[test]
fn typescript_generic_arrow_constants_interface_function_properties_and_destructuring() {
    let source = r#"
export const useCommonColor = <
  P extends CommonColorProps,
  E extends CommonColorEmits,
>(
  props: P,
  emit: E
) => {
  return props;
};

interface SplitterRootContext {
  onMoveEnd: (index: number) => Promise<void>
  onMoveStart: (index: number) => void
}

const { CheckboxGroup: ElCheckboxGroup } = ElCheckbox

vi.mock('lodash-unified', async () => {
  return {};
})

let wrapper: VueWrapper<ComponentPublicInstance>

const _mount = (template: string) => mount({ template })
"#;
    let parsed = parse_outline(source, Language::TypeScript).unwrap();
    invariants(source, &parsed);
    let find = |name: &str| {
        parsed
            .declarations
            .iter()
            .find(|item| item.name.text(source) == Some(name))
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    assert_eq!(find("useCommonColor").kind, SymbolKind::Function);
    assert_eq!(find("onMoveEnd").kind, SymbolKind::Value);
    assert_eq!(find("onMoveStart").kind, SymbolKind::Value);
    assert_eq!(find("wrapper").kind, SymbolKind::Value);
    assert_eq!(find("_mount").kind, SymbolKind::Function);
    assert!(
        !parsed
            .declarations
            .iter()
            .any(|item| item.name.text(source) == Some("async"))
    );
}

#[test]
fn typescript_generic_field_type_arrows_and_async_generic_arrow_constants() {
    let source = r#"
class FatalErrorsService {
    private handlers = new Map<(error: FatalError) => boolean, (errors: FatalError[]) => void>();
}
export const performFind = async <T = unknown, A = unknown>(
  options: { readonly b: T }
): Promise<A> => {
  return options as A;
};
"#;
    let parsed = parse_outline(source, Language::TypeScript).unwrap();
    invariants(source, &parsed);
    let find = |name: &str| {
        parsed
            .declarations
            .iter()
            .find(|item| item.name.text(source) == Some(name))
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    assert_eq!(find("handlers").kind, SymbolKind::Value);
    assert_eq!(find("performFind").kind, SymbolKind::Function);
    assert!(
        !parsed
            .declarations
            .iter()
            .any(|item| { matches!(item.name.text(source), Some("A" | "unknown")) })
    );
}

#[test]
fn destructuring_binding_names_are_indexed_without_property_keys() {
    let source = r#"
export const { dialogRef, headerRef: header, nested: { focusTrapRef }, reset: resetPosition = noop, ...rest } = useDialog()
const [first, , { value: second = 1 }, ...tail] = items
let { ["computed"]: computedValue } = obj
const { typed }: DialogProps = props
const { plain } = obj, other = compute()
"#;
    let parsed = parse(source);
    invariants(source, &parsed);
    let names: Vec<&str> = parsed
        .declarations
        .iter()
        .filter_map(|item| item.name.text(source))
        .collect();
    for expected in [
        "dialogRef",
        "header",
        "focusTrapRef",
        "resetPosition",
        "rest",
        "first",
        "second",
        "tail",
        "computedValue",
        "typed",
        "plain",
        "other",
    ] {
        assert!(
            names.contains(&expected),
            "missing binding {expected}: {names:?}"
        );
    }
    for forbidden in ["headerRef", "nested", "focusTrapRef:", "value", "computed"] {
        assert!(
            !names.contains(&forbidden),
            "indexed non-binding {forbidden}: {names:?}"
        );
    }
    let typed = parsed
        .declarations
        .iter()
        .find(|item| item.name.text(source) == Some("typed"))
        .unwrap();
    assert_eq!(typed.kind, SymbolKind::Value);
    assert!(typed.name.text(source).is_some());
}

#[test]
fn destructuring_with_type_annotation_and_multiple_declarators() {
    let source = "const { a, b: c }: Props = source, [d, e] = pair;";
    let parsed = parse(source);
    invariants(source, &parsed);
    let names: Vec<(&str, SymbolKind)> = parsed
        .declarations
        .iter()
        .filter_map(|item| item.name.text(source).map(|name| (name, item.kind)))
        .collect();
    assert_eq!(
        names,
        [
            ("a", SymbolKind::Value),
            ("c", SymbolKind::Value),
            ("d", SymbolKind::Value),
            ("e", SymbolKind::Value)
        ]
    );
}

#[test]
fn destructuring_after_non_null_assertion_does_not_swallow_next_declaration() {
    let source = r#"
const { ns, handleClick: contextHandleClick } = inject(anchorKey)!
const cls = computed(() => ns.e("link"))

const { a } = value!
const next = a + 1
"#;
    let parsed = parse(source);
    invariants(source, &parsed);
    let names: Vec<&str> = parsed
        .declarations
        .iter()
        .filter_map(|item| item.name.text(source))
        .collect();
    for expected in ["ns", "contextHandleClick", "cls", "a", "next"] {
        assert!(names.contains(&expected), "missing {expected}: {names:?}");
    }
    let next = parsed
        .declarations
        .iter()
        .find(|d| d.name.text(source) == Some("next"))
        .unwrap();
    let cls = parsed
        .declarations
        .iter()
        .find(|d| d.name.text(source) == Some("cls"))
        .unwrap();
    assert!(next.range.start() >= cls.range.end());
}
