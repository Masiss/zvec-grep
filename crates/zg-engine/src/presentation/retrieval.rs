//! Canonical text rendering for private RAG results.

use std::fmt::Write as _;

use crate::api::retrieval::RetrievalResult;

#[must_use]
// One renderer owns ordering and boundary semantics for the complete internal result.
#[allow(clippy::too_many_lines)]
pub(crate) fn render(result: &RetrievalResult) -> String {
    let mut output = String::new();
    let scope_description = if result.scope.paths.is_empty() {
        "workspace root".to_owned()
    } else {
        result
            .scope
            .paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let filter_description =
        if result.scope.filter == crate::api::context::options::QueryFilter::default() {
            String::new()
        } else {
            format!(" · filter={:?}", result.scope.filter)
        };
    let _ = writeln!(output, "Scope: {scope_description}{filter_description}");
    let _ = writeln!(
        output,
        "RAG {:?} · stop {:?} · {} passages",
        result.status,
        result.stop,
        result.passages.len()
    );
    let _ = writeln!(output, "Refresh disposition: {:?}", result.refresh);
    for observation in &result.observations {
        let _ = writeln!(
            output,
            "Observed query: {:?} · routes={:?} · freshness={} · view={} · generation={} · refresh={}",
            observation.query.chars().take(80).collect::<String>(),
            observation.routes,
            observation.freshness.as_deref().unwrap_or("unknown"),
            observation.read_view.map_or("unknown", |view| match view {
                crate::api::context::result::ContextReadView::Published => "published",
                crate::api::context::result::ContextReadView::Updating => "updating",
                crate::api::context::result::ContextReadView::Refreshed => "refreshed",
            }),
            observation.generation.as_deref().unwrap_or("unknown"),
            observation
                .refresh_disposition
                .as_deref()
                .unwrap_or("unknown")
        );
    }
    for group in &result.groups {
        let _ = writeln!(
            output,
            "{} focal=[{}] support=[{}] required=[{}] alternatives=[{}]",
            group.id,
            group.focal.join(","),
            group.supporting.join(","),
            group.required.join(","),
            group.alternatives.join(",")
        );
    }
    for link in &result.links {
        let _ = writeln!(
            output,
            "link {} -> {} kind={:?} authority={:?} disposition={:?} scope={} target={}#sha256:{}:{}-{}",
            link.from,
            link.to.as_deref().unwrap_or("omitted"),
            link.kind,
            link.authority,
            link.disposition,
            if link.scope.paths.is_empty() {
                "workspace root".to_owned()
            } else {
                link.scope
                    .paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            },
            link.target.relative_path.display(),
            link.target.source_sha256,
            link.target.start_byte,
            link.target.end_byte
        );
    }
    for passage in &result.passages {
        let range = match &passage.evidence.range {
            crate::api::context::result::ContentRange::Text {
                start_line,
                end_line,
                ..
            } => format!(
                "{}:{}-{}",
                passage.evidence.relative_path.display(),
                start_line,
                end_line
            ),
            crate::api::context::result::ContentRange::Byte {
                start_offset,
                end_offset,
            } => format!(
                "{}:bytes-{}-{}",
                passage.evidence.relative_path.display(),
                start_offset,
                end_offset
            ),
            crate::api::context::result::ContentRange::File => {
                passage.evidence.relative_path.display().to_string()
            }
        };
        let _ = writeln!(
            output,
            "--- {} · {:?} · {:?} · {} · sha256={} · ref=v{}:{}:{}-{} · held={}",
            passage.id,
            passage.role,
            passage.form,
            range,
            passage.reference.source_sha256,
            passage.reference.version,
            passage.reference.relative_path.display(),
            passage.reference.start_byte,
            passage.reference.end_byte,
            passage.held
        );
        if passage.held {
            let _ = writeln!(
                output,
                "Caller-held source revalidated; content omitted from this response."
            );
        } else {
            output.push_str(&passage.evidence.content);
            if !passage.evidence.content.ends_with('\n') {
                output.push('\n');
            }
        }
    }
    for verification in &result.verifications {
        let _ = writeln!(
            output,
            "verified={} path={} bytes={}-{}",
            verification.status == crate::api::retrieval::RetrievalVerificationStatus::Verified,
            verification.reference.relative_path.display(),
            verification.reference.start_byte,
            verification.reference.end_byte
        );
    }
    for gap in &result.gaps {
        let _ = writeln!(
            output,
            "gap {:?} subject={} {}",
            gap.reason,
            gap.subject.as_deref().unwrap_or("unspecified"),
            gap.detail
        );
    }
    let _ = writeln!(
        output,
        "work actions={} queries={} reference_checks={} candidates={} source_reads={} source_bytes={} intermediate_bytes={} retained_bytes={} output_bytes={}",
        result.usage.actions,
        result.usage.queries,
        result.usage.reference_checks,
        result.usage.candidates,
        result.usage.evidence.requests,
        result.usage.evidence.source_bytes_read,
        result.usage.intermediate_bytes,
        result.usage.retained_bytes,
        result.usage.output_bytes
    );
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::retrieval::{RetrievalGapReason, RetrievalStatus, RetrievalStopReason};

    #[test]
    fn canonical_render_keeps_boundaries_status_references_and_gaps_visible() {
        let result = RetrievalResult {
            workspace_root: "/workspace".into(),
            scope: crate::api::retrieval::RetrievalScope::default(),
            refresh: crate::api::retrieval::RetrievalRefreshDisposition::Off,
            status: RetrievalStatus::Partial,
            stop: RetrievalStopReason::CallerChoice,
            observations: Vec::new(),
            groups: vec![crate::api::retrieval::RetrievalGroup {
                id: "G1".into(),
                focal: vec!["P1".into()],
                supporting: vec!["P2".into()],
                required: vec!["P2".into()],
                alternatives: Vec::new(),
            }],
            links: vec![crate::api::retrieval::RetrievalLink {
                from: "P1".into(),
                to: Some("P2".into()),
                target: crate::api::retrieval::RetrievalReference {
                    version: 1,
                    workspace: "/workspace".into(),
                    scope: crate::api::retrieval::RetrievalScope::default(),
                    relative_path: "src/target.cs".into(),
                    source_sha256: "a".repeat(64),
                    start_byte: 10,
                    end_byte: 20,
                },
                kind: crate::api::retrieval::RetrievalLinkKind::PotentialEffect,
                authority: crate::api::retrieval::RetrievalLinkAuthority::CheckedSourceCue,
                scope: crate::api::retrieval::RetrievalScope::default(),
                disposition: crate::api::retrieval::RetrievalLinkDisposition::Included,
            }],
            passages: Vec::new(),
            verifications: Vec::new(),
            gaps: vec![crate::api::retrieval::RetrievalGap {
                subject: Some("need".into()),
                reason: RetrievalGapReason::OmittedSupport,
                detail: "source omitted".into(),
            }],
            usage: crate::api::retrieval::RetrievalUsage::default(),
        };
        let rendered = render(&result);
        assert!(rendered.contains("RAG Partial"));
        assert!(rendered.contains("required=[P2]"));
        assert!(rendered.contains("link P1 -> P2 kind=PotentialEffect"));
        assert!(rendered.contains("authority=CheckedSourceCue"));
        assert!(rendered.contains("OmittedSupport"));
    }
}
