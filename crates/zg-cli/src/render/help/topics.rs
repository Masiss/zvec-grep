//! Help topic text bodies (extracted from help.rs).


pub(super) const MAIN_HELP_BODY: &str = r#"Usage:
  zg <query> [options]
  zg --<management-command> [options]

Search:
  <query>        Search indexed context (no command prefix)
  --rg           Run managed ripgrep

Management:
  --index        Build, rebuild, or drop the workspace index
  --status       Show workspace and index status
  --config       Configure provider credentials and embedding model defaults
  --auth         Manage Workspace Remote Embedding authorization
  --server       Start, stop, inspect, or run the shared MCP server
  --install      Install agent integrations
  --uninstall    Remove agent integrations
  --help [topic] Show help for search, a management command, or a topic
  --version      Print the installed version
  --build-info   Print embedded build provenance as JSON
  --observability Summarize local runtime/retrieval/investigation events

Bare words such as query, index, and help are literal search text.
Positional words are joined into one query; repeat --hybrid for separate queries.
Terminal, redirected, and piped output all default to --preview short.
Use --preview detail for detailed metadata, file grouping, and full previews.

Examples:
  zg "where authentication is validated"
  zg --fts "AuthService"
  zg --rg -F "AuthService" src
  zg --rg --files src -g '*.ts'
  zg --index --embedding local/potion-code-16m-v2
  zg --status
  zg --auth status
  zg --server on
  zg --config model set local/potion-code-16m-v2 --device metal
  zg --install

Environment:
  ZVEC_GREP_HOME        Runtime and daemon state directory; Workspace indexes stay under <root>/.zvec-grep
  ZVEC_GREP_MODE        Default client mode: direct, server, or auto
  ZVEC_GREP_EMBEDDING   Default model for new indexes and auth grant
  ZVEC_GREP_API_KEY     Embedding provider credential fallback
  ZVEC_GREP_SERVER_URL  MCP server URL used by CLI clients
  ZVEC_GREP_OBSERVABILITY         Enable opt-in local event capture (1/true)
  ZVEC_GREP_OBSERVABILITY_MODE    runtime | dogfood | research
  ZVEC_GREP_OBSERVABILITY_CAPTURE metadata | redacted | full
  ZVEC_GREP_OBSERVABILITY_HOME    Event directory (defaults to $ZVEC_GREP_HOME/observability)

Run zg --help models or zg --help file-types for supported indexing capabilities.
Run zg --help environment for all variables, scopes, aliases, and precedence.
Run zg --help search or zg --help <topic> for specific help.
Use zg -h/--help for this page and zg -v/--version for the version."#;

pub(super) const SEARCH_HELP: &str = r#"Usage:
  zg <query> [options]
  zg --hybrid <query> --fts <query> --vector <query> [--fuse]
  zg --rg [rg-options] <pattern> [path...]
  zg --rg --files [discovery-options] [path...]

Search routes:
  positional words                  File paths use current files and literal text; other words form one hybrid query
  --hybrid <query>                  Add an explicit hybrid query
  --fts <query>                     Add an exact/lexical query
  --vector <query>                  Add a semantic/vector query
  --fuse                            Fuse all query groups into one ranked list
  --rg                              Run exhaustive managed ripgrep

Positional arguments are joined with spaces, even if separately quoted:
  zg connection pool timeout                 One query: connection pool timeout
  zg "connection pool" "timeout"             The same query, with a warning
  zg "connection pool" "socket timeout"      One query, with a warning
  zg --hybrid "connection pool" --hybrid "socket timeout"
                                            Two explicit queries
The warning is written to stderr when multiple nonempty positional arguments
include one with internal whitespace. Shell quote characters are not available.
--hybrid, --fts, and --vector remain separate, repeatable queries.
Managed --rg keeps its pattern and path arguments separate.
An ordinary single path-shaped query such as auth.ts first matches current file
names without reading contents. If no name matches, current source is searched
literally. A complete miss returns No matches., including with a warm index.
Automatic path lookup prints a warning on stderr; use --hybrid to force
hybrid search. Explicit query routes, trace, refresh and symbol options bypass it.
With --files, every positional argument is an input file or directory; no pattern
is required. Use -g 'auth.ts' to select files by name.

