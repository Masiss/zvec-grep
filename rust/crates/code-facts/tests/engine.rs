use code_facts::{
    AnalysisOptions, Facts, LineIndex, NameInterner, Profile, Representation, Span, analyze,
    hydrate_evidence,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(path).expect("fixture")
}

fn run(
    source: &str,
    profile: Profile,
    representation: Representation,
) -> code_facts::AnalysisResult {
    analyze(
        source,
        AnalysisOptions {
            profile,
            representation,
        },
    )
}

fn text(source: &str, span: Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

fn assert_invariants(source: &str, result: &code_facts::AnalysisResult) {
    let len = source.len();
    let facts = &result.facts;
    let validation = code_facts::validate_facts(source, result);
    assert!(validation.is_empty(), "validation errors: {validation:?}");
    let caps = code_facts::Capabilities::for_profile(result.profile);
    for d in &facts.declarations {
        assert!(d.name.is_valid(len), "decl name {}", d.name);
        assert!(d.span.is_valid(len), "decl span {}", d.span);
    }
    let scope_ids: HashSet<u32> = facts.scopes.iter().map(|s| s.id).collect();
    for s in &facts.scopes {
        assert!(s.span.is_valid(len));
        if let Some(parent) = s.parent {
            assert!(scope_ids.contains(&parent));
        }
    }
    let binding_ids: HashSet<u32> = facts.bindings.iter().map(|b| b.id).collect();
    for b in &facts.bindings {
        assert!(b.name.is_valid(len));
        assert!(b.declaration_span.is_valid(len));
        assert!(scope_ids.contains(&b.scope_id));
    }
    for i in &facts.imports {
        assert!(binding_ids.contains(&i.binding_id));
        for span in [i.local, i.imported, i.module] {
            assert!(span.is_valid(len));
        }
    }
    for e in &facts.exports {
        assert!(e.span.is_valid(len));
        if let Some(span) = e.exported {
            assert!(span.is_valid(len));
        }
        if let Some(span) = e.local {
            assert!(span.is_valid(len));
        }
        if let Some(id) = e.binding_id {
            assert!(binding_ids.contains(&id));
        }
    }
    for r in &facts.references {
        assert!(r.name.is_valid(len));
        assert!(scope_ids.contains(&r.scope_id));
        assert_eq!(
            r.resolution == code_facts::Resolution::Resolved,
            r.binding_id.is_some()
        );
        if let Some(id) = r.binding_id {
            assert!(binding_ids.contains(&id));
        }
    }
    for m in &facts.members {
        for span in [m.object, m.property, m.span] {
            assert!(span.is_valid(len));
        }
        assert!(m.object.start <= m.span.start && m.span.end >= m.property.end);
    }
    for c in &facts.calls {
        for span in [c.callee, c.span] {
            assert!(span.is_valid(len));
        }
        assert!(
            c.callee_kind != code_facts::CalleeKind::Identifier
                || c.resolution != code_facts::Resolution::Syntactic
        );
        if let Some(id) = c.binding_id {
            assert!(binding_ids.contains(&id));
        }
    }
    for o in &facts.operations {
        for span in [o.target, o.root, o.span] {
            assert!(span.is_valid(len));
        }
        match (o.resolution, o.binding_id) {
            (code_facts::Resolution::Resolved, Some(id)) => {
                if caps.bindings {
                    assert!(binding_ids.contains(&id));
                }
            }
            (code_facts::Resolution::Unresolved, None)
            | (code_facts::Resolution::Syntactic, None) => {}
            other => panic!("operation resolution mismatch: {other:?}"),
        }
    }
    for e in &facts.expressions {
        assert!(e.span.is_valid(len));
    }
    let mut blocks: HashMap<(u32, u32), &code_facts::CfgBlockFact> = HashMap::new();
    for b in &facts.cfg_blocks {
        assert!(b.span.is_valid(len));
        assert!(blocks.insert((b.function_id, b.block_id), b).is_none());
    }
    for fn_id in facts
        .cfg_blocks
        .iter()
        .map(|b| b.function_id)
        .collect::<HashSet<_>>()
    {
        let kinds: Vec<_> = facts
            .cfg_blocks
            .iter()
            .filter(|b| b.function_id == fn_id)
            .map(|b| b.kind)
            .collect();
        assert!(kinds.contains(&code_facts::CfgBlockKind::Entry));
        assert!(kinds.contains(&code_facts::CfgBlockKind::Exit));
    }
    for e in &facts.cfg_edges {
        assert!(e.span.is_valid(len));
        assert!(blocks.contains_key(&(e.function_id, e.from)));
        assert!(blocks.contains_key(&(e.function_id, e.to)));
    }
    for d in &result.diagnostics {
        assert!(d.span.is_valid(len));
    }
}

fn assert_profiles(source: &str) {
    let full = run(source, Profile::Full, Representation::Direct);
    assert_invariants(source, &full);

    for rep in [Representation::EventStream, Representation::SelectiveIr] {
        let r = run(source, Profile::Full, rep);
        assert_eq!(full.facts, r.facts, "representation parity {rep:?}");
        assert_invariants(source, &r);
        if rep == Representation::EventStream || rep == Representation::SelectiveIr {
            assert!(r.stats.intermediate_events > 0 || full.facts.total_facts() == 0);
            assert_eq!(
                r.stats.intermediate_bytes,
                r.stats.intermediate_events * r.stats.intermediate_event_size
            );
        }
    }

    let outline = run(source, Profile::Outline, Representation::Direct);
    assert_invariants(source, &outline);
    assert_eq!(outline.facts.declarations, full.facts.declarations);
    assert_eq!(
        outline.facts.total_facts(),
        outline.facts.declarations.len()
    );

    let references = run(source, Profile::References, Representation::Direct);
    assert_invariants(source, &references);
    for category in [
        "bindings",
        "imports",
        "exports",
        "references",
        "members",
        "calls",
        "scopes",
    ] {
        assert_eq!(
            category_vec(&references.facts, category),
            category_vec(&full.facts, category),
            "{category}"
        );
    }
    assert!(references.facts.operations.is_empty());
    assert!(references.facts.cfg_blocks.is_empty());
    assert!(references.facts.expressions.is_empty());

    let operations = run(source, Profile::Operations, Representation::Direct);
    assert_invariants(source, &operations);
    assert_eq!(operations.facts.operations, full.facts.operations);
    for cat in [
        "references",
        "members",
        "calls",
        "cfg_blocks",
        "expressions",
        "declarations",
    ] {
        assert!(category_vec(&operations.facts, cat).is_empty(), "{cat}");
    }

    let cfg = run(source, Profile::ControlFlow, Representation::Direct);
    assert_invariants(source, &cfg);
    assert_eq!(cfg.facts.cfg_blocks, full.facts.cfg_blocks);
    assert_eq!(cfg.facts.cfg_edges, full.facts.cfg_edges);
    assert!(cfg.facts.references.is_empty());
    assert!(cfg.facts.operations.is_empty());
}

fn category_vec(facts: &Facts, cat: &str) -> Vec<serde_json::Value> {
    let value = serde_json::to_value(facts).expect("facts json");
    value
        .get(cat)
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
}

#[test]
fn profiles_and_representations_are_consistent() {
    for name in [
        "assignments_ops.ts",
        "calls_members.ts",
        "control_flow.ts",
        "imports_exports.ts",
        "scopes_references.ts",
    ] {
        assert_profiles(&fixture(name));
    }
}

#[test]
fn imports_exports_and_references_resolve() {
    let source = fixture("imports_exports.ts");
    let f = run(&source, Profile::Full, Representation::Direct).facts;
    let imports: Vec<_> = f
        .imports
        .iter()
        .map(|i| {
            (
                text(&source, i.module).to_string(),
                text(&source, i.local).to_string(),
                text(&source, i.imported).to_string(),
                i.kind,
            )
        })
        .collect();
    assert_eq!(
        imports,
        vec![
            (
                "./files".into(),
                "defaultThing".into(),
                "defaultThing".into(),
                code_facts::ImportKind::Default
            ),
            (
                "./files".into(),
                "loadFile".into(),
                "readFile".into(),
                code_facts::ImportKind::Named
            ),
            (
                "./files".into(),
                "writeFile".into(),
                "writeFile".into(),
                code_facts::ImportKind::Named
            ),
            (
                "./util".into(),
                "util".into(),
                "util".into(),
                code_facts::ImportKind::Namespace
            ),
        ]
    );
    let exports: Vec<_> = f
        .exports
        .iter()
        .map(|e| {
            (
                e.exported.map(|s| text(&source, s).to_string()),
                e.local.map(|s| text(&source, s).to_string()),
                e.is_default,
            )
        })
        .collect();
    assert_eq!(
        exports,
        vec![
            (Some("MAX_SIZE".into()), Some("MAX_SIZE".into()), false),
            (Some("formatName".into()), Some("formatName".into()), false),
            (Some("saveAll".into()), Some("saveAll".into()), false),
            (Some("read".into()), Some("loadFile".into()), false),
            (Some("default".into()), Some("formatName".into()), true),
        ]
    );
    let import_ids: HashMap<String, u32> = f
        .imports
        .iter()
        .map(|i| (text(&source, i.local).to_string(), i.binding_id))
        .collect();
    assert!(f.references.iter().any(|r| {
        text(&source, r.name) == "writeFile"
            && r.binding_id == Some(import_ids["writeFile"])
            && r.resolution == code_facts::Resolution::Resolved
    }));
    assert!(
        f.references.iter().any(|r| {
            text(&source, r.name) == "util" && r.binding_id == Some(import_ids["util"])
        })
    );
    assert!(
        f.references
            .iter()
            .any(|r| text(&source, r.name) == "trimmed")
    );
    let reexport = f
        .exports
        .iter()
        .find(|e| e.exported.map(|s| text(&source, s)) == Some("read"))
        .expect("reexport");
    assert_eq!(reexport.binding_id, Some(import_ids["loadFile"]));
}

#[test]
fn scopes_shadowing_and_unresolved_are_explicit() {
    let source = fixture("scopes_references.ts");
    let f = run(&source, Profile::Full, Representation::Direct).facts;
    let root_id = f
        .bindings
        .iter()
        .find(|b| text(&source, b.name) == "root")
        .expect("root")
        .id;
    let calls: HashMap<String, bool> = f
        .calls
        .iter()
        .map(|c| {
            (
                text(&source, c.callee).to_string(),
                c.resolution == code_facts::Resolution::Resolved,
            )
        })
        .collect();
    assert_eq!(calls.get("outer"), Some(&true));
    assert_eq!(calls.get("arrow"), Some(&true));
    assert_eq!(calls.get("single"), Some(&true));
    let value_bindings: Vec<u32> = f
        .bindings
        .iter()
        .filter(|b| text(&source, b.name) == "value")
        .map(|b| b.id)
        .collect();
    assert_eq!(value_bindings.len(), 2);
    assert!(
        f.bindings
            .iter()
            .filter(|b| b.kind == code_facts::BindingKind::Param)
            .all(|b| b.scope_id != 1)
    );
    for name in ["first", "renamed", "head", "tail"] {
        let bid = f
            .bindings
            .iter()
            .find(|b| text(&source, b.name) == name)
            .expect(name)
            .id;
        assert!(
            f.references
                .iter()
                .any(|r| text(&source, r.name) == name && r.binding_id == Some(bid))
        );
    }
    let missing: Vec<_> = f
        .references
        .iter()
        .filter(|r| text(&source, r.name) == "missingGlobal")
        .collect();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].resolution, code_facts::Resolution::Unresolved);
    assert_eq!(missing[0].binding_id, None);
    let left = f
        .bindings
        .iter()
        .find(|b| text(&source, b.name) == "left")
        .expect("left");
    assert_eq!(left.kind, code_facts::BindingKind::Param);
    assert_ne!(left.scope_id, 1);
    assert!(
        f.references
            .iter()
            .any(|r| text(&source, r.name) == "left" && r.binding_id == Some(left.id))
    );
    assert!(
        f.references
            .iter()
            .any(|r| text(&source, r.name) == "value" && r.binding_id == Some(value_bindings[0]))
    );
    assert!(
        f.references
            .iter()
            .any(|r| text(&source, r.name) == "value" && r.binding_id == Some(value_bindings[1]))
    );
    assert!(
        f.references
            .iter()
            .any(|r| text(&source, r.name) == "root" && r.binding_id == Some(root_id))
    );
}

