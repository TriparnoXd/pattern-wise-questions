//! Vercel entry point. vercel.json rewrites every path to this function,
//! which runs the same axum router as the local server.
use pattern_wise_questions::{app, state_from_env};
use tower::ServiceBuilder;
use vercel_runtime::{Error, axum::VercelLayer, run};

#[tokio::main]
async fn main() -> Result<(), Error> {
    tracing_subscriber::fmt()
        .with_target(false)
        .without_time()
        .init();
    let state = state_from_env().await.map_err(|e| {
        tracing::error!("startup failed: {e:#}");
        Error::from(format!("startup failed: {e:#}"))
    })?;
    let service = ServiceBuilder::new()
        .layer(VercelLayer::new())
        .service(app(state));
    run(service).await
}