Result options:
  --limit <n>                       Maximum results per group (default: 7)
  --preview <none|short|full|detail> Indexed output detail (default: short)
  --color <auto|always|never>       Color output (default: auto)
  --debug                           Print diagnostics to stderr
  --trace                           Include per-hit indexed search trace
  --refresh <background|wait|off>   Refresh policy (defaults: server=background, direct=off)
                                    In direct mode, background warns and falls back to off
  --mode <direct|server|auto>       Select indexed query transport (default: auto)

Preview modes: none keeps one source line; short uses compact bounded source;
full uses compact full source; detail adds metadata, outlines, and file grouping.
Full previews do not retrieve an entire function or file. TTY affects only color.
Auto colors terminal output and leaves pipes plain; NO_COLOR disables auto color.
Use --color always to retain color in pipes, or --color never to disable it.

All preview modes preserve result order, ranks, and matched content.
A result appears in each matching group; only --fuse combines groups.

Embedding runtime:
  --api-key <key>                   Embedding provider API key
  --model-cache <path>              Local model cache directory
  --device <device>                 auto, cpu, metal, vulkan, cuda
  --allow-remote                    Allow Remote Embedding for this command only

Device and model-cache overrides apply to this query and its refresh only;
they do not change saved workspace settings.

File filters:
  -g, --glob <glob>                 Include paths; prefix with ! to exclude; repeatable
  --iglob <glob>                    Case-insensitive path glob; repeatable
  -t, --type <format>               Include an engine format, e.g. rust or markdown
  -T, --type-not <format>           Exclude an engine format; repeatable
  --category <category>             Include an engine category, e.g. code or document
  --category-not <category>         Exclude a file category; repeatable
  --modified-after <time>           Only files modified after a date or epoch milliseconds
  --modified-before <time>          Only files modified before a date or epoch milliseconds
  --symbol-type <type>              alias, class, enum, function, interface, module, value
  --prefer-symbol                   Prefer exact indexed symbols

Managed --rg uses the embedded Rust regex engine (--engine default).
Matching: -F, -i/-s/-S, -w/-x, -v, -U, --multiline-dotall, --crlf, -a.
Bounds: -A/-B/-C, -m/--max-count (per file), -j/--threads (0 = automatic).
Discovery: -u/-uu/-uuu, --no-ignore-*, --one-file-system, globs and types.
File listing: --files prints all selected paths without reading their contents;
-0/--null uses NUL separators. No index or daemon is needed in any client mode.
The list is sorted and has no headings or result limit. Recursive discovery
skips .git and .zvec-grep; explicit file inputs are still listed.
--limit is rejected with --files.
Exit status for --files: 0 = files found, 1 = no files, 2 = discovery error.
Patterns preserve whitespace; -e accepts empty patterns and leading "-".
Unicode BOM decoding is automatic. PCRE2, compressed search, explicit encoding,
and options that replace rg's output format are not supported.

Environment:
  ZVEC_GREP_MODE         Default client mode: direct, server, or auto
  ZVEC_GREP_API_KEY      Embedding provider credential fallback
  ZVEC_GREP_ENDPOINT     Remote Embedding endpoint fallback
  ZVEC_GREP_MODEL_CACHE  Local embedding model cache directory
  ZVEC_GREP_DEVICE       Local embedding device: auto, cpu, metal, vulkan, or cuda

See zg --help environment for precedence and Server-mode scope."#;

pub(super) const INDEX_HELP: &str = r"Usage:
  zg --index [root] [options]
  zg --index [root] --rebuild [options]
  zg --index [root] --drop

Index options:
  --rebuild                         Rebuild the existing index
  --drop                            Permanently remove the workspace index
  --debug                           Print skipped-file diagnostics to stderr
  --mode <direct|server|auto>       Select indexing transport
  --color <auto|always|never>       Color output (default: auto)

Dropping an index runs immediately without a confirmation prompt.