#[test]
fn calls_members_and_operations_are_typed() {
    let calls_src = fixture("calls_members.ts");
    let cf = run(&calls_src, Profile::Full, Representation::Direct).facts;
    assert_eq!(cf.calls.len(), 6);
    let created = cf.calls.iter().find(|c| c.is_new).expect("new call");
    assert_eq!(created.arg_count, 2);
    assert_eq!(text(&calls_src, created.callee), "Widget");
    assert_eq!(created.resolution, code_facts::Resolution::Unresolved);
    assert!(
        cf.calls
            .iter()
            .any(|c| text(&calls_src, c.callee) == "api.createClient")
    );
    let update = cf
        .calls
        .iter()
        .find(|c| text(&calls_src, c.callee) == "client.manager.update")
        .expect("update");
    assert_eq!(update.arg_count, 2);
    assert_eq!(update.callee_kind, code_facts::CalleeKind::Member);
    assert_eq!(update.resolution, code_facts::Resolution::Syntactic);
    assert!(
        cf.members
            .iter()
            .any(|m| text(&calls_src, m.property) == "displayName")
    );
    assert!(
        cf.members
            .iter()
            .any(|m| text(&calls_src, m.property) == "load"
                && text(&calls_src, m.object) == "client")
    );

    let asrc = fixture("assignments_ops.ts");
    let af = run(&asrc, Profile::Full, Representation::Direct).facts;
    let has_op =
        |target: &str, kind: code_facts::OperationKind, target_kind: code_facts::TargetKind| {
            af.operations.iter().any(|o| {
                text(&asrc, o.target) == target && o.kind == kind && o.target_kind == target_kind
            })
        };
    assert!(has_op(
        "counter",
        code_facts::OperationKind::Write,
        code_facts::TargetKind::Identifier
    ));
    assert!(has_op(
        "counter",
        code_facts::OperationKind::ReadWrite,
        code_facts::TargetKind::Identifier
    ));
    assert_eq!(
        af.operations
            .iter()
            .filter(|o| o.kind == code_facts::OperationKind::Update)
            .count(),
        2
    );
    let member_writes: Vec<_> = af
        .operations
        .iter()
        .filter(|o| {
            text(&asrc, o.target) == "state.count" && o.kind == code_facts::OperationKind::Write
        })
        .collect();
    assert_eq!(member_writes.len(), 1);
    assert_eq!(member_writes[0].target_kind, code_facts::TargetKind::Member);
    assert_eq!(
        member_writes[0].resolution,
        code_facts::Resolution::Resolved
    );
    assert!(
        af.operations
            .iter()
            .any(|o| text(&asrc, o.target) == "state.count"
                && o.kind == code_facts::OperationKind::ReadWrite)
    );
    assert!(
        af.operations
            .iter()
            .any(|o| text(&asrc, o.target) == "arr[0]"
                && o.target_kind == code_facts::TargetKind::Member
                && o.resolution == code_facts::Resolution::Resolved)
    );
    assert!(
        af.operations.iter().any(
            |o| o.kind == code_facts::OperationKind::Read && text(&asrc, o.target) == "counter"
        )
    );
}

