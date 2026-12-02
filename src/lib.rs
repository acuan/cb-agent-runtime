use axum::{routing::get, Json, Router};
use serde::Serialize;

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

pub fn app() -> Router {
    Router::new().route("/health", get(health))
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "cb-agent-runtime",
        version: env!("CARGO_PKG_VERSION"),
    })
}

mod chat;
pub use chat::{app_with_chat, ChatResult};

mod agents;
mod gemini;
pub use agents::{AgentCatalog, AgentConfig};
pub use gemini::Gemini;

mod laravel;