Embedding options:
  --embedding <model>               Single text embedding model for this workspace
  --api-key <key>                   Embedding provider API key
  --endpoint <url>                  Embedding provider endpoint
  --model-cache <path>              Local model cache directory
  --device <device>                 auto, cpu, metal, vulkan, cuda
  --embedding-concurrency <n>        Positive embedding concurrency (index only)
  --allow-remote                    Allow Remote Embedding for this command only

Explicit --device and --model-cache values are saved after successful indexing;
omitted options keep their saved values. Changes do not require --rebuild.
Precedence: CLI > Environment > Workspace > Global config > Backend default.

Index embedding concurrency:
  Applies only to index construction and updates, including automatic indexing
  and refresh; query-vector inference keeps its own defaults. The CLI option
  is accepted only with --index and is never saved in workspace settings.
  llama.cpp: context limit capped at 8, with serialized batches; defaults to 1.
  Transformers/ORT: in-flight batch limit capped at 8; defaults to 1. Native
    sessions honor that budget; CoreML uses one physical session.
  Potion/model2vec: concurrent batch tasks; defaults to 2, with an independent
    CPU worker-pool capacity. No cap of 8 is applied.
  Remote: concurrent requests; adaptive scheduling may reduce the limit after
    failures or rate limits. No cap of 8 is applied.
  Precedence: CLI/API override, ZVEC_GREP_EMBEDDING_CONCURRENCY, legacy
    ZVEC_GREP_LLAMA_CONTEXT_PARALLELISM for llama.cpp indexing, then defaults.
  Explicit CLI overrides work without restarting the Server. Environment
    changes require restarting the Server so it inherits the new value.

Scan rules:
  -g, --glob <glob>                 Include paths; prefix with ! to exclude; repeatable
  --iglob <glob>                    Case-insensitive path glob; repeatable
  -t, --type <format>               Include an engine format, e.g. rust or markdown; repeatable
  -T, --type-not <format>           Exclude an engine format; repeatable
  --hidden[=true|false]              Include hidden paths except .git and .zvec-grep
  --no-ignore[=true|false]           Do not apply default or .gitignore rules
  --nested-git[=true|false]          Scan nested Git repositories and submodules
  --ignore-file <path>              Add an explicit ignore file; repeatable
  --max-depth <n>                   Maximum directory depth
  --max-filesize <size>             Maximum bytes or K/M/G/T size
  -L, --follow[=true|false]          Follow symbolic links safely
  --reset-paths                     Clear inherited scanning settings

Type filters use the same file-name rules as indexed queries and intersect
with path globs. Scan rules are saved; omitted options keep their saved values.

Interactive remote indexing asks to allow once, allow for this workspace, or
cancel. Non-interactive indexing requires --allow-remote or a workspace grant.

Workspaces are identified by their root paths; different roots may share a directory name.

This version indexes text only with one embedding model per workspace.
For a new index, zg --index uses --embedding, then ZVEC_GREP_EMBEDDING, then
the configured default, falling back to local/potion-code-16m-v2.
Interactive searches prompt to select an embedding model before creating a
missing index. Local and remote models have separate tabs; downloaded local
models and configured remote models appear first. Use arrows or Tab to switch,
Enter to confirm, and Esc to exit. Remote models require data authorization.
CLI searches wait for the complete index, including in --mode server.
Non-interactive searches never create an index; run zg --index first.
Model changes require --rebuild. Failed files are recorded; successful files
remain searchable after a rebuild. Compatible indexes reuse their stored model.
Rebuilding an incompatible index uses --embedding or the configured default;
provide desired scan rules again.

Environment:
  ZVEC_GREP_MODE         Default client mode: direct, server, or auto
  ZVEC_GREP_EMBEDDING    Default model for new indexes and auth grant
  ZVEC_GREP_API_KEY      Embedding provider credential fallback
  ZVEC_GREP_ENDPOINT     Remote Embedding endpoint fallback
  ZVEC_GREP_MODEL_CACHE  Local embedding model cache directory
  ZVEC_GREP_DEVICE       Local embedding device: auto, cpu, metal, vulkan, or cuda

Index-only embedding concurrency:
  ZVEC_GREP_EMBEDDING_CONCURRENCY  Positive index/update concurrency override
  Applies to automatic indexing and refresh, never query-vector inference.
  Explicit CLI/API index settings take precedence. Invalid values warn and use
  automatic selection. Server mode reads the Server process environment;
  restart the Server after changing it. Overrides are not persisted.

