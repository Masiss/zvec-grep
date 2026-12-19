use serde::Serialize;
use std::fmt;

/// Half-open UTF-8 byte span into the original source.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    #[must_use]
    pub const fn is_valid(self, source_len: usize) -> bool {
        self.start <= self.end && (self.end as usize) <= source_len
    }

    #[must_use]
    pub const fn len(self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Outline,
    References,
    Operations,
    ControlFlow,
    Full,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Representation {
    Direct,
    EventStream,
    SelectiveIr,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnalysisOptions {
    pub profile: Profile,
    pub representation: Representation,
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        Self {
            profile: Profile::Full,
            representation: Representation::Direct,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct SourceIdentity {
    pub len: u32,
    pub hash_fnv1a_64: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeclarationKind {
    Module,
    Class,
    Interface,
    Enum,
    EnumMember,
    TypeAlias,
    Function,
    Method,
    Variable,
    Property,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeclarationFact {
    pub id: u32,
    pub kind: DeclarationKind,
    pub name: Span,
    pub span: Span,
    pub parent: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Module,
    Function,
    Block,
    Class,
    Catch,
    Namespace,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ScopeFact {
    pub id: u32,
    pub parent: Option<u32>,
    pub kind: ScopeKind,
    pub span: Span,
    pub function_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingKind {
    Var,
    Let,
    Const,
    Function,
    Param,
    Class,
    Import,
    Method,
    Enum,
    Namespace,
    Catch,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BindingFact {
    pub id: u32,
    pub name: Span,
    pub kind: BindingKind,
    pub scope_id: u32,
    pub declaration_id: Option<u32>,
    pub declaration_span: Span,
    pub function_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    Default,
    Named,
    Namespace,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImportFact {
    pub local: Span,
    pub imported: Span,
    pub module: Span,
    pub kind: ImportKind,
    pub binding_id: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExportFact {
    pub exported: Option<Span>,
    pub local: Option<Span>,
    pub is_default: bool,
    pub span: Span,
    pub binding_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessKind {
    Read,
    Write,
    ReadWrite,
    Update,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Resolved,
    Unresolved,
    Syntactic,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReferenceFact {
    pub name: Span,
    pub access: AccessKind,
    pub scope_id: u32,
    pub resolution: Resolution,
    pub binding_id: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MemberFact {
    pub object: Span,
    pub property: Span,
    pub span: Span,
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CalleeKind {
    Identifier,
    Member,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CallFact {
    pub callee: Span,
    pub callee_kind: CalleeKind,
    pub span: Span,
    pub arg_count: u32,
    pub is_new: bool,
    pub resolution: Resolution,
    pub binding_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Read,
    Write,
    ReadWrite,
    Update,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Identifier,
    Member,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct OperationFact {
    pub kind: OperationKind,
    pub target: Span,
    pub target_kind: TargetKind,
    pub root: Span,
    pub span: Span,
    pub resolution: Resolution,
    pub binding_id: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionKind {
    Literal,
    Template,
    Identifier,
    Member,
    Call,
    New,
    Assignment,
    Update,
    Unary,
    Binary,
    Logical,
    Conditional,
    Arrow,
    Function,
    Class,
    Object,
    Array,
    Await,
    Spread,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ExpressionFact {
    pub kind: ExpressionKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CfgBlockKind {
    Entry,
    Exit,
    Try,
    Then,
    Else,
    Join,
    WhileCond,
    WhileBody,
    LoopExit,
    ForCond,
    ForBody,
    ForUpdate,
    Catch,
    Finally,
    Switch,
    Case,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CfgBlockFact {
    pub function_id: u32,
    pub block_id: u32,
    pub kind: CfgBlockKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CfgEdgeKind {
    Fallthrough,
    True,
    False,
    Back,
    Break,
    Continue,
    Return,
    Throw,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CfgEdgeFact {
    pub function_id: u32,
    pub from: u32,
    pub to: u32,
    pub kind: CfgEdgeKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticKind {
    UnexpectedToken,
    UnclosedDelimiter,
    RecursionLimit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct DiagnosticFact {
    pub kind: DiagnosticKind,
    pub span: Span,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Facts {
    pub declarations: Vec<DeclarationFact>,
    pub scopes: Vec<ScopeFact>,
    pub bindings: Vec<BindingFact>,
    pub imports: Vec<ImportFact>,
    pub exports: Vec<ExportFact>,
    pub references: Vec<ReferenceFact>,
    pub members: Vec<MemberFact>,
    pub calls: Vec<CallFact>,
    pub operations: Vec<OperationFact>,
    pub expressions: Vec<ExpressionFact>,
    pub cfg_blocks: Vec<CfgBlockFact>,
    pub cfg_edges: Vec<CfgEdgeFact>,
}

macro_rules! vec_retained {
    ($self:expr, $field:ident, $ty:ty) => {
        $self.$field.capacity() * std::mem::size_of::<$ty>()
    };
}

impl Facts {
    /// Approximate retained bytes of the fact vectors (capacity includes spare
    /// slots; no heap strings exist in facts).
    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        vec_retained!(self, declarations, DeclarationFact)
            + vec_retained!(self, scopes, ScopeFact)
            + vec_retained!(self, bindings, BindingFact)
            + vec_retained!(self, imports, ImportFact)
            + vec_retained!(self, exports, ExportFact)
            + vec_retained!(self, references, ReferenceFact)
            + vec_retained!(self, members, MemberFact)
            + vec_retained!(self, calls, CallFact)
            + vec_retained!(self, operations, OperationFact)
            + vec_retained!(self, expressions, ExpressionFact)
            + vec_retained!(self, cfg_blocks, CfgBlockFact)
            + vec_retained!(self, cfg_edges, CfgEdgeFact)
            + std::mem::size_of::<Self>()
    }

    #[must_use]
    pub fn total_facts(&self) -> usize {
        self.declarations.len()
            + self.scopes.len()
            + self.bindings.len()
            + self.imports.len()
            + self.exports.len()
            + self.references.len()
            + self.members.len()
            + self.calls.len()
            + self.operations.len()
            + self.expressions.len()
            + self.cfg_blocks.len()
            + self.cfg_edges.len()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct AnalysisStats {
    pub input_bytes: u64,
    pub tokens: u64,
    pub semantic_events: u64,
    pub intermediate_events: u64,
    pub intermediate_bytes: u64,
    pub intermediate_event_size: u64,
    pub max_depth: u32,
    pub diagnostics: u64,
    pub halted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AnalysisResult {
    pub profile: Profile,
    pub representation: Representation,
    pub source: SourceIdentity,
    pub facts: Facts,
    pub diagnostics: Vec<DiagnosticFact>,
    pub stats: AnalysisStats,
}

/// Deterministic FNV-1a 64-bit source identity.
#[must_use]
pub fn source_identity(source: &str) -> SourceIdentity {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in source.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let len = u32::try_from(source.len()).unwrap_or(u32::MAX);
    SourceIdentity {
        len,
        hash_fnv1a_64: hash,
    }
}