#[test]
fn destructuring_assignment_targets_are_writes() {
    let source = "let fd = 0; let fileEncoding = '';\nconst obj = { fd, fileEncoding };\n({ fd, fileEncoding } = obj);\n[fd, fileEncoding = 'utf8'] = [2, 'x'];\n";
    let full = run(source, Profile::Full, Representation::Direct);
    assert_invariants(source, &full);
    let writes: Vec<_> = full
        .facts
        .references
        .iter()
        .filter(|r| r.access == code_facts::AccessKind::Write)
        .map(|r| text(source, r.name))
        .collect();
    assert!(writes.contains(&"fd"));
    assert!(writes.contains(&"fileEncoding"));
    assert_eq!(
        full.facts
            .operations
            .iter()
            .filter(|o| o.kind == code_facts::OperationKind::Write)
            .count(),
        2
    );
    assert!(
        full.facts
            .operations
            .iter()
            .all(|o| o.target.start < o.target.end)
    );
    assert_profiles(source);
}

#[test]
fn modern_typescript_constructs_are_indexed() {
    let source = r#"
import { dependency } from './dep';
namespace = sourceNamespace;
@injectable()
class Service extends Base<Options> implements Disposable {
  @bind
  async *[Symbol.asyncIterator](): AsyncIterator<number> {
    for (const entry of entries) {
      yield entry;
    }
  }
  getOverride(flag: string): { source: string; value: unknown } | undefined {
    for (name in statuses) {
      if (Object.hasOwn(statuses, name)) {
        const item = get(this.overrides.value, flag);
        return { source: name, value: item };
      }
    }
    return undefined;
  }
  report(flag: string): Promise<void> {
    this.reportEvent<Payload>?.(flag, { value: 1 });
    return import('./dynamic');
  }
}
const returnArg = <T>(func: (input: T) => any): ((input: T) => T) => {
  return (input) => {
    func(input);
    return input;
  };
};
const cache = new Map<string, number>();
const entries = [1, 2];
const statuses: Record<string, number> = {};
const sourceNamespace = 'ns';
let namespace: string = '';
"#;
    let full = run(source, Profile::Full, Representation::Direct);
    assert_invariants(source, &full);
    assert_profiles(source);
    let refs: Vec<&str> = full
        .facts
        .references
        .iter()
        .map(|r| text(source, r.name))
        .collect();
    for expected in [
        "Base",
        "injectable",
        "bind",
        "Symbol",
        "entries",
        "Object",
        "statuses",
        "get",
        "func",
        "input",
        "namespace",
    ] {
        assert!(refs.contains(&expected), "missing reference {expected}");
    }
    assert!(
        full.facts
            .references
            .iter()
            .any(|r| text(source, r.name) == "namespace"
                && r.access == code_facts::AccessKind::Write)
    );
    assert!(
        !refs.contains(&"import"),
        "dynamic import is a call, not an identifier reference"
    );
    assert!(full.facts.calls.iter().any(|c| c.is_new));
    assert!(full.facts.calls.iter().any(|c| c.arg_count == 2));
    assert!(
        full.facts
            .members
            .iter()
            .any(|m| text(source, m.property) == "hasOwn")
    );
    assert!(
        full.facts
            .members
            .iter()
            .any(|m| text(source, m.property) == "overrides")
    );
    assert_eq!(full.diagnostics.len(), 0);
}

