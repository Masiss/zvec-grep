use crate::types::{
    AccessKind, BindingKind, CalleeKind, CfgBlockKind, CfgEdgeKind, DeclarationKind,
    ExpressionKind, ImportKind, OperationKind, Profile, ScopeKind, Span, TargetKind,
};

/// Fixed-width event record used by the resolver, the uniform event stream, and
/// the selective semantic IR. All fields are packed integers/spans; no owned
/// strings are stored.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Event {
    pub kind: u16,
    pub flags: u16,
    pub start: u32,
    pub end: u32,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    pub d: u32,
}

impl Event {
    #[must_use]
    pub const fn new(kind: u16, flags: u16, start: u32, end: u32) -> Self {
        Self {
            kind,
            flags,
            start,
            end,
            a: 0,
            b: 0,
            c: 0,
            d: 0,
        }
    }

    #[must_use]
    pub const fn span(self) -> Span {
        Span {
            start: self.start,
            end: self.end,
        }
    }

    #[must_use]
    pub const fn with_a(mut self, a: u32) -> Self {
        self.a = a;
        self
    }

    #[must_use]
    pub const fn with_b(mut self, b: u32) -> Self {
        self.b = b;
        self
    }

    #[must_use]
    pub const fn with_c(mut self, c: u32) -> Self {
        self.c = c;
        self
    }

    #[must_use]
    pub const fn with_d(mut self, d: u32) -> Self {
        self.d = d;
        self
    }
}

pub const EV_STRUCT: u16 = 1;
pub const EV_DECLARATION: u16 = 2;
pub const EV_SCOPE_ENTER: u16 = 3;
pub const EV_SCOPE_EXIT: u16 = 4;
pub const EV_DECLARE: u16 = 5;
pub const EV_IMPORT: u16 = 6;
pub const EV_EXPORT: u16 = 7;
pub const EV_REFERENCE: u16 = 8;
pub const EV_MEMBER: u16 = 9;
pub const EV_CALL: u16 = 10;
pub const EV_OPERATION: u16 = 11;
pub const EV_EXPRESSION: u16 = 12;
pub const EV_CFG_BLOCK: u16 = 13;
pub const EV_CFG_EDGE: u16 = 14;

pub const STRUCT_STATEMENT: u16 = 1;
pub const STRUCT_BLOCK: u16 = 2;
pub const STRUCT_FUNCTION: u16 = 3;
pub const STRUCT_CLASS: u16 = 4;
pub const STRUCT_EXPRESSION: u16 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capabilities {
    pub declarations: bool,
    pub scopes: bool,
    pub bindings: bool,
    pub imports: bool,
    pub exports: bool,
    pub references: bool,
    pub members: bool,
    pub calls: bool,
    pub operations: bool,
    pub cfg: bool,
    pub expressions: bool,
    pub identity: bool,
    pub semantic: bool,
}

impl Capabilities {
    #[must_use]
    pub const fn for_profile(profile: Profile) -> Self {
        match profile {
            Profile::Outline => Self::none(),
            Profile::References => Self {
                declarations: false,
                scopes: true,
                bindings: true,
                imports: true,
                exports: true,
                references: true,
                members: true,
                calls: true,
                operations: false,
                cfg: false,
                expressions: false,
                identity: true,
                semantic: true,
            },
            Profile::Operations => Self {
                declarations: false,
                scopes: false,
                bindings: false,
                imports: false,
                exports: false,
                references: false,
                members: false,
                calls: false,
                operations: true,
                cfg: false,
                expressions: false,
                identity: true,
                semantic: true,
            },
            Profile::ControlFlow => Self {
                declarations: false,
                scopes: false,
                bindings: false,
                imports: false,
                exports: false,
                references: false,
                members: false,
                calls: false,
                operations: false,
                cfg: true,
                expressions: false,
                identity: false,
                semantic: true,
            },
            Profile::Full => Self {
                declarations: true,
                scopes: true,
                bindings: true,
                imports: true,
                exports: true,
                references: true,
                members: true,
                calls: true,
                operations: true,
                cfg: true,
                expressions: true,
                identity: true,
                semantic: true,
            },
        }
    }

    #[must_use]
    pub const fn none() -> Self {
        Self {
            declarations: false,
            scopes: false,
            bindings: false,
            imports: false,
            exports: false,
            references: false,
            members: false,
            calls: false,
            operations: false,
            cfg: false,
            expressions: false,
            identity: false,
            semantic: false,
        }
    }

    /// Whether the parser must maintain semantic scope/binding events for the
    /// resolver (References/Operations/Full). CFG-only profiles skip them.
    #[must_use]
    pub const fn needs_identity(self) -> bool {
        self.identity
    }

    /// Operations profile needs read/write occurrences even though reference
    /// facts are not emitted.
    #[must_use]
    pub const fn needs_reference_events(self) -> bool {
        self.references || self.operations
    }

