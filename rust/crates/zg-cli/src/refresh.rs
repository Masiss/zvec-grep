//! Refresh-policy resolution for context queries.
//!
//! Split out of `lib.rs`: this is engine-facing policy (how a CLI refresh
//! request maps onto the engine `RefreshPolicy` for a transport mode) that
//! happens to live in the CLI crate because `ClientMode` is a CLI concept.

use zg_engine::api::context::options::ContextOptions;

use crate::{ClientMode, RefreshMode};

/// Applies refresh semantics after automatic transport selection.
pub fn finalize_refresh(request: &mut ContextOptions, server: bool) {
    use zg_engine::api::context::options::RefreshPolicy;
    if !server && request.refresh == Some(RefreshPolicy::Background) {
        request.refresh = Some(RefreshPolicy::Off);
        request.auto_update = false;
    }
}


pub(crate) fn context_refresh_policy(
    mode: ClientMode,
    refresh: Option<RefreshMode>,
) -> zg_engine::api::context::options::RefreshPolicy {
    use zg_engine::api::context::options::RefreshPolicy;
    if mode == ClientMode::Direct && matches!(refresh, Some(RefreshMode::Background)) {
        eprintln!(
            "Warning: --refresh background is unavailable in direct mode; falling back to off"
        );
    }
    match (mode, refresh) {
        (_, Some(RefreshMode::Wait)) => RefreshPolicy::Wait,
        (ClientMode::Direct, _) | (_, Some(RefreshMode::Off)) => RefreshPolicy::Off,
        _ => RefreshPolicy::Background,
    }
}

