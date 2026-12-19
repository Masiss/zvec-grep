//! Settles deferred maintenance for an idle workspace index.
//!
//! Usage: maintain <workspace-root>

fn main() {
    let root = std::env::args()
        .nth(1)
        .expect("usage: maintain <workspace-root>");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async move {
        zg_engine::ZvecGrep::new()
            .maintain(root.into())
            .await
            .expect("maintain");
    });
}
