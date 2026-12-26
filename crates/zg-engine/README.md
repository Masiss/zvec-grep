# zg-engine

`zg-engine` is the Rust library implementing workspace indexing and direct/indexed retrieval. Product intent, user behavior, architecture, engineering practice and performance evidence are defined by [`PRODUCT.md`](../../PRODUCT.md), [`DESIGN.md`](../../DESIGN.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), and [`PERFORMANCE.md`](../../PERFORMANCE.md), with detailed contracts in [`docs/specifications/`](../../docs/specifications/README.md); this crate README is only a short orientation.

## Usage

Create a `ZvecGrep` instance and reuse it across operations and workspaces. This example indexes the current directory and searches it using the default options:

```rust
use zg_engine::{
    ZvecGrep,
    api::{context::ContextOptions, index::IndexOptions},
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::current_dir()?;
    let engine = ZvecGrep::new();

    engine
        .index(IndexOptions {
            root: Some(root.clone()),
            ..IndexOptions::default()
        })
        .await?;

    let results = engine
        .context(ContextOptions {
            root: Some(root),
            query: Some("where is authentication handled?".into()),
            limit: Some(5),
            ..ContextOptions::default()
        })
        .await?;

    for item in results.items {
        println!("{}", item.relative_path.display());
    }

    engine.close();
    Ok(())
}
```

## Behavior

### Workspaces

A workspace is a directory of files that zg indexes and searches as a unit, with its own scanning rules, model settings, and index. Search and status from a subdirectory discover the nearest enclosing workspace; a Git repository is not required.

### Index storage

Saved settings live in the source directory's fixed `.zvec-grep` child, with active index data in `.zvec-grep/index`. Moving or copying the source directory together with `.zvec-grep` preserves the index; downloaded models are cached separately and shared across workspaces. Sharing `.zvec-grep` also shares access to any credentials saved in it.

### File selection

Scanning respects ignore rules, excludes hidden files, does not follow symlinks, and traverses nested Git repositories by default. File formats inferred from names, path patterns, additional ignore files, depth limits, and file size limits let you adjust the scope. These rules are saved with the workspace and reused for future indexing.

### Index lifecycle

An index is created on the first indexing run and updated as files are added, changed, or removed. It can be rebuilt from scratch when needed, or deleted without removing source files or shared model caches. Indexing can complete with individual file failures, which are reported separately.

### Search

Indexed search combines full-text and vector retrieval to return relevant source snippets, refreshing the index as needed by default. Query filters narrow results without changing the workspace's scanning rules. Direct text search reads source files without requiring an index.

### Vector storage

Embedding vectors are stored in a compact IEEE binary16 representation; embeddings and query vectors stay `f32` until narrowed for storage. Index format/manifest versions and compatibility rules are owned by the engine/storage implementation and checked at open/publication time. Do not assume a specific index version from this README: incompatible or older persisted formats require an explicit rebuild or the documented compatibility path.

### Embedding models

Semantic indexing/query use an explicitly selected embedding model from the engine catalog when semantic capability is requested. Local models run on your machine and may need a verified initial download/cache; remote-capable operations send content or queries to an external service only under explicit authorization and configuration. Model/runtime details and defaults are engine-owned (see [`models.md`](../../docs/specifications/subsystems/models-artifacts.md)); changing embedding identity or encountering an incompatible index format requires the engine's documented rebuild/compatibility path.

## Modules

| Module | Responsibility |
| --- | --- |
| API (`src/api`) and `ZvecGrep` service | Public options/results and typed operation dispatch. |
| Domain (`src/domain`) | Shared workspace, source, content, entity, evidence, and metadata types. |
| File selection (`src/file_selection`) | Scan/watch policies and query filters. |
| Extraction (`src/extraction`) and direct lexical search (`src/lexical`) | Source-preserving extraction/code-outline metadata and direct lexical search. |
| Pipelines (`src/pipelines`) | Indexing, indexed retrieval, ranking/fusion, context, and direct-search coordination. |
| Models (`src/models`) | Catalog identity, artifact verification/cache, runtime leases, and embedding backends. |
| Storage/session and workspace (`src/storage`, `src/workspace`) | Index schemas/operations, workspace discovery/layout, locks, publication, and recovery. |
| Authorization/config (`src/authorization.rs`, `src/config.rs`) | Consent/grant records and effective configuration resolution. |
| Presentation (`src/presentation`) | Canonical plain-text context/search result formatting shared by interfaces, with colors resolved by each surface. |
| Errors/utilities (`src/error.rs`, `src/utils`) | Typed diagnostics and shared pure helpers. |