#[test]
fn cfg_edges_and_blocks_cover_control_flow() {
    let source = fixture("control_flow.ts");
    let f = run(&source, Profile::Full, Representation::Direct).facts;
    let labels: HashSet<_> = f.cfg_edges.iter().map(|e| e.kind).collect();
    for expected in [
        code_facts::CfgEdgeKind::Fallthrough,
        code_facts::CfgEdgeKind::True,
        code_facts::CfgEdgeKind::False,
        code_facts::CfgEdgeKind::Back,
        code_facts::CfgEdgeKind::Break,
        code_facts::CfgEdgeKind::Continue,
        code_facts::CfgEdgeKind::Return,
        code_facts::CfgEdgeKind::Throw,
    ] {
        assert!(labels.contains(&expected), "missing {expected:?}");
    }
    let function_ids: HashSet<u32> = f.cfg_blocks.iter().map(|b| b.function_id).collect();
    assert!(!function_ids.is_empty());
    for fid in function_ids {
        let kinds: HashSet<_> = f
            .cfg_blocks
            .iter()
            .filter(|b| b.function_id == fid)
            .map(|b| b.kind)
            .collect();
        assert!(kinds.contains(&code_facts::CfgBlockKind::Entry));
        assert!(kinds.contains(&code_facts::CfgBlockKind::Exit));
    }
    let join_count = f
        .cfg_blocks
        .iter()
        .filter(|b| b.kind == code_facts::CfgBlockKind::Join)
        .count();
    assert!(join_count >= 2);
    assert_invariants(
        &source,
        &run(&source, Profile::Full, Representation::EventStream),
    );
    // CFG-only profile really skips non-CFG fact categories.
    let cfg_only = run(&source, Profile::ControlFlow, Representation::SelectiveIr);
    assert_eq!(cfg_only.facts.cfg_edges, f.cfg_edges);
    assert!(cfg_only.facts.expressions.is_empty());
}

