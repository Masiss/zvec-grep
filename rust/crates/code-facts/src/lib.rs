mod cfg;
pub mod events;
pub mod evidence;
pub mod intern;
pub mod lexer;
mod parser;
mod resolver;
pub mod sink;
pub mod types;
pub mod validate;

pub use events::{Capabilities, Event};
pub use evidence::{Evidence, LineIndex, hydrate_evidence};
pub use intern::NameInterner;
pub use types::*;
pub use validate::{is_valid, validate_facts};

use events::EV_STRUCT;
use resolver::Resolver;
use sink::EventBuffer;

pub const MAX_SOURCE_BYTES: usize = u32::MAX as usize;

/// Analyze a TypeScript/JavaScript source unit under the requested profile and
/// representation. The engine is independent of `code-outline`.
pub fn analyze(source: &str, options: AnalysisOptions) -> AnalysisResult {
    let identity = source_identity(source);
    let len = source.len();
    if len > MAX_SOURCE_BYTES {
        return AnalysisResult {
            profile: options.profile,
            representation: options.representation,
            source: identity,
            facts: Facts::default(),
            diagnostics: vec![DiagnosticFact {
                kind: DiagnosticKind::RecursionLimit,
                span: Span::new(u32::MAX, u32::MAX),
            }],
            stats: AnalysisStats::default(),
        };
    }
    if options.profile == Profile::Outline {
        return analyze_outline(source, options, identity);
    }
    let caps = Capabilities::for_profile(options.profile);
    match options.representation {
        Representation::Direct => {
            let mut resolver = Resolver::new(source, caps);
            let lex = lexer::tokenize(source);
            let out = {
                let parser = parser::Parser::new(source, lex, &mut resolver, caps, false, false);
                parser.parse()
            };
            let facts = resolver.finish();
            build_result(options, identity, facts, out, 0, 0)
        }
        Representation::EventStream | Representation::SelectiveIr => {
            let emit_structure = options.representation == Representation::EventStream;
            let mut buf = EventBuffer::new();
            let lex = lexer::tokenize(source);
            let parser = parser::Parser::new(source, lex, &mut buf, caps, false, emit_structure);
            let out = parser.parse();
            let intermediate_events = buf.len() as u64;
            let intermediate_bytes = buf.bytes() as u64;
            let mut resolver = Resolver::new(source, caps);
            for event in buf.events {
                if event.kind != EV_STRUCT {
                    resolver.consume(event);
                }
            }
            let facts = resolver.finish();
            build_result(
                options,
                identity,
                facts,
                out,
                intermediate_events,
                intermediate_bytes,
            )
        }
    }
}

fn analyze_outline(
    source: &str,
    options: AnalysisOptions,
    identity: SourceIdentity,
) -> AnalysisResult {
    let mut caps = Capabilities::none();
    caps.declarations = true;
    let mut resolver = Resolver::new(source, caps);
    let lex = lexer::tokenize(source);
    let out = {
        let parser = parser::Parser::new(source, lex, &mut resolver, caps, true, false);
        parser.parse()
    };
    let facts = resolver.finish();
    build_result(options, identity, facts, out, 0, 0)
}

fn build_result(
    options: AnalysisOptions,
    identity: SourceIdentity,
    facts: Facts,
    out: parser::ParseOutput,
    intermediate_events: u64,
    intermediate_bytes: u64,
) -> AnalysisResult {
    let semantic_events = out.events_emitted.saturating_sub(0);
    AnalysisResult {
        profile: options.profile,
        representation: options.representation,
        source: identity,
        facts,
        diagnostics: out.diagnostics,
        stats: AnalysisStats {
            input_bytes: identity.len as u64,
            tokens: out.tokens,
            semantic_events,
            intermediate_events,
            intermediate_bytes,
            intermediate_event_size: std::mem::size_of::<Event>() as u64,
            max_depth: out.max_depth,
            diagnostics: out.diagnostic_count,
            halted: out.halted,
        },
    }
}
