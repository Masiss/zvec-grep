//! Experimental unified analysis profile facade (Phase 10).
//!
//! Profiles select the required analysis level. Outline mode runs the
//! streaming frontend path and skips bodies without tokenizing a full token
//! vector or constructing deep facts. Deeper profiles dispatch to the deep
//! fact engine with the requested capability set.

use code_facts::{AnalysisOptions, AnalysisResult, Profile as FactsProfile, Representation};
use code_frontend::ParseResult;

/// Analysis level requested by a consumer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Outline,
    References,
    Operations,
    ControlFlow,
    Full,
}

impl Profile {
    #[must_use]
    pub const fn lower(self) -> Option<FactsProfile> {
        match self {
            Self::Outline => None,
            Self::References => Some(FactsProfile::References),
            Self::Operations => Some(FactsProfile::Operations),
            Self::ControlFlow => Some(FactsProfile::ControlFlow),
            Self::Full => Some(FactsProfile::Full),
        }
    }
}

/// Profile-specific output preserving each contract without lossy projection.
#[derive(Clone, Debug, PartialEq)]
pub enum UnifiedResult {
    Outline(ParseResult),
    Facts(AnalysisResult),
}

/// Execute the requested analysis profile.
///
/// Outline mode never enters the deep fact parser/resolver/CFG pipeline.
#[must_use]
pub fn analyze(source: &str, profile: Profile) -> UnifiedResult {
    match profile.lower() {
        None => UnifiedResult::Outline(code_frontend::parse_js_outline(source)),
        Some(facts_profile) => {
            let options = AnalysisOptions {
                profile: facts_profile,
                representation: Representation::Direct,
            };
            UnifiedResult::Facts(code_facts::analyze(source, options))
        }
    }
}
