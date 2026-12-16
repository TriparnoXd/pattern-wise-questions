use pattern_wise_questions::{AppState, Config, app, connect_db, data::Questions};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().with_target(false).init();

    let config = Config::from_env()?;
    if !config.google_configured() {
        tracing::warn!(
            "GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET not set: email/password member login is active, while Google sign-in is disabled until configured"
        );
    }
    if config.dev_login {
        tracing::warn!(
            "DEV_LOGIN is on: anyone who can reach this server can sign in as the dev user"
        );
    }

    let db_url =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite://tracker.db?mode=rwc".into());
    let db = connect_db(&db_url).await?;
    let questions = Questions::load()?;
    tracing::info!(
        "loaded {} questions in {} patterns",
        questions.total(),
        questions.catalog.patterns.len()
    );

    let state = AppState {
        db,
        config: Arc::new(config),
        questions: Arc::new(questions),
        http: reqwest::Client::builder()
            .user_agent("pattern-wise-questions")
            .timeout(std::time::Duration::from_secs(15))
            .build()?,
    };

    let addr = match std::env::var("PORT") {
        Ok(port) => format!("0.0.0.0:{port}"),
        Err(_) => std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into()),
    };
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on http://{addr}");
    axum::serve(listener, app(state)).await?;
    Ok(())
}