    #[must_use]
    pub const fn needs_binding_events(self) -> bool {
        self.bindings
            || self.references
            || self.operations
            || self.calls
            || self.imports
            || self.exports
    }
}

#[must_use]
pub const fn decl_kind_code(kind: DeclarationKind) -> u16 {
    match kind {
        DeclarationKind::Module => 1,
        DeclarationKind::Class => 2,
        DeclarationKind::Interface => 3,
        DeclarationKind::Enum => 4,
        DeclarationKind::EnumMember => 5,
        DeclarationKind::TypeAlias => 6,
        DeclarationKind::Function => 7,
        DeclarationKind::Method => 8,
        DeclarationKind::Variable => 9,
        DeclarationKind::Property => 10,
    }
}

#[must_use]
pub const fn decl_kind_from_code(code: u16) -> DeclarationKind {
    match code {
        1 => DeclarationKind::Module,
        2 => DeclarationKind::Class,
        3 => DeclarationKind::Interface,
        4 => DeclarationKind::Enum,
        5 => DeclarationKind::EnumMember,
        6 => DeclarationKind::TypeAlias,
        7 => DeclarationKind::Function,
        8 => DeclarationKind::Method,
        9 => DeclarationKind::Variable,
        _ => DeclarationKind::Property,
    }
}

#[must_use]
pub const fn binding_kind_code(kind: BindingKind) -> u16 {
    match kind {
        BindingKind::Var => 1,
        BindingKind::Let => 2,
        BindingKind::Const => 3,
        BindingKind::Function => 4,
        BindingKind::Param => 5,
        BindingKind::Class => 6,
        BindingKind::Import => 7,
        BindingKind::Method => 8,
        BindingKind::Enum => 9,
        BindingKind::Namespace => 10,
        BindingKind::Catch => 11,
    }
}

#[must_use]
pub const fn binding_kind_from_code(code: u16) -> BindingKind {
    match code {
        1 => BindingKind::Var,
        2 => BindingKind::Let,
        3 => BindingKind::Const,
        4 => BindingKind::Function,
        5 => BindingKind::Param,
        6 => BindingKind::Class,
        7 => BindingKind::Import,
        8 => BindingKind::Method,
        9 => BindingKind::Enum,
        10 => BindingKind::Namespace,
        _ => BindingKind::Catch,
    }
}

#[must_use]
pub const fn scope_kind_code(kind: ScopeKind) -> u16 {
    match kind {
        ScopeKind::Module => 1,
        ScopeKind::Function => 2,
        ScopeKind::Block => 3,
        ScopeKind::Class => 4,
        ScopeKind::Catch => 5,
        ScopeKind::Namespace => 6,
    }
}

#[must_use]
pub const fn scope_kind_from_code(code: u16) -> ScopeKind {
    match code {
        1 => ScopeKind::Module,
        3 => ScopeKind::Block,
        4 => ScopeKind::Class,
        5 => ScopeKind::Catch,
        6 => ScopeKind::Namespace,
        _ => ScopeKind::Function,
    }
}

#[must_use]
pub const fn import_kind_from_code(code: u16) -> ImportKind {
    match code {
        1 => ImportKind::Default,
        2 => ImportKind::Named,
        _ => ImportKind::Namespace,
    }
}

#[must_use]
pub const fn access_from_code(code: u16) -> AccessKind {
    match code {
        2 => AccessKind::Write,
        3 => AccessKind::ReadWrite,
        4 => AccessKind::Update,
        _ => AccessKind::Read,
    }
}

#[must_use]
pub const fn access_code(kind: AccessKind) -> u16 {
    match kind {
        AccessKind::Read => 1,
        AccessKind::Write => 2,
        AccessKind::ReadWrite => 3,
        AccessKind::Update => 4,
    }
}

#[must_use]
pub const fn operation_from_code(code: u16) -> OperationKind {
    match code {
        2 => OperationKind::Write,
        3 => OperationKind::ReadWrite,
        4 => OperationKind::Update,
        _ => OperationKind::Read,
    }
}

#[must_use]
pub const fn operation_code(kind: OperationKind) -> u16 {
    match kind {
        OperationKind::Read => 1,
        OperationKind::Write => 2,
        OperationKind::ReadWrite => 3,
        OperationKind::Update => 4,
    }
}

#[must_use]
pub const fn callee_code(kind: CalleeKind) -> u16 {
    match kind {
        CalleeKind::Identifier => 1,
        CalleeKind::Member => 2,
        CalleeKind::Other => 3,
    }
}

#[must_use]
pub const fn callee_from_code(code: u16) -> CalleeKind {
    match code {
        1 => CalleeKind::Identifier,
        2 => CalleeKind::Member,
        _ => CalleeKind::Other,
    }
}

