use std::{future::Future, sync::Arc};

use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

use crate::{AgentCatalog, AgentConfig};

pub type ChatResult = Result<String, (StatusCode, &'static str)>;

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_MESSAGE_BYTES: usize = 8 * 1024;
const MAX_IN_FLIGHT: usize = 8;

struct ChatAccess {
    token: String,
    permits: Semaphore,
}

#[derive(Deserialize)]
struct ChatRequest {
    message: String,
    agent_id: Option<String>,
}

#[derive(Serialize)]
struct ChatResponse {
    reply: String,
}

/// Builds the production router with a replaceable chat backend.
pub fn app_with_chat<F, Fut>(
    token: String,
    catalog: AgentCatalog,
    reply: F,
) -> Result<Router, &'static str>
where
    F: Fn(AgentConfig, String) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = ChatResult> + Send + 'static,
{
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("CB_RUNTIME_CHAT_TOKEN debe contener exactamente 64 caracteres hexadecimales");
    }

    let access = Arc::new(ChatAccess {
        token,
        permits: Semaphore::new(MAX_IN_FLIGHT),
    });
    let catalog = Arc::new(catalog);
    let routes = Router::new()
        .route(
            "/chat",
            post(move |Json(request): Json<ChatRequest>| async move {
                if request.message.trim().is_empty() || request.message.len() > MAX_MESSAGE_BYTES {
                    return Err((StatusCode::BAD_REQUEST, "Mensaje vacío o demasiado largo"));
                }

                let agent = catalog
                    .resolve(request.agent_id.as_deref())
                    .await?
                    .ok_or((StatusCode::NOT_FOUND, "Agente desconocido"))?;
                let reply = reply(agent, request.message).await?;
                Ok(Json(ChatResponse { reply }))
            }),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn_with_state(access, authorize_chat));

    Ok(crate::app().merge(routes))
}

async fn authorize_chat(
    State(access): State<Arc<ChatAccess>>,
    request: Request,
    next: Next,
) -> Response {
    let mut headers = request.headers().get_all(header::AUTHORIZATION).iter();
    let token = headers
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token);

    if headers.next().is_some()
        || !token.is_some_and(|token| bool::from(token.as_bytes().ct_eq(access.token.as_bytes())))
    {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }

    let Ok(_permit) = access.permits.try_acquire() else {
        return (StatusCode::TOO_MANY_REQUESTS, "Chat ocupado").into_response();
    };

    next.run(request).await
}
