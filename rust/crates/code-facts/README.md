# code-facts

Experimental, single-file, source-grounded code analysis engine. It is an
independent crate and does not depend on `code-outline` or the legacy
extraction pipeline. TypeScript is the first production language frontend.

Phase 10 experimental branch: lexical scanning primitives and shared grammar
predicates live in the sibling `code-frontend` crate so the TypeScript outline
and deep-fact paths share one lexical core; public API, facts, and profiles are
unchanged (parity verified against the Phase 9 baseline).

## Design

- Hand-written lexer and statement/expression parser; no Tree-sitter, regex
  grammar, or full CST.
- Facts contain byte spans and numeric IDs only. Source text is never copied
  into `Facts`.
- Lexical scopes and bindings are resolved inside the file. `Resolution`
  distinguishes `Resolved`, `Unresolved`, and `Syntactic`; unresolved names
  remain explicit candidates rather than guessed relationships.
- `LineIndex` and `hydrate_evidence` reconstruct bounded source snippets on
  demand from the caller-owned source bytes.
- `Facts` serialization and IDs are deterministic for a fixed source and
  crate version. `source_identity` is FNV-1a 64-bit plus byte length.

## Capabilities and profiles

| Profile | Facts returned |
| --- | --- |
| `Outline` | declarations only; function/class bodies are skipped |
| `References` | scopes, bindings, imports, exports, references, members, calls |
| `Operations` | operations only (plus stable resolution IDs) |
| `ControlFlow` | CFG blocks and edges only |
| `Full` | all facts above plus expressions and declarations |

Profiles are enforced with capability flags in the parser, resolver, and CFG
builder rather than by filtering a full representation afterwards. `Outline`
avoids parsing function bodies. Other profiles still share the syntax pass
needed for their requested facts.

Scope and binding IDs are assigned deterministically in profile runs. A
profile that omits the identity tables can therefore return resolved IDs whose
binding/declaration rows are only present in a `References` or `Full` result.
Request `Full` when one self-contained result must include both operations and
binding rows.

## Representations

- `Direct`: parser events go straight into the resolver; no intermediate
  buffer. This is the default and lowest-memory mode.
- `EventStream`: all parser events, including structure events, are buffered
  before resolution. Useful for measuring event-separation overhead.
- `SelectiveIr`: only capability-selected semantic events are buffered; no
  structure events. It reduces the intermediate buffer versus `EventStream`,
  but still incurs allocation that `Direct` avoids.

All three representations must produce identical `Facts`. The integration
tests assert this parity across profiles and representations.

## Facts

- `declarations`, `scopes`, `bindings`, `imports`, `exports`
- `references` (read/write/update/declaration, optional resolved binding ID)
- `members` (object/property/span, optional chaining marker)
- `calls` (callee, call span, argument count, constructor marker)
- `operations` (read/write/read-write/update, target/root/span and resolution)
- `expressions` (typed expression spans)
- `cfg_blocks`, `cfg_edges` (entry/exit/branch/loop/try/catch/finally and
  fallthrough/true/false/back/break/continue/throw/return edges)

`validate_facts(source, result)` checks structural source-span, ID-closure,
resolution, and CFG invariants. Every corpus and fuzz run in Phase 9 was
checked with it.

## Usage

```rust
use code_facts::{AnalysisOptions, Profile, Representation, analyze, is_valid};

let source = "export const value = helper(1);";
let result = analyze(
    source,
    AnalysisOptions {
        profile: Profile::Full,
        representation: Representation::Direct,
    },
);
assert!(is_valid(&result, source));
for decl in &result.facts.declarations {
    let evidence = code_facts::hydrate_evidence(
        source,
        &code_facts::LineIndex::new(source),
        decl.name,
        80,
    );
    println!("{}", evidence.text);
}
```

For a quick debug dump:

```sh
cargo run -p code-facts --bin code-facts-dump -- path/to/file.ts
```

## Limits

- Single file only: imports/exports are syntactic facts; there is no module
  loader, cross-file symbol table, type inference, or semantic call graph.
- CFG models statement-level control flow and exception edges; expression-level
  short-circuit paths are not split into blocks.
- TypeScript syntax coverage is broad but not a full compiler parser. Common
  TypeScript constructs (decorators, generics, overloads, namespaces,
  destructuring, optional chaining, abstract/declare, JSX recovery) are handled
  with bounded diagnostics and recovery. Malformed input is bounded by token,
  step, and recursion-depth limits.
- The parser is single-threaded and keeps whole-file tokens and facts in memory;
  callers can parse files concurrently and bound concurrency themselves.

## Verification

Phase 9 reports and raw artifacts live under
`~/.cache/zvec-grep/code-parser-20261215/phase9-20261216/`:
`REPORT.md` contains the independent TypeScript compiler oracle results,
profile/representation measurements, fuzzing, pathological tests, and the
architecture conclusion.
