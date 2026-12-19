# ADR 0002: Separate direct lexical and indexed retrieval paths

- Status: Accepted (2026-12-19)
- Scope: retrieval execution

## Context

One-off search must be fast and work without an index or model. Indexed retrieval needs persistent lexical/vector/structural data and higher startup/resource costs. A single unified pipeline would impose index/model startup on cheap searches and blur failure semantics.

## Decision

- Direct lexical search executes over workspace files using embedded lexical primitives and no index, model runtime, or daemon dependency.
- Indexed retrieval uses the persistent index sessions and selected routes (full-text, vector when configured, structural/symbol), with documented ranking/evidence behavior.
- Shared helpers are limited to pure primitives such as file matching, path normalization, source ranges, and evidence/result shaping. There is no unified execution engine bridging the two paths.
- All interfaces call the same path semantics in the engine; they do not implement own search logic.

## Alternatives considered

- Auto-indexing lexical search: rejected, hidden cost/mutation and model/index failure coupling.
- Reimplementing lexical search only inside the index: rejected, loses low-latency direct path/offline availability.
- A generic route framework shared by both paths: rejected, unnecessary abstraction.

## Consequences / verification

Direct-path tests must prove no index/model dependency and low startup; indexed-path tests cover freshness, route selection, ranking, and explicit stale/capability failures. Evidence mapping/ordering contracts are shared and tested across surfaces.
