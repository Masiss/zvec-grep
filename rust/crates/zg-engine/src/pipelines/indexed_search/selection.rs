//! One resolved selection policy per request.
//!
//! Every `ZVEC_RAG_*` switch is read here, once, with strict values: `1`/`true`/`yes`/`on` enable,
//! `0`/`false`/`no`/`off` and any other value disable. Presence alone no longer enables a switch,
//! so `ZVEC_RAG_FRAGMENT_FLOW=0` cannot turn fragment flow on. Layer prerequisites are resolved
//! here as observable warnings instead of silent no-ops.

use std::env;

pub(crate) const DEFAULT_ITEM_BUDGET: usize = 64;
pub(crate) const DEFAULT_BYTE_BUDGET: usize = 24 * 1024;

/// Which selector family the request uses.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SelectionMode {
    /// Ordinary indexed search: per-group ranking, no byte budget.
    #[default]
    Legacy,
    /// Rank-sorted fill with a byte budget.
    BudgetSelect,
    /// Full-fragment term-coverage selector (exclusive).
    Coverage,
    /// Fragment recovery over the candidate pool (TES, facets, reserves).
    Fragment,
}

/// Strict value parse for one environment switch.
///
/// Returns `None` when the variable is unset or the value is not a recognised boolean, so callers
/// can warn about an ambiguous value instead of guessing.
pub(crate) fn parse_flag(value: Option<&str>) -> Option<bool> {
    let value = value?.trim().to_ascii_lowercase();
    match value.as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" | "" => Some(false),
        _ => None,
    }
}