See zg --help environment for precedence and Server-mode scope.";

pub(super) const STATUS_HELP: &str = r"Usage:
  zg --status [root] [--mode <direct|server|auto>] [--check-ready]

Shows Coverage, Embedding, FTS, and Storage for the nearest workspace.
Coverage includes the file counts and any non-ready state; unavailable
statistics are shown as Unavailable with the current state.

--check-ready preserves the normal output and exits non-zero unless the
Workspace index is ready.

Output:
  --color <auto|always|never>       Color output (default: auto)";

pub(super) const CONFIG_HELP: &str = r"Usage:
  zg --config provider set <provider> --api-key <key>
  zg --config model set <model> [--endpoint <url> | --device <device>] [--default]

Provider options:
  --api-key <key>                   Default API key for the provider

Model options:
  --endpoint <url>                  Endpoint for a remote embedding model
  --device <device>                 Local device: auto, cpu, metal, vulkan, cuda
  --default                         Use this model for new indexes

Remote models support --endpoint; local models support --device. At least one
model option is required. --default may be used alone or with a runtime option.
Each workspace uses one model for text content. Existing indexes continue to
use their stored model.

Global configuration is stored in ~/.zvec-grep/config.json.";

pub(super) const AUTH_HELP: &str = r"Usage:
  zg --auth grant [root] --capability embedding --scope workspace [--embedding <model>]
  zg --auth status [root]
  zg --auth revoke [root]

Manage the Remote Embedding grant stored in the Workspace under
.zvec-grep/authorization.json. Workspace grants are shared by zg CLI and zg MCP.

--embedding selects the Remote Embedding model to authorize; it does not run
embedding. If omitted, auth grant uses the existing Workspace index model, then
ZVEC_GREP_EMBEDDING.

--endpoint selects the exact provider URL to authorize; otherwise the stored
index endpoint, ZVEC_GREP_ENDPOINT, or provider default is used. Grants bind the
canonical source root, username, model, and endpoint. Moving the source or changing
the username requires authorization again. A matching path and username can reuse
the grant on another machine. Granting sends no remote data.

Output:
  --color <auto|always|never>       Color output (default: auto)

Scopes used during operations:
  once                              Current CLI command or Agent tool call only
  workspace                         Persisted in this Workspace

Use --allow-remote on zg <query> or zg --index to authorize Remote Embedding for
that command only. This authorization is not persisted. API credentials
configure a provider but do not grant permission.

Environment used by auth grant:
  ZVEC_GREP_EMBEDDING               Default model for new indexes and auth grant
  ZVEC_GREP_API_KEY                 Embedding provider credential fallback
  ZVEC_GREP_ENDPOINT                Remote Embedding endpoint fallback";

pub(super) const SERVER_HELP: &str = r"Usage:
  zg --server --stdio [--token-file <path>] [--mcp-toolset <agent|full>]
  zg --server on [--listen 127.0.0.1:7999] [--token-file <path>] [--mcp-toolset <agent|full>]
  zg --server off [--token-file <path>]
  zg --server status [--check-ready]
  zg --server run [--listen 127.0.0.1:7999] [--token-file <path>] [--mcp-toolset <agent|full>]

--stdio is the MCP client bootstrap transport. It safely starts or reuses the
shared daemon, proxies MCP over stdin/stdout, and leaves the daemon running
when the client disconnects.

The server listens on loopback. Authentication is disabled by default; pass a
token file or set ZVEC_GREP_SERVER_TOKEN to require Bearer authentication.
The public MCP endpoint defaults to the agent toolset (indexed search only).
Use --mcp-toolset full, or ZVEC_GREP_MCP_TOOLSET=full, to expose managed rg and
the four index and status tools. CLI managed rg, index, and status commands
continue to use the daemon's internal administration endpoint.
--check-ready exits non-zero unless the server is ready.

