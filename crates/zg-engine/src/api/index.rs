//! Types used by [`crate::ZvecGrep::index`].

pub use options::IndexOptions;
pub use result::IndexResult;

/// Read-only model choices for interactive index creation.
pub mod setup;

/// Input types for [`crate::ZvecGrep::index`].
pub mod options;

/// Progress values emitted while [`crate::ZvecGrep::index`] is running.
pub mod progress;

/// Result types returned by [`crate::ZvecGrep::index`].
pub mod result;

#[cfg(test)]
mod tests {
    use tokio_util::sync::CancellationToken;

    use super::{IndexOptions, progress::IndexProgressReporter};

    #[test]
    fn index_progress_reporter_is_runtime_only() {
        let request = IndexOptions {
            root: Some("/workspace".into()),
            on_progress: Some(IndexProgressReporter::new(|_| {})),
            signal: Some(CancellationToken::new()),
            ..IndexOptions::default()
        };

        let encoded = serde_json::to_string(&request).expect("index request should serialize");
        assert!(!encoded.contains("on_progress"));
        assert!(!encoded.contains("signal"));
        let decoded: IndexOptions =
            serde_json::from_str(&encoded).expect("index request should deserialize");
        assert!(decoded.on_progress.is_none());
        assert!(decoded.signal.is_none());
        assert_eq!(decoded.root, request.root);
    }

    #[test]
    fn rejects_removed_content_routing_in_index_requests() {
        for routes in [
            serde_json::json!({}),
            serde_json::json!({"text": "local/model"}),
        ] {
            let mut request = serde_json::to_value(IndexOptions::default()).expect("index request");
            assert!(request.get("embedding_routes").is_none());
            request["embedding_routes"] = routes;
            let error =
                serde_json::from_value::<IndexOptions>(request).expect_err("removed routing");
            assert!(error.to_string().contains("embedding_routes"));
        }
    }

    #[test]
    fn rejects_requests_with_the_removed_roots_field() {
        let mut request = serde_json::to_value(IndexOptions::default()).expect("index request");
        request["roots"] = serde_json::json!([{"path": "src"}]);
        let error = serde_json::from_value::<IndexOptions>(request).expect_err("legacy root list");
        assert!(error.to_string().contains("roots"));
    }
}