/// Reads one switch strictly; an unreadable value is disabled.
pub(crate) fn flag(name: &str) -> bool {
    match env::var(name) {
        Err(_) => false,
        Ok(raw) => match parse_flag(Some(raw.as_str())) {
            Some(value) => value,
            None => {
                tracing::warn!(
                    variable = name,
                    value = raw,
                    "ignoring unrecognised boolean switch"
                );
                false
            }
        },
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SelectionPolicy {
    pub mode: SelectionMode,
    pub fragment_flow: bool,
    pub fragment_relevance: bool,
    pub rank_only: bool,
    pub entity_continuation: bool,
    pub path_facet_reserve: bool,
    pub facet_source_completion: bool,
    pub targeted_evidence: bool,
    pub answerability_reserve: bool,
    /// E10 per-file delivered-window cap; `None` keeps the rank-depth-first pack.
    pub per_file_cap: Option<usize>,
    pub item_budget: usize,
    pub byte_budget: usize,
    /// Optional lower byte cap for the coverage selector only.
    pub coverage_byte_cap: Option<usize>,
    pub warnings: Vec<&'static str>,
}

impl SelectionPolicy {
    pub(crate) fn from_env() -> Self {
        Self::from_lookup(|name| env::var(name).ok())
    }

    /// Pure builder used by tests: `lookup` returns the raw value for a name.
    pub(crate) fn from_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Self {
        let read = |lookup: &mut dyn FnMut(&str) -> Option<String>, name: &str| -> bool {
            let Some(raw) = lookup(name) else {
                return false;
            };
            match parse_flag(Some(raw.as_str())) {
                Some(value) => value,
                None => {
                    tracing::warn!(
                        variable = name,
                        value = raw,
                        "ignoring unrecognised boolean switch"
                    );
                    false
                }
            }
        };
        let number = |lookup: &mut dyn FnMut(&str) -> Option<String>,
                      name: &str|
         -> Option<usize> {
            match lookup(name).as_deref() {
                None => None,
                Some(raw) => match raw.trim().parse::<usize>() {
                    Ok(value) => Some(value),
                    Err(_) => {
                        tracing::warn!(variable = name, value = raw, "ignoring unparsable number");
                        None
                    }
                },
            }
        };

        let query_coverage_select = read(&mut lookup, "ZVEC_RAG_QUERY_COVERAGE_SELECT");
        let fragment_relevance = read(&mut lookup, "ZVEC_RAG_FRAGMENT_RELEVANCE");
        let fragment_select_v2 = read(&mut lookup, "ZVEC_RAG_FRAGMENT_SELECT_V2");
        let budget_select = read(&mut lookup, "ZVEC_RAG_BUDGET_SELECT");
        let fragment_flow = read(&mut lookup, "ZVEC_RAG_FRAGMENT_FLOW");
        let rank_only = read(&mut lookup, "ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY");
        let entity_continuation = read(&mut lookup, "ZVEC_RAG_ENTITY_CONTINUATION");
        let path_facet_reserve = read(&mut lookup, "ZVEC_RAG_PATH_FACET_RESERVE");
        let facet_source_completion = read(&mut lookup, "ZVEC_RAG_FACET_SOURCE_COMPLETION");
        let targeted_evidence = read(&mut lookup, "ZVEC_RAG_TARGETED_EVIDENCE");
        let answerability_reserve = read(&mut lookup, "ZVEC_RAG_ANSWERABILITY_RESERVE");
        let item_budget =
            number(&mut lookup, "ZVEC_RAG_ITEM_BUDGET").unwrap_or(DEFAULT_ITEM_BUDGET);
        let byte_budget =
            number(&mut lookup, "ZVEC_RAG_BYTE_BUDGET").unwrap_or(DEFAULT_BYTE_BUDGET);
        let coverage_byte_cap = number(&mut lookup, "ZVEC_RAG_SELECT_BYTE_CAP");
        let per_file_cap = match lookup("ZVEC_RAG_PER_FILE_CAP").as_deref() {
            None => None,
            Some(raw) => match raw.trim().parse::<usize>() {
                Ok(0) => {
                    tracing::warn!(
                        variable = "ZVEC_RAG_PER_FILE_CAP",
                        value = raw,
                        "per-file cap 0 disables the cap"
                    );
                    None
                }
                Ok(cap) => Some(cap),
                Err(_) => {
                    tracing::warn!(
                        variable = "ZVEC_RAG_PER_FILE_CAP",
                        value = raw,
                        "ignoring unparsable number"
                    );
                    None
                }
            },
        };

        let relevance = fragment_relevance || fragment_select_v2;
        let mode = if query_coverage_select {
            SelectionMode::Coverage
        } else if relevance {
            SelectionMode::Fragment
        } else if budget_select {
            SelectionMode::BudgetSelect
        } else {
            SelectionMode::Legacy
        };

        let mut warnings = Vec::new();
        if answerability_reserve && !relevance {
            warnings.push(
                "ZVEC_RAG_ANSWERABILITY_RESERVE has no effect without \
                 ZVEC_RAG_FRAGMENT_RELEVANCE or ZVEC_RAG_FRAGMENT_SELECT_V2",
            );
        }
        if facet_source_completion && !fragment_flow {
            warnings.push(
                "ZVEC_RAG_FACET_SOURCE_COMPLETION has no effect without ZVEC_RAG_FRAGMENT_FLOW",
            );
        }
        if targeted_evidence
            && (entity_continuation || path_facet_reserve || facet_source_completion)
        {
            warnings.push(
                "ZVEC_RAG_TARGETED_EVIDENCE runs exclusively: entity continuation and facet \
                 layers are ignored",
            );
        }
        if query_coverage_select && mode != SelectionMode::Coverage {
            warnings.push("ZVEC_RAG_QUERY_COVERAGE_SELECT must own the selector");
        }
        if coverage_byte_cap.is_some() && !query_coverage_select {
            warnings
                .push("ZVEC_RAG_SELECT_BYTE_CAP only applies to ZVEC_RAG_QUERY_COVERAGE_SELECT");
        }

        Self {
            mode,
            fragment_flow,
            fragment_relevance: relevance,
            rank_only,
            entity_continuation,
            path_facet_reserve,
            facet_source_completion,
            targeted_evidence,
            answerability_reserve: answerability_reserve && relevance,
            per_file_cap,
            item_budget,
            byte_budget,
            coverage_byte_cap,
            warnings,
        }
    }

    /// Layer options for `fragment_recovery::select`; only meaningful in [`SelectionMode::Fragment`].
    pub(super) fn recovery(&self) -> Option<super::fragment_recovery::RecoveryOptions> {
        (self.mode == SelectionMode::Fragment).then(|| super::fragment_recovery::RecoveryOptions {
            entity_continuation: self.entity_continuation,
            path_facet_reserve: self.path_facet_reserve,
            facet_source_completion: self.facet_source_completion,
            targeted_evidence: self.targeted_evidence,
            answerability_reserve: self.answerability_reserve,
        })
    }

    /// Byte cap for the coverage selector, clamped to the request budget.
    pub(crate) fn coverage_byte_cap(&self) -> usize {
        self.coverage_byte_cap
            .map_or(self.byte_budget, |cap| cap.min(self.byte_budget))
    }

    pub(crate) fn log_warnings(&self) {
        for warning in &self.warnings {
            tracing::warn!(selection = warning, "selection policy");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(pairs: &[(&str, &str)]) -> SelectionPolicy {
        SelectionPolicy::from_lookup(|name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn strict_values_replace_presence_semantics() {
        assert!(!policy(&[("ZVEC_RAG_FRAGMENT_FLOW", "0")]).fragment_flow);
        assert!(policy(&[("ZVEC_RAG_FRAGMENT_FLOW", "1")]).fragment_flow);
        assert!(policy(&[("ZVEC_RAG_FRAGMENT_FLOW", "true")]).fragment_flow);
        assert!(!policy(&[("ZVEC_RAG_FRAGMENT_FLOW", "maybe")]).fragment_flow);
        assert!(!policy(&[]).fragment_flow);
    }

    #[test]
    fn mode_precedence_matches_the_previous_ladder() {
        assert_eq!(policy(&[]).mode, SelectionMode::Legacy);
        assert_eq!(
            policy(&[("ZVEC_RAG_BUDGET_SELECT", "1")]).mode,
            SelectionMode::BudgetSelect
        );
        assert_eq!(
            policy(&[("ZVEC_RAG_FRAGMENT_RELEVANCE", "1")]).mode,
            SelectionMode::Fragment
        );
        assert_eq!(
            policy(&[
                ("ZVEC_RAG_FRAGMENT_RELEVANCE", "1"),
                ("ZVEC_RAG_QUERY_COVERAGE_SELECT", "1")
            ])
            .mode,
            SelectionMode::Coverage
        );
    }

    #[test]
    fn prerequisites_are_reported_and_not_silently_ignored() {
        let p = policy(&[("ZVEC_RAG_ANSWERABILITY_RESERVE", "1")]);
        assert!(!p.answerability_reserve);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("ANSWERABILITY_RESERVE"))
        );

        let p = policy(&[
            ("ZVEC_RAG_FRAGMENT_RELEVANCE", "1"),
            ("ZVEC_RAG_ANSWERABILITY_RESERVE", "1"),
        ]);
        assert!(p.answerability_reserve);
        assert!(p.warnings.is_empty());

        let p = policy(&[("ZVEC_RAG_FACET_SOURCE_COMPLETION", "1")]);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("FACET_SOURCE_COMPLETION"))
        );

        let p = policy(&[
            ("ZVEC_RAG_FRAGMENT_RELEVANCE", "1"),
            ("ZVEC_RAG_TARGETED_EVIDENCE", "1"),
            ("ZVEC_RAG_ENTITY_CONTINUATION", "1"),
        ]);
        assert!(p.warnings.iter().any(|w| w.contains("exclusively")));
    }

    #[test]
    fn budgets_default_and_clamp() {
        let p = policy(&[]);
        assert_eq!(p.item_budget, DEFAULT_ITEM_BUDGET);
        assert_eq!(p.byte_budget, DEFAULT_BYTE_BUDGET);
        let p = policy(&[
            ("ZVEC_RAG_BYTE_BUDGET", "8192"),
            ("ZVEC_RAG_SELECT_BYTE_CAP", "999999"),
        ]);
        assert_eq!(p.coverage_byte_cap(), 8192);
    }
}