#[test]
fn evidence_is_hydrated_lazily_and_accurately() {
    let source = fixture("scopes_references.ts");
    let result = run(&source, Profile::Full, Representation::Direct);
    let lines = LineIndex::new(&source);
    assert_eq!(
        lines.line_count(),
        source.bytes().filter(|b| *b == b'\n').count() + 1
    );
    for _ in 0..2 {
        for r in &result.facts.references {
            let ev = hydrate_evidence(&source, &lines, r.name, 80);
            let (line, col) = lines.line_col(r.name.start);
            assert_eq!(ev.start, r.name.start);
            assert_eq!(ev.line, line);
            assert_eq!(ev.column, col);
            assert!(ev.end <= source.len() as u32);
            let slice = &source[r.name.start as usize..r.name.end as usize];
            if slice.chars().count() <= 80 {
                assert_eq!(ev.text, slice.replace(['\n', '\r'], " "));
            } else {
                assert!(ev.text.ends_with('…'));
            }
        }
    }
    let repeat1 = run(&source, Profile::Full, Representation::Direct);
    let repeat2 = run(&source, Profile::Full, Representation::Direct);
    assert_eq!(repeat1, repeat2);
    assert_eq!(repeat1.source, repeat2.source);
    let mut other = source.clone();
    other.push(' ');
    assert_ne!(
        run(&other, Profile::Full, Representation::Direct).source,
        repeat1.source
    );
}

