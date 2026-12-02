use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use cb_agent_runtime::{app_with_chat, AgentCatalog};
use reqwest::StatusCode;
use tokio::net::TcpListener;

#[tokio::test]
async fn chat_requires_authentication_before_calling_backend() {
    let token = "a".repeat(64);
    let calls = Arc::new(AtomicUsize::new(0));
    let catalog = AgentCatalog::new(
        "modelo-base".into(),
        Some(
            r#"[
        {"id":"recepcion","model":"modelo-a","instructions":"Agenda citas"},
        {"id":"cobranza","model":"modelo-b","instructions":"Consulta pagos"}
    ]"#,
        ),
    )
    .unwrap();
    let app = app_with_chat(token.clone(), catalog, {
        let calls = Arc::clone(&calls);
        move |agent, message| {
            calls.fetch_add(1, Ordering::Relaxed);
            async move {
                if message == "simular fallo" {
                    return Err((
                        axum::http::StatusCode::BAD_GATEWAY,
                        "Proveedor no disponible",
                    ));
                }
                Ok(format!(
                    "{}: {}: {message}",
                    agent.model,
                    agent.instructions.as_deref().unwrap_or("sin instrucciones")
                ))
            }
        }
    })
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();

    for credential in [None, Some("b".repeat(64))] {
        let request = client.post(format!("{base}/chat")).body("invalid JSON");
        let request = match credential {
            Some(credential) => request.bearer_auth(credential),
            None => request,
        };
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
    }

    let invalid = client
        .post(format!("{base}/chat"))
        .bearer_auth(&token)
        .json(&serde_json::json!({"message": "  "}))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    let response = client
        .post(format!("{base}/chat"))
        .bearer_auth(&token)
        .json(&serde_json::json!({"message": "Hola"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.json::<serde_json::Value>().await.unwrap(),
        serde_json::json!({"reply": "modelo-base: sin instrucciones: Hola"})
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    for (id, expected) in [
        ("recepcion", "modelo-a: Agenda citas: Hola"),
        ("cobranza", "modelo-b: Consulta pagos: Hola"),
    ] {
        let response = client
            .post(format!("{base}/chat"))
            .bearer_auth(&token)
            .json(&serde_json::json!({"message": "Hola", "agent_id": id}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.json::<serde_json::Value>().await.unwrap()["reply"],
            expected
        );
    }

    let unknown = client
        .post(format!("{base}/chat"))
        .bearer_auth(&token)
        .json(&serde_json::json!({"message": "Hola", "agent_id": "desconocido"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
    assert_eq!(calls.load(Ordering::Relaxed), 3);

    let failure = client
        .post(format!("{base}/chat"))
        .bearer_auth(&token)
        .json(&serde_json::json!({"message": "simular fallo", "agent_id": "recepcion"}))
        .send()
        .await
        .unwrap();
    assert_eq!(failure.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(calls.load(Ordering::Relaxed), 4);

    let health = client.get(format!("{base}/health")).send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    server.abort();
}
