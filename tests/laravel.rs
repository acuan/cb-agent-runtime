use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use axum::{extract::Path, http::HeaderMap, response::IntoResponse, routing::get, Json, Router};
use cb_agent_runtime::{app_with_chat, AgentCatalog};
use reqwest::StatusCode;
use serde_json::json;
use tokio::{net::TcpListener, task::JoinHandle};

async fn serve(app: Router) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, task)
}

#[tokio::test]
async fn chat_resolves_current_configuration_from_laravel() {
    let lookups = Arc::new(AtomicUsize::new(0));
    let mock = Router::new().route(
        "/api/internal/agents/{id}",
        get({
            let lookups = Arc::clone(&lookups);
            move |Path(id): Path<String>, headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer servicio-laravel");
                assert_eq!(headers["accept"], "application/json");
                let call = lookups.fetch_add(1, Ordering::Relaxed);
                match id.as_str() {
                    "recepcion" => Json(json!({
                        "id": id,
                        "model": format!("modelo-{call}"),
                        "instructions": format!("Instrucción {call}")
                    }))
                    .into_response(),
                    "desconocido" => StatusCode::NOT_FOUND.into_response(),
                    "invalido" => Json(json!({
                        "id": "otra-configuracion", "model": "modelo", "instructions": "Hola"
                    }))
                    .into_response(),
                    _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                }
            }
        }),
    );
    let (laravel_url, laravel_task) = serve(mock).await;
    let catalog = AgentCatalog::from_laravel(
        "modelo-base".into(),
        &laravel_url,
        "servicio-laravel".into(),
    )
    .unwrap();
    let token = "a".repeat(64);
    let calls = Arc::new(AtomicUsize::new(0));
    let app = app_with_chat(token.clone(), catalog, {
        let calls = Arc::clone(&calls);
        move |agent, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            async move {
                Ok(format!(
                    "{} {}",
                    agent.model,
                    agent.instructions.unwrap_or_default()
                ))
            }
        }
    })
    .unwrap();
    let (runtime_url, runtime_task) = serve(app).await;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(7))
        .build()
        .unwrap();
    let chat = || client.post(format!("{runtime_url}/chat"));

    let denied = chat()
        .json(&json!({"agent_id":"recepcion","message":"Hola"}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(lookups.load(Ordering::Relaxed), 0);

    for call in 0..2 {
        let response = chat()
            .bearer_auth(&token)
            .json(&json!({"agent_id":"recepcion","message":"Hola"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.json::<serde_json::Value>().await.unwrap()["reply"],
            format!("modelo-{call} Instrucción {call}")
        );
    }

    for (id, status) in [
        ("desconocido", StatusCode::NOT_FOUND),
        ("invalido", StatusCode::BAD_GATEWAY),
        ("caido", StatusCode::BAD_GATEWAY),
        ("../recepcion", StatusCode::NOT_FOUND),
    ] {
        let response = chat()
            .bearer_auth(&token)
            .json(&json!({"agent_id":id,"message":"Hola"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
    assert_eq!(lookups.load(Ordering::Relaxed), 5);
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    let default = chat()
        .bearer_auth(&token)
        .json(&json!({"message":"Hola"}))
        .send()
        .await
        .unwrap();
    assert_eq!(default.status(), StatusCode::OK);
    assert_eq!(
        default.json::<serde_json::Value>().await.unwrap()["reply"],
        "modelo-base "
    );
    assert_eq!(lookups.load(Ordering::Relaxed), 5);

    runtime_task.abort();
    laravel_task.abort();
}