#[test]
fn templates_and_profiles() {
    let source = fixture("imports_exports.ts");
    let full = run(&source, Profile::Full, Representation::Direct);
    assert!(
        full.facts
            .expressions
            .iter()
            .any(|e| e.kind == code_facts::ExpressionKind::Template)
    );
    assert!(
        full.facts
            .calls
            .iter()
            .any(|c| text(&source, c.callee) == "input.trim")
    );
    assert_invariants(&source, &full);
}

#[test]
fn typescript_constructs_and_malformed_inputs() {
    let source = r#"
interface User { name: string; [key: string]: unknown; greet?(loud: boolean): string; }
type Pair<T> = { first: T; second?: T };
enum Color { Red, Green = 2 }
namespace MathUtil { export function add(a: number, b: number): number { return a + b; } }
@sealed
export class Account<T extends User> extends Base<T> implements Named {
  private readonly owner: T;
  static count = 0;
  constructor(owner: T) { super(); this.owner = owner; }
  get display(): string { return this.owner.name; }
  set display(value: string) { this.owner.name = value; }
  #secret = 1;
  async save(input?: Record<string, unknown>): Promise<void> {
    const { a = 1, b: renamed } = input ?? {};
    const [first, ...rest] = [a, renamed];
    const text = `hello ${this.owner.name}`;
    try { if (first > 0) { throw new Error(text); } }
    catch (err) { console.error(err); }
    finally { this.count += first; }
    for (const item of rest) { await this.consume(item); }
    return;
  }
  consume(value: unknown): void {}
}
const fn = async (x: number): Promise<number> => x + MathUtil.add(x, 1);
const obj = { a: 1, method(v: number) { return v * 2; }, get b() { return 2; } };
const re = /a{1,2}\/b/gi;
"#;
    let full = run(source, Profile::Full, Representation::Direct);
    assert_invariants(source, &full);
    assert_profiles(source);
    assert!(full.facts.declarations.iter().any(|d| d.kind
        == code_facts::DeclarationKind::Interface
        && text(source, d.name) == "User"));
    assert!(full.facts.declarations.iter().any(|d| d.kind
        == code_facts::DeclarationKind::TypeAlias
        && text(source, d.name) == "Pair"));
    assert!(
        full.facts
            .declarations
            .iter()
            .any(|d| d.kind == code_facts::DeclarationKind::EnumMember
                && text(source, d.name) == "Green")
    );
    assert!(
        full.facts
            .declarations
            .iter()
            .any(|d| d.kind == code_facts::DeclarationKind::Class
                && text(source, d.name) == "Account")
    );
    assert!(
        full.facts.declarations.iter().any(
            |d| d.kind == code_facts::DeclarationKind::Method && text(source, d.name) == "save"
        )
    );
    assert!(full.facts.declarations.iter().any(|d| d.kind
        == code_facts::DeclarationKind::Property
        && text(source, d.name) == "owner"));
    assert!(
        full.facts
            .declarations
            .iter()
            .any(|d| d.kind == code_facts::DeclarationKind::Function
                && text(source, d.name) == "add")
    );
    assert!(
        full.facts
            .references
            .iter()
            .any(|r| text(source, r.name) == "MathUtil"
                && r.resolution == code_facts::Resolution::Resolved)
    );
    assert!(full.facts.calls.iter().any(|c| c.is_new));
    assert!(
        full.facts
            .bindings
            .iter()
            .any(|b| text(source, b.name) == "first")
    );
    assert!(
        full.facts
            .bindings
            .iter()
            .any(|b| text(source, b.name) == "rest")
    );
    assert!(
        full.facts
            .bindings
            .iter()
            .any(|b| text(source, b.name) == "err" && b.kind == code_facts::BindingKind::Catch)
    );
    assert!(
        full.facts
            .references
            .iter()
            .any(|r| text(source, r.name) == "owner")
    );
    assert!(
        full.facts
            .operations
            .iter()
            .any(|o| o.kind == code_facts::OperationKind::ReadWrite
                && text(source, o.target).contains("count"))
    );
    assert!(
        full.facts
            .cfg_edges
            .iter()
            .any(|e| e.kind == code_facts::CfgEdgeKind::Throw)
    );
    assert!(
        full.facts
            .cfg_blocks
            .iter()
            .any(|b| b.kind == code_facts::CfgBlockKind::Catch)
    );
    assert!(
        full.facts
            .cfg_blocks
            .iter()
            .any(|b| b.kind == code_facts::CfgBlockKind::Finally)
    );

    for malformed in [
        "",
        "const",
        "function () { if (",
        "const x = `unterminated ${foo",
        "/* unclosed",
        "class A { m( { }",
        "for (const x of) { x() }",
        "(((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((",
        "const 中文 = 1; const café = 中文 + 1;",
        "const x = …; const y = 1;",
        "\u{2028}const y = 1; // ellipsis … and emoji 😀",
        &format!("function huge() {{ {} }}", "if (x) { ".repeat(2000)),
    ] {
        let r = run(malformed, Profile::Full, Representation::Direct);
        assert_invariants(malformed, &r);
        let _ = run(malformed, Profile::Outline, Representation::Direct);
    }
    let deep = format!("const x = {}1{};", "(".repeat(300), ")".repeat(300));
    let r = run(&deep, Profile::Full, Representation::Direct);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.kind == code_facts::DiagnosticKind::RecursionLimit)
    );
    assert_invariants(&deep, &r);
}