Environment:
  ZVEC_GREP_HOME               Runtime and daemon state directory; Workspace indexes stay under <root>/.zvec-grep
  ZVEC_GREP_SERVER_URL         MCP server URL used by CLI clients
  ZVEC_GREP_SERVER_TOKEN       Server/client Bearer token
  ZVEC_GREP_SERVER_TOKEN_FILE  File containing the Server/client Bearer token
  ZVEC_GREP_MCP_TOOLSET        Server MCP surface: agent or full

See zg --help environment for daemon startup scope.";

pub(super) const INSTALL_HELP: &str = r"Usage:
  zg --install [--target codex|claude|qwen|qoder|opencode|cursor|copilot|vscode|grok|pi|all|auto] [--mcp-transport stdio|http] [--mcp-toolset agent|full] [--yes] [--force]
  zg --install --upgrade-installed [--dry-run]

Options:
  --target <agent>                  codex, claude, qwen, qoder, opencode, cursor, copilot, vscode, grok, pi, auto, or all; repeatable
  --mcp-transport <stdio|http>      MCP connection mode (default: stdio)
  --mcp-toolset <agent|full>        Daemon MCP toolset (default: agent)
  --mcp-tool-timeout <seconds>      MCP tool timeout where supported (default: 600)
  --mcp-token-env <name>            HTTP mode Bearer token environment variable
  --yes                             Install detected agents without prompting
  --force                           Replace conflicting unmanaged configuration
  --upgrade-installed              Migrate existing integrations without installing new ones
  --dry-run                        Preview migration without writing files

Upgrade scans existing entries in known user configuration files.
It preserves transport, custom settings, permissions, guidance and comments;
HTTP entries are unchanged. Unsupported launchers require manual migration.
Changed files receive a unique .zg-upgrade-*.bak backup beside the original.
No daemon is started. Reconnect agents afterwards; HTTP users run zg --server on.
Upgrade options cannot be combined with target or installation settings.