#[must_use]
pub const fn target_code(kind: TargetKind) -> u16 {
    match kind {
        TargetKind::Identifier => 0,
        TargetKind::Member => 1,
    }
}

#[must_use]
pub const fn target_from_code(code: u16) -> TargetKind {
    if code & 1 == 0 {
        TargetKind::Identifier
    } else {
        TargetKind::Member
    }
}

#[must_use]
pub const fn expression_code(kind: ExpressionKind) -> u16 {
    match kind {
        ExpressionKind::Literal => 1,
        ExpressionKind::Template => 2,
        ExpressionKind::Identifier => 3,
        ExpressionKind::Member => 4,
        ExpressionKind::Call => 5,
        ExpressionKind::New => 6,
        ExpressionKind::Assignment => 7,
        ExpressionKind::Update => 8,
        ExpressionKind::Unary => 9,
        ExpressionKind::Binary => 10,
        ExpressionKind::Logical => 11,
        ExpressionKind::Conditional => 12,
        ExpressionKind::Arrow => 13,
        ExpressionKind::Function => 14,
        ExpressionKind::Class => 15,
        ExpressionKind::Object => 16,
        ExpressionKind::Array => 17,
        ExpressionKind::Await => 18,
        ExpressionKind::Spread => 19,
    }
}

#[must_use]
pub const fn expression_from_code(code: u16) -> ExpressionKind {
    match code {
        1 => ExpressionKind::Literal,
        2 => ExpressionKind::Template,
        3 => ExpressionKind::Identifier,
        4 => ExpressionKind::Member,
        5 => ExpressionKind::Call,
        6 => ExpressionKind::New,
        7 => ExpressionKind::Assignment,
        8 => ExpressionKind::Update,
        9 => ExpressionKind::Unary,
        10 => ExpressionKind::Binary,
        11 => ExpressionKind::Logical,
        12 => ExpressionKind::Conditional,
        13 => ExpressionKind::Arrow,
        14 => ExpressionKind::Function,
        15 => ExpressionKind::Class,
        16 => ExpressionKind::Object,
        17 => ExpressionKind::Array,
        18 => ExpressionKind::Await,
        _ => ExpressionKind::Spread,
    }
}

#[must_use]
pub const fn cfg_block_code(kind: CfgBlockKind) -> u16 {
    match kind {
        CfgBlockKind::Entry => 1,
        CfgBlockKind::Exit => 2,
        CfgBlockKind::Try => 3,
        CfgBlockKind::Then => 4,
        CfgBlockKind::Else => 5,
        CfgBlockKind::Join => 6,
        CfgBlockKind::WhileCond => 7,
        CfgBlockKind::WhileBody => 8,
        CfgBlockKind::LoopExit => 9,
        CfgBlockKind::ForCond => 10,
        CfgBlockKind::ForBody => 11,
        CfgBlockKind::ForUpdate => 12,
        CfgBlockKind::Catch => 13,
        CfgBlockKind::Finally => 14,
        CfgBlockKind::Switch => 15,
        CfgBlockKind::Case => 16,
    }
}

#[must_use]
pub const fn cfg_block_from_code(code: u16) -> CfgBlockKind {
    match code {
        1 => CfgBlockKind::Entry,
        2 => CfgBlockKind::Exit,
        3 => CfgBlockKind::Try,
        4 => CfgBlockKind::Then,
        5 => CfgBlockKind::Else,
        6 => CfgBlockKind::Join,
        7 => CfgBlockKind::WhileCond,
        8 => CfgBlockKind::WhileBody,
        9 => CfgBlockKind::LoopExit,
        10 => CfgBlockKind::ForCond,
        11 => CfgBlockKind::ForBody,
        12 => CfgBlockKind::ForUpdate,
        13 => CfgBlockKind::Catch,
        14 => CfgBlockKind::Finally,
        15 => CfgBlockKind::Switch,
        _ => CfgBlockKind::Case,
    }
}

#[must_use]
pub const fn cfg_edge_code(kind: CfgEdgeKind) -> u16 {
    match kind {
        CfgEdgeKind::Fallthrough => 1,
        CfgEdgeKind::True => 2,
        CfgEdgeKind::False => 3,
        CfgEdgeKind::Back => 4,
        CfgEdgeKind::Break => 5,
        CfgEdgeKind::Continue => 6,
        CfgEdgeKind::Return => 7,
        CfgEdgeKind::Throw => 8,
    }
}

#[must_use]
pub const fn cfg_edge_from_code(code: u16) -> CfgEdgeKind {
    match code {
        2 => CfgEdgeKind::True,
        3 => CfgEdgeKind::False,
        4 => CfgEdgeKind::Back,
        5 => CfgEdgeKind::Break,
        6 => CfgEdgeKind::Continue,
        7 => CfgEdgeKind::Return,
        8 => CfgEdgeKind::Throw,
        _ => CfgEdgeKind::Fallthrough,
    }
}
