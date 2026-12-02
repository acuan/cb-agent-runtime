use cb_agent_runtime::{app_with_chat, AgentCatalog, Gemini};
use std::{env, error::Error, net::SocketAddr};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let gemini_api_key =
        env::var("GEMINI_API_KEY").map_err(|_| "Falta configurar la variable GEMINI_API_KEY")?;

    let gemini_model =
        env::var("GEMINI_MODEL").map_err(|_| "Falta configurar la variable GEMINI_MODEL")?;

    let catalog = match (
        env::var_os("CB_RUNTIME_LARAVEL_URL"),
        env::var_os("CB_RUNTIME_LARAVEL_TOKEN"),
    ) {
        (Some(url), Some(token)) => {
            if env::var_os("CB_RUNTIME_AGENTS_FILE").is_some() {
                return Err("Configura Laravel o CB_RUNTIME_AGENTS_FILE para los agentes".into());
            }
            AgentCatalog::from_laravel(
                gemini_model,
                url.to_str().ok_or("CB_RUNTIME_LARAVEL_URL inválida")?,
                token
                    .into_string()
                    .map_err(|_| "CB_RUNTIME_LARAVEL_TOKEN inválido")?,
            )?
        }
        (None, None) => {
            let json = env::var_os("CB_RUNTIME_AGENTS_FILE")
                .map(std::fs::read_to_string)
                .transpose()?;
            AgentCatalog::new(gemini_model, json.as_deref())?
        }
        _ => {
            return Err("Configura CB_RUNTIME_LARAVEL_URL y CB_RUNTIME_LARAVEL_TOKEN juntos".into())
        }
    };
    let gemini = Gemini::new(gemini_api_key);

    let token = env::var("CB_RUNTIME_CHAT_TOKEN")
        .map_err(|_| "Falta configurar la variable CB_RUNTIME_CHAT_TOKEN")?;
    let app = app_with_chat(token, catalog, move |agent, message| {
        let gemini = gemini.clone();
        async move { gemini.reply(agent, message).await }
    })?;

    let address: SocketAddr = env::var("CB_RUNTIME_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()?;
    let listener = TcpListener::bind(address).await?;
    tracing::info!(address = %listener.local_addr()?, "CB Agent Runtime listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("Shutdown requested"),
        Err(error) => tracing::error!(%error, "Failed to listen for shutdown signal"),
    }
}