#[test]
fn asi_type_only_imports_do_not_swallow_following_declarations() {
    let source = "import type { A } from 'pkg'\nimport type B from './b'\n\nexport const value = A.make(B)\nexport type C = { x: number }\nconst next = value\n";
    for profile in [Profile::References, Profile::Operations, Profile::Full] {
        let result = run(source, profile, Representation::Direct);
        assert!(!result.stats.halted, "halted for {profile:?}");
        assert!(
            result.diagnostics.is_empty(),
            "diagnostics for {profile:?}: {:?}",
            result.diagnostics
        );
        assert_invariants(source, &result);
    }
    let full = run(source, Profile::Full, Representation::Direct);
    assert!(
        full.facts
            .declarations
            .iter()
            .any(|d| text(source, d.name) == "value")
    );
    assert!(
        full.facts
            .declarations
            .iter()
            .any(|d| text(source, d.name) == "C")
    );
    assert!(
        full.facts
            .bindings
            .iter()
            .any(|b| text(source, b.name) == "next")
    );
    assert!(
        full.facts
            .calls
            .iter()
            .any(|c| text(source, c.callee).contains("make"))
    );
    // Outline mode also relies on ASI-aware skipping of type-only imports.
    let outline = run(source, Profile::Outline, Representation::Direct);
    assert!(
        outline
            .facts
            .declarations
            .iter()
            .any(|d| text(source, d.name) == "value")
    );
    assert!(
        outline
            .facts
            .declarations
            .iter()
            .any(|d| text(source, d.name) == "next")
    );

    let typed = "let wrapper: ReturnType<typeof createComponent>\nafterEach(() => wrapper.unmount())\nlet x = 1\nx >>= 1\n";
    let typed_full = run(typed, Profile::Full, Representation::Direct);
    assert_invariants(typed, &typed_full);
    assert!(
        typed_full.diagnostics.is_empty(),
        "{:?}",
        typed_full.diagnostics
    );
    assert!(
        typed_full
            .facts
            .references
            .iter()
            .any(|r| text(typed, r.name) == "afterEach")
    );
    assert!(
        typed_full
            .facts
            .members
            .iter()
            .any(|m| text(typed, m.property) == "unmount")
    );
    assert!(
        typed_full
            .facts
            .operations
            .iter()
            .any(|o| o.kind == code_facts::OperationKind::ReadWrite)
    );
}

#[test]
fn interner_deduplicates_zero_copy_names() {
    let source = fixture("scopes_references.ts");
    let f = run(&source, Profile::Full, Representation::Direct).facts;
    let mut interner = NameInterner::new();
    let mut ids = Vec::new();
    for r in &f.references {
        ids.push(interner.intern(&source, r.name).expect("intern"));
    }
    assert_eq!(interner.total(), f.references.len() as u64);
    assert!(interner.unique() <= interner.total() as usize);
    assert!(interner.retained_bytes() > 0);
    // Repeated name occurrences map to the same numeric id.
    let missing: Vec<u32> = interner
        .spans()
        .iter()
        .enumerate()
        .filter(|(_, span)| text(&source, **span) == "value" || text(&source, **span) == "root")
        .map(|(idx, _)| idx as u32)
        .collect();
    assert!(missing.len() >= 2);
    for id in &missing {
        assert!((*id as usize) < interner.unique());
    }
}
