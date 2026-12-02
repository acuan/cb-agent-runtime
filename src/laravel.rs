use std::time::Duration;

use axum::http::StatusCode;
use reqwest::{redirect::Policy, Client, Url};

use crate::agents::{AgentConfig, AgentDefinition, AgentLookup};

const BAD_RESPONSE: (StatusCode, &str) = (
    StatusCode::BAD_GATEWAY,
    "Laravel no devolvió una configuración de agente válida",
);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

pub(crate) struct LaravelAgents {
    endpoint: Url,
    token: String,
    client: Client,
}

impl LaravelAgents {
    pub(crate) fn new(base_url: &str, token: String) -> Result<Self, String> {
        let base = Url::parse(base_url).map_err(|_| "CB_RUNTIME_LARAVEL_URL inválida")?;
        let loopback = matches!(base.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
        if base.host_str().is_none()
            || !(base.scheme() == "https" || (base.scheme() == "http" && loopback))
            || !base.username().is_empty()
            || base.password().is_some()
            || base.path() != "/"
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err("CB_RUNTIME_LARAVEL_URL debe ser un origen HTTPS o HTTP local".into());
        }
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("CB_RUNTIME_LARAVEL_TOKEN inválido".into());
        }

        let endpoint = base
            .join("/api/internal/agents/")
            .map_err(|_| "URL de agentes inválida")?;
        let client = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| "No se pudo inicializar el cliente de Laravel")?;
        Ok(Self {
            endpoint,
            token,
            client,
        })
    }

    pub(crate) async fn resolve(&self, id: &str) -> AgentLookup {
        let mut url = self.endpoint.clone();
        url.path_segments_mut()
            .expect("URL HTTP")
            .pop_if_empty()
            .push(id);
        let mut response = self
            .client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    (
                        StatusCode::GATEWAY_TIMEOUT,
                        "Laravel excedió el tiempo de respuesta",
                    )
                } else {
                    (StatusCode::BAD_GATEWAY, "No se pudo consultar Laravel")
                }
            })?;

        match response.status() {
            StatusCode::NOT_FOUND => return Ok(None),
            StatusCode::OK => {}
            status => {
                tracing::warn!(%status, "Laravel rechazó la consulta de agente");
                return Err(BAD_RESPONSE);
            }
        }

        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            if error.is_timeout() {
                (
                    StatusCode::GATEWAY_TIMEOUT,
                    "Laravel excedió el tiempo de respuesta",
                )
            } else {
                BAD_RESPONSE
            }
        })? {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return Err(BAD_RESPONSE);
            }
            body.extend_from_slice(&chunk);
        }
        let definition: AgentDefinition =
            serde_json::from_slice(&body).map_err(|_| BAD_RESPONSE)?;
        if definition.id != id || !definition.is_valid() {
            return Err(BAD_RESPONSE);
        }

        Ok(Some(AgentConfig {
            model: definition.model,
            instructions: Some(definition.instructions),
        }))
    }
}
