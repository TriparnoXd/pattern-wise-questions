//! Local server: `cargo run`, then open http://localhost:3000.
//! On Vercel the app runs from api/app.rs instead.
use pattern_wise_questions::{app, state_from_env};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().with_target(false).init();

    let state = state_from_env().await?;
    let addr = match std::env::var("PORT") {
        Ok(port) => format!("0.0.0.0:{port}"),
        Err(_) => std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into()),
    };
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on http://{addr}");
    axum::serve(listener, app(state)).await?;
    Ok(())
}