The qoder target configures Qoder CLI and Qoder IDE together.
The copilot target configures GitHub Copilot CLI and Agent Host. The vscode
target configures detected VS Code profiles and shared Copilot instructions.
The grok target configures Grok Build's user-level config.toml, global
rules file, and tool pre-approval.
The pi target configures built-in MCP in ~/.pi/agent/mcp.json and the active
global context file. PI_CODING_AGENT_DIR overrides this directory; use native
filesystem paths (file:// and Windows shell drive paths are unsupported).
New servers use direct exposure and a timeout in seconds. Reinstall preserves
user exposure/enabled settings and existing HTTP authentication when no token
option is supplied. Use /reload or a new session; replacement MCP extensions
must be disabled separately. Remote Embedding may require the user to run
zg --auth grant in their terminal before retrying.

Interactive setup detects supported agents, configures stdio by default, and
starts the shared daemon. In stdio mode an agent reconnect also starts the
daemon automatically after a reboot. HTTP users manage later daemon restarts.
Codex, Claude Code, Qwen Code, Qoder CLI, OpenCode, Copilot, VS Code, and
Grok Build and Pi receive managed guidance. Qoder IDE has no supported global Rules
file, so only its MCP configuration is managed.
Codex and Claude Code receive local tool pre-approval. Grok Build receives
pre-approval through its permission rules unless the configuration already
defines a [permission] table. Remote Embedding
authorization remains separate and is requested by zvec-grep on first remote
use. Restart the agent or open a new session after installation. This does not
install the npm package.";

pub(super) const UNINSTALL_HELP: &str = r"Usage:
  zg --uninstall [--target codex|claude|qwen|qoder|opencode|cursor|copilot|vscode|grok|pi|all|auto] [--yes]

Removes zvec-grep-managed MCP configuration, agent-specific approval, and
guidance. The qoder target removes the managed Qoder CLI and IDE integration
together. The pi target removes its managed server and guidance blocks from
the effective agent directory; unrelated configuration and context are kept.";

pub(super) const HELP_HELP: &str = r"Usage:
  zg --help [topic]
  zg -h [topic]
  zg <topic> --help

A single known positional topic with -h or --help selects that topic.
Other search input with -h or --help shows search help.

Topics:
  search                             Indexed search and managed ripgrep
  index, status, config, auth         Workspace management
  server, install, uninstall          Server and agent integrations
  help, version, build-info          Help, version and provenance output
  models                             Supported embedding models
  file-types                         Supported file types and structural parsing
  environment, env                   Environment variables and precedence";

pub(super) const VERSION_HELP: &str = r"Usage:
  zg -v
  zg --version";

pub(super) const MODELS_HELP: &str = r"Usage:
  zg --help models

Supported text embedding models (one per workspace):
  MODEL                               RUNTIME  INPUT       DIMS  TOKENS  BACKEND
  ----------------------------------  -------  ----------  ----  ------  ---------------
  local/all-minilm-l6-v2              local    text         384     256  transformers
  local/bge-small-en-v1.5             local    text         384     512  transformers
  local/embeddinggemma-300m           local    text         768    2048  llama-cpp
  local/gte-modernbert-base           local    text         768    8192  transformers
  local/jina-embeddings-v2-base-code  local    text         768    8192  transformers
  local/multilingual-e5-small         local    text         384     512  transformers
  local/nomic-embed-text-v1.5         local    text         768    8192  transformers
  local/potion-code-16m-v2            local    text         256    1024  model2vec
  local/potion-multilingual-128m      local    text         256    1024  model2vec
  local/potion-retrieval-32m          local    text         512    1024  model2vec
  local/qwen3-embedding-0.6b          local    text        1024    8192  llama-cpp
  qwen/qwen3-vl-embedding             remote   text        2560   32000  qwen
  qwen/qwen3.7-text-embedding         remote   text        1024  128000  qwen
  qwen/text-embedding-v4              remote   text        1024    8192  qwen

Local models are downloaded to the model cache on first use. Remote models
require provider credentials plus --allow-remote or a Workspace authorization.
This version uses text input only, including for models with image capabilities.

Existing indexes keep their stored model. See zg --help environment for
new-index model selection and runtime precedence.";

pub(super) const FILE_TYPES_HELP: &str = r"Usage:
  zg --help file-types

Structured code (symbols and scopes):
  TYPE        FILES
  ----------  -------------------------
  c           .c
  cpp         .cc, .cpp, .cxx, .h, .hpp
  go          .go
  java        .java
  javascript  .js, .mjs, .cjs
  jsx         .jsx
  python      .py
  rust        .rs
  tsx         .tsx
  typescript  .ts

Component code (JavaScript and TypeScript script blocks):
  TYPE    FILES
  ------  -------
  svelte  .svelte
  vue     .vue

Other code (plain-text chunks):
  TYPE        FILES
  ----------  ----------------
  bash        .sh, .bash, .zsh
  csharp      .cs
  css         .css
  dockerfile  Dockerfile
  kotlin      .kt, .kts
  less        .less
  makefile    Makefile
  php         .php
  ruby        .rb
  scala       .scala
  scss        .scss
  sql         .sql
  swift       .swift

Documents and data:
  TYPE      FILES
  --------  -------------
  csv       .csv
  html      .html, .htm
  json      .json, .jsonc
  markdown  .md, .mdx
  rst       .rst
  text      .txt
  toml      .toml
  xml       .xml
  yaml      .yaml, .yml
  Markdown preserves heading structure; other formats use text chunks.

Images and other non-text content are not indexed in this version.

Other text:
  Unknown non-binary extensions and extensionless files use text chunks.

Skipped binary types:
  GROUP      EXTENSIONS
  ---------  ----------------------------------------------------------
  Archives   .zip, .tar, .gz, .bz2, .xz, .7z, .rar
  Compiled   .exe, .dll, .dylib, .so, .a, .o, .obj, .wasm, .class, .jar
  Documents  .pdf, .doc, .docx, .ppt, .pptx, .xls, .xlsx
  Media      .mp3, .mp4, .mov, .avi, .mkv
  Databases  .db, .sqlite
  Files detected as binary by content are also skipped.

Indexing rules:
  Default size limits:
  KIND   MAX SIZE
  -----  --------
  Code   1 MiB
  Text   256 MiB
  Data   16 MiB
  Image  10 MiB
  Empty files are skipped. Use --max-filesize to override the size limit.
  Common dependencies, build output, generated files, and lock files are
  ignored by default. .git and .zvec-grep are always skipped.";

pub(super) const ENVIRONMENT_HELP: &str = r"Usage:
  zg --help environment
  zg --help env

Client and Server:
  ZVEC_GREP_MODE               Default client mode: direct, server, or auto
  ZVEC_GREP_SERVER_URL         MCP server URL used by CLI clients
  ZVEC_GREP_SERVER_TOKEN       Server/client Bearer token
  ZVEC_GREP_SERVER_TOKEN_FILE  File containing the Server/client Bearer token
  ZVEC_GREP_MCP_TOOLSET        Server MCP surface: agent or full

Embedding:
  ZVEC_GREP_EMBEDDING    Default model for new indexes and auth grant
  ZVEC_GREP_API_KEY      Embedding provider credential fallback
  ZVEC_GREP_ENDPOINT     Remote Embedding endpoint fallback
  ZVEC_GREP_MODEL_CACHE  Local embedding model cache directory
  ZVEC_GREP_DEVICE       Local embedding device: auto, cpu, metal, vulkan, or cuda

Index-only embedding concurrency:
  ZVEC_GREP_EMBEDDING_CONCURRENCY  Positive index/update concurrency override
  Applies to automatic indexing and refresh, never query-vector inference.
  Precedence: explicit CLI/API index setting, this variable, legacy llama.cpp
  index setting, then backend defaults. Invalid values warn and use defaults.
  Server mode reads the Server process environment; restart it after changes.
  These overrides are not persisted in workspace settings.

Qwen credential aliases:
  DASHSCOPE_API_KEY  Qwen credential fallback after ZVEC_GREP_API_KEY
  QWEN_API_KEY       Qwen credential fallback after DASHSCOPE_API_KEY

State:
  ZVEC_GREP_HOME                    Runtime and daemon state directory; Workspace indexes stay under <root>/.zvec-grep

Advanced:
  ZVEC_GREP_METAL_KEEP_RESIDENCY       Set to 1 to keep llama.cpp Metal residency enabled (advanced)
  ZVEC_GREP_LLAMA_CONTEXT_PARALLELISM  Legacy index-only llama.cpp fallback after the index concurrency variable
  NO_COLOR                             Disable automatic terminal colors; --color overrides it

Agent integration paths:
  CODEX_HOME            Codex configuration directory used by zg --install
  CLAUDE_CONFIG_DIR     Claude configuration directory used by zg --install
  GROK_HOME             Grok Build configuration directory used by zg --install
  PI_CODING_AGENT_DIR   Pi agent directory used by zg --install/--uninstall
  QWEN_HOME             Qwen Code configuration directory used by zg --install
  QODER_CONFIG_DIR      Qoder CLI configuration directory used by zg --install
  QODER_IDE_MCP_PATH    Full Qoder IDE SharedClientCache/mcp.json path used by zg --install
  QODER_IDE_EXECUTABLE  Qoder IDE executable used by automatic install-target detection
  OPENCODE_CONFIG       OpenCode configuration file used by zg --install
  CURSOR_CONFIG_DIR     Cursor configuration directory used by zg --install
  COPILOT_HOME          GitHub Copilot configuration and instructions directory
  VSCODE_USER_DIR       Complete VS Code User profile directory override
  VSCODE_PORTABLE       VS Code portable installation directory
  VSCODE_APPDATA        Base directory for VS Code release channels

Precedence:
  Remote credentials               CLI > Workspace snapshot > Global config > Environment
  Device/model cache               CLI > Environment > Workspace > Global config > Backend default
  New-index model                  --embedding > ZVEC_GREP_EMBEDDING > Global config
  Client mode                      --mode > ZVEC_GREP_MODE > Global config
  Qwen environment credential      ZVEC_GREP_API_KEY > DASHSCOPE_API_KEY > QWEN_API_KEY

Server scope:
  zg --index forwards its ZVEC_GREP_EMBEDDING default to Server and auto modes.
  Direct MCP calls use the embedding environment inherited by the daemon.
  Restart the daemon after changing its embedding runtime environment.

Explicit CLI options take priority. Help output never prints or stores
environment values.";
