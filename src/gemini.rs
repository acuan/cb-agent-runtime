use axum::http::StatusCode;
use serde_json::{json, Value};

use crate::{AgentConfig, ChatResult};

impl Gemini {
    pub fn new(api_key: String) -> Self {
        Self {
            api_key,
            http_client: reqwest::Client::new(),
        }
    }

    pub async fn reply(&self, agent: AgentConfig, message: String) -> ChatResult {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            agent.model
        );

        let response = self
            .http_client
            .post(url)
            .header("x-goog-api-key", self.api_key.as_str())
            .timeout(std::time::Duration::from_secs(30))
            .json(&request_body(agent.instructions.as_deref(), &message))
            .send()
            .await
            .map_err(|_| (StatusCode::BAD_GATEWAY, "No se pudo conectar con Gemini"))?;

        if !response.status().is_success() {
            tracing::warn!(status = %response.status(), "Gemini rechazó la petición");
            return Err((StatusCode::BAD_GATEWAY, "Gemini rechazó la petición"));
        }

        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|_| (StatusCode::BAD_GATEWAY, "Gemini devolvió JSON inválido"))?;

        let reply = body["candidates"][0]["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["thought"].as_bool() != Some(true))
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("");

        if reply.trim().is_empty() {
            return Err((StatusCode::BAD_GATEWAY, "Gemini no devolvió texto"));
        }

        Ok(reply)
    }
}

#[derive(Clone)]
pub struct Gemini {
    api_key: String,
    http_client: reqwest::Client,
}

fn request_body(instructions: Option<&str>, message: &str) -> Value {
    let mut body = json!({"contents": [{"parts": [{"text": message}]}]});
    if let Some(instructions) = instructions {
        body["systemInstruction"] = json!({"parts": [{"text": instructions}]});
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_instructions_separate_from_user_message() {
        let body = request_body(Some("Responde como recepción"), "Hola");
        assert_eq!(
            body["systemInstruction"]["parts"][0]["text"],
            "Responde como recepción"
        );
        assert_eq!(body["contents"][0]["parts"][0]["text"], "Hola");
        assert!(request_body(None, "Hola")
            .get("systemInstruction")
            .is_none());
    }
}
